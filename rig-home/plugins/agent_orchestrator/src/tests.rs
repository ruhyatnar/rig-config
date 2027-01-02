use std::collections::HashMap;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use rig_basics::approval::{ApprovalPlugin, ApprovalSystems};
use rig_basics::subagents::SpawnSubagent;
use rig_core::catalog::{Catalog, Connector};
use rig_core::completion::{Effort, Reasoning};
use rig_core::effect::EffectId;
use rig_core::message::{ToolFunction, ToolName};
use rig_core::operation::Completion;
use rig_core::serve::ErasedHandler;
use rig_core::serve::adapters::ModelAdapter;
use rig_core::driver::Model;
use rig_core::test_utils::{MockError, MockRuntime, MockScript, MockStreamEvent};
use rig_harness::rig_ecs::effects::Handler;
use rig_harness::rig_ecs::session_log::SessionStore;
use rig_harness::settings::Settings;
use rig_memory::MemoryStore;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

use super::*;

const DEADLINE: Duration = Duration::from_secs(15);

fn app_on(store: &MemoryStore) -> (App, Receiver<()>) {
    let (sender, wakes) = channel();
    let mut app = App::new();
    app.add_plugins(TaskPoolPlugin {
        task_pool_options: rig_harness::task_pools(),
    })
    .insert_resource(Wake::new(move || {
        sender.send(()).ok();
    }))
    .insert_resource(Settings::default())
    .insert_resource(SessionStore::new(store.clone()));
    (app, wakes)
}

type MockCompletionModel = Model<MockScript, MockRuntime>;

fn connect(model: &MockCompletionModel) -> Option<Connection> {
    let spec = Catalog::builtin()
        .resolve("deepseek/deepseek-flash")
        .ok()?
        .shared();
    let handler = ModelAdapter::<Completion>::new(spec.reference(), model.clone());
    Some(Connection {
        spec,
        handler: Handler(ErasedHandler::new(handler)),
    })
}

fn reply(text: &str) -> Vec<MockStreamEvent> {
    vec![
        MockStreamEvent::text(text),
        MockStreamEvent::final_response_with_default_usage(),
    ]
}

fn calls(id: &str, tool: &str, args: serde_json::Value) -> Vec<MockStreamEvent> {
    vec![
        MockStreamEvent::tool_call(id, tool, args),
        MockStreamEvent::final_response_with_default_usage(),
    ]
}

fn start_call(
    world: &mut World,
    agent: Entity,
    (tool, id): (&str, &str),
    args: serde_json::Value,
) -> Entity {
    let name = ToolName::new(tool).expect("valid tool name");
    let call = ToolCall::from_wire(id, ToolFunction::new(name, args));
    let parent = Effect::with_parent_id(Some(EffectId::from_raw(1)));
    world
        .spawn((ToolRequest { call }, parent, ForAgent(agent)))
        .id()
}

#[track_caller]
fn run_until(app: &mut App, wakes: &Receiver<()>, done: impl Fn(&World) -> bool) {
    let started = Instant::now();
    while !done(app.world()) && started.elapsed() < DEADLINE {
        app.update();
        wakes.recv_timeout(Duration::from_millis(25)).ok();
    }
    assert!(
        done(app.world()),
        "waited {DEADLINE:?} and condition never held"
    );
}

#[derive(Deserialize, JsonSchema)]
struct DummyArgs {}

fn dummy_ok(called: On<ToolCalled<DummyArgs>>, mut calls: Query<&mut Decision, ToolCalls>) {
    if let Ok(mut decision) = calls.get_mut(called.call) {
        decision.decide(
            Decider::plugin("test"),
            Resolution::from(ToolResult::success("ok".into())),
        );
    }
}

fn register_workspace_tools(app: &mut App) {
    let read_only_opts = ToolOptions {
        footprint: Some(Touches::Reads(Scope::Anything)),
    };
    let write_opts = ToolOptions {
        footprint: Some(Touches::Writes(Scope::Anything)),
    };
    app.add_open_tool("read", "Read a file.", read_only_opts.clone(), dummy_ok)
        .add_open_tool("edit", "Edit a file.", write_opts.clone(), dummy_ok)
        .add_open_tool("write", "Write a file.", write_opts.clone(), dummy_ok)
        .add_open_tool("delete", "Delete a file.", write_opts.clone(), dummy_ok)
        .add_open_tool("shell", "Run shell command.", write_opts.clone(), dummy_ok)
        .add_open_tool("lsp_diagnostics", "Inspect LSP.", write_opts, dummy_ok);
}

#[derive(Resource, Default)]
struct HelperScripts(HashMap<HelperRole, MockCompletionModel>);

#[derive(Debug, Clone)]
struct ObservedHelper {
    role: HelperRole,
    model_choice: Option<ModelChoice>,
    effort: ReasoningSetting,
    tools: Vec<String>,
}

#[derive(Resource, Default)]
struct ObservedHelpers {
    records: Vec<ObservedHelper>,
    alive_workers: usize,
    peak_workers: usize,
}

fn route_helpers(
    added: On<Add<OrchestratorHelper>>,
    helpers: Query<(
        &OrchestratorHelper,
        Option<&ModelChoice>,
        &ReasoningSetting,
        &ToolAccess,
    )>,
    all_tools: Query<&ToolDef>,
    scripts: Res<HelperScripts>,
    mut observed: ResMut<ObservedHelpers>,
    mut commands: Commands,
) {
    let Ok((helper, choice, effort, access)) = helpers.get(added.entity) else {
        return;
    };
    let mut granted: Vec<String> = all_tools
        .iter()
        .map(|d| d.0.name.as_str())
        .filter(|name| access.keeps(name))
        .map(ToOwned::to_owned)
        .collect();
    granted.sort();

    if matches!(helper.role, HelperRole::Worker(_)) {
        observed.alive_workers += 1;
        observed.peak_workers = observed.peak_workers.max(observed.alive_workers);
    }

    observed.records.push(ObservedHelper {
        role: helper.role,
        model_choice: choice.cloned(),
        effort: *effort,
        tools: granted,
    });

    if let Some(model) = scripts.0.get(&helper.role)
        && let Some(conn) = connect(model)
    {
        commands.entity(added.entity).insert(conn);
    }
}

fn track_helper_despawn(
    removed: On<Remove<OrchestratorHelper>>,
    helpers: Query<&OrchestratorHelper>,
    mut observed: ResMut<ObservedHelpers>,
) {
    if let Ok(helper) = helpers.get(removed.entity)
        && matches!(helper.role, HelperRole::Worker(_))
    {
        observed.alive_workers = observed.alive_workers.saturating_sub(1);
    }
}

fn build_test_app(
    scripts: HelperScripts,
    config: Option<OrchestratorConfig>,
    parent_effort: ReasoningSetting,
    with_parent_model: bool,
) -> (App, Receiver<()>, Entity) {
    let store = MemoryStore::default();
    let (mut app, wakes) = app_on(&store);
    app.insert_resource(Models(Connector::new(Catalog::default())))
        .insert_resource(scripts)
        .init_resource::<ObservedHelpers>()
        .add_plugins((AgentPlugin, SessionLogPlugin))
        .add_plugins(AgentOrchestratorPlugin)
        .add_observer(route_helpers)
        .add_observer(track_helper_despawn);
    register_workspace_tools(&mut app);
    if let Some(cfg) = config {
        app.insert_resource(cfg);
    }

    let parent_id = if with_parent_model {
        let unused_parent = MockCompletionModel::from_stream_turns([reply("unused")]);
        let conn = connect(&unused_parent).expect("builtin catalog model");
        let choice = ModelChoice(conn.spec.reference());
        spawn_root(app.world_mut(), (conn, choice, parent_effort)).id()
    } else {
        spawn_root(app.world_mut(), parent_effort).id()
    };

    app.finish();
    app.update();
    (app, wakes, parent_id)
}

fn outcome_render(app: &App, call: Entity) -> (bool, String) {
    let outcome = app.world().get::<Outcome>(call).expect("call settled");
    let res = outcome.tool_result();
    (res.is_error() || res.is_refused(), res.output().render())
}

