use std::sync::atomic::Ordering;
use std::time::Duration;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::Utc;
use connectome_core::cloud::{
    CLOUD_PROVIDER_NONE, CloudPersistedStatus, CloudSyncConfig, CloudSyncDirection,
    CloudSyncEngine, CloudSyncProgress, CloudSyncSnapshot, DropboxService, FilenService,
    GoogleDriveService, OAuthStartResult, RemoteFolder, SeafileService, WebDavService,
    build_cloud_sync_snapshot, find_cloud_service, load_cloud_persisted_status,
    load_cloud_sync_config, save_cloud_persisted_status, save_cloud_sync_config,
};
use connectome_index::{GraphConfig, IndexUpdateEvent, rebuild_graph_edges, sync_from_archive};
use serde::{Deserialize, Serialize};

use crate::routes::api::{ApiErrorBody, ApiResult, api_err};
use crate::state::{AppState, ServerEvent};

const CHANGE_SYNC_DEBOUNCE: Duration = Duration::from_secs(10);
const CHANGE_SYNC_MAX_WAIT: Duration = Duration::from_secs(30);
const POST_SYNC_COOLDOWN_MS: u64 = 3_000;

struct CloudSyncResetGuard {
    state: AppState,
}

impl Drop for CloudSyncResetGuard {
    fn drop(&mut self) {
        let now_ms = Utc::now().timestamp_millis().max(0) as u64;
        self.state
            .cloud_sync_last_finished_ms
            .store(now_ms, Ordering::Release);
        self.state
            .cloud_sync_in_progress
            .store(false, Ordering::Release);
        if let Ok(rt) = self.state.runtime.try_read()
            && let Some(ref watcher) = rt.watcher
        {
            watcher.set_paused(false);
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
pub fn request_cloud_sync_on_change(state: &AppState) {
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

#[derive(Debug, Deserialize)]
pub struct FilenLoginRequest {
    pub email: String,
    pub password: String,
    #[serde(default)]
    pub two_factor_code: String,
}

#[derive(Debug, Deserialize)]
pub struct ListFoldersRequest {
    pub parent_id: String,
}

#[derive(Debug, Deserialize)]
pub struct CreateFolderRequest {
    pub parent_id: String,
    pub name: String,
}

#[derive(Debug, Serialize)]
pub struct CreateFolderResponse {
    pub id: String,
}

#[derive(Debug, Serialize)]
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

pub async fn get_cloud_status(State(state): State<AppState>) -> ApiResult<CloudSyncSnapshot> {
    Ok(Json(current_snapshot(&state).await))
}

pub async fn save_cloud_config(
    State(state): State<AppState>,
    Json(config): Json<CloudSyncConfig>,
) -> ApiResult<CloudSyncSnapshot> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    save_cloud_sync_config(&cache_dir, &config)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    state.cloud_sync_notify.notify_one();
    Ok(Json(current_snapshot(&state).await))
}

pub async fn filen_login(
    State(state): State<AppState>,
    Json(req): Json<FilenLoginRequest>,
) -> ApiResult<CloudSyncSnapshot> {
    if req.email.trim().is_empty() || req.password.is_empty() {
        return Err(api_err(
            StatusCode::BAD_REQUEST,
            "Укажите email и пароль Filen",
        ));
    }
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    FilenService::sign_in(&cache_dir, &req.email, &req.password, &req.two_factor_code)
        .await
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;

    let mut cfg = load_cloud_sync_config(&cache_dir);
    if cfg.provider == CLOUD_PROVIDER_NONE {
        cfg.provider = "filen".to_string();
        let _ = save_cloud_sync_config(&cache_dir, &cfg);
    }
    state.cloud_sync_notify.notify_one();
    Ok(Json(current_snapshot(&state).await))
}

#[derive(Debug, Deserialize)]
pub struct WebDavLoginRequest {
    pub provider: String,
    pub base_url: String,
    pub username: String,
    pub password: String,
    #[serde(default)]
    pub root_path: String,
}

pub async fn webdav_login(
    State(state): State<AppState>,
    Json(req): Json<WebDavLoginRequest>,
) -> ApiResult<CloudSyncSnapshot> {
    let service = match req.provider.as_str() {
        "nextcloud" => WebDavService::nextcloud(),
        "webdav" => WebDavService::webdav(),
        other => {
            return Err(api_err(
                StatusCode::BAD_REQUEST,
                format!("Unsupported WebDAV provider: {other}"),
            ));
        }
    };
    if req.base_url.trim().is_empty() || req.username.trim().is_empty() || req.password.is_empty() {
        return Err(api_err(
            StatusCode::BAD_REQUEST,
            "Provide server URL, username, and password",
        ));
    }
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    service
        .sign_in(&cache_dir, &req.base_url, &req.username, &req.password, &req.root_path)
        .await
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;

    let mut cfg = load_cloud_sync_config(&cache_dir);
    if cfg.provider == CLOUD_PROVIDER_NONE {
        cfg.provider = req.provider;
        let _ = save_cloud_sync_config(&cache_dir, &cfg);
    }
    state.cloud_sync_notify.notify_one();
    Ok(Json(current_snapshot(&state).await))
}

#[derive(Debug, Deserialize)]
pub struct SeafileLoginRequest {
    pub server_url: String,
    pub username: String,
    pub password: String,
    #[serde(default)]
    pub two_factor_code: String,
}

pub async fn seafile_login(
    State(state): State<AppState>,
    Json(req): Json<SeafileLoginRequest>,
) -> ApiResult<CloudSyncSnapshot> {
    if req.server_url.trim().is_empty() || req.username.trim().is_empty() || req.password.is_empty()
    {
        return Err(api_err(
            StatusCode::BAD_REQUEST,
            "Provide Seafile server URL, username/email, and password",
        ));
    }
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    SeafileService::sign_in(
        &cache_dir,
        &req.server_url,
        &req.username,
        &req.password,
        &req.two_factor_code,
    )
    .await
    .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;

    let mut cfg = load_cloud_sync_config(&cache_dir);
    if cfg.provider == CLOUD_PROVIDER_NONE {
        cfg.provider = "seafile".to_string();
        let _ = save_cloud_sync_config(&cache_dir, &cfg);
    }
    state.cloud_sync_notify.notify_one();
    Ok(Json(current_snapshot(&state).await))
}

#[derive(Debug, Deserialize)]
pub struct CloudOAuthStartRequest {
    pub provider: String,
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub client_secret: Option<String>,
    #[serde(default)]
    pub redirect_uri: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CloudOAuthCompleteRequest {
    pub provider: String,
    pub code_or_url: String,
}

pub async fn cloud_oauth_start(
    State(state): State<AppState>,
    Json(req): Json<CloudOAuthStartRequest>,
) -> ApiResult<OAuthStartResult> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let res = match req.provider.as_str() {
        "dropbox" => DropboxService::start_oauth(
            &cache_dir,
            &req.client_id,
            req.client_secret.as_deref(),
            req.redirect_uri.as_deref(),
        ),
        "gdrive" => GoogleDriveService::start_oauth(
            &cache_dir,
            &req.client_id,
            req.client_secret.as_deref(),
            req.redirect_uri.as_deref(),
        ),
        other => {
            return Err(api_err(
                StatusCode::BAD_REQUEST,
                format!("Unsupported OAuth cloud provider: {other}"),
            ));
        }
    }
    .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(res))
}

pub async fn cloud_oauth_complete(
    State(state): State<AppState>,
    Json(req): Json<CloudOAuthCompleteRequest>,
) -> ApiResult<CloudSyncSnapshot> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    match req.provider.as_str() {
        "dropbox" => {
            DropboxService::complete_oauth(&cache_dir, &req.code_or_url)
                .await
                .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
        }
        "gdrive" => {
            GoogleDriveService::complete_oauth(&cache_dir, &req.code_or_url)
                .await
                .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
        }
        other => {
            return Err(api_err(
                StatusCode::BAD_REQUEST,
                format!("Unsupported OAuth cloud provider: {other}"),
            ));
        }
    }
    let mut cfg = load_cloud_sync_config(&cache_dir);
    if cfg.provider == CLOUD_PROVIDER_NONE {
        cfg.provider = req.provider;
        let _ = save_cloud_sync_config(&cache_dir, &cfg);
    }
    state.cloud_sync_notify.notify_one();
    Ok(Json(current_snapshot(&state).await))
}

pub async fn cloud_logout(
    State(state): State<AppState>,
    Path(provider): Path<String>,
) -> ApiResult<CloudSyncSnapshot> {
    let Some(service) = find_cloud_service(&provider) else {
        return Err(api_err(
            StatusCode::NOT_FOUND,
            format!("Неизвестный провайдер облака: {provider}"),
        ));
    };
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    service
        .sign_out(&cache_dir)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let mut cfg = load_cloud_sync_config(&cache_dir);
    if cfg.provider == provider {
        cfg.provider = CLOUD_PROVIDER_NONE.to_string();
        let _ = save_cloud_sync_config(&cache_dir, &cfg);
    }
    state.cloud_sync_notify.notify_one();
    Ok(Json(current_snapshot(&state).await))
}

pub async fn cloud_list_folders(
    State(state): State<AppState>,
    Path(provider): Path<String>,
    Json(req): Json<ListFoldersRequest>,
) -> ApiResult<Vec<RemoteFolder>> {
    let Some(service) = find_cloud_service(&provider) else {
        return Err(api_err(
            StatusCode::NOT_FOUND,
            format!("Провайдер {provider} не поддерживается"),
        ));
    };
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let storage = service
        .storage(&cache_dir)
        .map_err(|e| api_err(StatusCode::UNAUTHORIZED, e.to_string()))?;
    let listing = storage
        .list(&req.parent_id)
        .await
        .map_err(|e| api_err(StatusCode::BAD_GATEWAY, e.to_string()))?;
    let mut folders = listing.folders;
    folders.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(Json(folders))
}

pub async fn cloud_create_folder(
    State(state): State<AppState>,
    Path(provider): Path<String>,
    Json(req): Json<CreateFolderRequest>,
) -> ApiResult<CreateFolderResponse> {
    let name = req.name.trim();
    if name.is_empty() {
        return Err(api_err(
            StatusCode::BAD_REQUEST,
            "Название папки не может быть пустым",
        ));
    }
    let Some(service) = find_cloud_service(&provider) else {
        return Err(api_err(
            StatusCode::NOT_FOUND,
            format!("Провайдер {provider} не поддерживается"),
        ));
    };
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let storage = service
        .storage(&cache_dir)
        .map_err(|e| api_err(StatusCode::UNAUTHORIZED, e.to_string()))?;
    let id = storage
        .create_folder(&req.parent_id, name)
        .await
        .map_err(|e| api_err(StatusCode::BAD_GATEWAY, e.to_string()))?;
    Ok(Json(CreateFolderResponse { id }))
}

pub async fn cloud_sync_now(State(state): State<AppState>) -> ApiResult<StartCloudSyncResponse> {
    let started = spawn_cloud_sync_job(state.clone()).await?;
    Ok(Json(StartCloudSyncResponse {
        started,
        snapshot: current_snapshot(&state).await,
    }))
}

pub async fn cloud_cancel_sync(State(state): State<AppState>) -> ApiResult<CloudSyncSnapshot> {
    state.cloud_sync_cancel.store(true, Ordering::Release);
    Ok(Json(current_snapshot(&state).await))
}

async fn spawn_cloud_sync_job(
    state: AppState,
) -> Result<bool, (StatusCode, Json<ApiErrorBody>)> {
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
        (rt.local_cache_dir.clone(), rt.store.clone(), rt.db.clone())
    };
    let guard = CloudSyncResetGuard {
        state: state.clone(),
    };

