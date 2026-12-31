pub mod engine;
pub mod filen;
pub mod merge;
pub mod seafile;
pub mod state;
pub mod webdav;

use std::collections::BTreeMap;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::{CoreError, write_atomic};

pub use engine::{
    CloudConflictNote, CloudSyncEngine, CloudSyncProgress, CloudSyncRunResult, CloudSyncSummary,
    collect_local_archive_files, should_sync_relative_path,
};
pub use filen::{FilenApi, FilenClient, FilenService, FilenSession};
pub use seafile::{SEAFILE_ROOT_ID, SeafileService, SeafileSession, SeafileStorage};
pub use state::{CloudSyncBaseline, CloudSyncBaselineEntry, CloudSyncScope};
pub use webdav::{WebDavService, WebDavSession, WebDavStorage};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub const CLOUD_PROVIDER_NONE: &str = "none";
pub const CLOUD_CONFIG_FILENAME: &str = "cloud_sync_config.json";
pub const CLOUD_STATUS_FILENAME: &str = "cloud_sync_status.json";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RemoteFolder {
    pub id: String,
    pub name: String,
}

/// Provider-specific download metadata carried alongside a [`RemoteFile`].
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RemoteFileRef {
    Filen {
        region: String,
        bucket: String,
        chunks: u32,
        key: String,
    },
    Opaque {
        id: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RemoteFile {
    pub id: String,
    pub name: String,
    pub size: u64,
    pub last_modified_ms: i64,
    /// Content hash in the format returned by [`CloudStorage::hash_file`], if reliable.
    pub hash: Option<String>,
    pub file_ref: RemoteFileRef,
}

#[derive(Debug, Clone, Default)]
pub struct RemoteListing {
    pub folders: Vec<RemoteFolder>,
    pub files: Vec<RemoteFile>,
}

#[derive(Debug, Clone)]
pub struct UploadedFile {
    pub id: String,
    pub last_modified_ms: i64,
}

/// Remote file operations required by [`CloudSyncEngine`].
/// Folder and file IDs are opaque to the engine.
/// Mirrors Sponka's `CloudStorage` interface so Nextcloud, WebDAV, Dropbox and Google Drive
/// can plug into the same engine.
pub trait CloudStorage: Send + Sync {
    fn list<'a>(&'a self, folder_id: &'a str) -> BoxFuture<'a, Result<RemoteListing, CoreError>>;

    fn create_folder<'a>(
        &'a self,
        parent_id: &'a str,
        name: &'a str,
    ) -> BoxFuture<'a, Result<String, CoreError>>;

    fn ensure_folder_path<'a>(
        &'a self,
        parent_id: &'a str,
        segments: &'a [String],
    ) -> BoxFuture<'a, Result<String, CoreError>>;

    fn upload_file<'a>(
        &'a self,
        parent_id: &'a str,
        name: &'a str,
        local_path: &'a Path,
        last_modified_ms: i64,
    ) -> BoxFuture<'a, Result<UploadedFile, CoreError>>;

    fn download_file<'a>(
        &'a self,
        file: &'a RemoteFile,
        dest_path: &'a Path,
    ) -> BoxFuture<'a, Result<(), CoreError>>;

    fn trash_file<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<(), CoreError>>;

    fn trash_folder<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<(), CoreError>>;

    fn hash_file(&self, path: &Path) -> Result<String, CoreError>;
}

/// A cloud sync provider that owns its session/credentials and constructs a [`CloudStorage`].
pub trait CloudService: Send + Sync {
    fn id(&self) -> &'static str;
    fn display_name(&self) -> &'static str;
    fn account(&self, cache_dir: &Path) -> Option<String>;
    fn sign_out(&self, cache_dir: &Path) -> Result<(), CoreError>;
    fn root_folder_id(&self, cache_dir: &Path) -> Option<String>;
    fn storage(&self, cache_dir: &Path) -> Result<Arc<dyn CloudStorage>, CoreError>;
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CloudSyncDirection {
    #[default]
    Both,
    Up,
    Down,
    Off,
}

impl CloudSyncDirection {
    pub fn allows_up(self) -> bool {
        matches!(self, Self::Both | Self::Up)
    }