#[test]
fn full_three_stage_pipeline_inherits_model_effort_and_tools_in_decompose_mode() {
    let planner = MockCompletionModel::from_stream_turns([reply(
        r#"{
            "analysis": "Two independent modules can be done in parallel.",
            "mode": "decompose",
            "tasks": [
                {"title": "Module A", "style": "backend", "guidelines": "Work on module A."},
                {"title": "Module B", "style": "frontend", "guidelines": "Work on module B."}
            ]
        }"#,
    )]);
    let worker0 = MockCompletionModel::from_stream_turns([
        calls("c1", "edit", json!({})),
        reply("Module A complete."),
    ]);
    let worker1 = MockCompletionModel::from_stream_turns([reply("Module B complete.")]);
    let judge = MockCompletionModel::from_stream_turns([reply(
        "Verified both modules: A and B succeeded cleanly.",
    )]);
    let judge_handle = judge.clone();

    let mut scripts = HelperScripts::default();
    scripts.0.insert(HelperRole::Planner, planner);
    scripts.0.insert(HelperRole::Worker(0), worker0);
    scripts.0.insert(HelperRole::Worker(1), worker1);
    scripts.0.insert(HelperRole::Judge, judge);

    let effort = ReasoningSetting(Some(Reasoning::Effort(Effort::High)));
    let (mut app, wakes, parent) = build_test_app(scripts, None, effort, true);
    let parent_choice = app.world().get::<ModelChoice>(parent).cloned();

    let call = start_call(
        app.world_mut(),
        parent,
        (ORCHESTRATE, "o1"),
        json!({ "task": "Implement modules A and B" }),
    );
    run_until(&mut app, &wakes, |world| {
        let no_helpers = world
            .iter_entities()
            .all(|e| !e.contains::<OrchestratorHelper>());
        world.get::<Outcome>(call).is_some() && no_helpers
    });

    let (is_err, text) = outcome_render(&app, call);
    assert!(!is_err, "expected success, got error: {text}");
    assert!(text.contains("mode: decompose, workers: 2/2 succeeded"), "{text}");
    assert!(text.contains("Verified both modules"), "{text}");

    let observed = app.world().resource::<ObservedHelpers>();
    assert_eq!(observed.records.len(), 4);
    assert_eq!(observed.peak_workers, 2);

    for rec in &observed.records {
        assert_eq!(rec.model_choice, parent_choice, "model must inherit from parent");
        assert_eq!(rec.effort, effort, "effort must inherit from parent");
        assert!(!rec.tools.contains(&ORCHESTRATE.to_owned()));
        assert!(!rec.tools.contains(&"task".to_owned()));
        assert!(!rec.tools.contains(&"message".to_owned()));
        assert!(!rec.tools.contains(&"wait".to_owned()));
    }

    let planner_rec = observed
        .records
        .iter()
        .find(|r| r.role == HelperRole::Planner)
        .expect("planner observed");
    assert!(
        planner_rec.tools.is_empty(),
        "planner must receive no tools, got {:?}",
        planner_rec.tools
    );

    let worker0_rec = observed
        .records
        .iter()
        .find(|r| r.role == HelperRole::Worker(0))
        .expect("worker 0 observed");
    assert!(worker0_rec.tools.contains(&"read".to_owned()));
    assert!(worker0_rec.tools.contains(&"edit".to_owned()));
    assert!(worker0_rec.tools.contains(&"write".to_owned()));
    assert!(worker0_rec.tools.contains(&"shell".to_owned()));
    assert!(worker0_rec.tools.contains(&"lsp_diagnostics".to_owned()));

    let judge_rec = observed
        .records
        .iter()
        .find(|r| r.role == HelperRole::Judge)
        .expect("judge observed");
    assert!(judge_rec.tools.contains(&"read".to_owned()));
    assert!(judge_rec.tools.contains(&"lsp_diagnostics".to_owned()));
    assert!(!judge_rec.tools.contains(&"write".to_owned()));

    let judge_req = format!("{:?}", judge_handle.requests());
    let pos_a = judge_req.find("Module A complete.").expect("worker 0 in judge prompt");
    let pos_b = judge_req.find("Module B complete.").expect("worker 1 in judge prompt");
    assert!(pos_a < pos_b, "judge must receive workers in index order");
}

#[test]
fn compete_mode_strips_file_mutating_tools_while_keeping_read_shell_and_lsp() {
    let planner = MockCompletionModel::from_stream_turns([reply(
        r#"{
            "analysis": "Compare two styles.",
            "mode": "decompose",
            "tasks": [
                {"title": "Formal", "style": "formal", "guidelines": "Formal draft."},
                {"title": "Casual", "style": "casual", "guidelines": "Casual draft."}
            ]
        }"#,
    )]);
    let worker0 = MockCompletionModel::from_stream_turns([reply("Formal result")]);
    let worker1 = MockCompletionModel::from_stream_turns([reply("Casual result")]);
    let judge = MockCompletionModel::from_stream_turns([reply("Picked Formal.")]);

    let mut scripts = HelperScripts::default();
    scripts.0.insert(HelperRole::Planner, planner);
    scripts.0.insert(HelperRole::Worker(0), worker0);
    scripts.0.insert(HelperRole::Worker(1), worker1);
    scripts.0.insert(HelperRole::Judge, judge);

    let (mut app, wakes, parent) = build_test_app(scripts, None, ReasoningSetting::default(), true);
    let call = start_call(
        app.world_mut(),
        parent,
        (ORCHESTRATE, "o2"),
        json!({ "task": "Write product copy", "mode": "compete" }),
    );
    run_until(&mut app, &wakes, |world| {
        world.get::<Outcome>(call).is_some()
            && world
                .iter_entities()
                .all(|e| !e.contains::<OrchestratorHelper>())
    });

    let (is_err, text) = outcome_render(&app, call);
    assert!(!is_err, "{text}");
    assert!(text.contains("mode: compete"), "{text}");

    let observed = app.world().resource::<ObservedHelpers>();
    for rec in observed
        .records
        .iter()
        .filter(|r| matches!(r.role, HelperRole::Worker(_)))
    {
        assert!(rec.tools.contains(&"read".to_owned()));
        assert!(rec.tools.contains(&"shell".to_owned()));
        assert!(rec.tools.contains(&"lsp_diagnostics".to_owned()));
        assert!(!rec.tools.contains(&"edit".to_owned()));
        assert!(!rec.tools.contains(&"write".to_owned()));
        assert!(!rec.tools.contains(&"delete".to_owned()));
        assert!(!rec.tools.contains(&ORCHESTRATE.to_owned()));
    }
}

#[test]
fn malformed_planner_json_falls_back_to_explicit_approaches_and_completes() {
    let planner = MockCompletionModel::from_stream_turns([reply("not valid json at all")]);
    let worker0 = MockCompletionModel::from_stream_turns([reply("Alpha draft")]);
    let worker1 = MockCompletionModel::from_stream_turns([reply("Beta draft")]);
    let judge = MockCompletionModel::from_stream_turns([reply("Alpha wins.")]);

    let mut scripts = HelperScripts::default();
    scripts.0.insert(HelperRole::Planner, planner);
    scripts.0.insert(HelperRole::Worker(0), worker0);
    scripts.0.insert(HelperRole::Worker(1), worker1);
    scripts.0.insert(HelperRole::Judge, judge);

    let (mut app, wakes, parent) = build_test_app(scripts, None, ReasoningSetting::default(), true);
    let call = start_call(
        app.world_mut(),
        parent,
        (ORCHESTRATE, "o3"),
        json!({ "task": "Draft RFC", "approaches": ["Alpha", "Beta"] }),
    );
    run_until(&mut app, &wakes, |world| {
        world.get::<Outcome>(call).is_some()
            && world
                .iter_entities()
                .all(|e| !e.contains::<OrchestratorHelper>())
    });

    let (is_err, text) = outcome_render(&app, call);
    assert!(!is_err, "{text}");
    assert!(text.contains("planner fallback"), "{text}");
    assert!(text.contains("Alpha wins."), "{text}");
}

