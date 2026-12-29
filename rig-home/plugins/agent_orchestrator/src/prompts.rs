//! Static role prompts, `<agent_orchestrator>` root guidance, and deterministic
//! brief builders for Planner, Workers, and Judge helpers.

use crate::plan::{
    EffectiveMode, RequestedMode, WorkerOutcomeRecord, WorkerTask, format_worker_tally,
    truncate_utf8,
};

/// Tool description exposed to the main agent for `orchestrate`.
pub const TOOL_DESCRIPTION: &str = "Run a 3-stage orchestrator (Planner -> Parallel Workers -> \
    Judge) using the current model, effort, and tools. Pass a self-contained `task` (helpers \
    lack prior turns). `compete` withholds file edits; `decompose` allows parallel edits.";

/// Static `<agent_orchestrator>` prompt section attached to root agents.
pub const AGENT_GUIDANCE: &str = "You have the `orchestrate` tool for structured multi-agent \
    execution (Planner -> Parallel Workers -> Judge), automatically inheriting your active model, \
    effort, and tool permissions.\n\
    - Explicit requests: whenever the user explicitly asks to orchestrate, use the orchestrator, \
    or compare multiple approaches, call `orchestrate`.\n\
    - Per-stage models: when the user asks to use specific models for the planner, workers, or \
    judge, pass `planner_model`, `worker_model`, and/or `judge_model` as `vendor/model`.\n\
    - Automatic use: without waiting for a slash command, call `orchestrate` automatically when a \
    task genuinely benefits from comparing 2-3 distinct approaches (`mode: \"compete\"` or \
    `\"auto\"`)—such as architecture, design, writing, or open-ended engineering trade-offs—or \
    from splitting a complex multi-part task into 2-4 independent parallel workstreams \
    (`mode: \"decompose\"` or `\"auto\"`).\n\
    - Skip orchestration: do NOT call `orchestrate` for simple questions, quick single-file edits, \
    straightforward debugging steps, or short conversational follow-ups.\n\
    - Brief quality: always pass a complete, self-contained `task` description (goals, relevant \
    file paths, constraints, and acceptance criteria) because helper agents do not see earlier \
    conversation turns.\n\
    - After `orchestrate` finishes: present the Judge's decision or synthesis clearly, and in \
    `compete` mode apply the chosen solution to the workspace if the user asked for code changes.";

/// Role prompt for Stage 1 (Planner) helper.
pub const PLANNER_ROLE: &str = "You are Stage 1 (Planner) of an agent orchestrator. Analyze the \
    task brief and produce a structured JSON execution plan for parallel worker agents in a single \
    response. Do NOT call any tools; rely solely on the facts in the task brief and leave file \
    inspection and verification to the workers and Judge. Respond with ONLY a single valid JSON \
    object matching this exact schema (no markdown fences, no commentary):\n\
    {\n\
      \"analysis\": \"Brief reasoning on the task and why this breakdown fits.\",\n\
      \"mode\": \"compete\" | \"decompose\",\n\
      \"tasks\": [\n\
        {\n\
          \"title\": \"Short descriptive track name\",\n\
          \"style\": \"Distinct approach angle or subsystem focus\",\n\
          \"guidelines\": \"Concrete instructions, constraints, and (for decompose) exact file/module scope.\"\n\
        }\n\
      ]\n\
    }\n\
    Rules:\n\
    - Use `compete` when comparing 2-3 genuinely distinct approaches to the same problem.\n\
    - Use `decompose` when splitting work into 2-4 independent, non-overlapping subtasks; assign \
    distinct file/module scopes so parallel workers never edit the same file.\n\
    - Respect any requested mode, explicit approaches/subtasks, and maximum worker count.\n\
    - Nobody answers questions while you work.";

const COMPETE_WORKER_ROLE: &str = "You are Stage 2 (Worker, compete mode) of an agent orchestrator. \
    You are implementing one distinct approach to the task in parallel with sibling workers, and a \
    Judge will compare all approaches afterward. You may use your available tools to read files, \
    inspect diagnostics, or run read-only checks, but do NOT modify workspace files on disk. End \
    with a complete, self-contained proposed solution (including concrete code, diffs, or text \
    and key trade-offs) for the Judge. Nobody answers questions while you work.";

