use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::extract::State;
use axum::http::StatusCode;
use axum::Json;
use connectome_core::{
    AccountHealthStatus, AttachmentRef, AutoSyncConfig, AutoSyncStatus, ChatGptSyncClient,
    DEFAULT_EARLY_STOP_THRESHOLD, DeltaEarlyStop, GeminiIndexMap, GeminiSyncClient,
    GoogleAccountRecord, GoogleAccountSummary, MyActivityClient, ProvidersSnapshot,
    build_providers_snapshot, chat_matches_local_with_cached_media, check_all_accounts_health,
    collect_sync_accounts, detect_google_account_email, is_auto_pause_error,
    is_default_account_label, is_sync_history_complete, load_auto_sync_config, load_chatgpt_session_file,
    load_gemini_session_file, load_google_accounts, myactivity_entry_to_chat_document,
    next_new_account_id_and_label, parse_chatgpt_conversations_export,
    remove_chatgpt_session_file, save_auto_sync_config, save_chatgpt_session_file,
    save_google_accounts, set_sync_history_complete, store_downloaded_attachment, summarize_google_accounts,
    update_account_label_if_default, update_chatgpt_session_identity,
    upsert_google_account_cookies,
};
use connectome_index::{GraphConfig, rebuild_graph_edges, sync_from_archive};
use serde::{Deserialize, Serialize};

use crate::routes::api::{ApiResult, api_err};
use crate::state::{AppState, GeminiSyncProgress, ServerEvent};

static SERVER_RESOLVING_EMAILS: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Serialize)]
pub struct GeminiAuthStatusResponse {
    pub authenticated: bool,
    pub source: Option<String>,
    pub has_webview_cookies: bool,
}

#[derive(Debug, Deserialize)]
pub struct SetCookiesRequest {
    pub cookie_header: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub new_account: bool,
}

#[derive(Debug, Deserialize)]
pub struct AccountIdRequest {
    pub account_id: String,
}

#[derive(Debug, Deserialize)]
pub struct RenameAccountRequest {
    pub account_id: String,
    pub label: String,
}

#[derive(Debug, Deserialize, Default)]
pub struct StartSyncRequest {
    #[serde(default)]
    pub full_resync: bool,
    /// "smart" (default) | "check_updates" | "full"
    #[serde(default)]
    pub mode: Option<String>,
    /// ["all"] (default) | ["gemini"] | ["myactivity"]
    #[serde(default)]
    pub sources: Option<Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SyncMode {
    Smart,
    CheckUpdates,
    Full,
}

impl SyncMode {
    fn from_request(req: Option<&StartSyncRequest>) -> Self {
        let Some(r) = req else {
            return Self::Smart;
        };
        if r.full_resync {
            return Self::Full;
        }
        match r.mode.as_deref() {
            Some("full") => Self::Full,
            Some("check_updates") => Self::CheckUpdates,
            _ => Self::Smart,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct SyncStatusResponse {
    pub in_progress: bool,
    pub progress: Option<GeminiSyncProgress>,
}

pub async fn get_gemini_auth(State(state): State<AppState>) -> ApiResult<GeminiAuthStatusResponse> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let store = load_google_accounts(&cache_dir);
    if let Some(active) = store
        .active_account_id
        .as_ref()
        .and_then(|id| store.accounts.iter().find(|a| &a.id == id))
        .or_else(|| store.accounts.first())
    {
        return Ok(Json(GeminiAuthStatusResponse {
            authenticated: true,
            source: Some(active.source.clone()),
            has_webview_cookies: false,
        }));
    }
    let session = load_gemini_session_file(&cache_dir);
    Ok(Json(GeminiAuthStatusResponse {
        authenticated: session.is_some(),
        source: session.map(|s| s.source),
        has_webview_cookies: false,
    }))
}

pub async fn set_gemini_cookies(
    State(state): State<AppState>,
    Json(req): Json<SetCookiesRequest>,
) -> ApiResult<GeminiAuthStatusResponse> {
    let cookie = req.cookie_header.trim();
    if cookie.is_empty() {
        return Err(api_err(StatusCode::BAD_REQUEST, "Cookie header cannot be empty"));
    }
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let store = load_google_accounts(&cache_dir);
    let target_id = if req.new_account || store.active_account_id.is_none() {
        next_new_account_id_and_label(&store).0
    } else {
        store
            .active_account_id
            .clone()
            .unwrap_or_else(|| "acc_1".to_string())
    };

    let requested_label = req
        .label
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let resolved_label = match requested_label {
        Some(lbl) => Some(lbl),
        None => detect_google_account_email(cookie).await,
    };

    upsert_google_account_cookies(
        &cache_dir,
        &target_id,
        resolved_label.as_deref(),
        cookie,
        "manual",
        true,
    )
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;

    Ok(Json(GeminiAuthStatusResponse {
        authenticated: true,
        source: Some("manual".to_string()),
        has_webview_cookies: false,
    }))
}

pub async fn list_google_accounts(
    State(state): State<AppState>,
) -> ApiResult<Vec<GoogleAccountSummary>> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let store = load_google_accounts(&cache_dir);
    let has_default_labels = store
        .accounts
        .iter()
        .any(|a| is_default_account_label(&a.label));
    if has_default_labels
        && SERVER_RESOLVING_EMAILS
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
    {
        let cache_bg = cache_dir.clone();
        let accounts_bg = store.accounts.clone();
        tokio::spawn(async move {
            for acc in accounts_bg {
                if is_default_account_label(&acc.label)
                    && let Some(email) = detect_google_account_email(&acc.cookie_header).await
                {
                    let _ = update_account_label_if_default(&cache_bg, &acc.id, &email);
                }
            }
            SERVER_RESOLVING_EMAILS.store(false, Ordering::Release);
        });
    }
    Ok(Json(summarize_google_accounts(&store)))
}

pub async fn switch_google_account(
    State(state): State<AppState>,
    Json(req): Json<AccountIdRequest>,
) -> ApiResult<Vec<GoogleAccountSummary>> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let mut store = load_google_accounts(&cache_dir);
    if !store.accounts.iter().any(|a| a.id == req.account_id) {
        return Err(api_err(StatusCode::NOT_FOUND, "Account not found"));
    }
    store.active_account_id = Some(req.account_id);
    save_google_accounts(&cache_dir, &store)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(summarize_google_accounts(&store)))
}

pub async fn remove_google_account(
    State(state): State<AppState>,
    Json(req): Json<AccountIdRequest>,
) -> ApiResult<Vec<GoogleAccountSummary>> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let mut store = load_google_accounts(&cache_dir);
    store.accounts.retain(|a| a.id != req.account_id);
    if store.active_account_id.as_deref() == Some(req.account_id.as_str()) {
        store.active_account_id = store.accounts.first().map(|a| a.id.clone());
    }
    save_google_accounts(&cache_dir, &store)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(summarize_google_accounts(&store)))
}

pub async fn rename_google_account(
    State(state): State<AppState>,
    Json(req): Json<RenameAccountRequest>,
) -> ApiResult<Vec<GoogleAccountSummary>> {
    let trimmed = req.label.trim();
    if trimmed.is_empty() {
        return Err(api_err(StatusCode::BAD_REQUEST, "Label cannot be empty"));
    }
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let mut store = load_google_accounts(&cache_dir);
    let Some(acc) = store.accounts.iter_mut().find(|a| a.id == req.account_id) else {
        return Err(api_err(StatusCode::NOT_FOUND, "Account not found"));
    };
    acc.label = trimmed.to_string();
    save_google_accounts(&cache_dir, &store)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(summarize_google_accounts(&store)))
}

pub async fn get_sync_status(State(state): State<AppState>) -> ApiResult<SyncStatusResponse> {
    let in_progress = state.sync_in_progress.load(Ordering::Acquire);
    let progress = state.last_sync_progress.read().await.clone();
    Ok(Json(SyncStatusResponse {
        in_progress,
        progress,
    }))
}

pub async fn cancel_gemini_sync(State(state): State<AppState>) -> ApiResult<serde_json::Value> {
    state.sync_cancel.store(true, Ordering::Release);
    Ok(Json(serde_json::json!({ "ok": true })))
}

pub async fn logout_gemini(State(state): State<AppState>) -> ApiResult<serde_json::Value> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let p = cache_dir.join("gemini_session.json");
    if p.exists() {
        fs::remove_file(&p)
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    }
    Ok(Json(serde_json::json!({ "ok": true })))
}

struct SyncResetGuard {
    state: AppState,
}

impl Drop for SyncResetGuard {
    fn drop(&mut self) {
        self.state.sync_in_progress.store(false, Ordering::Release);
        if let Ok(rt) = self.state.runtime.try_read()
            && let Some(w) = &rt.watcher
        {
            w.set_paused(false);
        }
    }
}

/// Runs the optional AI processing of freshly synced chats in the background.
pub(crate) fn spawn_auto_process(
    state: &AppState,
    db: std::sync::Arc<connectome_index::IndexDb>,
    store: connectome_core::ArchiveStore,
    chat_ids: Vec<String>,
) {
    if chat_ids.is_empty() {
        return;
    }
    let state = state.clone();
    tokio::spawn(async move {
        let cfg_path = state.runtime.read().await.local_cache_dir.join("ai_config.json");
        let result = match connectome_ai::AiConfig::load_or_default(&cfg_path) {
            Ok(cfg) => connectome_ai::process_synced_chats(&cfg, &db, &store, &chat_ids).await,
            Err(err) => Err(err),
        };
        match result {
            Ok(report) if report.processed > 0 => {
                let _ = state.events_tx.send(ServerEvent::ArchiveUpdated(
                    connectome_index::IndexUpdateEvent {
                        updated_chat_ids: chat_ids,
                        removed_chat_ids: Vec::new(),
                        updated_annotation_chat_ids: Vec::new(),
                    },
                ));
            }
            Ok(_) => {}
            Err(err) => tracing::warn!("Post-sync processing failed: {err}"),
        }
    });
}

fn sync_remote_pin(
    store: &connectome_core::ArchiveStore,
    db: &connectome_index::IndexDb,
    chat_id: &str,
    remote_pinned: bool,
) -> bool {
    let existing = store.read_annotation(chat_id).ok().flatten();
    if existing.is_none() && !remote_pinned {
        return false;
    }
    let mut ann = existing.unwrap_or_else(|| connectome_core::ChatAnnotation {
        schema_version: connectome_core::CURRENT_ANNOTATION_SCHEMA,
        chat_id: chat_id.to_string(),
        custom_title: None,
        tags: Vec::new(),
        pinned: false,
        remote_pinned: false,
        pinned_node_ids: Vec::new(),
        notes_md: String::new(),
        manual_links: Vec::new(),
        updated_at: chrono::Utc::now(),
    });
    if ann.remote_pinned == remote_pinned {
        return false;
    }
    ann.remote_pinned = remote_pinned;
    ann.updated_at = chrono::Utc::now();
    if store.write_annotation(&ann).is_ok() {
        let _ = db.set_chat_pinned(chat_id, ann.is_pinned());
        return true;
    }
    false
}

