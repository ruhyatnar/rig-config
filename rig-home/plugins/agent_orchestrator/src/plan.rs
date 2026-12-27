//! Pure planning, JSON extraction, tool-set filtering, and output formatting
//! for the `agent_orchestrator` plugin.

use schemars::JsonSchema;
use serde::Deserialize;

/// Name of the open tool registered by this plugin.
pub const ORCHESTRATE: &str = "orchestrate";

/// Strategy requested by the caller of `orchestrate`.
#[derive(Deserialize, JsonSchema, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum RequestedMode {
    #[default]
    Auto,
    Compete,
    Decompose,
}

/// Concrete execution mode resolved after planning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectiveMode {
    Compete,
    Decompose,
}

impl EffectiveMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Compete => "compete",
            Self::Decompose => "decompose",
        }
    }
}

/// Arguments accepted by the `orchestrate` open tool.
#[derive(Deserialize, JsonSchema, Debug)]
#[serde(deny_unknown_fields)]
pub struct OrchestrateArgs {
    /// Self-contained brief (goal, paths, constraints, criteria).
    pub task: String,
    /// `auto`, `compete` (compare approaches), or `decompose` (parallel subtasks).
    #[serde(default)]
    pub mode: RequestedMode,
    /// Optional tracks/subtasks to seed planner and fallback.
    #[serde(default)]
    pub approaches: Option<Vec<String>>,
    /// Max parallel workers (capped by settings).
    #[serde(default)]
    pub max_workers: Option<usize>,
    /// Optional `vendor/model` override for Planner.
    #[serde(default)]
    pub planner_model: Option<String>,
    /// Optional `vendor/model` override for Workers.
    #[serde(default)]
    pub worker_model: Option<String>,
    /// Optional `vendor/model` override for Judge.
    #[serde(default)]
    pub judge_model: Option<String>,
}

/// Resolves an optional model override: trims whitespace and treats blank values
/// as unset, letting `arg` override `fallback`.
pub fn resolve_model(arg: Option<&str>, fallback: Option<&str>) -> Option<String> {
    let clean = |opt: Option<&str>| {
        opt.map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    clean(arg).or_else(|| clean(fallback))
}

/// A single worker assignment produced by the planner (or fallback).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerTask {
    pub title: String,
    pub style: String,
    pub guidelines: String,
}

/// Parsed, normalized output of Stage 1 (Planner).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedPlan {
    pub analysis: String,
    pub mode: EffectiveMode,
    pub tasks: Vec<WorkerTask>,
    pub used_fallback: bool,
}

/// Parent tool subsets computed from the parent agent's live available tools.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolSets {
    pub read_only: Vec<String>,
    pub compete_worker: Vec<String>,
    pub decompose_worker: Vec<String>,
}

/// Completed worker outcome stored in original task index order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerOutcomeRecord {
    pub index: usize,
    pub title: String,
    pub style: String,
    pub outcome: Result<String, String>,
}

/// Tools excluded from all orchestrator helpers to prevent recursive fan-out
/// or indirect write-isolation bypasses.
const ANTI_RECURSION_TOOLS: &[&str] = &[
    ORCHESTRATE,
    "task",
    "message",
    "wait",
    "helper",
    "run_steel",
];

/// Direct workspace file-mutating tools withheld from parallel `compete` workers.
const DIRECT_FILE_MUTATING_TOOLS: &[&str] = &["edit", "write", "delete"];

/// Known read-only tools included for Planner and Judge even if their annotations
/// omit `read_only_hint` (for example `claude_compat`'s `lsp_diagnostics`).
const KNOWN_READ_ONLY_TOOLS: &[&str] = &["read", "lsp_diagnostics"];

#[derive(Deserialize)]
struct RawPlan {
    #[serde(default)]
    analysis: String,
    #[serde(default)]
    mode: String,
    #[serde(default)]
    tasks: Vec<RawTask>,
}