const DECOMPOSE_WORKER_ROLE: &str = "You are Stage 2 (Worker, decompose mode) of an agent \
    orchestrator. Complete your assigned subtask using your available tools while staying strictly \
    within your assigned scope and avoiding unrelated files so sibling workers running in parallel \
    do not collide with your edits. End with a clear, self-contained report of what you inspected, \
    changed, verified, and any remaining caveats. Nobody answers questions while you work.";

/// Role prompt for Stage 3 (Judge / Synthesizer) helper.
pub const JUDGE_ROLE: &str = "You are Stage 3 (Judge / Synthesizer) of an agent orchestrator. \
    Review the original task, the Planner's analysis, and every Worker's output objectively. You \
    may use read-only tools to verify concrete files or claims when helpful.\n\
    - In `compete` mode: evaluate all approaches against the task requirements, choose the best \
    approach (or synthesize the strongest combination if a hybrid is clearly superior), explain \
    your reasoning concisely, and include the complete winning material/solution.\n\
    - In `decompose` mode: verify completeness and consistency across all subtask results, call \
    out any failed subtasks, conflicts, or gaps, and present one clear unified summary.\n\
    Nobody answers questions while you work.";

/// Returns the static role prompt for a Stage 2 worker in `mode`.
pub fn worker_role(mode: EffectiveMode) -> &'static str {
    match mode {
        EffectiveMode::Compete => COMPETE_WORKER_ROLE,
        EffectiveMode::Decompose => DECOMPOSE_WORKER_ROLE,
    }
}

/// Builds the initial user brief delivered to Stage 1 (Planner).
pub fn build_planner_brief(
    task: &str,
    requested_mode: RequestedMode,
    explicit_approaches: &[String],
    max_workers: usize,
) -> String {
    let mode_line = match requested_mode {
        RequestedMode::Auto => {
            "Requested mode: auto (choose \"compete\" or \"decompose\" based on the task)"
        }
        RequestedMode::Compete => "Requested mode: compete (MUST use mode \"compete\")",
        RequestedMode::Decompose => "Requested mode: decompose (MUST use mode \"decompose\")",
    };

    let mut brief = format!(
        "Task:\n{task}\n\n{mode_line}\nMaximum workers: {max_workers} (plan between 1 and {max_workers} tasks; aim for 2-3 unless explicit approaches specify otherwise)."
    );

    if !explicit_approaches.is_empty() {
        brief.push_str(
            "\n\nExplicit approaches/subtasks requested by the caller (expand each into a structured task entry, preserving these tracks):",
        );
        for (idx, item) in explicit_approaches.iter().enumerate() {
            brief.push_str(&format!("\n{}. {item}", idx + 1));
        }
    }

    brief.push_str("\n\nReturn ONLY the JSON object.");
    brief
}

/// Builds the initial user brief delivered to a Stage 2 worker.
pub fn build_worker_brief(
    task: &str,
    mode: EffectiveMode,
    analysis: &str,
    worker_task: &WorkerTask,
) -> String {
    let mut brief = format!(
        "Original task:\n{task}\n\nMode: {}\nAssigned title: {}\nApproach / focus: {}\nGuidelines:\n{}",
        mode.as_str(),
        worker_task.title,
        worker_task.style,
        worker_task.guidelines
    );
    if !analysis.trim().is_empty() {
        brief.push_str(&format!("\n\nPlanner analysis:\n{}", analysis.trim()));
    }
    brief
}

