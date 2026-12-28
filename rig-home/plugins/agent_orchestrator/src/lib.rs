//! Three-stage agent orchestrator plugin for `rig`:
//! Planner -> Parallel Workers -> Judge/Synthesizer.
//!
//! Registers the `orchestrate` open tool and attaches `<agent_orchestrator>`
//! guidance to root agents so orchestration activates automatically on complex
//! multi-approach or parallelizable tasks (and on explicit prompt requests)
//! without requiring a slash command. All helper agents automatically inherit
//! the parent agent's active model, connection, reasoning effort, and
//! environment via [`SpawnSubagent`].

use std::collections::VecDeque;

use rig_basics::subagents::{SpawnSubagent, SpawnedAgent, SubagentsPlugin};
use rig_harness::prelude::*;
use rig_harness::rig_ecs::session_log::Never;
use serde::Deserialize;

pub mod plan;
pub mod prompts;

pub use plan::{
    EffectiveMode, ORCHESTRATE, OrchestrateArgs, ParsedPlan, RequestedMode, ToolSets,
    WorkerOutcomeRecord, WorkerTask,
};

const PLUGIN_NAME: &str = "agent-orchestrator";
const GUIDANCE_TAG: &str = "agent_orchestrator";
const DEFAULT_MIN_WORKER_OUTPUT_BYTES: usize = 1024;

#[cfg(feature = "tui")]
const PROGRESS: rig_tui::StatusItem =
    rig_tui::StatusItem::new("orchestrator", rig_tui::Side::Left, 66, 14);

/// Optional `[agent_orchestrator]` table in `RIG_HOME/settings.toml`.
#[derive(Resource, Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OrchestratorConfig {
    /// Maximum worker helpers running concurrently.
    pub max_concurrency: usize,
    /// Maximum worker helpers planned for a single orchestration job.
    pub max_workers: usize,
    /// Maximum model calls allowed for Stage 1 (Planner).
    pub planner_turn_limit: usize,
    /// Maximum model calls allowed per Stage 2 Worker.
    pub worker_turn_limit: usize,
    /// Maximum model calls allowed for Stage 3 (Judge).
    pub judge_turn_limit: usize,
    /// Maximum bytes of each worker's output forwarded to Stage 3 (Judge).
    pub max_worker_output_bytes: usize,
    /// Optional default catalog model (`vendor/model`) for Stage 1 (Planner).
    pub planner_model: Option<String>,
    /// Optional default catalog model (`vendor/model`) for Stage 2 (Workers).
    pub worker_model: Option<String>,
    /// Optional default catalog model (`vendor/model`) for Stage 3 (Judge).
    pub judge_model: Option<String>,
}

impl Default for OrchestratorConfig {
    fn default() -> Self {
        Self {
            max_concurrency: 3,
            max_workers: 4,
            planner_turn_limit: 6,
            worker_turn_limit: 20,
            judge_turn_limit: 8,
            max_worker_output_bytes: 32 * 1024,
            planner_model: None,
            worker_model: None,
            judge_model: None,
        }
    }
}

impl OrchestratorConfig {
    fn effective_max_worker_output_bytes(&self) -> usize {
        if self.max_worker_output_bytes == 0 {
            DEFAULT_MIN_WORKER_OUTPUT_BYTES
        } else {
            self.max_worker_output_bytes
        }
    }
}

/// Public `AgentPass` stage system sets for ordering against other plugins.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OrchestratorSystems {
    /// `Stage::Prepare`: enforces per-helper model-call limits before dispatch.
    Prepare,
}

/// Stage role played by an orchestrator helper subagent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HelperRole {
    Planner,
    Worker(usize),
    Judge,
}

/// Current stage of an active [`OrchestrationJob`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Planning,
    Working,
    Judging,
}

/// Attached to an `orchestrate` tool-call entity for the lifetime of the job.
#[derive(Component, Debug)]
pub struct OrchestrationJob {
    parent: Entity,
    task: String,
    requested_mode: RequestedMode,
    effective_mode: EffectiveMode,
    explicit_approaches: Vec<String>,
    target_max_workers: usize,
    concurrency: usize,
    planner_turn_limit: usize,
    worker_turn_limit: usize,
    judge_turn_limit: usize,
    planner_model: Option<String>,
    worker_model: Option<String>,
    judge_model: Option<String>,
    max_worker_output_bytes: usize,
    analysis: String,
    used_fallback: bool,
    planned_tasks: Vec<WorkerTask>,
    queue: VecDeque<(usize, WorkerTask)>,
    running_workers: usize,
    results: Vec<WorkerOutcomeRecord>,
    pub phase: Phase,
    pub total_workers: usize,
    pub completed_workers: usize,
    pub finished: bool,
}

