use std::fs;
use std::path::{Path, PathBuf};

use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::sync::session_identity::{apply_identity, is_same_login};
use crate::sync::{
    ChatGptSessionFile, DeepSeekSessionFile, GrokSessionFile, PerplexitySessionFile,
    is_default_account_label, load_chatgpt_session_file, load_deepseek_session_file,
    load_grok_session_file, load_perplexity_session_file,
};
use crate::write_atomic;

const CHATGPT_COOKIE_PREFIXES: &[&str] = &[
    "__Secure-next-auth.session-token",
    "__Host-next-auth.session-token",
];
const DEEPSEEK_COOKIE_PREFIXES: &[&str] = &["ds_session_id", "userToken"];
const PERPLEXITY_COOKIE_PREFIXES: &[&str] = &["__Secure-next-auth.session-token", "pplx.session-id"];
const GROK_COOKIE_PREFIXES: &[&str] = &["sso", "sso-rw"];

pub fn is_supported_multi_account_provider(provider: &str) -> bool {
    matches!(provider, "chatgpt" | "deepseek" | "perplexity" | "grok")
}

fn cookie_prefixes_for(provider: &str) -> &'static [&'static str] {
    match provider {
        "chatgpt" => CHATGPT_COOKIE_PREFIXES,
        "deepseek" => DEEPSEEK_COOKIE_PREFIXES,
        "perplexity" => PERPLEXITY_COOKIE_PREFIXES,
        "grok" => GROK_COOKIE_PREFIXES,
        _ => &[],
    }
}

fn accounts_file_path(local_cache_dir: &Path, provider: &str) -> PathBuf {
    local_cache_dir.join(format!("{provider}_accounts.json"))
}

fn default_label_for(provider: &str, idx: usize) -> String {
    let base = match provider {
        "chatgpt" => "ChatGPT",
        "deepseek" => "DeepSeek",
        "perplexity" => "Perplexity",
        "grok" => "Grok",
        other => other,
    };
    if idx <= 1 {
        base.to_string()
    } else {
        format!("{base} {idx}")
    }
}

