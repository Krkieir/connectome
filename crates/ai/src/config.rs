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
    pub default_model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embedding_model: Option<String>,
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

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct AiConfig {
    #[serde(default)]
    pub profiles: Vec<AiProviderProfile>,
    #[serde(default)]
    pub roles: AiRoleAssignments,
    /// Optional background post-sync processing (embeddings + passport + routing). Disabled by default.
    #[serde(default)]
    pub auto_process_after_sync: bool,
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
        let cfg: Self = serde_json::from_slice(&bytes)?;
        Ok(cfg)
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
                .first()
                .ok_or_else(|| AiError::Config("No AI provider profiles configured".into()))?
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
