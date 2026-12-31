#[cfg(not(mobile))]
use std::fs;
use std::path::Path;
#[cfg(not(mobile))]
use std::sync::Mutex;
#[cfg(not(mobile))]
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
#[cfg(not(mobile))]
use std::time::Duration;

use connectome_core::{
    ArchiveStore, DEFAULT_EARLY_STOP_THRESHOLD, DeepSeekSyncClient, DeltaEarlyStop,
    GrokSyncClient, PerplexitySyncClient, download_deepseek_doc_attachments,
    download_perplexity_doc_attachments,
    is_sync_history_complete, load_deepseek_session_file, load_grok_session_file,
    load_perplexity_session_file,
    remove_deepseek_session_file, remove_grok_session_file, remove_perplexity_session_file,
    save_deepseek_session_file, save_grok_session_file,
    save_perplexity_session_file, set_sync_history_complete, update_deepseek_session_identity,
    update_grok_session_identity, update_perplexity_session_identity, ProviderAccountSummary,
    list_provider_accounts as core_list_provider_accounts,
    remove_provider_account as core_remove_provider_account,
    rename_provider_account as core_rename_provider_account,
    set_active_provider_account as core_set_active_provider_account,
    upsert_provider_account as core_upsert_provider_account,
};
#[cfg(any(not(mobile), target_os = "android"))]
use connectome_core::parse_deepseek_user_token;
use connectome_index::{GraphConfig, IndexDb, IndexUpdateEvent, rebuild_graph_edges, sync_from_archive};
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};
#[cfg(not(mobile))]
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

use crate::commands::{GeminiSyncProgress, SyncFlagReset, spawn_auto_process};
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

#[cfg(not(mobile))]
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

#[cfg(any(not(mobile), target_os = "android"))]
const DEEPSEEK_URL: &str = "https://chat.deepseek.com/";

/// Reads `localStorage.userToken`, the Bearer token DeepSeek's API requires. Returns `None`
/// while the window is not signed in, shows another site (OAuth), or does not answer in time.
#[cfg(not(mobile))]
async fn read_deepseek_token(win: &tauri::WebviewWindow) -> Option<String> {
    const SCRIPT: &str = "(() => { try { return location.hostname === 'chat.deepseek.com' \
        ? localStorage.getItem('userToken') : null; } catch { return null; } })()";
    let (tx, rx) = tokio::sync::oneshot::channel::<String>();
    let tx = Mutex::new(Some(tx));
    win.eval_with_callback(SCRIPT, move |result| {
        if let Ok(mut slot) = tx.lock()
            && let Some(tx) = slot.take()
        {
            let _ = tx.send(result);
        }
    })
    .ok()?;
    let result = tokio::time::timeout(Duration::from_secs(2), rx).await.ok()?.ok()?;
    let raw = serde_json::from_str::<Option<String>>(&result).ok()??;
    parse_deepseek_user_token(&raw)
}

/// Saves the login of an open DeepSeek window. A window that is not signed in never replaces a
/// stored session that has a token.
#[cfg(not(mobile))]
async fn capture_deepseek_session(win: &tauri::WebviewWindow, cache_dir: &Path) -> bool {
    let token = read_deepseek_token(win).await;
    let existing = load_deepseek_session_file(cache_dir);
    if token.is_none() && existing.is_some_and(|s| s.is_authenticated()) {
        return false;
    }
    let cookies = collect_cookies_for(win, DEEPSEEK_URL);
    if token.is_none() && cookies.is_none() {
        return false;
    }
    save_deepseek_session_file(
        cache_dir,
        cookies.as_deref().unwrap_or_default(),
        token.as_deref(),
        None,
        "webview",
    )
    .is_ok()
}

