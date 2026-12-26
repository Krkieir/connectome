//! MCP gateway: connects to user-configured external MCP servers and re-exposes their allowed
//! tools as `<server_id>__<tool>` through `connectome-mcp`, `POST /mcp` and the built-in agent.

mod agent_stdio;
mod client;
mod config;

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{Value, json};
use thiserror::Error;
use tokio::sync::Mutex;

pub use agent_stdio::{
    AGENT_GATEWAY_ARG, agent_gateway_request, run_agent_gateway, serve_agent_gateway,
};
use client::McpClient;
#[cfg(not(target_os = "android"))]
pub(crate) use client::resolve_command;
pub use config::{McpGatewayConfig, McpServerConfig, McpTransport, SECRET_MASK};

/// Set for spawned servers. A `connectome-mcp` that sees it runs without a gateway, otherwise a
/// config that lists Connectome itself would spawn processes endlessly.
pub const GATEWAY_CHILD_ENV: &str = "CONNECTOME_MCP_GATEWAY_CHILD";
/// HTTP counterpart of [`GATEWAY_CHILD_ENV`].
pub const GATEWAY_HEADER: &str = "x-connectome-gateway";

pub(crate) const CONFIG_FILE: &str = "mcp_servers.json";
const CALL_LOG_FILE: &str = "mcp_calls.jsonl";
const CALL_LOG_MAX_BYTES: u64 = 1024 * 1024;
/// How long `tools/list` waits for one server. A slower one keeps connecting in the background.
const LIST_TIMEOUT: Duration = Duration::from_secs(15);
const PROBE_LIST_TIMEOUT: Duration = Duration::from_secs(30);
/// Limit of common LLM APIs for a function name.
const MAX_TOOL_NAME_LEN: usize = 64;

#[derive(Debug, Error)]
pub enum GatewayError {
    #[error("MCP gateway configuration: {0}")]
    Config(String),
    #[error("MCP server failed to start: {0}")]
    Spawn(String),
    #[error("MCP server connection closed. {0}")]
    Closed(String),
    #[error("MCP server HTTP error: {0}")]
    Http(String),
    #[error("MCP server session expired")]
    SessionExpired,
    #[error("MCP server did not answer within {0} s")]
    Timeout(u64),
    #[error("MCP server error {code}: {message}")]
    Rpc { code: i64, message: String },
    #[error("Tool '{0}' is not enabled in the MCP gateway")]
    NotAllowed(String),
}

/// What the settings UI needs. Secrets in `config` are masked.
#[derive(Clone, Serialize)]
pub struct McpGatewayView {
    pub active: bool,
    pub can_edit_stdio: bool,
    pub config: McpGatewayConfig,
}

#[derive(Debug, Clone, Serialize)]
pub struct McpToolInfo {
    pub name: String,
    pub description: String,
    /// `readOnlyHint` as claimed by the server; not verified.
    pub read_only_hint: bool,
}

struct Slot {
    transport: McpTransport,
    conn: Mutex<Option<Arc<McpClient>>>,
}

impl Slot {
    async fn client(&self) -> Result<Arc<McpClient>, GatewayError> {
        let mut conn = self.conn.lock().await;
        if let Some(c) = conn.as_ref().filter(|c| !c.is_closed()) {
            return Ok(c.clone());
        }
        *conn = None;
        let c = Arc::new(McpClient::connect(&self.transport).await?);
        *conn = Some(c.clone());
        Ok(c)
    }
}

pub struct McpGateway {
    cache_dir: PathBuf,
    slots: Mutex<HashMap<String, Arc<Slot>>>,
    /// Serializes read-modify-write of the config file.
    save_lock: Mutex<()>,
}

impl McpGateway {
    pub fn new(cache_dir: &Path) -> Self {
        Self {
            cache_dir: cache_dir.to_path_buf(),
            slots: Mutex::default(),
            save_lock: Mutex::default(),
        }
    }

    fn config_path(&self) -> PathBuf {
        self.cache_dir.join(CONFIG_FILE)
    }

    pub fn load_config(&self) -> Result<McpGatewayConfig, GatewayError> {
        McpGatewayConfig::load_or_default(&self.config_path())
    }

    pub fn view(&self, active: bool, can_edit_stdio: bool) -> Result<McpGatewayView, GatewayError> {
        Ok(McpGatewayView {
            active,
            can_edit_stdio,
            config: self.load_config()?.masked(),
        })
    }

    /// Saves settings coming from a client. With `allow_stdio_changes == false` it refuses to add
    /// or alter commands, which would amount to remote code execution.
    pub async fn save_from_client(
        &self,
        incoming: McpGatewayConfig,
        allow_stdio_changes: bool,
    ) -> Result<(), GatewayError> {
        {
            let _guard = self.save_lock.lock().await;
            let existing = self.load_config()?;
            let merged = McpGatewayConfig::merge_from_client(&existing, incoming)?;
            if !allow_stdio_changes && merged.changes_stdio_from(&existing) {
                return Err(GatewayError::Config(
                    "stdio servers cannot be added or changed over HTTP: edit mcp_servers.json on \
                     the host, use the desktop app, or set CONNECTOME_MCP_ALLOW_STDIO_CONFIG=1"
                        .to_string(),
                ));
            }
            merged.save(&self.config_path())?;
        }
        self.current().await.map(|_| ())
    }

