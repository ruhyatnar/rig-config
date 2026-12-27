# Agent Orchestrator Plugin for `rig` — Design Document

**Date:** 2026-12-25
**Target:** `rig` agent v0.47.2 (`RIG_HOME = ~/.rig`), plugin crate at `~/.rig/plugins/agent_orchestrator`
**Reference:** `https://github.com/0xPlaygrounds/rig/tree/main/examples/agent_orchestrator`

---

## 1. Intent & Why

Bring the three-stage agent orchestration pattern from `0xPlaygrounds/rig`'s `examples/agent_orchestrator` (**Planner/Classifier → Workers → Judge/Synthesizer**) natively into the user's `rig` CLI coding agent as a Bevy plugin.

Running this as a native `rig` plugin (rather than a standalone Rust binary using `OpenAI::from_env()`) solves four practical needs:
1. **Zero-friction activation:** Works automatically inside normal prompts when a task genuinely benefits from orchestration—no mandatory slash command—and also responds when the user explicitly requests orchestration in a prompt.
2. **Automatic model & effort inheritance:** Every orchestrator helper (Planner, Workers, Judge) automatically inherits the parent agent's active `ModelChoice`, `Connection` (including `rig-bridge` models such as `antigravity/*`, `claude-code/*`, `codex/*`), and `ReasoningSetting` (effort) via `rig_basics::subagents::SpawnSubagent`.
3. **Real tool access for workers:** Unlike the text-only SDK example, workers receive permission to use the parent agent's tools (workspace coding tools, `lsp_diagnostics`, MCP tools, etc.) so orchestration works on real coding, research, and analysis tasks.
4. **Clean coexistence with `claude_compat`:** Runs cleanly alongside `~/.rig/plugins/claude_compat` (`GuardPlugin`, `SecurityGuidancePlugin`, `LspPlugin`) with zero Bevy `stage_conflicts`, while preserving `GuardPlugin`'s secret-file blocking and risky-shell confirmation protections for workers.

---

## 2. Goals, Non-Goals, and Anti-Goals

### Goals
- **Automatic & explicit triggering without slash commands:** Main agent automatically invokes `orchestrate` on complex/multi-approach tasks or whenever the user explicitly asks for orchestration in their prompt.
- **Structured 3-stage pipeline:**
  1. **Planner** analyzes the task and outputs a structured JSON plan (`OrchestrationPlan`) with an execution mode (`compete` or `decompose`) and 2–4 worker assignments.
  2. **Workers** execute concurrently (up to `max_concurrency`) as one-shot helper subagents inheriting the parent's model, effort, environment, and tool permissions.
  3. **Judge** evaluates all worker outputs (with read-only verification tools), selects the winning approach or synthesizes the combined subtask results with reasoning, and returns the final report to the main agent.
- **Safe parallel execution:** Prevent parallel competing workers from overwriting each other's files, prevent recursive orchestration loops, enforce per-stage model-call limits, support clean cancellation (`Esc`), and retire orphaned helpers after session restarts.
- **Live TUI progress:** Show current phase/worker tally in `rig-tui`'s status line (`orchestrate: planning`, `orchestrate: workers 1/3`, `orchestrate: judging`) behind a default `tui` cargo feature.
- **Sensible defaults with optional TOML tuning:** Works immediately with zero config, while supporting optional `[agent_orchestrator]` settings in `~/.rig/settings.toml`.

### Non-Goals
- No mandatory slash command (e.g., `/orchestrate` is not required to trigger orchestration).
- No pre-turn `Incoming` interceptor that runs an extra classifier LLM call on every user message.
- No standalone CLI binary or custom provider HTTP/API-key handling.
- No bypassing `claude_compat::GuardPlugin` (secret-file blocking and risky-shell approval prompts remain enforced for all helpers).
- No nested/recursive orchestration (workers cannot spawn further `orchestrate` or `task` trees).