pub async fn start_gemini_sync(
    State(state): State<AppState>,
    req: Option<Json<StartSyncRequest>>,
) -> ApiResult<GeminiSyncProgress> {
    if state
        .sync_in_progress
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        return Err(api_err(StatusCode::CONFLICT, "Sync is already running"));
    }
    state.sync_cancel.store(false, Ordering::Release);

    let (cache_dir, db, store) = {
        let rt = state.runtime.read().await;
        if let Some(w) = &rt.watcher {
            w.set_paused(true);
        }
        let store = match rt.store.clone() {
            Some(s) => s,
            None => {
                if let Some(w) = &rt.watcher {
                    w.set_paused(false);
                }
                state.sync_in_progress.store(false, Ordering::Release);
                return Err(api_err(
                    StatusCode::BAD_REQUEST,
                    "Archive directory not configured",
                ));
            }
        };
        (rt.local_cache_dir.clone(), rt.db.clone(), store)
    };

    let accounts = collect_sync_accounts(&cache_dir);
    if accounts.is_empty() {
        if let Ok(rt) = state.runtime.try_read()
            && let Some(w) = &rt.watcher
        {
            w.set_paused(false);
        }
        state.sync_in_progress.store(false, Ordering::Release);
        return Err(api_err(
            StatusCode::PRECONDITION_FAILED,
            "Gemini cookies not configured",
        ));
    }

    let req_val = req.map(|r| r.0).unwrap_or_default();
    let mode = SyncMode::from_request(Some(&req_val));
    let sources = req_val
        .sources
        .unwrap_or_else(|| vec!["all".to_string()]);
    let initial = GeminiSyncProgress {
        phase: "auth".to_string(),
        accounts_total: Some(accounts.len()),
        ..Default::default()
    };
    *state.last_sync_progress.write().await = Some(initial.clone());
    let _ = state.events_tx.send(ServerEvent::SyncProgress(initial.clone()));

    let state_bg = state.clone();
    tokio::spawn(async move {
        let _guard = SyncResetGuard {
            state: state_bg.clone(),
        };
        let result = run_unified_sync_task(
            state_bg.clone(),
            db,
            store,
            accounts,
            mode,
            sources,
        )
        .await;
        if let Err(err_msg) = result {
            let err_progress = GeminiSyncProgress {
                phase: "error".to_string(),
                errors: 1,
                last_error: Some(err_msg),
                ..Default::default()
            };
            *state_bg.last_sync_progress.write().await = Some(err_progress.clone());
            let _ = state_bg.events_tx.send(ServerEvent::SyncProgress(err_progress));
        }
    });

    Ok(Json(initial))
}

fn list_cursor_path(local_cache_dir: &Path, account_id: &str) -> std::path::PathBuf {
    let safe_id: String = account_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    local_cache_dir.join(format!("gemini_list_cursor_{safe_id}.json"))
}

fn clear_list_cursor(local_cache_dir: &Path, account_id: &str) {
    let p = list_cursor_path(local_cache_dir, account_id);
    if p.exists() {
        let _ = fs::remove_file(p);
    }
}

#[derive(Default)]
struct SyncCounters {
    imported: usize,
    updated: usize,
    unchanged: usize,
    skipped: usize,
    errors: usize,
    media_downloaded: usize,
    total_chats: usize,
    last_error: Option<String>,
    updated_ids: Vec<String>,
    updated_ann_ids: Vec<String>,
}