impl OrchestrationJob {
    fn spawn_planner(&self, job: Entity, tool_sets: &ToolSets, commands: &mut Commands) {
        let brief = prompts::build_planner_brief(
            &self.task,
            self.requested_mode,
            &self.explicit_approaches,
            self.target_max_workers,
        );
        self.spawn_helper(
            job,
            HelperRole::Planner,
            "orchestrate: plan".to_owned(),
            brief,
            tool_sets.read_only.clone(),
            commands,
        );
    }

    fn fill_workers(&mut self, job: Entity, tool_sets: &ToolSets, commands: &mut Commands) {
        let worker_tools = match self.effective_mode {
            EffectiveMode::Compete => &tool_sets.compete_worker,
            EffectiveMode::Decompose => &tool_sets.decompose_worker,
        };
        while self.running_workers < self.concurrency
            && let Some((index, worker_task)) = self.queue.pop_front()
        {
            let title = format!("orchestrate: {}", worker_task.title);
            let brief = prompts::build_worker_brief(
                &self.task,
                self.effective_mode,
                &self.analysis,
                &worker_task,
            );
            self.spawn_helper(
                job,
                HelperRole::Worker(index),
                title,
                brief,
                worker_tools.clone(),
                commands,
            );
            self.running_workers += 1;
        }
    }

    fn spawn_judge(&self, job: Entity, tool_sets: &ToolSets, commands: &mut Commands) {
        let brief = prompts::build_judge_brief(
            &self.task,
            self.effective_mode,
            &self.analysis,
            &self.results,
            self.max_worker_output_bytes,
        );
        self.spawn_helper(
            job,
            HelperRole::Judge,
            "orchestrate: judge".to_owned(),
            brief,
            tool_sets.read_only.clone(),
            commands,
        );
    }

    fn spawn_helper(
        &self,
        job: Entity,
        role: HelperRole,
        title: String,
        brief: String,
        tools: Vec<String>,
        commands: &mut Commands,
    ) {
        let mut request = SpawnSubagent::helper(title).brief(brief).once();
        request.tools = Some(tools);
        request.model = self.role_model(role).map(str::to_owned);
        commands.spawn((
            request,
            ForAgent(self.parent),
            ChildOf(job),
            OrchestratorSpawn { job, role },
        ));
    }

    fn role_model(&self, role: HelperRole) -> Option<&str> {
        match role {
            HelperRole::Planner => self.planner_model.as_deref(),
            HelperRole::Worker(_) => self.worker_model.as_deref(),
            HelperRole::Judge => self.judge_model.as_deref(),
        }
    }

    fn role_spec(&self, role: HelperRole) -> (&'static str, &'static str, usize) {
        match role {
            HelperRole::Planner => (
                "orchestrator_planner_role",
                prompts::PLANNER_ROLE,
                self.planner_turn_limit,
            ),
            HelperRole::Worker(_) => (
                "orchestrator_worker_role",
                prompts::worker_role(self.effective_mode),
                self.worker_turn_limit,
            ),
            HelperRole::Judge => (
                "orchestrator_judge_role",
                prompts::JUDGE_ROLE,
                self.judge_turn_limit,
            ),
        }
    }