#[tauri::command]
pub async fn open_deepseek_login(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
        const SCRIPT: &str = "(() => { try { return location.hostname === 'chat.deepseek.com' \
            ? localStorage.getItem('userToken') : null; } catch { return null; } })()";
        let res = crate::android_login::open_login(
            &app,
            crate::android_login::LoginRequest {
                profile_name: "deepseek".to_string(),
                title: "Вход в DeepSeek".to_string(),
                start_url: DEEPSEEK_URL.to_string(),
                cookie_urls: vec![DEEPSEEK_URL.to_string()],
                js_eval_host: Some("chat.deepseek.com".to_string()),
                js_eval_script: Some(SCRIPT.to_string()),
                auto_finish_url: None,
                auto_finish_cookie: None,
            },
        )
        .await?;
        let token = res
            .eval_result
            .as_deref()
            .and_then(|raw| serde_json::from_str::<Option<String>>(raw).ok().flatten())
            .and_then(|raw| parse_deepseek_user_token(&raw));
        let existing = load_deepseek_session_file(&local_cache_dir);
        if token.is_none() && existing.is_some_and(|s| s.is_authenticated()) {
            return Ok(());
        }
        let jar = crate::android_login::merge_cookie_jar(&res.cookies, &[DEEPSEEK_URL]);
        let cookies = crate::android_login::format_cookie_header(&jar);
        if token.is_some() || cookies.is_some() {
            let _ = save_deepseek_session_file(
                &local_cache_dir,
                cookies.as_deref().unwrap_or_default(),
                token.as_deref(),
                None,
                "webview",
            );
            let _ = app.emit("deepseek-auth-updated", ());
        }
        return Ok(());
    }
    #[cfg(all(mobile, not(target_os = "android")))]
    {
        let _ = (app, state);
        return Err("Вход через всплывающее окно недоступен на этой платформе — используйте ручной ввод cookie/токена или синхронизацию".to_string());
    }
    #[cfg(not(mobile))]
    {
    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
    if let Some(existing) = app.get_webview_window("deepseek-login") {
        let _ = existing.set_focus();
        return Ok(());
    }
    let profile_dir = local_cache_dir.join("profiles/deepseek");
    fs::create_dir_all(&profile_dir).map_err(|e| e.to_string())?;
    let url = DEEPSEEK_URL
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
    let closing = AtomicBool::new(false);
    win.on_window_event(move |event| {
        // The token can only be read asynchronously, so the window is kept open until it has
        // been. A second close request goes through at once.
        if let tauri::WindowEvent::CloseRequested { api, .. } = event
            && !closing.swap(true, Ordering::AcqRel)
        {
            api.prevent_close();
            let (win, app, cache_dir) =
                (win_clone.clone(), app_for_close.clone(), cache_for_close.clone());
            tauri::async_runtime::spawn(async move {
                if capture_deepseek_session(&win, &cache_dir).await {
                    let _ = app.emit("deepseek-auth-updated", ());
                }
                let _ = win.destroy();
            });
        }
    });
    Ok(())
    }
}

#[tauri::command]
pub async fn check_deepseek_auth(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<DeepSeekAuthStatus, String> {
    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
    #[cfg(not(mobile))]
    if let Some(win) = app.get_webview_window("deepseek-login") {
        capture_deepseek_session(&win, &local_cache_dir).await;
    }
    #[cfg(mobile)]
    let _ = &app;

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
            authenticated: s.is_authenticated(),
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
    #[cfg(not(mobile))]
    if let Some(win) = app.get_webview_window("deepseek-login") {
        // Not `close()`: that would save the session again.
        let _ = win.destroy();
    }
    #[cfg(target_os = "android")]
    crate::android_login::clear_profile(&app, "deepseek").await;
    #[cfg(all(mobile, not(target_os = "android")))]
    let _ = &app;
    remove_deepseek_session_file(&local_cache_dir)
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
    let mut _sync_notify = crate::sync_notify::SyncNotifyGuard::start(
        &app,
        crate::sync_notify::SyncSlot::Chats,
        "Синхронизация DeepSeek",
        "Подготовка…",
    );
    let res = run_desktop_deepseek_sync(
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
    .await;
    match &res {
        Ok(Some(err)) => _sync_notify.set_result("Синхронизация DeepSeek", err.clone(), false),
        Ok(None) => _sync_notify.set_result("Синхронизация DeepSeek", "Готово", false),
        Err(err) => _sync_notify.set_result("Синхронизация DeepSeek", err.clone(), true),
    }
    res.map(|_| ())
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
) -> Result<Option<String>, String> {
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
                    return true;
                }
            }
            false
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
        crate::sync_notify::report_chat_progress(app, &prog);
        let _ = app.emit("gemini-sync-progress", prog);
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

    finish_desktop_sync(app, state, db, store, "deepseek", total, imported, updated, skipped, errors, media_downloaded, last_error, changed_ids).await
}