async fn run_unified_sync_task(
    state: AppState,
    db: std::sync::Arc<connectome_index::IndexDb>,
    store: connectome_core::ArchiveStore,
    accounts: Vec<GoogleAccountRecord>,
    mode: SyncMode,
    sources: Vec<String>,
) -> Result<(), String> {
    let sync_all = sources.is_empty() || sources.iter().any(|s| s == "all");
    let run_gemini = sync_all || sources.iter().any(|s| s == "gemini");
    let run_myactivity = sync_all || sources.iter().any(|s| s == "myactivity");

    let mut counters = SyncCounters::default();
    let accounts_total = accounts.len();
    let mut known_chat_ids: HashSet<String> = db
        .get_chat_sync_markers()
        .unwrap_or_default()
        .into_keys()
        .collect();

    // Local and fast, so it runs before the network sources. Indexes its own changes.
    if sync_all && let Some(ag_dir) = connectome_core::default_antigravity_dir() {
        let full = mode == SyncMode::Full;
        let ag = run_antigravity_sync_task(&state, db.clone(), store.clone(), ag_dir, full).await;
        counters.imported += ag.imported;
        counters.updated += ag.updated;
        counters.skipped += ag.skipped;
        counters.errors += ag.errors;
        counters.total_chats += ag.total;
        if let Some(err) = ag.last_error {
            counters.last_error = Some(format!("Antigravity: {err}"));
        }
    }

    if run_gemini {
        for (idx, account) in accounts.iter().enumerate() {
            if state.sync_cancel.load(Ordering::Relaxed) {
                break;
            }
            let mut acc_mut = account.clone();
            if let Err(err_msg) = sync_single_gemini_account(
                &state,
                &db,
                &store,
                &mut acc_mut,
                idx + 1,
                accounts_total,
                mode,
                &mut known_chat_ids,
                &mut counters,
            )
            .await
            {
                counters.errors += 1;
                let msg = format!("{}: {err_msg}", acc_mut.label);
                tracing::warn!("Gemini sync error for account {}: {err_msg}", acc_mut.label);
                counters.last_error = Some(msg);
            }
        }
    }

    if run_myactivity && !state.sync_cancel.load(Ordering::Relaxed) {
        let gemini_synced_this_run: HashSet<String> =
            counters.updated_ids.iter().cloned().collect();
        for (idx, account) in accounts.iter().enumerate() {
            if state.sync_cancel.load(Ordering::Relaxed) {
                break;
            }
            let cookie = account
                .myactivity_cookie_header
                .as_deref()
                .unwrap_or(account.cookie_header.as_str());
            let _ = sync_myactivity_for_account(
                &state,
                &store,
                account,
                idx + 1,
                accounts_total,
                cookie,
                mode == SyncMode::Full,
                &gemini_synced_this_run,
                &mut known_chat_ids,
                &mut counters,
            )
            .await;
        }
    }

    if !counters.updated_ids.is_empty() || !counters.updated_ann_ids.is_empty() {
        let idx_prog = GeminiSyncProgress {
            phase: "indexing".to_string(),
            current: counters.total_chats,
            total: counters.total_chats,
            chat_title: Some("Обновление индекса и графа...".to_string()),
            imported: counters.imported,
            skipped: counters.skipped,
            errors: counters.errors,
            media_downloaded: counters.media_downloaded,
            updated: counters.updated,
            unchanged: counters.unchanged,
            accounts_total: Some(accounts_total),
            last_error: counters.last_error.clone(),
            ..Default::default()
        };
        *state.last_sync_progress.write().await = Some(idx_prog.clone());
        let _ = state.events_tx.send(ServerEvent::SyncProgress(idx_prog));

        let db_sync = db.clone();
        let store_sync = store.clone();
        let _ = tokio::task::spawn_blocking(move || {
            let _ = sync_from_archive(&db_sync, &store_sync);
            let _ = rebuild_graph_edges(&db_sync, &store_sync, &GraphConfig::default());
        })
        .await;
    }

    let done = GeminiSyncProgress {
        phase: "done".to_string(),
        current: counters.total_chats,
        total: counters.total_chats,
        chat_title: None,
        imported: counters.imported,
        skipped: counters.skipped,
        errors: counters.errors,
        media_downloaded: counters.media_downloaded,
        updated: counters.updated,
        unchanged: counters.unchanged,
        accounts_total: Some(accounts_total),
        last_error: counters.last_error.clone(),
        ..Default::default()
    };
    *state.last_sync_progress.write().await = Some(done.clone());
    let _ = state.events_tx.send(ServerEvent::SyncProgress(done));
    if !counters.updated_ids.is_empty() || !counters.updated_ann_ids.is_empty() {
        spawn_auto_process(&state, db, store, counters.updated_ids.clone());
        let _ = state
            .events_tx
            .send(ServerEvent::ArchiveUpdated(connectome_index::IndexUpdateEvent {
                updated_chat_ids: counters.updated_ids,
                removed_chat_ids: Vec::new(),
                updated_annotation_chat_ids: counters.updated_ann_ids,
            }));
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn sync_single_gemini_account(
    state: &AppState,
    db: &std::sync::Arc<connectome_index::IndexDb>,
    store: &connectome_core::ArchiveStore,
    account: &mut GoogleAccountRecord,
    account_index: usize,
    accounts_total: usize,
    mode: SyncMode,
    known_chat_ids: &mut HashSet<String>,
    counters: &mut SyncCounters,
) -> Result<(), String> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let existing_markers = if mode == SyncMode::Full {
        HashMap::new()
    } else {
        db.get_chat_sync_markers().unwrap_or_default()
    };

    // Always list from page 0 (None) so new chats at the top are never skipped; clear any stale cursor.
    clear_list_cursor(&cache_dir, &account.id);

    let client = std::sync::Arc::new(
        GeminiSyncClient::new(&account.cookie_header).map_err(|e| e.to_string())?,
    );
    let (tokens, detected_email) = client
        .fetch_session_with_email()
        .await
        .map_err(|e| e.to_string())?;
    let tokens = std::sync::Arc::new(tokens);

    if let Some(email) = detected_email
        && is_default_account_label(&account.label)
        && update_account_label_if_default(&cache_dir, &account.id, &email)
    {
        account.label = email;
    }

    let listing_evt = GeminiSyncProgress {
        phase: "listing".to_string(),
        current: 0,
        total: 0,
        chat_title: Some(format!("{} — список чатов...", account.label)),
        imported: counters.imported,
        skipped: counters.skipped,
        errors: counters.errors,
        media_downloaded: counters.media_downloaded,
        updated: counters.updated,
        unchanged: counters.unchanged,
        provider: Some("gemini".to_string()),
        account_label: Some(account.label.clone()),
        account_index: Some(account_index),
        accounts_total: Some(accounts_total),
        last_error: counters.last_error.clone(),
    };
    *state.last_sync_progress.write().await = Some(listing_evt.clone());
    let _ = state.events_tx.send(ServerEvent::SyncProgress(listing_evt));

    let account_label_for_cb = account.label.clone();
    // Stopping early is only safe once the whole history has been saved: after an interrupted
    // sync, unchanged recent chats may be followed by older ones that were never fetched.
    let history_source = format!("gemini:{}", account.id);
    let history_complete = is_sync_history_complete(&cache_dir, store.root(), &history_source);
    let mut early_stop = (mode == SyncMode::Smart && history_complete)
        .then(|| DeltaEarlyStop::new(DEFAULT_EARLY_STOP_THRESHOLD));
    let listing = client
        .list_chats_with_early_stop(
            &tokens,
            None,
            |_, _, _| {},
            |found| {
                let _ = state.events_tx.send(ServerEvent::SyncProgress(GeminiSyncProgress {
                    phase: "listing".to_string(),
                    current: found,
                    total: 0,
                    chat_title: Some(format!("{account_label_for_cb} — найдено {found}...")),
                    provider: Some("gemini".to_string()),
                    account_label: Some(account_label_for_cb.clone()),
                    account_index: Some(account_index),
                    accounts_total: Some(accounts_total),
                    ..Default::default()
                }));
            },
            |page_items| {
                let Some(es) = early_stop.as_mut() else {
                    return false;
                };
                for summary in page_items {
                    let chat_id = format!("gemini_{}", summary.external_id);
                    if let Some(marker) = existing_markers.get(&chat_id) {
                        let title_changed =
                            !summary.title.is_empty() && summary.title != marker.title;
                        let time_newer = match (
                            summary.updated_at,
                            chrono::DateTime::parse_from_rfc3339(&marker.updated_at).ok(),
                        ) {
                            (Some(remote_ts), Some(local_ts)) => {
                                remote_ts > local_ts.with_timezone(&chrono::Utc)
                            }
                            _ => false,
                        };
                        if es.observe(true, title_changed || time_newer) {
                            return true;
                        }
                    } else {
                        es.observe(false, true);
                    }
                }
                false
            },
        )
        .await
        .map_err(|e| e.to_string())?;

    let summaries = listing.chats;
    let errors_before = counters.errors;
    set_sync_history_complete(&cache_dir, store.root(), &history_source, false);

    let account_total = summaries.len();
    counters.total_chats += account_total;
    let index_map = std::sync::Arc::new(GeminiIndexMap::default());

    let mut to_fetch = Vec::new();
    for summary in &summaries {
        let chat_id = format!("gemini_{}", summary.external_id);
        let marker_opt = existing_markers.get(&chat_id);
        // Fast path: if neither remote nor index says pinned, skip reading annotation JSON from disk.
        let needs_pin_check = summary.is_pinned || marker_opt.is_some_and(|m| m.is_pinned);
        if needs_pin_check && sync_remote_pin(store, db, &chat_id, summary.is_pinned) {
            counters.updated_ann_ids.push(chat_id.clone());
        }

        if mode == SyncMode::Smart
            && let Some(marker) = marker_opt
        {
            let title_changed = !summary.title.is_empty() && summary.title != marker.title;
            let time_newer = match (
                summary.updated_at,
                chrono::DateTime::parse_from_rfc3339(&marker.updated_at).ok(),
            ) {
                (Some(remote_ts), Some(local_ts)) => remote_ts > local_ts.with_timezone(&chrono::Utc),
                _ => false,
            };
            if !title_changed && !time_newer {
                counters.skipped += 1;
                known_chat_ids.insert(chat_id);
                continue;
            }
        }
        to_fetch.push(summary.clone());
    }

    const CONCURRENCY: usize = 4;
    const MEDIA_CONCURRENCY: usize = 4;
    let mut auth_aborted = false;
    let mut fetch_iter = to_fetch.into_iter();
    let mut join_set = tokio::task::JoinSet::new();

    let spawn_chat_task = |join_set: &mut tokio::task::JoinSet<_>, summary: connectome_core::GeminiChatSummary| {
        let client_c = client.clone();
        let tokens_c = tokens.clone();
        let index_map_c = index_map.clone();
        let store_c = store.clone();
        let account_id_c = account.id.clone();
        let account_label_c = account.label.clone();
        let existing_marker = existing_markers
            .get(&format!("gemini_{}", summary.external_id))
            .cloned();

        join_set.spawn(async move {
            let mut doc = client_c
                .fetch_chat(
                    &tokens_c,
                    &summary.external_id,
                    Some(&summary.title),
                    &index_map_c,
                )
                .await
                .map_err(|e| (summary.title.clone(), e))?;

            let has_remote_media = doc.nodes.values().any(|n| {
                n.attachments.iter().any(|a| {
                    a.relative_path.starts_with("http://")
                        || a.relative_path.starts_with("https://")
                })
            });

            if has_remote_media
                && mode != SyncMode::Full
                && existing_marker.is_some()
                && let Ok(Some(local_doc)) = store_c.read_chat(&doc.id)
                && chat_matches_local_with_cached_media(&local_doc, &doc, &store_c)
            {
                return Ok::<(String, String, usize, bool, bool), (String, connectome_core::CoreError)>((
                    doc.id,
                    summary.title,
                    0,
                    false,
                    false,
                ));
            }

            let chat_media_count = connectome_core::sync::download_doc_attachments(
                &store_c,
                &mut doc,
                MEDIA_CONCURRENCY,
                |url| {
                    let c = client_c.clone();
                    async move { c.download_attachment(&url).await }
                },
            )
            .await;

            if let Ok(harvester) = connectome_widgets::VendorHarvester::with_defaults() {
                let _ = harvester.harvest_chat_widgets(&store_c, &mut doc).await;
            }

            let mut meta = doc.metadata.as_object().cloned().unwrap_or_default();
            if summary.is_pinned {
                meta.insert("gemini_pinned".to_string(), serde_json::Value::Bool(true));
            }
            meta.insert(
                "account_id".to_string(),
                serde_json::Value::String(account_id_c),
            );
            meta.insert(
                "account_label".to_string(),
                serde_json::Value::String(account_label_c),
            );
            doc.metadata = serde_json::Value::Object(meta);

            let _ = doc.refresh_content_hash();

            // In CheckUpdates / Smart mode for existing chats: skip disk write if content_hash & title match
            if let Some(marker) = existing_marker
                && mode != SyncMode::Full
                && doc.content_hash == marker.content_hash
                && doc.title == marker.title
            {
                return Ok::<(String, String, usize, bool, bool), (String, connectome_core::CoreError)>((
                    doc.id,
                    summary.title,
                    chat_media_count,
                    false,
                    false,
                ));
            }

            let is_update = existing_markers_contains(&doc.id, mode);
            store_c
                .write_chat(&doc)
                .map_err(|e| (summary.title.clone(), e))?;
            Ok((doc.id, summary.title, chat_media_count, true, is_update))
        });
    };

    for _ in 0..CONCURRENCY {
        if state.sync_cancel.load(Ordering::Relaxed) {
            break;
        }
        let Some(summary) = fetch_iter.next() else {
            break;
        };
        spawn_chat_task(&mut join_set, summary);
    }

    let mut completed_since_emit = 0usize;
    while let Some(res) = join_set.join_next().await {
        let mut last_title: Option<String> = None;
        match res {
            Ok(Ok((doc_id, title, chat_media, wrote, _is_update))) => {
                counters.media_downloaded += chat_media;
                last_title = Some(title);
                known_chat_ids.insert(doc_id.clone());
                if wrote {
                    if existing_markers.contains_key(&doc_id) {
                        counters.updated += 1;
                    } else {
                        counters.imported += 1;
                    }
                    counters.updated_ids.push(doc_id);
                } else {
                    counters.unchanged += 1;
                }
            }
            Ok(Err((title, err))) => {
                counters.errors += 1;
                last_title = Some(title);
                counters.last_error = Some(format!("{}: {err}", account.label));
                if matches!(err, connectome_core::CoreError::Auth(_)) {
                    auth_aborted = true;
                }
            }
            Err(join_err) => {
                counters.errors += 1;
                counters.last_error = Some(format!("{}: {join_err}", account.label));
            }
        }

        if !auth_aborted && !state.sync_cancel.load(Ordering::Relaxed) {
            if let Some(summary) = fetch_iter.next() {
                spawn_chat_task(&mut join_set, summary);
            }
        } else {
            join_set.abort_all();
        }

        completed_since_emit += 1;
        if completed_since_emit >= 4 || join_set.is_empty() {
            completed_since_emit = 0;
            let prog = GeminiSyncProgress {
                phase: "syncing".to_string(),
                current: (counters.skipped
                    + counters.imported
                    + counters.updated
                    + counters.unchanged
                    + counters.errors)
                    .min(counters.total_chats),
                total: counters.total_chats,
                chat_title: last_title,
                imported: counters.imported,
                skipped: counters.skipped,
                errors: counters.errors,
                media_downloaded: counters.media_downloaded,
                updated: counters.updated,
                unchanged: counters.unchanged,
                provider: Some("gemini".to_string()),
                account_label: Some(account.label.clone()),
                account_index: Some(account_index),
                accounts_total: Some(accounts_total),
                last_error: counters.last_error.clone(),
            };
            *state.last_sync_progress.write().await = Some(prog.clone());
            let _ = state.events_tx.send(ServerEvent::SyncProgress(prog));
        }

        if auth_aborted || state.sync_cancel.load(Ordering::Relaxed) {
            break;
        }
    }

    if listing.complete
        && counters.errors == errors_before
        && !state.sync_cancel.load(Ordering::Relaxed)
    {
        set_sync_history_complete(&cache_dir, store.root(), &history_source, true);
    }

    Ok(())
}

fn existing_markers_contains(_id: &str, mode: SyncMode) -> bool {
    mode == SyncMode::CheckUpdates
}

#[allow(clippy::too_many_arguments)]
async fn sync_myactivity_for_account(
    state: &AppState,
    store: &connectome_core::ArchiveStore,
    account: &GoogleAccountRecord,
    account_index: usize,
    accounts_total: usize,
    cookie_header: &str,
    full_resync: bool,
    gemini_synced_this_run: &HashSet<String>,
    known_chat_ids: &mut HashSet<String>,
    counters: &mut SyncCounters,
) -> Result<(), String> {
    let Ok(mut myact_client) = MyActivityClient::new(cookie_header) else {
        return Ok(());
    };
    let gemini_ctx = match GeminiSyncClient::new(&account.cookie_header) {
        Ok(g_client) => match g_client.fetch_session_tokens().await {
            Ok(g_tokens) => Some((std::sync::Arc::new(g_client), std::sync::Arc::new(g_tokens))),
            Err(_) => None,
        },
        Err(_) => None,
    };
    let index_map = std::sync::Arc::new(GeminiIndexMap::default());
    let mut cursor: Option<String> = None;
    let mut seen_cursors = HashSet::new();
    let mut attempted_gemini_ids = HashSet::new();
    let mut failed_gemini_ids = HashSet::new();

    for _page in 0..200 {
        if state.sync_cancel.load(Ordering::Relaxed) {
            break;
        }
        let Ok((entries, next_cursor)) = myact_client.fetch_page(cursor.as_deref()).await else {
            break;
        };
        if entries.is_empty() {
            break;
        }

        let mut missing_gemini: Vec<String> = Vec::new();
        let mut fallback_entries = Vec::new();

        for entry in entries {
            if let Some(ref cid) = entry.gemini_chat_id {
                let full_doc_id = format!("gemini_{cid}");
                if gemini_synced_this_run.contains(&full_doc_id)
                    || (!full_resync && known_chat_ids.contains(&full_doc_id))
                {
                    counters.skipped += 1;
                    continue;
                }
                if attempted_gemini_ids.insert(cid.clone()) {
                    if gemini_ctx.is_some() {
                        missing_gemini.push(cid.clone());
                    } else {
                        failed_gemini_ids.insert(cid.clone());
                    }
                } else if !failed_gemini_ids.contains(cid) {
                    counters.skipped += 1;
                    continue;
                }
                fallback_entries.push(entry);
            } else {
                fallback_entries.push(entry);
            }
        }

        if let Some((ref g_client, ref g_tokens)) = gemini_ctx
            && !missing_gemini.is_empty()
        {
            const CONCURRENCY: usize = 4;
            const MEDIA_CONCURRENCY: usize = 4;
            let mut iter = missing_gemini.into_iter();
            let mut join_set = tokio::task::JoinSet::new();

            let spawn_missing = |join_set: &mut tokio::task::JoinSet<_>, cid: String| {
                let g_client_c = g_client.clone();
                let g_tokens_c = g_tokens.clone();
                let index_map_c = index_map.clone();
                let store_c = store.clone();
                let acc_id_c = account.id.clone();
                let acc_label_c = account.label.clone();
                join_set.spawn(async move {
                    // MyActivity's `entry.title` is the latest user prompt, not the chat title.
                    // Preserve any real local title; otherwise let the parser infer from the first prompt.
                    let existing_title = store_c
                        .read_chat(&format!("gemini_{cid}"))
                        .ok()
                        .flatten()
                        .map(|d| d.title)
                        .filter(|t| {
                            let trimmed = t.trim();
                            !trimmed.is_empty()
                                && !trimmed.starts_with("Gemini Chat ")
                                && !trimmed.starts_with("Gemini MyActivity")
                        });
                    let mut full_doc = g_client_c
                        .fetch_chat(
                            &g_tokens_c,
                            &cid,
                            existing_title.as_deref(),
                            &index_map_c,
                        )
                        .await
                        .map_err(|e| (cid.clone(), e.to_string(), true))?;

                    let chat_media = connectome_core::sync::download_doc_attachments(
                        &store_c,
                        &mut full_doc,
                        MEDIA_CONCURRENCY,
                        |url| {
                            let c = g_client_c.clone();
                            async move { c.download_attachment(&url).await }
                        },
                    )
                    .await;

                    if let Ok(harvester) = connectome_widgets::VendorHarvester::with_defaults() {
                        let _ = harvester.harvest_chat_widgets(&store_c, &mut full_doc).await;
                    }

                    let mut meta = full_doc.metadata.as_object().cloned().unwrap_or_default();
                    meta.insert(
                        "account_id".to_string(),
                        serde_json::Value::String(acc_id_c),
                    );
                    meta.insert(
                        "account_label".to_string(),
                        serde_json::Value::String(acc_label_c),
                    );
                    full_doc.metadata = serde_json::Value::Object(meta);

                    let _ = full_doc.refresh_content_hash();
                    store_c
                        .write_chat(&full_doc)
                        .map_err(|e| (cid.clone(), e.to_string(), false))?;
                    Ok::<(String, usize), (String, String, bool)>((full_doc.id, chat_media))
                });
            };

            for _ in 0..CONCURRENCY {
                if state.sync_cancel.load(Ordering::Relaxed) {
                    break;
                }
                let Some(cid) = iter.next() else {
                    break;
                };
                spawn_missing(&mut join_set, cid);
            }

            while let Some(res) = join_set.join_next().await {
                match res {
                    Ok(Ok((full_id, chat_media))) => {
                        counters.imported += 1;
                        counters.media_downloaded += chat_media;
                        known_chat_ids.insert(full_id.clone());
                        counters.updated_ids.push(full_id);
                    }
                    Ok(Err((cid, _err, is_fetch_err))) => {
                        if is_fetch_err {
                            failed_gemini_ids.insert(cid);
                        } else {
                            counters.errors += 1;
                        }
                    }
                    Err(_) => {
                        counters.errors += 1;
                    }
                }
                if !state.sync_cancel.load(Ordering::Relaxed) {
                    if let Some(cid) = iter.next() {
                        spawn_missing(&mut join_set, cid);
                    }
                } else {
                    join_set.abort_all();
                    break;
                }
            }
        }

        for entry in fallback_entries {
            if state.sync_cancel.load(Ordering::Relaxed) {
                break;
            }
            if let Some(ref cid) = entry.gemini_chat_id
                && !failed_gemini_ids.contains(cid)
            {
                continue;
            }
            let Ok(mut doc) = myactivity_entry_to_chat_document(&entry) else {
                counters.errors += 1;
                continue;
            };
            if !full_resync && known_chat_ids.contains(&doc.id) {
                counters.skipped += 1;
                continue;
            }
            for node in doc.nodes.values_mut() {
                for att in &mut node.attachments {
                    if att.relative_path.starts_with("http://")
                        || att.relative_path.starts_with("https://")
                    {
                        let url = att.relative_path.clone();
                        if let Ok((bytes, mime)) = myact_client.download_media(&url).await
                            && connectome_core::store_downloaded_attachment(
                                store,
                                att,
                                &bytes,
                                mime,
                            )
                            .is_ok()
                        {
                            counters.media_downloaded += 1;
                        }
                    }
                }
                connectome_core::cleanup_node_attachments(&mut node.attachments);
            }
            let mut meta = doc.metadata.as_object().cloned().unwrap_or_default();
            meta.insert(
                "account_id".to_string(),
                serde_json::Value::String(account.id.clone()),
            );
            meta.insert(
                "account_label".to_string(),
                serde_json::Value::String(account.label.clone()),
            );
            doc.metadata = serde_json::Value::Object(meta);

            let _ = doc.refresh_content_hash();
            if store.write_chat(&doc).is_ok() {
                counters.imported += 1;
                known_chat_ids.insert(doc.id.clone());
                counters.updated_ids.push(doc.id);
            } else {
                counters.errors += 1;
            }
        }

        let prog = GeminiSyncProgress {
            phase: "myactivity".to_string(),
            current: counters.imported + counters.skipped,
            total: counters.imported + counters.skipped + counters.errors,
            chat_title: Some(format!("{} — MyActivity", account.label)),
            imported: counters.imported,
            skipped: counters.skipped,
            errors: counters.errors,
            media_downloaded: counters.media_downloaded,
            updated: counters.updated,
            unchanged: counters.unchanged,
            provider: Some("myactivity".to_string()),
            account_label: Some(account.label.clone()),
            account_index: Some(account_index),
            accounts_total: Some(accounts_total),
            last_error: counters.last_error.clone(),
        };
        *state.last_sync_progress.write().await = Some(prog.clone());
        let _ = state.events_tx.send(ServerEvent::SyncProgress(prog));

        match next_cursor {
            Some(c) if seen_cursors.insert(c.clone()) => cursor = Some(c),
            _ => break,
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }

    Ok(())
}

pub async fn start_myactivity_sync(State(state): State<AppState>) -> ApiResult<GeminiSyncProgress> {
    if state
        .sync_in_progress
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        return Err(api_err(StatusCode::CONFLICT, "Sync is already running"));
    }
    state.sync_cancel.store(false, Ordering::Release);

    let (cache_dir, db, store) = {
        let rt = state.runtime.read().await;
        if let Some(w) = &rt.watcher {
            w.set_paused(true);
        }
        let store = match rt.store.clone() {
            Some(s) => s,
            None => {
                if let Some(w) = &rt.watcher {
                    w.set_paused(false);
                }
                state.sync_in_progress.store(false, Ordering::Release);
                return Err(api_err(
                    StatusCode::BAD_REQUEST,
                    "Archive directory not configured",
                ));
            }
        };
        (rt.local_cache_dir.clone(), rt.db.clone(), store)
    };

    let accounts = collect_sync_accounts(&cache_dir);
    if accounts.is_empty() {
        if let Ok(rt) = state.runtime.try_read()
            && let Some(w) = &rt.watcher
        {
            w.set_paused(false);
        }
        state.sync_in_progress.store(false, Ordering::Release);
        return Err(api_err(
            StatusCode::PRECONDITION_FAILED,
            "Gemini cookies not configured",
        ));
    }

    let initial = GeminiSyncProgress {
        phase: "myactivity".to_string(),
        chat_title: Some("Загрузка с myactivity.google.com/product/gemini...".to_string()),
        provider: Some("myactivity".to_string()),
        accounts_total: Some(accounts.len()),
        ..Default::default()
    };
    *state.last_sync_progress.write().await = Some(initial.clone());
    let _ = state.events_tx.send(ServerEvent::SyncProgress(initial.clone()));

    let state_bg = state.clone();
    tokio::spawn(async move {
        let _guard = SyncResetGuard {
            state: state_bg.clone(),
        };
        if let Err(err_msg) = run_unified_sync_task(
            state_bg.clone(),
            db,
            store,
            accounts,
            SyncMode::Smart,
            vec!["myactivity".to_string()],
        )
        .await
        {
            tracing::error!("MyActivity sync failed: {err_msg}");
            let err_progress = GeminiSyncProgress {
                phase: "error".to_string(),
                errors: 1,
                last_error: Some(err_msg),
                ..Default::default()
            };
            *state_bg.last_sync_progress.write().await = Some(err_progress.clone());
            let _ = state_bg.events_tx.send(ServerEvent::SyncProgress(err_progress));
        }
    });

    Ok(Json(initial))
}

#[derive(Debug, Serialize)]
pub struct ChatGptAuthStatusResponse {
    pub authenticated: bool,
    pub has_access_token: bool,
    pub email: Option<String>,
    pub label: Option<String>,
    pub source: Option<String>,
    pub updated_at: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SetChatGptAuthRequest {
    #[serde(default)]
    pub cookie_header: String,
    #[serde(default)]
    pub access_token: Option<String>,
    #[serde(default)]
    pub user_agent: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub struct StartChatGptSyncRequest {
    #[serde(default)]
    pub full_resync: bool,
}

#[derive(Debug, Deserialize)]
pub struct ImportChatGptJsonRequest {
    pub json_text: String,
}

#[derive(Debug, Serialize)]
pub struct ImportChatGptJsonResponse {
    pub imported: usize,
    pub skipped: usize,
    #[serde(default)]
    pub media_imported: usize,
}

pub async fn get_chatgpt_auth(
    State(state): State<AppState>,
) -> ApiResult<ChatGptAuthStatusResponse> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let session = load_chatgpt_session_file(&cache_dir);
    Ok(Json(match session {
        Some(s) => ChatGptAuthStatusResponse {
            authenticated: !s.cookie_header.is_empty() || s.access_token.is_some(),
            has_access_token: s.access_token.as_deref().is_some_and(|t| !t.is_empty()),
            email: s.email.clone(),
            label: Some(s.effective_label()),
            source: Some(s.source),
            updated_at: Some(s.updated_at),
        },
        None => ChatGptAuthStatusResponse {
            authenticated: false,
            has_access_token: false,
            email: None,
            label: None,
            source: None,
            updated_at: None,
        },
    }))
}

pub async fn set_chatgpt_auth(
    State(state): State<AppState>,
    Json(req): Json<SetChatGptAuthRequest>,
) -> ApiResult<ChatGptAuthStatusResponse> {
    let cookie = req.cookie_header.trim();
    let token = req
        .access_token
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if cookie.is_empty() && token.is_none() {
        return Err(api_err(
            StatusCode::BAD_REQUEST,
            "Укажите Cookie или accessToken от ChatGPT",
        ));
    }

    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    save_chatgpt_session_file(
        &cache_dir,
        cookie,
        token,
        req.user_agent.as_deref(),
        "manual",
    )
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;

    if let Ok(client) = ChatGptSyncClient::new(cookie, token, req.user_agent.as_deref())
        && let Ok(info) = client.fetch_session_info().await
    {
        let _ = update_chatgpt_session_identity(
            &cache_dir,
            info.email.as_deref(),
            info.email.as_deref().or(info.name.as_deref()),
        );
    }

    get_chatgpt_auth(State(state)).await
}

pub async fn logout_chatgpt(State(state): State<AppState>) -> ApiResult<serde_json::Value> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    remove_chatgpt_session_file(&cache_dir)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

pub async fn cancel_chatgpt_sync(
    State(state): State<AppState>,
) -> ApiResult<serde_json::Value> {
    state.sync_cancel.store(true, Ordering::Release);
    Ok(Json(serde_json::json!({ "cancelled": true })))
}

pub async fn start_chatgpt_sync(
    State(state): State<AppState>,
    payload: Option<Json<StartChatGptSyncRequest>>,
) -> ApiResult<GeminiSyncProgress> {
    let full_resync = payload.map(|p| p.0.full_resync).unwrap_or(false);
    if state.sync_in_progress.swap(true, Ordering::AcqRel) {
        return Err(api_err(
            StatusCode::CONFLICT,
            "Синхронизация уже выполняется",
        ));
    }
    state.sync_cancel.store(false, Ordering::Release);

    let (cache_dir, db, store) = {
        let rt = state.runtime.read().await;
        if let Some(w) = &rt.watcher {
            w.set_paused(true);
        }
        let store = match rt.store.clone() {
            Some(s) => s,
            None => {
                if let Some(w) = &rt.watcher {
                    w.set_paused(false);
                }
                state.sync_in_progress.store(false, Ordering::Release);
                return Err(api_err(
                    StatusCode::BAD_REQUEST,
                    "Archive directory not configured",
                ));
            }
        };
        (rt.local_cache_dir.clone(), rt.db.clone(), store)
    };

    let Some(session) = load_chatgpt_session_file(&cache_dir) else {
        if let Ok(rt) = state.runtime.try_read()
            && let Some(w) = &rt.watcher
        {
            w.set_paused(false);
        }
        state.sync_in_progress.store(false, Ordering::Release);
        return Err(api_err(
            StatusCode::PRECONDITION_FAILED,
            "Сессия ChatGPT не настроена",
        ));
    };

    let initial = GeminiSyncProgress {
        phase: "listing".to_string(),
        chat_title: Some("Загрузка списка чатов ChatGPT...".to_string()),
        provider: Some("chatgpt".to_string()),
        ..Default::default()
    };
    *state.last_sync_progress.write().await = Some(initial.clone());
    let _ = state
        .events_tx
        .send(ServerEvent::SyncProgress(initial.clone()));

    let state_bg = state.clone();
    tokio::spawn(async move {
        let _guard = SyncResetGuard {
            state: state_bg.clone(),
        };
        if let Err(err_msg) = run_chatgpt_sync_task(
            state_bg.clone(),
            db,
            store,
            session.cookie_header,
            session.access_token,
            session.user_agent,
            full_resync,
        )
        .await
        {
            tracing::error!("ChatGPT sync failed: {err_msg}");
            let err_progress = GeminiSyncProgress {
                phase: "error".to_string(),
                provider: Some("chatgpt".to_string()),
                errors: 1,
                last_error: Some(err_msg),
                ..Default::default()
            };
            *state_bg.last_sync_progress.write().await = Some(err_progress.clone());
            let _ = state_bg
                .events_tx
                .send(ServerEvent::SyncProgress(err_progress));
        }
    });

    Ok(Json(initial))
}

async fn run_chatgpt_sync_task(
    state: AppState,
    db: std::sync::Arc<connectome_index::IndexDb>,
    store: connectome_core::ArchiveStore,
    cookie_header: String,
    access_token: Option<String>,
    user_agent: Option<String>,
    full_resync: bool,
) -> Result<(), String> {
    let client = ChatGptSyncClient::new(&cookie_header, access_token.as_deref(), user_agent.as_deref())
        .map_err(|e| e.to_string())?;
    let token = client
        .resolve_access_token()
        .await
        .map_err(|e| e.to_string())?;
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let history_source = format!(
        "chatgpt:{}",
        load_chatgpt_session_file(&cache_dir)
            .map(|s| s.effective_label())
            .unwrap_or_default()
    );
    let early_stop_allowed =
        !full_resync && is_sync_history_complete(&cache_dir, store.root(), &history_source);
    let mut active_early_stop =
        early_stop_allowed.then(|| DeltaEarlyStop::new(DEFAULT_EARLY_STOP_THRESHOLD));
    let mut archived_early_stop = early_stop_allowed.then(|| DeltaEarlyStop::new(DEFAULT_EARLY_STOP_THRESHOLD));
    let existing_markers = if full_resync {
        HashMap::new()
    } else {
        db.get_chat_sync_markers().unwrap_or_default()
    };
    let chats = client
        .list_conversations_with_early_stop(&token, |is_archived, page_items| {
            let es = if is_archived {
                archived_early_stop.as_mut()
            } else {
                active_early_stop.as_mut()
            };
            let Some(es) = es else {
                return false;
            };
            for summary in page_items {
                let chat_id = format!("chatgpt_{}", summary.external_id);
                if let Some(marker) = existing_markers.get(&chat_id) {
                    let title_changed =
                        !summary.title.is_empty() && summary.title != marker.title;
                    let time_newer = chrono::DateTime::parse_from_rfc3339(&marker.updated_at)
                        .ok()
                        .is_none_or(|local_ts| {
                            summary.updated_at > local_ts.with_timezone(&chrono::Utc)
                        });
                    if es.observe(true, title_changed || time_newer) {
                        return true;
                    }
                } else {
                    es.observe(false, true);
                }
            }
            false
        })
        .await
        .map_err(|e| e.to_string())?;

    set_sync_history_complete(&cache_dir, store.root(), &history_source, false);

    let total = chats.len();
    let mut synced = 0usize;
    let mut changed_ids = Vec::new();
    let mut skipped = 0usize;
    let mut errors = 0usize;
    let mut last_error: Option<String> = None;

    // Fast O(1) filter against SQLite sync markers (avoids reading unchanged chat JSONs from disk).
    let mut to_fetch = Vec::new();
    for summary in &chats {
        let chat_id = format!("chatgpt_{}", summary.external_id);
        if !full_resync
            && let Some(marker) = existing_markers.get(&chat_id)
            && chrono::DateTime::parse_from_rfc3339(&marker.updated_at)
                .ok()
                .is_some_and(|local_ts| local_ts.with_timezone(&chrono::Utc) >= summary.updated_at)
        {
            skipped += 1;
            continue;
        }
        to_fetch.push(summary.clone());
    }

    const CHATGPT_CONCURRENCY: usize = 2;
    const CHATGPT_MEDIA_CONCURRENCY: usize = 2;
    let mut abort_remaining = false;
    let mut fetch_iter = to_fetch.into_iter();
    let mut join_set = tokio::task::JoinSet::new();
    let mut processed = skipped;

    let spawn_chatgpt = |join_set: &mut tokio::task::JoinSet<_>,
                         summary: connectome_core::ChatGptChatSummary| {
        let client_c = client.clone();
        let token_c = token.clone();
        let store_c = store.clone();
        join_set.spawn(async move {
            let chat_id = format!("chatgpt_{}", summary.external_id);
            let existing = store_c.read_chat(&chat_id).ok().flatten();
            if !full_resync
                && let Some(ref ex) = existing
                && ex.updated_at == summary.updated_at
            {
                return Ok::<(String, String, bool), (String, connectome_core::CoreError)>((
                    chat_id,
                    summary.title,
                    false,
                ));
            }
            let mut parsed = client_c
                .fetch_conversation(&token_c, &summary.external_id, Some(&summary.title))
                .await
                .map_err(|e| (summary.title.clone(), e))?;

            let mut to_download = Vec::new();
            for asset_ref in &parsed.asset_refs {
                if let Some(cached) = connectome_core::find_cached_local_attachment(
                    &store_c,
                    existing.as_ref(),
                    &asset_ref.node_id,
                    &asset_ref.file_id,
                ) && let Some(node) = parsed.document.nodes.get_mut(&asset_ref.node_id)
                {
                    node.attachments.push(cached);
                    continue;
                }
                to_download.push(asset_ref.clone());
            }

            if !to_download.is_empty() {
                let mut dl_iter = to_download.into_iter();
                let mut dl_set = tokio::task::JoinSet::new();
                let spawn_dl = |set: &mut tokio::task::JoinSet<_>,
                                aref: connectome_core::ChatGptAssetRef| {
                    let c = client_c.clone();
                    let tok = token_c.clone();
                    let st = store_c.clone();
                    set.spawn(async move {
                        let (bytes, mime, fname) = match c.download_asset(&tok, &aref.file_id).await {
                            Ok(v) => v,
                            Err(e) if ChatGptSyncClient::is_rate_limit_error(&e) => return Err(e),
                            Err(_) => return Ok(None),
                        };
                        let fallback_name = aref
                            .filename
                            .as_deref()
                            .or(fname.as_deref())
                            .unwrap_or(&aref.file_id);
                        let mut att = AttachmentRef {
                            id: aref.file_id.clone(),
                            sha256: String::new(),
                            filename: fallback_name.to_string(),
                            mime_type: mime.clone(),
                            size_bytes: 0,
                            relative_path: fallback_name.to_string(),
                        };
                        if store_downloaded_attachment(&st, &mut att, &bytes, mime).is_err() {
                            return Ok(None);
                        }
                        Ok(Some((aref.node_id, att)))
                    });
                };
                for _ in 0..CHATGPT_MEDIA_CONCURRENCY {
                    let Some(aref) = dl_iter.next() else { break };
                    spawn_dl(&mut dl_set, aref);
                }
                while let Some(res) = dl_set.join_next().await {
                    match res {
                        Ok(Ok(Some((node_id, att)))) => {
                            if let Some(node) = parsed.document.nodes.get_mut(&node_id) {
                                node.attachments.push(att);
                            }
                        }
                        Ok(Err(e)) => {
                            dl_set.abort_all();
                            return Err((summary.title.clone(), e));
                        }
                        _ => {}
                    }
                    if let Some(aref) = dl_iter.next() {
                        spawn_dl(&mut dl_set, aref);
                    }
                }
            }

            if !parsed.asset_refs.is_empty() {
                let _ = parsed.document.refresh_content_hash();
            }

            if let Some(ref ex) = existing
                && chat_matches_local_with_cached_media(ex, &parsed.document, &store_c)
            {
                return Ok((chat_id, summary.title, false));
            }

            store_c
                .write_chat(&parsed.document)
                .map_err(|e| (summary.title.clone(), e))?;
            Ok((chat_id, summary.title, true))
        });
    };

    for _ in 0..CHATGPT_CONCURRENCY {
        if state.sync_cancel.load(Ordering::Acquire) {
            break;
        }
        let Some(summary) = fetch_iter.next() else {
            break;
        };
        spawn_chatgpt(&mut join_set, summary);
    }

    let mut tick = tokio::time::interval(std::time::Duration::from_secs(1));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        if join_set.is_empty() {
            break;
        }
        let res = tokio::select! {
            maybe_res = join_set.join_next() => match maybe_res {
                Some(r) => r,
                None => break,
            },
            _ = tick.tick() => {
                if state.sync_cancel.load(Ordering::Acquire) {
                    join_set.abort_all();
                    break;
                }
                if let Some(wait_secs) = client.cooldown_remaining_secs() {
                    let prog = GeminiSyncProgress {
                        phase: "syncing".to_string(),
                        current: processed.min(total),
                        total,
                        imported: synced,
                        skipped,
                        errors,
                        chat_title: Some(format!(
                            "Ожидание лимита ChatGPT (~{wait_secs} с, интервал {} мс)...",
                            client.current_request_interval_ms()
                        )),
                        last_error: last_error.clone(),
                        provider: Some("chatgpt".to_string()),
                        ..Default::default()
                    };
                    *state.last_sync_progress.write().await = Some(prog.clone());
                    let _ = state.events_tx.send(ServerEvent::SyncProgress(prog));
                }
                continue;
            }
        };

        processed += 1;
        let mut last_title = None;
        match res {
            Ok(Ok((chat_id, title, wrote))) => {
                last_title = Some(title);
                if wrote {
                    synced += 1;
                    changed_ids.push(chat_id);
                } else {
                    skipped += 1;
                }
            }
            Ok(Err((title, err))) => {
                errors += 1;
                last_title = Some(title);
                if matches!(err, connectome_core::CoreError::Auth(_))
                    || ChatGptSyncClient::is_rate_limit_error(&err)
                {
                    abort_remaining = true;
                }
                last_error = Some(err.to_string());
            }
            Err(join_err) => {
                errors += 1;
                last_error = Some(join_err.to_string());
            }
        }

        let prog = GeminiSyncProgress {
            phase: "syncing".to_string(),
            current: processed.min(total),
            total,
            imported: synced,
            skipped,
            errors,
            chat_title: last_title,
            last_error: last_error.clone(),
            provider: Some("chatgpt".to_string()),
            ..Default::default()
        };
        *state.last_sync_progress.write().await = Some(prog.clone());
        let _ = state.events_tx.send(ServerEvent::SyncProgress(prog));

        if abort_remaining || state.sync_cancel.load(Ordering::Acquire) {
            join_set.abort_all();
            break;
        }
        if let Some(summary) = fetch_iter.next() {
            spawn_chatgpt(&mut join_set, summary);
        }
    }

    if errors == 0 && !state.sync_cancel.load(Ordering::Acquire) {
        set_sync_history_complete(&cache_dir, store.root(), &history_source, true);
    }

    if synced > 0 {
        let store_clone = store.clone();
        let db_clone = db.clone();
        let _ =
            tokio::task::spawn_blocking(move || sync_from_archive(&db_clone, &store_clone)).await;
        spawn_auto_process(&state, db, store, changed_ids);
    }

    let done_phase = if state.sync_cancel.load(Ordering::Acquire) {
        "cancelled"
    } else {
        "done"
    };
    let done = GeminiSyncProgress {
        phase: done_phase.to_string(),
        current: total,
        total,
        imported: synced,
        skipped,
        errors,
        chat_title: None,
        last_error,
        provider: Some("chatgpt".to_string()),
        ..Default::default()
    };
    *state.last_sync_progress.write().await = Some(done.clone());
    let _ = state.events_tx.send(ServerEvent::SyncProgress(done));

    Ok(())
}

pub async fn import_chatgpt_json(
    State(state): State<AppState>,
    Json(req): Json<ImportChatGptJsonRequest>,
) -> ApiResult<ImportChatGptJsonResponse> {
    let raw: serde_json::Value = serde_json::from_str(&req.json_text)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, format!("Некорректный JSON: {e}")))?;
    let parsed_list = parse_chatgpt_conversations_export(&raw)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;

    let (db, store) = {
        let rt = state.runtime.read().await;
        if let Some(w) = &rt.watcher {
            w.set_paused(true);
        }
        let store = match rt.store.clone() {
            Some(s) => s,
            None => {
                if let Some(w) = &rt.watcher {
                    w.set_paused(false);
                }
                return Err(api_err(
                    StatusCode::BAD_REQUEST,
                    "Archive directory not configured",
                ));
            }
        };
        (rt.db.clone(), store)
    };

    let mut imported = 0usize;
    let mut skipped = 0usize;
    // A failed write must still index the saved chats and resume the watcher below.
    let mut write_error: Option<String> = None;
    for parsed in parsed_list {
        if let Ok(Some(ex)) = store.read_chat(&parsed.document.id)
            && chat_matches_local_with_cached_media(&ex, &parsed.document, &store)
        {
            skipped += 1;
            continue;
        }
        if let Err(e) = store.write_chat(&parsed.document) {
            write_error = Some(e.to_string());
            break;
        }
        imported += 1;
    }

    if imported > 0 {
        let store_clone = store.clone();
        let db_clone = db.clone();
        let _ =
            tokio::task::spawn_blocking(move || sync_from_archive(&db_clone, &store_clone)).await;
    }

    if let Some(w) = &state.runtime.read().await.watcher {
        w.set_paused(false);
    }
    if let Some(e) = write_error {
        return Err(api_err(StatusCode::INTERNAL_SERVER_ERROR, e));
    }

    Ok(Json(ImportChatGptJsonResponse {
        imported,
        skipped,
        media_imported: 0,
    }))
}