### Anti-Goals
- Triggering orchestration on trivial prompts (simple questions, quick single-file edits), adding wasted latency and cost.
- Parallel `compete` workers clobbering the same files on disk simultaneously.
- Unbounded recursion or runaway helper turns with no model-call cap.
- Conflicting with `claude_compat` in Bevy's `AgentPass` stages or failing `rig plugin check --build`.
- Dropping completed worker output if the Judge step errors, or leaving orphaned helpers running after cancellation/restart.

---

## 3. Constraints

- **Platform & versions:** `rig` v0.47.2, Rust edition `2024`. Direct dependencies: `rig-harness = "0.47.2"`, `rig-basics = { version = "0.47.2", default-features = false }`, `rig-tui = { version = "0.47.2", optional = true }` (enabled via default feature `tui`), `bevy_ecs = { version = "0.20", default-features = false }`, `bevy_reflect = { version = "0.20", default-features = false }`, `schemars = "1"`, `serde = { version = "1", features = ["derive"] }`, `serde_json = "1"`.
- **Crate layout & registration:** Plugin crate at `~/.rig/plugins/agent_orchestrator` (its own `[workspace]`, matching `~/.rig/plugins/claude_compat`), registered in `~/.rig/settings.toml` under `[[plugins.extra]]` with `plugin = "agent_orchestrator::AgentOrchestratorPlugin"`.
- **Plugin dependency loading:** Must load `SubagentsPlugin` inside `Plugin::build` via `rig_harness::load::<rig_basics::subagents::SubagentsPlugin>(app, "rig-basics", "")`.
- **Stage compatibility with `claude_compat`:**
  - `claude_compat::GuardPlugin` runs in `AgentPass` `.after(GateSystems::After).before(ApprovalSystems)` on `(ReadyToStart, ToolCalls)`.
  - `claude_compat::SecurityGuidancePlugin` and `LspPlugin` run in `ReviewSystems::Edit` on `(ReadyToSettle, ToolCalls)`.
  - `agent_orchestrator` MUST NOT mutate `Outcome` in `ReviewSystems::Edit` on tool calls. Its own `AgentPass` systems MUST live inside a public `SystemSet` (`OrchestratorSystems`).
- **Verification gates:** Must pass `cargo test` in `~/.rig/plugins/agent_orchestrator` (including `rig_harness::stage_conflicts` checks) and `rig plugin check --build` in `RIG_HOME` with both `claude_compat` and `agent_orchestrator` active.

---

## 4. Approaches Considered

| Approach | Summary | Trade-offs | Decision |
|---|---|---|---|
| **1. Open Tool `orchestrate` + Scoped System Prompt Guidance** | Register open tool `orchestrate` running a 3-stage ECS state machine via `SpawnSubagent::helper(...).once()`, plus a `SectionOf`-scoped `PromptSection` teaching eligible agents when to invoke it automatically or on explicit prompt request. | Zero overhead on simple messages; strict 3-stage pipeline with progress bar, concurrency/turn caps, and clean main-agent context; cancellable with `Esc`. Automatic triggering relies on the main agent following system prompt guidance. | **Selected** (user choice) |
| **2. Pre-Turn `Incoming` Router Interceptor** | Intercept every user message before the main agent runs and execute a classifier helper first to decide whether to run orchestration. | System-level deterministic routing, but adds an extra LLM call and noticeable latency on *every* user message including simple chat; awkward UX in multi-turn conversations. | Rejected |
| **3. Prompt-Only Guidance over `SubagentsPlugin`** | Add only a `PromptSection` instructing the main agent to call built-in `task`/`wait` to mimic planner → workers → judge. | Minimal code, but does not enforce structured 3-stage execution, provides no dedicated anti-recursion/turn-limit/progress support, and bloats main-agent context with raw worker outputs. | Rejected |

---

## 5. Detailed Design

### 5.1 Plugin Registration & Configuration

**Public plugin type:** `agent_orchestrator::AgentOrchestratorPlugin` (`#[derive(Default)]`).

