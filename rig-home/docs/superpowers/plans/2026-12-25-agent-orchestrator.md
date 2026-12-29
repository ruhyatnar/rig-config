# Agent Orchestrator Plugin Implementation Plan

> **Status (2026-12-29):** Diselesaikan dan diverifikasi pada commit `691974f`: `rig plugin check --build`, `cargo test`, `cargo test --no-default-features`, dan `cargo clippy` lulus. Catatan: path absolut di bawah (`/home/ruhyatnar/...`) adalah path mesin asal, dan checklist `- [ ]` di bawah tidak diperbarui. Bagian "not a git repository" pada Global Constraints sudah tidak berlaku; repo ini kini git.

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build and register the `agent_orchestrator` Bevy plugin crate in `~/.rig/plugins/agent_orchestrator`, bringing `0xPlaygrounds/rig`'s 3-stage orchestration pattern (Planner → Parallel Workers → Judge) natively into `rig` v0.47.2 with automatic + prompt-triggered activation, automatic model/effort/tool inheritance, and zero conflicts with `claude_compat`.

**Architecture:** One standalone workspace crate at `~/.rig/plugins/agent_orchestrator` split into three focused modules: `src/plan.rs` (pure data models, resilient JSON extraction/fallback, tool-set filtering, UTF-8-safe truncation & output formatting), `src/prompts.rs` (static prompts and deterministic brief builders), and `src/lib.rs` (Bevy ECS `AgentOrchestratorPlugin` driving the `Planning → Working → Judging` state machine on `orchestrate` tool calls via `SpawnSubagent::helper(...).once()`, plus root-only `<agent_orchestrator>` prompt guidance, turn limits, cancellation/orphan cleanup, and optional TUI status line progress), verified by `src/tests.rs` and `rig plugin check --build`.

**Tech Stack:** Rust (edition 2024), `rig-harness = "0.47.2"`, `rig-basics = "0.47.2"`, `rig-tui = "0.47.2"` (optional, default feature `tui`), `bevy_ecs = "0.20"`, `bevy_reflect = "0.20"`, `schemars = "1"`, `serde = "1"`, `serde_json = "1"`, dev-only `rig-core = { version = "0.47.2", features = ["test-utils"] }` and `rig-memory = "0.47.2"`.

**Spec:** `/home/ruhyatnar/.rig/docs/superpowers/specs/2026-12-25-agent-orchestrator-design.md`

## Global Constraints

