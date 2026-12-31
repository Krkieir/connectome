use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{
    ChatGptSessionInfo, ChatGptSyncClient, CoreError, DeepSeekSyncClient, GeminiSyncClient,
    GrokSyncClient, PerplexitySyncClient, collect_provider_sync_accounts, load_google_accounts,
    summarize_google_accounts, update_provider_account_identity,
};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProviderSyncSource {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProviderDescriptor {
    pub id: String,
    pub label: String,
    pub color: String,
    pub supports_sync: bool,
    pub supports_webview_login: bool,
    pub supports_manual_auth: bool,
    pub supports_json_import: bool,
    pub supports_multi_account: bool,
    pub coming_soon: bool,
    pub sync_sources: Vec<ProviderSyncSource>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServiceAccountSummary {
    pub id: String,
    pub provider: String,
    pub label: String,
    pub source: String,
    pub authenticated: bool,
    pub has_myactivity: bool,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProvidersSnapshot {
    pub providers: Vec<ProviderDescriptor>,
    pub accounts: Vec<ServiceAccountSummary>,
}

/// Single source of truth for all providers known to Connectome.
pub fn all_provider_descriptors() -> Vec<ProviderDescriptor> {
    vec![
        ProviderDescriptor {
            id: "gemini".to_string(),
            label: "Gemini".to_string(),
            color: "#4285f4".to_string(),
            supports_sync: true,
            supports_webview_login: true,
            supports_manual_auth: true,
            supports_json_import: false,
            supports_multi_account: true,
            coming_soon: false,
            sync_sources: vec![
                ProviderSyncSource {
                    id: "gemini".to_string(),
                    label: "DOM / API (Gemini)".to_string(),
                },
                ProviderSyncSource {
                    id: "myactivity".to_string(),
                    label: "Только MyActivity".to_string(),
                },
            ],
        },
        ProviderDescriptor {
            id: "chatgpt".to_string(),
            label: "ChatGPT".to_string(),
            color: "#10a37f".to_string(),
            supports_sync: true,
            supports_webview_login: true,
            supports_manual_auth: true,
            supports_json_import: true,
            supports_multi_account: true,
            coming_soon: false,
            sync_sources: vec![ProviderSyncSource {
                id: "chatgpt".to_string(),
                label: "Синхронизация (сессия)".to_string(),
            }],
        },
        ProviderDescriptor {
            id: "perplexity".to_string(),
            label: "Perplexity".to_string(),
            color: "#22b8cf".to_string(),
            supports_sync: true,
            supports_webview_login: true,
            supports_manual_auth: true,
            supports_json_import: true,
            supports_multi_account: true,
            coming_soon: false,
            sync_sources: vec![ProviderSyncSource {
                id: "perplexity".to_string(),
                label: "Синхронизация (сессия)".to_string(),
            }],
        },
        ProviderDescriptor {
            id: "deepseek".to_string(),
            label: "DeepSeek".to_string(),
            color: "#4d6bfe".to_string(),
            supports_sync: true,
            supports_webview_login: true,
            supports_manual_auth: true,
            supports_json_import: true,
            supports_multi_account: true,
            coming_soon: false,
            sync_sources: vec![ProviderSyncSource {
                id: "deepseek".to_string(),
                label: "Синхронизация (сессия)".to_string(),
            }],
        },
        ProviderDescriptor {
            id: "grok".to_string(),
            label: "Grok".to_string(),
            color: "#f59e0b".to_string(),
            supports_sync: true,
            supports_webview_login: true,
            supports_manual_auth: true,
            supports_json_import: true,
            supports_multi_account: true,
            coming_soon: false,
            sync_sources: vec![ProviderSyncSource {
                id: "grok".to_string(),
                label: "Синхронизация (сессия)".to_string(),
            }],
        },
        ProviderDescriptor {
            id: "claude".to_string(),
            label: "Claude".to_string(),
            color: "#d97757".to_string(),
            supports_sync: false,
            supports_webview_login: false,
            supports_manual_auth: false,
            supports_json_import: false,
            supports_multi_account: false,
            coming_soon: true,
            sync_sources: Vec::new(),
        },
        ProviderDescriptor {
            id: "antigravity".to_string(),
            label: "Antigravity".to_string(),
            color: "#8b5cf6".to_string(),
            supports_sync: true,
            supports_webview_login: false,
            supports_manual_auth: false,
            supports_json_import: false,
            supports_multi_account: false,
            coming_soon: false,
            sync_sources: vec![ProviderSyncSource {
                id: "antigravity".to_string(),
                label: "Локальный архив (read-only)".to_string(),
            }],
        },
        ProviderDescriptor {
            id: "connectome".to_string(),
            label: "Connectome".to_string(),
            color: "#a855f7".to_string(),
            supports_sync: false,
            supports_webview_login: false,
            supports_manual_auth: false,
            supports_json_import: false,
            supports_multi_account: false,
            coming_soon: false,
            sync_sources: Vec::new(),
        },
        ProviderDescriptor {
            id: "other".to_string(),
            label: "Другое".to_string(),
            color: "#9aa0a6".to_string(),
            supports_sync: false,
            supports_webview_login: false,
            supports_manual_auth: false,
            supports_json_import: false,
            supports_multi_account: false,
            coming_soon: false,
            sync_sources: Vec::new(),
        },
    ]
}

/// Collects all connected accounts across all supported providers.
pub fn collect_all_service_accounts(local_cache_dir: &Path) -> Vec<ServiceAccountSummary> {
    let mut out = Vec::new();

    let google_store = load_google_accounts(local_cache_dir);
    for acc in summarize_google_accounts(&google_store) {
        out.push(ServiceAccountSummary {
            id: acc.id,
            provider: "gemini".to_string(),
            label: acc.label,
            source: acc.source,
            authenticated: true,
            has_myactivity: acc.has_myactivity,
            updated_at: Some(acc.updated_at),
        });
    }

    for gpt in collect_provider_sync_accounts(local_cache_dir, "chatgpt") {
        out.push(ServiceAccountSummary {
            id: format!("chatgpt_{}", gpt.id),
            provider: "chatgpt".to_string(),
            label: gpt.effective_label("chatgpt"),
            source: gpt.source,
            authenticated: true,
            has_myactivity: false,
            updated_at: Some(gpt.updated_at),
        });
    }

    for ds in collect_provider_sync_accounts(local_cache_dir, "deepseek") {
        out.push(ServiceAccountSummary {
            id: format!("deepseek_{}", ds.id),
            provider: "deepseek".to_string(),
            label: ds.effective_label("deepseek"),
            source: ds.source,
            authenticated: true,
            has_myactivity: false,
            updated_at: Some(ds.updated_at),
        });
    }

    for px in collect_provider_sync_accounts(local_cache_dir, "perplexity") {
        out.push(ServiceAccountSummary {
            id: format!("perplexity_{}", px.id),
            provider: "perplexity".to_string(),
            label: px.effective_label("perplexity"),
            source: px.source,
            authenticated: true,
            has_myactivity: false,
            updated_at: Some(px.updated_at),
        });
    }

    for gk in collect_provider_sync_accounts(local_cache_dir, "grok") {
        out.push(ServiceAccountSummary {
            id: format!("grok_{}", gk.id),
            provider: "grok".to_string(),
            label: gk.effective_label("grok"),
            source: gk.source,
            authenticated: true,
            has_myactivity: false,
            updated_at: Some(gk.updated_at),
        });
    }

    if super::default_antigravity_dir().is_some() {
        let device_name = super::current_device_name();
        out.push(ServiceAccountSummary {
            id: super::antigravity_device_account_id(),
            provider: "antigravity".to_string(),
            label: format!("Antigravity ({device_name})"),
            source: "local".to_string(),
            authenticated: true,
            has_myactivity: false,
            updated_at: None,
        });
    }

    out
}

pub fn build_providers_snapshot(local_cache_dir: &Path) -> ProvidersSnapshot {
    ProvidersSnapshot {
        providers: all_provider_descriptors(),
        accounts: collect_all_service_accounts(local_cache_dir),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AccountHealthStatus {
    pub id: String,
    pub provider: String,
    pub label: String,
    /// "ok" | "expired" | "captcha" | "error"
    pub status: String,
    pub message: String,
    pub source: String,
    pub has_myactivity: bool,
    pub updated_at: Option<String>,
    pub needs_reauth: bool,
}

/// Checks live cookie/session availability across all configured providers.
/// Token-only logins have no cookie session to query, so the token itself is checked.
async fn check_chatgpt_login(
    client: &ChatGptSyncClient,
    cookie_header: &str,
) -> Result<ChatGptSessionInfo, CoreError> {
    if cookie_header.trim().is_empty() {
        client.verify_access_token().await?;
        return Ok(ChatGptSessionInfo::default());
    }
    client.fetch_session_info().await
}

pub async fn check_all_accounts_health(local_cache_dir: &Path) -> Vec<AccountHealthStatus> {
    let mut results = Vec::new();

    let google_store = load_google_accounts(local_cache_dir);
    for acc in summarize_google_accounts(&google_store) {
        let cookie_header = google_store
            .accounts
            .iter()
            .find(|r| r.id == acc.id)
            .map(|r| r.cookie_header.clone())
            .unwrap_or_default();

        let (status, message, needs_reauth) = match GeminiSyncClient::new(&cookie_header) {
            Ok(client) => match client.fetch_session_tokens().await {
                Ok(_) => ("ok".to_string(), "Куки валидны, сессия активна".to_string(), false),
                Err(e) => {
                    let msg = e.to_string();
                    let lower = msg.to_ascii_lowercase();
                    if lower.contains("captcha") || lower.contains("challenge") {
                        ("captcha".to_string(), msg, true)
                    } else if lower.contains("snlm0e") || lower.contains("истек") || lower.contains("401") || lower.contains("403") {
                        ("expired".to_string(), msg, true)
                    } else {
                        ("error".to_string(), msg, true)
                    }
                }
            },
            Err(e) => ("expired".to_string(), e.to_string(), true),
        };

        results.push(AccountHealthStatus {
            id: acc.id,
            provider: "gemini".to_string(),
            label: acc.label,
            status,
            message,
            source: acc.source,
            has_myactivity: acc.has_myactivity,
            updated_at: Some(acc.updated_at),
            needs_reauth,
        });
    }

    for gpt in collect_provider_sync_accounts(local_cache_dir, "chatgpt") {
        let mut resolved_label = gpt.effective_label("chatgpt");
        let (status, message, needs_reauth) = match ChatGptSyncClient::new(
            &gpt.cookie_header,
            gpt.token.as_deref(),
            gpt.user_agent.as_deref(),
        ) {
            Ok(client) => match check_chatgpt_login(&client, &gpt.cookie_header).await {
                Ok(info) => {
                    if info.email.is_some() || info.name.is_some() {
                        update_provider_account_identity(
                            local_cache_dir,
                            "chatgpt",
                            &gpt.id,
                            info.email.as_deref(),
                            info.email.as_deref().or(info.name.as_deref()),
                        );
                        if let Some(em) = info.email.as_deref().or(info.name.as_deref()) {
                            resolved_label = em.to_string();
                        }
                    }
                    ("ok".to_string(), "Сессия ChatGPT активна".to_string(), false)
                }
                Err(e) => {
                    let msg = e.to_string();
                    let lower = msg.to_ascii_lowercase();
                    if lower.contains("cloudflare") || lower.contains("challenge") || lower.contains("403") {
                        ("captcha".to_string(), msg, true)
                    } else if lower.contains("401") || lower.contains("accesstoken") || lower.contains("истек") {
                        ("expired".to_string(), msg, true)
                    } else {
                        ("error".to_string(), msg, true)
                    }
                }
            },
            Err(e) => ("expired".to_string(), e.to_string(), true),
        };

        results.push(AccountHealthStatus {
            id: format!("chatgpt_{}", gpt.id),
            provider: "chatgpt".to_string(),
            label: resolved_label,
            status,
            message,
            source: gpt.source,
            has_myactivity: false,
            updated_at: Some(gpt.updated_at),
            needs_reauth,
        });
    }

    for ds in collect_provider_sync_accounts(local_cache_dir, "deepseek") {
        let mut resolved_label = ds.effective_label("deepseek");
        let (status, message, needs_reauth) = match DeepSeekSyncClient::new(
            &ds.cookie_header,
            ds.token.as_deref(),
            ds.user_agent.as_deref(),
        ) {
            Ok(client) => match client.fetch_user_info().await {
                Ok(info) => {
                    if info.email.is_some() || info.name.is_some() {
                        update_provider_account_identity(
                            local_cache_dir,
                            "deepseek",
                            &ds.id,
                            info.email.as_deref(),
                            info.email.as_deref().or(info.name.as_deref()),
                        );
                        if let Some(lbl) = info.email.as_deref().or(info.name.as_deref()) {
                            resolved_label = lbl.to_string();
                        }
                    }
                    ("ok".to_string(), "Сессия DeepSeek активна".to_string(), false)
                }
                Err(e) => {
                    let msg = e.to_string();
                    let lower = msg.to_ascii_lowercase();
                    if lower.contains("captcha") || lower.contains("challenge") || lower.contains("403") {
                        ("captcha".to_string(), msg, true)
                    } else if lower.contains("401") || lower.contains("истек") {
                        ("expired".to_string(), msg, true)
                    } else {
                        ("error".to_string(), msg, true)
                    }
                }
            },
            Err(e) => ("expired".to_string(), e.to_string(), true),
        };
        results.push(AccountHealthStatus {
            id: format!("deepseek_{}", ds.id),
            provider: "deepseek".to_string(),
            label: resolved_label,
            status,
            message,
            source: ds.source,
            has_myactivity: false,
            updated_at: Some(ds.updated_at),
            needs_reauth,
        });
    }

    for px in collect_provider_sync_accounts(local_cache_dir, "perplexity") {
        let mut resolved_label = px.effective_label("perplexity");
        let (status, message, needs_reauth) =
            match PerplexitySyncClient::new(&px.cookie_header, px.user_agent.as_deref()) {
                Ok(client) => match client.fetch_session_info().await {
                    Ok(info) => {
                        if info.email.is_some() || info.username.is_some() {
                            update_provider_account_identity(
                                local_cache_dir,
                                "perplexity",
                                &px.id,
                                info.email.as_deref(),
                                info.email.as_deref().or(info.username.as_deref()),
                            );
                            if let Some(lbl) = info.email.as_deref().or(info.username.as_deref()) {
                                resolved_label = lbl.to_string();
                            }
                        }
                        ("ok".to_string(), "Сессия Perplexity активна".to_string(), false)
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        let lower = msg.to_ascii_lowercase();
                        if lower.contains("cloudflare") || lower.contains("captcha") || lower.contains("challenge") || lower.contains("403") {
                            ("captcha".to_string(), msg, true)
                        } else if lower.contains("401") || lower.contains("истек") {
                            ("expired".to_string(), msg, true)
                        } else {
                            ("error".to_string(), msg, true)
                        }
                    }
                },
                Err(e) => ("expired".to_string(), e.to_string(), true),
            };
        results.push(AccountHealthStatus {
            id: format!("perplexity_{}", px.id),
            provider: "perplexity".to_string(),
            label: resolved_label,
            status,
            message,
            source: px.source,
            has_myactivity: false,
            updated_at: Some(px.updated_at),
            needs_reauth,
        });
    }

    for gk in collect_provider_sync_accounts(local_cache_dir, "grok") {
        let mut resolved_label = gk.effective_label("grok");
        let (status, message, needs_reauth) =
            match GrokSyncClient::new(&gk.cookie_header, gk.user_agent.as_deref()) {
                Ok(client) => match client.fetch_session_info().await {
                    Ok(info) => {
                        if info.email.is_some() || info.username.is_some() {
                            update_provider_account_identity(
                                local_cache_dir,
                                "grok",
                                &gk.id,
                                info.email.as_deref(),
                                info.email.as_deref().or(info.username.as_deref()),
                            );
                            if let Some(lbl) = info.email.as_deref().or(info.username.as_deref()) {
                                resolved_label = lbl.to_string();
                            }
                        }
                        ("ok".to_string(), "Сессия Grok активна".to_string(), false)
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        let lower = msg.to_ascii_lowercase();
                        if lower.contains("cloudflare") || lower.contains("captcha") || lower.contains("challenge") || lower.contains("403") {
                            ("captcha".to_string(), msg, true)
                        } else if lower.contains("401") || lower.contains("истек") {
                            ("expired".to_string(), msg, true)
                        } else {
                            ("error".to_string(), msg, true)
                        }
                    }
                },
                Err(e) => ("expired".to_string(), e.to_string(), true),
            };
        results.push(AccountHealthStatus {
            id: format!("grok_{}", gk.id),
            provider: "grok".to_string(),
            label: resolved_label,
            status,
            message,
            source: gk.source,
            has_myactivity: false,
            updated_at: Some(gk.updated_at),
            needs_reauth,
        });
    }

    results
}
