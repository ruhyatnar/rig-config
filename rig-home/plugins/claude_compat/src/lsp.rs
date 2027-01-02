//! LSP diagnostics integration for the language servers configured by
//! `setup_claude_umum.py`: automatic post-edit diagnostics plus an explicit
//! `lsp_diagnostics` tool.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use rig_harness::prelude::*;
use rig_harness::rig_core::tool::{ToolContext, ToolExecutionError};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::common::{SecurityGuidanceSystems, append_tool_note, resolve_path};

/// Review system set for [`LspPlugin`], ordered after [`SecurityGuidanceSystems`].
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LspReviewSystems;

/// Connects installed LSP language servers (`rust-analyzer`,
/// `typescript-language-server`, `pyright-langserver`, `gopls`, `clangd`, etc.)
/// to Rig: appends post-edit diagnostics and registers `lsp_diagnostics`.
#[derive(Default)]
pub struct LspPlugin;

impl Plugin for LspPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ProjectRoot>();
        let root = app.world().resource::<ProjectRoot>().0.clone();
        let manager = Arc::new(LspManager::default());
        app.insert_resource(LspManagerRes(manager.clone()))
            .configure_sets(
                AgentPass,
                LspReviewSystems
                    .in_set(ReviewSystems::Edit)
                    .after(SecurityGuidanceSystems),
            )
            .add_systems(AgentPass, review_after_edit.in_set(LspReviewSystems))
            .add_systems(Last, shutdown_servers.run_if(on_message::<AppExit>))
            .add_tool(LspDiagnosticsTool { manager, root });
    }
}

#[derive(Resource, Clone)]
struct LspManagerRes(Arc<LspManager>);

fn shutdown_servers(manager: Res<LspManagerRes>) {
    manager.0.shutdown_all();
}

fn review_after_edit(
    mut calls: Query<(&ToolRequest, &mut Outcome, Option<&ForAgent>), (ReadyToSettle, ToolCalls)>,
    work_dirs: Query<&WorkDir>,
    project_root: Res<ProjectRoot>,
    manager: Res<LspManagerRes>,
) {
    for (request, mut outcome, for_agent) in &mut calls {
        let tool_name = request.call.function.name.as_str();
        if tool_name != "edit" && tool_name != "write" {
            continue;
        }
        let Ok(rig_harness::rig_core::effect::Answered::ToolResult { result }) = &outcome.0 else {
            continue;
        };
        if result.is_error() {
            continue;
        }
        let Some(raw_path) = request
            .call
            .function
            .arguments
            .get("path")
            .and_then(|v| v.as_str())
        else {
            continue;
        };
        let base = for_agent
            .and_then(|ForAgent(agent)| work_dirs.get(*agent).ok())
            .map(|dir| dir.0.as_path())
            .unwrap_or(project_root.0.as_path());
        let file = resolve_path(base, raw_path);
        // Short bounded wait after edits so editing stays responsive while warm
        // language servers report diagnostics immediately.
        if let Ok(Some(report)) =
            manager
                .0
                .check_file(&file, base, Duration::from_millis(1500), false)
        {
            append_tool_note(&mut outcome, &report);
        }
    }
}

/// Arguments for the `lsp_diagnostics` tool.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LspDiagnosticsArgs {
    /// Path to the source file to inspect (relative to the project root or absolute).
    pub path: String,
    /// Optional timeout in seconds to wait for language server diagnostics (default: 8, max: 30).
    #[serde(default)]
    pub timeout_secs: Option<u64>,
}

struct LspDiagnosticsTool {
    manager: Arc<LspManager>,
    root: PathBuf,
}

impl Tool for LspDiagnosticsTool {
    const NAME: &'static str = "lsp_diagnostics";
    type Args = LspDiagnosticsArgs;
    type Output = String;
    type Error = ToolExecutionError;

    fn description(&self) -> String {
        "Query the installed LSP language server (rust-analyzer, typescript-language-server, \
         tsc --lsp, pyright-langserver, gopls, clangd, etc.) for compiler/type diagnostics on a \
         source file."
            .to_owned()
    }

    fn parameters(&self) -> Value {
        rig_harness::rig_core::tool::args_schema::<Self::Args>()
    }