- Target environment: `rig` v0.47.2, Rust edition `2024`, `RIG_HOME = /home/ruhyatnar/.rig` (not a git repository; skip git commits).
- Crate path: `/home/ruhyatnar/.rig/plugins/agent_orchestrator` with its own `[workspace]`, registered in `/home/ruhyatnar/.rig/settings.toml` under `[[plugins.extra]]` with `plugin = "agent_orchestrator::AgentOrchestratorPlugin"`.
- Must load `SubagentsPlugin` in `Plugin::build` via `rig_harness::load::<rig_basics::subagents::SubagentsPlugin>(app, "rig-basics", "")`.
- Must NOT mutate `Outcome` in `ReviewSystems::Edit` on tool calls (owned by `claude_compat`'s `SecurityGuidanceSystems` and `LspReviewSystems`).
- Own `AgentPass` systems must be grouped inside public `OrchestratorSystems` (`#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]`).
- Must compile and pass `cargo test` both with default features (`tui`) and `--no-default-features`, AND pass `rig plugin check --build` alongside `claude_compat` with zero `stage_conflicts`.

## Review Focus

- **UTF-8 multi-byte truncation:** Worker output containing multi-byte UTF-8 (emoji, Indonesian/CJK) truncated at `max_worker_output_bytes` must never panic on a mid-char slice boundary and must append a clear truncation notice (pinned in Task 1).
- **Braces/quotes inside Planner JSON strings:** Planner prose wrapping JSON whose string values contain `{`, `}`, or `\"` (e.g. Rust code snippets) must extract the complete outer JSON object instead of slicing prematurely (pinned in Task 1).
- **Zero-valued user config limits:** Setting `max_concurrency = 0`, `max_workers = 0`, `*_turn_limit = 0`, or `max_worker_output_bytes = 0` in `[agent_orchestrator]` must clamp safely (`>= 1` for counts/limits, sensible floor for output cap) instead of deadlocking the worker queue or immediately failing every helper (pinned in Task 1 & Task 3).
- **Helper spawn failure mid-pipeline:** If `SpawnSubagent` settles with `Err` (e.g. parent has no model or spawn refused) during Planning, Working, or Judging, `OrchestrationJob` must settle cleanly (refuse on Planner error, mark failed worker & advance on Worker error, fall back to raw worker report on Judge error) and never hang (pinned in Task 3).
- **Restored orphaned helper on session restart:** A helper restored with `WasOrchestratorHelper` and no `HelperOf` must be retired by `retire_orphans` before `AgentLoop` runs so it cannot continue executing unsupervised (pinned in Task 3).

---

### Task 1: Crate Scaffold + Planning, Parsing, Tool Filtering & Formatting (`Cargo.toml`, `src/plan.rs`)

**Files:**
- Create: `/home/ruhyatnar/.rig/plugins/agent_orchestrator/Cargo.toml`
- Create: `/home/ruhyatnar/.rig/plugins/agent_orchestrator/src/plan.rs`
- Create (minimal stub for compilation): `/home/ruhyatnar/.rig/plugins/agent_orchestrator/src/lib.rs`

**Interfaces:**
- Consumes: `serde`, `serde_json`, `schemars`, `rig_harness::rig_core::completion::ToolDefinition` (or `(name: &str, read_only_hint: Option<bool>)` slice so `plan.rs` stays pure and zero-ECS).
- Produces (consumed by Tasks 2 & 3):
  - `pub const ORCHESTRATE: &str = "orchestrate";`
  - `pub enum RequestedMode { Auto, Compete, Decompose }`
  - `pub enum EffectiveMode { Compete, Decompose }` (with `pub fn as_str(self) -> &'static str`)
  - `pub struct OrchestrateArgs { pub task: String, pub mode: RequestedMode, pub approaches: Option<Vec<String>>, pub max_workers: Option<usize> }`
  - `pub struct WorkerTask { pub title: String, pub style: String, pub guidelines: String }`
  - `pub struct ParsedPlan { pub analysis: String, pub mode: EffectiveMode, pub tasks: Vec<WorkerTask>, pub used_fallback: bool }`
  - `pub struct ToolSets { pub read_only: Vec<String>, pub compete_worker: Vec<String>, pub decompose_worker: Vec<String> }`
  - `pub struct WorkerOutcomeRecord { pub index: usize, pub title: String, pub style: String, pub outcome: Result<String, String> }`
  - `pub fn clean_approaches(raw: Option<&[String]>) -> Vec<String>`
  - `pub fn compute_target_max_workers(requested: Option<usize>, explicit_approaches: usize, config_max_workers: usize) -> usize`
  - `pub fn parse_plan(raw: &str, requested_mode: RequestedMode, explicit_approaches: &[String], max_workers: usize) -> ParsedPlan`
  - `pub fn build_tool_sets<'a>(available: impl IntoIterator<Item = (&'a str, Option<bool>)>) -> ToolSets`
  - `pub fn truncate_utf8(text: &str, max_bytes: usize) -> String`
  - `pub fn format_worker_tally(results: &[WorkerOutcomeRecord]) -> String`
  - `pub fn format_final_output(mode: EffectiveMode, results: &[WorkerOutcomeRecord], used_fallback: bool, judge_text: &str) -> String`
  - `pub fn format_judge_failure_output(mode: EffectiveMode, results: &[WorkerOutcomeRecord], used_fallback: bool, judge_error: &str, max_worker_bytes: usize) -> String`

- [ ] **Step 1: Create `Cargo.toml` and minimal `src/lib.rs` declaring `pub mod plan;`**

Create `/home/ruhyatnar/.rig/plugins/agent_orchestrator/Cargo.toml`:
```toml
[package]
name = "agent_orchestrator"
version = "0.1.0"
edition = "2024"
publish = false

# Standalone workspace so `rig build` and `/reload` depend on it cleanly from RIG_HOME.
[workspace]

[features]
default = ["tui"]
tui = ["dep:rig-tui"]

[dependencies]
rig-harness = "0.47.2"
rig-basics = { version = "0.47.2", default-features = false }
rig-tui = { version = "0.47.2", optional = true }
bevy_ecs = { version = "0.20", default-features = false }
bevy_reflect = { version = "0.20", default-features = false }
schemars = "1"
serde = { version = "1", features = ["derive"] }
serde_json = "1"

[dev-dependencies]
rig-core = { version = "0.47.2", features = ["test-utils"] }
rig-memory = "0.47.2"
```
Create `/home/ruhyatnar/.rig/plugins/agent_orchestrator/src/lib.rs` with `pub mod plan;`.

- [ ] **Step 2: Write unit tests in `src/plan.rs` first (TDD)**

Add `#[cfg(test)] mod tests` in `src/plan.rs` pinning every pure contract and Review Focus item:
1. `parses_raw_and_fenced_planner_json`: parses raw JSON and ```` ```json ... ``` ```` fenced JSON; verifies `analysis`, `mode` (`EffectiveMode::Decompose`), `tasks` fields, and `used_fallback == false`.
2. `extracts_json_with_braces_and_escaped_quotes_inside_strings` *(Review Focus #2)*: prose before and after JSON where a string value contains `"implement fn foo() { let s = \"}\"; }"` — verifies complete JSON object parses cleanly with `used_fallback == false`.
3. `requested_mode_overrides_planner_mode_while_auto_respects_planner`: `RequestedMode::Compete` overrides planner `"decompose"`, `RequestedMode::Decompose` overrides planner `"compete"`, `RequestedMode::Auto` respects planner mode and defaults unknown mode strings to `EffectiveMode::Compete`.
4. `malformed_or_empty_planner_json_falls_back_cleanly`:
   - Without explicit `approaches`: produces 2 default tasks, `used_fallback == true`, preserves raw text snippet in `analysis`.
   - With explicit `approaches = ["formal", "conversational", "hybrid"]`: produces 3 tasks matching those approaches, `used_fallback == true`.
5. `target_max_workers_respects_explicit_approaches_and_clamps_zero_config` *(Review Focus #3)*:
   - `compute_target_max_workers(None, 0, 4) == 3`
   - `compute_target_max_workers(None, 4, 4) == 4` (does not silently drop 4th explicit approach)
   - `compute_target_max_workers(Some(10), 0, 4) == 4`
   - `compute_target_max_workers(Some(0), 0, 0) == 1` (zero config never yields 0)
6. `tool_set_filtering_enforces_anti_recursion_readonly_and_mode_splits`:
   - Input tools: `[("read", Some(true)), ("edit", Some(false)), ("write", None), ("delete", None), ("shell", None), ("lsp_diagnostics", None), ("mcp_search", Some(true)), ("mcp_deploy", None), ("orchestrate", None), ("task", None), ("message", None), ("wait", None)]`.
   - `read_only`: contains `read`, `lsp_diagnostics`, `mcp_search`; excludes `edit`, `write`, `delete`, `shell`, `mcp_deploy`, `orchestrate`, `task`, `message`, `wait`.
   - `compete_worker`: contains `read`, `shell`, `lsp_diagnostics`, `mcp_search`, `mcp_deploy`; excludes `edit`, `write`, `delete`, `orchestrate`, `task`, `message`, `wait`.
   - `decompose_worker`: contains `read`, `edit`, `write`, `delete`, `shell`, `lsp_diagnostics`, `mcp_search`, `mcp_deploy`; excludes `orchestrate`, `task`, `message`, `wait`.
7. `truncate_utf8_handles_multibyte_boundaries_and_small_caps` *(Review Focus #1)*:
   - Multi-byte string `"Halo 🚀🔥 dunia — pengujian"` truncated at byte boundary landing mid-emoji (`max_bytes = 8`, `max_bytes = 10`, and `max_bytes = 0`): never panics, always valid UTF-8, includes truncation marker when truncated, returns unchanged string when within limit.
8. `formats_final_and_judge_failure_outputs`: verifies `Orchestration complete (mode: compete, workers: 1/2 succeeded)` header, failed worker note, planner fallback note, and Judge failure fallback retaining successful worker text.

- [ ] **Step 3: Run `cargo test` to confirm compilation failure (stubbed/missing items)**

Run: `cargo test --manifest-path /home/ruhyatnar/.rig/plugins/agent_orchestrator/Cargo.toml`
Expected: FAIL (items not yet implemented).

- [ ] **Step 4: Implement `src/plan.rs` to pass all unit tests**

Key implementation notes:
- `ANTI_RECURSION_TOOLS: &[&str] = &[ORCHESTRATE, "task", "message", "wait"];`
- `DIRECT_FILE_MUTATING_TOOLS: &[&str] = &["edit", "write", "delete"];`
- `KNOWN_READ_ONLY_TOOLS: &[&str] = &["read", "lsp_diagnostics"];`
- `extract_json_object(input: &str) -> Option<&str>`: scan bytes/chars tracking `in_string`, `escape`, `depth`, and start index of first `{`, returning the slice at the matching `depth == 0` `}`.
- `parse_plan`: try direct `serde_json::from_str`, then fenced block strip, then `extract_json_object`; normalize non-empty tasks (filling fallback title/style if one is blank while guidelines exist), truncate to `max_workers.max(1)`; if 0 usable tasks remain, build fallback tasks from `explicit_approaches` (if non-empty) or 2 defaults (`"Pragmatic approach"` and `"Thorough alternative"`).
- `truncate_utf8`: if `text.len() <= max_bytes`, return `text.to_owned()`; otherwise walk back from `max_bytes.min(text.len())` until `text.is_char_boundary(end)`, slice `&text[..end]`, and append `"\n...[truncated]"` (or `"[truncated]"` when `end == 0`). (Separately, `OrchestratorConfig` clamps `max_worker_output_bytes == 0` to `1024` in Task 3 so a zeroed user setting never wipes out worker output.)

- [ ] **Step 5: Run unit tests and verify all pass**

Run: `cargo test --manifest-path /home/ruhyatnar/.rig/plugins/agent_orchestrator/Cargo.toml`
Expected: PASS (all `plan::tests::*` pass, zero warnings).

---

### Task 2: Static Prompts & Brief Builders (`src/prompts.rs`)

**Files:**
- Create: `/home/ruhyatnar/.rig/plugins/agent_orchestrator/src/prompts.rs`
- Modify: `/home/ruhyatnar/.rig/plugins/agent_orchestrator/src/lib.rs` (add `pub mod prompts;`)

**Interfaces:**
- Consumes from Task 1 (`crate::plan`): `EffectiveMode`, `RequestedMode`, `WorkerOutcomeRecord`, `WorkerTask`, `truncate_utf8`.
- Produces (consumed by Task 3):
  - `pub const TOOL_DESCRIPTION: &str`
  - `pub const AGENT_GUIDANCE: &str`
  - `pub const PLANNER_ROLE: &str`
  - `pub const JUDGE_ROLE: &str`
  - `pub fn worker_role(mode: EffectiveMode) -> &'static str`
  - `pub fn build_planner_brief(task: &str, requested_mode: RequestedMode, explicit_approaches: &[String], max_workers: usize) -> String`
  - `pub fn build_worker_brief(task: &str, mode: EffectiveMode, analysis: &str, worker_task: &WorkerTask) -> String`
  - `pub fn build_judge_brief(task: &str, mode: EffectiveMode, analysis: &str, results: &[WorkerOutcomeRecord], max_worker_output_bytes: usize) -> String`

- [ ] **Step 1: Write unit tests in `src/prompts.rs` first (TDD)**

Add `#[cfg(test)] mod tests` asserting:
1. `planner_brief_includes_mode_max_workers_and_explicit_approaches`: verifies `build_planner_brief` includes the task text, `max_workers` cap, mode constraint (`compete` / `decompose` / `auto`), and every explicit approach when provided (and omits the explicit-approaches block when empty).
2. `worker_role_distinguishes_compete_and_decompose`: verifies `worker_role(EffectiveMode::Compete)` explicitly instructs NOT to modify files on disk and to return a complete proposed solution/diff, while `worker_role(EffectiveMode::Decompose)` instructs completing the assigned subtask within scope.
3. `judge_brief_orders_workers_and_truncates_oversized_outputs`: verifies `build_judge_brief` includes original task, mode, planner analysis, worker results sorted by `index`, failure reasons for failed workers, and applies UTF-8-safe truncation when an individual worker's output exceeds `max_worker_output_bytes`.
4. `agent_guidance_covers_auto_explicit_and_skip_rules`: verifies `AGENT_GUIDANCE` mentions automatic triggering, explicit prompt triggering, skipping trivial tasks, and self-contained task briefs.

- [ ] **Step 2: Run `cargo test` to verify failing compilation before implementation**

Run: `cargo test --manifest-path /home/ruhyatnar/.rig/plugins/agent_orchestrator/Cargo.toml`
Expected: FAIL.

- [ ] **Step 3: Implement `src/prompts.rs`**

Write concise, high-signal static prompts and clean brief builders matching the spec:
- `AGENT_GUIDANCE`: clear, cache-friendly static text for `<agent_orchestrator>` section on root agents.
- `PLANNER_ROLE`: instructs returning ONLY the JSON object `{ "analysis", "mode", "tasks": [{ "title", "style", "guidelines" }] }`, choosing `compete` vs `decompose` when `auto`, keeping subtasks non-overlapping in `decompose`, and inspecting files with read-only tools if helpful before finalizing.
- `worker_role`: distinct static prompts for `EffectiveMode::Compete` and `EffectiveMode::Decompose`.
- `JUDGE_ROLE`: evaluates all worker results objectively, may verify concrete files with read-only tools, selects/synthesizes the best solution in `compete` or verifies & unifies subtask outputs in `decompose`, explains reasoning concisely, and provides the complete actionable answer.
- `build_judge_brief`: clones/sorts references by `record.index` before rendering so Judge input order is deterministic regardless of parallel worker finish order.

- [ ] **Step 4: Run tests to verify all pass**

Run: `cargo test --manifest-path /home/ruhyatnar/.rig/plugins/agent_orchestrator/Cargo.toml`
Expected: PASS (all `plan::tests::*` and `prompts::tests::*` pass).

---

### Task 3: ECS Plugin, 3-Stage State Machine, Guards, TUI Progress & Integration Tests (`src/lib.rs`, `src/tests.rs`)

**Files:**
- Modify: `/home/ruhyatnar/.rig/plugins/agent_orchestrator/src/lib.rs`
- Create: `/home/ruhyatnar/.rig/plugins/agent_orchestrator/src/tests.rs`

**Interfaces:**
- Consumes from Tasks 1 & 2: all `crate::plan::*` and `crate::prompts::*` items, plus `rig_basics::subagents::{SpawnSubagent, SpawnedAgent, SubagentsPlugin}`, `rig_harness::prelude::*`, `rig_harness::rig_ecs::session_log::Never`, and optional `rig_tui::{Side, StatusItem, StatusItems, StatusSystems, Tone}`.
- Produces:
  - `pub struct AgentOrchestratorPlugin;` (`#[derive(Default)]`, implements `Plugin`)
  - `pub enum OrchestratorSystems { Prepare }` (`#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]`)
  - `pub struct OrchestratorConfig { pub max_concurrency: usize, pub max_workers: usize, pub planner_turn_limit: usize, pub worker_turn_limit: usize, pub judge_turn_limit: usize, pub max_worker_output_bytes: usize }` (`#[derive(Resource, Clone, Debug, Deserialize)]`, `#[serde(default, deny_unknown_fields)]`)
  - `pub struct OrchestrationJob` (`Component` on the `orchestrate` tool-call entity)
  - `pub enum HelperRole { Planner, Worker(usize), Judge }`
  - `pub struct OrchestratorHelper { pub role: HelperRole, pub model_calls: usize, pub turn_limit: usize }`
  - `pub struct HelperOf(pub Entity)` / `pub struct Helpers(Vec<Entity>)` (Bevy relationship)
  - `pub struct WasOrchestratorHelper;` (`#[derive(Component, Reflect, Default)]`, `#[reflect(Component, Saved(Never), Default)]`)

- [ ] **Step 1: Implement `src/lib.rs`**

Wire `AgentOrchestratorPlugin::build`:
- `rig_harness::load::<SubagentsPlugin>(app, "rig-basics", "");`
- Register `OrchestratorConfig` via `app.add_setting::<OrchestratorConfig>("agent_orchestrator")`.
- Register `WasOrchestratorHelper` via `app.keeps_saved::<WasOrchestratorHelper>()`.
- Register open tool `orchestrate` via `app.add_open_tool(ORCHESTRATE, TOOL_DESCRIPTION, ToolOptions { footprint: Some(Touches::Writes(Scope::Anything)) }, on_orchestrate)`.
- Register observers:
  - `attach_root_guidance` (`On<Add<Agent>>`): if `Without<SpawnedBy>` and `access.keeps(ORCHESTRATE)`, spawn `(Name::new("agent_orchestrator"), PromptSection::new(PromptSection::ORDER_PROJECT + 15, "agent_orchestrator", AGENT_GUIDANCE), SectionOf(agent))`.
  - `on_spawned` (`On<Add<Settled>>` on `OrchestratorSpawn`): attaches `OrchestratorHelper`, `HelperOf(job)`, `WasOrchestratorHelper`, and role `PromptSection` (`SectionOf(helper)`). If `job.finished` is already true (or job missing), triggers `Retire { entity: helper }`. If spawn failed (`Err` or missing `SpawnedAgent`), invokes the job's settlement transition immediately so the pipeline never hangs *(Review Focus #4)*.
  - `on_helper_end` (`On<Add<Settled>>` on `Turn`): extracts `TurnOutcome` (`Answered` -> `final_answer()`, `Failed` -> short reason, `Stopped` -> stop cause) and advances `OrchestrationJob` (`Planning -> Working -> Judging -> Settled`).
  - `on_job_end` (`On<Add<Settled>>` on `OrchestrationJob`): marks `job.finished = true`, retires all active `Helpers`, despawns all unsettled child `OrchestratorSpawn` requests.
- Configure `AgentPass`: `OrchestratorSystems::Prepare.in_set(Stage::Prepare)` with `limit_model_calls.in_set(OrchestratorSystems::Prepare)` (increments `helper.model_calls` on `(Added<Admitted>, ModelCalls, With<TurnCall>)` and fails turn when exceeding `helper.turn_limit`).
- Add `Update` system `retire_orphans.before(AgentLoop)` retiring `(Added<WasOrchestratorHelper>, Without<HelperOf>)` *(Review Focus #5)*.
- Under `#[cfg(feature = "tui")]`, add `PostUpdate` system `show_progress.in_set(rig_tui::StatusSystems::Show)` showing `StatusItem::new("orchestrator", Side::Left, 66, 14)` (`"orchestrate: planning"`, `"orchestrate: workers done/total"`, `"orchestrate: judging"`, or `""` when finished).

State-machine details in `OrchestrationJob`:
- Uses clamped limits (`config.max_concurrency.max(1)`, `config.max_workers.max(1)`, `*_turn_limit.max(1)`, and `if config.max_worker_output_bytes == 0 { 1024 } else { config.max_worker_output_bytes }`) *(Review Focus #3)*.
- Every `SpawnSubagent::helper(title).brief(brief).once()` leaves `model: None` and `effort: None` so parent's `ModelChoice`, `Connection`, `ReasoningSetting`, and `Environment` are inherited automatically, and sets `request.tools = Some(tools)`.
- `Phase::Planning` -> on `Err`, refuse `orchestrate` call immediately; on `Ok(text)`, run `parse_plan`, store `analysis`, `effective_mode`, `used_fallback`, populate worker `queue` (`VecDeque<(usize, WorkerTask)>`), transition to `Phase::Working`, and call `fill_workers`.
- `Phase::Working` -> record `WorkerOutcomeRecord` for completed worker index, call `fill_workers`; once `running == 0 && queue.is_empty()`: if zero succeeded, refuse `orchestrate` call with tally; else transition to `Phase::Judging` and spawn Judge helper.
- `Phase::Judging` -> on `Ok(judge_text)`, succeed with `format_final_output`; on `Err(why)`, succeed with `format_judge_failure_output` so completed worker output is preserved.
- Declare `#[cfg(test)] mod tests;` at the bottom of `src/lib.rs`.

- [ ] **Step 2: Write ECS integration tests in `src/tests.rs`**

Build a minimal local test harness in `src/tests.rs` (using `rig_memory::MemoryStore`, `rig_core::test_utils::{MockCompletionModel, MockError, MockStreamEvent}`, `rig_core::catalog::{Catalog, Connector}`, `rig_core::serve::adapters::ModelAdapter`, `rig_core::operation::Completion`, `rig_harness::rig_ecs::effects::Handler`, `rig_harness::rig_ecs::session_log::SessionStore`) providing `app_on`, `connect`, `reply`, `calls`, `start_call`, and `run_until`, plus an observer routing scripted models to `OrchestratorHelper` roles (`Planner`, `Worker(idx)`, `Judge`) when needed while verifying inherited `ModelChoice`, `ReasoningSetting`, and `ToolAccess`!

Write these 11 integration tests:
1. `full_three_stage_pipeline_inherits_model_effort_and_tools_in_decompose_mode`:
   - Root agent has `ReasoningSetting(Some(Reasoning::High))` + tools (`read`, `edit`, `write`, `shell`, `lsp_diagnostics`, `orchestrate`, `task`).
   - Planner returns valid `decompose` JSON with 2 tasks.
   - Workers execute in parallel (`max_concurrency = 2`), verify each worker inherited parent's `ModelChoice` and `ReasoningSetting`, has `read`/`edit`/`write`/`shell`/`lsp_diagnostics`, and does NOT have `orchestrate`/`task`/`message`/`wait`.
   - Judge verifies it has only `read` and `lsp_diagnostics`, receives both worker outputs in deterministic order, and its verdict becomes the settled `orchestrate` tool output.
2. `compete_mode_strips_file_mutating_tools_while_keeping_read_shell_and_lsp`:
   - Calls `orchestrate` with `mode: "compete"`; verifies workers have `read`, `shell`, `lsp_diagnostics` and do NOT have `edit`, `write`, `delete`, `orchestrate`.
3. `malformed_planner_json_falls_back_to_explicit_approaches_and_completes`:
   - Planner returns non-JSON prose; caller passed `approaches: ["Alpha", "Beta"]`; verifies 2 workers run and Judge produces final output with fallback note.
4. `partial_worker_failure_still_judges_survivors_and_reports_tally`:
   - Worker 0 succeeds, Worker 1 errors (`MockError::request`); verifies Judge runs and final output reports `1/2 succeeded` plus failure detail.
5. `all_workers_fail_refuses_call_without_spawning_judge`:
   - Both workers fail; verifies `orchestrate` settles as error/refused and zero Judge helpers were ever spawned.
6. `judge_failure_returns_fallback_worker_results`:
   - Workers succeed, Judge errors; verifies `orchestrate` still succeeds with worker results and Judge-failure note.
7. `spawn_failure_mid_pipeline_never_hangs` *(Review Focus #4)*:
   - Parent has no model (`ModelChoice` absent) so Planner spawn is refused by `SubagentsPlugin`; verifies `orchestrate` settles with refusal cleanly instead of hanging.
8. `turn_limit_stops_runaway_worker_and_zero_config_clamps_safely` *(Review Focus #3)*:
   - Configure `OrchestratorConfig { max_concurrency: 0, max_workers: 0, planner_turn_limit: 0, worker_turn_limit: 1, judge_turn_limit: 0, max_worker_output_bytes: 0 }`; worker keeps emitting tool calls past limit `1`; verifies pipeline does not deadlock (clamped to >=1) and runaway worker fails with turn-limit message.
9. `cancelling_job_retires_running_helpers_and_cancels_pending_spawns`:
   - Start job with held model calls, settle `orchestrate` call externally (`Decision::decide` refused/cancelled); verifies active helpers are retired and pending child spawn entities are despawned.
10. `restored_orphan_helper_is_retired_before_agent_loop` *(Review Focus #5)*:
    - Spawn an entity with `(Agent::new(), WasOrchestratorHelper)` without `HelperOf`, run `app.update()`, and verify the entity is retired/despawned.
11. `root_only_prompt_section_refuses_subagents_empty_task_and_zero_stage_conflicts`:
    - Verifies root agent gets `<agent_orchestrator>` `PromptSection` via `SectionOf`, calling `orchestrate` with empty/whitespace `task` is refused immediately, spawned `task` subagent does NOT get `<agent_orchestrator>` and calling `orchestrate` from a `task` subagent is refused immediately.
    - Loads `AgentOrchestratorPlugin` alongside `SubagentsPlugin` and `rig_basics::approval::ApprovalPlugin` (plus a Gate system mirroring `claude_compat::GuardPlugin`'s `.after(GateSystems::After).before(ApprovalSystems)` and ReviewSystems mirroring `SecurityGuidancePlugin`/`LspPlugin`) and asserts `rig_harness::stage_conflicts(&app).is_empty()`.

- [ ] **Step 3: Run full test suite (default `tui` feature AND `--no-default-features`)**

Run:
```bash
cargo test --manifest-path /home/ruhyatnar/.rig/plugins/agent_orchestrator/Cargo.toml
cargo test --no-default-features --manifest-path /home/ruhyatnar/.rig/plugins/agent_orchestrator/Cargo.toml
```
Expected: All unit and integration tests PASS in both feature modes with zero warnings.

---

### Task 4: Register Plugin in `RIG_HOME` & Full Host Verification

**Files:**
- Modify: `/home/ruhyatnar/.rig/settings.toml`

**Interfaces:**
- Consumes: built crate at `/home/ruhyatnar/.rig/plugins/agent_orchestrator` exporting `agent_orchestrator::AgentOrchestratorPlugin`.
- Produces: active plugin registered in `~/.rig/settings.toml` and verified built into the `rig` agent binary alongside `claude_compat`.

- [ ] **Step 1: Register `agent_orchestrator` in `/home/ruhyatnar/.rig/settings.toml`**

Append to `/home/ruhyatnar/.rig/settings.toml` (keeping all existing `[plugins]` and `claude_compat` entries untouched):
```toml
[[plugins.extra]]
crate = "agent_orchestrator"
path = "plugins/agent_orchestrator"
plugin = "agent_orchestrator::AgentOrchestratorPlugin"
```

- [ ] **Step 2: Run `rig plugin check --build` and `rig plugin list`**

Run:
```bash
rig plugin check --build
rig plugin list
```
Expected:
- `rig plugin check --build` exits 0 with zero stage conflicts and builds the `rig` binary with both `claude_compat` and `agent_orchestrator` enabled.
- `rig plugin list` shows both `claude_compat::ClaudeCompatPlugin` (`on`) and `agent_orchestrator::AgentOrchestratorPlugin` (`on`).

- [ ] **Step 3: Re-run plugin crate tests and clippy check (if available) to verify cleanliness**

Run:
```bash
cargo test --manifest-path /home/ruhyatnar/.rig/plugins/agent_orchestrator/Cargo.toml
cargo clippy --manifest-path /home/ruhyatnar/.rig/plugins/agent_orchestrator/Cargo.toml --all-targets
```
Expected: All tests pass and clippy reports zero warnings/errors.
