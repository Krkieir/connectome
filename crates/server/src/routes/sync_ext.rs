use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use connectome_core::{
    ArchiveStore, DEFAULT_EARLY_STOP_THRESHOLD, DeepSeekSyncClient, DeltaEarlyStop,
    GoogleAccountRecord, GoogleAccountsStore, GrokSyncClient,
    PerplexitySyncClient, download_deepseek_doc_attachments, download_perplexity_doc_attachments,
    is_sync_history_complete, load_deepseek_session_file, load_grok_session_file,
    load_perplexity_session_file,
    next_new_account_id_and_label, remove_deepseek_session_file, remove_grok_session_file,
    remove_perplexity_session_file,
    save_chatgpt_session_file, save_deepseek_session_file, save_grok_session_file,
    save_perplexity_session_file,
    set_sync_history_complete, update_account_label_if_default, update_chatgpt_session_identity,
    update_deepseek_session_identity, update_grok_session_identity,
    update_perplexity_session_identity, upsert_google_account_cookies,
    load_google_accounts, ProviderAccountSummary, list_provider_accounts as core_list_provider_accounts,
    remove_provider_account as core_remove_provider_account,
    rename_provider_account as core_rename_provider_account,
    set_active_provider_account as core_set_active_provider_account,
    upsert_provider_account as core_upsert_provider_account,
};
use connectome_index::{GraphConfig, IndexDb, IndexUpdateEvent, rebuild_graph_edges, sync_from_archive};
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

use crate::routes::api::{ApiResult, api_err};
use crate::routes::sync::spawn_auto_process;
use crate::state::{AppState, GeminiSyncProgress, ServerEvent};

struct ExtSyncGuard {
    state: AppState,
}