**Public `SystemSet`:**
```rust
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OrchestratorSystems {
    /// Prepare: enforces per-helper model-call limits before a model call is sent.
    Prepare,
}
```
*(No `Gate` system is needed if tool permissions are enforced by the `ToolAccess` granted to each helper at spawn time via `SpawnSubagent.tools` — cleaner and guarantees zero Gate conflict with `claude_compat::GuardPlugin`!)*

**Optional settings (`[agent_orchestrator]` in `~/.rig/settings.toml`):**
```rust
#[derive(Resource, Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OrchestratorConfig {
    /// Max workers running concurrently (default: 3).
    pub max_concurrency: usize,
    /// Max workers planned for a single job (default: 4).
    pub max_workers: usize,
    /// Max model calls allowed for the planner helper (default: 6).
    pub planner_turn_limit: usize,
    /// Max model calls allowed per worker helper (default: 20).
    pub worker_turn_limit: usize,
    /// Max model calls allowed for the judge helper (default: 8).
    pub judge_turn_limit: usize,
    /// Per-worker output byte cap sent to the judge (default: 32 * 1024).
    pub max_worker_output_bytes: usize,
}
```
All numeric limits are clamped to at least `1` when used so invalid `0` values in user config cannot stall a job.

### 5.2 Automatic & Explicit Triggering (`PromptSection`)

- An `On<Add<Agent>>` observer checks whether the newly created (or restored) agent:
  1. Is a root agent (`Without<SpawnedBy>`) — regular `task` subagents and helper agents (which have `SpawnedBy`) do NOT receive `<agent_orchestrator>` and cannot call `orchestrate`, preventing nested fan-out bombs and cross-job workspace races *(our call: forked root sessions via `Origin::Like` keep no `SpawnedBy` so they still work)*, AND
  2. Has `orchestrate` allowed in its `ToolAccess` (`access.keeps(ORCHESTRATE)`).
- For qualifying agents, spawn a scoped `PromptSection` with `SectionOf(agent)`, `order: PromptSection::ORDER_PROJECT + 15`, `tag: "agent_orchestrator"`.
- **Prompt guidance rules (concise, static text for prompt-cache friendliness):**
  - **Explicit trigger:** Whenever the user explicitly asks to orchestrate, use the orchestrator, or compare multiple approaches, call `orchestrate`.
  - **Automatic trigger:** Without waiting for a slash command, call `orchestrate` when the task genuinely benefits from structured multi-perspective or parallel execution—such as open-ended architecture/design/writing tasks where comparing 2–3 distinct approaches and judging the best improves quality (`mode: "compete"` or `"auto"`), or complex multi-part tasks that split cleanly into 2–4 independent workstreams (`mode: "decompose"` or `"auto"`).
  - **Skip orchestration:** Do NOT call `orchestrate` for simple questions, quick single-file edits, straightforward debugging, or short follow-up replies.
  - **Self-contained brief:** Always put all relevant context, file paths, constraints, and acceptance criteria into `task`, because helper agents do not see prior conversation turns.
  - **Post-result action:** After `orchestrate` returns the Judge's decision/synthesis, present the final result clearly—and in `compete` mode, apply the chosen changes to the workspace if the user's request called for file modifications.

### 5.3 Tool Contract: `orchestrate`

Registered via `app.add_open_tool("orchestrate", DESCRIPTION, ToolOptions { footprint: Some(Touches::Writes(Scope::Anything)) }, on_orchestrate)`.

