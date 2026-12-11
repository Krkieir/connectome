use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::atomic::Ordering;

use axum::extract::State;
use axum::http::StatusCode;
use axum::Json;
use connectome_core::{
    GeminiIndexMap, GeminiSyncClient, MyActivityClient, myactivity_entry_to_chat_document,
};
use connectome_index::{GraphConfig, rebuild_graph_edges, sync_from_archive};
use serde::{Deserialize, Serialize};

use crate::routes::api::{ApiResult, api_err};
use crate::state::{AppState, GeminiSyncProgress, ServerEvent};

#[derive(Debug, Serialize, Deserialize)]
struct GeminiSessionFile {
    cookie_header: String,
    source: String,
    saved_at: String,
}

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

#[derive(Debug, Clone, Serialize, Deserialize)]
struct GoogleAccountRecord {
    id: String,
    label: String,
    source: String,
    cookie_header: String,
    #[serde(default)]
    myactivity_cookie_header: Option<String>,
    updated_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct GoogleAccountsStore {
    active_account_id: Option<String>,
    accounts: Vec<GoogleAccountRecord>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GoogleAccountSummary {
    pub id: String,
    pub label: String,
    pub source: String,
    pub has_myactivity: bool,
    pub is_active: bool,
    pub updated_at: String,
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

fn load_gemini_session(local_cache_dir: &Path) -> Option<GeminiSessionFile> {
    let p = local_cache_dir.join("gemini_session.json");
    let bytes = fs::read(p).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn save_gemini_session(
    local_cache_dir: &Path,
    cookie_header: &str,
    source: &str,
) -> Result<(), String> {
    fs::create_dir_all(local_cache_dir).map_err(|e| e.to_string())?;
    let p = local_cache_dir.join("gemini_session.json");
    let data = GeminiSessionFile {
        cookie_header: cookie_header.to_string(),
        source: source.to_string(),
        saved_at: chrono::Utc::now().to_rfc3339(),
    };
    let json = serde_json::to_vec_pretty(&data).map_err(|e| e.to_string())?;
    connectome_core::write_atomic(&p, &json).map_err(|e| e.to_string())
}

pub async fn get_gemini_auth(State(state): State<AppState>) -> ApiResult<GeminiAuthStatusResponse> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let session = load_gemini_session(&cache_dir);
    Ok(Json(GeminiAuthStatusResponse {
        authenticated: session.is_some(),
        source: session.map(|s| s.source),
        has_webview_cookies: false,
    }))
}

fn load_google_accounts(local_cache_dir: &Path) -> GoogleAccountsStore {
    let path = local_cache_dir.join("google_accounts.json");
    if let Ok(bytes) = fs::read(&path)
        && let Ok(store) = serde_json::from_slice::<GoogleAccountsStore>(&bytes)
    {
        return store;
    }
    let mut store = GoogleAccountsStore::default();
    if let Some(legacy) = load_gemini_session(local_cache_dir) {
        store.accounts.push(GoogleAccountRecord {
            id: "acc_1".to_string(),
            label: "Аккаунт 1".to_string(),
            source: legacy.source,
            cookie_header: legacy.cookie_header,
            myactivity_cookie_header: None,
            updated_at: legacy.saved_at,
        });
        store.active_account_id = Some("acc_1".to_string());
        let _ = save_google_accounts(local_cache_dir, &store);
    }
    store
}

fn save_google_accounts(local_cache_dir: &Path, store: &GoogleAccountsStore) -> Result<(), String> {
    fs::create_dir_all(local_cache_dir).map_err(|e| e.to_string())?;
    let path = local_cache_dir.join("google_accounts.json");
    let json = serde_json::to_vec_pretty(store).map_err(|e| e.to_string())?;
    connectome_core::write_atomic(&path, &json).map_err(|e| e.to_string())?;
    if let Some(active) = store
        .active_account_id
        .as_ref()
        .and_then(|id| store.accounts.iter().find(|a| &a.id == id))
    {
        let _ = save_gemini_session(local_cache_dir, &active.cookie_header, &active.source);
    } else {
        let p = local_cache_dir.join("gemini_session.json");
        if p.exists() {
            let _ = fs::remove_file(p);
        }
    }
    Ok(())
}

fn summarize_google_accounts(store: &GoogleAccountsStore) -> Vec<GoogleAccountSummary> {
    store
        .accounts
        .iter()
        .map(|a| GoogleAccountSummary {
            id: a.id.clone(),
            label: a.label.clone(),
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

pub async fn set_gemini_cookies(
    State(state): State<AppState>,
    Json(req): Json<SetCookiesRequest>,
) -> ApiResult<GeminiAuthStatusResponse> {
    let cookie = req.cookie_header.trim();
    if cookie.is_empty() {
        return Err(api_err(StatusCode::BAD_REQUEST, "Cookie header cannot be empty"));
    }
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let mut store = load_google_accounts(&cache_dir);
    let now = chrono::Utc::now().to_rfc3339();
    let target_id = if req.new_account || store.active_account_id.is_none() {
        let mut next_num = store.accounts.len() + 1;
        let mut candidate = format!("acc_{next_num}");
        while store.accounts.iter().any(|a| a.id == candidate) {
            next_num += 1;
            candidate = format!("acc_{next_num}");
        }
        candidate
    } else {
        store
            .active_account_id
            .clone()
            .unwrap_or_else(|| "acc_1".to_string())
    };

    if let Some(acc) = store.accounts.iter_mut().find(|a| a.id == target_id) {
        acc.cookie_header = cookie.to_string();
        acc.source = "manual".to_string();
        acc.updated_at = now;
        if let Some(lbl) = req.label.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            acc.label = lbl.to_string();
        }
    } else {
        let idx = store.accounts.len() + 1;
        store.accounts.push(GoogleAccountRecord {
            id: target_id.clone(),
            label: req
                .label
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .unwrap_or_else(|| format!("Аккаунт {idx}")),
            source: "manual".to_string(),
            cookie_header: cookie.to_string(),
            myactivity_cookie_header: None,
            updated_at: now,
        });
    }
    store.active_account_id = Some(target_id);
    save_google_accounts(&cache_dir, &store)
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

fn collect_sync_accounts(local_cache_dir: &Path) -> Vec<GoogleAccountRecord> {
    let store = load_google_accounts(local_cache_dir);
    if !store.accounts.is_empty() {
        return store.accounts;
    }
    if let Some(session) = load_gemini_session(local_cache_dir) {
        return vec![GoogleAccountRecord {
            id: "acc_1".to_string(),
            label: "Google Аккаунт 1".to_string(),
            source: session.source,
            cookie_header: session.cookie_header,
            myactivity_cookie_header: None,
            updated_at: session.saved_at,
        }];
    }
    Vec::new()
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

#[derive(Debug, Serialize, Deserialize)]
struct GeminiListCursorFile {
    cursor: String,
    listed_count: usize,
    saved_at: String,
}

fn list_cursor_path(local_cache_dir: &Path, account_id: &str) -> std::path::PathBuf {
    let safe_id: String = account_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    local_cache_dir.join(format!("gemini_list_cursor_{safe_id}.json"))
}

fn load_list_cursor(local_cache_dir: &Path, account_id: &str) -> Option<GeminiListCursorFile> {
    let p = list_cursor_path(local_cache_dir, account_id);
    let bytes = fs::read(p).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn save_list_cursor(local_cache_dir: &Path, account_id: &str, cursor: &str, listed_count: usize) {
    let p = list_cursor_path(local_cache_dir, account_id);
    let data = GeminiListCursorFile {
        cursor: cursor.to_string(),
        listed_count,
        saved_at: chrono::Utc::now().to_rfc3339(),
    };
    if let Ok(json) = serde_json::to_vec_pretty(&data) {
        let _ = connectome_core::write_atomic(&p, &json);
    }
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

    if run_gemini {
        for (idx, account) in accounts.iter().enumerate() {
            if state.sync_cancel.load(Ordering::Relaxed) {
                break;
            }
            if let Err(err_msg) = sync_single_gemini_account(
                &state,
                &db,
                &store,
                account,
                idx + 1,
                accounts_total,
                mode,
                &mut counters,
            )
            .await
            {
                counters.errors += 1;
                let msg = format!("{}: {err_msg}", account.label);
                tracing::warn!("Gemini sync error for account {}: {err_msg}", account.label);
                counters.last_error = Some(msg);
            }
        }
    }

    if run_myactivity && !state.sync_cancel.load(Ordering::Relaxed) {
        let known_chat_ids: std::collections::HashSet<String> = db
            .get_chat_sync_markers()
            .unwrap_or_default()
            .into_keys()
            .collect();
        let mut known = known_chat_ids;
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
                &mut known,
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
    account: &GoogleAccountRecord,
    account_index: usize,
    accounts_total: usize,
    mode: SyncMode,
    counters: &mut SyncCounters,
) -> Result<(), String> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let existing_markers = if mode == SyncMode::Full {
        HashMap::new()
    } else {
        db.get_chat_sync_markers().unwrap_or_default()
    };

    let start_cursor = if mode == SyncMode::Smart && !existing_markers.is_empty() {
        load_list_cursor(&cache_dir, &account.id).map(|c| c.cursor)
    } else {
        if mode == SyncMode::Full {
            clear_list_cursor(&cache_dir, &account.id);
        }
        None
    };

    let client = std::sync::Arc::new(
        GeminiSyncClient::new(&account.cookie_header).map_err(|e| e.to_string())?,
    );
    let tokens = std::sync::Arc::new(
        client
            .fetch_session_tokens()
            .await
            .map_err(|e| e.to_string())?,
    );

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

    let had_start_cursor = start_cursor.is_some();
    let cache_for_cursor = cache_dir.clone();
    let account_id_for_cursor = account.id.clone();
    let account_label_for_cb = account.label.clone();
    let mut reached_clean_end = false;
    let summaries = client
        .list_chats_from_cursor(
            &tokens,
            start_cursor,
            |next_cursor, count, found_in_page| {
                if mode == SyncMode::Smart {
                    if let Some(c) = next_cursor {
                        save_list_cursor(
                            &cache_for_cursor,
                            &account_id_for_cursor,
                            c,
                            existing_markers.len() + count,
                        );
                        reached_clean_end = false;
                    } else if found_in_page > 0 {
                        reached_clean_end = true;
                    }
                }
            },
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
        )
        .await
        .map_err(|e| e.to_string())?;

    if mode == SyncMode::Smart && (reached_clean_end || (had_start_cursor && summaries.is_empty())) {
        clear_list_cursor(&cache_dir, &account.id);
    }

    let account_total = summaries.len();
    counters.total_chats += account_total;
    let index_map = std::sync::Arc::new(GeminiIndexMap::default());

    let mut to_fetch = Vec::new();
    for summary in &summaries {
        let chat_id = format!("gemini_{}", summary.external_id);
        if sync_remote_pin(store, db, &chat_id, summary.is_pinned) {
            counters.updated_ann_ids.push(chat_id.clone());
        }

        if mode == SyncMode::Smart
            && let Some(marker) = existing_markers.get(&chat_id)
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
                continue;
            }
        }
        to_fetch.push(summary.clone());
    }

    const CONCURRENCY: usize = 12;
    const MEDIA_CONCURRENCY: usize = 6;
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
                if matches!(err, connectome_core::CoreError::Auth(_)) {
                    auth_aborted = true;
                }
            }
            Err(_) => {
                counters.errors += 1;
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

    Ok(())
}

fn existing_markers_contains(_id: &str, mode: SyncMode) -> bool {
    mode == SyncMode::CheckUpdates
}

fn chat_matches_local_with_cached_media(
    local: &connectome_core::ChatDocument,
    remote: &connectome_core::ChatDocument,
    store: &connectome_core::ArchiveStore,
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
        } else if l_node.attachments != r_node.attachments {
            return false;
        }
    }

    true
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
    known_chat_ids: &mut std::collections::HashSet<String>,
    counters: &mut SyncCounters,
) -> Result<(), String> {
    let Ok(mut myact_client) = MyActivityClient::new(cookie_header) else {
        return Ok(());
    };
    let mut cursor: Option<String> = None;
    let mut seen_cursors = std::collections::HashSet::new();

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

        for entry in entries {
            if state.sync_cancel.load(Ordering::Relaxed) {
                break;
            }
            if let Some(ref cid) = entry.gemini_chat_id {
                let full_doc_id = format!("gemini_{cid}");
                if !full_resync && known_chat_ids.contains(&full_doc_id) {
                    counters.skipped += 1;
                    continue;
                }
            }
            let Ok(mut doc) = myactivity_entry_to_chat_document(&entry) else {
                counters.errors += 1;
                continue;
            };
            if !full_resync && known_chat_ids.contains(&doc.id) {
                counters.skipped += 1;
                continue;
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

    let Some(session) = load_gemini_session(&cache_dir) else {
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
    };

    let initial = GeminiSyncProgress {
        phase: "myactivity".to_string(),
        chat_title: Some("Загрузка с myactivity.google.com/product/gemini...".to_string()),
        provider: Some("myactivity".to_string()),
        ..Default::default()
    };
    *state.last_sync_progress.write().await = Some(initial.clone());
    let _ = state.events_tx.send(ServerEvent::SyncProgress(initial.clone()));

    let state_bg = state.clone();
    tokio::spawn(async move {
        let _guard = SyncResetGuard {
            state: state_bg.clone(),
        };
        if let Err(err_msg) =
            run_myactivity_sync_task(state_bg.clone(), db, store, &session.cookie_header).await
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

async fn run_myactivity_sync_task(
    state: AppState,
    db: std::sync::Arc<connectome_index::IndexDb>,
    store: connectome_core::ArchiveStore,
    cookie_header: &str,
) -> Result<(), String> {
    let mut client = MyActivityClient::new(cookie_header).map_err(|e| e.to_string())?;
    let gemini_ctx = match GeminiSyncClient::new(cookie_header) {
        Ok(g_client) => match g_client.fetch_session_tokens().await {
            Ok(g_tokens) => Some((std::sync::Arc::new(g_client), std::sync::Arc::new(g_tokens))),
            Err(err) => {
                tracing::warn!("Gemini session tokens unavailable for hybrid MyActivity sync: {err}");
                None
            }
        },
        Err(_) => None,
    };
    let index_map = std::sync::Arc::new(GeminiIndexMap::default());
    let mut cursor: Option<String> = None;
    let mut seen_cursors = std::collections::HashSet::new();
    let mut attempted_gemini_ids = std::collections::HashSet::new();
    let mut failed_gemini_ids = std::collections::HashSet::new();
    let existing_markers = db.get_chat_sync_markers().unwrap_or_default();

    let mut imported = 0usize;
    let mut skipped = 0usize;
    let mut errors = 0usize;
    let mut media_downloaded = 0usize;
    let mut updated_ids = Vec::new();
    let mut total_seen = 0usize;

    for _page in 0..200 {
        if state.sync_cancel.load(Ordering::Relaxed) {
            break;
        }
        let (entries, next_cursor) = client
            .fetch_page(cursor.as_deref())
            .await
            .map_err(|e| e.to_string())?;
        if entries.is_empty() {
            break;
        }

        total_seen += entries.len();

        let mut missing_gemini: Vec<(String, String)> = Vec::new();
        let mut fallback_entries = Vec::new();

        for entry in entries {
            if let Some(ref cid) = entry.gemini_chat_id {
                let full_doc_id = format!("gemini_{cid}");
                if existing_markers.contains_key(&full_doc_id) {
                    skipped += 1;
                    continue;
                }
                if attempted_gemini_ids.insert(cid.clone()) {
                    if gemini_ctx.is_some() {
                        missing_gemini.push((cid.clone(), entry.title.clone()));
                    } else {
                        failed_gemini_ids.insert(cid.clone());
                    }
                } else if !failed_gemini_ids.contains(cid) {
                    skipped += 1;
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
            const CONCURRENCY: usize = 12;
            const MEDIA_CONCURRENCY: usize = 6;
            let mut iter = missing_gemini.into_iter();
            let mut join_set = tokio::task::JoinSet::new();

            let spawn_missing = |join_set: &mut tokio::task::JoinSet<_>, cid: String, title: String| {
                let g_client_c = g_client.clone();
                let g_tokens_c = g_tokens.clone();
                let index_map_c = index_map.clone();
                let store_c = store.clone();
                join_set.spawn(async move {
                    let mut full_doc = g_client_c
                        .fetch_chat(&g_tokens_c, &cid, Some(&title), &index_map_c)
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
                let Some((cid, title)) = iter.next() else {
                    break;
                };
                spawn_missing(&mut join_set, cid, title);
            }

            while let Some(res) = join_set.join_next().await {
                match res {
                    Ok(Ok((full_id, chat_media))) => {
                        imported += 1;
                        media_downloaded += chat_media;
                        updated_ids.push(full_id);
                    }
                    Ok(Err((cid, err, is_fetch_err))) => {
                        if is_fetch_err {
                            tracing::warn!(
                                "Gemini hNvQHb unavailable for {cid}, falling back to MyActivity card: {err}"
                            );
                            failed_gemini_ids.insert(cid);
                        } else {
                            errors += 1;
                            tracing::warn!("Failed writing Gemini chat gemini_{cid} from MyActivity: {err}");
                        }
                    }
                    Err(_) => {
                        errors += 1;
                    }
                }
                if !state.sync_cancel.load(Ordering::Relaxed) {
                    if let Some((cid, title)) = iter.next() {
                        spawn_missing(&mut join_set, cid, title);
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

            let mut doc = match myactivity_entry_to_chat_document(&entry) {
                Ok(d) => d,
                Err(e) => {
                    errors += 1;
                    tracing::warn!("Failed converting MyActivity entry: {e}");
                    continue;
                }
            };
            if existing_markers.contains_key(&doc.id) {
                skipped += 1;
                continue;
            }

            // Download any media attachments into assets/media/
            for node in doc.nodes.values_mut() {
                for att in &mut node.attachments {
                    if att.relative_path.starts_with("http://")
                        || att.relative_path.starts_with("https://")
                    {
                        let url = att.relative_path.clone();
                        if let Ok((bytes, mime)) = client.download_media(&url).await
                            && connectome_core::store_downloaded_attachment(
                                &store,
                                att,
                                &bytes,
                                mime,
                            )
                            .is_ok()
                        {
                            media_downloaded += 1;
                        }
                    }
                }
                connectome_core::cleanup_node_attachments(&mut node.attachments);
            }
            let _ = doc.refresh_content_hash();

            if let Err(e) = store.write_chat(&doc) {
                errors += 1;
                tracing::warn!("Failed writing MyActivity chat {}: {e}", doc.id);
            } else {
                imported += 1;
                updated_ids.push(doc.id);
            }
        }

        let prog = GeminiSyncProgress {
            phase: "myactivity".to_string(),
            current: imported + skipped,
            total: total_seen,
            chat_title: Some("Импорт из myactivity.google.com".to_string()),
            imported,
            skipped,
            errors,
            media_downloaded,
            provider: Some("myactivity".to_string()),
            ..Default::default()
        };
        *state.last_sync_progress.write().await = Some(prog.clone());
        let _ = state.events_tx.send(ServerEvent::SyncProgress(prog));

        match next_cursor {
            Some(c) if seen_cursors.insert(c.clone()) => cursor = Some(c),
            _ => break,
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }

    if !updated_ids.is_empty() {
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
        current: total_seen,
        total: total_seen,
        imported,
        skipped,
        errors,
        media_downloaded,
        provider: Some("myactivity".to_string()),
        ..Default::default()
    };
    *state.last_sync_progress.write().await = Some(done.clone());
    let _ = state.events_tx.send(ServerEvent::SyncProgress(done));
    if !updated_ids.is_empty() {
        let _ = state
            .events_tx
            .send(ServerEvent::ArchiveUpdated(connectome_index::IndexUpdateEvent {
                updated_chat_ids: updated_ids,
                removed_chat_ids: Vec::new(),
                updated_annotation_chat_ids: Vec::new(),
            }));
    }

    Ok(())
}
