//! Optional processing of freshly synced chats (`AiConfig::auto_process_after_sync`).

use connectome_core::ArchiveStore;
use connectome_index::{
    CURRENT_PASSPORT_VERSION, IndexDb, export_chat_passport_and_links_to_archive,
    get_chat_header_for_passport, get_chat_passport,
};
use tokio::sync::Mutex;

use crate::pipelines::embed_chat;
use crate::projects_pipeline::{
    extract_single_passport, refresh_passport_and_project_embeddings, route_chat_to_project,
};
use crate::{AiConfig, AiError, EmbeddingConfig, LlmClient};

/// Give up after this many failed chats in a row: the provider is most likely unavailable.
const MAX_CONSECUTIVE_FAILURES: usize = 3;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AutoProcessReport {
    pub processed: usize,
    pub errors: usize,
}

/// Embeds the given chats, extracts their passports and routes them to projects.
/// Does nothing unless the user enabled it. Manual project pins are never changed.
pub async fn process_synced_chats(
    config: &AiConfig,
    db: &IndexDb,
    store: &ArchiveStore,
    chat_ids: &[String],
) -> Result<AutoProcessReport, AiError> {
    let mut report = AutoProcessReport::default();
    if !config.auto_process_after_sync || chat_ids.is_empty() {
        return Ok(report);
    }
    // Runs of consecutive syncs are processed one after another.
    static RUNNING: Mutex<()> = Mutex::const_new(());
    let _running = RUNNING.lock().await;

    let embedder = match &config.roles.embeddings {
        EmbeddingConfig::Http { profile_id, model } => {
            let profile = config
                .profiles
                .iter()
                .find(|p| &p.id == profile_id)
                .ok_or_else(|| {
                    AiError::Config(format!("Embedding profile not found: {profile_id}"))
                })?;
            Some((LlmClient::new(profile.clone())?, model.as_str()))
        }
        EmbeddingConfig::Off => None,
    };

    let mut consecutive_failures = 0usize;
    for chat_id in chat_ids {
        match process_chat(config, db, store, embedder.as_ref(), chat_id).await {
            Ok(()) => {
                report.processed += 1;
                consecutive_failures = 0;
            }
            Err(err) => {
                tracing::warn!(chat_id = %chat_id, "Post-sync processing failed: {err}");
                report.errors += 1;
                consecutive_failures += 1;
                if consecutive_failures >= MAX_CONSECUTIVE_FAILURES {
                    tracing::warn!("Post-sync processing stopped after repeated failures");
                    break;
                }
            }
        }
    }
    Ok(report)
}

async fn process_chat(
    config: &AiConfig,
    db: &IndexDb,
    store: &ArchiveStore,
    embedder: Option<&(LlmClient, &str)>,
    chat_id: &str,
) -> Result<(), AiError> {
    let Some((content_hash, _, _)) = get_chat_header_for_passport(db, chat_id)? else {
        return Ok(()); // Not indexed (e.g. removed since the sync).
    };
    // An embedding failure must not prevent the passport and routing steps.
    let embedded = match embedder {
        Some((client, model)) => embed_chat(client, db, model, chat_id, &content_hash)
            .await
            .map(|_| ()),
        None => Ok(()),
    };

    let up_to_date = get_chat_passport(db, chat_id)?.is_some_and(|p| {
        p.content_hash == content_hash && p.passport_version >= CURRENT_PASSPORT_VERSION
    });
    if !up_to_date {
        extract_single_passport(config, db, chat_id).await?;
    }
    if let Err(err) = refresh_passport_and_project_embeddings(config, db).await {
        tracing::debug!("Passport/project embedding refresh skipped: {err}");
    }
    route_chat_to_project(config, db, chat_id).await?;
    export_chat_passport_and_links_to_archive(db, store, chat_id)?;
    embedded
}