#[test]
fn partial_worker_failure_still_judges_survivors_and_reports_tally() {
    let planner = MockCompletionModel::from_stream_turns([reply(
        r#"{
            "analysis": "Two candidates.",
            "mode": "compete",
            "tasks": [
                {"title": "Survivor", "style": "a", "guidelines": "Do A"},
                {"title": "Doomed", "style": "b", "guidelines": "Do B"}
            ]
        }"#,
    )]);
    let worker0 = MockCompletionModel::from_stream_turns([reply("Survivor output")]);
    let worker1 = MockCompletionModel::from_stream_turns([vec![MockStreamEvent::Error(
        MockError::request("worker 1 crashed"),
    )]]);
    let judge = MockCompletionModel::from_stream_turns([reply("Chosen: Survivor.")]);

    let mut scripts = HelperScripts::default();
    scripts.0.insert(HelperRole::Planner, planner);
    scripts.0.insert(HelperRole::Worker(0), worker0);
    scripts.0.insert(HelperRole::Worker(1), worker1);
    scripts.0.insert(HelperRole::Judge, judge);

    let (mut app, wakes, parent) = build_test_app(scripts, None, ReasoningSetting::default(), true);
    let call = start_call(
        app.world_mut(),
        parent,
        (ORCHESTRATE, "o4"),
        json!({ "task": "Evaluate options" }),
    );
    run_until(&mut app, &wakes, |world| {
        world.get::<Outcome>(call).is_some()
            && world
                .iter_entities()
                .all(|e| !e.contains::<OrchestratorHelper>())
    });

    let (is_err, text) = outcome_render(&app, call);
    assert!(!is_err, "{text}");
    assert!(text.contains("1/2 succeeded"), "{text}");
    assert!(text.contains("Doomed"), "{text}");
    assert!(text.contains("Chosen: Survivor."), "{text}");
}

#[test]
fn all_workers_fail_refuses_call_without_spawning_judge() {
    let planner = MockCompletionModel::from_stream_turns([reply(
        r#"{
            "analysis": "Two workers.",
            "mode": "compete",
            "tasks": [
                {"title": "W1", "style": "a", "guidelines": "A"},
                {"title": "W2", "style": "b", "guidelines": "B"}
            ]
        }"#,
    )]);
    let fail0 = MockCompletionModel::from_stream_turns([vec![MockStreamEvent::Error(
        MockError::request("boom 0"),
    )]]);
    let fail1 = MockCompletionModel::from_stream_turns([vec![MockStreamEvent::Error(
        MockError::request("boom 1"),
    )]]);

    let mut scripts = HelperScripts::default();
    scripts.0.insert(HelperRole::Planner, planner);
    scripts.0.insert(HelperRole::Worker(0), fail0);
    scripts.0.insert(HelperRole::Worker(1), fail1);

    let (mut app, wakes, parent) = build_test_app(scripts, None, ReasoningSetting::default(), true);
    let call = start_call(
        app.world_mut(),
        parent,
        (ORCHESTRATE, "o5"),
        json!({ "task": "Do something" }),
    );
    run_until(&mut app, &wakes, |world| {
        world.get::<Outcome>(call).is_some()
            && world
                .iter_entities()
                .all(|e| !e.contains::<OrchestratorHelper>())
    });

    let (is_err, text) = outcome_render(&app, call);
    assert!(is_err, "all failed workers must refuse call, got: {text}");
    assert!(text.contains("0/2 succeeded"), "{text}");

    let observed = app.world().resource::<ObservedHelpers>();
    assert!(
        observed.records.iter().all(|r| r.role != HelperRole::Judge),
        "judge must not spawn when all workers fail"
    );
}

#[test]
fn judge_failure_returns_fallback_worker_results() {
    let planner = MockCompletionModel::from_stream_turns([reply(
        r#"{
            "analysis": "One worker.",
            "mode": "compete",
            "tasks": [{"title": "Solo", "style": "direct", "guidelines": "Direct"}]
        }"#,
    )]);
    let worker0 = MockCompletionModel::from_stream_turns([reply("Valuable worker solution")]);
    let judge_fail = MockCompletionModel::from_stream_turns([vec![MockStreamEvent::Error(
        MockError::request("judge overloaded"),
    )]]);

    let mut scripts = HelperScripts::default();
    scripts.0.insert(HelperRole::Planner, planner);
    scripts.0.insert(HelperRole::Worker(0), worker0);
    scripts.0.insert(HelperRole::Judge, judge_fail);

    let (mut app, wakes, parent) = build_test_app(scripts, None, ReasoningSetting::default(), true);
    let call = start_call(
        app.world_mut(),
        parent,
        (ORCHESTRATE, "o6"),
        json!({ "task": "Solve puzzle" }),
    );
    run_until(&mut app, &wakes, |world| {
        world.get::<Outcome>(call).is_some()
            && world
                .iter_entities()
                .all(|e| !e.contains::<OrchestratorHelper>())
    });

    let (is_err, text) = outcome_render(&app, call);
    assert!(!is_err, "judge failure must preserve worker outputs: {text}");
    assert!(text.contains("Judge step failed"), "{text}");
    assert!(text.contains("Valuable worker solution"), "{text}");
}

#[test]
fn spawn_failure_mid_pipeline_never_hangs() {
    // Parent has no ModelChoice -> SubagentsPlugin refuses SpawnSubagent.
    let (mut app, wakes, parent) = build_test_app(
        HelperScripts::default(),
        None,
        ReasoningSetting::default(),
        false,
    );
    let call = start_call(
        app.world_mut(),
        parent,
        (ORCHESTRATE, "o7"),
        json!({ "task": "Will fail to spawn planner" }),
    );
    run_until(&mut app, &wakes, |world| {
        world.get::<Outcome>(call).is_some()
    });

    let (is_err, text) = outcome_render(&app, call);
    assert!(is_err, "spawn failure should refuse cleanly, got: {text}");
    assert!(text.contains("Planner"), "{text}");
}

#[test]
fn turn_limit_stops_runaway_worker_and_zero_config_clamps_safely() {
    let planner = MockCompletionModel::from_stream_turns([reply(
        r#"{
            "analysis": "Runaway check.",
            "mode": "compete",
            "tasks": [{"title": "Runaway", "style": "loop", "guidelines": "Loop"}]
        }"#,
    )]);
    // Two model turns requested; worker_turn_limit = 1 must cut off turn 2.
    let worker0 = MockCompletionModel::from_stream_turns([
        calls("r1", "read", json!({})),
        reply("Should never reach this second call"),
    ]);

    let mut scripts = HelperScripts::default();
    scripts.0.insert(HelperRole::Planner, planner);
    scripts.0.insert(HelperRole::Worker(0), worker0);

    let zero_cfg = OrchestratorConfig {
        max_concurrency: 0,
        max_workers: 0,
        planner_turn_limit: 0,
        worker_turn_limit: 1,
        judge_turn_limit: 0,
        max_worker_output_bytes: 0,
        ..Default::default()
    };

    let (mut app, wakes, parent) =
        build_test_app(scripts, Some(zero_cfg), ReasoningSetting::default(), true);
    let call = start_call(
        app.world_mut(),
        parent,
        (ORCHESTRATE, "o8"),
        json!({ "task": "Runaway task" }),
    );
    run_until(&mut app, &wakes, |world| {
        world.get::<Outcome>(call).is_some()
            && world
                .iter_entities()
                .all(|e| !e.contains::<OrchestratorHelper>())
    });

    let (is_err, text) = outcome_render(&app, call);
    assert!(is_err, "single runaway worker exceeding turn limit must fail: {text}");
    assert!(text.contains("limit of 1 model call"), "{text}");
}