    async fn call(
        &self,
        _: &mut ToolContext,
        args: Self::Args,
    ) -> Result<Self::Output, Self::Error> {
        let file = resolve_path(&self.root, &args.path);
        let secs = args.timeout_secs.unwrap_or(8).clamp(1, 30);
        let manager = self.manager.clone();
        let root = self.root.clone();
        let wait = Duration::from_secs(secs);

        // Run blocking LSP I/O on a dedicated thread so the async runtime stays free.
        let handle = std::thread::spawn(move || manager.check_file(&file, &root, wait, true));
        match handle.join() {
            Ok(Ok(Some(report))) => Ok(report),
            Ok(Ok(None)) => Ok(format!("No LSP errors or warnings for {}.", args.path)),
            Ok(Err(err)) => Err(ToolExecutionError::other(err)),
            Err(_) => Err(ToolExecutionError::other("LSP worker thread panicked")),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct ServerCandidate {
    name: &'static str,
    binary: &'static str,
    args: &'static [&'static str],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct LanguageSpec {
    server_key: &'static str,
    language_id: &'static str,
    servers: &'static [ServerCandidate],
    root_markers: &'static [&'static str],
}

// TypeScript 7 removes `lib/tsserver.js` and ships its own native LSP behind
// `tsc --lsp --stdio`, so fall back to it when `typescript-language-server`
// cannot find a compatible TypeScript installation.
const TS_SERVERS: &[ServerCandidate] = &[
    ServerCandidate {
        name: "typescript-language-server",
        binary: "typescript-language-server",
        args: &["--stdio"],
    },
    ServerCandidate {
        name: "tsc",
        binary: "tsc",
        args: &["--lsp", "--stdio"],
    },
];

const RUST_SERVER: ServerCandidate = ServerCandidate {
    name: "rust-analyzer",
    binary: "rust-analyzer",
    args: &[],
};
const PYRIGHT_SERVER: ServerCandidate = ServerCandidate {
    name: "pyright-langserver",
    binary: "pyright-langserver",
    args: &["--stdio"],
};
const GOPLS_SERVER: ServerCandidate = ServerCandidate {
    name: "gopls",
    binary: "gopls",
    args: &[],
};
const CLANGD_SERVER: ServerCandidate = ServerCandidate {
    name: "clangd",
    binary: "clangd",
    args: &[],
};
const INTELEPHENSE_SERVER: ServerCandidate = ServerCandidate {
    name: "intelephense",
    binary: "intelephense",
    args: &["--stdio"],
};
const JDTLS_SERVER: ServerCandidate = ServerCandidate {
    name: "jdtls",
    binary: "jdtls",
    args: &[],
};
const KOTLIN_SERVER: ServerCandidate = ServerCandidate {
    name: "kotlin-lsp",
    binary: "kotlin-lsp",
    args: &[],
};
const CSHARP_SERVER: ServerCandidate = ServerCandidate {
    name: "csharp-ls",
    binary: "csharp-ls",
    args: &[],
};
const RUBY_SERVER: ServerCandidate = ServerCandidate {
    name: "ruby-lsp",
    binary: "ruby-lsp",
    args: &[],
};
const SOURCEKIT_SERVER: ServerCandidate = ServerCandidate {
    name: "sourcekit-lsp",
    binary: "sourcekit-lsp",
    args: &[],
};
const LUA_SERVER: ServerCandidate = ServerCandidate {
    name: "lua-language-server",
    binary: "lua-language-server",
    args: &[],
};

struct LanguageEntry {
    extensions: &'static [&'static str],
    spec: LanguageSpec,
}

const LANGUAGE_TABLE: &[LanguageEntry] = &[
    LanguageEntry {
        extensions: &["rs"],
        spec: LanguageSpec {
            server_key: "rust-analyzer",
            language_id: "rust",
            servers: &[RUST_SERVER],
            root_markers: &["Cargo.toml"],
        },
    },
    LanguageEntry {
        extensions: &["ts", "mts", "cts"],
        spec: LanguageSpec {
            server_key: "typescript-language-server",
            language_id: "typescript",
            servers: TS_SERVERS,
            root_markers: &["tsconfig.json", "package.json"],
        },
    },
    LanguageEntry {
        extensions: &["tsx"],
        spec: LanguageSpec {
            server_key: "typescript-language-server",
            language_id: "typescriptreact",
            servers: TS_SERVERS,
            root_markers: &["tsconfig.json", "package.json"],
        },
    },
    LanguageEntry {
        extensions: &["js", "mjs", "cjs"],
        spec: LanguageSpec {
            server_key: "typescript-language-server",
            language_id: "javascript",
            servers: TS_SERVERS,
            root_markers: &["tsconfig.json", "jsconfig.json", "package.json"],
        },
    },
    LanguageEntry {
        extensions: &["jsx"],
        spec: LanguageSpec {
            server_key: "typescript-language-server",
            language_id: "javascriptreact",
            servers: TS_SERVERS,
            root_markers: &["tsconfig.json", "jsconfig.json", "package.json"],
        },
    },
    LanguageEntry {
        extensions: &["py"],
        spec: LanguageSpec {
            server_key: "pyright-langserver",
            language_id: "python",
            servers: &[PYRIGHT_SERVER],
            root_markers: &["pyrightconfig.json", "pyproject.toml", "setup.py"],
        },
    },
    LanguageEntry {
        extensions: &["go"],
        spec: LanguageSpec {
            server_key: "gopls",
            language_id: "go",
            servers: &[GOPLS_SERVER],
            root_markers: &["go.mod"],
        },
    },
    LanguageEntry {
        extensions: &["c", "h"],
        spec: LanguageSpec {
            server_key: "clangd",
            language_id: "c",
            servers: &[CLANGD_SERVER],
            root_markers: &["compile_commands.json", "CMakeLists.txt"],
        },
    },
    LanguageEntry {
        extensions: &["cpp", "cc", "cxx", "hpp"],
        spec: LanguageSpec {
            server_key: "clangd",
            language_id: "cpp",
            servers: &[CLANGD_SERVER],
            root_markers: &["compile_commands.json", "CMakeLists.txt"],
        },
    },
    LanguageEntry {
        extensions: &["php"],
        spec: LanguageSpec {
            server_key: "intelephense",
            language_id: "php",
            servers: &[INTELEPHENSE_SERVER],
            root_markers: &["composer.json"],
        },
    },
    LanguageEntry {
        extensions: &["java"],
        spec: LanguageSpec {
            server_key: "jdtls",
            language_id: "java",
            servers: &[JDTLS_SERVER],
            root_markers: &["pom.xml", "build.gradle", "build.gradle.kts"],
        },
    },
    LanguageEntry {
        extensions: &["kt", "kts"],
        spec: LanguageSpec {
            server_key: "kotlin-lsp",
            language_id: "kotlin",
            servers: &[KOTLIN_SERVER],
            root_markers: &["build.gradle.kts", "build.gradle", "pom.xml"],
        },
    },
    LanguageEntry {
        extensions: &["cs"],
        spec: LanguageSpec {
            server_key: "csharp-ls",
            language_id: "csharp",
            servers: &[CSHARP_SERVER],
            root_markers: &[],
        },
    },
    LanguageEntry {
        extensions: &["rb"],
        spec: LanguageSpec {
            server_key: "ruby-lsp",
            language_id: "ruby",
            servers: &[RUBY_SERVER],
            root_markers: &["Gemfile"],
        },
    },
    LanguageEntry {
        extensions: &["swift"],
        spec: LanguageSpec {
            server_key: "sourcekit-lsp",
            language_id: "swift",
            servers: &[SOURCEKIT_SERVER],
            root_markers: &["Package.swift"],
        },
    },
    LanguageEntry {
        extensions: &["lua"],
        spec: LanguageSpec {
            server_key: "lua-language-server",
            language_id: "lua",
            servers: &[LUA_SERVER],
            root_markers: &[".luarc.json"],
        },
    },
];

fn language_for_path(path: &Path) -> Option<LanguageSpec> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    LANGUAGE_TABLE
        .iter()
        .find(|entry| entry.extensions.contains(&ext.as_str()))
        .map(|entry| entry.spec)
}