    fn on_helper_result(
        &mut self,
        job: Entity,
        role: HelperRole,
        result: Result<String, String>,
        tool_sets: &ToolSets,
        commands: &mut Commands,
    ) -> Option<Outcome> {
        if self.finished {
            return None;
        }
        match role {
            HelperRole::Planner => match result {
                Err(why) => {
                    self.finished = true;
                    Some(Outcome::refused(format!("Planner failed: {why}")))
                }
                Ok(raw) => {
                    let parsed = plan::parse_plan(
                        &raw,
                        self.requested_mode,
                        &self.explicit_approaches,
                        self.target_max_workers,
                    );
                    self.analysis = parsed.analysis;
                    self.effective_mode = parsed.mode;
                    self.used_fallback = parsed.used_fallback;
                    self.planned_tasks = parsed.tasks.clone();
                    self.total_workers = parsed.tasks.len();
                    self.queue = parsed.tasks.into_iter().enumerate().collect();
                    self.phase = Phase::Working;
                    self.fill_workers(job, tool_sets, commands);
                    None
                }
            },
            HelperRole::Worker(index) => {
                self.running_workers = self.running_workers.saturating_sub(1);
                self.completed_workers += 1;
                let (title, style) = self
                    .planned_tasks
                    .get(index)
                    .map(|t| (t.title.clone(), t.style.clone()))
                    .unwrap_or_else(|| (format!("Worker {}", index + 1), "default".to_owned()));
                self.results.push(WorkerOutcomeRecord {
                    index,
                    title,
                    style,
                    outcome: result,
                });
                self.fill_workers(job, tool_sets, commands);
                if self.running_workers > 0 || !self.queue.is_empty() {
                    return None;
                }
                if self.results.iter().any(|r| r.outcome.is_ok()) {
                    self.phase = Phase::Judging;
                    self.spawn_judge(job, tool_sets, commands);
                    None
                } else {
                    self.finished = true;
                    Some(Outcome::refused(format!(
                        "All orchestrated workers failed ({}).",
                        plan::format_worker_tally(&self.results)
                    )))
                }
            }
            HelperRole::Judge => {
                self.finished = true;
                let rendered = match result {
                    Ok(verdict) => plan::format_final_output(
                        self.effective_mode,
                        &self.results,
                        self.used_fallback,
                        &verdict,
                    ),
                    Err(why) => plan::format_judge_failure_output(
                        self.effective_mode,
                        &self.results,
                        self.used_fallback,
                        &why,
                        self.max_worker_output_bytes,
                    ),
                };
                Some(Outcome::from(ToolResult::success(rendered.into())))
            }
        }
    }
}

/// Attached to a [`SpawnSubagent`] request created by [`AgentOrchestratorPlugin`].
#[derive(Component, Debug)]
struct OrchestratorSpawn {
    job: Entity,
    role: HelperRole,
}

/// Attached to each helper agent spawned by [`AgentOrchestratorPlugin`].
#[derive(Component, Debug)]
pub struct OrchestratorHelper {
    pub role: HelperRole,
    pub model_calls: usize,
    pub turn_limit: usize,
}

/// Links a helper agent to its owning `orchestrate` tool-call entity.
#[derive(Component, Debug)]
#[relationship(relationship_target = Helpers)]
pub struct HelperOf(pub Entity);

/// Active helpers currently linked to an [`OrchestrationJob`].
#[derive(Component, Debug)]
#[relationship_target(relationship = HelperOf)]
pub struct Helpers(Vec<Entity>);

/// Marker persisted on orchestrator helpers so a restored orphan is retired
/// before `AgentLoop` runs after a restart.
#[derive(Component, Reflect, Default, Debug)]
#[reflect(Component, Saved(Never), Default)]
pub struct WasOrchestratorHelper;

/// Bevy plugin adding automatic and explicit 3-stage orchestration to `rig`.
#[derive(Default)]
pub struct AgentOrchestratorPlugin;

impl Plugin for AgentOrchestratorPlugin {
    fn build(&self, app: &mut App) {
        rig_harness::load::<SubagentsPlugin>(app, "rig-basics", "");
        let options = ToolOptions {
            footprint: Some(Touches::Writes(Scope::Anything)),
        };
        app.add_setting::<OrchestratorConfig>("agent_orchestrator")
            .keeps_saved::<WasOrchestratorHelper>()
            .add_open_tool(ORCHESTRATE, prompts::TOOL_DESCRIPTION, options, on_orchestrate)
            .add_observer(|added: On<Add<Agent>>, mut commands: Commands| {
                sync_root_guidance(added.entity, &mut commands);
            })
            .add_observer(|set: On<Insert<ToolAccess>>, mut commands: Commands| {
                sync_root_guidance(set.entity, &mut commands);
            })
            .add_observer(|added: On<Add<SpawnedBy>>, mut commands: Commands| {
                sync_root_guidance(added.entity, &mut commands);
            })
            .add_observer(|added: On<Add<WasOrchestratorHelper>>, mut commands: Commands| {
                sync_root_guidance(added.entity, &mut commands);
            })
            .add_observer(follow_successor::<OrchestratorSpawn>)
            .add_observer(on_spawned)
            .add_observer(on_helper_end)
            .add_observer(on_job_end)
            .configure_sets(AgentPass, OrchestratorSystems::Prepare.in_set(Stage::Prepare))
            .add_systems(
                AgentPass,
                limit_model_calls.in_set(OrchestratorSystems::Prepare),
            )
            .add_systems(Update, retire_orphans.before(AgentLoop));

        #[cfg(feature = "tui")]
        {
            use rig_tui::AppStatusPartsExt;
            app.add_status_part(&PROGRESS, "Orchestrator")
                .add_systems(
                    PostUpdate,
                    show_progress.in_set(rig_tui::StatusSystems::Show),
                );
        }
    }
}

