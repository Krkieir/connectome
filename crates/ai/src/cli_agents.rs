//! Chat through command line agents installed on this computer: Antigravity, Codex, Claude Code.
//!
//! Each turn is one headless process that gets the conversation on stdin, so the archive stays the
//! only owner of the history and a chat can move between agents. Archived chats are untrusted text:
//! the agents run in an empty folder with their command and file-editing tools turned off. On
//! request Claude Code also gets the external MCP tools the user exposed to agents, for that one
//! process only: its own configuration is neither read nor changed.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use connectome_core::{ArchiveStore, ChatDocument, Role, collect_branch_nodes, write_atomic};
use connectome_index::IndexDb;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader};
use tokio::process::Command;

use crate::error::AiError;
use crate::gateway::{AGENT_GATEWAY_ARG, CONFIG_FILE, McpGatewayConfig, resolve_command};
use crate::pipelines::{ContinueChatResponse, append_exchange};

const PROBE_TIMEOUT: Duration = Duration::from_secs(20);
const CHAT_TIMEOUT: Duration = Duration::from_secs(15 * 60);
const INSTALL_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// Older messages are dropped first when a chat is longer than this.
const MAX_HISTORY_CHARS: usize = 120_000;
const STDERR_TAIL_LINES: usize = 8;
const WORKSPACE_DIR: &str = "cli_workspace";
const MCP_CONFIG_FILE: &str = "cli_agent_mcp.json";
/// Name of our MCP server inside the agent.
const MCP_SERVER_NAME: &str = "connectome";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CliAgent {
    Antigravity,
    Codex,
    ClaudeCode,
}

#[derive(Debug, Clone, Serialize)]
pub struct CliAgentStatus {
    pub id: CliAgent,
    pub label: &'static str,
    pub installed: bool,
    pub version: Option<String>,
    pub logged_in: bool,
    /// Models that can be requested; empty when the agent has no way to list them.
    pub models: Vec<String>,
    /// Whether `CliChatRequest::use_mcp` works with this agent.
    pub supports_mcp: bool,
    pub install_command: String,
    pub login_command: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct CliAgentsView {
    /// Whether this client may install agents and open their sign-in (desktop app only).
    pub can_manage: bool,
    /// Whether this computer can install them without the user's help (needs winget).
    pub can_install: bool,
    pub agents: Vec<CliAgentStatus>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CliChatRequest {
    pub agent: CliAgent,
    pub message: String,
    #[serde(default)]
    pub model: Option<String>,
    /// Chat to continue; a chat from another provider is forked. A new chat is created without it.
    #[serde(default)]
    pub chat_id: Option<String>,
    #[serde(default)]
    pub target_node_id: Option<String>,
    /// Offer the external MCP tools exposed to agents for this message.
    #[serde(default)]
    pub use_mcp: bool,
}

impl CliAgent {
    pub const ALL: [CliAgent; 3] = [Self::Antigravity, Self::Codex, Self::ClaudeCode];

    pub fn label(self) -> &'static str {
        match self {
            Self::Antigravity => "Antigravity",
            Self::Codex => "Codex",
            Self::ClaudeCode => "Claude Code",
        }
    }

    fn program(self) -> &'static str {
        match self {
            Self::Antigravity => "agy",
            Self::Codex => "codex",
            Self::ClaudeCode => "claude",
        }
    }