// ---------- Perplexity Desktop ----------

#[tauri::command]
pub async fn open_perplexity_login(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
        let res = crate::android_login::open_login(
            &app,
            crate::android_login::LoginRequest {
                profile_name: "perplexity".to_string(),
                title: "Вход в Perplexity".to_string(),
                start_url: "https://www.perplexity.ai/".to_string(),
                cookie_urls: vec!["https://www.perplexity.ai/".to_string()],
                js_eval_host: None,
                js_eval_script: None,
                auto_finish_url: None,
                auto_finish_cookie: None,
            },
        )
        .await?;
        let jar = crate::android_login::merge_cookie_jar(
            &res.cookies,
            &["https://www.perplexity.ai/"],
        );
        if let Some(header) = crate::android_login::format_cookie_header(&jar) {
            let _ = save_perplexity_session_file(&local_cache_dir, &header, None, "webview");
            let _ = app.emit("perplexity-auth-updated", ());
        }
        return Ok(());
    }
    #[cfg(all(mobile, not(target_os = "android")))]
    {
        let _ = (app, state);
        return Err("Вход через всплывающее окно недоступен на этой платформе — используйте ручной ввод cookie/токена или синхронизацию".to_string());
    }
    #[cfg(not(mobile))]
    {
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
}

#[tauri::command]
pub async fn check_perplexity_auth(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PerplexityAuthStatus, String> {
    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
    #[cfg(not(mobile))]
    if let Some(win) = app.get_webview_window("perplexity-login")
        && let Some(header) = collect_cookies_for(&win, "https://www.perplexity.ai/")
    {
        let _ = save_perplexity_session_file(&local_cache_dir, &header, None, "webview");
    }
    #[cfg(mobile)]
    let _ = &app;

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
    #[cfg(not(mobile))]
    if let Some(win) = app.get_webview_window("perplexity-login") {
        let _ = win.close();
    }
    #[cfg(target_os = "android")]
    crate::android_login::clear_profile(&app, "perplexity").await;
    #[cfg(all(mobile, not(target_os = "android")))]
    let _ = &app;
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
    let mut _sync_notify = crate::sync_notify::SyncNotifyGuard::start(
        &app,
        crate::sync_notify::SyncSlot::Chats,
        "Синхронизация Perplexity",
        "Подготовка…",
    );
    let res = run_desktop_perplexity_sync(
        &app,
        &state,
        &cache_dir,
        &db,
        &store,
        &session.cookie_header,
        session.user_agent.as_deref(),
        full,
    )
    .await;
    match &res {
        Ok(Some(err)) => _sync_notify.set_result("Синхронизация Perplexity", err.clone(), false),
        Ok(None) => _sync_notify.set_result("Синхронизация Perplexity", "Готово", false),
        Err(err) => _sync_notify.set_result("Синхронизация Perplexity", err.clone(), true),
    }
    res.map(|_| ())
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
) -> Result<Option<String>, String> {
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
                    return true;
                }
            }
            false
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
        crate::sync_notify::report_chat_progress(app, &prog);
        let _ = app.emit("gemini-sync-progress", prog);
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

    finish_desktop_sync(app, state, db, store, "perplexity", total, imported, updated, skipped, errors, media_downloaded, last_error, changed_ids).await
}

// ---------- Grok ----------