pub async fn import_chatgpt_zip(
    State(state): State<AppState>,
    body: axum::body::Body,
) -> ApiResult<ImportChatGptJsonResponse> {
    use futures_util::StreamExt;
    use tokio::io::AsyncWriteExt;

    const MAX_ZIP_UPLOAD_BYTES: u64 = 2 * 1024 * 1024 * 1024; // 2 GiB

    let (db, store, local_cache_dir) = {
        let rt = state.runtime.read().await;
        if let Some(w) = &rt.watcher {
            w.set_paused(true);
        }
        let store = match rt.store.clone() {
            Some(s) => s,
            None => {
                if let Some(w) = &rt.watcher {
                    w.set_paused(false);
                }
                return Err(api_err(
                    StatusCode::BAD_REQUEST,
                    "Archive directory not configured",
                ));
            }
        };
        (rt.db.clone(), store, rt.local_cache_dir.clone())
    };

    let tmp_path = local_cache_dir.join(format!(
        "chatgpt-import-{}-{}.zip",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
    ));
    let _ = tokio::fs::create_dir_all(&local_cache_dir).await;

    let write_res: Result<(), (StatusCode, String)> = async {
        let mut file = tokio::fs::File::create(&tmp_path)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        let mut stream = body.into_data_stream();
        let mut total_bytes = 0u64;
        while let Some(chunk) = stream.next().await {
            let bytes = chunk.map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
            total_bytes = total_bytes.saturating_add(bytes.len() as u64);
            if total_bytes > MAX_ZIP_UPLOAD_BYTES {
                return Err((
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "ZIP-файл превышает лимит 2 ГБ".to_string(),
                ));
            }
            file.write_all(&bytes)
                .await
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        }
        file.flush()
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        if total_bytes == 0 {
            return Err((
                StatusCode::BAD_REQUEST,
                "Получен пустой ZIP-файл".to_string(),
            ));
        }
        Ok(())
    }
    .await;

    if let Err((status, msg)) = write_res {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        if let Some(w) = &state.runtime.read().await.watcher {
            w.set_paused(false);
        }
        return Err(api_err(status, msg));
    }

    let tmp_for_import = tmp_path.clone();
    let store_for_import = store.clone();
    let report_res = tokio::task::spawn_blocking(move || {
        connectome_core::import_chatgpt_zip_file(&tmp_for_import, &store_for_import)
    })
    .await;
    let _ = tokio::fs::remove_file(&tmp_path).await;

    let report = match report_res {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => {
            if let Some(w) = &state.runtime.read().await.watcher {
                w.set_paused(false);
            }
            return Err(api_err(StatusCode::BAD_REQUEST, e.to_string()));
        }
        Err(e) => {
            if let Some(w) = &state.runtime.read().await.watcher {
                w.set_paused(false);
            }
            return Err(api_err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Ошибка потока импорта ZIP: {e}"),
            ));
        }
    };

    if report.imported > 0 {
        let store_clone = store.clone();
        let db_clone = db.clone();
        let _ =
            tokio::task::spawn_blocking(move || sync_from_archive(&db_clone, &store_clone)).await;
    }

    if let Some(w) = &state.runtime.read().await.watcher {
        w.set_paused(false);
    }

    Ok(Json(ImportChatGptJsonResponse {
        imported: report.imported,
        skipped: report.skipped,
        media_imported: report.media_imported,
    }))
}