#[test]
fn cancelling_job_retires_running_helpers_and_cancels_pending_spawns() {
    fn hold_helper_calls(
        calls: Query<(Entity, &ForAgent), (ReadyToStart, ModelCalls, With<TurnCall>)>,
        helpers: Query<(), With<OrchestratorHelper>>,
        mut commands: Commands,
    ) {
        for (call, &ForAgent(agent)) in &calls {
            if helpers.contains(agent) {
                commands.spawn(HoldOf(call));
            }
        }
    }

    let planner = MockCompletionModel::from_stream_turns([reply("never reached")]);
    let mut scripts = HelperScripts::default();
    scripts.0.insert(HelperRole::Planner, planner);

    let store = MemoryStore::default();
    let (mut app, wakes) = app_on(&store);
    app.insert_resource(Models(Connector::new(Catalog::default())))
        .insert_resource(scripts)
        .init_resource::<ObservedHelpers>()
        .add_plugins((AgentPlugin, SessionLogPlugin))
        .add_plugins(AgentOrchestratorPlugin)
        .add_observer(route_helpers)
        .add_observer(track_helper_despawn)
        .add_systems(AgentPass, hold_helper_calls.in_set(Stage::Gate));
    register_workspace_tools(&mut app);

    let unused_parent = MockCompletionModel::from_stream_turns([reply("unused")]);
    let conn = connect(&unused_parent).expect("builtin catalog model");
    let choice = ModelChoice(conn.spec.reference());
    let parent = spawn_root(app.world_mut(), (conn, choice)).id();
    app.finish();
    app.update();

    let call = start_call(
        app.world_mut(),
        parent,
        (ORCHESTRATE, "o9"),
        json!({ "task": "Will be cancelled" }),
    );
    // Wait until Planner helper is spawned and active.
    run_until(&mut app, &wakes, |world| {
        world
            .iter_entities()
            .any(|e| e.contains::<OrchestratorHelper>())
    });

    // Externally cancel/settle the parent `orchestrate` tool call.
    app.world_mut()
        .entity_mut(call)
        .get_mut::<Decision>()
        .expect("call has Decision")
        .decide(Decider::Person, Resolution::refused("cancelled by user"));

    run_until(&mut app, &wakes, |world| {
        world
            .iter_entities()
            .all(|e| !e.contains::<OrchestratorHelper>())
    });
}

#[test]
fn restored_orphan_helper_is_retired_before_agent_loop() {
    let store = MemoryStore::default();
    let (mut app, wakes) = app_on(&store);
    app.insert_resource(Models(Connector::new(Catalog::default())))
        .add_plugins((AgentPlugin, SessionLogPlugin))
        .add_plugins(AgentOrchestratorPlugin);
    app.finish();
    app.update();

    // Simulate a helper restored after a restart (has WasOrchestratorHelper, no HelperOf).
    let orphan = spawn_root(app.world_mut(), WasOrchestratorHelper).id();

    run_until(&mut app, &wakes, |world| world.get_entity(orphan).is_err());
}

#[test]
fn root_only_prompt_section_refuses_subagents_empty_task_and_zero_stage_conflicts() {
    // Mirror claude_compat's exact stage placements to verify zero Bevy stage conflicts.
    #[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
    struct MockSecuritySet;
    #[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
    struct MockLspSet;

    fn mock_guard(_calls: Query<(&ToolRequest, &mut Decision), (ReadyToStart, ToolCalls)>) {}
    fn mock_sec(_calls: Query<(&ToolRequest, &mut Outcome), (ReadyToSettle, ToolCalls)>) {}
    fn mock_lsp(_calls: Query<(&ToolRequest, &mut Outcome), (ReadyToSettle, ToolCalls)>) {}

    let store = MemoryStore::default();
    let (mut app, wakes) = app_on(&store);
    app.insert_resource(Models(Connector::new(Catalog::default())))
        .add_plugins((AgentPlugin, SessionLogPlugin))
        .add_plugins(AgentOrchestratorPlugin);
    rig_harness::load::<ApprovalPlugin>(&mut app, "rig-basics", "");
    app.configure_sets(
        AgentPass,
        (
            MockSecuritySet.in_set(ReviewSystems::Edit),
            MockLspSet
                .in_set(ReviewSystems::Edit)
                .after(MockSecuritySet),
        ),
    )
    .add_systems(
        AgentPass,
        (
            mock_guard.after(GateSystems::After).before(ApprovalSystems),
            mock_sec.in_set(MockSecuritySet),
            mock_lsp.in_set(MockLspSet),
        ),
    );
    register_workspace_tools(&mut app);

    let parent_model = MockCompletionModel::from_stream_turns([reply("unused")]);
    let conn = connect(&parent_model).expect("builtin model");
    let choice = ModelChoice(conn.spec.reference());
    let root = spawn_root(app.world_mut(), (conn, choice)).id();
    app.finish();
    app.update();

    // 1. Zero stage conflicts across AgentOrchestratorPlugin + SubagentsPlugin + ApprovalPlugin + mock claude_compat.
    let conflicts = rig_harness::stage_conflicts(app.world_mut());
    assert!(
        conflicts.is_empty(),
        "unexpected Bevy stage conflicts: {conflicts:?}"
    );

    // 2. Root agent gets `<agent_orchestrator>` PromptSection.
    let root_has_section = {
        let world = app.world_mut();
        let mut q = world.query::<(&PromptSection, &SectionOf)>();
        q.iter(world)
            .any(|(sec, &SectionOf(of))| of == root && sec.tag == "agent_orchestrator")
    };
    assert!(root_has_section, "root agent must receive <agent_orchestrator> section");

    // 3. Empty/whitespace task is refused immediately.
    let empty_call = start_call(
        app.world_mut(),
        root,
        (ORCHESTRATE, "empty-1"),
        json!({ "task": "   " }),
    );
    run_until(&mut app, &wakes, |world| {
        world.get::<Outcome>(empty_call).is_some()
    });
    let (is_err, msg) = outcome_render(&app, empty_call);
    assert!(is_err, "empty task must be refused, got: {msg}");

    // 4. Spawned `task` subagent does NOT get `<agent_orchestrator>` and calling `orchestrate` is refused.
    let sub_req = app
        .world_mut()
        .spawn((
            SpawnSubagent::task("child-task", "Do work"),
            ForAgent(root),
        ))
        .id();
    run_until(&mut app, &wakes, |world| {
        world.get::<rig_basics::subagents::SpawnedAgent>(sub_req).is_some()
    });
    let subagent = app
        .world()
        .get::<rig_basics::subagents::SpawnedAgent>(sub_req)
        .expect("spawned child")
        .0;
    app.update();

    let sub_has_section = {
        let world = app.world_mut();
        let mut q = world.query::<(&PromptSection, &SectionOf)>();
        q.iter(world)
            .any(|(sec, &SectionOf(of))| of == subagent && sec.tag == "agent_orchestrator")
    };
    assert!(
        !sub_has_section,
        "spawned task subagent must NOT receive <agent_orchestrator> section"
    );

    let sub_call = start_call(
        app.world_mut(),
        subagent,
        (ORCHESTRATE, "sub-1"),
        json!({ "task": "Try nested orchestration" }),
    );
    run_until(&mut app, &wakes, |world| {
        world.get::<Outcome>(sub_call).is_some()
    });
    let (sub_err, sub_msg) = outcome_render(&app, sub_call);
    assert!(
        sub_err,
        "spawned subagent calling orchestrate must be refused, got: {sub_msg}"
    );
    assert!(sub_msg.to_ascii_lowercase().contains("root"), "{sub_msg}");
}

fn has_orchestrator_guidance(world: &mut World, agent: Entity) -> bool {
    let mut q = world.query::<(&PromptSection, &SectionOf)>();
    q.iter(world)
        .any(|(sec, &SectionOf(of))| of == agent && sec.tag == GUIDANCE_TAG)
}