    let Some(store) = store_opt else {
        drop(guard);
        return Err(api_err(
            StatusCode::BAD_REQUEST,
            "Папка архива не выбрана",
        ));
    };

    let config = load_cloud_sync_config(&cache_dir);
    let Some(service) = find_cloud_service(&config.provider) else {
        drop(guard);
        return Err(api_err(
            StatusCode::BAD_REQUEST,
            "Сначала выберите и подключите облачный сервис",
        ));
    };
    if config.direction == CloudSyncDirection::Off {
        drop(guard);
        return Err(api_err(
            StatusCode::BAD_REQUEST,
            "Облачная синхронизация отключена в настройках направления",
        ));
    }
    let Some(folder) = config.folders.get(service.id()).cloned() else {
        drop(guard);
        return Err(api_err(
            StatusCode::BAD_REQUEST,
            "Выберите папку в облаке для синхронизации архива",
        ));
    };
    if folder.id.trim().is_empty() {
        drop(guard);
        return Err(api_err(
            StatusCode::BAD_REQUEST,
            "Выберите папку в облаке для синхронизации архива",
        ));
    }
    let storage = match service.storage(&cache_dir) {
        Ok(s) => s,
        Err(e) => {
            drop(guard);
            return Err(api_err(StatusCode::UNAUTHORIZED, e.to_string()));
        }
    };