/// Finds the nearest directory containing one of `markers` between `file` and `fallback_root`.
fn workspace_root_for(file: &Path, fallback_root: &Path, markers: &[&str]) -> PathBuf {
    let canonical_root = fallback_root
        .canonicalize()
        .unwrap_or_else(|_| fallback_root.to_path_buf());
    let mut cur = file.parent();
    while let Some(dir) = cur {
        if markers.iter().any(|m| dir.join(m).is_file()) {
            return dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
        }
        if dir == fallback_root || dir == canonical_root {
            break;
        }
        cur = dir.parent();
    }
    canonical_root
}

/// Resolves an LSP binary from `PATH`, `~/.cargo/bin`, `~/.local/bin`, or fnm's
/// permanent node installation directory (so Node-based servers work even outside
/// fnm interactive shells).
fn resolve_server_command(binary: &str, extra_args: &[&str]) -> Option<(PathBuf, Vec<String>)> {
    if let Some(found) = find_on_path(binary) {
        return Some(wrap_js_if_needed(found, extra_args));
    }
    let home = std::env::home_dir()?;
    for dir in [home.join(".cargo/bin"), home.join(".local/bin")] {
        let cand = dir.join(binary);
        if is_executable(&cand) {
            return Some(wrap_js_if_needed(cand, extra_args));
        }
    }
    find_fnm_binary(&home, binary, extra_args)
}

