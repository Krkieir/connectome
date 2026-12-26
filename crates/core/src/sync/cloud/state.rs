use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{CoreError, write_atomic};

const SCOPE_KEY: &str = "#scope";

/// The local archive directory and remote cloud folder a baseline belongs to.
/// Switching either side starts from an empty baseline so nothing gets falsely deleted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudSyncScope {
    pub archive_dir: String,
    pub folder_id: String,
}

/// Per-file state recorded at the last successful sync.
/// Each side is compared only to itself at the previous sync, so clock skew does not matter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudSyncBaselineEntry {
    pub remote_id: String,
    pub remote_last_modified_ms: i64,
    pub local_modified_ms: i64,
    pub size: u64,
}

/// Mirrors Sponka's `SyncState.kt`. Folder baselines are stored under `"{path}/"`.
#[derive(Debug, Clone, Default)]
pub struct CloudSyncBaseline {
    scope: Option<CloudSyncScope>,
    entries: BTreeMap<String, CloudSyncBaselineEntry>,
}

impl CloudSyncBaseline {
    pub fn empty(scope: CloudSyncScope) -> Self {
        Self {
            scope: Some(scope),
            entries: BTreeMap::new(),
        }
    }

    pub fn get(&self, path: &str) -> Option<&CloudSyncBaselineEntry> {
        self.entries.get(path)
    }

    pub fn put(&mut self, path: impl Into<String>, entry: CloudSyncBaselineEntry) {
        self.entries.insert(path.into(), entry);
    }

    pub fn remove(&mut self, path: &str) {
        self.entries.remove(path);
    }

    pub fn file_paths(&self) -> HashSet<String> {
        self.entries
            .keys()
            .filter(|k| !k.ends_with('/'))
            .cloned()
            .collect()
    }

    pub fn folder_paths(&self) -> HashSet<String> {
        self.entries
            .keys()
            .filter_map(|k| k.strip_suffix('/').map(str::to_string))
            .collect()
    }

    pub fn put_folder(&mut self, path: &str, remote_id: String) {
        self.entries.insert(
            format!("{path}/"),
            CloudSyncBaselineEntry {
                remote_id,
                remote_last_modified_ms: 0,
                local_modified_ms: 0,
                size: 0,
            },
        );
    }

    pub fn remove_folder(&mut self, path: &str) {
        self.entries.remove(&format!("{path}/"));
    }

    pub fn state_file_path(cache_dir: &Path, service_id: &str) -> PathBuf {
        cache_dir.join(format!("{service_id}_sync_state.json"))
    }

    pub fn load(cache_dir: &Path, service_id: &str, scope: CloudSyncScope) -> Self {
        let path = Self::state_file_path(cache_dir, service_id);
        let Ok(bytes) = std::fs::read(&path) else {
            return Self::empty(scope);
        };
        let Ok(root) = serde_json::from_slice::<serde_json::Map<String, serde_json::Value>>(&bytes)
        else {
            return Self::empty(scope);
        };
        if let Some(saved_val) = root.get(SCOPE_KEY)
            && let Ok(saved) = serde_json::from_value::<CloudSyncScope>(saved_val.clone())
            && saved != scope
        {
            return Self::empty(scope);
        }

        let mut entries = BTreeMap::new();
        for (k, v) in root {
            if k == SCOPE_KEY {
                continue;
            }
            if let Ok(entry) = serde_json::from_value::<CloudSyncBaselineEntry>(v) {
                entries.insert(k, entry);
            }
        }
        Self {
            scope: Some(scope),
            entries,
        }
    }

    pub fn save(&self, cache_dir: &Path, service_id: &str) -> Result<(), CoreError> {
        let mut root = serde_json::Map::new();
        if let Some(ref scope) = self.scope {
            root.insert(SCOPE_KEY.to_string(), serde_json::to_value(scope)?);
        }
        for (path, entry) in &self.entries {
            root.insert(path.clone(), serde_json::to_value(entry)?);
        }
        let bytes = serde_json::to_vec(&root)?;
        let target = Self::state_file_path(cache_dir, service_id);
        write_atomic(&target, &bytes)
    }
}