#[tauri::command]
pub async fn open_grok_login(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
        let res = crate::android_login::open_login(
            &app,
            crate::android_login::LoginRequest {
                profile_name: "grok".to_string(),
                title: "Вход в Grok".to_string(),
                start_url: "https://grok.com/".to_string(),
                cookie_urls: vec!["https://grok.com/".to_string()],
                js_eval_host: None,
                js_eval_script: None,
                auto_finish_url: None,
                auto_finish_cookie: None,
            },
        )
        .await?;
        let jar = crate::android_login::merge_cookie_jar(&res.cookies, &["https://grok.com/"]);
        if let Some(header) = crate::android_login::format_cookie_header(&jar) {
            let _ = save_grok_session_file(&local_cache_dir, &header, None, "webview");
            let _ = app.emit("grok-auth-updated", ());
        }
        return Ok(());
    }
    #[cfg(all(mobile, not(target_os = "android")))]
    {
        let _ = (app, state);
        return Err("Вход через всплывающее окно недоступен на этой платформе — используйте ручной ввод cookie или импорт ZIP/JSON".to_string());
    }
    #[cfg(not(mobile))]
    {
        let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
        if let Some(existing) = app.get_webview_window("grok-login") {
            let _ = existing.set_focus();
            return Ok(());
        }
        let profile_dir = local_cache_dir.join("profiles/grok");
        fs::create_dir_all(&profile_dir).map_err(|e| e.to_string())?;
        let url = "https://grok.com/"
            .parse::<tauri::Url>()
            .map_err(|e| e.to_string())?;

        let app_for_close = app.clone();
        let cache_for_close = local_cache_dir.clone();
        let win = WebviewWindowBuilder::new(&app, "grok-login", WebviewUrl::External(url))
            .title("Вход в Grok")
            .data_directory(profile_dir)
            .inner_size(1024.0, 760.0)
            .build()
            .map_err(|e| e.to_string())?;

        let win_clone = win.clone();
        win.on_window_event(move |event| {
            if let tauri::WindowEvent::CloseRequested { .. } = event
                && let Some(header) = collect_cookies_for(&win_clone, "https://grok.com/")
            {
                let _ = save_grok_session_file(&cache_for_close, &header, None, "webview");
                let _ = app_for_close.emit("grok-auth-updated", ());
            }
        });
        Ok(())
    }
}