/// Checks permanent fnm node installations in descending version order.
fn find_fnm_binary(
    home: &Path,
    binary: &str,
    extra_args: &[&str],
) -> Option<(PathBuf, Vec<String>)> {
    let entries = std::fs::read_dir(home.join(".local/share/fnm/node-versions")).ok()?;
    let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    dirs.sort();
    for ver_dir in dirs.into_iter().rev() {
        let bin_dir = ver_dir.join("installation/bin");
        let cand = bin_dir.join(binary);
        if !is_executable(&cand) {
            continue;
        }
        let node = bin_dir.join("node");
        let real = cand.canonicalize().unwrap_or(cand);
        if is_node_script(&real) && is_executable(&node) {
            let mut args = vec![real.display().to_string()];
            args.extend(extra_args.iter().map(|s| (*s).to_owned()));
            return Some((node, args));
        }
        let args = extra_args.iter().map(|s| (*s).to_owned()).collect();
        return Some((real, args));
    }
    None
}

fn wrap_js_if_needed(found: PathBuf, extra_args: &[&str]) -> (PathBuf, Vec<String>) {
    let real = found.canonicalize().unwrap_or_else(|_| found.clone());
    if is_node_script(&real)
        && let Some(node) = find_on_path("node")
    {
        let mut args = vec![real.display().to_string()];
        args.extend(extra_args.iter().map(|s| (*s).to_owned()));
        return (node, args);
    }
    let args = extra_args.iter().map(|s| (*s).to_owned()).collect();
    (found, args)
}

fn is_node_script(path: &Path) -> bool {
    if matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("js" | "mjs" | "cjs")
    ) {
        return true;
    }
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut head = [0u8; 64];
    let Ok(n) = file.read(&mut head) else {
        return false;
    };
    let line = std::str::from_utf8(&head[..n]).unwrap_or("");
    let first = line.lines().next().unwrap_or("").trim();
    first.starts_with("#!") && (first.ends_with("/node") || first.ends_with(" node"))
}

fn find_on_path(binary: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let cand = dir.join(binary);
        if is_executable(&cand) {
            return Some(cand);
        }
    }
    None
}

fn is_executable(path: &Path) -> bool {
    path.is_file()
}

fn file_uri(path: &Path) -> String {
    let abs = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let mut encoded = String::from("file://");
    for byte in abs.to_string_lossy().as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' | b':' => {
                encoded.push(*byte as char);
            }
            other => {
                encoded.push_str(&format!("%{other:02X}"));
            }
        }
    }
    encoded
}

#[derive(Default)]
struct LspManager {
    sessions: Mutex<HashMap<(&'static str, PathBuf), Arc<LspSession>>>,
}

impl LspManager {
    fn check_file(
        &self,
        file: &Path,
        fallback_root: &Path,
        wait: Duration,
        explicit: bool,
    ) -> Result<Option<String>, String> {
        let Some(spec) = language_for_path(file) else {
            return if explicit {
                Err(format!("No LSP language mapping for {}", file.display()))
            } else {
                Ok(None)
            };
        };
        if !file.is_file() {
            return Err(format!("File not found: {}", file.display()));
        }
        let ws_root = workspace_root_for(file, fallback_root, spec.root_markers);
        let session = self.get_or_start(spec, &ws_root, explicit)?;
        let Some(session) = session else {
            return Ok(None);
        };
        session.check_file(file, spec.language_id, wait, explicit)
    }

    fn get_or_start(
        &self,
        spec: LanguageSpec,
        ws_root: &Path,
        explicit: bool,
    ) -> Result<Option<Arc<LspSession>>, String> {
        let key = (spec.server_key, ws_root.to_path_buf());
        {
            let mut guard = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(existing) = guard.get(&key) {
                if existing.is_alive() {
                    return Ok(Some(existing.clone()));
                }
                guard.remove(&key);
            }
        }

        let mut last_err: Option<String> = None;
        for cand in spec.servers {
            let Some((program, args)) = resolve_server_command(cand.binary, cand.args) else {
                continue;
            };
            match LspSession::start(cand.name, &program, &args, ws_root) {
                Ok(session) => {
                    let session = Arc::new(session);
                    let mut guard = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
                    guard.insert(key, session.clone());
                    return Ok(Some(session));
                }
                Err(err) => {
                    last_err = Some(err);
                }
            }
        }

        if explicit {
            Err(last_err.unwrap_or_else(|| {
                format!(
                    "Language server `{}` is not installed or not found.",
                    spec.server_key
                )
            }))
        } else {
            Ok(None)
        }
    }

