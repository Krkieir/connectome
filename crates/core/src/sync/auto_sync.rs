use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::write_atomic;

pub const DEFAULT_EARLY_STOP_THRESHOLD: usize = 5;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AutoSyncConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_interval_minutes")]
    pub interval_minutes: u64,
    #[serde(default = "default_true")]
    pub sync_gemini: bool,
    #[serde(default = "default_true")]
    pub sync_chatgpt: bool,
    #[serde(default = "default_true")]
    pub sync_antigravity: bool,
    #[serde(default = "default_true")]
    pub sync_deepseek: bool,
    #[serde(default = "default_true")]
    pub sync_perplexity: bool,
    #[serde(default = "default_true")]
    pub sync_grok: bool,
}

fn default_interval_minutes() -> u64 {
    15
}

fn default_true() -> bool {
    true
}

impl Default for AutoSyncConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            interval_minutes: default_interval_minutes(),
            sync_gemini: true,
            sync_chatgpt: true,
            sync_antigravity: true,
            sync_deepseek: true,
            sync_perplexity: true,
            sync_grok: true,
        }
    }
}

impl AutoSyncConfig {
    pub fn normalized(mut self) -> Self {
        self.interval_minutes = self.interval_minutes.clamp(1, 1440);
        self
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AutoSyncStatus {
    pub enabled: bool,
    pub interval_minutes: u64,
    pub sync_gemini: bool,
    pub sync_chatgpt: bool,
    pub sync_antigravity: bool,
    #[serde(default = "default_true")]
    pub sync_deepseek: bool,
    #[serde(default = "default_true")]
    pub sync_perplexity: bool,
    #[serde(default = "default_true")]
    pub sync_grok: bool,
    pub running: bool,
    pub paused_reason: Option<String>,
    pub last_run_at: Option<String>,
    pub next_run_at: Option<String>,
    pub last_result: Option<String>,
    pub consecutive_errors: u32,
}

impl AutoSyncStatus {
    pub fn from_config(cfg: &AutoSyncConfig) -> Self {
        Self {
            enabled: cfg.enabled,
            interval_minutes: cfg.interval_minutes,
            sync_gemini: cfg.sync_gemini,
            sync_chatgpt: cfg.sync_chatgpt,
            sync_antigravity: cfg.sync_antigravity,
            sync_deepseek: cfg.sync_deepseek,
            sync_perplexity: cfg.sync_perplexity,
            sync_grok: cfg.sync_grok,
            ..Default::default()
        }
    }
}

pub fn load_auto_sync_config(local_cache_dir: &Path) -> AutoSyncConfig {
    let path = local_cache_dir.join("auto_sync.json");
    let Ok(bytes) = fs::read(path) else {
        return AutoSyncConfig::default();
    };
    serde_json::from_slice::<AutoSyncConfig>(&bytes)
        .map(AutoSyncConfig::normalized)
        .unwrap_or_default()
}

pub fn save_auto_sync_config(
    local_cache_dir: &Path,
    cfg: &AutoSyncConfig,
) -> Result<AutoSyncConfig, String> {
    fs::create_dir_all(local_cache_dir).map_err(|e| e.to_string())?;
    let normalized = cfg.clone().normalized();
    let path = local_cache_dir.join("auto_sync.json");
    let bytes = serde_json::to_vec_pretty(&normalized).map_err(|e| e.to_string())?;
    write_atomic(&path, &bytes).map_err(|e| e.to_string())?;
    Ok(normalized)
}

const SYNC_HISTORY_FILE: &str = "sync_history.json";

fn sync_history_key(archive_root: &Path, source: &str) -> String {
    format!("{}|{source}", archive_root.display())
}

fn load_sync_history(local_cache_dir: &Path) -> BTreeMap<String, bool> {
    fs::read(local_cache_dir.join(SYNC_HISTORY_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// True when an earlier sync of `source` into this archive walked the whole remote history and
/// saved every chat. Only then may a delta sync stop at the first run of unchanged chats:
/// otherwise older chats missed by an interrupted sync would never be fetched.
pub fn is_sync_history_complete(local_cache_dir: &Path, archive_root: &Path, source: &str) -> bool {
    load_sync_history(local_cache_dir)
        .get(&sync_history_key(archive_root, source))
        .copied()
        .unwrap_or(false)
}

/// Set to `false` before the first chat of a run is written, and to `true` once the run has
/// finished without errors or cancellation.
pub fn set_sync_history_complete(
    local_cache_dir: &Path,
    archive_root: &Path,
    source: &str,
    complete: bool,
) {
    let mut history = load_sync_history(local_cache_dir);
    if history.insert(sync_history_key(archive_root, source), complete) == Some(complete) {
        return;
    }
    let saved = fs::create_dir_all(local_cache_dir)
        .map_err(|e| e.to_string())
        .and_then(|()| serde_json::to_vec_pretty(&history).map_err(|e| e.to_string()))
        .and_then(|bytes| {
            write_atomic(&local_cache_dir.join(SYNC_HISTORY_FILE), &bytes).map_err(|e| e.to_string())
        });
    if let Err(err) = saved {
        tracing::warn!("Failed to save sync history marker: {err}");
    }
}

/// Returns true when a sync error indicates auth expiration, CAPTCHA, rate limit, or Cloudflare challenge,
/// in which case background AutoSyncScheduler must auto-pause instead of hammering the provider.
pub fn is_auto_pause_error(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    [
        "captcha",
        "recaptcha",
        "капч",
        "cloudflare",
        "challenge",
        "snlm0e",
        "accesstoken",
        "сессия истекла",
        "обновить вход",
        " войдите заново",
        "http 401",
        "http 403",
        "http 429",
        "unusual traffic",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

/// Tracks consecutive unchanged chats across recency-sorted pagination pages for Fast Delta Sync.
#[derive(Debug, Clone)]
pub struct DeltaEarlyStop {
    consecutive_unchanged: usize,
    threshold: usize,
    triggered: bool,
}

impl DeltaEarlyStop {
    pub fn new(threshold: usize) -> Self {
        Self {
            consecutive_unchanged: 0,
            threshold: threshold.max(1),
            triggered: false,
        }
    }

    pub fn observe(&mut self, is_known: bool, is_changed: bool) -> bool {
        if is_known && !is_changed {
            self.consecutive_unchanged += 1;
            if self.consecutive_unchanged >= self.threshold {
                self.triggered = true;
            }
        } else {
            self.consecutive_unchanged = 0;
        }
        self.triggered
    }

    pub fn triggered(&self) -> bool {
        self.triggered
    }

    pub fn reset(&mut self) {
        self.consecutive_unchanged = 0;
        self.triggered = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn early_stop_triggers_after_consecutive_unchanged() {
        let mut es = DeltaEarlyStop::new(3);
        assert!(!es.observe(false, true)); // new chat
        assert!(!es.observe(true, false)); // unchanged 1
        assert!(!es.observe(true, true)); // changed resets counter
        assert!(!es.observe(true, false)); // unchanged 1
        assert!(!es.observe(true, false)); // unchanged 2
        assert!(es.observe(true, false)); // unchanged 3 -> stop
        assert!(es.triggered());
        es.reset();
        assert!(!es.triggered());
    }

    #[test]
    fn sync_history_is_tracked_per_archive_and_source() {
        let dir = std::env::temp_dir().join(format!("connectome_hist_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (a, b) = (Path::new("/archive/a"), Path::new("/archive/b"));
        assert!(!is_sync_history_complete(&dir, a, "chatgpt:x"));
        set_sync_history_complete(&dir, a, "chatgpt:x", true);
        assert!(is_sync_history_complete(&dir, a, "chatgpt:x"));
        assert!(!is_sync_history_complete(&dir, b, "chatgpt:x"));
        assert!(!is_sync_history_complete(&dir, a, "chatgpt:y"));
        set_sync_history_complete(&dir, a, "chatgpt:x", false);
        assert!(!is_sync_history_complete(&dir, a, "chatgpt:x"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn auto_pause_error_classifier_catches_auth_and_captcha() {
        assert!(is_auto_pause_error("Google требует пройти капчу (HTTP 429)"));
        assert!(is_auto_pause_error("Cloudflare challenge detected"));
        assert!(is_auto_pause_error("Сессия истекла, войдите заново (SNlM0e)"));
        assert!(is_auto_pause_error("Доступ к ChatGPT API запрещён (HTTP 403)"));
        assert!(!is_auto_pause_error("temporary DNS timeout"));
    }

    #[test]
    fn auto_sync_config_normalizes_and_round_trips() {
        let dir = std::env::temp_dir().join(format!(
            "connectome_autosync_test_{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(1)
        ));
        let cfg = AutoSyncConfig {
            enabled: true,
            interval_minutes: 0,
            sync_gemini: true,
            sync_chatgpt: false,
            sync_antigravity: true,
            sync_deepseek: true,
            sync_perplexity: true,
            sync_grok: true,
        };
        let saved = save_auto_sync_config(&dir, &cfg).expect("save config");
        assert_eq!(saved.interval_minutes, 1);
        let loaded = load_auto_sync_config(&dir);
        assert_eq!(loaded, saved);
        let _ = fs::remove_dir_all(&dir);
    }
}