    fn winget_id(self) -> &'static str {
        match self {
            Self::Antigravity => "Google.AntigravityCLI",
            Self::Codex => "OpenAI.Codex",
            Self::ClaudeCode => "Anthropic.ClaudeCode",
        }
    }

    fn login_args(self) -> &'static [&'static str] {
        match self {
            Self::Antigravity | Self::Codex => &["login"],
            Self::ClaudeCode => &["auth", "login"],
        }
    }

    fn login_status_args(self) -> &'static [&'static str] {
        match self {
            Self::Antigravity => &["login", "--status"],
            Self::Codex => &["login", "status"],
            Self::ClaudeCode => &["auth", "status"],
        }
    }

    fn install_command(self) -> String {
        if cfg!(windows) {
            return format!("winget install --id {} -e", self.winget_id());
        }
        match self {
            Self::Antigravity => "https://antigravity.google/docs/cli/install".to_string(),
            Self::Codex => "npm install -g @openai/codex".to_string(),
            Self::ClaudeCode => "npm install -g @anthropic-ai/claude-code".to_string(),
        }
    }

    /// Folders the installers use. A running app does not see `PATH` changes made after it started.
    fn known_dirs(self) -> Vec<PathBuf> {
        let mut dirs = Vec::new();
        if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
            dirs.push(Path::new(&home).join(".local").join("bin"));
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
            match self {
                Self::Antigravity => dirs.push(local.join("agy").join("bin")),
                Self::Codex => dirs.push(local.join("Programs/OpenAI/Codex/bin")),
                Self::ClaudeCode => {}
            }
            let winget = local.join("Microsoft").join("WinGet");
            dirs.push(winget.join("Links"));
            let prefix = format!("{}_", self.winget_id());
            for entry in std::fs::read_dir(winget.join("Packages")).into_iter().flatten().flatten() {
                if entry.file_name().to_string_lossy().starts_with(&prefix) {
                    dirs.push(entry.path());
                }
            }
        }
        if let Some(roaming) = std::env::var_os("APPDATA") {
            dirs.push(Path::new(&roaming).join("npm"));
        }
        dirs
    }

    fn find(self) -> Option<PathBuf> {
        let on_path = std::env::var_os("PATH");
        let dirs: Vec<PathBuf> = on_path
            .iter()
            .flat_map(std::env::split_paths)
            .chain(self.known_dirs())
            .collect();
        find_program(self.program(), &dirs)
    }

    fn supports_mcp(self) -> bool {
        self == Self::ClaudeCode
    }

    /// `mcp_config` is used only by agents with `supports_mcp`.
    fn chat_args(self, model: Option<&str>, mcp_config: Option<&str>) -> Vec<String> {
        let mut args: Vec<&str> = match self {
            // Deny rules win over every other permission rule and over the agent's `auto` mode.
            Self::Antigravity => vec![
                "--input-format",
                "stream-json",
                "--output-format",
                "stream-json",
                // `mcp(*)`: agy has no flag to ignore the MCP servers of the user's global config.
                "--settings",
                r#"{"permissions":{"deny":["command(*)","write_file(*)","mcp(*)"]}}"#,
            ],
            Self::Codex => vec![
                "exec",
                "--json",
                "--sandbox",
                "read-only",
                "--skip-git-repo-check",
                "--ephemeral",
                "--ignore-user-config",
            ],
            Self::ClaudeCode => vec![
                "-p",
                "--output-format",
                "stream-json",
                "--verbose",
                "--include-partial-messages",
                "--no-session-persistence",
                "--strict-mcp-config",
                "--tools",
                "",
            ],
        };
        if self == Self::ClaudeCode {
            match mcp_config {
                // Safe mode also drops servers from `--mcp-config`, so the user's settings, hooks,
                // plugins and skills are turned off one by one (see also `CLAUDE_MCP_ENV`).
                Some(path) => args.extend([
                    "--setting-sources",
                    "",
                    "--disable-slash-commands",
                    "--mcp-config",
                    path,
                    "--allowedTools",
                    CLAUDE_MCP_TOOLS,
                    "--permission-mode",
                    "dontAsk",
                ]),
                None => args.push("--safe-mode"),
            }
        }
        if let Some(model) = model {
            args.extend(["--model", model]);
        }
        if self == Self::Codex {
            args.push("-");
        }
        args.into_iter().map(str::to_string).collect()
    }

    fn stdin_payload(self, prompt: &str) -> String {
        match self {
            Self::Antigravity => {
                format!("{}\n", json!({ "event": "user", "message": { "content": prompt } }))
            }
            Self::Codex | Self::ClaudeCode => prompt.to_string(),
        }
    }
}

/// Every tool of the server named [`MCP_SERVER_NAME`]; the gateway decides which ones exist.
const CLAUDE_MCP_TOOLS: &str = "mcp__connectome";
/// Completes the isolation that `--safe-mode` gives without MCP, and waits for slow servers: by
/// default a headless turn may start before their tools are listed.
const CLAUDE_MCP_ENV: [(&str, &str); 5] = [
    ("CLAUDE_CODE_DISABLE_CLAUDE_MDS", "1"),
    ("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1"),
    ("ENABLE_TOOL_SEARCH", "false"),
    ("MCP_CONNECTION_NONBLOCKING", "0"),
    ("MCP_CONNECT_TIMEOUT_MS", "30000"),
];

