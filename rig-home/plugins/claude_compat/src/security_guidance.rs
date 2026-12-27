//! Bridges Claude Code's `security-guidance` plugin (`security_reminder_hook.py`)
//! into Rig's `Stage::Review` (`ReviewSystems::Edit`) in portable mode.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use rig_harness::host::session::SessionPaths;
use rig_harness::prelude::*;
use serde_json::{Value, json};

use crate::{append_tool_note, resolve_path};

/// Review system set for [`SecurityGuidancePlugin`], ordered before
/// [`crate::LspReviewSystems`].
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SecurityGuidanceSystems;

/// Runs installed `security-guidance` pattern warnings on `edit`/`write` and
/// key scanning / commit review on `shell` `git commit`/`git push`.
#[derive(Default)]
pub struct SecurityGuidancePlugin;

impl Plugin for SecurityGuidancePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ProjectRoot>()
            .configure_sets(
                AgentPass,
                SecurityGuidanceSystems.in_set(ReviewSystems::Edit),
            )
            .add_systems(AgentPass, review_security.in_set(SecurityGuidanceSystems));
    }
}

fn review_security(
    mut calls: Query<(&ToolRequest, &mut Outcome, Option<&ForAgent>), (ReadyToSettle, ToolCalls)>,
    work_dirs: Query<&WorkDir>,
    project_root: Res<ProjectRoot>,
    session_paths: Option<Res<SessionPaths>>,
) {
    if disabled() {
        return;
    }
    let Some(hook_path) = find_hook_script() else {
        return;
    };
    let session_id = session_paths
        .as_deref()
        .and_then(|paths| paths.0.id())
        .map(|id| format!("rig-{id}"))
        .unwrap_or_else(|| format!("rig-{}", std::process::id()));

    for (request, mut outcome, for_agent) in &mut calls {
        let Ok(rig_harness::rig_core::effect::Answered::ToolResult { result }) = &outcome.0 else {
            continue;
        };
        if result.is_error() {
            continue;
        }

        let base = for_agent
            .and_then(|ForAgent(agent)| work_dirs.get(*agent).ok())
            .map(|dir| dir.0.as_path())
            .unwrap_or(project_root.0.as_path());

        let tool_name = request.call.function.name.as_str();
        let args = &request.call.function.arguments;

        let (payload, is_git_hook) = match tool_name {
            "write" => {
                let Some(path) = args.get("path").and_then(|v| v.as_str()) else {
                    continue;
                };
                let content = args.get("content").and_then(|v| v.as_str()).unwrap_or("");
                let abs = resolve_path(base, path);
                (
                    json!({
                        "hook_event_name": "PostToolUse",
                        "session_id": &session_id,
                        "cwd": base.display().to_string(),
                        "tool_name": "Write",
                        "tool_input": {
                            "file_path": abs.display().to_string(),
                            "content": content,
                        }
                    }),
                    false,
                )
            }
            "edit" => {
                let Some(path) = args.get("path").and_then(|v| v.as_str()) else {
                    continue;
                };
                let edits: Vec<Value> = args
                    .get("edits")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .map(|item| {
                                json!({
                                    "old_string": item.get("old_text").and_then(|v| v.as_str()).unwrap_or(""),
                                    "new_string": item.get("new_text").and_then(|v| v.as_str()).unwrap_or(""),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let abs = resolve_path(base, path);
                (
                    json!({
                        "hook_event_name": "PostToolUse",
                        "session_id": &session_id,
                        "cwd": base.display().to_string(),
                        "tool_name": "MultiEdit",
                        "tool_input": {
                            "file_path": abs.display().to_string(),
                            "edits": edits,
                        }
                    }),
                    false,
                )
            }
            "shell" => {
                let Some(cmd) = args.get("command").and_then(|v| v.as_str()) else {
                    continue;
                };
                if !is_git_commit_or_push(cmd) {
                    continue;
                }
                (
                    json!({
                        "hook_event_name": "PostToolUse",
                        "session_id": &session_id,
                        "cwd": base.display().to_string(),
                        "tool_name": "Bash",
                        "tool_input": {
                            "command": cmd,
                        }
                    }),
                    true,
                )
            }
            _ => continue,
        };

        if let Some(warning) = run_hook(&hook_path, base, &payload, is_git_hook, None) {
            append_tool_note(&mut outcome, &warning);
        }
    }
}

fn disabled() -> bool {
    std::env::var("SECURITY_GUIDANCE_DISABLE").ok().as_deref() == Some("1")
        || std::env::var("ENABLE_SECURITY_REMINDER").ok().as_deref() == Some("0")
}

/// Finds `security_reminder_hook.py` from `SECURITY_GUIDANCE_HOOK` or the
/// latest cached Claude Code `security-guidance` plugin installation.
pub fn find_hook_script() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("SECURITY_GUIDANCE_HOOK") {
        let path = PathBuf::from(explicit);
        if path.is_file() {
            return Some(path);
        }
    }
    let home = std::env::home_dir()?;
    let base = home.join(".claude/plugins/cache/claude-plugins-official/security-guidance");
    let mut versions: Vec<PathBuf> = std::fs::read_dir(base)
        .ok()?
        .flatten()
        .map(|e| e.path().join("hooks/security_reminder_hook.py"))
        .filter(|p| p.is_file())
        .collect();
    versions.sort();
    versions.pop()
}

pub fn is_git_commit_or_push(cmd: &str) -> bool {
    cmd.split([';', '&', '|', '\n']).any(|seg| {
        let words: Vec<&str> = seg.split_whitespace().collect();
        words.iter().position(|&w| w == "git").is_some_and(|idx| {
            words[idx + 1..]
                .iter()
                .any(|&w| w == "commit" || w == "push")
        })
    })
}

fn run_hook(
    hook_path: &Path,
    cwd: &Path,
    payload: &Value,
    is_git_hook: bool,
    state_dir: Option<&Path>,
) -> Option<String> {
    let plugin_root = hook_path.parent()?.parent()?;
    let mut cmd = Command::new("python3");
    cmd.arg(hook_path)
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .env("SECURITY_GUIDANCE_PORTABLE_OUTPUT", "1")
        .env("ENABLE_STOP_REVIEW", "0")
        .env("CLAUDE_PLUGIN_ROOT", plugin_root);
    if let Some(dir) = state_dir {
        cmd.env("SECURITY_WARNINGS_STATE_DIR", dir);
    }

    // Keep edit/write checks instant and offline (layer 1 regex rules only).
    if !is_git_hook {
        cmd.env("ENABLE_CODE_SECURITY_REVIEW", "0");
    } else if std::env::var_os("SG_AGENTIC_MODEL").is_none() {
        cmd.env("SG_AGENTIC_MODEL", "claude-sonnet-5-6");
    }

    let mut child = cmd.spawn().ok()?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(payload.to_string().as_bytes());
    }
    let output = child.wait_with_output().ok()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    extract_warning(&stdout)
}

pub fn extract_warning(stdout: &str) -> Option<String> {
    for line in stdout.lines().rev() {
        let trimmed = line.trim();
        if !trimmed.starts_with('{') {
            continue;
        }
        let Ok(value) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        if let Some(ctx) = value
            .pointer("/hookSpecificOutput/additionalContext")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
        {
            return Some(ctx.to_owned());
        }
        if let Some(msg) = value
            .get("systemMessage")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
        {
            return Some(msg.to_owned());
        }
        if let Some(reason) = value
            .get("reason")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
        {
            return Some(reason.to_owned());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_git_commit_and_push_only() {
        assert!(is_git_commit_or_push("git commit -m 'msg'"));
        assert!(is_git_commit_or_push("cargo test && git push origin main"));
        assert!(!is_git_commit_or_push("git status"));
        assert!(!is_git_commit_or_push("cargo clippy"));
    }

    #[test]
    fn extracts_portable_warning_from_json() {
        let sample = r#"{"hookSpecificOutput":{"hookEventName":"PostToolUse","additionalContext":"Security Warning: unsafe pickle"}}"#;
        assert_eq!(
            extract_warning(sample).as_deref(),
            Some("Security Warning: unsafe pickle")
        );
        assert_eq!(extract_warning("{}"), None);
    }

    #[test]
    fn hook_script_detects_unsafe_pickle_when_installed() {
        let Some(hook) = find_hook_script() else {
            return;
        };
        let unique = format!(
            "{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let state_dir = std::env::temp_dir().join(format!("rig_sec_test_{unique}"));
        std::fs::create_dir_all(&state_dir).unwrap();
        let payload = json!({
            "hook_event_name": "PostToolUse",
            "session_id": format!("rig-unit-test-{unique}"),
            "cwd": "/tmp",
            "tool_name": "Write",
            "tool_input": {
                "file_path": "/tmp/rig_sec_test.py",
                "content": "import pickle\npickle.loads(data)\n"
            }
        });
        let warning = run_hook(&hook, Path::new("/tmp"), &payload, false, Some(&state_dir));
        let _ = std::fs::remove_dir_all(&state_dir);
        assert!(
            warning.as_deref().is_some_and(|w| w.contains("pickle")),
            "expected pickle warning, got {warning:?}"
        );
    }
}