fn is_auto_provider_label(provider: &str, label: &str) -> bool {
    let trimmed = label.trim();
    if is_default_account_label(trimmed) {
        return true;
    }
    let base = match provider {
        "chatgpt" => "ChatGPT",
        "deepseek" => "DeepSeek",
        "perplexity" => "Perplexity",
        "grok" => "Grok",
        _ => return false,
    };
    if trimmed == base {
        return true;
    }
    if let Some(rest) = trimmed.strip_prefix(base).map(str::trim)
        && !rest.is_empty()
        && rest.chars().all(|c| c.is_ascii_digit())
    {
        return true;
    }
    false
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderAccountRecord {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    pub cookie_header: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
    pub source: String,
    pub updated_at: String,
}

impl ProviderAccountRecord {
    pub fn effective_label(&self, provider: &str) -> String {
        self.label
            .trim()
            .chars()
            .next()
            .map(|_| self.label.trim().to_string())
            .or_else(|| {
                self.email
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            })
            .unwrap_or_else(|| default_label_for(provider, 1))
    }

    pub fn has_credentials(&self) -> bool {
        !self.cookie_header.trim().is_empty()
            || self.token.as_deref().is_some_and(|t| !t.trim().is_empty())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProviderAccountsStore {
    pub active_account_id: Option<String>,
    pub accounts: Vec<ProviderAccountRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProviderAccountSummary {
    pub id: String,
    pub provider: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    pub has_token: bool,
    pub source: String,
    pub is_active: bool,
    pub updated_at: String,
}

pub fn next_provider_account_id_and_label(
    provider: &str,
    store: &ProviderAccountsStore,
) -> (String, String) {
    let mut next_num = store.accounts.len() + 1;
    let mut candidate = format!("acc_{next_num}");
    while store.accounts.iter().any(|a| a.id == candidate) {
        next_num += 1;
        candidate = format!("acc_{next_num}");
    }
    (candidate, default_label_for(provider, next_num))
}

fn load_legacy_account(local_cache_dir: &Path, provider: &str) -> Option<ProviderAccountRecord> {
    match provider {
        "chatgpt" => {
            let s = load_chatgpt_session_file(local_cache_dir)?;
            if s.cookie_header.trim().is_empty() && s.access_token.is_none() {
                return None;
            }
            let label = s.effective_label();
            Some(ProviderAccountRecord {
                id: "acc_1".to_string(),
                label,
                email: s.email,
                cookie_header: s.cookie_header,
                token: s.access_token,
                user_agent: s.user_agent,
                source: s.source,
                updated_at: s.updated_at,
            })
        }
        "deepseek" => {
            let s = load_deepseek_session_file(local_cache_dir)?;
            if s.cookie_header.trim().is_empty() && s.bearer_token.is_none() {
                return None;
            }
            let label = s.effective_label();
            Some(ProviderAccountRecord {
                id: "acc_1".to_string(),
                label,
                email: s.email,
                cookie_header: s.cookie_header,
                token: s.bearer_token,
                user_agent: s.user_agent,
                source: s.source,
                updated_at: s.updated_at,
            })
        }
        "perplexity" => {
            let s = load_perplexity_session_file(local_cache_dir)?;
            if s.cookie_header.trim().is_empty() {
                return None;
            }
            let label = s.effective_label();
            Some(ProviderAccountRecord {
                id: "acc_1".to_string(),
                label,
                email: s.email,
                cookie_header: s.cookie_header,
                token: None,
                user_agent: s.user_agent,
                source: s.source,
                updated_at: s.updated_at,
            })
        }
        "grok" => {
            let s = load_grok_session_file(local_cache_dir)?;
            if s.cookie_header.trim().is_empty() {
                return None;
            }
            let label = s.effective_label();
            Some(ProviderAccountRecord {
                id: "acc_1".to_string(),
                label,
                email: s.email,
                cookie_header: s.cookie_header,
                token: None,
                user_agent: s.user_agent,
                source: s.source,
                updated_at: s.updated_at,
            })
        }
        _ => None,
    }
}

fn mirror_active_to_legacy(
    local_cache_dir: &Path,
    provider: &str,
    active: Option<&ProviderAccountRecord>,
) {
    let Some(acc) = active else {
        let filename = format!("{provider}_session.json");
        let path = local_cache_dir.join(filename);
        if path.exists() {
            let _ = fs::remove_file(path);
        }
        return;
    };

    let res = match provider {
        "chatgpt" => {
            let data = ChatGptSessionFile {
                cookie_header: acc.cookie_header.clone(),
                access_token: acc.token.clone(),
                user_agent: acc.user_agent.clone(),
                email: acc.email.clone(),
                label: Some(acc.label.clone()).filter(|s| !s.trim().is_empty()),
                source: acc.source.clone(),
                updated_at: acc.updated_at.clone(),
            };
            serde_json::to_vec_pretty(&data).ok().map(|bytes| {
                write_atomic(&local_cache_dir.join("chatgpt_session.json"), &bytes)
            })
        }
        "deepseek" => {
            let data = DeepSeekSessionFile {
                cookie_header: acc.cookie_header.clone(),
                bearer_token: acc.token.clone(),
                user_agent: acc.user_agent.clone(),
                email: acc.email.clone(),
                label: Some(acc.label.clone()).filter(|s| !s.trim().is_empty()),
                source: acc.source.clone(),
                updated_at: acc.updated_at.clone(),
            };
            serde_json::to_vec_pretty(&data).ok().map(|bytes| {
                write_atomic(&local_cache_dir.join("deepseek_session.json"), &bytes)
            })
        }
        "perplexity" => {
            let data = PerplexitySessionFile {
                cookie_header: acc.cookie_header.clone(),
                user_agent: acc.user_agent.clone(),
                email: acc.email.clone(),
                label: Some(acc.label.clone()).filter(|s| !s.trim().is_empty()),
                source: acc.source.clone(),
                updated_at: acc.updated_at.clone(),
            };
            serde_json::to_vec_pretty(&data).ok().map(|bytes| {
                write_atomic(&local_cache_dir.join("perplexity_session.json"), &bytes)
            })
        }
        "grok" => {
            let data = GrokSessionFile {
                cookie_header: acc.cookie_header.clone(),
                user_agent: acc.user_agent.clone(),
                email: acc.email.clone(),
                label: Some(acc.label.clone()).filter(|s| !s.trim().is_empty()),
                source: acc.source.clone(),
                updated_at: acc.updated_at.clone(),
            };
            serde_json::to_vec_pretty(&data).ok().map(|bytes| {
                write_atomic(&local_cache_dir.join("grok_session.json"), &bytes)
            })
        }
        _ => None,
    };
    let _ = res;
}

pub fn load_provider_accounts(local_cache_dir: &Path, provider: &str) -> ProviderAccountsStore {
    let path = accounts_file_path(local_cache_dir, provider);
    if let Ok(bytes) = fs::read(&path)
        && let Ok(store) = serde_json::from_slice::<ProviderAccountsStore>(&bytes)
    {
        return store;
    }

    let mut store = ProviderAccountsStore::default();
    if let Some(legacy) = load_legacy_account(local_cache_dir, provider) {
        store.active_account_id = Some(legacy.id.clone());
        store.accounts.push(legacy);
        let _ = save_provider_accounts(local_cache_dir, provider, &store);
    }
    store
}

pub fn save_provider_accounts(
    local_cache_dir: &Path,
    provider: &str,
    store: &ProviderAccountsStore,
) -> Result<(), String> {
    if !is_supported_multi_account_provider(provider) {
        return Err(format!("Unsupported provider for multi-account: {provider}"));
    }
    fs::create_dir_all(local_cache_dir).map_err(|e| e.to_string())?;
    let path = accounts_file_path(local_cache_dir, provider);
    let bytes = serde_json::to_vec_pretty(store).map_err(|e| e.to_string())?;
    write_atomic(&path, &bytes).map_err(|e| e.to_string())?;

    let active = store
        .active_account_id
        .as_deref()
        .and_then(|id| store.accounts.iter().find(|a| a.id == id))
        .or_else(|| store.accounts.first());
    mirror_active_to_legacy(local_cache_dir, provider, active);
    Ok(())
}

pub fn summarize_provider_accounts(
    provider: &str,
    store: &ProviderAccountsStore,
) -> Vec<ProviderAccountSummary> {
    store
        .accounts
        .iter()
        .map(|a| ProviderAccountSummary {
            id: a.id.clone(),
            provider: provider.to_string(),
            label: a.effective_label(provider),
            email: a.email.clone(),
            has_token: a.token.as_deref().is_some_and(|t| !t.trim().is_empty()),
            source: a.source.clone(),
            is_active: store.active_account_id.as_deref() == Some(a.id.as_str()),
            updated_at: a.updated_at.clone(),
        })
        .collect()
}

pub fn list_provider_accounts(
    local_cache_dir: &Path,
    provider: &str,
) -> Result<Vec<ProviderAccountSummary>, String> {
    if !is_supported_multi_account_provider(provider) {
        return Err(format!("Unsupported provider: {provider}"));
    }
    let store = load_provider_accounts(local_cache_dir, provider);
    Ok(summarize_provider_accounts(provider, &store))
}

pub fn collect_provider_sync_accounts(
    local_cache_dir: &Path,
    provider: &str,
) -> Vec<ProviderAccountRecord> {
    let store = load_provider_accounts(local_cache_dir, provider);
    store
        .accounts
        .into_iter()
        .filter(|a| a.has_credentials())
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub fn upsert_provider_account(
    local_cache_dir: &Path,
    provider: &str,
    account_id: Option<&str>,
    label: Option<&str>,
    cookie_header: &str,
    token: Option<&str>,
    user_agent: Option<&str>,
    source: &str,
    set_active: bool,
) -> Result<ProviderAccountSummary, String> {
    if !is_supported_multi_account_provider(provider) {
        return Err(format!("Unsupported provider: {provider}"));
    }
    let clean_cookie = cookie_header.trim();
    let clean_token = token.map(str::trim).filter(|s| !s.is_empty());
    if clean_cookie.is_empty() && clean_token.is_none() {
        return Err("Нужно указать cookie или токен.".to_string());
    }
    let clean_ua = user_agent
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let clean_label = label.map(str::trim).filter(|s| !s.is_empty());
    let now = Utc::now().to_rfc3339();

    let mut store = load_provider_accounts(local_cache_dir, provider);
    let prefixes = cookie_prefixes_for(provider);

    let target_id = if let Some(req_id) = account_id.map(str::trim).filter(|s| !s.is_empty()) {
        if req_id == "new" {
            let (new_id, auto_label) = next_provider_account_id_and_label(provider, &store);
            store.accounts.push(ProviderAccountRecord {
                id: new_id.clone(),
                label: clean_label.map(str::to_string).unwrap_or(auto_label),
                email: clean_label.filter(|s| s.contains('@')).map(str::to_string),
                cookie_header: clean_cookie.to_string(),
                token: clean_token.map(str::to_string),
                user_agent: clean_ua,
                source: source.to_string(),
                updated_at: now,
            });
            new_id
        } else if let Some(acc) = store.accounts.iter_mut().find(|a| a.id == req_id) {
            let same = is_same_login(
                prefixes,
                (&acc.cookie_header, acc.token.as_deref()),
                (clean_cookie, clean_token),
            );
            if !same {
                acc.email = None;
                if is_auto_provider_label(provider, &acc.label) {
                    acc.label = default_label_for(provider, 1);
                }
            }
            acc.cookie_header = clean_cookie.to_string();
            acc.token = clean_token.map(str::to_string);
            if clean_ua.is_some() {
                acc.user_agent = clean_ua;
            }
            if let Some(lbl) = clean_label {
                acc.label = lbl.to_string();
            }
            acc.source = source.to_string();
            acc.updated_at = now;
            req_id.to_string()
        } else {
            let idx = store.accounts.len() + 1;
            store.accounts.push(ProviderAccountRecord {
                id: req_id.to_string(),
                label: clean_label
                    .map(str::to_string)
                    .unwrap_or_else(|| default_label_for(provider, idx)),
                email: clean_label.filter(|s| s.contains('@')).map(str::to_string),
                cookie_header: clean_cookie.to_string(),
                token: clean_token.map(str::to_string),
                user_agent: clean_ua,
                source: source.to_string(),
                updated_at: now,
            });
            req_id.to_string()
        }
    } else {
        let (new_id, auto_label) = next_provider_account_id_and_label(provider, &store);
        store.accounts.push(ProviderAccountRecord {
            id: new_id.clone(),
            label: clean_label.map(str::to_string).unwrap_or(auto_label),
            email: clean_label.filter(|s| s.contains('@')).map(str::to_string),
            cookie_header: clean_cookie.to_string(),
            token: clean_token.map(str::to_string),
            user_agent: clean_ua,
            source: source.to_string(),
            updated_at: now,
        });
        new_id
    };

    if set_active || store.active_account_id.is_none() {
        store.active_account_id = Some(target_id.clone());
    }
    save_provider_accounts(local_cache_dir, provider, &store)?;
    summarize_provider_accounts(provider, &store)
        .into_iter()
        .find(|s| s.id == target_id)
        .ok_or_else(|| "Account missing after save".to_string())
}

/// Syncs a legacy single-session write (from `save_*_session_file`) into `<provider>_accounts.json`
/// so the active account stays up to date without spawning duplicates.
pub(crate) fn sync_active_account_from_legacy_save(
    local_cache_dir: &Path,
    provider: &str,
    cookie_header: &str,
    token: Option<&str>,
    user_agent: Option<&str>,
    source: &str,
) {
    let path = accounts_file_path(local_cache_dir, provider);
    if !path.exists() {
        return;
    }
    let Ok(bytes) = fs::read(&path) else {
        return;
    };
    let Ok(mut store) = serde_json::from_slice::<ProviderAccountsStore>(&bytes) else {
        return;
    };
    let active_id = store
        .active_account_id
        .clone()
        .or_else(|| store.accounts.first().map(|a| a.id.clone()));
    if let Some(id) = active_id {
        let _ = upsert_provider_account(
            local_cache_dir,
            provider,
            Some(&id),
            None,
            cookie_header,
            token,
            user_agent,
            source,
            true,
        );
    } else {
        store.accounts.push(ProviderAccountRecord {
            id: "acc_1".to_string(),
            label: default_label_for(provider, 1),
            email: None,
            cookie_header: cookie_header.trim().to_string(),
            token: token
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            user_agent: user_agent
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            source: source.to_string(),
            updated_at: Utc::now().to_rfc3339(),
        });
        store.active_account_id = Some("acc_1".to_string());
        let _ = save_provider_accounts(local_cache_dir, provider, &store);
    }
}

/// Syncs a legacy logout (`remove_*_session_file`) into `<provider>_accounts.json`:
/// returns `true` when an accounts store existed and handled the removal (promoting the
/// next remaining account to `<provider>_session.json`, or removing it if none remain).
pub(crate) fn remove_active_account_from_legacy_logout(
    local_cache_dir: &Path,
    provider: &str,
) -> Result<bool, String> {
    let path = accounts_file_path(local_cache_dir, provider);
    if !path.exists() {
        return Ok(false);
    }
    let store = load_provider_accounts(local_cache_dir, provider);
    if let Some(active_id) = store
        .active_account_id
        .as_deref()
        .or_else(|| store.accounts.first().map(|a| a.id.as_str()))
    {
        remove_provider_account(local_cache_dir, provider, active_id)?;
        return Ok(true);
    }
    Ok(false)
}

pub fn set_active_provider_account(
    local_cache_dir: &Path,
    provider: &str,
    account_id: &str,
) -> Result<Vec<ProviderAccountSummary>, String> {
    if !is_supported_multi_account_provider(provider) {
        return Err(format!("Unsupported provider: {provider}"));
    }
    let mut store = load_provider_accounts(local_cache_dir, provider);
    if !store.accounts.iter().any(|a| a.id == account_id) {
        return Err(format!("Аккаунт {account_id} не найден."));
    }
    store.active_account_id = Some(account_id.to_string());
    save_provider_accounts(local_cache_dir, provider, &store)?;
    Ok(summarize_provider_accounts(provider, &store))
}

pub fn rename_provider_account(
    local_cache_dir: &Path,
    provider: &str,
    account_id: &str,
    label: &str,
) -> Result<Vec<ProviderAccountSummary>, String> {
    if !is_supported_multi_account_provider(provider) {
        return Err(format!("Unsupported provider: {provider}"));
    }
    let clean = label.trim();
    if clean.is_empty() {
        return Err("Название аккаунта не может быть пустым.".to_string());
    }
    let mut store = load_provider_accounts(local_cache_dir, provider);
    let Some(acc) = store.accounts.iter_mut().find(|a| a.id == account_id) else {
        return Err(format!("Аккаунт {account_id} не найден."));
    };
    acc.label = clean.to_string();
    acc.updated_at = Utc::now().to_rfc3339();
    save_provider_accounts(local_cache_dir, provider, &store)?;
    Ok(summarize_provider_accounts(provider, &store))
}

pub fn remove_provider_account(
    local_cache_dir: &Path,
    provider: &str,
    account_id: &str,
) -> Result<Vec<ProviderAccountSummary>, String> {
    if !is_supported_multi_account_provider(provider) {
        return Err(format!("Unsupported provider: {provider}"));
    }
    let mut store = load_provider_accounts(local_cache_dir, provider);
    let before = store.accounts.len();
    store.accounts.retain(|a| a.id != account_id);
    if store.accounts.len() == before {
        return Ok(summarize_provider_accounts(provider, &store));
    }
    if store.active_account_id.as_deref() == Some(account_id) {
        store.active_account_id = store.accounts.first().map(|a| a.id.clone());
    }
    save_provider_accounts(local_cache_dir, provider, &store)?;
    Ok(summarize_provider_accounts(provider, &store))
}

pub fn update_provider_account_identity(
    local_cache_dir: &Path,
    provider: &str,
    account_id: &str,
    email: Option<&str>,
    label: Option<&str>,
) -> bool {
    let mut store = load_provider_accounts(local_cache_dir, provider);
    let Some(acc) = store.accounts.iter_mut().find(|a| a.id == account_id) else {
        return false;
    };
    let mut label_opt = Some(acc.label.clone()).filter(|s| !is_auto_provider_label(provider, s));
    let changed = apply_identity(&mut acc.email, &mut label_opt, email, label);
    if !changed {
        return false;
    }
    if let Some(lbl) = label_opt {
        acc.label = lbl;
    }
    save_provider_accounts(local_cache_dir, provider, &store).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_cache_dir() -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("connectome-multiacc-{}", uuid::Uuid::new_v4()));
        let _ = fs::create_dir_all(&dir);
        dir
    }

    #[test]
    fn migrates_legacy_session_and_supports_multiple_accounts() {
        let dir = temp_cache_dir();
        let legacy = ChatGptSessionFile {
            cookie_header: "__Secure-next-auth.session-token=tok1".to_string(),
            access_token: Some("at1".to_string()),
            user_agent: None,
            email: Some("one@example.com".to_string()),
            label: Some("Personal".to_string()),
            source: "manual".to_string(),
            updated_at: Utc::now().to_rfc3339(),
        };
        let _ = fs::write(
            dir.join("chatgpt_session.json"),
            serde_json::to_vec(&legacy).expect("ser"),
        );

        let list = list_provider_accounts(&dir, "chatgpt").expect("list");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, "acc_1");
        assert_eq!(list[0].label, "Personal");
        assert!(list[0].is_active);

        let added = upsert_provider_account(
            &dir,
            "chatgpt",
            Some("new"),
            Some("Work"),
            "__Secure-next-auth.session-token=tok2",
            Some("at2"),
            None,
            "manual",
            true,
        )
        .expect("add");
        assert_eq!(added.id, "acc_2");
        assert!(added.is_active);

        // Active account must be mirrored into chatgpt_session.json.
        let mirrored = load_chatgpt_session_file(&dir).expect("mirrored");
        assert_eq!(mirrored.cookie_header, "__Secure-next-auth.session-token=tok2");

        // Removing active falls back to acc_1 and mirrors it back.
        let remaining = remove_provider_account(&dir, "chatgpt", "acc_2").expect("rm");
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, "acc_1");
        assert!(remaining[0].is_active);
        let mirrored2 = load_chatgpt_session_file(&dir).expect("mirrored2");
        assert_eq!(mirrored2.cookie_header, "__Secure-next-auth.session-token=tok1");

        let _ = fs::remove_dir_all(dir);
    }
}