async fn import_generic_docs(
    state: AppState,
    docs: Vec<connectome_core::ChatDocument>,
) -> ApiResult<ImportChatGptJsonResponse> {
    let (db, store) = {
        let rt = state.runtime.read().await;
        if let Some(w) = &rt.watcher {
            w.set_paused(true);
        }
        let store = match rt.store.clone() {
            Some(s) => s,
            None => {
                if let Some(w) = &rt.watcher {
                    w.set_paused(false);
                }
                return Err(api_err(
                    StatusCode::BAD_REQUEST,
                    "Archive directory not configured",
                ));
            }
        };
        (rt.db.clone(), store)
    };

    let mut imported = 0usize;
    let mut skipped = 0usize;
    // A failed write must still index the saved chats and resume the watcher below.
    let mut write_error: Option<String> = None;
    for doc in docs {
        if let Ok(Some(ex)) = store.read_chat(&doc.id)
            && ex.content_hash == doc.content_hash
        {
            skipped += 1;
            continue;
        }
        if let Err(e) = store.write_chat(&doc) {
            write_error = Some(e.to_string());
            break;
        }
        imported += 1;
    }

    if imported > 0 {
        let store_clone = store.clone();
        let db_clone = db.clone();
        let _ =
            tokio::task::spawn_blocking(move || sync_from_archive(&db_clone, &store_clone)).await;
    }

    if let Some(w) = &state.runtime.read().await.watcher {
        w.set_paused(false);
    }
    if let Some(e) = write_error {
        return Err(api_err(StatusCode::INTERNAL_SERVER_ERROR, e));
    }

    Ok(Json(ImportChatGptJsonResponse {
        imported,
        skipped,
        media_imported: 0,
    }))
}