#[derive(Deserialize)]
struct RawTask {
    #[serde(default)]
    title: String,
    #[serde(default)]
    style: String,
    #[serde(default)]
    guidelines: String,
}

/// Trims explicit approaches and drops empty entries.
pub fn clean_approaches(raw: Option<&[String]>) -> Vec<String> {
    raw.into_iter()
        .flatten()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

/// Computes the worker count cap for a job, honoring explicit approaches when
/// `requested` is omitted and always clamping to `>= 1`.
pub fn compute_target_max_workers(
    requested: Option<usize>,
    explicit_approaches: usize,
    config_max_workers: usize,
) -> usize {
    let cap = config_max_workers.max(1);
    let desired = match requested {
        Some(n) => n,
        None if explicit_approaches > 0 => explicit_approaches,
        None => 3,
    };
    desired.clamp(1, cap)
}

/// Parses Stage 1 (Planner) output into a normalized [`ParsedPlan`], tolerating
/// markdown code fences or surrounding prose and falling back cleanly when JSON
/// is malformed or yields zero usable tasks.
pub fn parse_plan(
    raw: &str,
    requested_mode: RequestedMode,
    explicit_approaches: &[String],
    max_workers: usize,
) -> ParsedPlan {
    let cap = max_workers.max(1);
    let parsed = try_parse_raw_plan(raw);

    if let Some(plan) = parsed {
        let mode = resolve_mode(requested_mode, &plan.mode);
        let tasks = normalize_tasks(plan.tasks, cap);
        if !tasks.is_empty() {
            return ParsedPlan {
                analysis: plan.analysis.trim().to_owned(),
                mode,
                tasks,
                used_fallback: false,
            };
        }
        return build_fallback_plan(
            raw,
            mode,
            explicit_approaches,
            cap,
            if plan.analysis.trim().is_empty() {
                None
            } else {
                Some(plan.analysis.trim())
            },
        );
    }

    let mode = resolve_mode(requested_mode, "");
    build_fallback_plan(raw, mode, explicit_approaches, cap, None)
}

fn resolve_mode(requested: RequestedMode, planner_mode: &str) -> EffectiveMode {
    match requested {
        RequestedMode::Compete => EffectiveMode::Compete,
        RequestedMode::Decompose => EffectiveMode::Decompose,
        RequestedMode::Auto => match planner_mode.trim().to_ascii_lowercase().as_str() {
            "decompose" => EffectiveMode::Decompose,
            _ => EffectiveMode::Compete,
        },
    }
}

fn has_usable_tasks(plan: &RawPlan) -> bool {
    plan.tasks.iter().any(|task| {
        !task.title.trim().is_empty()
            || !task.style.trim().is_empty()
            || !task.guidelines.trim().is_empty()
    })
}

fn try_parse_raw_plan(raw: &str) -> Option<RawPlan> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    let mut fallback_empty: Option<RawPlan> = None;
    let mut consider = |candidate: &str| -> Option<RawPlan> {
        let plan = serde_json::from_str::<RawPlan>(candidate).ok()?;
        if has_usable_tasks(&plan) {
            Some(plan)
        } else {
            if fallback_empty.is_none() {
                fallback_empty = Some(plan);
            }
            None
        }
    };

    if let Some(plan) = consider(trimmed) {
        return Some(plan);
    }

    for block in extract_fenced_blocks(trimmed) {
        if let Some(plan) = consider(block) {
            return Some(plan);
        }
    }

    // Scan balanced `{ ... }` objects across the text, tolerating code snippets
    // like `struct Foo { x: i32 }`, empty `{}` blocks like `fn main() {}`, or an
    // unbalanced `{` in preamble prose before the real JSON plan.
    let mut attempts = 0usize;
    for (idx, ch) in trimmed.char_indices() {
        if ch != '{' {
            continue;
        }
        attempts += 1;
        if attempts > 256 {
            break;
        }
        if let Some(slice) = extract_json_object(&trimmed[idx..])
            && let Some(plan) = consider(slice)
        {
            return Some(plan);
        }
    }

    fallback_empty
}