#[test]
fn restored_session_retires_persisted_orphan_helper_and_keeps_guidance_root_only() {
    fn hold_helper_calls(
        calls: Query<(Entity, &ForAgent), (ReadyToStart, ModelCalls, With<TurnCall>)>,
        helpers: Query<(), With<OrchestratorHelper>>,
        mut commands: Commands,
    ) {
        for (call, &ForAgent(agent)) in &calls {
            if helpers.contains(agent) {
                commands.spawn(HoldOf(call));
            }
        }
    }

    let store = MemoryStore::default();
    let (root_id, subagent_id, helper_id) = {
        let mut scripts = HelperScripts::default();
        scripts.0.insert(
            HelperRole::Planner,
            MockCompletionModel::from_stream_turns([reply("held")]),
        );

        let (mut app, wakes) = app_on(&store);
        app.insert_resource(Models(Connector::new(Catalog::default())))
            .insert_resource(scripts)
            .init_resource::<ObservedHelpers>()
            .add_plugins((AgentPlugin, SessionLogPlugin))
            .add_plugins(AgentOrchestratorPlugin)
            .add_observer(route_helpers)
            .add_systems(AgentPass, hold_helper_calls.in_set(Stage::Gate));
        register_workspace_tools(&mut app);

        let parent_model = MockCompletionModel::from_stream_turns([reply("unused")]);
        let conn = connect(&parent_model).expect("builtin model");
        let choice = ModelChoice(conn.spec.reference());
        let root = spawn_root(app.world_mut(), (conn, choice)).id();
        app.finish();
        app.update();

        // Spawn a regular `task` subagent (which must NOT get <agent_orchestrator> after restore).
        let sub_req = app
            .world_mut()
            .spawn((SpawnSubagent::task("child-task", "Work"), ForAgent(root)))
            .id();
        run_until(&mut app, &wakes, |world| {
            world.get::<SpawnedAgent>(sub_req).is_some()
        });
        let subagent = app.world().get::<SpawnedAgent>(sub_req).expect("sub").0;

        // Start an orchestrate job so a Planner helper with `WasOrchestratorHelper` is persisted.
        let _call = start_call(
            app.world_mut(),
            root,
            (ORCHESTRATE, "persist-1"),
            json!({ "task": "Persist helper across restart" }),
        );
        run_until(&mut app, &wakes, |world| {
            world
                .iter_entities()
                .any(|e| e.contains::<OrchestratorHelper>())
        });
        // Run an extra frame so `SaveFrame` persists `WasOrchestratorHelper` and `SpawnedBy`.
        app.update();

        let helper = app
            .world()
            .iter_entities()
            .find(|e| e.contains::<OrchestratorHelper>())
            .expect("active helper")
            .id();
        let root_id = app.world().get::<AgentId>(root).cloned().expect("root id");
        let subagent_id = app
            .world()
            .get::<AgentId>(subagent)
            .cloned()
            .expect("subagent id");
        let helper_id = app
            .world()
            .get::<AgentId>(helper)
            .cloned()
            .expect("helper id");
        (root_id, subagent_id, helper_id)
    };

    // Confirm all three agents were persisted to the MemoryStore before restart.
    let persisted = rig_memory::Session::read(&store).expect("persisted session");
    assert!(
        persisted.agents.iter().any(|a| a.id == helper_id.0),
        "orchestrator helper must be persisted in session before restore"
    );

    // Restore the session into a brand-new App.
    let (mut restored, wakes) = app_on(&store);
    restored
        .insert_resource(Models(Connector::new(Catalog::default())))
        .add_plugins((AgentPlugin, SessionLogPlugin))
        .add_plugins(AgentOrchestratorPlugin);
    register_workspace_tools(&mut restored);
    restored.finish();
    restored.update();

    run_until(&mut restored, &wakes, |world| {
        world
            .iter_entities()
            .all(|e| e.get::<AgentId>() != Some(&helper_id))
    });
    restored.update();

    let restored_root = restored
        .world()
        .iter_entities()
        .find(|e| e.get::<AgentId>() == Some(&root_id))
        .expect("restored root")
        .id();
    let restored_sub = restored
        .world()
        .iter_entities()
        .find(|e| e.get::<AgentId>() == Some(&subagent_id))
        .expect("restored task subagent")
        .id();

    assert!(
        has_orchestrator_guidance(restored.world_mut(), restored_root),
        "restored root agent must keep <agent_orchestrator> guidance"
    );
    assert!(
        !has_orchestrator_guidance(restored.world_mut(), restored_sub),
        "restored task subagent must NOT receive <agent_orchestrator> guidance"
    );
}

#[test]
fn restricted_tool_access_and_run_tools_remove_root_guidance() {
    let store = MemoryStore::default();
    let (mut app, wakes) = app_on(&store);
    app.insert_resource(Models(Connector::new(Catalog::default())))
        .add_plugins((AgentPlugin, SessionLogPlugin))
        .add_plugins(AgentOrchestratorPlugin);
    register_workspace_tools(&mut app);

    let root_model = MockCompletionModel::from_stream_turns([reply("hello")]);
    let root_handle = root_model.clone();
    let conn = connect(&root_model).expect("builtin model");
    let choice = ModelChoice(conn.spec.reference());

    let restricted = spawn_root(app.world_mut(), ToolAccess::only(["read"])).id();
    let full = spawn_root(app.world_mut(), (conn, choice)).id();
    app.finish();
    app.update();

    assert!(
        !has_orchestrator_guidance(app.world_mut(), restricted),
        "root agent without orchestrate in ToolAccess must not get guidance"
    );
    assert!(
        has_orchestrator_guidance(app.world_mut(), full),
        "unrestricted root agent must get guidance"
    );

    // Restrict the run via `RunTools` (like `--tools read`), excluding `orchestrate`.
    // When a turn runs, `keep_within_parents` updates `ToolAccess` in `Enter(Stage::Admit)`
    // before `build_requests` assembles the model prompt, so guidance must be stripped in time.
    app.insert_resource(RunTools::new(["read"]));
    app.world_mut()
        .trigger(Deliver::new(full, "Say hello.", DeliveryMode::Queue));
    run_until(&mut app, &wakes, |world| {
        root_handle.request_count() > 0 && world.get::<ActiveTurn>(full).is_none()
    });
    app.update();

    assert!(
        !has_orchestrator_guidance(app.world_mut(), full),
        "root agent restricted by RunTools excluding orchestrate must lose guidance"
    );
    let sent = format!("{:?}", root_handle.requests());
    assert!(
        !sent.contains("agent_orchestrator"),
        "model request under RunTools excluding orchestrate must not include <agent_orchestrator>: {sent}"
    );
}

#[test]
fn footprint_readonly_tools_and_anti_recursion_filter_helper_and_run_steel() {
    let planner = MockCompletionModel::from_stream_turns([reply(
        r#"{
            "analysis": "One worker.",
            "mode": "decompose",
            "tasks": [{"title": "Track", "style": "s", "guidelines": "g"}]
        }"#,
    )]);
    let worker0 = MockCompletionModel::from_stream_turns([reply("Done")]);
    let judge = MockCompletionModel::from_stream_turns([reply("Approved")]);

    let mut scripts = HelperScripts::default();
    scripts.0.insert(HelperRole::Planner, planner);
    scripts.0.insert(HelperRole::Worker(0), worker0);
    scripts.0.insert(HelperRole::Judge, judge);

    let store = MemoryStore::default();
    let (mut app, wakes) = app_on(&store);
    app.insert_resource(Models(Connector::new(Catalog::default())))
        .insert_resource(scripts)
        .init_resource::<ObservedHelpers>()
        .add_plugins((AgentPlugin, SessionLogPlugin))
        .add_plugins(AgentOrchestratorPlugin)
        .add_observer(route_helpers);
    register_workspace_tools(&mut app);
    // Register a Footprint-only read-only tool plus `helper` and `run_steel`.
    let read_opts = ToolOptions {
        footprint: Some(Touches::Reads(Scope::Anything)),
    };
    let write_opts = ToolOptions {
        footprint: Some(Touches::Writes(Scope::Anything)),
    };
    app.add_open_tool("glob_search", "Search files.", read_opts, dummy_ok)
        .add_open_tool("helper", "Spawn external helper.", write_opts.clone(), dummy_ok)
        .add_open_tool("run_steel", "Run Scheme script.", write_opts, dummy_ok);

    let unused_parent = MockCompletionModel::from_stream_turns([reply("unused")]);
    let conn = connect(&unused_parent).expect("builtin catalog model");
    let choice = ModelChoice(conn.spec.reference());
    let parent = spawn_root(app.world_mut(), (conn, choice)).id();
    app.finish();
    app.update();

    let call = start_call(
        app.world_mut(),
        parent,
        (ORCHESTRATE, "fp-1"),
        json!({ "task": "Check tool filtering" }),
    );
    run_until(&mut app, &wakes, |world| {
        world.get::<Outcome>(call).is_some()
            && world
                .iter_entities()
                .all(|e| !e.contains::<OrchestratorHelper>())
    });

    let (is_err, text) = outcome_render(&app, call);
    assert!(!is_err, "{text}");

    let observed = app.world().resource::<ObservedHelpers>();
    for rec in &observed.records {
        assert!(
            !rec.tools.contains(&"helper".to_owned()),
            "{:?} must not receive `helper`",
            rec.role
        );
        assert!(
            !rec.tools.contains(&"run_steel".to_owned()),
            "{:?} must not receive `run_steel`",
            rec.role
        );
    }
    let planner_rec = observed
        .records
        .iter()
        .find(|r| r.role == HelperRole::Planner)
        .expect("planner observed");
    assert!(
        planner_rec.tools.is_empty(),
        "planner must receive no tools, got {:?}",
        planner_rec.tools
    );
    let judge_rec = observed
        .records
        .iter()
        .find(|r| r.role == HelperRole::Judge)
        .expect("judge observed");
    assert!(
        judge_rec.tools.contains(&"glob_search".to_owned()),
        "Judge must receive Footprint read-only open tool `glob_search`, got {:?}",
        judge_rec.tools
    );
}