/// Synchronizes `<agent_orchestrator>` guidance on `agent` once deferred
/// commands apply, so restored `task` subagents, restored helpers, and agents
/// whose `ToolAccess` or `RunTools` withholds `orchestrate` never keep it.
fn sync_root_guidance(agent: Entity, commands: &mut Commands) {
    commands.queue(move |world: &mut World| {
        if world.get_entity(agent).is_err() {
            return;
        }
        let should_show = world.get::<Agent>(agent).is_some()
            && world.get::<SpawnedBy>(agent).is_none()
            && world.get::<WasOrchestratorHelper>(agent).is_none()
            && world
                .get::<ToolAccess>(agent)
                .is_some_and(|access| access.allows(ORCHESTRATE));
        let mut existing = world.query::<(Entity, &PromptSection, &SectionOf)>();
        let shown: Vec<Entity> = existing
            .iter(world)
            .filter(|(_, sec, of)| of.0 == agent && sec.tag == GUIDANCE_TAG)
            .map(|(entity, ..)| entity)
            .collect();
        match (should_show, shown.is_empty()) {
            (true, true) => {
                let section = PromptSection::new(
                    PromptSection::ORDER_PROJECT + 15,
                    GUIDANCE_TAG,
                    prompts::AGENT_GUIDANCE,
                );
                world.spawn((Name::new(GUIDANCE_TAG), section, SectionOf(agent)));
            }
            (false, false) => {
                for entity in shown {
                    world.despawn(entity);
                }
            }
            _ => {}
        }
    });
}

/// Computes live [`ToolSets`] for `parent` from currently registered tools and
/// the parent's current [`ToolAccess`], recognizing both MCP `read_only_hint`
/// and native `rig-ecs` [`Footprint`] read-only annotations.
fn live_tool_sets(
    parent: Entity,
    access: &Query<&ToolAccess>,
    tools: &Query<(&ToolDef, Option<&Footprint>)>,
) -> ToolSets {
    let parent_access = access.get(parent).ok();
    let available = tools.iter().filter_map(|(def, footprint)| {
        let name = def.0.name.as_str();
        let kept = parent_access.is_some_and(|acc| acc.keeps(name));
        let declared_read_only = def.0.annotations.read_only_hint == Some(true)
            || footprint.is_some_and(|fp| fp.0.reads_only());
        kept.then_some((name, declared_read_only))
    });
    plan::build_tool_sets(available)
}

/// Starts a 3-stage orchestration job for a root agent's `orchestrate` tool call.
fn on_orchestrate(
    called: On<ToolCalled<OrchestrateArgs>>,
    spawned_by: Query<(), With<SpawnedBy>>,
    access: Query<&ToolAccess>,
    tools: Query<(&ToolDef, Option<&Footprint>)>,
    mut calls: Query<&mut Decision, ToolCalls>,
    config: Res<OrchestratorConfig>,
    mut commands: Commands,
) {
    let call = called.call;
    let parent = called.agent;

    if spawned_by.contains(parent) {
        if let Ok(mut decision) = calls.get_mut(call) {
            decision.decide(
                Decider::plugin(PLUGIN_NAME),
                Outcome::refused(
                    "`orchestrate` is only available to root agents, not spawned subagents.",
                ),
            );
        }
        return;
    }

    let task = called.args.task.trim();
    if task.is_empty() {
        if let Ok(mut decision) = calls.get_mut(call) {
            decision.decide(
                Decider::plugin(PLUGIN_NAME),
                Outcome::refused(
                    "`task` is empty. Provide a complete, self-contained task description.",
                ),
            );
        }
        return;
    }

    let explicit_approaches = plan::clean_approaches(called.args.approaches.as_deref());
    let target_max_workers = plan::compute_target_max_workers(
        called.args.max_workers,
        explicit_approaches.len(),
        config.max_workers,
    );
    let tool_sets = live_tool_sets(parent, &access, &tools);

    let job = OrchestrationJob {
        parent,
        task: task.to_owned(),
        requested_mode: called.args.mode,
        effective_mode: match called.args.mode {
            RequestedMode::Decompose => EffectiveMode::Decompose,
            RequestedMode::Auto | RequestedMode::Compete => EffectiveMode::Compete,
        },
        explicit_approaches,
        target_max_workers,
        concurrency: config.max_concurrency.max(1),
        planner_turn_limit: config.planner_turn_limit.max(1),
        worker_turn_limit: config.worker_turn_limit.max(1),
        judge_turn_limit: config.judge_turn_limit.max(1),
        planner_model: plan::resolve_model(
            called.args.planner_model.as_deref(),
            config.planner_model.as_deref(),
        ),
        worker_model: plan::resolve_model(
            called.args.worker_model.as_deref(),
            config.worker_model.as_deref(),
        ),
        judge_model: plan::resolve_model(
            called.args.judge_model.as_deref(),
            config.judge_model.as_deref(),
        ),
        max_worker_output_bytes: config.effective_max_worker_output_bytes(),
        analysis: String::new(),
        used_fallback: false,
        planned_tasks: Vec::new(),
        queue: VecDeque::new(),
        running_workers: 0,
        results: Vec::new(),
        phase: Phase::Planning,
        total_workers: 0,
        completed_workers: 0,
        finished: false,
    };

    job.spawn_planner(call, &tool_sets, &mut commands);
    commands.entity(call).insert(job);
}

