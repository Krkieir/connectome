use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use connectome_core::{ArchiveStore, AutoSyncStatus};
use connectome_index::{ArchiveWatcher, IndexDb, IndexUpdateEvent};
use connectome_widgets::WidgetServerHandle;
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, Notify, RwLock};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GeminiSyncProgress {
    pub phase: String,
    pub current: usize,
    pub total: usize,
    pub chat_title: Option<String>,
    pub imported: usize,
    pub skipped: usize,
    pub errors: usize,
    #[serde(default)]
    pub media_downloaded: usize,
    #[serde(default)]
    pub updated: usize,
    #[serde(default)]
    pub unchanged: usize,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub account_label: Option<String>,
    #[serde(default)]
    pub account_index: Option<usize>,
    #[serde(default)]
    pub accounts_total: Option<usize>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", content = "payload")]
pub enum ServerEvent {
    #[serde(rename = "archive-updated")]
    ArchiveUpdated(IndexUpdateEvent),
    #[serde(rename = "gemini-sync-progress")]
    SyncProgress(GeminiSyncProgress),
    #[serde(rename = "ai-embedding-progress")]
    AiEmbeddingProgress { embedded_chats: i64, total_chats: i64 },
}

pub struct ServerRuntime {
    pub local_cache_dir: PathBuf,
    pub archive_dir: Option<PathBuf>,
    pub store: Option<ArchiveStore>,
    pub db: Arc<IndexDb>,
    pub widget_server: Option<WidgetServerHandle>,
    pub watcher: Option<ArchiveWatcher>,
}

#[derive(Clone)]
pub struct AppState {
    pub runtime: Arc<RwLock<ServerRuntime>>,
    pub events_tx: broadcast::Sender<ServerEvent>,
    pub sync_in_progress: Arc<AtomicBool>,
    pub sync_cancel: Arc<AtomicBool>,
    pub last_sync_progress: Arc<RwLock<Option<GeminiSyncProgress>>>,
    pub auto_sync_status: Arc<RwLock<AutoSyncStatus>>,
    pub auto_sync_notify: Arc<Notify>,
    pub auth_token: Option<String>,
    pub mcp_allow_write: bool,
    pub http_client: reqwest::Client,
}
