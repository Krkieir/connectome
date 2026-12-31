use std::sync::atomic::Ordering;
use std::time::Duration;

use chrono::Utc;
use connectome_core::cloud::{
    CLOUD_PROVIDER_NONE, CloudSyncConfig, CloudSyncDirection, CloudSyncEngine, CloudSyncProgress,
    CloudSyncSnapshot, DropboxService, FilenService, GoogleDriveService, OAuthStartResult,
    RemoteFolder, SeafileService, WebDavService, build_cloud_sync_snapshot, find_cloud_service,
    load_cloud_persisted_status, load_cloud_sync_config, save_cloud_persisted_status,
    save_cloud_sync_config,
};
use connectome_index::{GraphConfig, IndexUpdateEvent, rebuild_graph_edges, sync_from_archive};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::state::AppState;

const CHANGE_SYNC_DEBOUNCE: Duration = Duration::from_secs(10);
const CHANGE_SYNC_MAX_WAIT: Duration = Duration::from_secs(30);
const POST_SYNC_COOLDOWN_MS: u64 = 3_000;

struct DesktopCloudSyncGuard {
    app_handle: AppHandle,
}

impl Drop for DesktopCloudSyncGuard {
    fn drop(&mut self) {
        let state = self.app_handle.state::<AppState>();
        let now_ms = Utc::now().timestamp_millis().max(0) as u64;
        state
            .cloud_sync_last_finished_ms
            .store(now_ms, Ordering::Release);
        state.cloud_sync_in_progress.store(false, Ordering::Release);
        if let Ok(rt) = state.runtime.try_read()
            && let Some(ref w) = rt.watcher
        {
            w.set_paused(false);
        }
    }
}

fn is_cloud_configured(cache_dir: &std::path::Path, config: &CloudSyncConfig) -> bool {
    find_cloud_service(&config.provider).is_some_and(|s| {
        s.account(cache_dir).is_some()
            && config
                .folders
                .get(s.id())
                .is_some_and(|f| !f.id.trim().is_empty())
    })
}

/// Requests a debounced cloud upload after a local chat/annotation change.
pub fn request_cloud_sync_on_change(app_handle: &AppHandle) {
    let state = app_handle.state::<AppState>();
    if state.cloud_sync_in_progress.load(Ordering::Acquire) {
        return;
    }
    let last_ms = state.cloud_sync_last_finished_ms.load(Ordering::Acquire);
    let now_ms = Utc::now().timestamp_millis().max(0) as u64;
    if last_ms > 0 && now_ms.saturating_sub(last_ms) < POST_SYNC_COOLDOWN_MS {
        return;
    }
    let Ok(rt) = state.runtime.try_read() else {
        return;
    };
    let config = load_cloud_sync_config(&rt.local_cache_dir);
    if !config.sync_on_change
        || !config.direction.allows_up()
        || !is_cloud_configured(&rt.local_cache_dir, &config)
    {
        return;
    }
    state
        .cloud_sync_change_pending
        .store(true, Ordering::Release);
    state.cloud_sync_notify.notify_one();
}

#[derive(Debug, Clone, Serialize)]
pub struct StartCloudSyncResponse {
    pub started: bool,
    pub snapshot: CloudSyncSnapshot,
}

async fn current_snapshot(state: &AppState) -> CloudSyncSnapshot {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let running = state.cloud_sync_in_progress.load(Ordering::Acquire);
    let progress = state.last_cloud_sync_progress.read().await.clone();
    build_cloud_sync_snapshot(&cache_dir, running, progress)
}

#[tauri::command]
pub async fn get_cloud_sync_snapshot(state: State<'_, AppState>) -> Result<CloudSyncSnapshot, String> {
    Ok(current_snapshot(&state).await)
}

#[tauri::command]
pub async fn save_cloud_sync_config_cmd(
    config: CloudSyncConfig,
    state: State<'_, AppState>,
) -> Result<CloudSyncSnapshot, String> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    save_cloud_sync_config(&cache_dir, &config).map_err(|e| e.to_string())?;
    state.cloud_sync_notify.notify_one();
    Ok(current_snapshot(&state).await)
}

#[tauri::command]
pub async fn filen_sign_in_cmd(
    email: String,
    password: String,
    two_factor_code: String,
    state: State<'_, AppState>,
) -> Result<CloudSyncSnapshot, String> {
    if email.trim().is_empty() || password.is_empty() {
        return Err("Укажите email и пароль Filen".to_string());
    }
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    FilenService::sign_in(&cache_dir, &email, &password, &two_factor_code)
        .await
        .map_err(|e| e.to_string())?;

    let mut cfg = load_cloud_sync_config(&cache_dir);
    if cfg.provider == CLOUD_PROVIDER_NONE {
        cfg.provider = "filen".to_string();
        let _ = save_cloud_sync_config(&cache_dir, &cfg);
    }
    state.cloud_sync_notify.notify_one();
    Ok(current_snapshot(&state).await)
}

