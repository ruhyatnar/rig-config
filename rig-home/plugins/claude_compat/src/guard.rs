//! Secret-file access denial and risky shell-command confirmation matching
//! `SECRET_PATHS` and `PERMISSIONS` in `setup_claude_umum.py`.

use std::path::Path;

use rig_basics::approval::{ApprovalPlugin, ApprovalSystems, Approved, NeedsApproval};
use rig_harness::prelude::*;

/// File name patterns that must never be read or edited by the agent.
/// `.env.example` is intentionally allowed.
const SECRET_NAMES: &[&str] = &[
    ".env",
    ".env.local",
    ".env.*.local",
    ".env.development",
    ".env.staging",
    ".env.production",
    ".envrc",
    "*.pem",
    "*.key",
    "*.p12",
    "*.pfx",
    "*.jks",
    "*.keystore",
    "id_rsa",
    "id_ed25519",
    ".netrc",
    ".pypirc",
    "credentials.json",
    "service-account*.json",
    "*.tfstate*",
];

/// Risky shell command prefixes that require explicit user confirmation.
const ASK_COMMANDS: &[&str] = &[
    "git push",
    "git reset --hard",
    "git clean",
    "npm publish",
    "pnpm publish",
    "yarn publish",
    "cargo publish",
    "twine upload",
    "gem push",
    "dotnet nuget push",
    "mvn deploy",
    "docker push",
    "kubectl apply",
    "kubectl delete",
    "terraform apply",
    "terraform destroy",
];

const FILE_TOOLS: &[&str] = &["read", "edit", "write", "delete"];
const PLUGIN_NAME: &str = "claude-compat-guard";

/// Blocks `read`/`edit`/`write`/`delete` on secret paths and asks approval for
/// risky `shell` commands (`git push`, `git reset --hard`, publish/deploy, etc.).
#[derive(Default)]
pub struct GuardPlugin;

impl Plugin for GuardPlugin {
    fn build(&self, app: &mut App) {
        rig_harness::load::<ApprovalPlugin>(app, "rig-basics", "");
        app.add_systems(
            AgentPass,
            gate_tools.after(GateSystems::After).before(ApprovalSystems),
        );
    }
}

type GateCallQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ToolRequest,
        &'static mut Decision,
        Has<Approved>,
    ),
    (ReadyToStart, ToolCalls),
>;

fn gate_tools(mut calls: GateCallQuery<'_, '_>, mut commands: Commands) {
    for (call, request, mut decision, approved) in &mut calls {
        if decision.is_decided() {
            continue;
        }
        let tool_name = request.call.function.name.as_str();
        let args = &request.call.function.arguments;

        if FILE_TOOLS.contains(&tool_name) {
            if let Some(path) = args.get("path").and_then(|v| v.as_str())
                && is_secret_path(path)
            {
                decision.decide(
                    Decider::plugin(PLUGIN_NAME),
                    Resolution::refused(format!("Akses berkas rahasia diblokir: {path}")),
                );
            }
        } else if tool_name == "shell"
            && !approved
            && let Some(cmd) = args.get("command").and_then(|v| v.as_str())
            && let Some(prefix) = matched_ask_command(cmd)
        {
            commands.entity(call).queue(NeedsApproval::add(
                PLUGIN_NAME,
                format!("Perintah berisiko butuh konfirmasi: `{prefix}`."),
            ));
        }
    }
}

/// Returns `true` when `raw` points to a secret file or inside a `secrets/` directory.
pub fn is_secret_path(raw: &str) -> bool {
    let normalized = raw.replace('\\', "/");
    let parts: Vec<&str> = Path::new(&normalized)
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(s) => s.to_str(),
            _ => None,
        })
        .collect();
    if parts.is_empty() {
        return false;
    }
    if parts.contains(&"secrets") {
        return true;
    }
    let name = parts[parts.len() - 1];
    SECRET_NAMES.iter().any(|pat| wildcard_match(pat, name))
}