impl Drop for ExtSyncGuard {
    fn drop(&mut self) {
        self.state.sync_in_progress.store(false, Ordering::Release);
        if let Ok(rt) = self.state.runtime.try_read()
            && let Some(w) = &rt.watcher
        {
            w.set_paused(false);
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct DeepSeekAuthStatusResponse {
    pub authenticated: bool,
    pub has_bearer_token: bool,
    pub email: Option<String>,
    pub label: Option<String>,
    pub source: Option<String>,
    pub updated_at: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SetDeepSeekAuthRequest {
    #[serde(default)]
    pub cookie_header: String,
    #[serde(default)]
    pub bearer_token: Option<String>,
    #[serde(default)]
    pub user_agent: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PerplexityAuthStatusResponse {
    pub authenticated: bool,
    pub email: Option<String>,
    pub label: Option<String>,
    pub source: Option<String>,
    pub updated_at: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SetPerplexityAuthRequest {
    #[serde(default)]
    pub cookie_header: String,
    #[serde(default)]
    pub user_agent: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub struct StartProviderExtSyncRequest {
    #[serde(default)]
    pub full_resync: bool,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct CdpLoginStatus {
    pub provider: String,
    /// "idle" | "running" | "success" | "error"
    pub state: String,
    pub message: Option<String>,
    pub email: Option<String>,
    pub updated_at: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub struct StartCdpLoginRequest {
    #[serde(default)]
    pub account_id: Option<String>,
    #[serde(default)]
    pub cdp_url: Option<String>,
    #[serde(default)]
    pub timeout_sec: Option<u64>,
}

fn login_statuses() -> &'static RwLock<HashMap<String, CdpLoginStatus>> {
    static MAP: OnceLock<RwLock<HashMap<String, CdpLoginStatus>>> = OnceLock::new();
    MAP.get_or_init(|| RwLock::new(HashMap::new()))
}

// ---------- DeepSeek ----------

pub async fn get_deepseek_auth(State(state): State<AppState>) -> ApiResult<DeepSeekAuthStatusResponse> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    Ok(Json(match load_deepseek_session_file(&cache_dir) {
        Some(s) => DeepSeekAuthStatusResponse {
            authenticated: s.is_authenticated(),
            has_bearer_token: s.bearer_token.as_deref().is_some_and(|t| !t.is_empty()),
            email: s.email.clone(),
            label: Some(s.effective_label()),
            source: Some(s.source),
            updated_at: Some(s.updated_at),
        },
        None => DeepSeekAuthStatusResponse {
            authenticated: false,
            has_bearer_token: false,
            email: None,
            label: None,
            source: None,
            updated_at: None,
        },
    }))
}

pub async fn set_deepseek_auth(
    State(state): State<AppState>,
    Json(req): Json<SetDeepSeekAuthRequest>,
) -> ApiResult<DeepSeekAuthStatusResponse> {
    let cookie = req.cookie_header.trim();
    let token = req
        .bearer_token
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if cookie.is_empty() && token.is_none() {
        return Err(api_err(
            StatusCode::BAD_REQUEST,
            "Укажите Cookie или userToken (Bearer) от DeepSeek",
        ));
    }
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    save_deepseek_session_file(&cache_dir, cookie, token, req.user_agent.as_deref(), "manual")
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;

    if let Ok(client) = DeepSeekSyncClient::new(cookie, token, req.user_agent.as_deref())
        && let Ok(info) = client.fetch_user_info().await
    {
        let _ = update_deepseek_session_identity(
            &cache_dir,
            info.email.as_deref(),
            info.email.as_deref().or(info.name.as_deref()),
        );
    }
    get_deepseek_auth(State(state)).await
}

pub async fn logout_deepseek(State(state): State<AppState>) -> ApiResult<serde_json::Value> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    remove_deepseek_session_file(&cache_dir)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

pub async fn cancel_deepseek_sync(State(state): State<AppState>) -> ApiResult<serde_json::Value> {
    state.sync_cancel.store(true, Ordering::Release);
    Ok(Json(serde_json::json!({ "cancelled": true })))
}

pub async fn start_deepseek_sync(
    State(state): State<AppState>,
    payload: Option<Json<StartProviderExtSyncRequest>>,
) -> ApiResult<GeminiSyncProgress> {
    let full_resync = payload.map(|p| p.0.full_resync).unwrap_or(false);
    let (cache_dir, db, store) = begin_sync_with_store(&state).await?;
    let Some(session) = load_deepseek_session_file(&cache_dir) else {
        release_sync(&state).await;
        return Err(api_err(
            StatusCode::UNAUTHORIZED,
            "Сессия DeepSeek не настроена. Войдите через браузер/CDP или вставьте Cookie/Token.",
        ));
    };

    let initial = GeminiSyncProgress {
        phase: "listing".to_string(),
        chat_title: Some("Загрузка списка чатов DeepSeek...".to_string()),
        provider: Some("deepseek".to_string()),
        ..Default::default()
    };
    *state.last_sync_progress.write().await = Some(initial.clone());
    let _ = state.events_tx.send(ServerEvent::SyncProgress(initial.clone()));

    let state_bg = state.clone();
    tokio::spawn(async move {
        let _guard = ExtSyncGuard { state: state_bg.clone() };
        let res = run_deepseek_sync_task(&state_bg, &cache_dir, db, store, session.cookie_header, session.bearer_token, session.user_agent, full_resync).await;
        if let Err(e) = res {
            let prog = GeminiSyncProgress {
                phase: "error".to_string(),
                errors: 1,
                provider: Some("deepseek".to_string()),
                last_error: Some(e),
                ..Default::default()
            };
            *state_bg.last_sync_progress.write().await = Some(prog.clone());
            let _ = state_bg.events_tx.send(ServerEvent::SyncProgress(prog));
        }
    });

    Ok(Json(initial))
}

pub async fn run_deepseek_sync_task(
    state: &AppState,
    cache_dir: &std::path::Path,
    db: Arc<IndexDb>,
    store: ArchiveStore,
    cookie_header: String,
    bearer_token: Option<String>,
    user_agent: Option<String>,
    full_resync: bool,
) -> Result<(), String> {
    let client = DeepSeekSyncClient::new(&cookie_header, bearer_token.as_deref(), user_agent.as_deref())
        .map_err(|e| e.to_string())?;
    let mut account_label = load_deepseek_session_file(cache_dir)
        .map(|s| s.effective_label())
        .unwrap_or_else(|| "DeepSeek".to_string());
    if let Ok(info) = client.fetch_user_info().await {
        if let Some(lbl) = info.email.as_deref().or(info.name.as_deref()) {
            let _ = update_deepseek_session_identity(cache_dir, info.email.as_deref(), Some(lbl));
            account_label = lbl.to_string();
        }
    }

    let existing_markers = if full_resync {
        std::collections::HashMap::new()
    } else {
        db.get_chat_sync_markers().unwrap_or_default()
    };
    let history_source = format!("deepseek:{account_label}");
    let early_stop_allowed =
        !full_resync && is_sync_history_complete(cache_dir, store.root(), &history_source);
    let mut early = DeltaEarlyStop::new(DEFAULT_EARLY_STOP_THRESHOLD);
    let summaries = client
        .list_sessions_with_early_stop(|page| {
            if !early_stop_allowed {
                return false;
            }
            let mut stop = false;
            for item in page {
                let chat_id = format!("deepseek_{}", item.external_id);
                let marker = existing_markers.get(&chat_id);
                let is_known = marker.is_some();
                let is_changed = marker.is_some_and(|m| {
                    item.updated_at.is_some_and(|u| {
                        chrono::DateTime::parse_from_rfc3339(&m.updated_at)
                            .ok()
                            .is_none_or(|loc| loc.with_timezone(&chrono::Utc) < u)
                    })
                });
                if early.observe(is_known, is_changed) {
                    stop = true;
                    break;
                }
            }
            stop
        })
        .await
        .map_err(|e| e.to_string())?;

    set_sync_history_complete(cache_dir, store.root(), &history_source, false);

    let total = summaries.len();
    let mut imported = 0usize;
    let mut updated = 0usize;
    let mut skipped = 0usize;
    let mut errors = 0usize;
    let mut media_downloaded = 0usize;
    let mut last_error: Option<String> = None;
    let mut changed_ids = Vec::new();

    // Fast O(1) filter against SQLite sync markers before spawning network fetches.
    let mut to_fetch = Vec::new();
    for item in &summaries {
        let chat_id = format!("deepseek_{}", item.external_id);
        if !full_resync
            && let Some(marker) = existing_markers.get(&chat_id)
            && item.updated_at.is_some_and(|u| {
                chrono::DateTime::parse_from_rfc3339(&marker.updated_at)
                    .ok()
                    .is_some_and(|loc| loc.with_timezone(&chrono::Utc) >= u)
            })
        {
            skipped += 1;
            continue;
        }
        to_fetch.push(item.clone());
    }

    const DS_CONCURRENCY: usize = 4;
    let mut processed = skipped;
    let mut fatal_abort = false;
    let mut iter = to_fetch.into_iter();
    let mut join_set = tokio::task::JoinSet::new();

    let spawn_ds = |set: &mut tokio::task::JoinSet<_>, item: connectome_core::DeepSeekChatSummary| {
        let client_c = client.clone();
        let store_c = store.clone();
        let label_c = account_label.clone();
        set.spawn(async move {
            let chat_id = format!("deepseek_{}", item.external_id);
            let existing = store_c.read_chat(&chat_id).ok().flatten();
            if !full_resync
                && let Some(ref ex) = existing
                && item.updated_at.is_some_and(|u| ex.updated_at >= u)
            {
                return Ok::<(String, String, bool, bool, usize), (String, String, bool)>((
                    chat_id,
                    item.title,
                    false,
                    true,
                    0,
                ));
            }
            let mut doc = client_c.fetch_chat(&item.external_id).await.map_err(|e| {
                let msg = e.to_string();
                let fatal = msg.contains("HTTP 401")
                    || msg.contains("HTTP 403")
                    || msg.to_ascii_lowercase().contains("captcha");
                (item.title.clone(), msg, fatal)
            })?;
            doc.metadata["account_id"] = serde_json::json!("deepseek_default");
            doc.metadata["account_label"] = serde_json::json!(&label_c);
            let dl_count =
                download_deepseek_doc_attachments(&store_c, &client_c, &mut doc, existing.as_ref())
                    .await;
            let _ = doc.refresh_content_hash();
            if let Some(ref ex) = existing
                && ex.content_hash == doc.content_hash
            {
                return Ok((chat_id, item.title, false, true, dl_count));
            }
            store_c
                .write_chat(&doc)
                .map_err(|e| (item.title.clone(), e.to_string(), false))?;
            Ok((doc.id, item.title, true, existing.is_some(), dl_count))
        });
    };

    for _ in 0..DS_CONCURRENCY {
        if state.sync_cancel.load(Ordering::Relaxed) {
            break;
        }
        let Some(item) = iter.next() else { break };
        spawn_ds(&mut join_set, item);
    }

    while let Some(res) = join_set.join_next().await {
        processed += 1;
        let mut last_title = None;
        match res {
            Ok(Ok((doc_id, title, wrote, existed, dl_count))) => {
                media_downloaded += dl_count;
                last_title = Some(title);
                if wrote {
                    if existed {
                        updated += 1;
                    } else {
                        imported += 1;
                    }
                    changed_ids.push(doc_id);
                } else {
                    skipped += 1;
                }
            }
            Ok(Err((title, msg, fatal))) => {
                errors += 1;
                last_title = Some(title);
                last_error = Some(msg);
                if fatal {
                    fatal_abort = true;
                }
            }
            Err(je) => {
                errors += 1;
                last_error = Some(je.to_string());
            }
        }
        let prog = GeminiSyncProgress {
            phase: "syncing".to_string(),
            current: processed.min(total),
            total,
            imported,
            updated,
            skipped,
            errors,
            media_downloaded,
            chat_title: last_title,
            last_error: last_error.clone(),
            provider: Some("deepseek".to_string()),
            ..Default::default()
        };
        *state.last_sync_progress.write().await = Some(prog.clone());
        let _ = state.events_tx.send(ServerEvent::SyncProgress(prog));
        if fatal_abort || state.sync_cancel.load(Ordering::Relaxed) {
            join_set.abort_all();
            break;
        }
        if let Some(item) = iter.next() {
            spawn_ds(&mut join_set, item);
        }
    }

    if errors == 0 && !state.sync_cancel.load(Ordering::Relaxed) {
        set_sync_history_complete(cache_dir, store.root(), &history_source, true);
    }

    finish_provider_sync(state, db, store, "deepseek", total, imported, updated, skipped, errors, media_downloaded, last_error, changed_ids).await
}

// ---------- Perplexity ----------

pub async fn get_perplexity_auth(State(state): State<AppState>) -> ApiResult<PerplexityAuthStatusResponse> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    Ok(Json(match load_perplexity_session_file(&cache_dir) {
        Some(s) => PerplexityAuthStatusResponse {
            authenticated: !s.cookie_header.is_empty(),
            email: s.email.clone(),
            label: Some(s.effective_label()),
            source: Some(s.source),
            updated_at: Some(s.updated_at),
        },
        None => PerplexityAuthStatusResponse {
            authenticated: false,
            email: None,
            label: None,
            source: None,
            updated_at: None,
        },
    }))
}

pub async fn set_perplexity_auth(
    State(state): State<AppState>,
    Json(req): Json<SetPerplexityAuthRequest>,
) -> ApiResult<PerplexityAuthStatusResponse> {
    let cookie = req.cookie_header.trim();
    if cookie.is_empty() {
        return Err(api_err(
            StatusCode::BAD_REQUEST,
            "Укажите Cookie от Perplexity",
        ));
    }
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    save_perplexity_session_file(&cache_dir, cookie, req.user_agent.as_deref(), "manual")
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;

    if let Ok(client) = PerplexitySyncClient::new(cookie, req.user_agent.as_deref())
        && let Ok(info) = client.fetch_session_info().await
    {
        let _ = update_perplexity_session_identity(
            &cache_dir,
            info.email.as_deref(),
            info.email.as_deref().or(info.username.as_deref()),
        );
    }
    get_perplexity_auth(State(state)).await
}

pub async fn logout_perplexity(State(state): State<AppState>) -> ApiResult<serde_json::Value> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    remove_perplexity_session_file(&cache_dir)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

pub async fn cancel_perplexity_sync(State(state): State<AppState>) -> ApiResult<serde_json::Value> {
    state.sync_cancel.store(true, Ordering::Release);
    Ok(Json(serde_json::json!({ "cancelled": true })))
}

pub async fn start_perplexity_sync(
    State(state): State<AppState>,
    payload: Option<Json<StartProviderExtSyncRequest>>,
) -> ApiResult<GeminiSyncProgress> {
    let full_resync = payload.map(|p| p.0.full_resync).unwrap_or(false);
    let (cache_dir, db, store) = begin_sync_with_store(&state).await?;
    let Some(session) = load_perplexity_session_file(&cache_dir) else {
        release_sync(&state).await;
        return Err(api_err(
            StatusCode::UNAUTHORIZED,
            "Сессия Perplexity не настроена. Войдите через браузер/CDP, вставьте Cookie или импортируйте JSON.",
        ));
    };

    let initial = GeminiSyncProgress {
        phase: "listing".to_string(),
        chat_title: Some("Загрузка списка тредов Perplexity...".to_string()),
        provider: Some("perplexity".to_string()),
        ..Default::default()
    };
    *state.last_sync_progress.write().await = Some(initial.clone());
    let _ = state.events_tx.send(ServerEvent::SyncProgress(initial.clone()));

    let state_bg = state.clone();
    tokio::spawn(async move {
        let _guard = ExtSyncGuard { state: state_bg.clone() };
        let res = run_perplexity_sync_task(&state_bg, &cache_dir, db, store, session.cookie_header, session.user_agent, full_resync).await;
        if let Err(e) = res {
            let prog = GeminiSyncProgress {
                phase: "error".to_string(),
                errors: 1,
                provider: Some("perplexity".to_string()),
                last_error: Some(e),
                ..Default::default()
            };
            *state_bg.last_sync_progress.write().await = Some(prog.clone());
            let _ = state_bg.events_tx.send(ServerEvent::SyncProgress(prog));
        }
    });

    Ok(Json(initial))
}

pub async fn run_perplexity_sync_task(
    state: &AppState,
    cache_dir: &std::path::Path,
    db: Arc<IndexDb>,
    store: ArchiveStore,
    cookie_header: String,
    user_agent: Option<String>,
    full_resync: bool,
) -> Result<(), String> {
    let client = PerplexitySyncClient::new(&cookie_header, user_agent.as_deref())
        .map_err(|e| e.to_string())?;
    let mut account_label = load_perplexity_session_file(cache_dir)
        .map(|s| s.effective_label())
        .unwrap_or_else(|| "Perplexity".to_string());
    if let Ok(info) = client.fetch_session_info().await {
        if let Some(lbl) = info.email.as_deref().or(info.username.as_deref()) {
            let _ = update_perplexity_session_identity(cache_dir, info.email.as_deref(), Some(lbl));
            account_label = lbl.to_string();
        }
    }

    let existing_markers = if full_resync {
        std::collections::HashMap::new()
    } else {
        db.get_chat_sync_markers().unwrap_or_default()
    };
    let history_source = format!("perplexity:{account_label}");
    let early_stop_allowed =
        !full_resync && is_sync_history_complete(cache_dir, store.root(), &history_source);
    let mut early = DeltaEarlyStop::new(DEFAULT_EARLY_STOP_THRESHOLD);
    let summaries = client
        .list_threads_with_early_stop(|page| {
            if !early_stop_allowed {
                return false;
            }
            let mut stop = false;
            for item in page {
                let chat_id = format!("perplexity_{}", item.slug);
                let marker = existing_markers.get(&chat_id);
                let is_known = marker.is_some();
                let is_changed = marker.is_some_and(|m| {
                    item.updated_at.is_some_and(|u| {
                        chrono::DateTime::parse_from_rfc3339(&m.updated_at)
                            .ok()
                            .is_none_or(|loc| loc.with_timezone(&chrono::Utc) < u)
                    })
                });
                if early.observe(is_known, is_changed) {
                    stop = true;
                    break;
                }
            }
            stop
        })
        .await
        .map_err(|e| e.to_string())?;

    set_sync_history_complete(cache_dir, store.root(), &history_source, false);

    let total = summaries.len();
    let mut imported = 0usize;
    let mut updated = 0usize;
    let mut skipped = 0usize;
    let mut errors = 0usize;
    let mut media_downloaded = 0usize;
    let mut last_error: Option<String> = None;
    let mut changed_ids = Vec::new();

    // Fast O(1) filter against SQLite sync markers before spawning network fetches.
    let mut to_fetch = Vec::new();
    for item in &summaries {
        let chat_id = format!("perplexity_{}", item.slug);
        if !full_resync
            && let Some(marker) = existing_markers.get(&chat_id)
            && item.updated_at.is_some_and(|u| {
                chrono::DateTime::parse_from_rfc3339(&marker.updated_at)
                    .ok()
                    .is_some_and(|loc| loc.with_timezone(&chrono::Utc) >= u)
            })
        {
            skipped += 1;
            continue;
        }
        to_fetch.push(item.clone());
    }

    const PX_CONCURRENCY: usize = 4;
    let mut processed = skipped;
    let mut fatal_abort = false;
    let mut iter = to_fetch.into_iter();
    let mut join_set = tokio::task::JoinSet::new();

    let spawn_px = |set: &mut tokio::task::JoinSet<_>, item: connectome_core::PerplexityThreadSummary| {
        let client_c = client.clone();
        let store_c = store.clone();
        let label_c = account_label.clone();
        set.spawn(async move {
            let chat_id = format!("perplexity_{}", item.slug);
            let existing = store_c.read_chat(&chat_id).ok().flatten();
            if !full_resync
                && let Some(ref ex) = existing
                && item.updated_at.is_some_and(|u| ex.updated_at >= u)
            {
                return Ok::<(String, String, bool, bool, usize), (String, String, bool)>((
                    chat_id,
                    item.title,
                    false,
                    true,
                    0,
                ));
            }
            let mut doc = client_c.fetch_thread(&item.slug).await.map_err(|e| {
                let msg = e.to_string();
                let lower = msg.to_ascii_lowercase();
                let fatal = msg.contains("HTTP 401")
                    || msg.contains("HTTP 403")
                    || lower.contains("cloudflare")
                    || lower.contains("captcha");
                (item.title.clone(), msg, fatal)
            })?;
            doc.metadata["account_id"] = serde_json::json!("perplexity_default");
            doc.metadata["account_label"] = serde_json::json!(&label_c);
            let dl_count = download_perplexity_doc_attachments(
                &store_c,
                &client_c,
                &mut doc,
                existing.as_ref(),
            )
            .await;
            let _ = doc.refresh_content_hash();
            if let Some(ref ex) = existing
                && ex.content_hash == doc.content_hash
            {
                return Ok((chat_id, item.title, false, true, dl_count));
            }
            store_c
                .write_chat(&doc)
                .map_err(|e| (item.title.clone(), e.to_string(), false))?;
            Ok((doc.id, item.title, true, existing.is_some(), dl_count))
        });
    };

    for _ in 0..PX_CONCURRENCY {
        if state.sync_cancel.load(Ordering::Relaxed) {
            break;
        }
        let Some(item) = iter.next() else { break };
        spawn_px(&mut join_set, item);
    }

    while let Some(res) = join_set.join_next().await {
        processed += 1;
        let mut last_title = None;
        match res {
            Ok(Ok((doc_id, title, wrote, existed, dl_count))) => {
                media_downloaded += dl_count;
                last_title = Some(title);
                if wrote {
                    if existed {
                        updated += 1;
                    } else {
                        imported += 1;
                    }
                    changed_ids.push(doc_id);
                } else {
                    skipped += 1;
                }
            }
            Ok(Err((title, msg, fatal))) => {
                errors += 1;
                last_title = Some(title);
                last_error = Some(msg);
                if fatal {
                    fatal_abort = true;
                }
            }
            Err(je) => {
                errors += 1;
                last_error = Some(je.to_string());
            }
        }
        let prog = GeminiSyncProgress {
            phase: "syncing".to_string(),
            current: processed.min(total),
            total,
            imported,
            updated,
            skipped,
            errors,
            media_downloaded,
            chat_title: last_title,
            last_error: last_error.clone(),
            provider: Some("perplexity".to_string()),
            ..Default::default()
        };
        *state.last_sync_progress.write().await = Some(prog.clone());
        let _ = state.events_tx.send(ServerEvent::SyncProgress(prog));
        if fatal_abort || state.sync_cancel.load(Ordering::Relaxed) {
            join_set.abort_all();
            break;
        }
        if let Some(item) = iter.next() {
            spawn_px(&mut join_set, item);
        }
    }

    if errors == 0 && !state.sync_cancel.load(Ordering::Relaxed) {
        set_sync_history_complete(cache_dir, store.root(), &history_source, true);
    }

    finish_provider_sync(state, db, store, "perplexity", total, imported, updated, skipped, errors, media_downloaded, last_error, changed_ids).await
}

// ---------- Grok ----------

pub async fn get_grok_auth(State(state): State<AppState>) -> ApiResult<PerplexityAuthStatusResponse> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    Ok(Json(match load_grok_session_file(&cache_dir) {
        Some(s) => PerplexityAuthStatusResponse {
            authenticated: !s.cookie_header.is_empty(),
            email: s.email.clone(),
            label: Some(s.effective_label()),
            source: Some(s.source),
            updated_at: Some(s.updated_at),
        },
        None => PerplexityAuthStatusResponse {
            authenticated: false,
            email: None,
            label: None,
            source: None,
            updated_at: None,
        },
    }))
}

pub async fn set_grok_auth(
    State(state): State<AppState>,
    Json(req): Json<SetPerplexityAuthRequest>,
) -> ApiResult<PerplexityAuthStatusResponse> {
    let cookie = req.cookie_header.trim();
    if cookie.is_empty() {
        return Err(api_err(StatusCode::BAD_REQUEST, "Укажите Cookie от Grok"));
    }
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    save_grok_session_file(&cache_dir, cookie, req.user_agent.as_deref(), "manual")
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;

    if let Ok(client) = GrokSyncClient::new(cookie, req.user_agent.as_deref())
        && let Ok(info) = client.fetch_session_info().await
    {
        let _ = update_grok_session_identity(
            &cache_dir,
            info.email.as_deref(),
            info.email.as_deref().or(info.username.as_deref()),
        );
    }
    get_grok_auth(State(state)).await
}

pub async fn logout_grok(State(state): State<AppState>) -> ApiResult<serde_json::Value> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    remove_grok_session_file(&cache_dir)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

pub async fn cancel_grok_sync(State(state): State<AppState>) -> ApiResult<serde_json::Value> {
    state.sync_cancel.store(true, Ordering::Release);
    Ok(Json(serde_json::json!({ "cancelled": true })))
}

pub async fn start_grok_sync(
    State(state): State<AppState>,
    payload: Option<Json<StartProviderExtSyncRequest>>,
) -> ApiResult<GeminiSyncProgress> {
    let full_resync = payload.map(|p| p.0.full_resync).unwrap_or(false);
    let (cache_dir, db, store) = begin_sync_with_store(&state).await?;
    let Some(session) = load_grok_session_file(&cache_dir) else {
        release_sync(&state).await;
        return Err(api_err(
            StatusCode::UNAUTHORIZED,
            "Сессия Grok не настроена. Войдите через браузер/CDP, вставьте Cookie или импортируйте ZIP/JSON.",
        ));
    };

    let initial = GeminiSyncProgress {
        phase: "listing".to_string(),
        chat_title: Some("Загрузка списка чатов Grok...".to_string()),
        provider: Some("grok".to_string()),
        ..Default::default()
    };
    *state.last_sync_progress.write().await = Some(initial.clone());
    let _ = state.events_tx.send(ServerEvent::SyncProgress(initial.clone()));

    let state_bg = state.clone();
    tokio::spawn(async move {
        let _guard = ExtSyncGuard { state: state_bg.clone() };
        let res = run_grok_sync_task(&state_bg, &cache_dir, db, store, session.cookie_header, session.user_agent, full_resync).await;
        if let Err(e) = res {
            let prog = GeminiSyncProgress {
                phase: "error".to_string(),
                errors: 1,
                provider: Some("grok".to_string()),
                last_error: Some(e),
                ..Default::default()
            };
            *state_bg.last_sync_progress.write().await = Some(prog.clone());
            let _ = state_bg.events_tx.send(ServerEvent::SyncProgress(prog));
        }
    });

    Ok(Json(initial))
}

pub async fn run_grok_sync_task(
    state: &AppState,
    cache_dir: &std::path::Path,
    db: Arc<IndexDb>,
    store: ArchiveStore,
    cookie_header: String,
    user_agent: Option<String>,
    full_resync: bool,
) -> Result<(), String> {
    let client = GrokSyncClient::new(&cookie_header, user_agent.as_deref())
        .map_err(|e| e.to_string())?;
    let mut account_label = load_grok_session_file(cache_dir)
        .map(|s| s.effective_label())
        .unwrap_or_else(|| "Grok".to_string());
    if let Ok(info) = client.fetch_session_info().await
        && let Some(lbl) = info.email.as_deref().or(info.username.as_deref())
    {
        let _ = update_grok_session_identity(cache_dir, info.email.as_deref(), Some(lbl));
        account_label = lbl.to_string();
    }

    let existing_markers = if full_resync {
        std::collections::HashMap::new()
    } else {
        db.get_chat_sync_markers().unwrap_or_default()
    };
    let history_source = format!("grok:{account_label}");
    let early_stop_allowed =
        !full_resync && is_sync_history_complete(cache_dir, store.root(), &history_source);
    let mut early = DeltaEarlyStop::new(DEFAULT_EARLY_STOP_THRESHOLD);
    let summaries = client
        .list_conversations_with_early_stop(|page| {
            if !early_stop_allowed {
                return false;
            }
            let mut stop = false;
            for item in page {
                let chat_id = format!("grok_{}", item.external_id);
                let marker = existing_markers.get(&chat_id);
                let is_known = marker.is_some();
                let is_changed = marker.is_some_and(|m| {
                    item.updated_at.is_some_and(|u| {
                        chrono::DateTime::parse_from_rfc3339(&m.updated_at)
                            .map(|ex| u > ex.with_timezone(&chrono::Utc))
                            .unwrap_or(true)
                    })
                });
                if early.observe(is_known, is_changed) {
                    stop = true;
                    break;
                }
            }
            stop
        })
        .await
        .map_err(|e| e.to_string())?;

    set_sync_history_complete(cache_dir, store.root(), &history_source, false);
    let total = summaries.len();
    let mut imported = 0usize;
    let mut updated = 0usize;
    let mut skipped = 0usize;
    let mut errors = 0usize;
    let mut last_error: Option<String> = None;
    let mut changed_ids = Vec::new();

    for (idx, item) in summaries.into_iter().enumerate() {
        if state.sync_cancel.load(Ordering::Relaxed) {
            break;
        }
        let chat_id = format!("grok_{}", item.external_id);
        let existing = store.read_chat(&chat_id).ok().flatten();
        if !full_resync
            && let Some(ref ex) = existing
            && item.updated_at.is_some_and(|u| ex.updated_at >= u)
        {
            skipped += 1;
            continue;
        }
        match client.fetch_conversation(&item).await {
            Ok(doc) => {
                if let Some(ref ex) = existing
                    && ex.content_hash == doc.content_hash
                {
                    skipped += 1;
                } else {
                    match store.write_chat(&doc) {
                        Ok(()) => {
                            if existing.is_some() {
                                updated += 1;
                            } else {
                                imported += 1;
                            }
                            changed_ids.push(doc.id);
                        }
                        Err(e) => {
                            errors += 1;
                            last_error = Some(e.to_string());
                        }
                    }
                }
            }
            Err(e) => {
                errors += 1;
                last_error = Some(e.to_string());
            }
        }
        let prog = GeminiSyncProgress {
            phase: "syncing".to_string(),
            current: (idx + 1).min(total),
            total,
            imported,
            updated,
            skipped,
            errors,
            chat_title: Some(item.title),
            last_error: last_error.clone(),
            provider: Some("grok".to_string()),
            ..Default::default()
        };
        *state.last_sync_progress.write().await = Some(prog.clone());
        let _ = state.events_tx.send(ServerEvent::SyncProgress(prog));
    }

    if errors == 0 && !state.sync_cancel.load(Ordering::Relaxed) {
        set_sync_history_complete(cache_dir, store.root(), &history_source, true);
    }

    finish_provider_sync(state, db, store, "grok", total, imported, updated, skipped, errors, 0, last_error, changed_ids).await
}

// ---------- Server-side CDP browser login helper ----------

fn resolve_cdp_helper_script() -> Option<PathBuf> {
    let candidates = [
        std::env::var("CONNECTOME_CDP_HELPER").ok().map(PathBuf::from),
        Some(PathBuf::from("extractors/bulk-cdp/dist/index.js")),
        std::env::current_exe().ok().and_then(|p| {
            p.parent()
                .and_then(|d| d.parent())
                .and_then(|d| d.parent())
                .map(|root| root.join("extractors/bulk-cdp/dist/index.js"))
        }),
    ];
    candidates.into_iter().flatten().find(|p| p.exists())
}

#[derive(Debug, Deserialize)]
struct CdpLoginOutput {
    cookie_header: String,
    #[serde(default)]
    bearer_token: Option<String>,
    #[serde(default)]
    access_token: Option<String>,
    #[serde(default)]
    user_agent: Option<String>,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    label: Option<String>,
}

pub async fn get_provider_cdp_login_status(
    Path(provider): Path<String>,
) -> ApiResult<CdpLoginStatus> {
    let key = provider.to_ascii_lowercase();
    let map = login_statuses().read().await;
    Ok(Json(map.get(&key).cloned().unwrap_or(CdpLoginStatus {
        provider: key,
        state: "idle".to_string(),
        ..Default::default()
    })))
}

pub async fn start_provider_cdp_login(
    Path(provider): Path<String>,
    State(state): State<AppState>,
    payload: Option<Json<StartCdpLoginRequest>>,
) -> ApiResult<CdpLoginStatus> {
    let prov = provider.to_ascii_lowercase();
    if !matches!(prov.as_str(), "gemini" | "chatgpt" | "deepseek" | "perplexity" | "grok") {
        return Err(api_err(
            StatusCode::BAD_REQUEST,
            format!("Браузерный вход (CDP) не поддерживается для '{prov}'"),
        ));
    }

    let Some(script) = resolve_cdp_helper_script() else {
        return Err(api_err(
            StatusCode::PRECONDITION_FAILED,
            "CDP-хелпер (extractors/bulk-cdp/dist/index.js) не найден. Выполните сборку bulk-cdp или вставьте Cookie/Token вручную.",
        ));
    };

    let req = payload.map(|p| p.0).unwrap_or_default();
    let cdp_url = req
        .cdp_url
        .or_else(|| std::env::var("CONNECTOME_CDP_URL").ok())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "http://127.0.0.1:9222".to_string());
    let timeout_sec = req.timeout_sec.unwrap_or(180).clamp(15, 600);
    let account_id = req.account_id;

    {
        let mut map = login_statuses().write().await;
        if map.get(&prov).is_some_and(|s| s.state == "running") {
            return Ok(Json(map[&prov].clone()));
        }
        let running = CdpLoginStatus {
            provider: prov.clone(),
            state: "running".to_string(),
            message: Some("Ожидание входа в окне Chrome (CDP)...".to_string()),
            email: None,
            updated_at: Some(chrono::Utc::now().to_rfc3339()),
        };
        map.insert(prov.clone(), running);
    }

    let status_resp = login_statuses().read().await.get(&prov).cloned().unwrap_or_default();
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let prov_bg = prov.clone();

    tokio::spawn(async move {
        let mut cmd = tokio::process::Command::new("node");
        cmd.arg(&script)
            .arg("--login")
            .arg("--provider")
            .arg(&prov_bg)
            .arg("--cdp-url")
            .arg(&cdp_url)
            .arg("--timeout-sec")
            .arg(timeout_sec.to_string())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());

        let outcome = tokio::time::timeout(
            Duration::from_secs(timeout_sec + 30),
            cmd.output(),
        )
        .await;

        let next_status = match outcome {
            Ok(Ok(out)) if out.status.success() => {
                match serde_json::from_slice::<CdpLoginOutput>(&out.stdout) {
                    Ok(res) => match persist_cdp_login_result(&cache_dir, &prov_bg, account_id.as_deref(), &res) {
                        Ok(lbl) => CdpLoginStatus {
                            provider: prov_bg.clone(),
                            state: "success".to_string(),
                            message: Some(format!("Сессия сохранена ({lbl})")),
                            email: res.email.or(res.label),
                            updated_at: Some(chrono::Utc::now().to_rfc3339()),
                        },
                        Err(e) => CdpLoginStatus {
                            provider: prov_bg.clone(),
                            state: "error".to_string(),
                            message: Some(e),
                            email: None,
                            updated_at: Some(chrono::Utc::now().to_rfc3339()),
                        },
                    },
                    Err(e) => CdpLoginStatus {
                        provider: prov_bg.clone(),
                        state: "error".to_string(),
                        message: Some(format!("Некорректный ответ CDP-хелпера: {e}")),
                        email: None,
                        updated_at: Some(chrono::Utc::now().to_rfc3339()),
                    },
                }
            }
            Ok(Ok(out)) => {
                let err_txt = String::from_utf8_lossy(&out.stderr).trim().to_string();
                let msg = if err_txt.is_empty() {
                    format!("CDP-хелпер завершился с кодом {:?}", out.status.code())
                } else {
                    err_txt.chars().take(400).collect()
                };
                CdpLoginStatus {
                    provider: prov_bg.clone(),
                    state: "error".to_string(),
                    message: Some(msg),
                    email: None,
                    updated_at: Some(chrono::Utc::now().to_rfc3339()),
                }
            }
            Ok(Err(e)) => CdpLoginStatus {
                provider: prov_bg.clone(),
                state: "error".to_string(),
                message: Some(format!(
                    "Не удалось запустить Node.js для CDP-логина ({e}). Используйте ручной ввод Cookie/Token или CONNECTOME_CDP_URL."
                )),
                email: None,
                updated_at: Some(chrono::Utc::now().to_rfc3339()),
            },
            Err(_) => CdpLoginStatus {
                provider: prov_bg.clone(),
                state: "error".to_string(),
                message: Some("Истёк таймаут ожидания входа в окне Chrome.".to_string()),
                email: None,
                updated_at: Some(chrono::Utc::now().to_rfc3339()),
            },
        };

        login_statuses().write().await.insert(prov_bg, next_status);
    });

    Ok(Json(status_resp))
}

pub async fn start_gemini_cdp_login(
    state: State<AppState>,
    payload: Option<Json<StartCdpLoginRequest>>,
) -> ApiResult<CdpLoginStatus> {
    start_provider_cdp_login(Path("gemini".to_string()), state, payload).await
}
pub async fn start_chatgpt_cdp_login(
    state: State<AppState>,
    payload: Option<Json<StartCdpLoginRequest>>,
) -> ApiResult<CdpLoginStatus> {
    start_provider_cdp_login(Path("chatgpt".to_string()), state, payload).await
}
pub async fn start_deepseek_cdp_login(
    state: State<AppState>,
    payload: Option<Json<StartCdpLoginRequest>>,
) -> ApiResult<CdpLoginStatus> {
    start_provider_cdp_login(Path("deepseek".to_string()), state, payload).await
}
pub async fn start_perplexity_cdp_login(
    state: State<AppState>,
    payload: Option<Json<StartCdpLoginRequest>>,
) -> ApiResult<CdpLoginStatus> {
    start_provider_cdp_login(Path("perplexity".to_string()), state, payload).await
}
pub async fn start_grok_cdp_login(
    state: State<AppState>,
    payload: Option<Json<StartCdpLoginRequest>>,
) -> ApiResult<CdpLoginStatus> {
    start_provider_cdp_login(Path("grok".to_string()), state, payload).await
}

/// Picks the account a browser login is saved to. The requested account is reused unless the
/// browser turned out to be signed in as someone else; without a request the account is matched
/// by email. Anything else becomes a new account, so another account's cookies are never lost.
fn resolve_gemini_login_target(
    store: &GoogleAccountsStore,
    account_id: Option<&str>,
    email: Option<&str>,
) -> String {
    let email = email.map(str::trim).filter(|s| !s.is_empty());
    let known_email = |a: &GoogleAccountRecord| {
        a.email
            .clone()
            .or_else(|| a.label.contains('@').then(|| a.label.clone()))
    };
    let matches = |a: &GoogleAccountRecord| {
        known_email(a)
            .zip(email)
            .map(|(known, new)| known.trim().eq_ignore_ascii_case(new))
    };
    let requested = account_id
        .map(str::trim)
        .filter(|id| !id.is_empty() && *id != "new")
        .and_then(|id| store.accounts.iter().find(|a| a.id == id))
        .filter(|a| matches(a) != Some(false));
    requested
        .or_else(|| store.accounts.iter().find(|a| matches(a) == Some(true)))
        .map(|a| a.id.clone())
        .unwrap_or_else(|| next_new_account_id_and_label(store).0)
}

fn persist_cdp_login_result(
    cache_dir: &std::path::Path,
    provider: &str,
    account_id: Option<&str>,
    res: &CdpLoginOutput,
) -> Result<String, String> {
    let lbl = res
        .email
        .as_deref()
        .or(res.label.as_deref())
        .unwrap_or(provider);
    match provider {
        "gemini" => {
            let store = load_google_accounts(cache_dir);
            let acc_id = resolve_gemini_login_target(&store, account_id, res.email.as_deref());
            upsert_google_account_cookies(
                cache_dir,
                &acc_id,
                res.email.as_deref().or(res.label.as_deref()),
                &res.cookie_header,
                "cdp",
                true,
            )?;
            if let Some(email) = res.email.as_deref() {
                let _ = update_account_label_if_default(cache_dir, &acc_id, email);
            }
            Ok(lbl.to_string())
        }
        "chatgpt" => {
            save_chatgpt_session_file(
                cache_dir,
                &res.cookie_header,
                res.access_token.as_deref(),
                res.user_agent.as_deref(),
                "cdp",
            )?;
            let _ = update_chatgpt_session_identity(
                cache_dir,
                res.email.as_deref(),
                res.label.as_deref(),
            );
            Ok(lbl.to_string())
        }
        "deepseek" => {
            save_deepseek_session_file(
                cache_dir,
                &res.cookie_header,
                res.bearer_token.as_deref(),
                res.user_agent.as_deref(),
                "cdp",
            )?;
            let _ = update_deepseek_session_identity(
                cache_dir,
                res.email.as_deref(),
                res.label.as_deref(),
            );
            Ok(lbl.to_string())
        }
        "perplexity" => {
            save_perplexity_session_file(
                cache_dir,
                &res.cookie_header,
                res.user_agent.as_deref(),
                "cdp",
            )?;
            let _ = update_perplexity_session_identity(
                cache_dir,
                res.email.as_deref(),
                res.label.as_deref(),
            );
            Ok(lbl.to_string())
        }
        "grok" => {
            save_grok_session_file(
                cache_dir,
                &res.cookie_header,
                res.user_agent.as_deref(),
                "cdp",
            )?;
            let _ = update_grok_session_identity(
                cache_dir,
                res.email.as_deref(),
                res.label.as_deref(),
            );
            Ok(lbl.to_string())
        }
        other => Err(format!("Unsupported provider: {other}")),
    }
}

async fn begin_sync_with_store(
    state: &AppState,
) -> Result<(PathBuf, Arc<IndexDb>, ArchiveStore), (StatusCode, Json<crate::routes::api::ApiErrorBody>)> {
    if state.sync_in_progress.swap(true, Ordering::AcqRel) {
        return Err(api_err(
            StatusCode::CONFLICT,
            "Синхронизация уже выполняется",
        ));
    }
    state.sync_cancel.store(false, Ordering::Release);
    let rt = state.runtime.read().await;
    if let Some(w) = &rt.watcher {
        w.set_paused(true);
    }
    let Some(store) = rt.store.clone() else {
        if let Some(w) = &rt.watcher {
            w.set_paused(false);
        }
        state.sync_in_progress.store(false, Ordering::Release);
        return Err(api_err(
            StatusCode::BAD_REQUEST,
            "Archive directory not configured",
        ));
    };
    Ok((rt.local_cache_dir.clone(), rt.db.clone(), store))
}

async fn release_sync(state: &AppState) {
    if let Ok(rt) = state.runtime.try_read()
        && let Some(w) = &rt.watcher
    {
        w.set_paused(false);
    }
    state.sync_in_progress.store(false, Ordering::Release);
}

#[allow(clippy::too_many_arguments)]
async fn finish_provider_sync(
    state: &AppState,
    db: Arc<IndexDb>,
    store: ArchiveStore,
    provider: &str,
    total: usize,
    imported: usize,
    updated: usize,
    skipped: usize,
    errors: usize,
    media_downloaded: usize,
    last_error: Option<String>,
    changed_ids: Vec<String>,
) -> Result<(), String> {
    if !changed_ids.is_empty() {
        let db_c = db.clone();
        let store_c = store.clone();
        let _ = tokio::task::spawn_blocking(move || {
            let _ = sync_from_archive(&db_c, &store_c);
            let _ = rebuild_graph_edges(&db_c, &store_c, &GraphConfig::default());
        })
        .await;
        spawn_auto_process(state, db, store, changed_ids.clone());
        let _ = state.events_tx.send(ServerEvent::ArchiveUpdated(IndexUpdateEvent {
            updated_chat_ids: changed_ids,
            removed_chat_ids: Vec::new(),
            updated_annotation_chat_ids: Vec::new(),
        }));
    }
    let phase = if state.sync_cancel.load(Ordering::Relaxed) {
        "cancelled"
    } else if errors > 0 && imported == 0 && updated == 0 && skipped == 0 {
        "error"
    } else {
        "done"
    };
    let done = GeminiSyncProgress {
        phase: phase.to_string(),
        current: total,
        total,
        imported,
        updated,
        skipped,
        errors,
        media_downloaded,
        provider: Some(provider.to_string()),
        last_error,
        ..Default::default()
    };
    *state.last_sync_progress.write().await = Some(done.clone());
    let _ = state.events_tx.send(ServerEvent::SyncProgress(done));
    Ok(())
}

#[derive(Debug, Deserialize)]
pub struct UpsertProviderAccountRequest {
    #[serde(default)]
    pub account_id: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub cookie_header: String,
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default)]
    pub user_agent: Option<String>,
    #[serde(default = "default_true")]
    pub set_active: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize)]