#[test]
fn dynamic_tool_removal_mid_pipeline_does_not_fail_worker_or_judge_spawns() {
    fn despawn_ephemeral_after_planner(
        added: On<Add<OrchestratorHelper>>,
        helpers: Query<&OrchestratorHelper>,
        tools: Query<(Entity, &ToolDef)>,
        mut commands: Commands,
    ) {
        let Ok(helper) = helpers.get(added.entity) else {
            return;
        };
        if helper.role == HelperRole::Planner {
            for (entity, def) in &tools {
                if def.0.name.as_str() == "mcp_ephemeral" {
                    commands.entity(entity).despawn();
                }
            }
        }
    }

    let planner = MockCompletionModel::from_stream_turns([reply(
        r#"{
            "analysis": "Single worker.",
            "mode": "compete",
            "tasks": [{"title": "Track", "style": "direct", "guidelines": "Do it"}]
        }"#,
    )]);
    let worker0 = MockCompletionModel::from_stream_turns([reply("Worker succeeded")]);
    let judge = MockCompletionModel::from_stream_turns([reply("Judge succeeded")]);

    let mut scripts = HelperScripts::default();
    scripts.0.insert(HelperRole::Planner, planner);
    scripts.0.insert(HelperRole::Worker(0), worker0);
    scripts.0.insert(HelperRole::Judge, judge);

    let store = MemoryStore::default();
    let (mut app, wakes) = app_on(&store);
    app.insert_resource(Models(Connector::new(Catalog::default())))
        .insert_resource(scripts)
        .init_resource::<ObservedHelpers>()
        .add_plugins((AgentPlugin, SessionLogPlugin))
        .add_plugins(AgentOrchestratorPlugin)
        .add_observer(route_helpers)
        .add_observer(despawn_ephemeral_after_planner);
    register_workspace_tools(&mut app);
    app.add_open_tool(
        "mcp_ephemeral",
        "Ephemeral MCP tool.",
        ToolOptions {
            footprint: Some(Touches::Reads(Scope::Anything)),
        },
        dummy_ok,
    );

    let unused_parent = MockCompletionModel::from_stream_turns([reply("unused")]);
    let conn = connect(&unused_parent).expect("builtin catalog model");
    let choice = ModelChoice(conn.spec.reference());
    let parent = spawn_root(app.world_mut(), (conn, choice)).id();
    app.finish();
    app.update();

    let call = start_call(
        app.world_mut(),
        parent,
        (ORCHESTRATE, "dyn-1"),
        json!({ "task": "Survive MCP tool disconnect" }),
    );
    run_until(&mut app, &wakes, |world| {
        world.get::<Outcome>(call).is_some()
            && world
                .iter_entities()
                .all(|e| !e.contains::<OrchestratorHelper>())
    });

    let (is_err, text) = outcome_render(&app, call);
    assert!(!is_err, "dynamic tool removal must not break subsequent spawns: {text}");
    assert!(text.contains("Judge succeeded"), "{text}");

    let observed = app.world().resource::<ObservedHelpers>();
    let worker = observed
        .records
        .iter()
        .find(|r| r.role == HelperRole::Worker(0))
        .expect("worker spawned");
    assert!(!worker.tools.contains(&"mcp_ephemeral".to_owned()));
}

#[test]
fn mid_pipeline_worker_and_judge_spawn_failures_settle_cleanly_and_retire_leaks() {
    // Case A: Worker 1 spawn refused at Gate (concurrency=1 with 3 tasks) -> queue still advances
    // to Worker 2 and Judge runs on the 2 survivors.
    {
        fn refuse_worker_1(
            mut reqs: Query<(&OrchestratorSpawn, &mut Decision), ReadyToStart>,
        ) {
            for (spawn, mut decision) in &mut reqs {
                if spawn.role == HelperRole::Worker(1) {
                    decision.decide(Decider::plugin("test"), Resolution::refused("worker 1 blocked"));
                }
            }
        }

        let planner = MockCompletionModel::from_stream_turns([reply(
            r#"{
                "analysis": "Three tracks.",
                "mode": "compete",
                "tasks": [
                    {"title": "W0", "style": "a", "guidelines": "A"},
                    {"title": "W1", "style": "b", "guidelines": "B"},
                    {"title": "W2", "style": "c", "guidelines": "C"}
                ]
            }"#,
        )]);
        let mut scripts = HelperScripts::default();
        scripts.0.insert(HelperRole::Planner, planner);
        scripts
            .0
            .insert(HelperRole::Worker(0), MockCompletionModel::from_stream_turns([reply("Out 0")]));
        scripts
            .0
            .insert(HelperRole::Worker(2), MockCompletionModel::from_stream_turns([reply("Out 2")]));
        scripts
            .0
            .insert(HelperRole::Judge, MockCompletionModel::from_stream_turns([reply("Picked Out 2")]));

        let cfg = OrchestratorConfig {
            max_concurrency: 1,
            ..OrchestratorConfig::default()
        };
        let store = MemoryStore::default();
        let (mut app, wakes) = app_on(&store);
        app.insert_resource(Models(Connector::new(Catalog::default())))
            .insert_resource(scripts)
            .insert_resource(cfg)
            .init_resource::<ObservedHelpers>()
            .add_plugins((AgentPlugin, SessionLogPlugin))
            .add_plugins(AgentOrchestratorPlugin)
            .add_observer(route_helpers)
            .add_systems(AgentPass, refuse_worker_1.in_set(Stage::Gate));
        register_workspace_tools(&mut app);

        let unused_parent = MockCompletionModel::from_stream_turns([reply("unused")]);
        let conn = connect(&unused_parent).expect("builtin model");
        let choice = ModelChoice(conn.spec.reference());
        let parent = spawn_root(app.world_mut(), (conn, choice)).id();
        app.finish();
        app.update();

        let call = start_call(
            app.world_mut(),
            parent,
            (ORCHESTRATE, "wsf-1"),
            json!({ "task": "Queue must advance past worker spawn error" }),
        );
        run_until(&mut app, &wakes, |world| {
            world.get::<Outcome>(call).is_some()
                && world
                    .iter_entities()
                    .all(|e| !e.contains::<OrchestratorHelper>())
        });
        let (is_err, text) = outcome_render(&app, call);
        assert!(!is_err, "{text}");
        assert!(text.contains("2/3 succeeded"), "{text}");
        assert!(text.contains("W1"), "{text}");
        assert!(text.contains("Picked Out 2"), "{text}");
    }

    // Case B: Judge spawn refused at Gate -> returns raw worker outputs without hanging.
    {
        fn refuse_judge(mut reqs: Query<(&OrchestratorSpawn, &mut Decision), ReadyToStart>) {
            for (spawn, mut decision) in &mut reqs {
                if spawn.role == HelperRole::Judge {
                    decision.decide(Decider::plugin("test"), Resolution::refused("judge spawn blocked"));
                }
            }
        }

        let planner = MockCompletionModel::from_stream_turns([reply(
            r#"{
                "analysis": "One track.",
                "mode": "compete",
                "tasks": [{"title": "Solo", "style": "s", "guidelines": "g"}]
            }"#,
        )]);
        let mut scripts = HelperScripts::default();
        scripts.0.insert(HelperRole::Planner, planner);
        scripts.0.insert(
            HelperRole::Worker(0),
            MockCompletionModel::from_stream_turns([reply("Important worker output")]),
        );

        let store = MemoryStore::default();
        let (mut app, wakes) = app_on(&store);
        app.insert_resource(Models(Connector::new(Catalog::default())))
            .insert_resource(scripts)
            .init_resource::<ObservedHelpers>()
            .add_plugins((AgentPlugin, SessionLogPlugin))
            .add_plugins(AgentOrchestratorPlugin)
            .add_observer(route_helpers)
            .add_systems(AgentPass, refuse_judge.in_set(Stage::Gate));
        register_workspace_tools(&mut app);

        let unused_parent = MockCompletionModel::from_stream_turns([reply("unused")]);
        let conn = connect(&unused_parent).expect("builtin model");
        let choice = ModelChoice(conn.spec.reference());
        let parent = spawn_root(app.world_mut(), (conn, choice)).id();
        app.finish();
        app.update();

        let call = start_call(
            app.world_mut(),
            parent,
            (ORCHESTRATE, "jsf-1"),
            json!({ "task": "Fallback on judge spawn refusal" }),
        );
        run_until(&mut app, &wakes, |world| {
            world.get::<Outcome>(call).is_some()
                && world
                    .iter_entities()
                    .all(|e| !e.contains::<OrchestratorHelper>())
        });
        let (is_err, text) = outcome_render(&app, call);
        assert!(!is_err, "{text}");
        assert!(text.contains("Judge step failed"), "{text}");
        assert!(text.contains("Important worker output"), "{text}");
    }

    // Case C: Review system flips Worker 0 spawn Outcome to Err AFTER SpawnedAgent was created ->
    // leaked helper entity must be retired cleanly.
    {
        fn flip_worker_outcome_in_review(
            mut reqs: Query<(&OrchestratorSpawn, &SpawnedAgent, &mut Outcome), ReadyToSettle>,
        ) {
            for (spawn, _, mut outcome) in &mut reqs {
                if spawn.role == HelperRole::Worker(0)
                    && let Some(res) = outcome.review()
                {
                    *res = Resolution::refused("rejected in review");
                }
            }
        }

        let planner = MockCompletionModel::from_stream_turns([reply(
            r#"{
                "analysis": "One track.",
                "mode": "compete",
                "tasks": [{"title": "Leaked", "style": "s", "guidelines": "g"}]
            }"#,
        )]);
        let mut scripts = HelperScripts::default();
        scripts.0.insert(HelperRole::Planner, planner);

        let store = MemoryStore::default();
        let (mut app, wakes) = app_on(&store);
        app.insert_resource(Models(Connector::new(Catalog::default())))
            .insert_resource(scripts)
            .init_resource::<ObservedHelpers>()
            .add_plugins((AgentPlugin, SessionLogPlugin))
            .add_plugins(AgentOrchestratorPlugin)
            .add_observer(route_helpers)
            .add_systems(
                AgentPass,
                flip_worker_outcome_in_review.in_set(Stage::Review),
            );
        register_workspace_tools(&mut app);

        let unused_parent = MockCompletionModel::from_stream_turns([reply("unused")]);
        let conn = connect(&unused_parent).expect("builtin model");
        let choice = ModelChoice(conn.spec.reference());
        let parent = spawn_root(app.world_mut(), (conn, choice)).id();
        app.finish();
        app.update();

        let call = start_call(
            app.world_mut(),
            parent,
            (ORCHESTRATE, "rev-1"),
            json!({ "task": "Retire spawned agent on review error" }),
        );
        run_until(&mut app, &wakes, |world| {
            let agent_count = world
                .iter_entities()
                .filter(|e| e.contains::<Agent>())
                .count();
            world.get::<Outcome>(call).is_some() && agent_count == 1
        });
        let (is_err, text) = outcome_render(&app, call);
        assert!(is_err, "{text}");
        assert!(text.contains("rejected in review"), "{text}");
    }
}