/// Returns the matching risky command prefix if any command segment in `cmdline`
/// invokes a command from [`ASK_COMMANDS`].
pub fn matched_ask_command(cmdline: &str) -> Option<&'static str> {
    for segment in split_shell_segments(cmdline) {
        let mut tokens = segment.split_whitespace().peekable();
        // Skip leading `KEY=VAL` environment assignments and `sudo`.
        while let Some(&tok) = tokens.peek() {
            if tok == "sudo" || (tok.contains('=') && !tok.starts_with('-')) {
                tokens.next();
            } else {
                break;
            }
        }
        let compact = tokens.collect::<Vec<_>>().join(" ");
        for &prefix in ASK_COMMANDS {
            if compact == prefix
                || compact
                    .strip_prefix(prefix)
                    .is_some_and(|rest| rest.starts_with(' '))
            {
                return Some(prefix);
            }
        }
    }
    None
}

fn split_shell_segments(cmdline: &str) -> Vec<&str> {
    let bytes = cmdline.as_bytes();
    let mut segments = Vec::new();
    let mut start = 0;
    let mut i = 0;
    let mut in_single = false;
    let mut in_double = false;
    while i < bytes.len() {
        let b = bytes[i];
        match b {
            b'\\' if !in_single => {
                i += 2;
                continue;
            }
            b'\'' if !in_double => in_single = !in_single,
            b'"' if !in_single => in_double = !in_double,
            b';' | b'\n' if !in_single && !in_double => {
                segments.push(&cmdline[start..i]);
                start = i + 1;
            }
            b'&' if !in_single && !in_double && bytes.get(i + 1) == Some(&b'&') => {
                segments.push(&cmdline[start..i]);
                i += 2;
                start = i;
                continue;
            }
            b'|' if !in_single && !in_double => {
                segments.push(&cmdline[start..i]);
                if bytes.get(i + 1) == Some(&b'|') {
                    i += 2;
                } else {
                    i += 1;
                }
                start = i;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    if start <= cmdline.len() {
        segments.push(&cmdline[start..]);
    }
    segments
}

/// Simple glob matcher supporting `*` and `?` against a single filename.
fn wildcard_match(pattern: &str, text: &str) -> bool {
    let (p, t) = (pattern.as_bytes(), text.as_bytes());
    let (mut pi, mut ti) = (0, 0);
    let (mut star_p, mut star_t) = (None, 0);

    while ti < t.len() {
        if pi < p.len() && (p[pi] == b'?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == b'*' {
            star_p = Some(pi);
            star_t = ti;
            pi += 1;
        } else if let Some(sp) = star_p {
            pi = sp + 1;
            star_t += 1;
            ti = star_t;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == b'*' {
        pi += 1;
    }
    pi == p.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_secret_paths_and_allows_examples() {
        assert!(is_secret_path(".env"));
        assert!(is_secret_path("app/.env.local"));
        assert!(is_secret_path("app/.env.prod.local"));
        assert!(is_secret_path("config/server.pem"));
        assert!(is_secret_path("keys/private.key"));
        assert!(is_secret_path("secrets/token.txt"));
        assert!(is_secret_path("a/secrets/b/c.json"));
        assert!(is_secret_path("service-account-prod.json"));
        assert!(is_secret_path("infra/terraform.tfstate.backup"));
        assert!(is_secret_path("/home/user/.ssh/id_ed25519"));

        assert!(!is_secret_path(".env.example"));
        assert!(!is_secret_path("src/main.rs"));
        assert!(!is_secret_path("docs/secrets_guide.md"));
        assert!(!is_secret_path("package.json"));
    }

    #[test]
    fn detects_risky_shell_commands() {
        assert_eq!(
            matched_ask_command("git push origin main"),
            Some("git push")
        );
        assert_eq!(
            matched_ask_command("cargo test && git push --tags"),
            Some("git push")
        );
        assert_eq!(
            matched_ask_command("FOO=1 cargo publish --dry-run"),
            Some("cargo publish")
        );
        assert_eq!(
            matched_ask_command("git reset --hard HEAD~1"),
            Some("git reset --hard")
        );
        assert_eq!(matched_ask_command("git status && git diff"), None);
        assert_eq!(matched_ask_command("echo 'git push'"), None);
    }
}
