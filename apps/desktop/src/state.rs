use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64};

use connectome_ai::McpGateway;
use connectome_core::cloud::CloudSyncProgress;
use connectome_core::{ArchiveStore, AutoSyncStatus, load_auto_sync_config, write_atomic};
use connectome_index::{
    ArchiveWatcher, GraphConfig, IndexDb, rebuild_graph_edges, sync_from_archive,
};
use connectome_widgets::{WidgetServer, WidgetServerHandle};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use tokio::sync::{Notify, RwLock};
use tokio::task::JoinHandle;
use tracing::{info, warn};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct LocalAppStateFile {
    pub archive_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AppConfig {
    pub archive_dir: Option<String>,
    pub local_cache_dir: String,
    pub total_chats: i64,
    pub total_messages: i64,
    pub widget_server_base_url: Option<String>,
}

pub struct AppRuntime {
    pub local_cache_dir: PathBuf,
    pub archive_dir: Option<PathBuf>,
    pub store: Option<ArchiveStore>,
    pub db: IndexDb,
    pub widget_server: Option<WidgetServerHandle>,
    pub watcher: Option<ArchiveWatcher>,
    pub watcher_forwarder: Option<JoinHandle<()>>,
}

pub struct AppState {
    pub runtime: RwLock<AppRuntime>,
    /// Lock-free-friendly mirror of `runtime.store` for synchronous URI protocol handlers.
    pub media_store: Arc<std::sync::RwLock<Option<ArchiveStore>>>,
    pub sync_cancel: Arc<AtomicBool>,
    pub sync_in_progress: Arc<AtomicBool>,
    pub auto_sync_status: Arc<RwLock<AutoSyncStatus>>,
    pub auto_sync_notify: Arc<Notify>,
    pub cloud_sync_in_progress: Arc<AtomicBool>,
    pub cloud_sync_cancel: Arc<AtomicBool>,
    pub cloud_sync_change_pending: Arc<AtomicBool>,
    pub cloud_sync_last_finished_ms: Arc<AtomicU64>,
    pub last_cloud_sync_progress: Arc<RwLock<Option<CloudSyncProgress>>>,
    pub cloud_sync_notify: Arc<Notify>,
    pub login_window_target: RwLock<Option<(String, String)>>,
    pub resolving_account_emails: Arc<AtomicBool>,
    pub mcp_gateway: McpGateway,
}

impl AppState {
    pub fn init(local_cache_dir: PathBuf) -> Result<Self, String> {
        fs::create_dir_all(&local_cache_dir).map_err(|e| e.to_string())?;

        let db = IndexDb::open(local_cache_dir.join("cache.sqlite")).map_err(|e| e.to_string())?;
        let state_file = load_state_file(&local_cache_dir);
        let initial_auto_sync = load_auto_sync_config(&local_cache_dir);
        let initial_store = state_file
            .archive_dir
            .as_ref()
            .filter(|dir| dir.exists())
            .map(ArchiveStore::new);

        let mcp_gateway = McpGateway::new(&local_cache_dir);
        Ok(Self {
            runtime: RwLock::new(AppRuntime {
                local_cache_dir,
                archive_dir: state_file.archive_dir,
                store: initial_store.clone(),
                db,
                widget_server: None,
                watcher: None,
                watcher_forwarder: None,
            }),
            media_store: Arc::new(std::sync::RwLock::new(initial_store)),
            sync_cancel: Arc::new(AtomicBool::new(false)),
            sync_in_progress: Arc::new(AtomicBool::new(false)),
            auto_sync_status: Arc::new(RwLock::new(AutoSyncStatus::from_config(
                &initial_auto_sync,
            ))),
            auto_sync_notify: Arc::new(Notify::new()),
            cloud_sync_in_progress: Arc::new(AtomicBool::new(false)),
            cloud_sync_cancel: Arc::new(AtomicBool::new(false)),
            cloud_sync_change_pending: Arc::new(AtomicBool::new(false)),
            cloud_sync_last_finished_ms: Arc::new(AtomicU64::new(0)),
            last_cloud_sync_progress: Arc::new(RwLock::new(None)),
            cloud_sync_notify: Arc::new(Notify::new()),
            login_window_target: RwLock::new(None),
            resolving_account_emails: Arc::new(AtomicBool::new(false)),
            mcp_gateway,
        })
    }

    pub async fn activate_archive(
        &self,
        dir: PathBuf,
        app_handle: &AppHandle,
    ) -> Result<AppConfig, String> {
        let store = ArchiveStore::new(&dir);
        store.ensure_layout().map_err(|e| e.to_string())?;

        let (db, local_cache_dir, prev_watcher, prev_forwarder, prev_server) = {
            let mut rt = self.runtime.write().await;
            (
                rt.db.clone(),
                rt.local_cache_dir.clone(),
                rt.watcher.take(),
                rt.watcher_forwarder.take(),
                rt.widget_server.take(),
            )
        };

        if let Some(handle) = prev_forwarder {
            handle.abort();
        }
        if let Some(w) = prev_watcher {
            w.shutdown().await;
        }
        if let Some(ws) = prev_server {
            ws.shutdown().await;
        }

        save_state_file(
            &local_cache_dir,
            &LocalAppStateFile {
                archive_dir: Some(dir.clone()),
            },
        )?;

        let widget_server = WidgetServer::start(store.clone())
            .await
            .map_err(|e| e.to_string())?;
        info!(base_url = %widget_server.base_url(), "WidgetServer started");

        let watcher = ArchiveWatcher::start(db.clone(), store.clone()).map_err(|e| e.to_string())?;
        let mut rx = watcher.subscribe();
        let mut change_rx = watcher.subscribe_changes();
        let app_clone = app_handle.clone();
        let forwarder = tokio::spawn(async move {
            loop {
                tokio::select! {
                    res = rx.recv() => match res {
                        Ok(evt) => {
                            if let Err(err) = app_clone.emit("archive-updated", &evt) {
                                warn!("Failed to emit archive-updated event: {err}");
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    },
                    res = change_rx.recv() => match res {
                        Ok(()) => {
                            crate::cloud_sync_commands::request_cloud_sync_on_change(&app_clone);
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                            crate::cloud_sync_commands::request_cloud_sync_on_change(&app_clone);
                        }
                    },
                }
            }
        });

        {
            let mut rt = self.runtime.write().await;
            rt.archive_dir = Some(dir);
            rt.store = Some(store.clone());
            rt.widget_server = Some(widget_server);
            rt.watcher = Some(watcher);
            rt.watcher_forwarder = Some(forwarder);
        }
        if let Ok(mut guard) = self.media_store.write() {
            *guard = Some(store.clone());
        }

        // Run incremental archive sync & graph rebuild in the background so startup is instant
        let db_sync = db.clone();
        let store_sync = store;
        let app_for_sync = app_handle.clone();
        tokio::spawn(async move {
            let res = tokio::task::spawn_blocking(move || -> Result<Vec<String>, String> {
                let report = sync_from_archive(&db_sync, &store_sync).map_err(|e| e.to_string())?;
                rebuild_graph_edges(&db_sync, &store_sync, &GraphConfig::default())
                    .map_err(|e| e.to_string())?;
                Ok(report.added_or_updated_chats)
            })
            .await;

            if let Ok(Ok(updated)) = res
                && !updated.is_empty()
            {
                let _ = app_for_sync.emit(
                    "archive-updated",
                    connectome_index::IndexUpdateEvent {
                        updated_chat_ids: updated,
                        removed_chat_ids: Vec::new(),
                        updated_annotation_chat_ids: Vec::new(),
                    },
                );
            }
        });

        self.get_config().await
    }

    pub async fn get_config(&self) -> Result<AppConfig, String> {
        let rt = self.runtime.read().await;
        let stats = rt.db.get_stats().map_err(|e| e.to_string())?;
        Ok(AppConfig {
            archive_dir: rt
                .archive_dir
                .as_ref()
                .map(|p| p.to_string_lossy().to_string()),
            local_cache_dir: rt.local_cache_dir.to_string_lossy().to_string(),
            total_chats: stats.total_chats,
            total_messages: stats.total_messages,
            widget_server_base_url: rt.widget_server.as_ref().map(|s| s.base_url()),
        })
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub fn default_local_cache_dir() -> PathBuf {
    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        return PathBuf::from(local_app_data).join("Connectome");
    }
    if let Ok(xdg_data) = std::env::var("XDG_DATA_HOME") {
        return PathBuf::from(xdg_data).join("Connectome");
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".local/share/Connectome");
    }
    std::env::temp_dir().join("connectome-cache")
}

fn load_state_file(local_cache_dir: &Path) -> LocalAppStateFile {
    let path = local_cache_dir.join("state.json");
    let Ok(bytes) = fs::read(&path) else {
        return LocalAppStateFile::default();
    };
    serde_json::from_slice(&bytes).unwrap_or_default()
}

fn save_state_file(local_cache_dir: &Path, state: &LocalAppStateFile) -> Result<(), String> {
    let path = local_cache_dir.join("state.json");
    let bytes = serde_json::to_vec_pretty(state).map_err(|e| e.to_string())?;
    write_atomic(&path, &bytes).map_err(|e| e.to_string())
}