    pub fn allows_down(self) -> bool {
        matches!(self, Self::Both | Self::Down)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CloudFolderSelection {
    pub id: String,
    #[serde(default)]
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CloudSyncConfig {
    #[serde(default = "default_provider")]
    pub provider: String,
    #[serde(default)]
    pub direction: CloudSyncDirection,
    /// Periodic auto-sync interval in minutes (0 = manual only).
    #[serde(default)]
    pub interval_minutes: u32,
    /// Automatically trigger a debounced cloud sync whenever local chats/annotations change.
    #[serde(default = "default_true")]
    pub sync_on_change: bool,
    #[serde(default)]
    pub folders: BTreeMap<String, CloudFolderSelection>,
}

fn default_provider() -> String {
    CLOUD_PROVIDER_NONE.to_string()
}

fn default_true() -> bool {
    true
}

impl Default for CloudSyncConfig {
    fn default() -> Self {
        Self {
            provider: default_provider(),
            direction: CloudSyncDirection::Both,
            interval_minutes: 0,
            sync_on_change: true,
            folders: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloudProviderInfo {
    pub id: String,
    pub display_name: String,
    pub implemented: bool,
    pub coming_soon: bool,
    pub account: Option<String>,
    pub root_folder_id: Option<String>,
    pub folder: Option<CloudFolderSelection>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CloudPersistedStatus {
    #[serde(default)]
    pub last_sync_ms: Option<i64>,
    #[serde(default)]
    pub last_error: Option<String>,
    #[serde(default)]
    pub last_summary: Option<CloudSyncSummary>,
    #[serde(default)]
    pub file_count: usize,
    #[serde(default)]
    pub conflicts: Vec<CloudConflictNote>,
    #[serde(default)]
    pub recent_log: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloudSyncSnapshot {
    pub config: CloudSyncConfig,
    pub providers: Vec<CloudProviderInfo>,
    pub running: bool,
    pub progress: Option<CloudSyncProgress>,
    pub status: CloudPersistedStatus,
}

/// Returns all implemented cloud services. Add Dropbox and Google Drive once OAuth client IDs are configured.
pub fn implemented_cloud_services() -> Vec<Arc<dyn CloudService>> {
    vec![
        Arc::new(FilenService),
        Arc::new(WebDavService::nextcloud()),
        Arc::new(SeafileService),
        Arc::new(WebDavService::webdav()),
    ]
}

pub fn find_cloud_service(id: &str) -> Option<Arc<dyn CloudService>> {
    implemented_cloud_services()
        .into_iter()
        .find(|s| s.id() == id)
}

pub fn list_cloud_providers(cache_dir: &Path, config: &CloudSyncConfig) -> Vec<CloudProviderInfo> {
    let mut out: Vec<CloudProviderInfo> = implemented_cloud_services()
        .into_iter()
        .map(|s| {
            let id = s.id().to_string();
            CloudProviderInfo {
                account: s.account(cache_dir),
                root_folder_id: s.root_folder_id(cache_dir),
                folder: config.folders.get(&id).cloned(),
                id,
                display_name: s.display_name().to_string(),
                implemented: true,
                coming_soon: false,
            }
        })
        .collect();

    // Planned providers requiring OAuth client IDs to plug into the same CloudService trait.
    for (id, display_name) in [
        ("dropbox", "Dropbox"),
        ("gdrive", "Google Drive"),
    ] {
        out.push(CloudProviderInfo {
            id: id.to_string(),
            display_name: display_name.to_string(),
            implemented: false,
            coming_soon: true,
            account: None,
            root_folder_id: None,
            folder: config.folders.get(id).cloned(),
        });
    }

    out
}

pub fn load_cloud_sync_config(cache_dir: &Path) -> CloudSyncConfig {
    let path = cache_dir.join(CLOUD_CONFIG_FILENAME);
    let Ok(bytes) = std::fs::read(path) else {
        return CloudSyncConfig::default();
    };
    serde_json::from_slice(&bytes).unwrap_or_default()
}

pub fn save_cloud_sync_config(
    cache_dir: &Path,
    config: &CloudSyncConfig,
) -> Result<(), CoreError> {
    let path = cache_dir.join(CLOUD_CONFIG_FILENAME);
    let bytes = serde_json::to_vec_pretty(config)?;
    write_atomic(&path, &bytes)
}

pub fn load_cloud_persisted_status(cache_dir: &Path) -> CloudPersistedStatus {
    let path = cache_dir.join(CLOUD_STATUS_FILENAME);
    let Ok(bytes) = std::fs::read(path) else {
        return CloudPersistedStatus::default();
    };
    serde_json::from_slice(&bytes).unwrap_or_default()
}

pub fn save_cloud_persisted_status(
    cache_dir: &Path,
    status: &CloudPersistedStatus,
) -> Result<(), CoreError> {
    let path = cache_dir.join(CLOUD_STATUS_FILENAME);
    let bytes = serde_json::to_vec_pretty(status)?;
    write_atomic(&path, &bytes)
}

pub fn build_cloud_sync_snapshot(
    cache_dir: &Path,
    running: bool,
    progress: Option<CloudSyncProgress>,
) -> CloudSyncSnapshot {
    let config = load_cloud_sync_config(cache_dir);
    let providers = list_cloud_providers(cache_dir, &config);
    let status = load_cloud_persisted_status(cache_dir);
    CloudSyncSnapshot {
        config,
        providers,
        running,
        progress,
        status,
    }
}