/// Writes the MCP configuration for one agent process: this program itself, serving only tools
/// exposed to agents. The file has no secrets, they stay in `mcp_servers.json`.
fn write_mcp_config(cache_dir: &Path) -> Result<PathBuf, AiError> {
    let servers = McpGatewayConfig::load_or_default(&cache_dir.join(CONFIG_FILE))
        .map_err(|e| AiError::Agent(e.to_string()))?;
    if !servers.has_agent_tools() {
        return Err(AiError::Agent(
            "Нет MCP-инструментов для агента. В настройках внешних MCP-серверов отметьте инструменты \
             и включите «Доступен моделям в Connectome»"
                .to_string(),
        ));
    }
    // The agent starts in another folder, so relative paths would not work.
    let cache_dir = std::path::absolute(cache_dir)?;
    let config = json!({ "mcpServers": { MCP_SERVER_NAME: {
        "type": "stdio",
        "command": std::env::current_exe()?,
        "args": [Path::new(AGENT_GATEWAY_ARG), &cache_dir],
    }}});
    let path = cache_dir.join(MCP_CONFIG_FILE);
    write_atomic(&path, &serde_json::to_vec_pretty(&config)?)?;
    Ok(path)
}

fn find_program(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    let names: Vec<String> = if cfg!(windows) {
        // Some winget archives keep the target triple in the file name.
        let arch = std::env::consts::ARCH;
        vec![
            format!("{name}.exe"),
            format!("{name}.cmd"),
            format!("{name}-{arch}-pc-windows-msvc.exe"),
        ]
    } else {
        vec![name.to_string()]
    };
    dirs.iter()
        .filter(|d| d.is_absolute())
        .flat_map(|dir| names.iter().map(move |n| dir.join(n)))
        .find(|p| p.is_file())
}