pub async fn import_deepseek_json(
    State(state): State<AppState>,
    Json(req): Json<ImportChatGptJsonRequest>,
) -> ApiResult<ImportChatGptJsonResponse> {
    let raw: serde_json::Value = serde_json::from_str(&req.json_text)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, format!("Некорректный JSON: {e}")))?;
    let docs = connectome_core::parse_deepseek_export(&raw)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    import_generic_docs(state, docs).await
}

pub async fn import_perplexity_json(
    State(state): State<AppState>,
    Json(req): Json<ImportChatGptJsonRequest>,
) -> ApiResult<ImportChatGptJsonResponse> {
    let raw: serde_json::Value = serde_json::from_str(&req.json_text)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, format!("Некорректный JSON: {e}")))?;
    let docs = connectome_core::parse_perplexity_export(&raw)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    import_generic_docs(state, docs).await
}

pub async fn import_grok_json(
    State(state): State<AppState>,
    Json(req): Json<ImportChatGptJsonRequest>,
) -> ApiResult<ImportChatGptJsonResponse> {
    let raw: serde_json::Value = serde_json::from_str(&req.json_text)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, format!("Некорректный JSON: {e}")))?;
    let docs = connectome_core::parse_grok_export(&raw)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?
        .into_iter()
        .map(|p| p.document)
        .collect();
    import_generic_docs(state, docs).await
}