#[test]
fn zero_valued_config_completes_all_three_stages_and_truncates_worker_output_at_floor() {
    let planner = MockCompletionModel::from_stream_turns([reply(
        r#"{
            "analysis": "All-zero config test.",
            "mode": "compete",
            "tasks": [
                {"title": "T1", "style": "s1", "guidelines": "g1"},
                {"title": "T2", "style": "s2", "guidelines": "g2"}
            ]
        }"#,
    )]);
    // Emit > 1500 bytes of multi-byte UTF-8 so the 1024-byte floor triggers truncation safely.
    let big_utf8 = "Halo 🚀🔥 dunia — ".repeat(100);
    let worker0 = MockCompletionModel::from_stream_turns([reply(&big_utf8)]);
    let judge = MockCompletionModel::from_stream_turns([reply("All zero config worked.")]);
    let judge_handle = judge.clone();

    let mut scripts = HelperScripts::default();
    scripts.0.insert(HelperRole::Planner, planner);
    scripts.0.insert(HelperRole::Worker(0), worker0);
    scripts.0.insert(HelperRole::Judge, judge);

    let zero_cfg = OrchestratorConfig {
        max_concurrency: 0,
        max_workers: 0,
        planner_turn_limit: 0,
        worker_turn_limit: 0,
        judge_turn_limit: 0,
        max_worker_output_bytes: 0,
        ..Default::default()
    };

    let (mut app, wakes, parent) =
        build_test_app(scripts, Some(zero_cfg), ReasoningSetting::default(), true);
    let call = start_call(
        app.world_mut(),
        parent,
        (ORCHESTRATE, "zero-all-1"),
        json!({ "task": "Run full pipeline with all-zero config" }),
    );
    run_until(&mut app, &wakes, |world| {
        world.get::<Outcome>(call).is_some()
            && world
                .iter_entities()
                .all(|e| !e.contains::<OrchestratorHelper>())
    });

    let (is_err, text) = outcome_render(&app, call);
    assert!(!is_err, "all-zero config should clamp cleanly across all 3 stages: {text}");
    assert!(text.contains("workers: 1/1 succeeded"), "{text}");
    assert!(text.contains("All zero config worked."), "{text}");

    let judge_req = format!("{:?}", judge_handle.requests());
    assert!(
        judge_req.contains("[truncated]"),
        "max_worker_output_bytes=0 must clamp to floor and truncate oversized UTF-8 output"
    );
}

#[test]
fn superseded_spawn_request_transfers_ownership_and_completes_pipeline() {
    #[derive(Resource, Default)]
    struct SupersededOnce(bool);

    fn supersede_planner_once(
        reqs: Query<(Entity, &SpawnSubagent, &ForAgent, &OrchestratorSpawn), ReadyToStart>,
        mut done: ResMut<SupersededOnce>,
        mut commands: Commands,
    ) {
        if done.0 {
            return;
        }
        for (old, req, &ForAgent(parent), spawn) in &reqs {
            if spawn.role == HelperRole::Planner {
                done.0 = true;
                // Spawn successor WITHOUT manually copying `OrchestratorSpawn`:
                // `follow_successor::<OrchestratorSpawn>` must transfer it automatically.
                let successor = commands.spawn((req.clone(), ForAgent(parent))).id();
                commands.entity(old).insert(SupersededBy(successor));
            }
        }
    }

    let planner = MockCompletionModel::from_stream_turns([reply(
        r#"{
            "analysis": "Superseded planner worked.",
            "mode": "compete",
            "tasks": [{"title": "Track", "style": "s", "guidelines": "g"}]
        }"#,
    )]);
    let worker0 = MockCompletionModel::from_stream_turns([reply("Worker ok")]);
    let judge = MockCompletionModel::from_stream_turns([reply("Judge ok")]);

    let mut scripts = HelperScripts::default();
    scripts.0.insert(HelperRole::Planner, planner);
    scripts.0.insert(HelperRole::Worker(0), worker0);
    scripts.0.insert(HelperRole::Judge, judge);

    let store = MemoryStore::default();
    let (mut app, wakes) = app_on(&store);
    app.insert_resource(Models(Connector::new(Catalog::default())))
        .insert_resource(scripts)
        .init_resource::<ObservedHelpers>()
        .init_resource::<SupersededOnce>()
        .add_plugins((AgentPlugin, SessionLogPlugin))
        .add_plugins(AgentOrchestratorPlugin)
        .add_observer(route_helpers)
        .add_systems(AgentPass, supersede_planner_once.in_set(Stage::Gate));
    register_workspace_tools(&mut app);

    let unused_parent = MockCompletionModel::from_stream_turns([reply("unused")]);
    let conn = connect(&unused_parent).expect("builtin model");
    let choice = ModelChoice(conn.spec.reference());
    let parent = spawn_root(app.world_mut(), (conn, choice)).id();
    app.finish();
    app.update();

    let call = start_call(
        app.world_mut(),
        parent,
        (ORCHESTRATE, "sup-1"),
        json!({ "task": "Handle superseded spawn request" }),
    );
    run_until(&mut app, &wakes, |world| {
        world.get::<Outcome>(call).is_some()
            && world
                .iter_entities()
                .all(|e| !e.contains::<OrchestratorHelper>())
    });

    let (is_err, text) = outcome_render(&app, call);
    assert!(!is_err, "superseded spawn must transfer cleanly: {text}");
    assert!(text.contains("Judge ok"), "{text}");
}