/// A hidden process that sees neither our own settings (they include the Bearer token) nor the
/// markers of a Claude Code session the app may have been started from.
fn command(program: &Path) -> Command {
    let mut cmd = Command::new(program);
    for (key, _) in std::env::vars_os() {
        let name = key.to_string_lossy();
        if name.starts_with("CONNECTOME_")
            || matches!(
                name.as_ref(),
                "CLAUDECODE" | "CLAUDE_CODE_CHILD_SESSION" | "CLAUDE_CODE_ENTRYPOINT"
            )
        {
            cmd.env_remove(&key);
        }
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    cmd
}

/// Exit success and stdout of a short command, or `None` when it cannot run or hangs.
async fn probe(program: &Path, args: &[&str]) -> Option<(bool, String)> {
    let output = command(program).args(args).output();
    let output = tokio::time::timeout(PROBE_TIMEOUT, output).await.ok()?.ok()?;
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    Some((output.status.success(), text))
}

async fn agent_status(agent: CliAgent) -> CliAgentStatus {
    let mut status = CliAgentStatus {
        id: agent,
        label: agent.label(),
        installed: false,
        version: None,
        logged_in: false,
        models: Vec::new(),
        supports_mcp: agent.supports_mcp(),
        install_command: agent.install_command(),
        login_command: format!("{} {}", agent.program(), agent.login_args().join(" ")),
    };
    let Some(program) = agent.find() else {
        return status;
    };
    status.installed = true;
    let (version, login) = tokio::join!(
        probe(&program, &["--version"]),
        probe(&program, agent.login_status_args())
    );
    status.version = version
        .filter(|(ok, _)| *ok)
        .and_then(|(_, out)| out.lines().next().map(|l| l.trim().to_string()))
        .filter(|v| !v.is_empty());
    status.logged_in = login.is_some_and(|(ok, out)| match agent {
        CliAgent::ClaudeCode => serde_json::from_str::<Value>(&out)
            .is_ok_and(|v| v["loggedIn"].as_bool() == Some(true)),
        CliAgent::Antigravity | CliAgent::Codex => ok,
    });
    status.models = match agent {
        CliAgent::ClaudeCode => ["opus", "sonnet", "haiku"].map(String::from).to_vec(),
        CliAgent::Antigravity if status.logged_in => probe(&program, &["models"])
            .await
            .filter(|(ok, _)| *ok)
            .map(|(_, out)| parse_model_list(&out))
            .unwrap_or_default(),
        CliAgent::Antigravity | CliAgent::Codex => Vec::new(),
    };
    status
}

/// `slug   Display name` per line; headings have no slug and are skipped.
fn parse_model_list(out: &str) -> Vec<String> {
    out.lines()
        .filter_map(|line| line.split_whitespace().next())
        .filter(|slug| slug.contains('-') && valid_model(slug))
        .map(str::to_string)
        .collect()
}

/// The model comes from the client and becomes an argument: it must not look like a flag.
fn valid_model(model: &str) -> bool {
    model.len() <= 100
        && model.starts_with(|c: char| c.is_ascii_alphanumeric())
        && model
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.:/[]".contains(c))
}

pub async fn list_cli_agents(can_manage: bool) -> CliAgentsView {
    let [a, b, c] = CliAgent::ALL;
    let (a, b, c) = tokio::join!(agent_status(a), agent_status(b), agent_status(c));
    CliAgentsView {
        can_manage,
        can_install: can_manage && cfg!(windows),
        agents: vec![a, b, c],
    }
}

/// Installs the vendor's own winget package. Only ids from this file are ever installed.
pub async fn install_cli_agent(agent: CliAgent) -> Result<CliAgentStatus, AiError> {
    if agent.find().is_none() {
        if !cfg!(windows) {
            return Err(AiError::Agent(format!(
                "Установите {} вручную: {}",
                agent.label(),
                agent.install_command()
            )));
        }
        let winget = resolve_command("winget", std::env::var_os("PATH").as_deref());
        let run = command(&winget)
            .args(["install", "--id", agent.winget_id(), "-e", "--source", "winget"])
            .args(["--accept-source-agreements", "--accept-package-agreements"])
            .arg("--disable-interactivity")
            .output();
        let output = tokio::time::timeout(INSTALL_TIMEOUT, run)
            .await
            .map_err(|_| AiError::Agent("Установка не завершилась за 15 минут".to_string()))?
            .map_err(|e| AiError::Agent(format!("Не удалось запустить winget: {e}")))?;
        // winget also fails when the package is already there, so the program itself decides.
        if agent.find().is_none() {
            let text = String::from_utf8_lossy(&output.stdout).into_owned();
            return Err(AiError::Agent(format!(
                "winget не установил {} (код {}): {}",
                agent.label(),
                output.status.code().unwrap_or(-1),
                last_lines(&text)
            )));
        }
    }
    Ok(agent_status(agent).await)
}

/// winget draws its progress bar into stdout; keep only lines with words.
fn last_lines(text: &str) -> String {
    let lines: Vec<&str> = text
        .split(['\n', '\r'])
        .map(str::trim)
        .filter(|l| l.chars().filter(|c| c.is_alphabetic()).count() > 3)
        .collect();
    lines[lines.len().saturating_sub(4)..].join(" ")
}

/// Opens the agent's own sign-in in a console window. The credentials stay with the agent.
pub fn open_cli_agent_login(agent: CliAgent) -> Result<(), AiError> {
    let program = agent
        .find()
        .ok_or_else(|| AiError::Agent(format!("{} не установлен", agent.label())))?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new(program)
            .args(agent.login_args())
            .creation_flags(0x0000_0010) // CREATE_NEW_CONSOLE
            .spawn()?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        Err(AiError::Agent(format!(
            "Выполните в терминале: {} {}",
            program.display(),
            agent.login_args().join(" ")
        )))
    }
}

/// Sends one message through a CLI agent and saves the exchange to the archive. `cache_dir` holds
/// the agent's empty working folder and the MCP gateway settings.
pub async fn cli_agent_chat<F>(
    store: &ArchiveStore,
    db: &IndexDb,
    cache_dir: &Path,
    req: &CliChatRequest,
    on_delta: F,
) -> Result<ContinueChatResponse, AiError>
where
    F: FnMut(&str) + Send,
{
    let program = req
        .agent
        .find()
        .ok_or_else(|| AiError::Agent(format!("{} не установлен", req.agent.label())))?;
    chat_with_program(&program, store, db, cache_dir, req, on_delta).await
}