```rust
#[derive(Deserialize, JsonSchema, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum RequestedMode {
    #[default]
    Auto,
    Compete,
    Decompose,
}

#[derive(Deserialize, JsonSchema, Debug)]
#[serde(deny_unknown_fields)]
pub struct OrchestrateArgs {
    /// Complete, self-contained task description including context, constraints, and goals.
    pub task: String,
    /// Execution strategy: `auto` (planner chooses), `compete` (2-3 distinct approaches
    /// evaluated by a judge), or `decompose` (2-4 independent parallel subtasks synthesized).
    #[serde(default)]
    pub mode: RequestedMode,
    /// Optional explicit approaches or subtasks to use instead of inventing from scratch.
    #[serde(default)]
    pub approaches: Option<Vec<String>>,
    /// Maximum number of parallel workers to plan for this job (default: 3, capped by settings).
    #[serde(default)]
    pub max_workers: Option<usize>,
}
```

**Validation on call start (`on_orchestrate`):**
- Refuse immediately (`Outcome::refused`) if `called.agent` has `SpawnedBy` (only root agents may invoke `orchestrate`; spawned `task` subagents and helpers are refused so nested orchestration cannot happen).
- Refuse immediately (`Outcome::refused`) if `task.trim().is_empty()`.
- Clean `approaches` by trimming and dropping blank entries; treat an all-blank list as `None`.
- Compute `target_max_workers`: if `args.max_workers` is `Some(n)`, use `n`; else if `approaches` is non-empty, use `approaches.len()`; else default to `3` — then clamp to `1..=config.max_workers.max(1)` *(our call: avoids silently dropping a 4th explicit approach when `config.max_workers >= 4`)*.
- Compute `concurrency = config.max_concurrency.max(1)`.

### 5.4 Model, Effort, and Tool Permissions

- **Model & Effort:** Every `SpawnSubagent::helper(title).brief(text).once()` leaves `model: None` and `effort: None`. `rig-ecs`'s `Spawner::spawn` automatically inherits the parent agent's `ModelChoice`, `Connection`, `ReasoningSetting`, and `Environment`/`WorkDir`.
- **Tool sets** are snapshotted from the parent agent's `ToolAccess` intersected with currently registered `ToolDef` entities at `on_orchestrate` time:
  - **Anti-recursion blocklist (excluded from ALL helpers):** `orchestrate`, `task`, `message`, `wait`.
  - **Read-only tool set (Planner & Judge):** Tools in the parent's access (minus blocklist) where `def.0.annotations.read_only_hint == Some(true)` OR the tool name is in known read-only names (`"read"`, `"lsp_diagnostics"`). Never includes `edit`, `write`, `delete`, or `shell`.
  - **Decompose worker tool set (Full parent tools):** ALL tools in the parent's access minus the anti-recursion blocklist (`read`, `edit`, `write`, `shell`, `lsp_diagnostics`, MCP tools, etc.).
  - **Compete worker tool set (Non-clobbering tools):** ALL tools in the parent's access minus the anti-recursion blocklist AND minus direct file-mutating tools (`edit`, `write`, `delete`). Compete workers CAN still use `read`, `shell` (for inspection/tests/commands), `lsp_diagnostics`, and MCP tools, while being prevented from racing on file writes; their role prompt directs them not to mutate workspace files on disk and instead output concrete solutions/patches for the Judge.
  - **`claude_compat::GuardPlugin` interaction:** No extra approval gating is added by `agent_orchestrator`. Normal tools run immediately; `GuardPlugin`'s secret-file blocking (`.env`, `*.key`, `secrets/`, etc.) and risky-shell confirmation (`git push`, `git reset --hard`, publish/deploy) continue to apply to every helper automatically.

*(Builder note: If `parent` has zero tools in a minimal test environment, pass `Some(vec![])` cleanly without failing spawn.)*

### 5.5 Three-Stage ECS State Machine

Attached to the `orchestrate` tool-call entity as `OrchestrationJob`:

