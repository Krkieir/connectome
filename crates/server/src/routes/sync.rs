use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::atomic::Ordering;

use axum::extract::State;
use axum::http::StatusCode;
use axum::Json;
use connectome_core::{
    GeminiIndexMap, GeminiSyncClient, MyActivityClient, myactivity_entry_to_chat_document,
    write_atomic,
};
use connectome_index::{GraphConfig, rebuild_graph_edges, sync_from_archive};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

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

#[derive(Debug, Deserialize)]
pub struct StartSyncRequest {
    #[serde(default)]
    pub full_resync: bool,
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

pub async fn start_gemini_sync(
    State(state): State<AppState>,
    req: Option<Json<StartSyncRequest>>,
) -> ApiResult<GeminiSyncProgress> {
    if state
        .sync_in_progress
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        return Err(api_err(StatusCode::CONFLICT, "Gemini sync is already running"));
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

    let full_resync = req.map(|r| r.full_resync).unwrap_or(false);
    let initial = GeminiSyncProgress {
        phase: "auth".to_string(),
        current: 0,
        total: 0,
        chat_title: None,
        imported: 0,
        skipped: 0,
        errors: 0,
        last_error: None,
    };
    *state.last_sync_progress.write().await = Some(initial.clone());
    let _ = state.events_tx.send(ServerEvent::SyncProgress(initial.clone()));

    let state_bg = state.clone();
    tokio::spawn(async move {
        let _guard = SyncResetGuard {
            state: state_bg.clone(),
        };
        let result = run_gemini_sync_task(
            state_bg.clone(),
            db,
            store,
            &session.cookie_header,
            full_resync,
        )
        .await;
        if let Err(err_msg) = result {
            let err_progress = GeminiSyncProgress {
                phase: "error".to_string(),
                current: 0,
                total: 0,
                chat_title: None,
                imported: 0,
                skipped: 0,
                errors: 1,
                last_error: Some(err_msg),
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

fn load_list_cursor(local_cache_dir: &Path) -> Option<GeminiListCursorFile> {
    let p = local_cache_dir.join("gemini_list_cursor.json");
    let bytes = fs::read(p).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn save_list_cursor(local_cache_dir: &Path, cursor: &str, listed_count: usize) {
    let p = local_cache_dir.join("gemini_list_cursor.json");
    let data = GeminiListCursorFile {
        cursor: cursor.to_string(),
        listed_count,
        saved_at: chrono::Utc::now().to_rfc3339(),
    };
    if let Ok(json) = serde_json::to_vec_pretty(&data) {
        let _ = connectome_core::write_atomic(&p, &json);
    }
}

fn clear_list_cursor(local_cache_dir: &Path) {
    let p = local_cache_dir.join("gemini_list_cursor.json");
    if p.exists() {
        let _ = fs::remove_file(p);
    }
}

async fn run_gemini_sync_task(
    state: AppState,
    db: std::sync::Arc<connectome_index::IndexDb>,
    store: connectome_core::ArchiveStore,
    cookie_header: &str,
    full_resync: bool,
) -> Result<(), String> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let existing_markers = if full_resync {
        HashMap::new()
    } else {
        db.get_chat_sync_markers().unwrap_or_default()
    };

    // If we already have chats locally and a saved pagination cursor from an earlier deep-listing,
    // resume straight from that cursor instead of re-fetching already-known pages.
    let start_cursor = if !full_resync && !existing_markers.is_empty() {
        load_list_cursor(&cache_dir).map(|c| {
            tracing::info!(
                existing_chats = existing_markers.len(),
                previously_listed = c.listed_count,
                "Resuming Gemini MaZiqc listing from saved cursor"
            );
            c.cursor
        })
    } else {
        if full_resync {
            clear_list_cursor(&cache_dir);
        }
        None
    };

    let client = std::sync::Arc::new(
        GeminiSyncClient::new(cookie_header).map_err(|e| e.to_string())?,
    );
    let tokens = std::sync::Arc::new(
        client
            .fetch_session_tokens()
            .await
            .map_err(|e| e.to_string())?,
    );

    let listing_evt = GeminiSyncProgress {
        phase: "listing".to_string(),
        current: existing_markers.len(),
        total: 0,
        chat_title: None,
        imported: 0,
        skipped: 0,
        errors: 0,
        last_error: None,
    };
    *state.last_sync_progress.write().await = Some(listing_evt.clone());
    let _ = state.events_tx.send(ServerEvent::SyncProgress(listing_evt));

    let had_start_cursor = start_cursor.is_some();
    let cache_for_cursor = cache_dir.clone();
    let mut reached_clean_end = false;
    let summaries = client
        .list_chats_from_cursor(
            &tokens,
            start_cursor,
            |next_cursor, count, found_in_page| {
                if let Some(c) = next_cursor {
                    save_list_cursor(&cache_for_cursor, c, existing_markers.len() + count);
                    reached_clean_end = false;
                } else if found_in_page > 0 {
                    reached_clean_end = true;
                }
            },
            |found| {
                let _ = state.events_tx.send(ServerEvent::SyncProgress(GeminiSyncProgress {
                    phase: "listing".to_string(),
                    current: existing_markers.len() + found,
                    total: 0,
                    chat_title: None,
                    imported: 0,
                    skipped: 0,
                    errors: 0,
                    last_error: None,
                }));
            },
        )
        .await
        .map_err(|e| e.to_string())?;

    if reached_clean_end || (had_start_cursor && summaries.is_empty()) {
        if !reached_clean_end && had_start_cursor {
            tracing::warn!("Saved MaZiqc cursor returned 0 chats (likely Google 1096 timeout); clearing stuck cursor so next sync checks from page 0");
        }
        clear_list_cursor(&cache_dir);
    }

    let total = summaries.len();
    let index_map = std::sync::Arc::new(GeminiIndexMap::default());

    let mut imported = 0usize;
    let mut skipped = 0usize;
    let mut errors = 0usize;
    let mut updated_ids = Vec::new();
    let mut known_chat_ids: std::collections::HashSet<String> =
        existing_markers.keys().cloned().collect();

    let mut to_fetch = Vec::new();
    for summary in &summaries {
        let chat_id = format!("gemini_{}", summary.external_id);
        if !full_resync && existing_markers.contains_key(&chat_id) {
            skipped += 1;
            continue;
        }
        to_fetch.push(summary.clone());
    }

    const CONCURRENCY: usize = 5;
    let mut auth_aborted = false;
    for chunk in to_fetch.chunks(CONCURRENCY) {
        if state.sync_cancel.load(Ordering::Relaxed) {
            break;
        }
        let mut join_set = tokio::task::JoinSet::new();
        for summary in chunk {
            let client_c = client.clone();
            let tokens_c = tokens.clone();
            let index_map_c = index_map.clone();
            let store_c = store.clone();
            let summary_c = summary.clone();
            join_set.spawn(async move {
                let mut doc = client_c
                    .fetch_chat(
                        &tokens_c,
                        &summary_c.external_id,
                        Some(&summary_c.title),
                        &index_map_c,
                    )
                    .await
                    .map_err(|e| (summary_c.title.clone(), e))?;

                for node in doc.nodes.values_mut() {
                    for att in &mut node.attachments {
                        if att.relative_path.starts_with("http://")
                            || att.relative_path.starts_with("https://")
                        {
                            let remote_url = att.relative_path.clone();
                            if let Ok((bytes, mime)) =
                                client_c.download_attachment(&remote_url).await
                            {
                                let sha = hex::encode(Sha256::digest(&bytes));
                                let ext = mime
                                    .split('/')
                                    .nth(1)
                                    .and_then(|s| s.split('+').next())
                                    .unwrap_or("bin");
                                let rel = format!("assets/media/{sha}.{ext}");
                                if let Ok(dest) = store_c.resolve_safe(&rel) {
                                    if !dest.exists() {
                                        let _ = write_atomic(&dest, &bytes);
                                    }
                                    att.sha256 = sha;
                                    att.mime_type = mime;
                                    att.size_bytes = bytes.len() as u64;
                                    att.relative_path = rel;
                                }
                            }
                        }
                    }
                }

                if summary_c.is_pinned {
                    let mut meta = doc.metadata.as_object().cloned().unwrap_or_default();
                    meta.insert("gemini_pinned".to_string(), serde_json::Value::Bool(true));
                    doc.metadata = serde_json::Value::Object(meta);
                }

                let _ = doc.refresh_content_hash();
                store_c
                    .write_chat(&doc)
                    .map_err(|e| (summary_c.title.clone(), e))?;
                Ok::<(String, String), (String, connectome_core::CoreError)>((
                    doc.id,
                    summary_c.title,
                ))
            });
        }

        let mut last_title: Option<String> = None;
        while let Some(res) = join_set.join_next().await {
            match res {
                Ok(Ok((doc_id, title))) => {
                    imported += 1;
                    known_chat_ids.insert(doc_id.clone());
                    updated_ids.push(doc_id);
                    last_title = Some(title);
                }
                Ok(Err((title, err))) => {
                    errors += 1;
                    last_title = Some(title);
                    if matches!(err, connectome_core::CoreError::Auth(_)) {
                        auth_aborted = true;
                    }
                }
                Err(_) => {
                    errors += 1;
                }
            }
        }

        let prog = GeminiSyncProgress {
            phase: "syncing".to_string(),
            current: (skipped + imported + errors).min(total),
            total,
            chat_title: last_title,
            imported,
            skipped,
            errors,
            last_error: None,
        };
        *state.last_sync_progress.write().await = Some(prog.clone());
        let _ = state.events_tx.send(ServerEvent::SyncProgress(prog));

        if auth_aborted {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(120)).await;
    }

    // Integrated MyActivity deep-history phase (for >900 chats & media)
    if !state.sync_cancel.load(Ordering::Relaxed)
        && !auth_aborted
        && let Ok(mut myact_client) = MyActivityClient::new(cookie_header)
    {
        let mut cursor: Option<String> = None;
        let mut seen_cursors = std::collections::HashSet::new();
        let mut attempted_gemini_ids = std::collections::HashSet::new();
        let mut failed_gemini_ids = std::collections::HashSet::new();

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
                        skipped += 1;
                        continue;
                    }
                    if !attempted_gemini_ids.insert(cid.clone()) {
                        if !failed_gemini_ids.contains(cid) {
                            skipped += 1;
                            continue;
                        }
                    } else if let Ok(mut full_doc) = client
                        .fetch_chat(&tokens, cid, Some(&entry.title), &index_map)
                        .await
                    {
                        let _ = full_doc.refresh_content_hash();
                        if store.write_chat(&full_doc).is_ok() {
                            imported += 1;
                            known_chat_ids.insert(full_doc.id.clone());
                            updated_ids.push(full_doc.id);
                        } else {
                            errors += 1;
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(120)).await;
                        continue;
                    } else {
                        failed_gemini_ids.insert(cid.clone());
                    }
                }
                let Ok(mut doc) = myactivity_entry_to_chat_document(&entry) else {
                    errors += 1;
                    continue;
                };
                if !full_resync && known_chat_ids.contains(&doc.id) {
                    skipped += 1;
                    continue;
                }
                let _ = doc.refresh_content_hash();
                if store.write_chat(&doc).is_ok() {
                    imported += 1;
                    known_chat_ids.insert(doc.id.clone());
                    updated_ids.push(doc.id);
                } else {
                    errors += 1;
                }
            }

            let prog = GeminiSyncProgress {
                phase: "myactivity".to_string(),
                current: imported + skipped,
                total: imported + skipped + errors,
                chat_title: Some("Глубокая история (MyActivity)".to_string()),
                imported,
                skipped,
                errors,
                last_error: None,
            };
            *state.last_sync_progress.write().await = Some(prog.clone());
            let _ = state.events_tx.send(ServerEvent::SyncProgress(prog));

            match next_cursor {
                Some(c) if seen_cursors.insert(c.clone()) => cursor = Some(c),
                _ => break,
            }
            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        }
    }

    if !updated_ids.is_empty() {
        let idx_prog = GeminiSyncProgress {
            phase: "indexing".to_string(),
            current: total,
            total,
            chat_title: Some("Обновление индекса и графа...".to_string()),
            imported,
            skipped,
            errors,
            last_error: None,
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
        current: total,
        total,
        chat_title: None,
        imported,
        skipped,
        errors,
        last_error: None,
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
        current: 0,
        total: 0,
        chat_title: Some("Загрузка с myactivity.google.com/product/gemini...".to_string()),
        imported: 0,
        skipped: 0,
        errors: 0,
        last_error: None,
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
                current: 0,
                total: 0,
                chat_title: None,
                imported: 0,
                skipped: 0,
                errors: 1,
                last_error: Some(err_msg),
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
            Ok(g_tokens) => Some((g_client, g_tokens)),
            Err(err) => {
                tracing::warn!("Gemini session tokens unavailable for hybrid MyActivity sync: {err}");
                None
            }
        },
        Err(_) => None,
    };
    let mut cursor: Option<String> = None;
    let mut seen_cursors = std::collections::HashSet::new();
    let mut attempted_gemini_ids = std::collections::HashSet::new();
    let mut failed_gemini_ids = std::collections::HashSet::new();
    let existing_markers = db.get_chat_sync_markers().unwrap_or_default();

    let mut imported = 0usize;
    let mut skipped = 0usize;
    let mut errors = 0usize;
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

        for entry in entries {
            if state.sync_cancel.load(Ordering::Relaxed) {
                break;
            }

            if let Some(ref cid) = entry.gemini_chat_id {
                let full_doc_id = format!("gemini_{cid}");
                if existing_markers.contains_key(&full_doc_id) {
                    skipped += 1;
                    continue;
                }
                if !attempted_gemini_ids.insert(cid.clone()) {
                    if !failed_gemini_ids.contains(cid) {
                        skipped += 1;
                        continue;
                    }
                } else if let Some((ref g_client, ref g_tokens)) = gemini_ctx {
                    match g_client
                        .fetch_chat(
                            g_tokens,
                            cid,
                            Some(&entry.title),
                            &GeminiIndexMap::default(),
                        )
                        .await
                    {
                        Ok(mut full_doc) => {
                            for node in full_doc.nodes.values_mut() {
                                for att in &mut node.attachments {
                                    if att.relative_path.starts_with("http://")
                                        || att.relative_path.starts_with("https://")
                                    {
                                        let url = att.relative_path.clone();
                                        if let Ok((bytes, mime)) =
                                            g_client.download_attachment(&url).await
                                        {
                                            let sha = hex::encode(Sha256::digest(&bytes));
                                            let ext = mime
                                                .split('/')
                                                .nth(1)
                                                .and_then(|s| s.split('+').next())
                                                .unwrap_or("bin");
                                            let rel = format!("assets/media/{sha}.{ext}");
                                            if let Ok(dest) = store.resolve_safe(&rel) {
                                                if !dest.exists() {
                                                    let _ = write_atomic(&dest, &bytes);
                                                }
                                                att.sha256 = sha;
                                                att.mime_type = mime;
                                                att.size_bytes = bytes.len() as u64;
                                                att.relative_path = rel;
                                            }
                                        }
                                    }
                                }
                            }
                            let _ = full_doc.refresh_content_hash();
                            if let Err(e) = store.write_chat(&full_doc) {
                                errors += 1;
                                tracing::warn!("Failed writing Gemini chat {} from MyActivity: {e}", full_doc.id);
                            } else {
                                imported += 1;
                                updated_ids.push(full_doc.id);
                            }
                            tokio::time::sleep(std::time::Duration::from_millis(450)).await;
                            continue;
                        }
                        Err(err) => {
                            tracing::warn!(
                                "Gemini hNvQHb unavailable for {cid}, falling back to MyActivity card: {err}"
                            );
                            failed_gemini_ids.insert(cid.clone());
                        }
                    }
                }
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
                        if let Ok((bytes, mime)) = client.download_media(&url).await {
                            let sha = hex::encode(Sha256::digest(&bytes));
                            let ext = mime
                                .split('/')
                                .nth(1)
                                .and_then(|s| s.split('+').next())
                                .unwrap_or("bin");
                            let rel = format!("assets/media/{sha}.{ext}");
                            if let Ok(dest) = store.resolve_safe(&rel) {
                                if !dest.exists() {
                                    let _ = write_atomic(&dest, &bytes);
                                }
                                att.sha256 = sha;
                                att.mime_type = mime;
                                att.size_bytes = bytes.len() as u64;
                                att.relative_path = rel;
                            }
                        }
                    }
                }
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
            last_error: None,
        };
        *state.last_sync_progress.write().await = Some(prog.clone());
        let _ = state.events_tx.send(ServerEvent::SyncProgress(prog));

        match next_cursor {
            Some(c) if seen_cursors.insert(c.clone()) => cursor = Some(c),
            _ => break,
        }
        tokio::time::sleep(std::time::Duration::from_millis(600)).await;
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
        chat_title: None,
        imported,
        skipped,
        errors,
        last_error: None,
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
