use std::fs;
use std::path::{Path, PathBuf};

use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::{ArchiveStore, ChatDocument, write_atomic};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeminiSessionFile {
    pub cookie_header: String,
    pub source: String,
    #[serde(default, alias = "saved_at")]
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoogleAccountRecord {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    pub source: String,
    pub cookie_header: String,
    #[serde(default)]
    pub myactivity_cookie_header: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GoogleAccountsStore {
    pub active_account_id: Option<String>,
    pub accounts: Vec<GoogleAccountRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoogleAccountSummary {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    pub source: String,
    pub has_myactivity: bool,
    pub is_active: bool,
    pub updated_at: String,
}

/// Returns true if `label` is empty or an auto-generated placeholder (e.g. `"Аккаунт 1"`, `"Google Аккаунт 1"`),
/// meaning it is safe to replace automatically once the account's email address is known.
pub fn is_default_account_label(label: &str) -> bool {
    let trimmed = label.trim();
    if trimmed.is_empty() || trimmed == "Аккаунт Google" || trimmed == "Google Аккаунт" {
        return true;
    }
    if let Some(rest) = trimmed.strip_prefix("Аккаунт ")
        && !rest.is_empty()
        && rest.chars().all(|c| c.is_ascii_digit())
    {
        return true;
    }
    if let Some(rest) = trimmed.strip_prefix("Google Аккаунт ")
        && !rest.is_empty()
        && rest.chars().all(|c| c.is_ascii_digit())
    {
        return true;
    }
    false
}

pub fn next_new_account_id_and_label(store: &GoogleAccountsStore) -> (String, String) {
    let mut next_num = store.accounts.len() + 1;
    let mut candidate = format!("acc_{next_num}");
    while store.accounts.iter().any(|a| a.id == candidate) {
        next_num += 1;
        candidate = format!("acc_{next_num}");
    }
    (candidate, format!("Аккаунт {next_num}"))
}

pub fn account_profile_dir(local_cache_dir: &Path, account_id: &str) -> PathBuf {
    if account_id == "acc_1" && local_cache_dir.join("profiles/gemini").exists() {
        return local_cache_dir.join("profiles/gemini");
    }
    local_cache_dir.join(format!("profiles/google_{account_id}"))
}

pub fn load_gemini_session_file(local_cache_dir: &Path) -> Option<GeminiSessionFile> {
    let path = local_cache_dir.join("gemini_session.json");
    let bytes = fs::read(&path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub fn save_gemini_session_file(
    local_cache_dir: &Path,
    cookie_header: &str,
    source: &str,
) -> Result<(), String> {
    fs::create_dir_all(local_cache_dir).map_err(|e| e.to_string())?;
    let path = local_cache_dir.join("gemini_session.json");
    let data = GeminiSessionFile {
        cookie_header: cookie_header.to_string(),
        source: source.to_string(),
        updated_at: Utc::now().to_rfc3339(),
    };
    let bytes = serde_json::to_vec_pretty(&data).map_err(|e| e.to_string())?;
    write_atomic(&path, &bytes).map_err(|e| e.to_string())
}

pub fn load_myactivity_session_file(local_cache_dir: &Path) -> Option<GeminiSessionFile> {
    let path = local_cache_dir.join("myactivity_session.json");
    let bytes = fs::read(&path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub fn save_myactivity_session_file(
    local_cache_dir: &Path,
    cookie_header: &str,
    source: &str,
) -> Result<(), String> {
    fs::create_dir_all(local_cache_dir).map_err(|e| e.to_string())?;
    let path = local_cache_dir.join("myactivity_session.json");
    let data = GeminiSessionFile {
        cookie_header: cookie_header.to_string(),
        source: source.to_string(),
        updated_at: Utc::now().to_rfc3339(),
    };
    let bytes = serde_json::to_vec_pretty(&data).map_err(|e| e.to_string())?;
    write_atomic(&path, &bytes).map_err(|e| e.to_string())
}

pub fn load_google_accounts(local_cache_dir: &Path) -> GoogleAccountsStore {
    let path = local_cache_dir.join("google_accounts.json");
    if let Ok(bytes) = fs::read(&path)
        && let Ok(store) = serde_json::from_slice::<GoogleAccountsStore>(&bytes)
    {
        return store;
    }

    let mut store = GoogleAccountsStore::default();
    if let Some(legacy) = load_gemini_session_file(local_cache_dir) {
        let myact = load_myactivity_session_file(local_cache_dir).map(|m| m.cookie_header);
        store.accounts.push(GoogleAccountRecord {
            id: "acc_1".to_string(),
            label: "Аккаунт 1".to_string(),
            email: None,
            source: legacy.source,
            cookie_header: legacy.cookie_header,
            myactivity_cookie_header: myact,
            updated_at: legacy.updated_at,
        });
        store.active_account_id = Some("acc_1".to_string());
        let _ = save_google_accounts(local_cache_dir, &store);
    }
    store
}

pub fn save_google_accounts(
    local_cache_dir: &Path,
    store: &GoogleAccountsStore,
) -> Result<(), String> {
    fs::create_dir_all(local_cache_dir).map_err(|e| e.to_string())?;
    let path = local_cache_dir.join("google_accounts.json");
    let bytes = serde_json::to_vec_pretty(store).map_err(|e| e.to_string())?;
    write_atomic(&path, &bytes).map_err(|e| e.to_string())?;

    if let Some(active) = store
        .active_account_id
        .as_ref()
        .and_then(|id| store.accounts.iter().find(|a| &a.id == id))
    {
        let _ = save_gemini_session_file(local_cache_dir, &active.cookie_header, &active.source);
        if let Some(ref myact) = active.myactivity_cookie_header {
            let _ = save_myactivity_session_file(local_cache_dir, myact, &active.source);
        } else {
            let p = local_cache_dir.join("myactivity_session.json");
            if p.exists() {
                let _ = fs::remove_file(p);
            }
        }
    } else {
        let g = local_cache_dir.join("gemini_session.json");
        if g.exists() {
            let _ = fs::remove_file(g);
        }
        let m = local_cache_dir.join("myactivity_session.json");
        if m.exists() {
            let _ = fs::remove_file(m);
        }
    }
    Ok(())
}

pub fn summarize_google_accounts(store: &GoogleAccountsStore) -> Vec<GoogleAccountSummary> {
    store
        .accounts
        .iter()
        .map(|a| GoogleAccountSummary {
            id: a.id.clone(),
            label: a.label.clone(),
            email: a.email.clone(),
            source: a.source.clone(),
            has_myactivity: a
                .myactivity_cookie_header
                .as_deref()
                .is_some_and(|s| s.contains("OSID=")),
            is_active: store.active_account_id.as_deref() == Some(a.id.as_str()),
            updated_at: a.updated_at.clone(),
        })
        .collect()
}

pub fn collect_sync_accounts(local_cache_dir: &Path) -> Vec<GoogleAccountRecord> {
    let store = load_google_accounts(local_cache_dir);
    if !store.accounts.is_empty() {
        return store.accounts;
    }
    if let Some(session) = load_gemini_session_file(local_cache_dir) {
        return vec![GoogleAccountRecord {
            id: "acc_1".to_string(),
            label: "Аккаунт 1".to_string(),
            email: None,
            source: session.source,
            cookie_header: session.cookie_header,
            myactivity_cookie_header: load_myactivity_session_file(local_cache_dir)
                .map(|m| m.cookie_header),
            updated_at: session.updated_at,
        }];
    }
    Vec::new()
}

pub fn upsert_google_account_cookies(
    local_cache_dir: &Path,
    account_id: &str,
    label_opt: Option<&str>,
    cookie_header: &str,
    source: &str,
    set_active: bool,
) -> Result<(), String> {
    let mut store = load_google_accounts(local_cache_dir);
    let now = Utc::now().to_rfc3339();
    if let Some(acc) = store.accounts.iter_mut().find(|a| a.id == account_id) {
        acc.cookie_header = cookie_header.to_string();
        acc.source = source.to_string();
        acc.updated_at = now;
        if let Some(lbl) = label_opt.map(str::trim).filter(|s| !s.is_empty())
            && (!is_default_account_label(lbl) || is_default_account_label(&acc.label))
        {
            acc.label = lbl.to_string();
        }
    } else {
        let idx = store.accounts.len() + 1;
        store.accounts.push(GoogleAccountRecord {
            id: account_id.to_string(),
            label: label_opt
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .unwrap_or_else(|| format!("Аккаунт {idx}")),
            email: label_opt
                .map(str::trim)
                .filter(|s| s.contains('@'))
                .map(ToString::to_string),
            source: source.to_string(),
            cookie_header: cookie_header.to_string(),
            myactivity_cookie_header: None,
            updated_at: now,
        });
    }
    if set_active || store.active_account_id.is_none() {
        store.active_account_id = Some(account_id.to_string());
    }
    save_google_accounts(local_cache_dir, &store)
}

pub fn set_account_myactivity_cookies(
    local_cache_dir: &Path,
    account_id: &str,
    myactivity_header: &str,
) -> Result<(), String> {
    let mut store = load_google_accounts(local_cache_dir);
    if let Some(acc) = store.accounts.iter_mut().find(|a| a.id == account_id) {
        acc.myactivity_cookie_header = Some(myactivity_header.to_string());
        acc.updated_at = Utc::now().to_rfc3339();
        return save_google_accounts(local_cache_dir, &store);
    }
    save_myactivity_session_file(local_cache_dir, myactivity_header, "webview")
}

/// Stores `email` on the Google account record (even if `label` was customized by the user)
/// and replaces `label` with `email` when `label` is empty or a default placeholder.
/// Returns `true` if `label` or `email` was changed.
pub fn update_account_label_if_default(
    local_cache_dir: &Path,
    account_id: &str,
    email: &str,
) -> bool {
    let clean_email = email.trim();
    if clean_email.is_empty() {
        return false;
    }
    let mut store = load_google_accounts(local_cache_dir);
    let Some(acc) = store.accounts.iter_mut().find(|a| a.id == account_id) else {
        return false;
    };
    let mut changed = false;
    let mut label_changed = false;
    if acc.email.as_deref() != Some(clean_email) {
        acc.email = Some(clean_email.to_string());
        changed = true;
    }
    if is_default_account_label(&acc.label) && acc.label != clean_email {
        acc.label = clean_email.to_string();
        changed = true;
        label_changed = true;
    }
    if !changed {
        return false;
    }
    save_google_accounts(local_cache_dir, &store).is_ok() && label_changed
}

pub fn chat_matches_local_with_cached_media(
    local: &ChatDocument,
    remote: &ChatDocument,
    store: &ArchiveStore,
) -> bool {
    if local.title != remote.title
        || local.model != remote.model
        || local.active_leaf_id != remote.active_leaf_id
        || local.root_ids != remote.root_ids
        || local.nodes.len() != remote.nodes.len()
        || local.unknown_blocks != remote.unknown_blocks
    {
        return false;
    }

    for (id, r_node) in &remote.nodes {
        let Some(l_node) = local.nodes.get(id) else {
            return false;
        };
        if l_node.parent_id != r_node.parent_id
            || l_node.children_ids != r_node.children_ids
            || l_node.role != r_node.role
            || l_node.content_md != r_node.content_md
            || l_node.thinking != r_node.thinking
            || l_node.widgets != r_node.widgets
        {
            return false;
        }
        let has_remote_att = r_node.attachments.iter().any(|a| {
            a.relative_path.starts_with("http://") || a.relative_path.starts_with("https://")
        });
        if has_remote_att {
            if l_node.attachments.is_empty()
                || l_node.attachments.len() > r_node.attachments.len()
                || !l_node.attachments.iter().all(|a| {
                    !a.sha256.is_empty()
                        && !a.relative_path.starts_with("http")
                        && store.resolve_safe(&a.relative_path).is_ok_and(|p| p.exists())
                })
            {
                return false;
            }
            let remote_wants_video = r_node.attachments.iter().any(|a| {
                let lm = a.mime_type.to_ascii_lowercase();
                let ln = a.filename.to_ascii_lowercase();
                lm.starts_with("video/") || ln.ends_with(".mp4") || ln.ends_with(".webm")
            });
            let local_has_poster_only = l_node.attachments.iter().any(|a| {
                let lm = a.mime_type.to_ascii_lowercase();
                let ln = a.filename.to_ascii_lowercase();
                (ln.ends_with(".mp4") || ln.ends_with(".webm")) && lm.starts_with("image/")
            });
            let already_attempted = l_node
                .metadata
                .get("video_fetch_attempted")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            if remote_wants_video && local_has_poster_only && !already_attempted {
                return false;
            }
        } else if l_node.attachments != r_node.attachments {
            return false;
        }
    }

    true
}