pub struct RenameProviderAccountRequest {
    pub label: String,
}

pub async fn list_provider_accounts_route(
    State(state): State<AppState>,
    Path(provider): Path<String>,
) -> ApiResult<Vec<ProviderAccountSummary>> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    core_list_provider_accounts(&cache_dir, &provider)
        .map(Json)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e))
}

pub async fn upsert_provider_account_route(
    State(state): State<AppState>,
    Path(provider): Path<String>,
    Json(req): Json<UpsertProviderAccountRequest>,
) -> ApiResult<ProviderAccountSummary> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    core_upsert_provider_account(
        &cache_dir,
        &provider,
        req.account_id.as_deref(),
        req.label.as_deref(),
        &req.cookie_header,
        req.token.as_deref(),
        req.user_agent.as_deref(),
        "manual",
        req.set_active,
    )
    .map(Json)
    .map_err(|e| api_err(StatusCode::BAD_REQUEST, e))
}

pub async fn activate_provider_account_route(
    State(state): State<AppState>,
    Path((provider, account_id)): Path<(String, String)>,
) -> ApiResult<Vec<ProviderAccountSummary>> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    core_set_active_provider_account(&cache_dir, &provider, &account_id)
        .map(Json)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e))
}

pub async fn rename_provider_account_route(
    State(state): State<AppState>,
    Path((provider, account_id)): Path<(String, String)>,
    Json(req): Json<RenameProviderAccountRequest>,
) -> ApiResult<Vec<ProviderAccountSummary>> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    core_rename_provider_account(&cache_dir, &provider, &account_id, &req.label)
        .map(Json)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e))
}