/// Extracts fenced markdown code block bodies pair-by-pair (line-oriented) so
/// earlier or later code fences never swallow intervening prose.
fn extract_fenced_blocks(text: &str) -> Vec<&str> {
    let mut blocks = Vec::new();
    let mut offset = 0usize;
    let mut open_body_start: Option<usize> = None;

    for raw_line in text.split_inclusive('\n') {
        let line_start = offset;
        offset += raw_line.len();
        let trimmed = raw_line.trim();

        if let Some(body_start) = open_body_start {
            if trimmed.starts_with("```") && trimmed.trim_start_matches('`').trim().is_empty() {
                let body = text[body_start..line_start].trim();
                if !body.is_empty() {
                    blocks.push(body);
                }
                open_body_start = None;
            }
        } else if trimmed.starts_with("```") {
            open_body_start = Some(offset);
        }
    }

    blocks
}

/// Extracts the first balanced top-level `{ ... }` JSON object, respecting
/// JSON string literals and backslash escapes.
pub fn extract_json_object(input: &str) -> Option<&str> {
    let mut start = None;
    let mut depth: usize = 0;
    let mut in_string = false;
    let mut escape = false;

    for (idx, ch) in input.char_indices() {
        if in_string {
            if escape {
                escape = false;
            } else if ch == '\\' {
                escape = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }

        match ch {
            '"' if start.is_some() => in_string = true,
            '{' => {
                if start.is_none() {
                    start = Some(idx);
                }
                depth += 1;
            }
            '}' if start.is_some() => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    let begin = start?;
                    return Some(&input[begin..=idx]);
                }
            }
            _ => {}
        }
    }
    None
}

fn normalize_tasks(raw_tasks: Vec<RawTask>, cap: usize) -> Vec<WorkerTask> {
    let mut out = Vec::new();
    for (idx, task) in raw_tasks.into_iter().enumerate() {
        if out.len() >= cap {
            break;
        }
        let title = task.title.trim().to_owned();
        let style = task.style.trim().to_owned();
        let guidelines = task.guidelines.trim().to_owned();
        if title.is_empty() && style.is_empty() && guidelines.is_empty() {
            continue;
        }
        let fallback_name = format!("Approach {}", idx + 1);
        let title = if !title.is_empty() {
            title
        } else if !style.is_empty() {
            style.clone()
        } else {
            fallback_name.clone()
        };
        let style = if !style.is_empty() {
            style
        } else {
            title.clone()
        };
        let guidelines = if !guidelines.is_empty() {
            guidelines
        } else {
            format!("Execute the task focusing on: {style}")
        };
        out.push(WorkerTask {
            title,
            style,
            guidelines,
        });
    }
    out
}

fn build_fallback_plan(
    raw: &str,
    mode: EffectiveMode,
    explicit_approaches: &[String],
    cap: usize,
    existing_analysis: Option<&str>,
) -> ParsedPlan {
    let tasks: Vec<WorkerTask> = if !explicit_approaches.is_empty() {
        explicit_approaches
            .iter()
            .take(cap)
            .map(|approach| WorkerTask {
                title: approach.clone(),
                style: approach.clone(),
                guidelines: format!("Tackle the task using this approach/subtask: {approach}"),
            })
            .collect()
    } else {
        let defaults = [
            WorkerTask {
                title: "Pragmatic approach".to_owned(),
                style: "pragmatic".to_owned(),
                guidelines: "Focus on the simplest, cleanest, directly actionable solution."
                    .to_owned(),
            },
            WorkerTask {
                title: "Thorough alternative".to_owned(),
                style: "thorough".to_owned(),
                guidelines:
                    "Explore edge cases, stronger structure, and robustness trade-offs."
                        .to_owned(),
            },
        ];
        defaults.into_iter().take(cap).collect()
    };

    let snippet = existing_analysis
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| truncate_utf8(raw.trim(), 400));
    let analysis = if snippet.is_empty() {
        "Planner output could not be parsed as JSON; using fallback task breakdown.".to_owned()
    } else {
        format!("Planner fallback used. Planner notes: {snippet}")
    };

    ParsedPlan {
        analysis,
        mode,
        tasks,
        used_fallback: true,
    }
}