pub async fn import_grok_zip(
    State(state): State<AppState>,
    body: axum::body::Body,
) -> ApiResult<ImportChatGptJsonResponse> {
    use futures_util::StreamExt;
    use tokio::io::AsyncWriteExt;

    const MAX_ZIP_UPLOAD_BYTES: u64 = 2 * 1024 * 1024 * 1024; // 2 GiB

    let (db, store, local_cache_dir) = {
        let rt = state.runtime.read().await;
        if let Some(w) = &rt.watcher {
            w.set_paused(true);
        }
        let store = match rt.store.clone() {
            Some(s) => s,
            None => {
                if let Some(w) = &rt.watcher {
                    w.set_paused(false);
                }
                return Err(api_err(
                    StatusCode::BAD_REQUEST,
                    "Archive directory not configured",
                ));
            }
        };
        (rt.db.clone(), store, rt.local_cache_dir.clone())
    };

    let tmp_path = local_cache_dir.join(format!(
        "grok-import-{}-{}.zip",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
    ));
    let _ = tokio::fs::create_dir_all(&local_cache_dir).await;

    let write_res: Result<(), (StatusCode, String)> = async {
        let mut file = tokio::fs::File::create(&tmp_path)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        let mut stream = body.into_data_stream();
        let mut total_bytes = 0u64;
        while let Some(chunk) = stream.next().await {
            let bytes = chunk.map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
            total_bytes = total_bytes.saturating_add(bytes.len() as u64);
            if total_bytes > MAX_ZIP_UPLOAD_BYTES {
                return Err((
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "ZIP-файл превышает лимит 2 ГБ".to_string(),
                ));
            }
            file.write_all(&bytes)
                .await
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        }
        file.flush()
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        if total_bytes == 0 {
            return Err((
                StatusCode::BAD_REQUEST,
                "Получен пустой ZIP-файл".to_string(),
            ));
        }
        Ok(())
    }
    .await;

    if let Err((status, msg)) = write_res {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        if let Some(w) = &state.runtime.read().await.watcher {
            w.set_paused(false);
        }
        return Err(api_err(status, msg));
    }

    let tmp_for_import = tmp_path.clone();
    let store_for_import = store.clone();
    let report_res = tokio::task::spawn_blocking(move || {
        connectome_core::import_grok_zip_file(&tmp_for_import, &store_for_import)
    })
    .await;
    let _ = tokio::fs::remove_file(&tmp_path).await;

    let report = match report_res {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => {
            if let Some(w) = &state.runtime.read().await.watcher {
                w.set_paused(false);
            }
            return Err(api_err(StatusCode::BAD_REQUEST, e.to_string()));
        }
        Err(e) => {
            if let Some(w) = &state.runtime.read().await.watcher {
                w.set_paused(false);
            }
            return Err(api_err(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Ошибка потока импорта ZIP: {e}"),
            ));
        }
    };

    if report.imported > 0 {
        let store_clone = store.clone();
        let db_clone = db.clone();
        let _ =
            tokio::task::spawn_blocking(move || sync_from_archive(&db_clone, &store_clone)).await;
    }

    if let Some(w) = &state.runtime.read().await.watcher {
        w.set_paused(false);
    }

    Ok(Json(ImportChatGptJsonResponse {
        imported: report.imported,
        skipped: report.skipped,
        media_imported: report.media_imported,
    }))
}

pub async fn get_providers(State(state): State<AppState>) -> ApiResult<ProvidersSnapshot> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    Ok(Json(build_providers_snapshot(&cache_dir)))
}

pub async fn get_providers_health(
    State(state): State<AppState>,
) -> ApiResult<Vec<AccountHealthStatus>> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    Ok(Json(check_all_accounts_health(&cache_dir).await))
}

pub async fn start_provider_sync(
    axum::extract::Path(provider): axum::extract::Path<String>,
    State(state): State<AppState>,
    payload: Option<Json<StartSyncRequest>>,
) -> ApiResult<GeminiSyncProgress> {
    match provider.to_ascii_lowercase().as_str() {
        "gemini" | "myactivity" => start_gemini_sync(State(state), payload).await,
        "chatgpt" => {
            let full = payload.map(|p| p.0.full_resync).unwrap_or(false);
            start_chatgpt_sync(State(state), Some(Json(StartChatGptSyncRequest { full_resync: full }))).await
        }
        "antigravity" => {
            let full = payload.map(|p| p.0.full_resync).unwrap_or(false);
            start_antigravity_sync(
                State(state),
                Some(Json(StartChatGptSyncRequest { full_resync: full })),
            )
            .await
        }
        "deepseek" => {
            let full = payload.map(|p| p.0.full_resync).unwrap_or(false);
            crate::routes::sync_ext::start_deepseek_sync(
                State(state),
                Some(Json(crate::routes::sync_ext::StartProviderExtSyncRequest { full_resync: full })),
            )
            .await
        }
        "perplexity" => {
            let full = payload.map(|p| p.0.full_resync).unwrap_or(false);
            crate::routes::sync_ext::start_perplexity_sync(
                State(state),
                Some(Json(crate::routes::sync_ext::StartProviderExtSyncRequest { full_resync: full })),
            )
            .await
        }
        "grok" => {
            let full = payload.map(|p| p.0.full_resync).unwrap_or(false);
            crate::routes::sync_ext::start_grok_sync(
                State(state),
                Some(Json(crate::routes::sync_ext::StartProviderExtSyncRequest { full_resync: full })),
            )
            .await
        }
        other => Err(api_err(
            StatusCode::BAD_REQUEST,
            format!("Провайдер '{other}' пока не поддерживает онлайн-синхронизацию"),
        )),
    }
}

pub async fn start_antigravity_sync(
    State(state): State<AppState>,
    payload: Option<Json<StartChatGptSyncRequest>>,
) -> ApiResult<GeminiSyncProgress> {
    let full_resync = payload.map(|p| p.0.full_resync).unwrap_or(false);
    if state.sync_in_progress.swap(true, Ordering::AcqRel) {
        return Err(api_err(
            StatusCode::CONFLICT,
            "Синхронизация уже выполняется",
        ));
    }
    state.sync_cancel.store(false, Ordering::Release);

    let (db, store) = {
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
        (rt.db.clone(), store)
    };

    let Some(ag_dir) = connectome_core::default_antigravity_dir() else {
        if let Ok(rt) = state.runtime.try_read()
            && let Some(w) = &rt.watcher
        {
            w.set_paused(false);
        }
        state.sync_in_progress.store(false, Ordering::Release);
        return Err(api_err(
            StatusCode::NOT_FOUND,
            "Папка Antigravity (~/.gemini/antigravity) не найдена",
        ));
    };

    let initial = GeminiSyncProgress {
        phase: "syncing".to_string(),
        chat_title: Some("Чтение локального архива Antigravity...".to_string()),
        provider: Some("antigravity".to_string()),
        ..Default::default()
    };
    *state.last_sync_progress.write().await = Some(initial.clone());
    let _ = state
        .events_tx
        .send(ServerEvent::SyncProgress(initial.clone()));

    let state_bg = state.clone();
    tokio::spawn(async move {
        let _guard = SyncResetGuard {
            state: state_bg.clone(),
        };
        let done = run_antigravity_sync_task(&state_bg, db, store, ag_dir, full_resync).await;
        *state_bg.last_sync_progress.write().await = Some(done.clone());
        let _ = state_bg
            .events_tx
            .send(ServerEvent::SyncProgress(done));
    });

    Ok(Json(initial))
}

async fn run_antigravity_sync_task(
    state: &AppState,
    db: std::sync::Arc<connectome_index::IndexDb>,
    store: connectome_core::ArchiveStore,
    ag_dir: std::path::PathBuf,
    full_resync: bool,
) -> GeminiSyncProgress {
    let store_c = store.clone();
    let db_c = db.clone();
    let res = tokio::task::spawn_blocking(move || {
        let summaries = connectome_index::read_antigravity_summaries_readonly(&ag_dir)
            .unwrap_or_else(|err| {
                tracing::warn!("Antigravity summaries DB read skipped: {err}");
                HashMap::new()
            });
        let report =
            connectome_core::sync_antigravity_archive(&ag_dir, &store_c, &summaries, full_resync)?;
        if !report.updated_chat_ids.is_empty() {
            let _ = sync_from_archive(&db_c, &store_c);
            let _ = rebuild_graph_edges(&db_c, &store_c, &GraphConfig::default());
        }
        Ok::<_, connectome_core::CoreError>(report)
    })
    .await;

    match res {
        Ok(Ok(report)) => {
            if !report.updated_chat_ids.is_empty() {
                spawn_auto_process(state, db, store, report.updated_chat_ids.clone());
                let _ = state.events_tx.send(ServerEvent::ArchiveUpdated(
                    connectome_index::IndexUpdateEvent {
                        updated_chat_ids: report.updated_chat_ids.clone(),
                        removed_chat_ids: Vec::new(),
                        updated_annotation_chat_ids: Vec::new(),
                    },
                ));
            }
            GeminiSyncProgress {
                phase: "done".to_string(),
                current: report.total_found,
                total: report.total_found,
                imported: report.imported,
                updated: report.updated,
                skipped: report.skipped,
                errors: report.errors,
                provider: Some("antigravity".to_string()),
                last_error: report.last_error,
                ..Default::default()
            }
        }
        Ok(Err(e)) => GeminiSyncProgress {
            phase: "error".to_string(),
            errors: 1,
            provider: Some("antigravity".to_string()),
            last_error: Some(e.to_string()),
            ..Default::default()
        },
        Err(e) => GeminiSyncProgress {
            phase: "error".to_string(),
            errors: 1,
            provider: Some("antigravity".to_string()),
            last_error: Some(e.to_string()),
            ..Default::default()
        },
    }
}

pub async fn cancel_provider_sync(
    axum::extract::Path(provider): axum::extract::Path<String>,
    State(state): State<AppState>,
) -> ApiResult<serde_json::Value> {
    let _ = provider;
    state.sync_cancel.store(true, Ordering::Release);
    Ok(Json(serde_json::json!({ "cancelled": true })))
}