#[tauri::command]
pub async fn check_grok_auth(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PerplexityAuthStatus, String> {
    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
    #[cfg(not(mobile))]
    if let Some(win) = app.get_webview_window("grok-login")
        && let Some(header) = collect_cookies_for(&win, "https://grok.com/")
    {
        let _ = save_grok_session_file(&local_cache_dir, &header, None, "webview");
    }
    #[cfg(mobile)]
    let _ = &app;

    if let Some(s) = load_grok_session_file(&local_cache_dir)
        && s.email.is_none()
        && let Ok(client) = GrokSyncClient::new(&s.cookie_header, s.user_agent.as_deref())
        && let Ok(info) = client.fetch_session_info().await
    {
        let _ = update_grok_session_identity(
            &local_cache_dir,
            info.email.as_deref(),
            info.email.as_deref().or(info.username.as_deref()),
        );
    }

    Ok(match load_grok_session_file(&local_cache_dir) {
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
pub async fn set_grok_manual_auth(
    cookie_header: String,
    user_agent: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PerplexityAuthStatus, String> {
    let cookie = cookie_header.trim();
    if cookie.is_empty() {
        return Err("Укажите Cookie от Grok".to_string());
    }
    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
    save_grok_session_file(&local_cache_dir, cookie, user_agent.as_deref(), "manual")?;
    check_grok_auth(app, state).await
}

#[tauri::command]
pub async fn logout_grok(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    #[cfg(not(mobile))]
    if let Some(win) = app.get_webview_window("grok-login") {
        let _ = win.close();
    }
    #[cfg(target_os = "android")]
    crate::android_login::clear_profile(&app, "grok").await;
    #[cfg(all(mobile, not(target_os = "android")))]
    let _ = &app;
    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
    remove_grok_session_file(&local_cache_dir)
}

#[tauri::command]
pub async fn cancel_grok_sync(state: State<'_, AppState>) -> Result<(), String> {
    state.sync_cancel.store(true, Ordering::Release);
    Ok(())
}

#[tauri::command]
pub async fn start_grok_sync(
    full_resync: Option<bool>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let full = full_resync.unwrap_or(false);
    if state.sync_in_progress.swap(true, Ordering::AcqRel) {
        return Err("Синхронизация уже выполняется".to_string());
    }
    let _reset_guard = SyncFlagReset(state.sync_in_progress.clone());
    state.sync_cancel.store(false, Ordering::Release);

    let (cache_dir, db, store) = {
        let rt = state.runtime.read().await;
        if let Some(w) = &rt.watcher {
            w.set_paused(true);
        }
        let Some(store) = rt.store.clone() else {
            if let Some(w) = &rt.watcher {
                w.set_paused(false);
            }
            return Err("Папка архива не настроена".to_string());
        };
        (rt.local_cache_dir.clone(), rt.db.clone(), store)
    };

    let Some(session) = load_grok_session_file(&cache_dir) else {
        if let Some(w) = &state.runtime.read().await.watcher {
            w.set_paused(false);
        }
        return Err("Сессия Grok не настроена. Войдите или вставьте Cookie.".to_string());
    };

    let res = run_desktop_grok_sync(
        &app,
        &state,
        &cache_dir,
        &db,
        &store,
        &session.cookie_header,
        session.user_agent.as_deref(),
        full,
    )
    .await;

    if let Some(w) = &state.runtime.read().await.watcher {
        w.set_paused(false);
    }
    res.map(|_| ())
}

#[allow(clippy::too_many_arguments)]
pub async fn run_desktop_grok_sync(
    app: &AppHandle,
    state: &AppState,
    cache_dir: &Path,
    db: &IndexDb,
    store: &ArchiveStore,
    cookie_header: &str,
    user_agent: Option<&str>,
    full_resync: bool,
) -> Result<Option<String>, String> {
    let client = GrokSyncClient::new(cookie_header, user_agent).map_err(|e| e.to_string())?;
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
        crate::sync_notify::report_chat_progress(app, &prog);
        let _ = app.emit("gemini-sync-progress", prog);
    }

    if errors == 0 && !state.sync_cancel.load(Ordering::Relaxed) {
        set_sync_history_complete(cache_dir, store.root(), &history_source, true);
    }

    finish_desktop_sync(app, state, db, store, "grok", total, imported, updated, skipped, errors, 0, last_error, changed_ids).await
}

/// Returns `last_error`, so that auto-sync can pause on auth/CAPTCHA failures.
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
    media_downloaded: usize,
    last_error: Option<String>,
    changed_ids: Vec<String>,
) -> Result<Option<String>, String> {
    if !changed_ids.is_empty() {
        let db_c = db.clone();
        let store_c = store.clone();
        let _ = tokio::task::spawn_blocking(move || {
            let _ = sync_from_archive(&db_c, &store_c);
            let _ = rebuild_graph_edges(&db_c, &store_c, &GraphConfig::default());
        })
        .await;
        spawn_auto_process(app, db, store, changed_ids.clone());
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
    let prog = GeminiSyncProgress {
        phase: phase.to_string(),
        current: total,
        total,
        imported,
        updated,
        skipped,
        errors,
        media_downloaded,
        provider: Some(provider.to_string()),
        last_error: last_error.clone(),
        ..Default::default()
    };
    crate::sync_notify::report_chat_progress(app, &prog);
    let _ = app.emit("gemini-sync-progress", prog);
    Ok(last_error)
}

#[tauri::command]
pub async fn list_provider_accounts_cmd(
    state: State<'_, AppState>,
    provider: String,
) -> Result<Vec<ProviderAccountSummary>, String> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    core_list_provider_accounts(&cache_dir, &provider)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn upsert_provider_account_cmd(
    state: State<'_, AppState>,
    provider: String,
    account_id: Option<String>,
    label: Option<String>,
    cookie_header: String,
    token: Option<String>,
    user_agent: Option<String>,
    set_active: Option<bool>,
) -> Result<ProviderAccountSummary, String> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    core_upsert_provider_account(
        &cache_dir,
        &provider,
        account_id.as_deref(),
        label.as_deref(),
        &cookie_header,
        token.as_deref(),
        user_agent.as_deref(),
        "manual",
        set_active.unwrap_or(true),
    )
}

#[tauri::command]
pub async fn set_active_provider_account_cmd(
    state: State<'_, AppState>,
    provider: String,
    account_id: String,
) -> Result<Vec<ProviderAccountSummary>, String> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    core_set_active_provider_account(&cache_dir, &provider, &account_id)
}

#[tauri::command]
pub async fn rename_provider_account_cmd(
    state: State<'_, AppState>,
    provider: String,
    account_id: String,
    label: String,
) -> Result<Vec<ProviderAccountSummary>, String> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    core_rename_provider_account(&cache_dir, &provider, &account_id, &label)
}

#[tauri::command]
pub async fn remove_provider_account_cmd(
    state: State<'_, AppState>,
    provider: String,
    account_id: String,
) -> Result<Vec<ProviderAccountSummary>, String> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    core_remove_provider_account(&cache_dir, &provider, &account_id)
}