```
  ToolCalled<OrchestrateArgs>
        │
        ▼
  [Phase::Planning] ── spawns 1 Planner helper (read-only tools)
        │
        ├── Planner failed/stopped ──► Refuse `orchestrate` call with error
        │
        ├── Planner answered ──► Parse OrchestrationPlan JSON
        │                        (strip fences / extract JSON; fallback plan if malformed)
        ▼
  [Phase::Working] ── queues 1..=target_max_workers WorkerTasks
        │             runs up to `concurrency` Worker helpers in parallel
        │             (full tools in `decompose`, non-file-mutating tools in `compete`)
        │
        ├── All workers failed ──► Refuse `orchestrate` call with per-worker error tally
        │
        ├── ≥1 worker succeeded ──► Transition once running == 0 && queue.is_empty()
        ▼
  [Phase::Judging] ── spawns 1 Judge helper (read-only tools)
        │             receives original task, mode, planner analysis, all worker outputs
        │
        ├── Judge answered ──► Succeed `orchestrate` call with header + Judge verdict/synthesis
        └── Judge failed   ──► Succeed `orchestrate` call with fallback raw worker report + warning
```

#### Stage 1: Planner JSON Contract & Resilient Parsing
When `args.approaches` is provided *(our call: prompt seed + fallback)*, the Planner brief includes those explicit approaches/subtasks and instructs the Planner to expand each one into a structured `{ title, style, guidelines }` task entry (keeping the user's tracks intact) while still providing `analysis` and resolving `mode` (when `auto`). Valid Planner JSON is trusted; raw `args.approaches` is substituted directly only if Planner JSON parsing fails or yields 0 tasks.

Planner is instructed to return a single JSON object (no surrounding prose, though parser tolerates fences/prose):
```json
{
  "analysis": "Brief explanation of the task and why this breakdown/mode fits.",
  "mode": "compete",
  "tasks": [
    {
      "title": "Short worker title",
      "style": "Formal / architectural / module-A",
      "guidelines": "Specific instructions, approach angle, or file scope for this worker."
    }
  ]
}
```
- **Parser strategy:**
  1. Try `serde_json::from_str::<RawPlan>(trimmed)`.
  2. If that fails, strip triple-backtick code fences (e.g. ```` ```json ... ``` ````) and retry.
  3. If that fails, scan for the outermost balanced `{ ... }` JSON substring (respecting string literals and escapes) and retry.
  4. Validate: keep tasks with non-empty `guidelines` or `style` or `title` (filling defaults for missing non-critical fields), deduplicate/truncate to `target_max_workers`.
  5. **Fallback when JSON is unparseable or yields 0 tasks:**
     - If `args.approaches` was provided: create one `WorkerTask` per approach (up to `target_max_workers`).
     - Otherwise: create 2 default approaches (`"Pragmatic / direct approach"` and `"Structured / thorough alternative"`), and preserve the Planner's raw text snippet as `analysis` (noting fallback occurred).
  6. **Mode resolution:**
     - `RequestedMode::Compete` → `EffectiveMode::Compete`
     - `RequestedMode::Decompose` → `EffectiveMode::Decompose`
     - `RequestedMode::Auto` → Planner's `mode` (`"decompose"` → `Decompose`, otherwise `Compete`).

#### Stage 2: Workers
- Each worker receives a concise role `PromptSection` (`SectionOf(worker)`, `PromptSection::ORDER_ROLE`) explaining:
  - It is a one-shot worker helper executing one assigned track of an orchestrated task.
  - Mode-specific rule (`compete`: do not modify workspace files on disk; inspect/verify with available tools and return your complete proposed solution/code/diff for the Judge; `decompose`: complete your assigned subtask using available tools while staying strictly within your assigned scope and avoiding unrelated files).
  - Nobody answers questions mid-run; end with a clear, self-contained final report.
- Worker brief contains: Original task, Assigned title, Style/focus, Guidelines, and Planner analysis.
- Worker results are collected in deterministic original task index order (`0..total`) regardless of completion order, so the Judge always sees a stable, reproducible ordering.

#### Stage 3: Judge / Synthesizer
- Receives a Judge role `PromptSection` (`SectionOf(judge)`, `PromptSection::ORDER_ROLE`) plus a brief containing:
  - Original task & effective mode (`compete` vs `decompose`)
  - Planner analysis
  - Worker tally (`N of M succeeded`)
  - Each worker's index, title, style/focus, and output (UTF-8-safe truncation at `config.max_worker_output_bytes` with a truncation notice if exceeded) or failure reason.
- Judge instructions:
  - In **`compete`** mode: compare all candidate responses against the task requirements, verify concrete claims with read-only tools if relevant, pick the best approach (or synthesize the strongest combination if clearly superior), explain *why* concisely, and include the complete chosen solution.
  - In **`decompose`** mode: review all subtask outputs for completeness, consistency, and potential conflicts (verifying workspace files with read-only tools if helpful), flag any failed subtasks or gaps, and present one unified final report.
- Final `orchestrate` tool output format:
  - Compact header: `Orchestration complete (mode: <mode>, workers: <ok>/<total> succeeded)` (+ failed worker summary if any, + note if planner fallback was used)
  - Followed by the Judge's full response (or raw worker report + judge-failure note if Judge failed).

### 5.6 ECS Components, Lifecycle, Limits & TUI Progress

Following the proven patterns in `0xPlaygrounds/rig`'s `corpus/base/src/map_reduce.rs`:
- **Relationships:**
  - `HelperOf(pub Entity)` on each helper agent → `#[relationship(relationship_target = Helpers)]` on `OrchestrationJob`.
  - `OrchestratorSpawn { job: Entity, role: HelperRole }` on each `SpawnSubagent` request entity (child of `job` via `ChildOf(job)`).
- **Per-helper tracking:**
  - `OrchestratorHelper { role: HelperRole, model_calls: usize, turn_limit: usize }` where `HelperRole` is `Planner | Worker(usize) | Judge`.
  - `WasOrchestratorHelper` (`#[derive(Component, Reflect, Default)]`, `#[reflect(Component, Saved(Never), Default)]`) registered via `app.keeps_saved::<WasOrchestratorHelper>()`.
- **Turn limit system (`OrchestratorSystems::Prepare` in `Stage::Prepare`):**
  - Queries `(&ForAgent, &CallOf)` with `(Added<Admitted>, ModelCalls, With<TurnCall>)`.
  - Increments `helper.model_calls`; if `helper.model_calls > helper.turn_limit`, inserts `TurnOutcome::Failed(TurnFailure::final_failure(...))` on the turn entity before the model call starts.
- **Cancellation (`on_job_end` observer on `On<Add<Settled>>` for `OrchestrationJob`):**
  - Sets `job.finished = true`.
  - Triggers `Retire { entity }` for every helper in `Helpers`.
  - Despawns every unsettled child `OrchestratorSpawn` request entity.
  - In `on_spawned`, if `job.finished` is already true (or job missing), immediately `Retire` the newly spawned helper.
- **Orphan cleanup (`retire_orphans` in `Update.before(AgentLoop)`):**
  - Queries `Entity` with `(Added<WasOrchestratorHelper>, Without<HelperOf>)` and triggers `Retire` so helpers restored from an interrupted session never keep running unsupervised.
- **TUI status progress (`#[cfg(feature = "tui")]`, `PostUpdate` in `rig_tui::StatusSystems::Show`):**
  - Uses `StatusItem::new("orchestrator", Side::Left, 66, 14)` (next to `subagents` at 60 and `map-reduce` at 65):
    - Planning: `"orchestrate: planning"`
    - Working: `"orchestrate: workers <done>/<total>"`
    - Judging: `"orchestrate: judging"`
    - Finished: `""` (cleared)

---

## 6. Decisions Made & What's Left to the Builder

### Decisions Locked In
- Native `rig` plugin crate at `~/.rig/plugins/agent_orchestrator`, registered in `~/.rig/settings.toml`.
- Activation via open tool `orchestrate` + scoped `PromptSection` (no mandatory slash command, no pre-turn `Incoming` interceptor).
- Automatic inheritance of parent model, connection, and effort via `SpawnSubagent` (`model: None, effort: None`).
- Full parent tools for `decompose` workers; non-file-mutating parent tools (`edit`/`write`/`delete` excluded) for `compete` workers; read-only tools for Planner & Judge; anti-recursion exclusion (`orchestrate`, `task`, `message`, `wait`) for all helpers.
- `claude_compat::GuardPlugin` remains active and untouched for all helpers.

### Decisions Made as Our Call (for Review)
- **`args.approaches` semantics:** Acts as a prompt seed for the Planner (expanded into structured `{ title, style, guidelines }` + `analysis` + `mode` resolution) and as direct fallback tasks if Planner JSON is malformed/empty. When `args.max_workers` is omitted and `approaches` is non-empty, `target_max_workers` defaults to `approaches.len()` clamped to `1..=config.max_workers` (instead of silently capping at 3).
- **Root-agent-only scope:** Only root agents (`Without<SpawnedBy>`, including forked root conversations) receive `<agent_orchestrator>` and may invoke `orchestrate`; spawned `task` subagents and helpers are refused in `on_orchestrate` to prevent nested fan-out and overlapping workspace writes without adding extra `Stage::Prepare` systems.
- **Compete vs. Decompose write safety:** `decompose` workers get full parent tools (`read`, `edit`, `write`, `shell`, `lsp_diagnostics`, MCP tools minus anti-recursion tools); `compete` workers omit direct file-mutating tools (`edit`, `write`, `delete`) so parallel competing approaches cannot clobber each other's files while still allowing `read`, `shell`, `lsp_diagnostics`, and MCP tools.

### Left to the Builder
- Internal module organization inside `~/.rig/plugins/agent_orchestrator/src/` (e.g., splitting `lib.rs`, `plan.rs`, `prompts.rs`, `tests.rs` cleanly).
- Exact prompt wording for Planner, Worker, Judge, and `<agent_orchestrator>` guidance (following the behavioral rules above).
- Exact test harness helper utilities copied/adapted for scripted `MockCompletionModel` tests.

---

## 7. Verification Plan

1. **Unit tests (`cargo test`):**
   - Planner JSON parsing (raw, fenced, prose-wrapped, malformed fallback, `approaches` fallback & `target_max_workers` sizing, clamping, mode resolution).
   - Tool set filtering (anti-recursion exclusion, read-only filter including `read` and `lsp_diagnostics`, `compete` vs `decompose` worker sets).
   - UTF-8-safe output truncation & formatting.
2. **ECS integration tests (`cargo test`):**
   - Full 3-stage pipeline (`Planner → 2 parallel Workers → Judge → settled tool result`) verifying model/effort inheritance and tool availability.
   - Malformed planner JSON falls back cleanly (including `approaches` fallback) and still completes workers + judge.
   - Partial worker failure delivers successful result + failure tally to Judge; total worker failure refuses without spawning Judge.
   - Judge failure falls back to returning successful worker outputs instead of losing completed work.
   - Turn limit terminates runaway helper cleanly.
   - Cancelling/settling the `orchestrate` call early retires running helpers and cancels pending spawns.
   - Scoped `PromptSection` attaches only to root agents (`Without<SpawnedBy>`) with `orchestrate` access, and `on_orchestrate` refuses calls from spawned `task` subagents.
   - `rig_harness::stage_conflicts(&app)` returns empty when `AgentOrchestratorPlugin` is loaded alongside `SubagentsPlugin` and `ApprovalPlugin` (simulating `claude_compat`'s stage footprint).
3. **Host integration verification:**
   - Register plugin in `~/.rig/settings.toml` and run `rig plugin check --build` to confirm zero stage conflicts and a clean full `rig` binary build with both `claude_compat` and `agent_orchestrator` enabled.
   - Run `rig plugin list` to confirm `agent_orchestrator::AgentOrchestratorPlugin` is listed and `on`.