pub async fn remove_provider_account_route(
    State(state): State<AppState>,
    Path((provider, account_id)): Path<(String, String)>,
) -> ApiResult<Vec<ProviderAccountSummary>> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    core_remove_provider_account(&cache_dir, &provider, &account_id)
        .map(Json)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(id: &str, label: &str, email: Option<&str>) -> GoogleAccountRecord {
        GoogleAccountRecord {
            id: id.to_string(),
            label: label.to_string(),
            email: email.map(str::to_string),
            source: "cdp".to_string(),
            cookie_header: "SID=old".to_string(),
            myactivity_cookie_header: None,
            updated_at: String::new(),
        }
    }

    #[test]
    fn gemini_login_never_overwrites_another_account() {
        let store = GoogleAccountsStore {
            active_account_id: Some("acc_1".to_string()),
            accounts: vec![
                account("acc_1", "Work", Some("a@example.com")),
                account("acc_2", "b@example.com", None),
                account("acc_3", "Personal", None),
            ],
        };
        let target = |id, email| resolve_gemini_login_target(&store, id, email);
        let is_new = |id: String| store.accounts.iter().all(|a| a.id != id);

        assert_eq!(target(None, Some("B@example.com")), "acc_2");
        assert!(is_new(target(None, Some("c@example.com"))));
        assert!(is_new(target(None, None)));
        assert_eq!(target(Some("acc_1"), None), "acc_1");
        assert_eq!(target(Some("acc_3"), Some("c@example.com")), "acc_3");
        assert_eq!(target(Some("acc_1"), Some("b@example.com")), "acc_2");
        assert_eq!(target(Some("new"), Some("a@example.com")), "acc_1");
    }
}