#[test]
fn cancelling_job_before_spawn_request_settles_retires_in_flight_spawned_agent() {
    // Cancel the parent `orchestrate` call as soon as `spawn_requested` creates `SpawnedAgent`
    // while the `SpawnSubagent` request is still `Without<Settled>`.
    fn cancel_job_on_spawned_agent(
        added: On<Add<SpawnedAgent>>,
        spawns: Query<&OrchestratorSpawn, Without<Settled>>,
        mut calls: Query<&mut Decision, ToolCalls>,
    ) {
        let Ok(spawn) = spawns.get(added.entity) else {
            return;
        };
        if let Ok(mut decision) = calls.get_mut(spawn.job) {
            decision.decide(Decider::Person, Resolution::refused("cancelled mid-spawn"));
        }
    }

    let planner = MockCompletionModel::from_stream_turns([reply("should never run")]);
    let mut scripts = HelperScripts::default();
    scripts.0.insert(HelperRole::Planner, planner);

    let store = MemoryStore::default();
    let (mut app, wakes) = app_on(&store);
    app.insert_resource(Models(Connector::new(Catalog::default())))
        .insert_resource(scripts)
        .init_resource::<ObservedHelpers>()
        .add_plugins((AgentPlugin, SessionLogPlugin))
        .add_plugins(AgentOrchestratorPlugin)
        .add_observer(route_helpers)
        .add_observer(cancel_job_on_spawned_agent);
    register_workspace_tools(&mut app);

    let unused_parent = MockCompletionModel::from_stream_turns([reply("unused")]);
    let conn = connect(&unused_parent).expect("builtin model");
    let choice = ModelChoice(conn.spec.reference());
    let parent = spawn_root(app.world_mut(), (conn, choice)).id();
    app.finish();
    app.update();

    let call = start_call(
        app.world_mut(),
        parent,
        (ORCHESTRATE, "mid-spawn-cancel"),
        json!({ "task": "Cancel while SpawnedAgent is still unsettled" }),
    );
    run_until(&mut app, &wakes, |world| {
        let agent_count = world
            .iter_entities()
            .filter(|e| e.contains::<Agent>())
            .count();
        let open_spawns = world
            .iter_entities()
            .filter(|e| e.contains::<OrchestratorSpawn>())
            .count();
        world.get::<Outcome>(call).is_some() && agent_count == 1 && open_spawns == 0
    });
    let (is_err, text) = outcome_render(&app, call);
    assert!(is_err, "{text}");
    assert!(text.contains("cancelled mid-spawn"), "{text}");

    // Tick an extra frame to make sure no leaked helper starts via `send_briefs`.
    app.update();
    let remaining_agents = app
        .world()
        .iter_entities()
        .filter(|e| e.contains::<Agent>())
        .count();
    assert_eq!(
        remaining_agents, 1,
        "in-flight SpawnedAgent must be retired when parent job settles before spawn settles"
    );
}

#[test]
fn resolve_model_trims_blanks_and_prefers_prompt_arg_over_config() {
    assert_eq!(plan::resolve_model(None, None), None);
    assert_eq!(plan::resolve_model(Some("   "), Some("")), None);
    assert_eq!(
        plan::resolve_model(None, Some("  openai/gpt-5  ")),
        Some("openai/gpt-5".to_owned())
    );
    assert_eq!(
        plan::resolve_model(Some("   "), Some("anthropic/claude-sonnet-4")),
        Some("anthropic/claude-sonnet-4".to_owned())
    );
    assert_eq!(
        plan::resolve_model(Some("  google/gemini-2.5-pro "), Some("openai/gpt-5")),
        Some("google/gemini-2.5-pro".to_owned())
    );
}

#[test]
fn per_role_model_overrides_flow_from_args_and_config_to_spawn_requests() {
    #[derive(Resource, Default)]
    struct SeenModels(Vec<(HelperRole, Option<String>)>);

    fn record_spawn_model(
        added: On<Add<OrchestratorSpawn>>,
        spawns: Query<(&OrchestratorSpawn, &SpawnSubagent)>,
        mut seen: ResMut<SeenModels>,
    ) {
        if let Ok((spawn, request)) = spawns.get(added.entity) {
            seen.0.push((spawn.role, request.model.clone()));
        }
    }

    let planner = MockCompletionModel::from_stream_turns([reply(
        r#"{"analysis":"split","mode":"compete","tasks":[{"title":"A","style":"a","guidelines":"g"},{"title":"B","style":"b","guidelines":"g"}]}"#,
    )]);
    let mut scripts = HelperScripts::default();
    scripts.0.insert(HelperRole::Planner, planner);
    scripts.0.insert(
        HelperRole::Worker(0),
        MockCompletionModel::from_stream_turns([reply("A done")]),
    );
    scripts.0.insert(
        HelperRole::Worker(1),
        MockCompletionModel::from_stream_turns([reply("B done")]),
    );
    scripts.0.insert(
        HelperRole::Judge,
        MockCompletionModel::from_stream_turns([reply("Judge verdict")]),
    );

    let store = MemoryStore::default();
    let (mut app, wakes) = app_on(&store);
    app.insert_resource(Models(Connector::new(Catalog::default())))
        .insert_resource(scripts)
        .init_resource::<ObservedHelpers>()
        .init_resource::<SeenModels>()
        .add_plugins((AgentPlugin, SessionLogPlugin))
        .add_plugins(AgentOrchestratorPlugin)
        .add_observer(record_spawn_model)
        .add_observer(route_helpers);
    register_workspace_tools(&mut app);

    // Override config defaults AFTER plugin init.
    let mut cfg = app.world_mut().resource_mut::<OrchestratorConfig>();
    cfg.planner_model = Some("cfg/planner-default".to_owned());
    cfg.worker_model = Some("cfg/worker-default".to_owned());
    cfg.judge_model = Some("cfg/judge-default".to_owned());

    let unused_parent = MockCompletionModel::from_stream_turns([reply("unused")]);
    let conn = connect(&unused_parent).expect("builtin model");
    let choice = ModelChoice(conn.spec.reference());
    let parent = spawn_root(app.world_mut(), (conn, choice)).id();
    app.finish();
    app.update();

    let call = start_call(
        app.world_mut(),
        parent,
        (ORCHESTRATE, "model-overrides"),
        json!({
            "task": "Verify per-stage models",
            "mode": "compete",
            "planner_model": "arg/planner-override",
            "judge_model": "   "
        }),
    );

    // In unit tests without registered catalog providers, `spawn_requested` fails
    // on unknown model names; verify Planner received the override immediately.
    run_until(&mut app, &wakes, |world| {
        world.get::<Outcome>(call).is_some()
            || !world.resource::<SeenModels>().0.is_empty()
    });

    let seen = &app.world().resource::<SeenModels>().0;
    assert!(
        seen.contains(&(HelperRole::Planner, Some("arg/planner-override".to_owned()))),
        "expected prompt arg to override config planner_model, saw: {seen:?}"
    );

    // Also verify Worker and Judge resolution directly via OrchestrationJob::role_model.
    let job = OrchestrationJob {
        parent,
        task: "Check".to_owned(),
        requested_mode: RequestedMode::Compete,
        effective_mode: EffectiveMode::Compete,
        explicit_approaches: Vec::new(),
        target_max_workers: 2,
        concurrency: 2,
        planner_turn_limit: 2,
        worker_turn_limit: 2,
        judge_turn_limit: 2,
        planner_model: plan::resolve_model(
            Some("arg/planner-override"),
            Some("cfg/planner-default"),
        ),
        worker_model: plan::resolve_model(None, Some("cfg/worker-default")),
        judge_model: plan::resolve_model(Some("   "), Some("cfg/judge-default")),
        max_worker_output_bytes: 1024,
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
    assert_eq!(job.role_model(HelperRole::Planner), Some("arg/planner-override"));
    assert_eq!(job.role_model(HelperRole::Worker(0)), Some("cfg/worker-default"));
    assert_eq!(job.role_model(HelperRole::Judge), Some("cfg/judge-default"));
}
