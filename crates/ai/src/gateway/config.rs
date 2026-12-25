use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::Path;

use connectome_core::write_atomic;
use serde::{Deserialize, Serialize};

use super::GatewayError;

/// Placeholder returned to clients instead of a stored env/header value.
pub const SECRET_MASK: &str = "***";
const MAX_SERVER_ID_LEN: usize = 32;

fn default_true() -> bool {
    true
}

fn default_timeout_sec() -> u64 {
    60
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum McpTransport {
    Stdio {
        command: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        env: BTreeMap<String, String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<String>,
    },
    /// Streamable HTTP. The legacy HTTP+SSE transport and OAuth are not supported.
    Http {
        url: String,
        #[serde(default)]
        headers: BTreeMap<String, String>,
    },
}

// No `Debug`: env and header values are secrets.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct McpServerConfig {
    /// Stable identifier, also the prefix of exposed tool names (`<id>__<tool>`).
    pub id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub transport: McpTransport,
    /// Upstream tool names the user allowed. Everything else is hidden and refused.
    #[serde(default)]
    pub enabled_tools: Vec<String>,
    /// Also offer the allowed tools to agents that answer in Connectome (the built-in one and
    /// Claude Code). They read untrusted archived chats.
    #[serde(default)]
    pub expose_to_agent: bool,
    #[serde(default = "default_timeout_sec")]
    pub timeout_sec: u64,
}

/// `<LOCAL_CACHE_DIR>/mcp_servers.json`. Holds secrets, so it must never live in `<ARCHIVE_DIR>`.
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct McpGatewayConfig {
    #[serde(default)]
    pub servers: Vec<McpServerConfig>,
}

impl McpGatewayConfig {
    pub fn load_or_default(path: &Path) -> Result<Self, GatewayError> {
        let bytes = match fs::read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(GatewayError::Config(format!("cannot read MCP config: {e}"))),
        };
        let cfg: Self = serde_json::from_slice(&bytes)
            .map_err(|e| GatewayError::Config(format!("invalid mcp_servers.json: {e}")))?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn save(&self, path: &Path) -> Result<(), GatewayError> {
        self.validate()?;
        let json = serde_json::to_vec_pretty(self)
            .map_err(|e| GatewayError::Config(e.to_string()))?;
        write_atomic(path, &json).map_err(|e| GatewayError::Config(e.to_string()))
    }

    /// Whether agents in Connectome would get at least one external tool.
    pub fn has_agent_tools(&self) -> bool {
        self.servers
            .iter()
            .any(|s| s.enabled && s.expose_to_agent && !s.enabled_tools.is_empty())
    }

    pub fn validate(&self) -> Result<(), GatewayError> {
        let mut seen = HashSet::new();
        for s in &self.servers {
            validate_id(&s.id)?;
            if !seen.insert(s.id.as_str()) {
                return Err(GatewayError::Config(format!("duplicate server id '{}'", s.id)));
            }
            let fail = |msg: &str| Err(GatewayError::Config(format!("server '{}': {msg}", s.id)));
            match &s.transport {
                McpTransport::Stdio { command, env, .. } => {
                    if command.trim().is_empty() {
                        return fail("command is empty");
                    }
                    if env.keys().any(|k| k.is_empty() || k.contains(['=', '\0'])) {
                        return fail("invalid environment variable name");
                    }
                }
                McpTransport::Http { url, headers } => {
                    match reqwest::Url::parse(url) {
                        Ok(u) if matches!(u.scheme(), "http" | "https") => {}
                        _ => return fail("url must be a valid http(s) address"),
                    }
                    for (k, v) in headers {
                        if reqwest::header::HeaderName::from_bytes(k.as_bytes()).is_err()
                            || reqwest::header::HeaderValue::from_str(v).is_err()
                        {
                            return fail("invalid HTTP header");
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Copy that is safe to return to a client: env and header values are replaced by a mask.
    pub fn masked(&self) -> Self {
        let mut out = self.clone();
        for s in &mut out.servers {
            for v in secrets_mut(&mut s.transport).values_mut() {
                *v = SECRET_MASK.to_string();
            }
        }
        out
    }

    /// Restores masked values from `existing`. A masked header is refused when the URL changed,
    /// so a stored token cannot be redirected to another address without being re-entered.
    pub fn merge_from_client(existing: &Self, mut incoming: Self) -> Result<Self, GatewayError> {
        for s in &mut incoming.servers {
            let old = existing.servers.iter().find(|o| o.id == s.id);
            let old_secrets = old.and_then(|o| match (&o.transport, &s.transport) {
                (McpTransport::Stdio { env, .. }, McpTransport::Stdio { .. }) => Some(env),
                (
                    McpTransport::Http { url: old_url, headers },
                    McpTransport::Http { url: new_url, .. },
                ) if old_url == new_url => Some(headers),
                _ => None,
            });
            for (key, value) in secrets_mut(&mut s.transport) {
                if value == SECRET_MASK {
                    *value = old_secrets.and_then(|m| m.get(key)).cloned().ok_or_else(|| {
                        GatewayError::Config(format!("server '{}': re-enter the value of '{key}'", s.id))
                    })?;
                }
            }
        }
        incoming.validate()?;
        Ok(incoming)
    }

    /// True if `self` adds a stdio server or changes what an existing one executes.
    pub fn changes_stdio_from(&self, existing: &Self) -> bool {
        self.servers
            .iter()
            .filter(|s| matches!(s.transport, McpTransport::Stdio { .. }))
            .any(|s| {
                !existing
                    .servers
                    .iter()
                    .any(|o| o.id == s.id && o.transport == s.transport)
            })
    }
}

fn secrets_mut(t: &mut McpTransport) -> &mut BTreeMap<String, String> {
    match t {
        McpTransport::Stdio { env, .. } => env,
        McpTransport::Http { headers, .. } => headers,
    }
}

fn validate_id(id: &str) -> Result<(), GatewayError> {
    let ok = !id.is_empty()
        && id.len() <= MAX_SERVER_ID_LEN
        && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_'))
        && !id.contains("__")
        && !id.starts_with('_')
        && !id.ends_with('_');
    if ok {
        Ok(())
    } else {
        Err(GatewayError::Config(format!(
            "invalid server id '{id}': use a-z, 0-9, '-' and single '_' (max {MAX_SERVER_ID_LEN})"
        )))
    }
}