#[tauri::command]
pub async fn webdav_sign_in_cmd(
    provider: String,
    base_url: String,
    username: String,
    password: String,
    root_path: String,
    state: State<'_, AppState>,
) -> Result<CloudSyncSnapshot, String> {
    let service = match provider.as_str() {
        "nextcloud" => WebDavService::nextcloud(),
        "webdav" => WebDavService::webdav(),
        other => return Err(format!("Unsupported WebDAV provider: {other}")),
    };
    if base_url.trim().is_empty() || username.trim().is_empty() || password.is_empty() {
        return Err("Provide server URL, username, and password".to_string());
    }
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    service
        .sign_in(&cache_dir, &base_url, &username, &password, &root_path)
        .await
        .map_err(|e| e.to_string())?;

    let mut cfg = load_cloud_sync_config(&cache_dir);
    if cfg.provider == CLOUD_PROVIDER_NONE {
        cfg.provider = provider;
        let _ = save_cloud_sync_config(&cache_dir, &cfg);
    }
    state.cloud_sync_notify.notify_one();
    Ok(current_snapshot(&state).await)
}

#[tauri::command]
pub async fn seafile_sign_in_cmd(
    server_url: String,
    username: String,
    password: String,
    two_factor_code: String,
    state: State<'_, AppState>,
) -> Result<CloudSyncSnapshot, String> {
    if server_url.trim().is_empty() || username.trim().is_empty() || password.is_empty() {
        return Err("Provide Seafile server URL, username/email, and password".to_string());
    }
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    SeafileService::sign_in(
        &cache_dir,
        &server_url,
        &username,
        &password,
        &two_factor_code,
    )
    .await
    .map_err(|e| e.to_string())?;

    let mut cfg = load_cloud_sync_config(&cache_dir);
    if cfg.provider == CLOUD_PROVIDER_NONE {
        cfg.provider = "seafile".to_string();
        let _ = save_cloud_sync_config(&cache_dir, &cfg);
    }
    state.cloud_sync_notify.notify_one();
    Ok(current_snapshot(&state).await)
}

#[tauri::command]
pub async fn cloud_oauth_start_cmd(
    provider: String,
    client_id: String,
    client_secret: Option<String>,
    redirect_uri: Option<String>,
    state: State<'_, AppState>,
) -> Result<OAuthStartResult, String> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    match provider.as_str() {
        "dropbox" => DropboxService::start_oauth(
            &cache_dir,
            &client_id,
            client_secret.as_deref(),
            redirect_uri.as_deref(),
        ),
        "gdrive" => GoogleDriveService::start_oauth(
            &cache_dir,
            &client_id,
            client_secret.as_deref(),
            redirect_uri.as_deref(),
        ),
        other => return Err(format!("Unsupported OAuth cloud provider: {other}")),
    }
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn cloud_oauth_complete_cmd(
    provider: String,
    code_or_url: String,
    state: State<'_, AppState>,
) -> Result<CloudSyncSnapshot, String> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    match provider.as_str() {
        "dropbox" => {
            DropboxService::complete_oauth(&cache_dir, &code_or_url)
                .await
                .map_err(|e| e.to_string())?;
        }
        "gdrive" => {
            GoogleDriveService::complete_oauth(&cache_dir, &code_or_url)
                .await
                .map_err(|e| e.to_string())?;
        }
        other => return Err(format!("Unsupported OAuth cloud provider: {other}")),
    }
    let mut cfg = load_cloud_sync_config(&cache_dir);
    if cfg.provider == CLOUD_PROVIDER_NONE {
        cfg.provider = provider;
        let _ = save_cloud_sync_config(&cache_dir, &cfg);
    }
    state.cloud_sync_notify.notify_one();
    Ok(current_snapshot(&state).await)
}

#[tauri::command]
pub async fn cloud_sign_out_cmd(
    provider: String,
    state: State<'_, AppState>,
) -> Result<CloudSyncSnapshot, String> {
    let service = find_cloud_service(&provider)
        .ok_or_else(|| format!("Неизвестный провайдер облака: {provider}"))?;
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    service.sign_out(&cache_dir).map_err(|e| e.to_string())?;
    let mut cfg = load_cloud_sync_config(&cache_dir);
    if cfg.provider == provider {
        cfg.provider = CLOUD_PROVIDER_NONE.to_string();
        let _ = save_cloud_sync_config(&cache_dir, &cfg);
    }
    state.cloud_sync_notify.notify_one();
    Ok(current_snapshot(&state).await)
}