    fn shutdown_all(&self) {
        let sessions: Vec<Arc<LspSession>> = {
            let mut guard = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            guard.drain().map(|(_, s)| s).collect()
        };
        for session in sessions {
            session.shutdown();
        }
    }
}

#[derive(Clone, Debug)]
struct DiagnosticEntry {
    line: u64,
    col: u64,
    severity: u64,
    message: String,
    source: Option<String>,
}

enum PullResponse {
    Full(Vec<DiagnosticEntry>),
    Unchanged,
    Error(String),
}

#[derive(Default)]
struct SharedState {
    initialized: bool,
    init_error: Option<String>,
    supports_pull_diagnostics: bool,
    dead: bool,
    /// `uri -> (revision, diagnostics)`
    diagnostics: HashMap<String, (u64, Vec<DiagnosticEntry>)>,
    /// `request_id -> response to textDocument/diagnostic`
    pull_responses: HashMap<u64, PullResponse>,
}

struct LspSession {
    server_name: &'static str,
    stdin: Arc<Mutex<ChildStdin>>,
    child: Mutex<Child>,
    versions: Mutex<HashMap<String, i64>>,
    next_id: AtomicU64,
    state: Arc<(Mutex<SharedState>, Condvar)>,
}

impl LspSession {
    fn start(
        server_name: &'static str,
        program: &Path,
        args: &[String],
        ws_root: &Path,
    ) -> Result<Self, String> {
        let mut child = Command::new(program)
            .args(args)
            .current_dir(ws_root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Failed to start `{server_name}`: {e}"))?;

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| format!("`{server_name}` stdin unavailable"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| format!("`{server_name}` stdout unavailable"))?;

        let stdin = Arc::new(Mutex::new(stdin));
        let state = Arc::new((Mutex::new(SharedState::default()), Condvar::new()));

        let reader_state = state.clone();
        let reader_stdin = stdin.clone();
        std::thread::spawn(move || reader_loop(stdout, reader_stdin, reader_state));

        let session = Self {
            server_name,
            stdin,
            child: Mutex::new(child),
            versions: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(2),
            state,
        };

        let root_uri = file_uri(ws_root);
        let init = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "processId": std::process::id(),
                "rootUri": root_uri,
                "capabilities": {
                    "textDocument": {
                        "diagnostic": { "dynamicRegistration": false },
                        "publishDiagnostics": { "relatedInformation": true },
                        "synchronization": { "didSave": true }
                    },
                    "workspace": {
                        "configuration": true,
                        "workspaceFolders": true
                    }
                },
                "workspaceFolders": [{
                    "uri": root_uri,
                    "name": ws_root.file_name().and_then(|s| s.to_str()).unwrap_or("workspace")
                }]
            }
        });
        session.send(&init)?;
        if let Err(err) = session.wait_initialized(Duration::from_secs(8)) {
            session.shutdown();
            return Err(err);
        }
        session.send(&json!({
            "jsonrpc": "2.0",
            "method": "initialized",
            "params": {}
        }))?;
        Ok(session)
    }

    fn is_alive(&self) -> bool {
        let (lock, _) = &*self.state;
        let state = lock.lock().unwrap_or_else(|e| e.into_inner());
        !state.dead
    }

    fn wait_initialized(&self, timeout: Duration) -> Result<(), String> {
        let (lock, cvar) = &*self.state;
        let deadline = Instant::now() + timeout;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        while !guard.initialized && guard.init_error.is_none() && !guard.dead {
            let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            let (next, res) = cvar
                .wait_timeout(guard, rem)
                .unwrap_or_else(|e| e.into_inner());
            guard = next;
            if res.timed_out() {
                break;
            }
        }
        if guard.initialized {
            Ok(())
        } else if let Some(err) = guard.init_error.take() {
            Err(format!(
                "`{}` LSP initialize failed: {err}",
                self.server_name
            ))
        } else if guard.dead {
            Err(format!(
                "`{}` exited during LSP initialize",
                self.server_name
            ))
        } else {
            Err(format!(
                "`{}` timed out during LSP initialize",
                self.server_name
            ))
        }
    }

    fn send(&self, msg: &Value) -> Result<(), String> {
        let mut stdin = self.stdin.lock().unwrap_or_else(|e| e.into_inner());
        write_lsp_message(&mut *stdin, msg)
    }

    fn send_document_sync(
        &self,
        uri: &str,
        language_id: &str,
        text: &str,
        next_ver: i64,
    ) -> Result<(), String> {
        let sync_msg = if next_ver == 1 {
            json!({
                "jsonrpc": "2.0",
                "method": "textDocument/didOpen",
                "params": {
                    "textDocument": {
                        "uri": uri,
                        "languageId": language_id,
                        "version": 1,
                        "text": text,
                    }
                }
            })
        } else {
            json!({
                "jsonrpc": "2.0",
                "method": "textDocument/didChange",
                "params": {
                    "textDocument": {
                        "uri": uri,
                        "version": next_ver,
                    },
                    "contentChanges": [{ "text": text }]
                }
            })
        };
        self.send(&sync_msg)?;
        self.send(&json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didSave",
            "params": {
                "textDocument": { "uri": uri },
                "text": text,
            }
        }))
    }

    fn wait_pull_diagnostics(
        &self,
        uri: &str,
        deadline: Instant,
    ) -> Result<(bool, Vec<DiagnosticEntry>), String> {
        let req_id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.send(&json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "method": "textDocument/diagnostic",
            "params": { "textDocument": { "uri": uri } }
        }))?;

        let (lock, cvar) = &*self.state;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        while !guard.dead && !guard.pull_responses.contains_key(&req_id) {
            let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            let (next, res) = cvar
                .wait_timeout(guard, rem)
                .unwrap_or_else(|e| e.into_inner());
            guard = next;
            if res.timed_out() {
                break;
            }
        }

        let cached = |g: &SharedState| {
            g.diagnostics
                .get(uri)
                .map(|(_, d)| d.clone())
                .unwrap_or_default()
        };
        match guard.pull_responses.remove(&req_id) {
            Some(PullResponse::Full(entries)) => {
                let next_rev = guard
                    .diagnostics
                    .get(uri)
                    .map(|(rev, _)| rev + 1)
                    .unwrap_or(1);
                guard
                    .diagnostics
                    .insert(uri.to_owned(), (next_rev, entries.clone()));
                Ok((true, entries))
            }
            Some(PullResponse::Unchanged) => Ok((true, cached(&guard))),
            Some(PullResponse::Error(err)) => {
                Err(format!("`{}` diagnostics failed: {err}", self.server_name))
            }
            None => Ok((false, cached(&guard))),
        }
    }

    fn wait_push_diagnostics(
        &self,
        uri: &str,
        before_rev: u64,
        deadline: Instant,
    ) -> (bool, Vec<DiagnosticEntry>) {
        let (lock, cvar) = &*self.state;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        while !guard.dead {
            if guard
                .diagnostics
                .get(uri)
                .is_some_and(|(rev, _)| *rev > before_rev)
            {
                break;
            }
            let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            let (next, res) = cvar
                .wait_timeout(guard, rem)
                .unwrap_or_else(|e| e.into_inner());
            guard = next;
            if res.timed_out() {
                break;
            }
        }

        let fresh = guard
            .diagnostics
            .get(uri)
            .is_some_and(|(rev, _)| *rev > before_rev);
        let cached = guard
            .diagnostics
            .get(uri)
            .map(|(_, d)| d.clone())
            .unwrap_or_default();
        (fresh, cached)
    }

    fn format_diagnostics(
        &self,
        file: &Path,
        diags: &[DiagnosticEntry],
        got_fresh: bool,
        explicit: bool,
        wait: Duration,
    ) -> Option<String> {
        let important: Vec<&DiagnosticEntry> = diags.iter().filter(|d| d.severity <= 2).collect();
        if important.is_empty() {
            if explicit && !got_fresh {
                return Some(format!(
                    "LSP ({}) is still indexing {}; no diagnostics received within {}s yet.",
                    self.server_name,
                    file.display(),
                    wait.as_secs()
                ));
            }
            return None;
        }

        let mut lines = vec![format!(
            "LSP diagnostics ({}) for {}:",
            self.server_name,
            file.display()
        )];
        for d in important.iter().take(20) {
            let sev = if d.severity == 1 { "error" } else { "warning" };
            let src = d
                .source
                .as_deref()
                .map(|s| format!(" [{s}]"))
                .unwrap_or_default();
            let msg = d.message.lines().next().unwrap_or("").trim();
            lines.push(format!("  {}:{}: {sev}{src}: {msg}", d.line, d.col));
        }
        if important.len() > 20 {
            lines.push(format!("  ... and {} more", important.len() - 20));
        }
        Some(lines.join("\n"))
    }

    fn check_file(
        &self,
        file: &Path,
        language_id: &str,
        wait: Duration,
        explicit: bool,
    ) -> Result<Option<String>, String> {
        let text = std::fs::read_to_string(file)
            .map_err(|e| format!("Cannot read {}: {e}", file.display()))?;
        let uri = file_uri(file);

        let (before_rev, supports_pull) = {
            let (lock, _) = &*self.state;
            let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            (
                guard
                    .diagnostics
                    .get(&uri)
                    .map(|(rev, _)| *rev)
                    .unwrap_or(0),
                guard.supports_pull_diagnostics,
            )
        };

        let next_ver = {
            let mut versions = self.versions.lock().unwrap_or_else(|e| e.into_inner());
            let entry = versions.entry(uri.clone()).or_insert(0);
            *entry += 1;
            *entry
        };

        self.send_document_sync(&uri, language_id, &text, next_ver)?;

        let deadline = Instant::now() + wait;
        let (got_fresh, diags) = if supports_pull {
            self.wait_pull_diagnostics(&uri, deadline)?
        } else {
            self.wait_push_diagnostics(&uri, before_rev, deadline)
        };

        Ok(self.format_diagnostics(file, &diags, got_fresh, explicit, wait))
    }

    fn shutdown(&self) {
        let _ = self.send(&json!({"jsonrpc": "2.0", "id": 999_999, "method": "shutdown"}));
        let _ = self.send(&json!({"jsonrpc": "2.0", "method": "exit"}));
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn write_lsp_message(writer: &mut dyn Write, msg: &Value) -> Result<(), String> {
    let body = msg.to_string();
    let header = format!("Content-Length: {}\r\n\r\n", body.len());
    writer
        .write_all(header.as_bytes())
        .and_then(|_| writer.write_all(body.as_bytes()))
        .and_then(|_| writer.flush())
        .map_err(|e| format!("LSP write failed: {e}"))
}

fn read_lsp_message<R: BufRead>(reader: &mut R) -> Option<Value> {
    let mut content_len: Option<usize> = None;
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader.read_line(&mut line).ok()?;
        if n == 0 {
            return None;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':')
            && k.eq_ignore_ascii_case("content-length")
        {
            content_len = v.trim().parse::<usize>().ok();
        }
    }
    let len = content_len?;
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf).ok()?;
    serde_json::from_slice(&buf).ok()
}