/// Attaches role metadata and prompt section once a helper's [`SpawnSubagent`]
/// request settles, or propagates spawn failures so the job never hangs.
fn on_spawned(
    settled: On<Add<Settled>>,
    requests: Query<(&OrchestratorSpawn, &Outcome, Option<&SpawnedAgent>), Without<SupersededBy>>,
    access: Query<&ToolAccess>,
    tools: Query<(&ToolDef, Option<&Footprint>)>,
    mut jobs: Query<(&mut OrchestrationJob, &mut Decision), ToolCalls>,
    mut commands: Commands,
) {
    let Ok((&OrchestratorSpawn { job: job_entity, role }, outcome, spawned)) =
        requests.get(settled.entity)
    else {
        return;
    };

    let Some((mut job, mut decision)) = jobs
        .get_mut(job_entity)
        .ok()
        .filter(|(job, _)| !job.finished)
    else {
        if let Some(&SpawnedAgent(agent)) = spawned {
            commands.trigger(Retire { entity: agent });
        }
        return;
    };

    let helper = match (spawned, &outcome.0) {
        (Some(&SpawnedAgent(agent)), Ok(_)) => agent,
        (spawned, outcome) => {
            if let Some(&SpawnedAgent(agent)) = spawned {
                commands.trigger(Retire { entity: agent });
            }
            let why = match outcome {
                Err(report) => format!("not started: {}", short(&report.message)),
                Ok(_) => "not started".to_owned(),
            };
            let tool_sets = live_tool_sets(job.parent, &access, &tools);
            if let Some(answer) =
                job.on_helper_result(job_entity, role, Err(why), &tool_sets, &mut commands)
            {
                decision.decide(Decider::plugin(PLUGIN_NAME), answer);
            }
            return;
        }
    };

    let (tag, role_prompt, turn_limit) = job.role_spec(role);
    let section = PromptSection::new(PromptSection::ORDER_ROLE, tag, role_prompt);
    commands.spawn((Name::new(tag), section, SectionOf(helper)));
    commands.entity(helper).insert((
        OrchestratorHelper {
            role,
            model_calls: 0,
            turn_limit,
        },
        HelperOf(job_entity),
        WasOrchestratorHelper,
    ));
}

/// Advances [`OrchestrationJob`] when a Planner, Worker, or Judge turn settles.
fn on_helper_end(
    settled: On<Add<Settled>>,
    turns: Query<(&TurnOutcome, &ForAgent)>,
    helpers: Query<(&OrchestratorHelper, &HelperOf)>,
    access: Query<&ToolAccess>,
    tools: Query<(&ToolDef, Option<&Footprint>)>,
    mut jobs: Query<(&mut OrchestrationJob, &mut Decision), ToolCalls>,
    mut commands: Commands,
) {
    let Ok((outcome, &ForAgent(agent))) = turns.get(settled.entity) else {
        return;
    };
    let Ok((helper, &HelperOf(job_entity))) = helpers.get(agent) else {
        return;
    };
    let Ok((mut job, mut decision)) = jobs.get_mut(job_entity) else {
        return;
    };
    if job.finished {
        return;
    }

    let result = match outcome {
        TurnOutcome::Answered(message) => message
            .final_answer()
            .ok_or_else(|| "ended without a final message".to_owned()),
        TurnOutcome::Failed(why) => Err(short(&why.to_string())),
        TurnOutcome::Stopped(stop) => match stop.cause() {
            StopCause::User => Err("stopped".to_owned()),
            cause => Err(format!("stopped: {cause}")),
        },
    };

    let tool_sets = live_tool_sets(job.parent, &access, &tools);
    if let Some(answer) =
        job.on_helper_result(job_entity, helper.role, result, &tool_sets, &mut commands)
    {
        decision.decide(Decider::plugin(PLUGIN_NAME), answer);
    }
}