pub async fn get_auto_sync_status(State(state): State<AppState>) -> ApiResult<AutoSyncStatus> {
    Ok(Json(state.auto_sync_status.read().await.clone()))
}

pub async fn save_auto_sync_config_route(
    State(state): State<AppState>,
    Json(cfg): Json<AutoSyncConfig>,
) -> ApiResult<AutoSyncStatus> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let saved = save_auto_sync_config(&cache_dir, &cfg)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let mut status = state.auto_sync_status.write().await;
    status.enabled = saved.enabled;
    status.interval_minutes = saved.interval_minutes;
    status.sync_gemini = saved.sync_gemini;
    status.sync_chatgpt = saved.sync_chatgpt;
    status.sync_antigravity = saved.sync_antigravity;
    status.sync_deepseek = saved.sync_deepseek;
    status.sync_perplexity = saved.sync_perplexity;
    status.sync_grok = saved.sync_grok;
    // Re-enabling or updating config clears any previous auto-pause so the user can resume cleanly.
    if saved.enabled {
        status.paused_reason = None;
        status.consecutive_errors = 0;
        status.next_run_at = Some(
            (chrono::Utc::now() + chrono::Duration::minutes(saved.interval_minutes as i64))
                .to_rfc3339(),
        );
    } else {
        status.next_run_at = None;
    }
    let snapshot = status.clone();
    drop(status);
    state.auto_sync_notify.notify_waiters();
    Ok(Json(snapshot))
}

pub async fn trigger_auto_sync_now(State(state): State<AppState>) -> ApiResult<AutoSyncStatus> {
    {
        let mut status = state.auto_sync_status.write().await;
        status.paused_reason = None;
        status.consecutive_errors = 0;
    }
    // Wake the scheduler: it sleeps indefinitely while auto-sync is paused.
    state.auto_sync_notify.notify_waiters();
    let state_bg = state.clone();
    tokio::spawn(async move {
        let _ = run_auto_sync_cycle(&state_bg, true).await;
    });
    Ok(Json(state.auto_sync_status.read().await.clone()))
}

pub fn spawn_auto_sync_scheduler(state: AppState) {
    tokio::spawn(async move {
        loop {
            // Created before reading the status so that a change made in between is not missed.
            let notified = state.auto_sync_notify.notified();
            let (enabled, interval_minutes, paused) = {
                let s = state.auto_sync_status.read().await;
                (s.enabled, s.interval_minutes.clamp(1, 1440), s.paused_reason.is_some())
            };

            if !enabled || paused {
                if !enabled {
                    state.auto_sync_status.write().await.next_run_at = None;
                }
                notified.await;
                continue;
            }

            let wait = std::time::Duration::from_secs(interval_minutes * 60);
            state.auto_sync_status.write().await.next_run_at = Some(
                (chrono::Utc::now() + chrono::Duration::minutes(interval_minutes as i64))
                    .to_rfc3339(),
            );

            tokio::select! {
                _ = tokio::time::sleep(wait) => {
                    let _ = run_auto_sync_cycle(&state, false).await;
                }
                _ = notified => {
                    // Config changed; re-evaluate loop immediately.
                }
            }
        }
    });
}

/// `manual` runs ("check now") are allowed while scheduled auto-sync is disabled.
async fn run_auto_sync_cycle(state: &AppState, manual: bool) -> Result<(), String> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let cfg = load_auto_sync_config(&cache_dir);
    if !manual && !cfg.enabled {
        return Ok(());
    }
    if state
        .sync_in_progress
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        return Ok(());
    }
    state.sync_cancel.store(false, Ordering::Release);

    let (db, store) = {
        let rt = state.runtime.read().await;
        if let Some(w) = &rt.watcher {
            w.set_paused(true);
        }
        let Some(store) = rt.store.clone() else {
            if let Some(w) = &rt.watcher {
                w.set_paused(false);
            }
            state.sync_in_progress.store(false, Ordering::Release);
            return Ok(());
        };
        (rt.db.clone(), store)
    };
    let _guard = SyncResetGuard {
        state: state.clone(),
    };

    {
        let mut s = state.auto_sync_status.write().await;
        s.running = true;
        s.last_run_at = Some(chrono::Utc::now().to_rfc3339());
    }

    let mut summary_parts = Vec::new();
    let mut pause_err: Option<String> = None;
    let mut any_err: Option<String> = None;

    if cfg.sync_gemini {
        let accounts = collect_sync_accounts(&cache_dir);
        if !accounts.is_empty() {
            match run_unified_sync_task(
                state.clone(),
                db.clone(),
                store.clone(),
                accounts,
                SyncMode::Smart,
                vec!["gemini".to_string()],
            )
            .await
            {
                Ok(()) => {
                    if let Some(prog) = state.last_sync_progress.read().await.clone() {
                        if let Some(err) = prog.last_error
                            && is_auto_pause_error(&err)
                        {
                            pause_err = Some(err);
                        }
                        summary_parts.push(format!("Gemini: +{} / ↻{}", prog.imported, prog.updated));
                    }
                }
                Err(e) => {
                    if is_auto_pause_error(&e) {
                        pause_err = Some(e.clone());
                    }
                    any_err = Some(e);
                }
            }
        }
    }

    if cfg.sync_chatgpt
        && pause_err.is_none()
        && !state.sync_cancel.load(Ordering::Relaxed)
    {
        for session in connectome_core::collect_provider_sync_accounts(&cache_dir, "chatgpt") {
            if pause_err.is_some() || state.sync_cancel.load(Ordering::Relaxed) {
                break;
            }
            match run_chatgpt_sync_task(
                state.clone(),
                db.clone(),
                store.clone(),
                session.cookie_header,
                session.token,
                session.user_agent,
                false,
            )
            .await
            {
                Ok(()) => {
                    if let Some(prog) = state.last_sync_progress.read().await.clone() {
                        if let Some(err) = prog.last_error
                            && is_auto_pause_error(&err)
                        {
                            pause_err = Some(err);
                        }
                        summary_parts.push(format!("ChatGPT ({}): +{}", session.label, prog.imported));
                    }
                }
                Err(e) => {
                    if is_auto_pause_error(&e) {
                        pause_err = Some(e.clone());
                    }
                    any_err = Some(e);
                }
            }
        }
    }

    if cfg.sync_antigravity
        && pause_err.is_none()
        && !state.sync_cancel.load(Ordering::Relaxed)
        && let Some(ag_dir) = connectome_core::default_antigravity_dir()
    {
        let prog = run_antigravity_sync_task(state, db.clone(), store.clone(), ag_dir, false).await;
        summary_parts.push(format!("Antigravity: +{} / ↻{}", prog.imported, prog.updated));
        if let Some(err) = prog.last_error {
            any_err = Some(err);
        }
    }

    if cfg.sync_deepseek
        && pause_err.is_none()
        && !state.sync_cancel.load(Ordering::Relaxed)
    {
        for ds in connectome_core::collect_provider_sync_accounts(&cache_dir, "deepseek") {
            if pause_err.is_some() || state.sync_cancel.load(Ordering::Relaxed) {
                break;
            }
            match crate::routes::sync_ext::run_deepseek_sync_task(
                &state,
                &cache_dir,
                db.clone(),
                store.clone(),
                ds.cookie_header,
                ds.token,
                ds.user_agent,
                false,
            )
            .await
            {
                Ok(()) => {
                    if let Some(prog) = state.last_sync_progress.read().await.clone() {
                        if let Some(err) = prog.last_error
                            && is_auto_pause_error(&err)
                        {
                            pause_err = Some(err);
                        }
                        summary_parts.push(format!(
                            "DeepSeek ({}): +{} / ↻{}",
                            ds.label, prog.imported, prog.updated
                        ));
                    }
                }
                Err(e) => {
                    if is_auto_pause_error(&e) {
                        pause_err = Some(e.clone());
                    }
                    any_err = Some(e);
                }
            }
        }
    }

    if cfg.sync_perplexity
        && pause_err.is_none()
        && !state.sync_cancel.load(Ordering::Relaxed)
    {
        for px in connectome_core::collect_provider_sync_accounts(&cache_dir, "perplexity") {
            if pause_err.is_some() || state.sync_cancel.load(Ordering::Relaxed) {
                break;
            }
            match crate::routes::sync_ext::run_perplexity_sync_task(
                &state,
                &cache_dir,
                db.clone(),
                store.clone(),
                px.cookie_header,
                px.user_agent,
                false,
            )
            .await
            {
                Ok(()) => {
                    if let Some(prog) = state.last_sync_progress.read().await.clone() {
                        if let Some(err) = prog.last_error
                            && is_auto_pause_error(&err)
                        {
                            pause_err = Some(err);
                        }
                        summary_parts.push(format!(
                            "Perplexity ({}): +{} / ↻{}",
                            px.label, prog.imported, prog.updated
                        ));
                    }
                }
                Err(e) => {
                    if is_auto_pause_error(&e) {
                        pause_err = Some(e.clone());
                    }
                    any_err = Some(e);
                }
            }
        }
    }

    if cfg.sync_grok
        && pause_err.is_none()
        && !state.sync_cancel.load(Ordering::Relaxed)
    {
        for gk in connectome_core::collect_provider_sync_accounts(&cache_dir, "grok") {
            if pause_err.is_some() || state.sync_cancel.load(Ordering::Relaxed) {
                break;
            }
            match crate::routes::sync_ext::run_grok_sync_task(
                &state,
                &cache_dir,
                db.clone(),
                store.clone(),
                gk.cookie_header,
                gk.user_agent,
                false,
            )
            .await
            {
                Ok(()) => {
                    if let Some(prog) = state.last_sync_progress.read().await.clone() {
                        if let Some(err) = prog.last_error
                            && is_auto_pause_error(&err)
                        {
                            pause_err = Some(err);
                        }
                        summary_parts.push(format!(
                            "Grok ({}): +{} / ↻{}",
                            gk.label, prog.imported, prog.updated
                        ));
                    }
                }
                Err(e) => {
                    if is_auto_pause_error(&e) {
                        pause_err = Some(e.clone());
                    }
                    any_err = Some(e);
                }
            }
        }
    }

    let mut s = state.auto_sync_status.write().await;
    s.running = false;
    if let Some(err) = pause_err {
        s.paused_reason = Some(err.clone());
        s.last_result = Some(format!("Авто-пауза: {err}"));
        s.consecutive_errors = s.consecutive_errors.saturating_add(1);
        s.next_run_at = None;
        // After a manual run the scheduler may be waiting for its next tick; make it re-check.
        state.auto_sync_notify.notify_waiters();
    } else if let Some(err) = any_err {
        s.last_result = Some(format!("Ошибка: {err}"));
        s.consecutive_errors = s.consecutive_errors.saturating_add(1);
    } else {
        s.consecutive_errors = 0;
        s.last_result = if summary_parts.is_empty() {
            Some("Нет подключённых источников для авто-синка".to_string())
        } else {
            Some(summary_parts.join(" · "))
        };
    }

    Ok(())
}
