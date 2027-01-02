//! Shared helpers and ordering markers used across `claude_compat` modules.

use rig_harness::prelude::*;
use rig_harness::rig_core::effect::Answered;
use rig_harness::rig_core::message::ToolResultContent;
use rig_harness::rig_core::tool::ToolOutput;

/// Review system set for `SecurityGuidancePlugin`, ordered before
/// `LspReviewSystems`.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SecurityGuidanceSystems;

/// Appends `note` to a successful tool [`Outcome`], preserving any non-text
/// content blocks.
pub(crate) fn append_tool_note(outcome: &mut Outcome, note: &str) {
    let trimmed = note.trim();
    if trimmed.is_empty() {
        return;
    }
    let Ok(Answered::ToolResult { result }) = &outcome.0 else {
        return;
    };
    if result.is_error() {
        return;
    }
    let updated = if let Some(text) = result.output().as_text() {
        let joined = if text.trim().is_empty() {
            trimmed.to_owned()
        } else {
            format!("{text}\n\n{trimmed}")
        };
        ToolOutput::text(joined)
    } else {
        let mut blocks = result.output().as_content().to_vec();
        blocks.push(ToolResultContent::text(trimmed));
        match ToolOutput::content(blocks) {
            Ok(out) => out,
            Err(_) => return,
        }
    };
    let Some(resolution) = outcome.review() else {
        return;
    };
    let Ok(Answered::ToolResult { result }) = &mut resolution.0 else {
        return;
    };
    let taken = result.clone();
    *result = taken.with_output(updated);
}

/// Resolves a tool's `path` argument against `base`.
pub(crate) fn resolve_path(base: &std::path::Path, raw: &str) -> std::path::PathBuf {
    let path = std::path::Path::new(raw);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        base.join(path)
    }
}