/// Retires active helpers and cancels pending spawns (retiring any already-spawned
/// helper whose spawn request has not settled yet) when an `orchestrate` call settles
/// (normally or via external cancellation / `Esc`).
fn on_job_end(
    settled: On<Add<Settled>>,
    mut jobs: Query<(&mut OrchestrationJob, Option<&Helpers>)>,
    open_spawns: Query<(Entity, &OrchestratorSpawn, Option<&SpawnedAgent>), Without<Settled>>,
    mut commands: Commands,
) {
    let Ok((mut job, helpers)) = jobs.get_mut(settled.entity) else {
        return;
    };
    job.finished = true;
    for helper in helpers.into_iter().flat_map(Helpers::iter) {
        commands.trigger(Retire { entity: helper });
    }
    for (request, spawn, spawned) in &open_spawns {
        if spawn.job == settled.entity {
            if let Some(&SpawnedAgent(agent)) = spawned {
                commands.trigger(Retire { entity: agent });
            }
            commands.entity(request).despawn();
        }
    }
}

type AdmittedModelCalls<'w, 's> =
    Query<'w, 's, (&'static ForAgent, &'static CallOf), (Added<Admitted>, ModelCalls, With<TurnCall>)>;

/// Enforces each helper's model-call limit in `Stage::Prepare` before a call starts.
fn limit_model_calls(
    calls: AdmittedModelCalls<'_, '_>,
    mut helpers: Query<&mut OrchestratorHelper>,
    mut commands: Commands,
) {
    for (&ForAgent(agent), &CallOf(turn)) in &calls {
        let Ok(mut helper) = helpers.get_mut(agent) else {
            continue;
        };
        helper.model_calls += 1;
        if helper.model_calls > helper.turn_limit {
            let why = format!(
                "went past the limit of {} model call{}",
                helper.turn_limit,
                if helper.turn_limit == 1 { "" } else { "s" }
            );
            commands
                .entity(turn)
                .try_insert_if_new(TurnOutcome::Failed(TurnFailure::final_failure(why)));
        }
    }
}

/// Retires restored orchestrator helpers whose owning job was interrupted across a restart.
fn retire_orphans(
    restored: Query<Entity, (Added<WasOrchestratorHelper>, Without<HelperOf>)>,
    mut commands: Commands,
) {
    for helper in &restored {
        commands.trigger(Retire { entity: helper });
    }
}

/// Displays live orchestration phase/progress in the TUI status line.
#[cfg(feature = "tui")]
fn show_progress(
    changed: Query<&CallOf, Changed<OrchestrationJob>>,
    all_jobs: Query<(&OrchestrationJob, &CallOf)>,
    mut turns: Query<&mut rig_tui::StatusItems>,
) {
    use rig_tui::Tone;
    let mut affected_turns: Vec<Entity> = Vec::new();
    for &CallOf(turn) in &changed {
        if !affected_turns.contains(&turn) {
            affected_turns.push(turn);
        }
    }
    for turn in affected_turns {
        let Ok(mut items) = turns.get_mut(turn) else {
            continue;
        };
        let active = all_jobs
            .iter()
            .find(|(job, call_of)| call_of.0 == turn && !job.finished)
            .map(|(job, _)| job);
        let text = match active {
            None => String::new(),
            Some(job) => match job.phase {
                Phase::Planning => "orchestrate: planning".to_owned(),
                Phase::Working => format!(
                    "orchestrate: workers {}/{}",
                    job.completed_workers, job.total_workers
                ),
                Phase::Judging => "orchestrate: judging".to_owned(),
            },
        };
        items.show(PROGRESS.says(text, Tone::Dim));
    }
}

fn short(why: &str) -> String {
    why.lines().next().unwrap_or_default().trim().to_owned()
}

#[cfg(test)]
mod tests;