fn error_message(err: &Value) -> String {
    err.get("message")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| err.to_string())
}

fn handle_init_response(msg: &Value, state: &(Mutex<SharedState>, Condvar)) {
    let (lock, cvar) = state;
    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(err) = msg.get("error") {
        guard.init_error = Some(error_message(err));
    } else {
        guard.supports_pull_diagnostics = msg
            .pointer("/result/capabilities/diagnosticProvider")
            .is_some_and(|v| !v.is_null() && v != &Value::Bool(false));
        guard.initialized = true;
    }
    cvar.notify_all();
}

fn handle_pull_response(req_id: u64, msg: &Value, state: &(Mutex<SharedState>, Condvar)) {
    let response = if let Some(err) = msg.get("error") {
        PullResponse::Error(error_message(err))
    } else if msg.pointer("/result/kind").and_then(Value::as_str) == Some("unchanged") {
        PullResponse::Unchanged
    } else {
        let entries = parse_diagnostics(msg.pointer("/result/items").and_then(Value::as_array));
        PullResponse::Full(entries)
    };
    let (lock, cvar) = state;
    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    guard.pull_responses.insert(req_id, response);
    cvar.notify_all();
}

// Reply to server-initiated requests so servers like pyright/tsserver/rust-analyzer
// do not stall waiting for client responses.
fn handle_server_request(req_id: &Value, req_method: &str, msg: &Value, stdin: &Mutex<ChildStdin>) {
    let result = if req_method == "workspace/configuration" {
        let count = msg
            .pointer("/params/items")
            .and_then(|v| v.as_array())
            .map(|a| a.len())
            .unwrap_or(1);
        Value::Array(vec![json!({}); count])
    } else {
        Value::Null
    };
    let reply = json!({
        "jsonrpc": "2.0",
        "id": req_id,
        "result": result,
    });
    if let Ok(mut out) = stdin.lock() {
        let _ = write_lsp_message(&mut *out, &reply);
    }
}

