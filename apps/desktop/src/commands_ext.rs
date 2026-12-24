use std::fs;
use std::path::Path;
use std::sync::atomic::Ordering;

use connectome_core::{
    ArchiveStore, DEFAULT_EARLY_STOP_THRESHOLD, DeepSeekSyncClient, DeltaEarlyStop,
    PerplexitySyncClient, load_deepseek_session_file, load_perplexity_session_file,
    remove_deepseek_session_file, remove_perplexity_session_file, save_deepseek_session_file,
    save_perplexity_session_file, update_deepseek_session_identity,
    update_perplexity_session_identity,
};
use connectome_index::{GraphConfig, IndexDb, IndexUpdateEvent, rebuild_graph_edges, sync_from_archive};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};

use crate::commands::{GeminiSyncProgress, SyncFlagReset};
use crate::state::AppState;

struct WatcherUnpause<'a>(&'a AppState);

impl Drop for WatcherUnpause<'_> {
    fn drop(&mut self) {
        if let Ok(rt) = self.0.runtime.try_read()
            && let Some(w) = &rt.watcher
        {
            w.set_paused(false);
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct DeepSeekAuthStatus {
    pub authenticated: bool,
    pub has_bearer_token: bool,
    pub email: Option<String>,
    pub label: Option<String>,
    pub source: Option<String>,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PerplexityAuthStatus {
    pub authenticated: bool,
    pub email: Option<String>,
    pub label: Option<String>,
    pub source: Option<String>,
    pub updated_at: Option<String>,
}

fn collect_cookies_for(win: &tauri::WebviewWindow, url_str: &str) -> Option<String> {
    let url = url_str.parse::<tauri::Url>().ok()?;
    let cookies = win.cookies_for_url(url).ok()?;
    let parts: Vec<String> = cookies
        .into_iter()
        .map(|c| format!("{}={}", c.name(), c.value()))
        .collect();
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("; "))
    }
}

// ---------- DeepSeek Desktop ----------

#[tauri::command]
pub async fn open_deepseek_login(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
    if let Some(existing) = app.get_webview_window("deepseek-login") {
        let _ = existing.set_focus();
        return Ok(());
    }
    let profile_dir = local_cache_dir.join("profiles/deepseek");
    fs::create_dir_all(&profile_dir).map_err(|e| e.to_string())?;
    let url = "https://chat.deepseek.com/"
        .parse::<tauri::Url>()
        .map_err(|e| e.to_string())?;

    let app_for_close = app.clone();
    let cache_for_close = local_cache_dir.clone();
    let win = WebviewWindowBuilder::new(&app, "deepseek-login", WebviewUrl::External(url))
        .title("Вход в DeepSeek")
        .data_directory(profile_dir)
        .inner_size(1024.0, 760.0)
        .build()
        .map_err(|e| e.to_string())?;

    let win_clone = win.clone();
    win.on_window_event(move |event| {
        if let tauri::WindowEvent::CloseRequested { .. } = event
            && let Some(header) = collect_cookies_for(&win_clone, "https://chat.deepseek.com/")
        {
            let _ = save_deepseek_session_file(&cache_for_close, &header, None, None, "webview");
            let _ = app_for_close.emit("deepseek-auth-updated", ());
        }
    });
    Ok(())
}

#[tauri::command]
pub async fn check_deepseek_auth(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<DeepSeekAuthStatus, String> {
    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
    if let Some(win) = app.get_webview_window("deepseek-login")
        && let Some(header) = collect_cookies_for(&win, "https://chat.deepseek.com/")
    {
        let existing_tok = load_deepseek_session_file(&local_cache_dir).and_then(|s| s.bearer_token);
        let _ = save_deepseek_session_file(
            &local_cache_dir,
            &header,
            existing_tok.as_deref(),
            None,
            "webview",
        );
    }

    if let Some(s) = load_deepseek_session_file(&local_cache_dir)
        && s.email.is_none()
        && let Ok(client) =
            DeepSeekSyncClient::new(&s.cookie_header, s.bearer_token.as_deref(), s.user_agent.as_deref())
        && let Ok(info) = client.fetch_user_info().await
    {
        let _ = update_deepseek_session_identity(
            &local_cache_dir,
            info.email.as_deref(),
            info.email.as_deref().or(info.name.as_deref()),
        );
    }

    Ok(match load_deepseek_session_file(&local_cache_dir) {
        Some(s) => DeepSeekAuthStatus {
            authenticated: !s.cookie_header.is_empty() || s.bearer_token.is_some(),
            has_bearer_token: s.bearer_token.as_deref().is_some_and(|t| !t.is_empty()),
            email: s.email.clone(),
            label: Some(s.effective_label()),
            source: Some(s.source),
            updated_at: Some(s.updated_at),
        },
        None => DeepSeekAuthStatus {
            authenticated: false,
            has_bearer_token: false,
            email: None,
            label: None,
            source: None,
            updated_at: None,
        },
    })
}

#[tauri::command]
pub async fn set_deepseek_manual_auth(
    cookie_header: String,
    bearer_token: Option<String>,
    user_agent: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<DeepSeekAuthStatus, String> {
    let cookie = cookie_header.trim();
    let token = bearer_token
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if cookie.is_empty() && token.is_none() {
        return Err("Укажите Cookie или userToken (Bearer) от DeepSeek".to_string());
    }
    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
    save_deepseek_session_file(&local_cache_dir, cookie, token, user_agent.as_deref(), "manual")?;
    check_deepseek_auth(app, state).await
}

#[tauri::command]
pub async fn logout_deepseek(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
    remove_deepseek_session_file(&local_cache_dir)?;
    if let Some(win) = app.get_webview_window("deepseek-login") {
        let _ = win.close();
    }
    Ok(())
}

#[tauri::command]
pub async fn cancel_deepseek_sync(state: State<'_, AppState>) -> Result<(), String> {
    state.sync_cancel.store(true, Ordering::Release);
    Ok(())
}

#[tauri::command]
pub async fn start_deepseek_sync(
    full_resync: Option<bool>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let full = full_resync.unwrap_or(false);
    if state.sync_in_progress.swap(true, Ordering::AcqRel) {
        return Err("Синхронизация уже выполняется".to_string());
    }
    let _reset = SyncFlagReset(state.sync_in_progress.clone());
    state.sync_cancel.store(false, Ordering::Release);

    let (cache_dir, db, store) = {
        let rt = state.runtime.read().await;
        if let Some(w) = &rt.watcher {
            w.set_paused(true);
        }
        let store = rt
            .store
            .clone()
            .ok_or_else(|| "Папка архива не выбрана".to_string())?;
        (rt.local_cache_dir.clone(), rt.db.clone(), store)
    };
    let _unpause = WatcherUnpause(&state);

    let session = load_deepseek_session_file(&cache_dir)
        .ok_or_else(|| "Сессия DeepSeek не настроена. Войдите через WebView или вставьте Cookie/Token.".to_string())?;
    run_desktop_deepseek_sync(
        &app,
        &state,
        &cache_dir,
        &db,
        &store,
        &session.cookie_header,
        session.bearer_token.as_deref(),
        session.user_agent.as_deref(),
        full,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn run_desktop_deepseek_sync(
    app: &AppHandle,
    state: &AppState,
    cache_dir: &Path,
    db: &IndexDb,
    store: &ArchiveStore,
    cookie_header: &str,
    bearer_token: Option<&str>,
    user_agent: Option<&str>,
    full_resync: bool,
) -> Result<(), String> {
    let client = DeepSeekSyncClient::new(cookie_header, bearer_token, user_agent)
        .map_err(|e| e.to_string())?;
    let mut account_label = load_deepseek_session_file(cache_dir)
        .map(|s| s.effective_label())
        .unwrap_or_else(|| "DeepSeek".to_string());
    if let Ok(info) = client.fetch_user_info().await
        && let Some(lbl) = info.email.as_deref().or(info.name.as_deref())
    {
        let _ = update_deepseek_session_identity(cache_dir, info.email.as_deref(), Some(lbl));
        account_label = lbl.to_string();
    }

    let mut early = DeltaEarlyStop::new(DEFAULT_EARLY_STOP_THRESHOLD);
    let summaries = client
        .list_sessions_with_early_stop(|page| {
            if full_resync {
                return false;
            }
            for item in page {
                let existing = store
                    .read_chat(&format!("deepseek_{}", item.external_id))
                    .ok()
                    .flatten();
                let is_known = existing.is_some();
                let is_changed = existing
                    .is_some_and(|ex| item.updated_at.is_some_and(|u| ex.updated_at < u));
                if early.observe(is_known, is_changed) {
                    return true;
                }
            }
            false
        })
        .await
        .map_err(|e| e.to_string())?;

    let total = summaries.len();
    let mut imported = 0usize;
    let mut updated = 0usize;
    let mut skipped = 0usize;
    let mut errors = 0usize;
    let mut last_error: Option<String> = None;
    let mut changed_ids = Vec::new();

    for (idx, item) in summaries.iter().enumerate() {
        if state.sync_cancel.load(Ordering::Relaxed) {
            break;
        }
        let _ = app.emit(
            "gemini-sync-progress",
            GeminiSyncProgress {
                phase: "syncing".to_string(),
                current: idx + 1,
                total,
                imported,
                updated,
                skipped,
                errors,
                chat_title: Some(item.title.clone()),
                provider: Some("deepseek".to_string()),
                ..Default::default()
            },
        );

        let existing = store.read_chat(&format!("deepseek_{}", item.external_id)).ok().flatten();
        if !full_resync
            && let Some(ref ex) = existing
            && item.updated_at.is_some_and(|u| ex.updated_at >= u)
        {
            skipped += 1;
            continue;
        }
        match client.fetch_chat(&item.external_id).await {
            Ok(mut doc) => {
                doc.metadata["account_id"] = serde_json::json!("deepseek_default");
                doc.metadata["account_label"] = serde_json::json!(&account_label);
                if let Some(ref ex) = existing
                    && ex.content_hash == doc.content_hash
                {
                    skipped += 1;
                    continue;
                }
                if let Err(e) = store.write_chat(&doc) {
                    errors += 1;
                    last_error = Some(e.to_string());
                    continue;
                }
                if existing.is_some() {
                    updated += 1;
                } else {
                    imported += 1;
                }
                changed_ids.push(doc.id);
            }
            Err(e) => {
                errors += 1;
                let msg = e.to_string();
                let fatal = msg.contains("HTTP 401") || msg.contains("HTTP 403") || msg.to_ascii_lowercase().contains("captcha");
                last_error = Some(msg);
                if fatal {
                    break;
                }
            }
        }
    }

    finish_desktop_sync(app, state, db, store, "deepseek", total, imported, updated, skipped, errors, last_error, changed_ids).await
}

// ---------- Perplexity Desktop ----------

#[tauri::command]
pub async fn open_perplexity_login(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
    if let Some(existing) = app.get_webview_window("perplexity-login") {
        let _ = existing.set_focus();
        return Ok(());
    }
    let profile_dir = local_cache_dir.join("profiles/perplexity");
    fs::create_dir_all(&profile_dir).map_err(|e| e.to_string())?;
    let url = "https://www.perplexity.ai/"
        .parse::<tauri::Url>()
        .map_err(|e| e.to_string())?;

    let app_for_close = app.clone();
    let cache_for_close = local_cache_dir.clone();
    let win = WebviewWindowBuilder::new(&app, "perplexity-login", WebviewUrl::External(url))
        .title("Вход в Perplexity")
        .data_directory(profile_dir)
        .inner_size(1024.0, 760.0)
        .build()
        .map_err(|e| e.to_string())?;

    let win_clone = win.clone();
    win.on_window_event(move |event| {
        if let tauri::WindowEvent::CloseRequested { .. } = event
            && let Some(header) = collect_cookies_for(&win_clone, "https://www.perplexity.ai/")
        {
            let _ = save_perplexity_session_file(&cache_for_close, &header, None, "webview");
            let _ = app_for_close.emit("perplexity-auth-updated", ());
        }
    });
    Ok(())
}

#[tauri::command]
pub async fn check_perplexity_auth(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PerplexityAuthStatus, String> {
    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
    if let Some(win) = app.get_webview_window("perplexity-login")
        && let Some(header) = collect_cookies_for(&win, "https://www.perplexity.ai/")
    {
        let _ = save_perplexity_session_file(&local_cache_dir, &header, None, "webview");
    }

    if let Some(s) = load_perplexity_session_file(&local_cache_dir)
        && s.email.is_none()
        && let Ok(client) = PerplexitySyncClient::new(&s.cookie_header, s.user_agent.as_deref())
        && let Ok(info) = client.fetch_session_info().await
    {
        let _ = update_perplexity_session_identity(
            &local_cache_dir,
            info.email.as_deref(),
            info.email.as_deref().or(info.username.as_deref()),
        );
    }

    Ok(match load_perplexity_session_file(&local_cache_dir) {
        Some(s) => PerplexityAuthStatus {
            authenticated: !s.cookie_header.is_empty(),
            email: s.email.clone(),
            label: Some(s.effective_label()),
            source: Some(s.source),
            updated_at: Some(s.updated_at),
        },
        None => PerplexityAuthStatus {
            authenticated: false,
            email: None,
            label: None,
            source: None,
            updated_at: None,
        },
    })
}

#[tauri::command]
pub async fn set_perplexity_manual_auth(
    cookie_header: String,
    user_agent: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PerplexityAuthStatus, String> {
    let cookie = cookie_header.trim();
    if cookie.is_empty() {
        return Err("Укажите Cookie от Perplexity".to_string());
    }
    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
    save_perplexity_session_file(&local_cache_dir, cookie, user_agent.as_deref(), "manual")?;
    check_perplexity_auth(app, state).await
}

#[tauri::command]
pub async fn logout_perplexity(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
    remove_perplexity_session_file(&local_cache_dir)?;
    if let Some(win) = app.get_webview_window("perplexity-login") {
        let _ = win.close();
    }
    Ok(())
}

#[tauri::command]
pub async fn cancel_perplexity_sync(state: State<'_, AppState>) -> Result<(), String> {
    state.sync_cancel.store(true, Ordering::Release);
    Ok(())
}

#[tauri::command]
pub async fn start_perplexity_sync(
    full_resync: Option<bool>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let full = full_resync.unwrap_or(false);
    if state.sync_in_progress.swap(true, Ordering::AcqRel) {
        return Err("Синхронизация уже выполняется".to_string());
    }
    let _reset = SyncFlagReset(state.sync_in_progress.clone());
    state.sync_cancel.store(false, Ordering::Release);

    let (cache_dir, db, store) = {
        let rt = state.runtime.read().await;
        if let Some(w) = &rt.watcher {
            w.set_paused(true);
        }
        let store = rt
            .store
            .clone()
            .ok_or_else(|| "Папка архива не выбрана".to_string())?;
        (rt.local_cache_dir.clone(), rt.db.clone(), store)
    };
    let _unpause = WatcherUnpause(&state);

    let session = load_perplexity_session_file(&cache_dir)
        .ok_or_else(|| "Сессия Perplexity не настроена. Войдите через WebView или вставьте Cookie.".to_string())?;
    run_desktop_perplexity_sync(
        &app,
        &state,
        &cache_dir,
        &db,
        &store,
        &session.cookie_header,
        session.user_agent.as_deref(),
        full,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn run_desktop_perplexity_sync(
    app: &AppHandle,
    state: &AppState,
    cache_dir: &Path,
    db: &IndexDb,
    store: &ArchiveStore,
    cookie_header: &str,
    user_agent: Option<&str>,
    full_resync: bool,
) -> Result<(), String> {
    let client = PerplexitySyncClient::new(cookie_header, user_agent).map_err(|e| e.to_string())?;
    let mut account_label = load_perplexity_session_file(cache_dir)
        .map(|s| s.effective_label())
        .unwrap_or_else(|| "Perplexity".to_string());
    if let Ok(info) = client.fetch_session_info().await
        && let Some(lbl) = info.email.as_deref().or(info.username.as_deref())
    {
        let _ = update_perplexity_session_identity(cache_dir, info.email.as_deref(), Some(lbl));
        account_label = lbl.to_string();
    }

    let mut early = DeltaEarlyStop::new(DEFAULT_EARLY_STOP_THRESHOLD);
    let summaries = client
        .list_threads_with_early_stop(|page| {
            if full_resync {
                return false;
            }
            for item in page {
                let existing = store
                    .read_chat(&format!("perplexity_{}", item.slug))
                    .ok()
                    .flatten();
                let is_known = existing.is_some();
                let is_changed = existing
                    .is_some_and(|ex| item.updated_at.is_some_and(|u| ex.updated_at < u));
                if early.observe(is_known, is_changed) {
                    return true;
                }
            }
            false
        })
        .await
        .map_err(|e| e.to_string())?;

    let total = summaries.len();
    let mut imported = 0usize;
    let mut updated = 0usize;
    let mut skipped = 0usize;
    let mut errors = 0usize;
    let mut last_error: Option<String> = None;
    let mut changed_ids = Vec::new();

    for (idx, item) in summaries.iter().enumerate() {
        if state.sync_cancel.load(Ordering::Relaxed) {
            break;
        }
        let _ = app.emit(
            "gemini-sync-progress",
            GeminiSyncProgress {
                phase: "syncing".to_string(),
                current: idx + 1,
                total,
                imported,
                updated,
                skipped,
                errors,
                chat_title: Some(item.title.clone()),
                provider: Some("perplexity".to_string()),
                ..Default::default()
            },
        );

        let existing = store.read_chat(&format!("perplexity_{}", item.slug)).ok().flatten();
        if !full_resync
            && let Some(ref ex) = existing
            && item.updated_at.is_some_and(|u| ex.updated_at >= u)
        {
            skipped += 1;
            continue;
        }
        match client.fetch_thread(&item.slug).await {
            Ok(mut doc) => {
                doc.metadata["account_id"] = serde_json::json!("perplexity_default");
                doc.metadata["account_label"] = serde_json::json!(&account_label);
                if let Some(ref ex) = existing
                    && ex.content_hash == doc.content_hash
                {
                    skipped += 1;
                    continue;
                }
                if let Err(e) = store.write_chat(&doc) {
                    errors += 1;
                    last_error = Some(e.to_string());
                    continue;
                }
                if existing.is_some() {
                    updated += 1;
                } else {
                    imported += 1;
                }
                changed_ids.push(doc.id);
            }
            Err(e) => {
                errors += 1;
                let msg = e.to_string();
                let lower = msg.to_ascii_lowercase();
                let fatal = msg.contains("HTTP 401")
                    || msg.contains("HTTP 403")
                    || lower.contains("cloudflare")
                    || lower.contains("captcha");
                last_error = Some(msg);
                if fatal {
                    break;
                }
            }
        }
    }

    finish_desktop_sync(app, state, db, store, "perplexity", total, imported, updated, skipped, errors, last_error, changed_ids).await
}

#[allow(clippy::too_many_arguments)]
async fn finish_desktop_sync(
    app: &AppHandle,
    state: &AppState,
    db: &IndexDb,
    store: &ArchiveStore,
    provider: &str,
    total: usize,
    imported: usize,
    updated: usize,
    skipped: usize,
    errors: usize,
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
        let _ = app.emit(
            "archive-updated",
            IndexUpdateEvent {
                updated_chat_ids: changed_ids,
                removed_chat_ids: Vec::new(),
                updated_annotation_chat_ids: Vec::new(),
            },
        );
    }
    let phase = if state.sync_cancel.load(Ordering::Relaxed) {
        "cancelled"
    } else if errors > 0 && imported == 0 && updated == 0 && skipped == 0 {
        "error"
    } else {
        "done"
    };
    let _ = app.emit(
        "gemini-sync-progress",
        GeminiSyncProgress {
            phase: phase.to_string(),
            current: total,
            total,
            imported,
            updated,
            skipped,
            errors,
            provider: Some(provider.to_string()),
            last_error,
            ..Default::default()
        },
    );
    Ok(())
}