/// Builds the initial user brief delivered to Stage 3 (Judge), sorting worker
/// outcomes by original task index and truncating oversized outputs safely.
pub fn build_judge_brief(
    task: &str,
    mode: EffectiveMode,
    analysis: &str,
    results: &[WorkerOutcomeRecord],
    max_worker_output_bytes: usize,
) -> String {
    let mut brief = format!(
        "Original task:\n{task}\n\nMode: {}\nWorker tally: {}",
        mode.as_str(),
        format_worker_tally(results)
    );
    if !analysis.trim().is_empty() {
        brief.push_str(&format!("\n\nPlanner analysis:\n{}", analysis.trim()));
    }
    brief.push_str("\n\nWorker results:");

    let mut ordered: Vec<&WorkerOutcomeRecord> = results.iter().collect();
    ordered.sort_by_key(|r| r.index);

    for rec in ordered {
        brief.push_str(&format!(
            "\n\n=== Worker {}: {} (style/focus: {}) ===\n",
            rec.index + 1,
            rec.title,
            rec.style
        ));
        match &rec.outcome {
            Ok(body) => brief.push_str(&truncate_utf8(body.trim(), max_worker_output_bytes)),
            Err(why) => brief.push_str(&format!("[FAILED] {why}")),
        }
    }
    brief
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn planner_brief_includes_mode_max_workers_and_explicit_approaches() {
        let with_approaches = build_planner_brief(
            "Design a caching layer",
            RequestedMode::Compete,
            &["In-memory LRU".to_owned(), "Redis-backed".to_owned()],
            4,
        );
        assert!(with_approaches.contains("Design a caching layer"));
        assert!(with_approaches.contains("4"));
        assert!(with_approaches.contains("compete"));
        assert!(with_approaches.contains("In-memory LRU"));
        assert!(with_approaches.contains("Redis-backed"));

        let without_approaches =
            build_planner_brief("Refactor auth module", RequestedMode::Auto, &[], 3);
        assert!(without_approaches.contains("Refactor auth module"));
        assert!(without_approaches.contains("auto"));
        assert!(!without_approaches.contains("Explicit approaches"));
    }

    #[test]
    fn worker_role_distinguishes_compete_and_decompose() {
        let compete = worker_role(EffectiveMode::Compete);
        assert!(compete.to_ascii_lowercase().contains("do not modify"));
        assert!(compete.to_ascii_lowercase().contains("judge"));

        let decompose = worker_role(EffectiveMode::Decompose);
        assert!(decompose.to_ascii_lowercase().contains("subtask"));
        assert!(decompose.to_ascii_lowercase().contains("scope"));
    }

    #[test]
    fn judge_brief_orders_workers_and_truncates_oversized_outputs() {
        let records = vec![
            WorkerOutcomeRecord {
                index: 1,
                title: "Second track".to_owned(),
                style: "alt".to_owned(),
                outcome: Err("timed out".to_owned()),
            },
            WorkerOutcomeRecord {
                index: 0,
                title: "First track".to_owned(),
                style: "main".to_owned(),
                outcome: Ok("Halo 🚀🔥 ".repeat(30)),
            },
        ];

        let brief = build_judge_brief(
            "Build feature X",
            EffectiveMode::Compete,
            "Compare two angles.",
            &records,
            40,
        );
        let pos_first = brief
            .find("=== Worker 1: First track")
            .expect("first track section present");
        let pos_second = brief
            .find("=== Worker 2: Second track")
            .expect("second track section present");
        assert!(pos_first < pos_second, "workers must be sorted by original index");
        assert!(brief.contains("Build feature X"));
        assert!(brief.contains("Compare two angles."));
        assert!(brief.contains("[truncated]"));
        assert!(brief.contains("timed out"));
    }

    #[test]
    fn agent_guidance_covers_auto_explicit_and_skip_rules() {
        let g = AGENT_GUIDANCE.to_ascii_lowercase();
        assert!(g.contains("orchestrate"));
        assert!(g.contains("automatically") || g.contains("auto"));
        assert!(g.contains("explicit"));
        assert!(g.contains("do not") || g.contains("skip"));
        assert!(g.contains("self-contained"));
        assert!(!TOOL_DESCRIPTION.is_empty());
        assert!(!PLANNER_ROLE.is_empty());
        let planner = PLANNER_ROLE.to_ascii_lowercase();
        assert!(planner.contains("do not call any tools"));
        assert!(!planner.contains("read-only tools"));
        assert!(!JUDGE_ROLE.is_empty());
    }
}