fn handle_publish_diagnostics(msg: &Value, state: &(Mutex<SharedState>, Condvar)) {
    let Some(params) = msg.get("params") else {
        return;
    };
    let Some(uri) = params.get("uri").and_then(|u| u.as_str()) else {
        return;
    };
    let entries = parse_diagnostics(params.get("diagnostics").and_then(Value::as_array));
    let (lock, cvar) = state;
    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let next_rev = guard
        .diagnostics
        .get(uri)
        .map(|(rev, _)| rev + 1)
        .unwrap_or(1);
    guard
        .diagnostics
        .insert(uri.to_owned(), (next_rev, entries));
    cvar.notify_all();
}

fn dispatch_lsp_message(msg: &Value, stdin: &Mutex<ChildStdin>, state: &(Mutex<SharedState>, Condvar)) {
    let id = msg.get("id");
    let method = msg.get("method").and_then(Value::as_str);
    match (id, method) {
        (Some(req_id), None) if req_id == &json!(1) => handle_init_response(msg, state),
        (Some(req_id), None) => {
            if let Some(num) = req_id.as_u64().filter(|&n| n >= 2) {
                handle_pull_response(num, msg, state);
            }
        }
        (Some(req_id), Some(req_method)) => handle_server_request(req_id, req_method, msg, stdin),
        (None, Some("textDocument/publishDiagnostics")) => handle_publish_diagnostics(msg, state),
        _ => {}
    }
}

