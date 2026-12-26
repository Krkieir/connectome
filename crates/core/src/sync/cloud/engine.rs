use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::{ArchiveStore, CoreError, write_atomic};

use super::merge::{MergeOutcome, try_merge_archive_file};
use super::state::{CloudSyncBaseline, CloudSyncBaselineEntry, CloudSyncScope};
use super::{CloudStorage, RemoteFile};

const CHECKPOINT_INTERVAL_SECS: u64 = 3;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloudConflictNote {
    pub path: String,
    pub message: String,
    pub merged: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CloudSyncSummary {
    pub uploaded: usize,
    pub downloaded: usize,
    pub merged: usize,
    pub conflicts: usize,
    pub deleted: usize,
    pub skipped: usize,
    pub errors: Vec<String>,
    pub conflict_notes: Vec<CloudConflictNote>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloudSyncProgress {
    pub phase: String,
    pub done: usize,
    pub total: usize,
    pub current_path: Option<String>,
}

#[derive(Debug, Clone)]
pub struct CloudSyncRunResult {
    pub summary: CloudSyncSummary,
    pub had_local_changes: bool,
    pub file_count: usize,
    pub log_lines: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct LocalArchiveEntry {
    pub rel_path: String,
    pub abs_path: PathBuf,
    pub modified_ms: i64,
    pub size: u64,
}

#[derive(Debug, Default)]
struct LocalTree {
    files: BTreeMap<String, LocalArchiveEntry>,
    folders: BTreeSet<String>,
}

#[derive(Debug, Default)]
struct RemoteTree {
    files: BTreeMap<String, RemoteFile>,
    folders: BTreeMap<String, String>,
    foreign_parents: HashSet<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SyncAction {
    Compare,
    Upload,
    UploadKeptEdit,
    Download,
    DownloadKeptEdit,
    DeleteLocal,
    TrashRemote,
    Forget,
    Skip,
    None,
}

/// Returns `false` for local cache/temp/conflict/system files that must never be synced to cloud.
pub fn should_sync_relative_path(rel_path: &str) -> bool {
    if rel_path.is_empty() || rel_path.contains('\0') {
        return false;
    }
    let parts: Vec<&str> = rel_path.split('/').collect();
    for part in &parts {
        if part.is_empty()
            || part.starts_with('.')
            || *part == "node_modules"
            || *part == ".conflicts"
        {
            return false;
        }
    }
    let name = parts.last().copied().unwrap_or(rel_path);
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".tmp")
        || lower.ends_with(".sqlite")
        || lower.ends_with(".sqlite-wal")
        || lower.ends_with(".sqlite-shm")
        || lower.contains("sync-conflict-")
        || lower == "thumbs.db"
        || lower == "desktop.ini"
    {
        return false;
    }
    true
}

pub fn should_sync_dir_path(rel_path: &str) -> bool {
    if rel_path.is_empty() {
        return false;
    }
    rel_path
        .split('/')
        .all(|p| !p.is_empty() && !p.starts_with('.') && p != ".conflicts")
}

/// Walks `<ARCHIVE_DIR>` and returns all syncable files (relative POSIX paths).
pub fn collect_local_archive_files(root: &Path) -> Result<BTreeMap<String, LocalArchiveEntry>, CoreError> {
    Ok(walk_local_tree(root)?.files)
}

fn walk_local_tree(root: &Path) -> Result<LocalTree, CoreError> {
    let mut tree = LocalTree::default();
    if !root.exists() {
        return Ok(tree);
    }
    walk_local_dir(root, root, &mut tree)?;
    Ok(tree)
}

fn walk_local_dir(root: &Path, dir: &Path, out: &mut LocalTree) -> Result<(), CoreError> {
    let entries = fs::read_dir(dir)?;
    for entry_res in entries {
        let entry = entry_res?;
        let path = entry.path();
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        let rel_str = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            if !should_sync_dir_path(&rel_str) {
                continue;
            }
            out.folders.insert(rel_str);
            walk_local_dir(root, &path, out)?;
        } else if file_type.is_file() {
            if !should_sync_relative_path(&rel_str) {
                continue;
            }
            let meta = entry.metadata()?;
            out.files.insert(
                rel_str.clone(),
                LocalArchiveEntry {
                    rel_path: rel_str,
                    abs_path: path,
                    modified_ms: file_modified_ms(&meta),
                    size: meta.len(),
                },
            );
        }
    }
    Ok(())
}

fn file_modified_ms(meta: &fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn file_modified_ms_at(path: &Path) -> i64 {
    fs::metadata(path).map(|m| file_modified_ms(&m)).unwrap_or(0)
}

/// Two-way baseline-based cloud sync engine, ported from Sponka's `SyncEngine.kt`
/// and adapted for Connectome's archive with smart JSON/Markdown merging.
pub struct CloudSyncEngine {
    service_id: String,
    store: ArchiveStore,
    cache_dir: PathBuf,
    storage: Arc<dyn CloudStorage>,
    remote_root_id: String,
    up: bool,
    down: bool,
    tmp_dir: PathBuf,
    known_folders: HashMap<String, String>,
    trashed_remote: HashSet<String>,
    had_local_changes: bool,
    log_lines: Vec<String>,
}

impl CloudSyncEngine {
    pub fn new(
        service_id: impl Into<String>,
        store: ArchiveStore,
        cache_dir: PathBuf,
        storage: Arc<dyn CloudStorage>,
        remote_root_id: impl Into<String>,
        up: bool,
        down: bool,
    ) -> Self {
        let tmp_dir = cache_dir.join("cloud_sync_tmp");
        Self {
            service_id: service_id.into(),
            store,
            cache_dir,
            storage,
            remote_root_id: remote_root_id.into(),
            up,
            down,
            tmp_dir,
            known_folders: HashMap::new(),
            trashed_remote: HashSet::new(),
            had_local_changes: false,
            log_lines: Vec::new(),
        }
    }

    pub async fn run<F>(
        mut self,
        cancel: &AtomicBool,
        mut on_progress: F,
    ) -> Result<CloudSyncRunResult, CoreError>
    where
        F: FnMut(CloudSyncProgress),
    {
        let _ = fs::remove_dir_all(&self.tmp_dir);
        fs::create_dir_all(&self.tmp_dir)?;

        let scope = CloudSyncScope {
            archive_dir: self.store.root().to_string_lossy().into_owned(),
            folder_id: self.remote_root_id.clone(),
        };
        let mut state = CloudSyncBaseline::load(&self.cache_dir, &self.service_id, scope);
        let mut summary = CloudSyncSummary::default();

        on_progress(CloudSyncProgress {
            phase: "listing_local".to_string(),
            done: 0,
            total: 0,
            current_path: None,
        });
        let phase_start = Instant::now();
        let local_tree = walk_local_tree(self.store.root())?;
        self.log(format!(
            "Локальный архив: {} файлов ({:.1} с)",
            local_tree.files.len(),
            phase_start.elapsed().as_secs_f32()
        ));

        on_progress(CloudSyncProgress {
            phase: "listing_remote".to_string(),
            done: 0,
            total: 0,
            current_path: None,
        });
        let phase_start = Instant::now();
        let mut remote_tree = RemoteTree::default();
        let mut visited = HashSet::new();
        self.walk_remote(&self.remote_root_id.clone(), "", &mut remote_tree, &mut visited)
            .await?;
        for (k, v) in &remote_tree.folders {
            self.known_folders.insert(k.clone(), v.clone());
        }
        let remote_files = match_case(std::mem::take(&mut remote_tree.files), &local_tree.files);
        self.log(format!(
            "Облако: {} файлов в {} папках ({:.1} с)",
            remote_files.len(),
            remote_tree.folders.len() + 1,
            phase_start.elapsed().as_secs_f32()
        ));

        // Guard against transient empty listings wiping either side.
        let had_baseline = state
            .file_paths()
            .iter()
            .any(|p| should_sync_relative_path(p));
        let suppress_deletes = had_baseline && (local_tree.files.is_empty() || remote_files.is_empty());
        if suppress_deletes {
            self.log("Одна из сторон пуста при наличии baseline — удаления пропущены".to_string());
        }

        let mut all_paths = BTreeSet::new();
        all_paths.extend(local_tree.files.keys().cloned());
        all_paths.extend(remote_files.keys().cloned());
        all_paths.extend(state.file_paths());

        let total = all_paths.len();
        let mut last_checkpoint = Instant::now();
        let phase_start = Instant::now();

        for (idx, path) in all_paths.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                self.log("Синхронизация остановлена пользователем".to_string());
                let _ = state.save(&self.cache_dir, &self.service_id);
                break;
            }
            on_progress(CloudSyncProgress {
                phase: "syncing".to_string(),
                done: idx,
                total,
                current_path: Some(path.clone()),
            });

            if let Err(err) = self
                .reconcile_file(
                    path,
                    local_tree.files.get(path),
                    remote_files.get(path),
                    &mut state,
                    &mut summary,
                    suppress_deletes,
                )
                .await
            {
                let msg = format!("{path}: {err}");
                summary.errors.push(msg.clone());
                self.log(format!("Ошибка {msg}"));
            }

            if last_checkpoint.elapsed().as_secs() >= CHECKPOINT_INTERVAL_SECS {
                let _ = state.save(&self.cache_dir, &self.service_id);
                last_checkpoint = Instant::now();
            }
        }

        self.log(format!(
            "Файлы обработаны за {:.1} с (↑{} ↓{} ⇄{} !{} 🗑{})",
            phase_start.elapsed().as_secs_f32(),
            summary.uploaded,
            summary.downloaded,
            summary.merged,
            summary.conflicts,
            summary.deleted
        ));

        if !cancel.load(Ordering::Relaxed) {
            on_progress(CloudSyncProgress {
                phase: "folders".to_string(),
                done: total,
                total,
                current_path: None,
            });
            self.reconcile_folders(
                &local_tree.folders,
                &remote_files,
                &remote_tree,
                &mut state,
                &mut summary,
                suppress_deletes,
            )
            .await;
        }

        state.save(&self.cache_dir, &self.service_id)?;
        let _ = fs::remove_dir_all(&self.tmp_dir);

        let file_count = state.file_paths().len();
        on_progress(CloudSyncProgress {
            phase: "done".to_string(),
            done: total,
            total,
            current_path: None,
        });

        Ok(CloudSyncRunResult {
            summary,
            had_local_changes: self.had_local_changes,
            file_count,
            log_lines: self.log_lines,
        })
    }

    fn log(&mut self, line: String) {
        if self.log_lines.len() >= 200 {
            self.log_lines.remove(0);
        }
        self.log_lines.push(line);
    }

    async fn walk_remote(
        &self,
        folder_id: &str,
        prefix: &str,
        out: &mut RemoteTree,
        visited: &mut HashSet<String>,
    ) -> Result<(), CoreError> {
        if !visited.insert(folder_id.to_string()) {
            return Ok(());
        }
        let listing = self.storage.list(folder_id).await?;
        for file in listing.files {
            let path = join_rel(prefix, &file.name);
            if !should_sync_relative_path(&path) {
                out.foreign_parents.insert(prefix.to_string());
                continue;
            }
            out.files.entry(path).or_insert(file);
        }
        for folder in listing.folders {
            let path = join_rel(prefix, &folder.name);
            if !should_sync_dir_path(&path) {
                out.foreign_parents.insert(prefix.to_string());
                continue;
            }
            let fid = folder.id;
            out.folders.insert(path.clone(), fid.clone());
            Box::pin(self.walk_remote(&fid, &path, out, visited)).await?;
        }
        Ok(())
    }

    async fn remote_parent_id(&mut self, rel_path: &str) -> Result<String, CoreError> {
        let mut parts: Vec<&str> = rel_path.split('/').collect();
        parts.pop();
        if parts.is_empty() {
            return Ok(self.remote_root_id.clone());
        }
        let parent_key = parts.join("/");
        if let Some(id) = self.known_folders.get(&parent_key) {
            return Ok(id.clone());
        }
        let segments: Vec<String> = parts.into_iter().map(str::to_string).collect();
        let id = self
            .storage
            .ensure_folder_path(&self.remote_root_id, &segments)
            .await?;
        self.known_folders.insert(parent_key, id.clone());
        Ok(id)
    }

    async fn reconcile_file(
        &mut self,
        path: &str,
        loc: Option<&LocalArchiveEntry>,
        rem: Option<&RemoteFile>,
        state: &mut CloudSyncBaseline,
        summary: &mut CloudSyncSummary,
        suppress_deletes: bool,
    ) -> Result<(), CoreError> {
        if !should_sync_relative_path(path) {
            return Ok(());
        }
        let action = decide(loc, rem, state.get(path), suppress_deletes, self.up, self.down);
        match action {
            SyncAction::Compare => {
                let Some(loc) = loc else { return Ok(()) };
                let Some(rem) = rem else { return Ok(()) };
                if self.matches_remote(loc, rem, state).await? {
                    summary.skipped += 1;
                } else {
                    self.resolve_conflict(path, loc, rem, state, summary).await?;
                }
            }
            SyncAction::Upload => {
                let Some(loc) = loc else { return Ok(()) };
                self.do_upload(path, loc, rem, state, summary).await?;
            }
            SyncAction::UploadKeptEdit => {
                let Some(loc) = loc else { return Ok(()) };
                self.do_upload(path, loc, None, state, summary).await?;
                summary.conflicts += 1;
                summary.conflict_notes.push(CloudConflictNote {
                    path: path.to_string(),
                    message: "Файл удалён на другом устройстве, но локально изменён — сохранена локальная копия".to_string(),
                    merged: false,
                });
                self.log(format!("Сохранена локальная правка {path}"));
            }
            SyncAction::Download => {
                let Some(rem) = rem else { return Ok(()) };
                self.do_download(path, rem, state, summary).await?;
            }
            SyncAction::DownloadKeptEdit => {
                let Some(rem) = rem else { return Ok(()) };
                self.do_download(path, rem, state, summary).await?;
                summary.conflicts += 1;
                summary.conflict_notes.push(CloudConflictNote {
                    path: path.to_string(),
                    message: "Файл удалён локально, но изменён на другом устройстве — восстановлен из облака".to_string(),
                    merged: false,
                });
                self.log(format!("Восстановлена удалённая правка {path}"));
            }
            SyncAction::DeleteLocal => {
                let dest = self.store.resolve_safe(path)?;
                if dest.exists() {
                    fs::remove_file(&dest)?;
                    self.had_local_changes = true;
                    summary.deleted += 1;
                    self.log(format!("Удалено локально: {path}"));
                }
                state.remove(path);
            }
            SyncAction::TrashRemote => {
                let Some(rem) = rem else { return Ok(()) };
                self.storage.trash_file(&rem.id).await?;
                self.trashed_remote.insert(path.to_string());
                state.remove(path);
                summary.deleted += 1;
                self.log(format!("Удалено в облаке: {path}"));
            }
            SyncAction::Forget => {
                state.remove(path);
            }
            SyncAction::Skip => {
                summary.skipped += 1;
            }
            SyncAction::None => {}
        }
        Ok(())
    }

    async fn matches_remote(
        &self,
        loc: &LocalArchiveEntry,
        rem: &RemoteFile,
        state: &mut CloudSyncBaseline,
    ) -> Result<bool, CoreError> {
        let same = if let Some(ref rem_hash) = rem.hash {
            let local_hash = self.storage.hash_file(&loc.abs_path)?;
            rem_hash.eq_ignore_ascii_case(&local_hash)
        } else {
            let tmp_path = self.temp_file_path("cmp");
            self.storage.download_file(rem, &tmp_path).await?;
            let result = files_equal(&loc.abs_path, &tmp_path);
            let _ = fs::remove_file(&tmp_path);
            result?
        };
        if same {
            state.put(
                &loc.rel_path,
                CloudSyncBaselineEntry {
                    remote_id: rem.id.clone(),
                    remote_last_modified_ms: rem.last_modified_ms,
                    local_modified_ms: loc.modified_ms,
                    size: loc.size,
                },
            );
        }
        Ok(same)
    }

    async fn resolve_conflict(
        &mut self,
        path: &str,
        loc: &LocalArchiveEntry,
        rem: &RemoteFile,
        state: &mut CloudSyncBaseline,
        summary: &mut CloudSyncSummary,
    ) -> Result<(), CoreError> {
        if self.up && !self.down {
            return self.do_upload(path, loc, Some(rem), state, summary).await;
        }
        if self.down && !self.up {
            return self.do_download(path, rem, state, summary).await;
        }
        if !self.up && !self.down {
            summary.skipped += 1;
            return Ok(());
        }

        let remote_tmp = self.temp_file_path("remote");
        self.storage.download_file(rem, &remote_tmp).await?;
        let remote_bytes = fs::read(&remote_tmp)?;
        let _ = fs::remove_file(&remote_tmp);
        let local_bytes = fs::read(&loc.abs_path)?;

        match try_merge_archive_file(path, &local_bytes, &remote_bytes) {
            MergeOutcome::Merged { bytes, note } => {
                // Upload merged payload before replacing the local file so a failed upload leaves local intact.
                let merged_tmp = self.temp_file_path("merged");
                fs::write(&merged_tmp, &bytes)?;
                let parent_id = self.remote_parent_id(path).await?;
                let file_name = file_name_of(path);
                let now_ms = Utc::now().timestamp_millis();
                let sent = self
                    .storage
                    .upload_file(&parent_id, file_name, &merged_tmp, now_ms)
                    .await?;
                let _ = fs::remove_file(&merged_tmp);
                let _ = self.storage.trash_file(&rem.id).await;

                let dest = self.store.resolve_safe(path)?;
                write_atomic(&dest, &bytes)?;
                let local_mod = file_modified_ms_at(&dest);
                self.had_local_changes = true;
                state.put(
                    path,
                    CloudSyncBaselineEntry {
                        remote_id: sent.id,
                        remote_last_modified_ms: sent.last_modified_ms,
                        local_modified_ms: local_mod,
                        size: bytes.len() as u64,
                    },
                );
                summary.merged += 1;
                summary.conflict_notes.push(CloudConflictNote {
                    path: path.to_string(),
                    message: note.clone(),
                    merged: true,
                });
                self.log(format!("Объединено {path}: {note}"));
            }
            MergeOutcome::Conflict { reason } => {
                // Save remote version into `.conflicts/` so indexers never ingest it, and keep local.
                let conflict_path = self.conflict_backup_path(path);
                write_atomic(&conflict_path, &remote_bytes)?;
                let sent = self.upload_raw_replacing(path, loc, rem).await?;
                state.put(
                    path,
                    CloudSyncBaselineEntry {
                        remote_id: sent.0,
                        remote_last_modified_ms: sent.1,
                        local_modified_ms: loc.modified_ms,
                        size: loc.size,
                    },
                );
                summary.conflicts += 1;
                let rel_backup = conflict_path
                    .strip_prefix(self.store.root())
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_else(|_| ".conflicts/".to_string());
                summary.conflict_notes.push(CloudConflictNote {
                    path: path.to_string(),
                    message: format!("{reason}. Удалённая копия сохранена в {rel_backup}"),
                    merged: false,
                });
                self.log(format!("Конфликт {path}: {reason} (копия: {rel_backup})"));
            }
        }
        Ok(())
    }

    async fn do_upload(
        &mut self,
        path: &str,
        loc: &LocalArchiveEntry,
        old: Option<&RemoteFile>,
        state: &mut CloudSyncBaseline,
        summary: &mut CloudSyncSummary,
    ) -> Result<(), CoreError> {
        let parent_id = self.remote_parent_id(path).await?;
        let file_name = file_name_of(path);
        let sent = self
            .storage
            .upload_file(&parent_id, file_name, &loc.abs_path, loc.modified_ms)
            .await?;
        if let Some(prev) = old {
            let _ = self.storage.trash_file(&prev.id).await;
        }
        state.put(
            path,
            CloudSyncBaselineEntry {
                remote_id: sent.id,
                remote_last_modified_ms: sent.last_modified_ms,
                local_modified_ms: loc.modified_ms,
                size: loc.size,
            },
        );
        summary.uploaded += 1;
        self.log(format!("Загружено: {path}"));
        Ok(())
    }

    async fn upload_raw_replacing(
        &mut self,
        path: &str,
        loc: &LocalArchiveEntry,
        old: &RemoteFile,
    ) -> Result<(String, i64), CoreError> {
        let parent_id = self.remote_parent_id(path).await?;
        let file_name = file_name_of(path);
        let sent = self
            .storage
            .upload_file(&parent_id, file_name, &loc.abs_path, loc.modified_ms)
            .await?;
        let _ = self.storage.trash_file(&old.id).await;
        Ok((sent.id, sent.last_modified_ms))
    }

    async fn do_download(
        &mut self,
        path: &str,
        rem: &RemoteFile,
        state: &mut CloudSyncBaseline,
        summary: &mut CloudSyncSummary,
    ) -> Result<(), CoreError> {
        let tmp = self.temp_file_path("dl");
        self.storage.download_file(rem, &tmp).await?;
        let bytes = fs::read(&tmp)?;
        let _ = fs::remove_file(&tmp);

        let dest = self.store.resolve_safe(path)?;
        write_atomic(&dest, &bytes)?;
        let local_mod = file_modified_ms_at(&dest);
        self.had_local_changes = true;
        state.put(
            path,
            CloudSyncBaselineEntry {
                remote_id: rem.id.clone(),
                remote_last_modified_ms: rem.last_modified_ms,
                local_modified_ms: local_mod,
                size: bytes.len() as u64,
            },
        );
        summary.downloaded += 1;
        self.log(format!("Скачано: {path}"));
        Ok(())
    }

    async fn reconcile_folders(
        &mut self,
        local_folders: &BTreeSet<String>,
        remote_files: &BTreeMap<String, RemoteFile>,
        remote_tree: &RemoteTree,
        state: &mut CloudSyncBaseline,
        summary: &mut CloudSyncSummary,
        suppress_deletes: bool,
    ) {
        let local_map: HashMap<String, &String> = local_folders
            .iter()
            .map(|p| (p.to_ascii_lowercase(), p))
            .collect();
        let remote_map: HashMap<String, &String> = remote_tree
            .folders
            .keys()
            .map(|p| (p.to_ascii_lowercase(), p))
            .collect();
        let baseline = state.folder_paths();

        let mut keys: Vec<String> = local_map
            .keys()
            .chain(remote_map.keys())
            .chain(baseline.iter())
            .cloned()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        // Deepest first so empty child folders go before their parents.
        keys.sort_by_key(|k| std::cmp::Reverse(k.matches('/').count()));

        let mut trashed_folders = HashSet::new();

        for key in keys {
            let loc = local_map.get(&key).copied();
            let rem = remote_map.get(&key).copied();
            let res: Result<(), CoreError> = async {
                match (loc, rem) {
                    (Some(_), Some(rem_path)) => {
                        if let Some(fid) = remote_tree.folders.get(rem_path) {
                            state.put_folder(&key, fid.clone());
                        }
                    }
                    (Some(loc_path), None) => {
                        if !baseline.contains(&key) {
                            if self.up {
                                let segs: Vec<String> =
                                    loc_path.split('/').map(str::to_string).collect();
                                let fid = self
                                    .storage
                                    .ensure_folder_path(&self.remote_root_id, &segs)
                                    .await?;
                                state.put_folder(&key, fid);
                            }
                        } else if !suppress_deletes
                            && self.down
                            && remove_dir_if_empty(&self.store, loc_path)
                        {
                            state.remove_folder(&key);
                            summary.deleted += 1;
                        }
                    }
                    (None, Some(rem_path)) => {
                        let is_empty_remote = remote_files.keys().all(|p| {
                            !is_under_folder(p, &key) || self.trashed_remote.contains(p)
                        }) && remote_tree
                            .foreign_parents
                            .iter()
                            .all(|p| !is_under_folder(p, &key))
                            && remote_tree.folders.keys().all(|p| {
                                let pl = p.to_ascii_lowercase();
                                !is_under_folder(&pl, &key)
                                    || pl == key
                                    || trashed_folders.contains(&pl)
                            });
                        if !baseline.contains(&key) {
                            if self.down {
                                if let Ok(p) = self.store.resolve_safe(rem_path) {
                                    let _ = fs::create_dir_all(p);
                                }
                                if let Some(fid) = remote_tree.folders.get(rem_path) {
                                    state.put_folder(&key, fid.clone());
                                }
                            }
                        } else if !suppress_deletes && self.up && is_empty_remote {
                            if let Some(fid) = remote_tree.folders.get(rem_path) {
                                self.storage.trash_folder(fid).await?;
                                trashed_folders.insert(key.clone());
                                state.remove_folder(&key);
                                summary.deleted += 1;
                            }
                        }
                    }
                    (None, None) => {
                        state.remove_folder(&key);
                    }
                }
                Ok(())
            }
            .await;

            if let Err(err) = res {
                let msg = format!("{key}/: {err}");
                summary.errors.push(msg.clone());
                self.log(format!("Ошибка папки {msg}"));
            }
        }
    }

    fn temp_file_path(&self, tag: &str) -> PathBuf {
        self.tmp_dir
            .join(format!("{tag}_{}.tmp", uuid::Uuid::new_v4()))
    }

    fn conflict_backup_path(&self, rel_path: &str) -> PathBuf {
        let ts = Utc::now().format("%Y%m%dT%H%M%SZ");
        let safe_name = rel_path.replace('/', "__");
        let dir = self.store.root().join(".conflicts");
        let _ = fs::create_dir_all(&dir);
        dir.join(format!("{ts}_{safe_name}"))
    }
}

fn decide(
    loc: Option<&LocalArchiveEntry>,
    rem: Option<&RemoteFile>,
    st: Option<&CloudSyncBaselineEntry>,
    suppress_deletes: bool,
    up: bool,
    down: bool,
) -> SyncAction {
    match (loc, rem) {
        (Some(l), Some(r)) => match st {
            None => SyncAction::Compare,
            Some(base) => {
                let local_changed = l.modified_ms != base.local_modified_ms;
                let remote_changed =
                    r.last_modified_ms != base.remote_last_modified_ms || r.id != base.remote_id;
                match (local_changed, remote_changed) {
                    (true, false) => {
                        if up { SyncAction::Upload } else { SyncAction::Skip }
                    }
                    (false, true) => {
                        if down { SyncAction::Download } else { SyncAction::Skip }
                    }
                    (true, true) => SyncAction::Compare,
                    (false, false) => SyncAction::None,
                }
            }
        },
        (Some(l), None) => match st {
            None => {
                if up { SyncAction::Upload } else { SyncAction::Skip }
            }
            Some(base) if l.modified_ms != base.local_modified_ms => {
                if up { SyncAction::UploadKeptEdit } else { SyncAction::Skip }
            }
            Some(_) if suppress_deletes => SyncAction::Skip,
            Some(_) => {
                if down { SyncAction::DeleteLocal } else { SyncAction::Skip }
            }
        },
        (None, Some(r)) => match st {
            None => {
                if down { SyncAction::Download } else { SyncAction::Skip }
            }
            Some(base)
                if r.last_modified_ms != base.remote_last_modified_ms || r.id != base.remote_id =>
            {
                if down { SyncAction::DownloadKeptEdit } else { SyncAction::Skip }
            }
            Some(_) if suppress_deletes => SyncAction::Skip,
            Some(_) => {
                if up { SyncAction::TrashRemote } else { SyncAction::Skip }
            }
        },
        (None, None) => SyncAction::Forget,
    }
}

fn match_case(
    remote: BTreeMap<String, RemoteFile>,
    local: &BTreeMap<String, LocalArchiveEntry>,
) -> BTreeMap<String, RemoteFile> {
    let by_lower: HashMap<String, &String> = local
        .keys()
        .map(|k| (k.to_ascii_lowercase(), k))
        .collect();
    let mut out = BTreeMap::new();
    for (path, file) in remote {
        let spelled = if local.contains_key(&path) {
            path
        } else if let Some(loc_key) = by_lower.get(&path.to_ascii_lowercase()) {
            (*loc_key).clone()
        } else {
            path
        };
        out.insert(spelled, file);
    }
    out
}

fn join_rel(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_string()
    } else {
        format!("{prefix}/{name}")
    }
}

fn file_name_of(rel_path: &str) -> &str {
    rel_path.rsplit('/').next().unwrap_or(rel_path)
}

fn is_under_folder(path: &str, folder_key_lower: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower == folder_key_lower || lower.starts_with(&format!("{folder_key_lower}/"))
}

fn remove_dir_if_empty(store: &ArchiveStore, rel_path: &str) -> bool {
    let Ok(abs) = store.resolve_safe(rel_path) else {
        return false;
    };
    fs::remove_dir(abs).is_ok()
}

fn files_equal(a: &Path, b: &Path) -> Result<bool, CoreError> {
    let ma = fs::metadata(a)?;
    let mb = fs::metadata(b)?;
    if ma.len() != mb.len() {
        return Ok(false);
    }
    let ba = fs::read(a)?;
    let bb = fs::read(b)?;
    Ok(ba == bb)
}

#[allow(dead_code)]
fn _assert_system_time_send(_: SystemTime) {}