/// Computes read-only, `compete` worker, and `decompose` worker tool lists from
/// the parent agent's available tools `(name, declared_read_only)`.
pub fn build_tool_sets<'a>(available: impl IntoIterator<Item = (&'a str, bool)>) -> ToolSets {
    let mut read_only = Vec::new();
    let mut compete_worker = Vec::new();
    let mut decompose_worker = Vec::new();

    for (name, declared_read_only) in available {
        if ANTI_RECURSION_TOOLS.contains(&name) {
            continue;
        }
        let owned = name.to_owned();
        if !decompose_worker.contains(&owned) {
            decompose_worker.push(owned.clone());
        }
        if !DIRECT_FILE_MUTATING_TOOLS.contains(&name) && !compete_worker.contains(&owned) {
            compete_worker.push(owned.clone());
        }
        let is_read_only = !DIRECT_FILE_MUTATING_TOOLS.contains(&name)
            && name != "shell"
            && (declared_read_only || KNOWN_READ_ONLY_TOOLS.contains(&name));
        if is_read_only && !read_only.contains(&owned) {
            read_only.push(owned);
        }
    }

    ToolSets {
        read_only,
        compete_worker,
        decompose_worker,
    }
}

/// Truncates `text` to at most `max_bytes` along a valid UTF-8 character boundary,
/// appending a truncation marker when shortened.
pub fn truncate_utf8(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_owned();
    }
    let mut end = max_bytes.min(text.len());
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    if end == 0 {
        "[truncated]".to_owned()
    } else {
        format!("{}\n...[truncated]", &text[..end])
    }
}

fn failed_workers_summary(results: &[WorkerOutcomeRecord]) -> Option<String> {
    let mut ordered: Vec<&WorkerOutcomeRecord> = results.iter().collect();
    ordered.sort_by_key(|r| r.index);
    let failed: Vec<String> = ordered
        .into_iter()
        .filter_map(|r| {
            let why = r.outcome.as_ref().err()?;
            Some(format!("{} ({why})", r.title))
        })
        .collect();
    if failed.is_empty() {
        None
    } else {
        Some(failed.join(", "))
    }
}

/// Formats `N/M succeeded` plus failed worker titles and reasons, if any.
pub fn format_worker_tally(results: &[WorkerOutcomeRecord]) -> String {
    let ok = results.iter().filter(|r| r.outcome.is_ok()).count();
    let mut tally = format!("{ok}/{} succeeded", results.len());
    if let Some(failed) = failed_workers_summary(results) {
        tally.push_str(&format!("; failed: {failed}"));
    }
    tally
}

fn format_header(mode: EffectiveMode, results: &[WorkerOutcomeRecord]) -> String {
    let ok = results.iter().filter(|r| r.outcome.is_ok()).count();
    let mut header = format!(
        "Orchestration complete (mode: {}, workers: {ok}/{} succeeded)",
        mode.as_str(),
        results.len()
    );
    if let Some(failed) = failed_workers_summary(results) {
        header.push_str(&format!("\nFailed workers: {failed}"));
    }
    header
}

/// Formats the final successful `orchestrate` tool response produced by Stage 3 (Judge).
pub fn format_final_output(
    mode: EffectiveMode,
    results: &[WorkerOutcomeRecord],
    used_fallback: bool,
    judge_text: &str,
) -> String {
    let mut header = format_header(mode, results);
    if used_fallback {
        header.push_str(
            "\nNote: planner fallback was used because the planner did not return valid JSON tasks.",
        );
    }
    format!("{header}\n\n{}", judge_text.trim())
}