#[tauri::command]
pub async fn cloud_list_folders_cmd(
    provider: String,
    parent_id: String,
    state: State<'_, AppState>,
) -> Result<Vec<RemoteFolder>, String> {
    let service = find_cloud_service(&provider)
        .ok_or_else(|| format!("Провайдер {provider} не поддерживается"))?;
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let storage = service.storage(&cache_dir).map_err(|e| e.to_string())?;
    let listing = storage.list(&parent_id).await.map_err(|e| e.to_string())?;
    let mut folders = listing.folders;
    folders.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(folders)
}

#[tauri::command]
pub async fn cloud_create_folder_cmd(
    provider: String,
    parent_id: String,
    name: String,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("Название папки не может быть пустым".to_string());
    }
    let service = find_cloud_service(&provider)
        .ok_or_else(|| format!("Провайдер {provider} не поддерживается"))?;
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let storage = service.storage(&cache_dir).map_err(|e| e.to_string())?;
    storage
        .create_folder(&parent_id, trimmed)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn cloud_sync_now_cmd(
    app_handle: AppHandle,
    state: State<'_, AppState>,
) -> Result<StartCloudSyncResponse, String> {
    let started = spawn_cloud_sync_job(app_handle.clone()).await?;
    Ok(StartCloudSyncResponse {
        started,
        snapshot: current_snapshot(&state).await,
    })
}

#[tauri::command]
pub async fn cloud_cancel_sync_cmd(
    state: State<'_, AppState>,
) -> Result<CloudSyncSnapshot, String> {
    state.cloud_sync_cancel.store(true, Ordering::Release);
    Ok(current_snapshot(&state).await)
}

async fn spawn_cloud_sync_job(app_handle: AppHandle) -> Result<bool, String> {
    let state = app_handle.state::<AppState>();
    if state
        .cloud_sync_in_progress
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Ok(false);
    }
    state
        .cloud_sync_change_pending
        .store(false, Ordering::Release);

    let (cache_dir, store_opt, db) = {
        let rt = state.runtime.read().await;
        if let Some(ref w) = rt.watcher {
            w.set_paused(true);
        }
        (
            rt.local_cache_dir.clone(),
            rt.store.clone(),
            rt.db.clone(),
        )
    };
    let guard = DesktopCloudSyncGuard {
        app_handle: app_handle.clone(),
    };
    let notify_guard = crate::sync_notify::SyncNotifyGuard::start(
        &app_handle,
        crate::sync_notify::SyncSlot::Cloud,
        "Синхронизация Filen",
        "Подготовка…",
    );

    let Some(store) = store_opt else {
        drop(guard);
        return Err("Папка архива не выбрана".to_string());
    };
    let config = load_cloud_sync_config(&cache_dir);
    let Some(service) = find_cloud_service(&config.provider) else {
        drop(guard);
        return Err("Сначала выберите и подключите облачный сервис".to_string());
    };
    if config.direction == CloudSyncDirection::Off {
        drop(guard);
        return Err("Облачная синхронизация отключена в настройках направления".to_string());
    }
    let Some(folder) = config.folders.get(service.id()).cloned() else {
        drop(guard);
        return Err("Выберите папку в облаке для синхронизации архива".to_string());
    };
    if folder.id.trim().is_empty() {
        drop(guard);
        return Err("Выберите папку в облаке для синхронизации архива".to_string());
    }
    let storage = match service.storage(&cache_dir) {
        Ok(s) => s,
        Err(e) => {
            drop(guard);
            return Err(e.to_string());
        }
    };

    state.cloud_sync_cancel.store(false, Ordering::Release);
    let up = config.direction.allows_up();
    let down = config.direction.allows_down();
    let service_id = service.id().to_string();
    let cancel = state.cloud_sync_cancel.clone();
    let last_prog = state.last_cloud_sync_progress.clone();
    let handle_clone = app_handle.clone();

    tokio::spawn(async move {
        let _guard = guard;
        let mut notify_guard = notify_guard;
        let engine = CloudSyncEngine::new(
            service_id,
            store.clone(),
            cache_dir.clone(),
            storage,
            folder.id,
            up,
            down,
        );

        let mut last_emit = std::time::Instant::now()
            .checked_sub(Duration::from_secs(10))
            .unwrap_or_else(std::time::Instant::now);
        let result = engine
            .run(&cancel, |prog: CloudSyncProgress| {
                crate::sync_notify::report_cloud_progress(&handle_clone, &prog);
                let is_terminal = prog.phase == "done" || prog.phase == "listing_local";
                if is_terminal || last_emit.elapsed() >= Duration::from_millis(200) {
                    last_emit = std::time::Instant::now();
                    if let Ok(mut g) = last_prog.try_write() {
                        *g = Some(prog.clone());
                    }
                    let _ = handle_clone.emit("cloud-sync-progress", &prog);
                }
            })
            .await;

        let mut persisted = load_cloud_persisted_status(&cache_dir);
        persisted.last_sync_ms = Some(Utc::now().timestamp_millis());
        match result {
            Ok(run) => {
                let (title, text, is_err) = crate::sync_notify::format_cloud_result(&run.summary);
                notify_guard.set_result(title, text, is_err);
                persisted.last_error = None;
                persisted.file_count = run.file_count;
                persisted.conflicts = run.summary.conflict_notes.clone();
                persisted.last_summary = Some(run.summary);
                persisted.recent_log = run.log_lines;
                let _ = save_cloud_persisted_status(&cache_dir, &persisted);

                if run.had_local_changes {
                    let db_c = db.clone();
                    let store_c = store.clone();
                    let sync_res = tokio::task::spawn_blocking(move || {
                        let report = sync_from_archive(&db_c, &store_c)?;
                        let _ = rebuild_graph_edges(&db_c, &store_c, &GraphConfig::default());
                        Ok::<_, connectome_index::IndexError>(report)
                    })
                    .await;
                    if let Ok(Ok(report)) = sync_res {
                        let _ = handle_clone.emit(
                            "archive-updated",
                            IndexUpdateEvent {
                                updated_chat_ids: report.added_or_updated_chats,
                                removed_chat_ids: report.removed_chats,
                                updated_annotation_chat_ids: report.updated_annotations,
                            },
                        );
                    }
                }
            }
            Err(err) => {
                let msg = err.to_string();
                notify_guard.set_result("Синхронизация Filen", msg.clone(), true);
                persisted.last_error = Some(msg.clone());
                persisted.recent_log.push(format!("Ошибка: {msg}"));
                let _ = save_cloud_persisted_status(&cache_dir, &persisted);
                let err_prog = CloudSyncProgress {
                    phase: "error".to_string(),
                    done: 0,
                    total: 0,
                    current_path: Some(msg),
                };
                *last_prog.write().await = Some(err_prog.clone());
                let _ = handle_clone.emit("cloud-sync-progress", &err_prog);
            }
        }
    });

    Ok(true)
}