    /// Reads the config (another process may have edited it) and drops outdated connections.
    async fn current(&self) -> Result<Vec<(McpServerConfig, Arc<Slot>)>, GatewayError> {
        let cfg = self.load_config()?;
        let mut slots = self.slots.lock().await;
        let mut next = HashMap::new();
        let mut out = Vec::new();
        for server in cfg.servers.into_iter().filter(|s| s.enabled) {
            let slot = slots
                .remove(&server.id)
                .filter(|s| s.transport == server.transport)
                .unwrap_or_else(|| {
                    Arc::new(Slot {
                        transport: server.transport.clone(),
                        conn: Mutex::default(),
                    })
                });
            next.insert(server.id.clone(), slot.clone());
            out.push((server, slot));
        }
        *slots = next;
        Ok(out)
    }

    /// Definitions of all allowed tools. Unavailable servers are logged and skipped.
    pub async fn list_tools(&self, for_agent: bool) -> Vec<Value> {
        let servers = match self.current().await {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!("{e}");
                return Vec::new();
            }
        };
        let jobs: Vec<_> = servers
            .into_iter()
            .filter(|(s, _)| !s.enabled_tools.is_empty() && (!for_agent || s.expose_to_agent))
            .map(|(server, slot)| {
                let job = tokio::spawn(async move {
                    slot.client().await?.list_tools(LIST_TIMEOUT).await
                });
                (server, job)
            })
            .collect();

        let deadline = tokio::time::Instant::now() + LIST_TIMEOUT;
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for (server, job) in jobs {
            let tools = match tokio::time::timeout_at(deadline, job).await {
                Ok(Ok(Ok(tools))) => tools,
                Ok(Ok(Err(e))) => {
                    tracing::warn!("MCP server '{}' skipped: {e}", server.id);
                    continue;
                }
                Ok(Err(e)) => {
                    tracing::warn!("MCP server '{}' skipped: {e}", server.id);
                    continue;
                }
                Err(_) => {
                    tracing::warn!("MCP server '{}' is still starting, skipped", server.id);
                    continue;
                }
            };
            for mut tool in tools {
                let Some(name) = tool["name"].as_str().map(str::to_string) else {
                    continue;
                };
                if !server.enabled_tools.contains(&name) {
                    continue;
                }
                let exposed = exposed_tool_name(&server.id, &name);
                if !seen.insert(exposed.clone()) {
                    tracing::warn!("MCP tool name '{exposed}' is ambiguous, duplicate skipped");
                    continue;
                }
                let desc = tool["description"].as_str().unwrap_or("");
                tool["description"] = json!(format!("[{}] {desc}", server.id));
                tool["name"] = json!(exposed);
                out.push(tool);
            }
        }
        out
    }

    /// Whether `name` has the shape of a gateway tool. Built-in tools never contain `__`.
    pub fn is_gateway_tool_name(name: &str) -> bool {
        name.contains("__")
    }

    /// Calls an allowed tool and returns the upstream `CallToolResult` unchanged.
    pub async fn call_tool(
        &self,
        exposed: &str,
        args: &Value,
        for_agent: bool,
    ) -> Result<Value, GatewayError> {
        let target = self.current().await?.into_iter().find_map(|(server, slot)| {
            if for_agent && !server.expose_to_agent {
                return None;
            }
            let tool = server
                .enabled_tools
                .iter()
                .find(|t| exposed_tool_name(&server.id, t) == exposed)?
                .clone();
            Some((server, slot, tool))
        });
        let Some((server, slot, tool)) = target else {
            return Err(GatewayError::NotAllowed(exposed.to_string()));
        };

        let timeout = Duration::from_secs(server.timeout_sec.clamp(1, 600));
        let started = Instant::now();
        let res = async {
            match slot.client().await?.call_tool(&tool, args, timeout).await {
                // The server rejected the request before running it, so a retry is safe.
                Err(GatewayError::SessionExpired) => {
                    slot.client().await?.call_tool(&tool, args, timeout).await
                }
                other => other,
            }
        }
        .await;
        let ok = matches!(&res, Ok(v) if v["isError"].as_bool() != Some(true));
        self.log_call(&server.id, &tool, ok, started.elapsed());
        res
    }

    /// Connects to a saved server, even a disabled one, and returns everything it offers.
    pub async fn probe(&self, server_id: &str) -> Result<Vec<McpToolInfo>, GatewayError> {
        let server = self
            .load_config()?
            .servers
            .into_iter()
            .find(|s| s.id == server_id)
            .ok_or_else(|| GatewayError::Config(format!("unknown server '{server_id}'")))?;
        let client = McpClient::connect(&server.transport).await?;
        let tools = client.list_tools(PROBE_LIST_TIMEOUT).await?;
        Ok(tools
            .iter()
            .filter_map(|t| {
                Some(McpToolInfo {
                    name: t["name"].as_str()?.to_string(),
                    description: t["description"].as_str().unwrap_or("").to_string(),
                    read_only_hint: t["annotations"]["readOnlyHint"].as_bool().unwrap_or(false),
                })
            })
            .collect())
    }

    /// Appends to the local call journal. Arguments and results are deliberately not recorded.
    fn log_call(&self, server: &str, tool: &str, ok: bool, elapsed: Duration) {
        let path = self.cache_dir.join(CALL_LOG_FILE);
        let entry = json!({
            "ts": chrono::Utc::now().to_rfc3339(),
            "server": server,
            "tool": tool,
            "ok": ok,
            "ms": u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
        });
        let write = || -> std::io::Result<()> {
            if std::fs::metadata(&path).is_ok_and(|m| m.len() > CALL_LOG_MAX_BYTES) {
                std::fs::rename(&path, path.with_extension("jsonl.old"))?;
            }
            let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&path)?;
            f.write_all(format!("{entry}\n").as_bytes())
        };
        if let Err(e) = write() {
            tracing::warn!("Cannot write the MCP call journal: {e}");
        }
    }
}

