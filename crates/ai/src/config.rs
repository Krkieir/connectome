use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use connectome_core::write_atomic;
use serde::{Deserialize, Serialize};

use crate::AiError;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AiProviderKind {
    OpenAiCompatible,
    Anthropic,
    Gemini,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AiProviderProfile {
    pub id: String,
    pub name: String,
    pub kind: AiProviderKind,
    pub base_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    /// Models of this provider the user picked for Connectome.
    #[serde(default)]
    pub models: Vec<String>,
    /// Used when a role names only the provider; always one of `models`, or empty.
    #[serde(default)]
    pub default_model: String,
}

/// The model picked for a single request instead of the one assigned in the settings.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModelChoice {
    pub profile_id: String,
    pub model: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum EmbeddingConfig {
    Off,
    Http { profile_id: String, model: String },
}

impl Default for EmbeddingConfig {
    fn default() -> Self {
        Self::Off
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct AiRoleAssignments {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat_profile_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fast_profile_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fast_model: Option<String>,
    #[serde(default)]
    pub embeddings: EmbeddingConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CliAccountProfile {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CliAgentsConfig {
    /// Max tool-call rounds per turn; `0` means no fixed limit (bounded by `timeout_secs` and `stop_on_repeat`).
    #[serde(default = "default_max_tool_rounds")]
    pub max_tool_rounds: usize,
    #[serde(default = "default_max_calls_per_round")]
    pub max_calls_per_round: usize,
    #[serde(default = "default_max_tool_result_chars")]
    pub max_tool_result_chars: usize,
    #[serde(default = "default_max_tool_trace_chars")]
    pub max_tool_trace_chars: usize,
    #[serde(default = "default_max_history_chars")]
    pub max_history_chars: usize,
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
    /// Stop the tool loop if the agent repeats the exact same tool call batch twice in a row.
    #[serde(default = "default_true")]
    pub stop_on_repeat: bool,
    /// Optional reasoning effort for CLIs that support `--effort` (`low|medium|high|xhigh|max`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// Extra instructions appended to the CLI agent prompt.
    #[serde(default)]
    pub custom_instructions: String,
    #[serde(default = "default_true")]
    pub default_use_archive: bool,
    #[serde(default)]
    pub default_allow_write: bool,
    /// User-added isolated account profiles per CLI agent id (`codex`, `claude_code`, `opencode`).
    /// Credentials stay inside `<LOCAL_CACHE_DIR>/cli_accounts/<agent>/<id>` and are managed only by the CLI.
    #[serde(default)]
    pub accounts: BTreeMap<String, Vec<CliAccountProfile>>,
    /// Active account profile id per CLI agent id. Absent means the system default account.
    #[serde(default)]
    pub active_accounts: BTreeMap<String, String>,
    /// Optional default model slug per CLI agent id used when a chat request omits `model`.
    #[serde(default)]
    pub default_models: BTreeMap<String, String>,
}

fn default_max_tool_rounds() -> usize { 30 }
fn default_max_calls_per_round() -> usize { 16 }
fn default_max_tool_result_chars() -> usize { 20_000 }
fn default_max_tool_trace_chars() -> usize { 96_000 }
fn default_max_history_chars() -> usize { 120_000 }
fn default_timeout_secs() -> u64 { 900 }
fn default_true() -> bool { true }

pub fn is_valid_cli_account_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 48
        && !id.eq_ignore_ascii_case("default")
        && id.starts_with(|c: char| c.is_ascii_alphanumeric())
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub fn is_valid_cli_model_name(model: &str) -> bool {
    model.len() <= 100
        && model.starts_with(|c: char| c.is_ascii_alphanumeric())
        && model
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.:/[]".contains(c))
}

fn is_valid_agent_key(key: &str) -> bool {
    matches!(key, "antigravity" | "codex" | "claude_code" | "opencode")
}

fn is_multi_account_agent_key(key: &str) -> bool {
    matches!(key, "codex" | "claude_code" | "opencode")
}

impl Default for CliAgentsConfig {
    fn default() -> Self {
        Self {
            max_tool_rounds: default_max_tool_rounds(),
            max_calls_per_round: default_max_calls_per_round(),
            max_tool_result_chars: default_max_tool_result_chars(),
            max_tool_trace_chars: default_max_tool_trace_chars(),
            max_history_chars: default_max_history_chars(),
            timeout_secs: default_timeout_secs(),
            stop_on_repeat: true,
            effort: None,
            custom_instructions: String::new(),
            default_use_archive: true,
            default_allow_write: false,
            accounts: BTreeMap::new(),
            active_accounts: BTreeMap::new(),
            default_models: BTreeMap::new(),
        }
    }
}

impl CliAgentsConfig {
    pub fn normalize(&mut self) {
        self.max_tool_rounds = self.max_tool_rounds.min(500);
        self.max_calls_per_round = self.max_calls_per_round.clamp(1, 64);
        self.max_tool_result_chars = self.max_tool_result_chars.clamp(1_000, 200_000);
        self.max_tool_trace_chars = self.max_tool_trace_chars.clamp(10_000, 400_000);
        self.max_history_chars = self.max_history_chars.clamp(10_000, 400_000);
        self.timeout_secs = self.timeout_secs.clamp(30, 3_600);
        self.effort = self.effort.as_deref().and_then(|e| {
            let trimmed = e.trim().to_ascii_lowercase();
            matches!(trimmed.as_str(), "none" | "low" | "medium" | "high" | "xhigh" | "max")
                .then_some(trimmed)
        });
        if self.custom_instructions.chars().count() > 4_000 {
            self.custom_instructions = self.custom_instructions.chars().take(4_000).collect();
        }
        if !self.default_use_archive {
            self.default_allow_write = false;
        }
        self.accounts.retain(|k, list| {
            if !is_multi_account_agent_key(k) {
                return false;
            }
            let mut seen = std::collections::HashSet::new();
            list.retain_mut(|acc| {
                acc.id = acc.id.trim().to_string();
                if !is_valid_cli_account_id(&acc.id) || !seen.insert(acc.id.clone()) {
                    return false;
                }
                let label = acc.label.trim();
                acc.label = if label.is_empty() {
                    acc.id.clone()
                } else {
                    label.chars().take(80).collect()
                };
                true
            });
            !list.is_empty()
        });
        self.active_accounts.retain(|k, id| {
            *id = id.trim().to_string();
            is_multi_account_agent_key(k)
                && self
                    .accounts
                    .get(k)
                    .is_some_and(|list| list.iter().any(|a| &a.id == id))
        });
        self.default_models.retain(|k, model| {
            *model = model.trim().to_string();
            is_valid_agent_key(k) && is_valid_cli_model_name(model)
        });
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct AiConfig {
    #[serde(default)]
    pub profiles: Vec<AiProviderProfile>,
    #[serde(default)]
    pub roles: AiRoleAssignments,
    /// Optional background post-sync processing (embeddings + passport + routing). Disabled by default.
    #[serde(default)]
    pub auto_process_after_sync: bool,
    /// Advanced defaults and guardrails for local CLI agents (`agy`, `codex`, `claude`).
    #[serde(default)]
    pub cli_agents: CliAgentsConfig,
}

/// Returns true for OpenCode/free-gateway model IDs explicitly considered zero-retention / safe
/// when the user enables the OpenCode privacy filter.
pub fn is_zero_retention_opencode_model(model: &str) -> bool {
    let lower = model.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    lower.contains("zero")
        || lower.contains("zdr")
        || lower.contains("no-train")
        || lower.contains("notrain")
        || lower.contains("local")
        || lower.starts_with("ollama/")
        || lower.starts_with("lmstudio/")
}

impl AiConfig {
    pub fn load_or_default(path: &Path) -> Result<Self, AiError> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let bytes = fs::read(path)?;
        let mut cfg: Self = serde_json::from_slice(&bytes)?;
        cfg.normalize();
        Ok(cfg)
    }

    /// Reads configs written before `models` existed and drops references to removed
    /// providers and models.
    fn normalize(&mut self) {
        for p in &mut self.profiles {
            let mut models: Vec<String> = Vec::new();
            for m in &p.models {
                let m = m.trim();
                if !m.is_empty() && !models.iter().any(|x| x == m) {
                    models.push(m.to_string());
                }
            }
            p.models = models;
            let default_model = p.default_model.trim().to_string();
            p.default_model = if p.models.contains(&default_model) {
                default_model
            } else if let Some(first) = p.models.first() {
                first.clone()
            } else {
                if !default_model.is_empty() {
                    p.models.push(default_model.clone());
                }
                default_model
            };
        }

        let profiles = &self.profiles;
        let fix_role = |profile_id: &mut Option<String>, model: &mut Option<String>| {
            let profile = profiles.iter().find(|p| Some(&p.id) == profile_id.as_ref());
            if profile.is_none() {
                *profile_id = None;
            }
            if !profile.is_some_and(|p| model.as_ref().is_some_and(|m| p.models.contains(m))) {
                *model = None;
            }
        };
        let roles = &mut self.roles;
        fix_role(&mut roles.chat_profile_id, &mut roles.chat_model);
        fix_role(&mut roles.fast_profile_id, &mut roles.fast_model);
        if let EmbeddingConfig::Http { profile_id, model } = &roles.embeddings
            && (model.trim().is_empty() || !profiles.iter().any(|p| &p.id == profile_id))
        {
            roles.embeddings = EmbeddingConfig::Off;
        }
        self.cli_agents.normalize();
    }

    /// The config for one request, answered by `choice` when the user picked a model for it.
    pub fn with_model(mut self, choice: Option<&ModelChoice>) -> Self {
        if let Some(c) = choice {
            self.roles.chat_profile_id = Some(c.profile_id.clone());
            self.roles.chat_model = Some(c.model.clone());
        }
        self
    }

    pub fn save(&self, path: &Path) -> Result<(), AiError> {
        let json = serde_json::to_vec_pretty(self)?;
        write_atomic(path, &json)?;
        Ok(())
    }

    /// Returns a copy of `AiConfig` with `api_key` values masked for safe UI display.
    pub fn masked(&self) -> Self {
        let mut out = self.clone();
        for profile in &mut out.profiles {
            if let Some(key) = &profile.api_key {
                if !key.is_empty() {
                    profile.api_key = Some(mask_secret(key));
                }
            }
        }
        out
    }

    /// Merges an incoming UI config update, preserving existing `api_key` if the UI
    /// passed back a masked placeholder (`***`) or empty string when unchanged.
    pub fn merge_from_client(existing: &Self, incoming: Self) -> Self {
        let mut out = incoming;
        for profile in &mut out.profiles {
            let is_masked = profile
                .api_key
                .as_deref()
                .map(|k| k.contains("***"))
                .unwrap_or(false);
            if is_masked {
                profile.api_key = existing
                    .profiles
                    .iter()
                    .find(|p| p.id == profile.id)
                    .and_then(|p| p.api_key.clone());
            } else if profile.api_key.as_deref() == Some("") {
                profile.api_key = None;
            }
        }
        out.normalize();
        out
    }

    pub fn resolve_chat_target(&self) -> Result<(&AiProviderProfile, String), AiError> {
        self.resolve_role(
            self.roles.chat_profile_id.as_deref(),
            self.roles.chat_model.as_deref(),
        )
    }

    pub fn resolve_fast_target(&self) -> Result<(&AiProviderProfile, String), AiError> {
        if self.roles.fast_profile_id.is_some() {
            self.resolve_role(
                self.roles.fast_profile_id.as_deref(),
                self.roles.fast_model.as_deref(),
            )
        } else {
            self.resolve_chat_target()
        }
    }

    fn resolve_role(
        &self,
        profile_id: Option<&str>,
        model_override: Option<&str>,
    ) -> Result<(&AiProviderProfile, String), AiError> {
        let profile = if let Some(pid) = profile_id {
            self.profiles
                .iter()
                .find(|p| p.id == pid)
                .ok_or_else(|| AiError::Config(format!("AI profile not found: {pid}")))?
        } else {
            self.profiles
                .iter()
                .find(|p| !p.models.is_empty() || !p.default_model.is_empty())
                .ok_or_else(|| AiError::Config("No AI models configured".into()))?
        };
        let model = model_override
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .unwrap_or(&profile.default_model)
            .to_string();
        if model.is_empty() {
            return Err(AiError::Config(format!(
                "No model specified for profile '{}'",
                profile.name
            )));
        }
        Ok((profile, model))
    }
}

fn mask_secret(secret: &str) -> String {
    let chars: Vec<char> = secret.chars().collect();
    if chars.len() <= 8 {
        return "***".to_string();
    }
    let prefix: String = chars[..4].iter().collect();
    let suffix: String = chars[chars.len() - 4..].iter().collect();
    format!("{prefix}***{suffix}")
}