    state.cloud_sync_cancel.store(false, Ordering::Release);
    let up = config.direction.allows_up();
    let down = config.direction.allows_down();
    let service_id = service.id().to_string();

    tokio::spawn(async move {
        let _guard = guard;
        let cancel = state.cloud_sync_cancel.clone();
        let events_tx = state.events_tx.clone();
        let last_prog = state.last_cloud_sync_progress.clone();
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
                let is_terminal = prog.phase == "done" || prog.phase == "listing_local";
                if is_terminal || last_emit.elapsed() >= Duration::from_millis(200) {
                    last_emit = std::time::Instant::now();
                    if let Ok(mut guard) = last_prog.try_write() {
                        *guard = Some(prog.clone());
                    }
                    let _ = events_tx.send(ServerEvent::CloudSyncProgress(prog));
                }
            })
            .await;

        let mut persisted = load_cloud_persisted_status(&cache_dir);
        persisted.last_sync_ms = Some(Utc::now().timestamp_millis());
        match result {
            Ok(run) => {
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
                        let _ = state.events_tx.send(ServerEvent::ArchiveUpdated(
                            IndexUpdateEvent {
                                updated_chat_ids: report.added_or_updated_chats,
                                removed_chat_ids: report.removed_chats,
                                updated_annotation_chat_ids: report.updated_annotations,
                            },
                        ));
                    }
                }
            }
            Err(err) => {
                let msg = err.to_string();
                persisted.last_error = Some(msg.clone());
                persisted.recent_log.push(format!("Ошибка: {msg}"));
                let _ = save_cloud_persisted_status(&cache_dir, &persisted);
                let err_prog = CloudSyncProgress {
                    phase: "error".to_string(),
                    done: 0,
                    total: 0,
                    current_path: Some(msg),
                };
                *state.last_cloud_sync_progress.write().await = Some(err_prog.clone());
                let _ = state
                    .events_tx
                    .send(ServerEvent::CloudSyncProgress(err_prog));
            }
        }
    });

    Ok(true)
}

pub fn spawn_cloud_sync_scheduler(state: AppState) {
    tokio::spawn(async move {
        loop {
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
                    let _ = spawn_cloud_sync_job(state.clone()).await;
                }
                continue;
            }

            let cache_dir = state.runtime.read().await.local_cache_dir.clone();
            let config = load_cloud_sync_config(&cache_dir);
            let configured = is_cloud_configured(&cache_dir, &config);

            if !configured || config.direction == CloudSyncDirection::Off || config.interval_minutes == 0 {
                state.cloud_sync_notify.notified().await;
                continue;
            }

            let interval = Duration::from_secs(u64::from(config.interval_minutes.max(5)) * 60);
            tokio::select! {
                _ = tokio::time::sleep(interval) => {
                    let _ = spawn_cloud_sync_job(state.clone()).await;
                }
                _ = state.cloud_sync_notify.notified() => {}
            }
        }
    });
}

#[allow(dead_code)]
fn _use_type(_: CloudPersistedStatus) {}