fn reader_loop(
    stdout: std::process::ChildStdout,
    stdin: Arc<Mutex<ChildStdin>>,
    state: Arc<(Mutex<SharedState>, Condvar)>,
) {
    let mut reader = BufReader::new(stdout);
    while let Some(msg) = read_lsp_message(&mut reader) {
        dispatch_lsp_message(&msg, &stdin, &state);
    }

    let (lock, cvar) = &*state;
    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    guard.dead = true;
    cvar.notify_all();
}

fn parse_diagnostics(items: Option<&Vec<Value>>) -> Vec<DiagnosticEntry> {
    items
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let msg = item.get("message")?.as_str()?.to_owned();
                    let line = item
                        .pointer("/range/start/line")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0)
                        + 1;
                    let col = item
                        .pointer("/range/start/character")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0)
                        + 1;
                    let severity = item.get("severity").and_then(|v| v.as_u64()).unwrap_or(1);
                    let source = item
                        .get("source")
                        .and_then(|v| v.as_str())
                        .map(str::to_owned);
                    Some(DiagnosticEntry {
                        line,
                        col,
                        severity,
                        message: msg,
                        source,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_languages_from_setup_claude_umum() {
        assert_eq!(
            language_for_path(Path::new("src/main.rs")).map(|s| s.servers[0].binary),
            Some("rust-analyzer")
        );
        assert_eq!(
            language_for_path(Path::new("web/src/App.tsx")).map(|s| s.servers[0].binary),
            Some("typescript-language-server")
        );
        assert_eq!(
            language_for_path(Path::new("web/src/App.tsx"))
                .and_then(|s| s.servers.get(1).map(|c| c.binary)),
            Some("tsc")
        );
        assert_eq!(
            language_for_path(Path::new("setup_claude_umum.py")).map(|s| s.servers[0].binary),
            Some("pyright-langserver")
        );
        assert_eq!(
            language_for_path(Path::new("main.go")).map(|s| s.servers[0].binary),
            Some("gopls")
        );
        assert_eq!(language_for_path(Path::new("README.md")), None);
    }

    #[test]
    fn initialize_error_fails_fast_with_message() {
        let script = r#"body='{"jsonrpc":"2.0","id":1,"error":{"code":-32603,"message":"missing ts"}}'; printf 'Content-Length: %d\r\n\r\n%s' "${#body}" "$body""#;
        let args = vec!["-c".to_owned(), script.to_owned()];
        let start = Instant::now();
        let err = LspSession::start("fake-lsp", Path::new("sh"), &args, &std::env::temp_dir())
            .err()
            .expect("initialize error must fail");
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "took too long: {:?}",
            start.elapsed()
        );
        assert!(err.contains("missing ts"), "unexpected error: {err}");
    }

    #[test]
    fn pyright_reports_real_python_type_error() {
        if resolve_server_command("pyright-langserver", &["--stdio"]).is_none() {
            return;
        }
        let dir = std::env::temp_dir().join("rig_lsp_py_test");
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("broken.py");
        std::fs::write(&file, "x: int = 'not an int'\n").unwrap();

        let mgr = LspManager::default();
        let report = mgr
            .check_file(&file, &dir, Duration::from_secs(8), true)
            .expect("pyright check should succeed");
        mgr.shutdown_all();
        let _ = std::fs::remove_dir_all(&dir);

        let text = report.expect("expected diagnostic for type mismatch");
        assert!(
            text.contains("error") && text.contains("broken.py"),
            "unexpected diagnostic text: {text}"
        );
    }

    #[test]
    fn tsserver_reports_real_typescript_type_error() {
        if resolve_server_command("typescript-language-server", &["--stdio"]).is_none()
            && resolve_server_command("tsc", &["--lsp", "--stdio"]).is_none()
        {
            return;
        }
        let dir = std::env::temp_dir().join("rig_lsp_ts_test");
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("broken.ts");
        std::fs::write(&file, "const n: number = 'oops';\n").unwrap();

        let mgr = LspManager::default();
        let report = mgr
            .check_file(&file, &dir, Duration::from_secs(8), true)
            .expect("typescript LSP check should succeed");
        mgr.shutdown_all();
        let _ = std::fs::remove_dir_all(&dir);

        let text = report.expect("expected diagnostic for TS type mismatch");
        assert!(
            text.contains("error") && text.contains("broken.ts"),
            "unexpected diagnostic text: {text}"
        );
    }
}