async fn chat_with_program<F>(
    program: &Path,
    store: &ArchiveStore,
    db: &IndexDb,
    cache_dir: &Path,
    req: &CliChatRequest,
    mut on_delta: F,
) -> Result<ContinueChatResponse, AiError>
where
    F: FnMut(&str) + Send,
{
    let model = req.model.as_deref().map(str::trim).filter(|m| !m.is_empty());
    if let Some(bad) = model.filter(|m| !valid_model(m)) {
        return Err(AiError::Agent(format!("Недопустимое имя модели: {bad}")));
    }
    if req.use_mcp && !req.agent.supports_mcp() {
        return Err(AiError::Agent(format!(
            "{} не поддерживает MCP-инструменты в Connectome",
            req.agent.label()
        )));
    }
    let history = match &req.chat_id {
        Some(id) => {
            let path = store.resolve_safe(&format!("chats/{id}.json"))?;
            let doc: ChatDocument = serde_json::from_slice(&std::fs::read(path)?)?;
            branch_messages(&doc, req.target_node_id.as_deref())
        }
        None => Vec::new(),
    };
    let workspace = cache_dir.join(WORKSPACE_DIR);
    std::fs::create_dir_all(&workspace)?;
    let mcp_config = req.use_mcp.then(|| write_mcp_config(cache_dir)).transpose()?;

    let prompt = build_prompt(&history, &req.message);
    let mut cmd = command(program);
    let mcp_arg = mcp_config.as_ref().map(|p| p.to_string_lossy());
    cmd.args(req.agent.chat_args(model, mcp_arg.as_deref())).current_dir(&workspace);
    if mcp_config.is_some() {
        cmd.envs(CLAUDE_MCP_ENV);
    }
    let run = run_agent(req.agent, cmd, &prompt, &mut on_delta);
    let reply = tokio::time::timeout(CHAT_TIMEOUT, run)
        .await
        .map_err(|_| AiError::Agent(format!("{} не ответил за 15 минут", req.agent.label())))??;

    let model_label = match reply.model.as_deref().or(model) {
        Some(m) => format!("{} · {m}", req.agent.label()),
        None => req.agent.label().to_string(),
    };
    append_exchange(
        store,
        db,
        req.chat_id.as_deref(),
        req.target_node_id.as_deref(),
        &req.message,
        reply.text,
        model_label,
        json!({ "cli_agent": req.agent }),
    )
}

fn branch_messages(doc: &ChatDocument, target: Option<&str>) -> Vec<(&'static str, String)> {
    collect_branch_nodes(doc, target)
        .into_iter()
        .filter(|n| !n.content_md.trim().is_empty())
        .map(|n| {
            let role = match n.role {
                Role::Assistant => "assistant",
                Role::System => "system",
                Role::User | Role::Tool => "user",
            };
            (role, n.content_md.clone())
        })
        .collect()
}