pub fn spawn_cloud_sync_scheduler(app_handle: AppHandle) {
    tokio::spawn(async move {
        loop {
            let state = app_handle.state::<AppState>();
            if state
                .cloud_sync_change_pending
                .swap(false, Ordering::AcqRel)
            {
                let started = tokio::time::Instant::now();
                loop {
                    let elapsed = started.elapsed();
                    if elapsed >= CHANGE_SYNC_MAX_WAIT {
                        break;
                    }
                    let wait = CHANGE_SYNC_DEBOUNCE.min(CHANGE_SYNC_MAX_WAIT - elapsed);
                    tokio::select! {
                        _ = tokio::time::sleep(wait) => break,
                        _ = state.cloud_sync_notify.notified() => {
                            if !state.cloud_sync_change_pending.swap(false, Ordering::AcqRel) {
                                break;
                            }
                        }
                    }
                }
                let cache_dir = state.runtime.read().await.local_cache_dir.clone();
                let config = load_cloud_sync_config(&cache_dir);
                if config.sync_on_change
                    && config.direction.allows_up()
                    && is_cloud_configured(&cache_dir, &config)
                {
                    let _ = spawn_cloud_sync_job(app_handle.clone()).await;
                }
                continue;
            }

            let cache_dir = state.runtime.read().await.local_cache_dir.clone();
            let config = load_cloud_sync_config(&cache_dir);
            let configured = is_cloud_configured(&cache_dir, &config);

            if !configured
                || config.direction == CloudSyncDirection::Off
                || config.interval_minutes == 0
            {
                state.cloud_sync_notify.notified().await;
                continue;
            }

            let interval = Duration::from_secs(u64::from(config.interval_minutes.max(5)) * 60);
            tokio::select! {
                _ = tokio::time::sleep(interval) => {
                    let _ = spawn_cloud_sync_job(app_handle.clone()).await;
                }
                _ = state.cloud_sync_notify.notified() => {}
            }
        }
    });
}