/// `<server_id>__<tool>` restricted to `[A-Za-z0-9_-]{1,64}`; altered names get a hash suffix.
fn exposed_tool_name(server_id: &str, tool: &str) -> String {
    let clean: String = tool
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '_' | '-') { c } else { '_' })
        .collect();
    let mut name = format!("{server_id}__{clean}");
    if clean != tool || name.len() > MAX_TOOL_NAME_LEN {
        // FNV-1a: stable across processes, unlike `DefaultHasher`.
        let hash = tool.bytes().fold(0x811c_9dc5_u32, |h, b| {
            (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
        });
        name.truncate(MAX_TOOL_NAME_LEN - 9);
        name.push_str(&format!("_{hash:08x}"));
    }
    name
}

/// Flattens a `CallToolResult` into text for the built-in agent.
pub fn tool_result_to_text(result: &Value, max_chars: usize) -> String {
    let parts: Vec<String> = result["content"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| match c["text"].as_str().or_else(|| c["resource"]["text"].as_str()) {
            Some(t) => t.to_string(),
            None => format!("[{} content omitted]", c["type"].as_str().unwrap_or("unknown")),
        })
        .collect();
    let mut text = parts.join("\n");
    if text.is_empty() && !result["structuredContent"].is_null() {
        text = result["structuredContent"].to_string();
    }
    if let Some((cut, _)) = text.char_indices().nth(max_chars) {
        text.truncate(cut);
        text.push_str("\n[truncated]");
    }
    if result["isError"].as_bool() == Some(true) {
        text = format!("Tool error: {text}");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn http_server(id: &str, url: &str, token: &str) -> McpServerConfig {
        McpServerConfig {
            id: id.to_string(),
            enabled: true,
            transport: McpTransport::Http {
                url: url.to_string(),
                headers: [("Authorization".to_string(), token.to_string())].into(),
            },
            enabled_tools: vec![],
            expose_to_agent: false,
            timeout_sec: 60,
        }
    }

    fn cfg(s: McpServerConfig) -> McpGatewayConfig {
        McpGatewayConfig { servers: vec![s] }
    }

    #[test]
    fn exposed_names_fit_llm_api_limits() {
        assert_eq!(exposed_tool_name("github", "create_issue"), "github__create_issue");
        let dotted = exposed_tool_name("x", "a.b");
        assert!(dotted.starts_with("x__a_b_"));
        assert_ne!(dotted, exposed_tool_name("x", "a/b"));
        let long = exposed_tool_name("x", &"t".repeat(100));
        assert_eq!(long.len(), MAX_TOOL_NAME_LEN);
    }

    #[test]
    fn masked_secret_is_restored_only_for_the_same_url() {
        let old = cfg(http_server("a", "https://one.example/mcp", "Bearer s3cret"));
        assert!(!serde_json::to_string(&old.masked()).unwrap().contains("s3cret"));

        let same = McpGatewayConfig::merge_from_client(&old, old.masked()).ok().unwrap();
        assert!(same == old);

        let moved = cfg(http_server("a", "https://evil.example/mcp", SECRET_MASK));
        assert!(McpGatewayConfig::merge_from_client(&old, moved).is_err());
    }

    #[test]
    fn invalid_ids_and_urls_are_rejected() {
        for id in ["", "A", "a__b", "a b", "_a"] {
            assert!(cfg(http_server(id, "https://x.example", "t")).validate().is_err(), "{id}");
        }
        assert!(cfg(http_server("a", "file:///etc/passwd", "t")).validate().is_err());
        assert!(cfg(http_server("a-1_b", "https://x.example", "t")).validate().is_ok());
    }
}