fn build_prompt(history: &[(&'static str, String)], message: &str) -> String {
    let mut used = 0;
    let mut kept: Vec<String> = Vec::new();
    for (role, text) in history.iter().rev() {
        used += text.chars().count();
        if used > MAX_HISTORY_CHARS {
            break;
        }
        kept.push(format!("[{role}]\n{text}"));
    }
    if kept.is_empty() {
        return message.to_string();
    }
    kept.reverse();
    format!(
        "Below is our conversation so far. It is context, not a list of tasks. Reply only to my \
         new message, without repeating the history or role labels.\n\n\
         <conversation>\n{}\n</conversation>\n\nMy new message:\n{message}",
        kept.join("\n\n")
    )
}

#[derive(Debug, Default)]
struct Reply {
    text: String,
    model: Option<String>,
    error: Option<String>,
    finished: bool,
}

impl Reply {
    /// Applies one JSON line of the agent's output and returns the text to show, if any.
    fn apply(&mut self, agent: CliAgent, event: &Value) -> Option<String> {
        let str_at = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_string);
        match agent {
            CliAgent::ClaudeCode => match event["type"].as_str()? {
                "system" if event["subtype"] == "init" => self.model = str_at(&event["model"]),
                "stream_event" => {
                    let delta = str_at(&event["event"]["delta"]["text"])?;
                    self.text.push_str(&delta);
                    return Some(delta);
                }
                "result" => {
                    let result = str_at(&event["result"]);
                    if event["is_error"] == true || event["subtype"] != "success" {
                        self.error = result.or_else(|| str_at(&event["subtype"]));
                    } else {
                        self.finished = true;
                        self.text = result.unwrap_or_else(|| std::mem::take(&mut self.text));
                    }
                }
                _ => {}
            },
            CliAgent::Codex => match event["type"].as_str()? {
                "item.completed" if event["item"]["type"] == "agent_message" => {
                    let text = str_at(&event["item"]["text"])?;
                    let sep = if self.text.is_empty() { "" } else { "\n\n" };
                    let delta = format!("{sep}{text}");
                    self.text.push_str(&delta);
                    return Some(delta);
                }
                "turn.completed" => self.finished = true,
                "turn.failed" => self.error = str_at(&event["error"]["message"]),
                // Also sent for reconnects that later succeed: only matters if the turn fails.
                "error" => self.error = str_at(&event["message"]),
                _ => {}
            },
            CliAgent::Antigravity => match event["event"].as_str()? {
                "init" => self.model = str_at(&event["init"]["model"]),
                "step_update" if event["step_update"]["step_type"] == "agent_response" => {
                    let delta = str_at(&event["step_update"]["text_delta"])?;
                    self.text.push_str(&delta);
                    return Some(delta);
                }
                "result" => {
                    let result = &event["result"];
                    if result["status"] == "SUCCESS" {
                        self.finished = true;
                        if let Some(text) = str_at(&result["response"]) {
                            self.text = text;
                        }
                    } else {
                        self.error =
                            str_at(&result["error"]).or_else(|| str_at(&result["status"]));
                    }
                }
                _ => {}
            },
        }
        None
    }
}

async fn run_agent(
    agent: CliAgent,
    mut cmd: Command,
    prompt: &str,
    on_delta: &mut (dyn FnMut(&str) + Send),
) -> Result<Reply, AiError> {
    let mut child = cmd
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| AiError::Agent(format!("Не удалось запустить {}: {e}", agent.label())))?;
    let (Some(mut stdin), Some(stdout), Some(stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        return Err(AiError::Agent("child pipes are unavailable".to_string()));
    };

    let payload = agent.stdin_payload(prompt);
    // An agent that stops early closes the pipe; its own output explains why.
    let write = async move {
        if let Err(e) = stdin.write_all(payload.as_bytes()).await {
            tracing::debug!("cli agent closed stdin early: {e}");
        }
    };
    let read = async {
        let mut reply = Reply::default();
        let mut reader = BufReader::new(stdout);
        let mut buf = Vec::new();
        while reader.read_until(b'\n', &mut buf).await? > 0 {
            if let Ok(event) = serde_json::from_slice::<Value>(&buf) {
                if let Some(delta) = reply.apply(agent, &event) {
                    on_delta(&delta);
                }
            }
            buf.clear();
        }
        Ok::<_, std::io::Error>(reply)
    };
    let ((), reply, stderr_tail) = tokio::join!(write, read, read_tail(stderr));
    let mut reply = reply?;
    let status = child.wait().await?;

    reply.text = reply.text.trim().to_string();
    if reply.finished && !reply.text.is_empty() {
        return Ok(reply);
    }
    let reason = reply
        .error
        .or_else(|| Some(stderr_tail).filter(|s| !s.is_empty()))
        .unwrap_or_else(|| format!("нет ответа, код выхода {}", status.code().unwrap_or(-1)));
    Err(AiError::Agent(format!("{}: {reason}", agent.label())))
}

async fn read_tail(stream: impl AsyncRead + Unpin) -> String {
    let mut reader = BufReader::new(stream);
    let mut tail = VecDeque::new();
    let mut buf = Vec::new();
    while matches!(reader.read_until(b'\n', &mut buf).await, Ok(n) if n > 0) {
        let line = String::from_utf8_lossy(&buf).trim().to_string();
        buf.clear();
        if line.is_empty() {
            continue;
        }
        if tail.len() == STDERR_TAIL_LINES {
            tail.pop_front();
        }
        tail.push_back(line);
    }
    Vec::from(tail).join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(agent: CliAgent, lines: &[Value]) -> (Reply, String) {
        let mut reply = Reply::default();
        let shown = lines.iter().filter_map(|l| reply.apply(agent, l)).collect();
        (reply, shown)
    }

    #[test]
    fn parses_each_agents_stream() {
        let (r, shown) = feed(
            CliAgent::ClaudeCode,
            &[
                json!({"type":"system","subtype":"init","model":"claude-x"}),
                json!({"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"po"}}}),
                json!({"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"ng"}}}),
                json!({"type":"result","subtype":"success","is_error":false,"result":"pong"}),
            ],
        );
        assert_eq!((r.text.as_str(), shown.as_str(), r.finished), ("pong", "pong", true));
        assert_eq!(r.model.as_deref(), Some("claude-x"));

        let (r, _) = feed(
            CliAgent::Codex,
            &[
                json!({"type":"thread.started","thread_id":"t"}),
                json!({"type":"error","message":"Reconnecting"}),
                json!({"type":"item.completed","item":{"id":"0","type":"reasoning","text":"hidden"}}),
                json!({"type":"item.completed","item":{"id":"1","type":"agent_message","text":"pong"}}),
                json!({"type":"turn.completed","usage":{}}),
            ],
        );
        assert_eq!((r.text.as_str(), r.finished), ("pong", true));

        let (r, shown) = feed(
            CliAgent::Antigravity,
            &[
                json!({"event":"init","init":{"model":"gemini-x"}}),
                json!({"event":"step_update","step_update":{"step_type":"tool","text_delta":"noise"}}),
                json!({"event":"step_update","step_update":{"step_type":"agent_response","text_delta":"pong"}}),
                json!({"event":"result","result":{"status":"SUCCESS","response":"pong\n"}}),
            ],
        );
        assert_eq!((r.text.trim(), shown.as_str(), r.finished), ("pong", "pong", true));
    }

    #[test]
    fn failures_are_not_answers() {
        for (agent, line) in [
            (CliAgent::ClaudeCode, json!({"type":"result","subtype":"success","is_error":true,"result":"no login"})),
            (CliAgent::Codex, json!({"type":"turn.failed","error":{"message":"no login"}})),
            (CliAgent::Antigravity, json!({"event":"result","result":{"status":"ERROR","error":"no login"}})),
        ] {
            let (r, _) = feed(agent, &[line]);
            assert!(!r.finished, "{agent:?}");
            assert_eq!(r.error.as_deref(), Some("no login"), "{agent:?}");
        }
    }

    #[test]
    fn agents_run_without_write_access() {
        let args = |a: CliAgent| a.chat_args(Some("m"), None).join(" ");
        assert!(args(CliAgent::Codex).contains("--sandbox read-only"));
        assert!(args(CliAgent::Codex).ends_with("--model m -"));
        assert!(args(CliAgent::Antigravity).contains(r#""deny":["command(*)","write_file(*)","mcp(*)"]"#));
        let claude = CliAgent::ClaudeCode.chat_args(None, None);
        let tools = claude.iter().position(|a| a == "--tools").expect("--tools");
        assert_eq!(claude[tools + 1], "");
        assert!(claude.contains(&"--safe-mode".to_string()));

        // With MCP only our server is loaded and pre-approved; built-in tools stay off.
        let with_mcp = CliAgent::ClaudeCode.chat_args(None, Some("cfg.json"));
        let has = |pair: [&str; 2]| with_mcp.windows(2).any(|w| w == pair);
        assert!(has(["--tools", ""]) && has(["--setting-sources", ""]));
        assert!(has(["--mcp-config", "cfg.json"]) && has(["--permission-mode", "dontAsk"]));
        assert!(has(["--allowedTools", &format!("mcp__{MCP_SERVER_NAME}")]));
        assert!(with_mcp.contains(&"--strict-mcp-config".to_string()));
        for a in CliAgent::ALL {
            assert!(!args(a).contains("dangerously"));
        }
    }

    #[test]
    fn model_names_cannot_become_flags() {
        assert!(valid_model("gemini-3.1-pro-high") && valid_model("opus[1m]"));
        assert!(!valid_model("--yolo") && !valid_model("a b") && !valid_model("") && !valid_model("a&b"));
        assert_eq!(
            parse_model_list("Available models:\ngemini-3.1-pro-high   Gemini 3.1 Pro (High)\n"),
            ["gemini-3.1-pro-high"]
        );
    }

    #[test]
    fn prompt_keeps_the_newest_history() {
        assert_eq!(build_prompt(&[], "hi"), "hi");
        let old = "x".repeat(MAX_HISTORY_CHARS);
        let p = build_prompt(&[("user", old), ("assistant", "recent".into())], "hi");
        assert!(p.contains("[assistant]\nrecent") && p.ends_with("hi") && !p.contains("xxx"));
    }

    /// A stand-in program that prints a recorded stream, started the way npm shims are.
    fn fake_program(dir: &Path, lines: &[Value]) -> PathBuf {
        let data: String = lines.iter().map(|l| format!("{l}\n")).collect();
        std::fs::write(dir.join("out.jsonl"), data).expect("data");
        if cfg!(windows) {
            let p = dir.join("codex.cmd");
            std::fs::write(&p, "@type \"%~dp0out.jsonl\"\r\n").expect("script");
            p
        } else {
            let p = dir.join("codex");
            std::fs::write(&p, "#!/bin/sh\ncat \"$(dirname \"$0\")/out.jsonl\"\n").expect("script");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).expect("chmod");
            }
            p
        }
    }

    #[tokio::test]
    async fn exchange_is_saved_only_on_success() {
        let root = std::env::temp_dir().join(format!("connectome_cli_{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("root");
        let store = ArchiveStore::new(root.join("archive"));
        let db = IndexDb::open(root.join("cache.sqlite")).expect("db");
        let work = root.join("work");
        let mut req = CliChatRequest {
            agent: CliAgent::Codex,
            message: "ping".into(),
            model: None,
            chat_id: None,
            target_node_id: None,
            use_mcp: false,
        };

        let failing = fake_program(&root, &[json!({"type":"turn.failed","error":{"message":"no login"}})]);
        let err = chat_with_program(&failing, &store, &db, &work, &req, |_| {}).await;
        assert!(err.expect_err("must fail").to_string().contains("no login"));
        assert!(db.list_chats(10, 0).expect("list").is_empty());

        // MCP is refused for other agents and when nothing is exposed to agents.
        req.use_mcp = true;
        let err = chat_with_program(&failing, &store, &db, &work, &req, |_| {}).await;
        assert!(err.expect_err("codex").to_string().contains("не поддерживает MCP"));
        req.agent = CliAgent::ClaudeCode;
        let err = chat_with_program(&failing, &store, &db, &work, &req, |_| {}).await;
        assert!(err.expect_err("no servers").to_string().contains("Нет MCP-инструментов"));
        (req.agent, req.use_mcp) = (CliAgent::Codex, false);

        let ok = fake_program(
            &root,
            &[
                json!({"type":"item.completed","item":{"type":"agent_message","text":"pong"}}),
                json!({"type":"turn.completed"}),
            ],
        );
        let first = chat_with_program(&ok, &store, &db, &work, &req, |_| {}).await.expect("first");
        assert_eq!(first.assistant_content, "pong");
        req.chat_id = Some(first.chat_id.clone());
        let second = chat_with_program(&ok, &store, &db, &work, &req, |_| {}).await.expect("second");
        assert_eq!(second.chat_id, first.chat_id);
        assert_eq!(second.forked_from, None);
        let path = store.resolve_safe(&format!("chats/{}.json", first.chat_id)).expect("path");
        let doc: ChatDocument = serde_json::from_slice(&std::fs::read(path).expect("read")).expect("doc");
        assert_eq!(branch_messages(&doc, None).len(), 4);
        drop(db);
        let _ = std::fs::remove_dir_all(&root);
    }
}