/// Formats a fallback successful response preserving worker outputs when Stage 3 (Judge) fails.
pub fn format_judge_failure_output(
    mode: EffectiveMode,
    results: &[WorkerOutcomeRecord],
    used_fallback: bool,
    judge_error: &str,
    max_worker_bytes: usize,
) -> String {
    let mut out = format!(
        "{}\nNote: Judge step failed: {judge_error}. Returning raw worker outputs instead.",
        format_header(mode, results)
    );
    if used_fallback {
        out.push_str(
            "\nNote: planner fallback was used because the planner did not return valid JSON tasks.",
        );
    }
    let mut ordered: Vec<&WorkerOutcomeRecord> = results.iter().collect();
    ordered.sort_by_key(|r| r.index);
    for rec in ordered {
        out.push_str(&format!(
            "\n\n### Worker {}: {} ({})\n",
            rec.index + 1,
            rec.title,
            rec.style
        ));
        match &rec.outcome {
            Ok(body) => out.push_str(&truncate_utf8(body.trim(), max_worker_bytes)),
            Err(why) => out.push_str(&format!("Failed: {why}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_raw_and_fenced_planner_json() {
        let raw = r#"{
            "analysis": "Split by backend and frontend.",
            "mode": "decompose",
            "tasks": [
                {
                    "title": "Backend API",
                    "style": "rust-api",
                    "guidelines": "Implement handler in src/api.rs"
                },
                {
                    "title": "CLI wiring",
                    "style": "cli",
                    "guidelines": "Wire subcommand in src/cli.rs"
                }
            ]
        }"#;
        let parsed = parse_plan(raw, RequestedMode::Auto, &[], 4);
        assert!(!parsed.used_fallback);
        assert_eq!(parsed.mode, EffectiveMode::Decompose);
        assert_eq!(parsed.analysis, "Split by backend and frontend.");
        assert_eq!(parsed.tasks.len(), 2);
        assert_eq!(parsed.tasks[0].title, "Backend API");
        assert_eq!(parsed.tasks[1].style, "cli");

        let fenced = format!("```json\n{raw}\n```");
        let parsed_fenced = parse_plan(&fenced, RequestedMode::Auto, &[], 4);
        assert!(!parsed_fenced.used_fallback);
        assert_eq!(parsed_fenced.tasks.len(), 2);
        assert_eq!(parsed_fenced.mode, EffectiveMode::Decompose);
    }

    #[test]
    fn extracts_json_with_braces_and_escaped_quotes_inside_strings() {
        let prose = r#"Here is my plan for the task:

{
  "analysis": "Compare two implementations of `fn foo() { let s = \"}\"; }`.",
  "mode": "compete",
  "tasks": [
    {
      "title": "Iterative",
      "style": "imperative",
      "guidelines": "Write `fn run() { println!(\"{\"); }` without recursion."
    },
    {
      "title": "Functional",
      "style": "iterator",
      "guidelines": "Use iterator combinators with `map(|x| { x + 1 })`."
    }
  ]
}

Hope that helps!"#;

        let parsed = parse_plan(prose, RequestedMode::Auto, &[], 4);
        assert!(!parsed.used_fallback);
        assert_eq!(parsed.mode, EffectiveMode::Compete);
        assert_eq!(parsed.tasks.len(), 2);
        assert!(parsed.analysis.contains("let s = \"}\""));
        assert!(parsed.tasks[0].guidelines.contains("println!(\"{\")"));
    }

    #[test]
    fn extracts_json_past_preamble_code_braces_empty_blocks_and_multiple_fences() {
        let with_code_preamble = r#"I inspected `struct Foo { x: i32 }` and `fn main() {}` and an unbalanced `{` note.
Now here is the real plan:
{
  "analysis": "Recovered past preamble braces.",
  "mode": "decompose",
  "tasks": [
    {"title": "Part 1", "style": "core", "guidelines": "Update core."},
    {"title": "Part 2", "style": "tests", "guidelines": "Update tests."}
  ]
}"#;
        let parsed = parse_plan(with_code_preamble, RequestedMode::Auto, &[], 4);
        assert!(!parsed.used_fallback);
        assert_eq!(parsed.mode, EffectiveMode::Decompose);
        assert_eq!(parsed.tasks.len(), 2);
        assert_eq!(parsed.tasks[0].title, "Part 1");

        let with_multiple_fences = r#"Reference snippet:
```rust
fn main() {}
```

Plan:
```json
{
  "analysis": "Selected from second fence.",
  "mode": "compete",
  "tasks": [
    {"title": "Option A", "style": "a", "guidelines": "Do A"},
    {"title": "Option B", "style": "b", "guidelines": "Do B"}
  ]
}
```

Trailing note:
```text
done
```"#;
        let parsed_fenced = parse_plan(with_multiple_fences, RequestedMode::Auto, &[], 4);
        assert!(!parsed_fenced.used_fallback);
        assert_eq!(parsed_fenced.mode, EffectiveMode::Compete);
        assert_eq!(parsed_fenced.tasks.len(), 2);
        assert_eq!(parsed_fenced.tasks[0].title, "Option A");
    }

    #[test]
    fn requested_mode_overrides_planner_mode_while_auto_respects_planner() {
        let decompose_json = r#"{
            "analysis": "A",
            "mode": "decompose",
            "tasks": [{"title": "T1", "style": "s", "guidelines": "g"}]
        }"#;
        let compete_json = r#"{
            "analysis": "A",
            "mode": "compete",
            "tasks": [{"title": "T1", "style": "s", "guidelines": "g"}]
        }"#;
        let unknown_mode_json = r#"{
            "analysis": "A",
            "mode": "weird",
            "tasks": [{"title": "T1", "style": "s", "guidelines": "g"}]
        }"#;

        assert_eq!(
            parse_plan(decompose_json, RequestedMode::Compete, &[], 3).mode,
            EffectiveMode::Compete
        );
        assert_eq!(
            parse_plan(compete_json, RequestedMode::Decompose, &[], 3).mode,
            EffectiveMode::Decompose
        );
        assert_eq!(
            parse_plan(decompose_json, RequestedMode::Auto, &[], 3).mode,
            EffectiveMode::Decompose
        );
        assert_eq!(
            parse_plan(unknown_mode_json, RequestedMode::Auto, &[], 3).mode,
            EffectiveMode::Compete
        );
    }

    #[test]
    fn malformed_or_empty_planner_json_falls_back_cleanly() {
        let fallback_default = parse_plan(
            "Sorry, I could not format JSON today.",
            RequestedMode::Auto,
            &[],
            3,
        );
        assert!(fallback_default.used_fallback);
        assert_eq!(fallback_default.mode, EffectiveMode::Compete);
        assert_eq!(fallback_default.tasks.len(), 2);
        assert!(fallback_default.analysis.contains("could not format JSON"));

        let explicit = vec![
            "Formal".to_owned(),
            "Conversational".to_owned(),
            "Hybrid".to_owned(),
        ];
        let empty_tasks = r#"{"analysis": "Empty", "mode": "compete", "tasks": []}"#;
        let fallback_explicit = parse_plan(empty_tasks, RequestedMode::Auto, &explicit, 4);
        assert!(fallback_explicit.used_fallback);
        assert_eq!(fallback_explicit.tasks.len(), 3);
        assert_eq!(fallback_explicit.tasks[0].style, "Formal");
        assert_eq!(fallback_explicit.tasks[1].style, "Conversational");
        assert_eq!(fallback_explicit.tasks[2].style, "Hybrid");
    }

    #[test]
    fn target_max_workers_respects_explicit_approaches_and_clamps_zero_config() {
        assert_eq!(
            clean_approaches(Some(&[
                "  A  ".to_owned(),
                "".to_owned(),
                "   ".to_owned(),
                "B".to_owned()
            ])),
            vec!["A".to_owned(), "B".to_owned()]
        );
        assert_eq!(compute_target_max_workers(None, 0, 4), 3);
        assert_eq!(compute_target_max_workers(None, 4, 4), 4);
        assert_eq!(compute_target_max_workers(Some(10), 0, 4), 4);
        assert_eq!(compute_target_max_workers(Some(0), 0, 0), 1);
        assert_eq!(compute_target_max_workers(None, 0, 0), 1);
    }

    #[test]
    fn tool_set_filtering_enforces_anti_recursion_readonly_and_mode_splits() {
        let tools = [
            ("read", true),
            ("edit", false),
            ("write", false),
            ("delete", false),
            ("shell", false),
            ("lsp_diagnostics", false),
            ("glob_search", true),
            ("mcp_search", true),
            ("mcp_deploy", false),
            ("orchestrate", false),
            ("task", false),
            ("message", false),
            ("wait", false),
            ("helper", false),
            ("run_steel", false),
        ];

        let sets = build_tool_sets(tools);
        assert_eq!(
            sets.read_only,
            vec!["read", "lsp_diagnostics", "glob_search", "mcp_search"]
        );
        assert_eq!(
            sets.compete_worker,
            vec![
                "read",
                "shell",
                "lsp_diagnostics",
                "glob_search",
                "mcp_search",
                "mcp_deploy"
            ]
        );
        assert_eq!(
            sets.decompose_worker,
            vec![
                "read",
                "edit",
                "write",
                "delete",
                "shell",
                "lsp_diagnostics",
                "glob_search",
                "mcp_search",
                "mcp_deploy"
            ]
        );
    }

    #[test]
    fn truncate_utf8_handles_multibyte_boundaries_and_small_caps() {
        let text = "Halo 🚀🔥 dunia — pengujian";
        assert_eq!(truncate_utf8(text, 100), text);

        // Byte 8 lands inside 🚀 (bytes 5..9), byte 10 inside 🔥 (bytes 9..13).
        let t8 = truncate_utf8(text, 8);
        assert!(t8.starts_with("Halo "));
        assert!(t8.contains("[truncated]"));

        let t10 = truncate_utf8(text, 10);
        assert!(t10.starts_with("Halo 🚀"));
        assert!(t10.contains("[truncated]"));

        let t0 = truncate_utf8(text, 0);
        assert_eq!(t0, "[truncated]");
    }

    #[test]
    fn formats_final_and_judge_failure_outputs() {
        let results = vec![
            WorkerOutcomeRecord {
                index: 0,
                title: "Approach A".to_owned(),
                style: "formal".to_owned(),
                outcome: Ok("Winner content".to_owned()),
            },
            WorkerOutcomeRecord {
                index: 1,
                title: "Approach B".to_owned(),
                style: "casual".to_owned(),
                outcome: Err("timeout".to_owned()),
            },
        ];

        let final_out = format_final_output(
            EffectiveMode::Compete,
            &results,
            true,
            "Best choice: Approach A.",
        );
        assert!(final_out.contains("Orchestration complete (mode: compete, workers: 1/2 succeeded)"));
        assert!(final_out.contains("Approach B (timeout)"));
        assert!(final_out.contains("planner fallback"));
        assert!(final_out.contains("Best choice: Approach A."));

        let judge_fail = format_judge_failure_output(
            EffectiveMode::Compete,
            &results,
            false,
            "model unavailable",
            1024,
        );
        assert!(judge_fail.contains("Judge step failed: model unavailable"));
        assert!(judge_fail.contains("Winner content"));
        assert!(judge_fail.contains("Approach B"));
    }
}
