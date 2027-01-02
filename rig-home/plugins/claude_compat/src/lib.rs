//! Compatibility plugins bringing `setup_claude_umum.py` protections,
//! `security-guidance` hooks, and LSP diagnostics to the `rig` agent.

use rig_harness::prelude::*;

mod common;
pub mod guard;
pub mod lsp;
pub mod security_guidance;

pub use common::SecurityGuidanceSystems;
pub use guard::GuardPlugin;
pub use lsp::{LspPlugin, LspReviewSystems};
pub use security_guidance::SecurityGuidancePlugin;

/// Convenience plugin that loads [`GuardPlugin`], [`SecurityGuidancePlugin`],
/// and [`LspPlugin`] together.
#[derive(Default)]
pub struct ClaudeCompatPlugin;

impl Plugin for ClaudeCompatPlugin {
    fn build(&self, app: &mut App) {
        rig_harness::load::<GuardPlugin>(app, "claude_compat", "");
        rig_harness::load::<SecurityGuidancePlugin>(app, "claude_compat", "");
        rig_harness::load::<LspPlugin>(app, "claude_compat", "");
    }
}
