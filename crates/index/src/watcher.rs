use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use connectome_core::ArchiveStore;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::task::JoinHandle;
use tracing::{debug, warn};

use crate::sync::is_ignored_sync_file;
use crate::{IndexDb, IndexError, sync_from_archive};

pub const DEFAULT_WATCHER_DEBOUNCE_MS: u64 = 500;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexUpdateEvent {
    pub updated_chat_ids: Vec<String>,
    pub removed_chat_ids: Vec<String>,
    pub updated_annotation_chat_ids: Vec<String>,
}

impl IndexUpdateEvent {
    pub fn is_empty(&self) -> bool {
        self.updated_chat_ids.is_empty()
            && self.removed_chat_ids.is_empty()
            && self.updated_annotation_chat_ids.is_empty()
    }
}

pub struct ArchiveWatcher {
    _watcher: RecommendedWatcher,
    events_tx: broadcast::Sender<IndexUpdateEvent>,
    changes_tx: broadcast::Sender<()>,
    paused: Arc<AtomicBool>,
    shutdown_tx: Option<oneshot::Sender<()>>,
    join_handle: Option<JoinHandle<()>>,
}

impl ArchiveWatcher {
    /// Starts watching `<ARCHIVE_DIR>/chats` and `<ARCHIVE_DIR>/annotations` with a 500ms debounce.
    pub fn start(db: IndexDb, store: ArchiveStore) -> Result<Self, IndexError> {
        Self::start_with_debounce(
            db,
            store,
            Duration::from_millis(DEFAULT_WATCHER_DEBOUNCE_MS),
        )
    }

    pub fn start_with_debounce(
        db: IndexDb,
        store: ArchiveStore,
        debounce: Duration,
    ) -> Result<Self, IndexError> {
        store.ensure_layout()?;

        let (raw_tx, mut raw_rx) = mpsc::unbounded_channel::<()>();
        let (events_tx, _) = broadcast::channel::<IndexUpdateEvent>(64);
        let events_tx_clone = events_tx.clone();
        let (changes_tx, _) = broadcast::channel::<()>(64);
        let changes_tx_clone = changes_tx.clone();
        let paused = Arc::new(AtomicBool::new(false));
        let paused_clone = paused.clone();
        let (shutdown_tx, mut shutdown_rx) = oneshot::channel::<()>();

        let mut watcher =
            notify::recommended_watcher(move |res: Result<Event, notify::Error>| match res {
                Ok(event) => {
                    if is_relevant_event(&event) {
                        let _ = raw_tx.send(());
                    }
                }
                Err(err) => warn!("File watcher error: {err}"),
            })?;

        watcher.watch(&store.root().join("chats"), RecursiveMode::NonRecursive)?;
        watcher.watch(
            &store.root().join("annotations"),
            RecursiveMode::NonRecursive,
        )?;
        let projects_dir = store.root().join("projects");
        if projects_dir.exists() {
            watcher.watch(&projects_dir, RecursiveMode::NonRecursive)?;
        }
        let passports_dir = store.root().join("passports");
        if passports_dir.exists() {
            watcher.watch(&passports_dir, RecursiveMode::NonRecursive)?;
        }

        let join_handle = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut shutdown_rx => {
                        debug!("ArchiveWatcher shutting down");
                        break;
                    }
                    msg = raw_rx.recv() => {
                        if msg.is_none() {
                            break;
                        }
                        // Debounce window: coalesce bursty writes/renames from cloud sync
                        tokio::time::sleep(debounce).await;
                        while raw_rx.try_recv().is_ok() {}

                        if paused_clone.load(Ordering::Relaxed) {
                            continue;
                        }

                        // Emit raw change signal even if the app already called sync_from_archive synchronously.
                        let _ = changes_tx_clone.send(());

                        let db_clone = db.clone();
                        let store_clone = store.clone();
                        match tokio::task::spawn_blocking(move || sync_from_archive(&db_clone, &store_clone)).await {
                            Ok(Ok(report)) => {
                                let evt = IndexUpdateEvent {
                                    updated_chat_ids: report.added_or_updated_chats,
                                    removed_chat_ids: report.removed_chats,
                                    updated_annotation_chat_ids: report.updated_annotations,
                                };
                                if !evt.is_empty() {
                                    let _ = events_tx_clone.send(evt);
                                }
                            }
                            Ok(Err(err)) => warn!("Watcher sync_from_archive failed: {err}"),
                            Err(err) => warn!("Watcher sync task panicked: {err}"),
                        }
                    }
                }
            }
        });

        Ok(Self {
            _watcher: watcher,
            events_tx,
            changes_tx,
            paused,
            shutdown_tx: Some(shutdown_tx),
            join_handle: Some(join_handle),
        })
    }

    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Release);
    }

    pub fn subscribe(&self) -> broadcast::Receiver<IndexUpdateEvent> {
        self.events_tx.subscribe()
    }

    /// Fires on every unpaused filesystem change in watched archive folders,
    /// including edits that the app already indexed synchronously.
    pub fn subscribe_changes(&self) -> broadcast::Receiver<()> {
        self.changes_tx.subscribe()
    }

    pub async fn shutdown(mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.join_handle.take() {
            let _ = handle.await;
        }
    }
}

impl Drop for ArchiveWatcher {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
    }
}

fn is_relevant_event(event: &Event) -> bool {
    if matches!(event.kind, EventKind::Access(_)) {
        return false;
    }
    if event.paths.is_empty() {
        return true;
    }
    event.paths.iter().any(|p| !is_ignored_sync_file(p))
}
