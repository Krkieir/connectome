use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use connectome_core::{ArchiveStore, ChatAnnotation, ChatDocument, NodeId, Role};
use rayon::prelude::*;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::{IndexDb, IndexError, normalize_yo};

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncReport {
    pub added_or_updated_chats: Vec<String>,
    pub removed_chats: Vec<String>,
    pub updated_annotations: Vec<String>,
    pub unchanged_chats: usize,
}

#[derive(Debug)]
struct CachedChatState {
    content_hash: String,
    chat_mtime_ns: i64,
    chat_size_bytes: i64,
    ann_mtime_ns: Option<i64>,
    ann_size_bytes: Option<i64>,
}

/// Incrementally synchronizes `<ARCHIVE_DIR>/chats` and `<ARCHIVE_DIR>/annotations` into `cache.sqlite`.
pub fn sync_from_archive(db: &IndexDb, store: &ArchiveStore) -> Result<SyncReport, IndexError> {
    let chats_dir = store.root().join("chats");
    let anns_dir = store.root().join("annotations");

    let disk_chats = scan_json_dir(&chats_dir)?;
    let disk_anns = scan_json_dir(&anns_dir)?;

    let existing = {
        let conn = db.lock_conn()?;
        load_cached_states(&conn)?
    };
    let mut report = SyncReport::default();

    // Parse changed chat JSONs in parallel outside the SQLite transaction.
    let changed_chats: Vec<(&String, &(PathBuf, i64, i64))> = disk_chats
        .iter()
        .filter(|(chat_id, (_, mtime_ns, size_bytes))| {
            !existing
                .get(*chat_id)
                .is_some_and(|p| p.chat_mtime_ns == *mtime_ns && p.chat_size_bytes == *size_bytes)
        })
        .collect();
    report.unchanged_chats += disk_chats.len() - changed_chats.len();

    let parsed_chats: Vec<(String, i64, i64, ChatDocument)> = changed_chats
        .par_iter()
        .filter_map(|(chat_id, (path, mtime_ns, size_bytes))| {
            let bytes = match fs::read(path) {
                Ok(b) => b,
                Err(err) => {
                    warn!(path = %path.display(), "Skipping unreadable chat JSON: {err}");
                    return None;
                }
            };
            match serde_json::from_slice::<ChatDocument>(&bytes) {
                Ok(doc) => Some(((*chat_id).clone(), *mtime_ns, *size_bytes, doc)),
                Err(err) => {
                    warn!(path = %path.display(), "Skipping invalid chat JSON: {err}");
                    None
                }
            }
        })
        .collect();

    let mut conn = db.lock_conn()?;
    let tx = conn.transaction()?;

    // 1. Remove chats that no longer exist on disk
    for chat_id in existing.keys() {
        if !disk_chats.contains_key(chat_id) {
            tx.execute("DELETE FROM chats WHERE chat_id = ?1", [chat_id])?;
            report.removed_chats.push(chat_id.clone());
        }
    }

    // 2. Insert or update chats
    for (chat_id, mtime_ns, size_bytes, doc) in &parsed_chats {
        let prev = existing.get(chat_id);
        let hash_unchanged = prev.is_some_and(|p| p.content_hash == doc.content_hash);
        if hash_unchanged {
            tx.execute(
                "UPDATE chats SET chat_mtime_ns = ?1, chat_size_bytes = ?2 WHERE chat_id = ?3",
                params![mtime_ns, size_bytes, chat_id],
            )?;
            report.unchanged_chats += 1;
            continue;
        }

        upsert_chat_and_messages(&tx, doc, *mtime_ns, *size_bytes)?;
        report.added_or_updated_chats.push(chat_id.clone());
    }

    // 3. Process annotations (only for chats present in DB)
    let active_chat_ids: HashSet<String> = {
        let mut stmt = tx.prepare("SELECT chat_id FROM chats")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        rows.collect::<Result<HashSet<_>, _>>()?
    };

    for (chat_id, (path, mtime_ns, size_bytes)) in &disk_anns {
        if !active_chat_ids.contains(chat_id) {
            continue;
        }
        let prev = existing.get(chat_id);
        let ann_unchanged = prev.is_some_and(|p| {
            p.ann_mtime_ns == Some(*mtime_ns) && p.ann_size_bytes == Some(*size_bytes)
        });
        if ann_unchanged {
            continue;
        }

        let bytes = fs::read(path)?;
        let ann: ChatAnnotation = match serde_json::from_slice(&bytes) {
            Ok(a) => a,
            Err(err) => {
                warn!(path = %path.display(), "Skipping invalid annotation JSON: {err}");
                continue;
            }
        };

        apply_annotation(&tx, &ann, *mtime_ns, *size_bytes)?;
        report.updated_annotations.push(chat_id.clone());
    }

    // 4. Clear annotations that were deleted from disk
    for (chat_id, prev) in &existing {
        if prev.ann_mtime_ns.is_some()
            && active_chat_ids.contains(chat_id)
            && !disk_anns.contains_key(chat_id)
        {
            clear_annotation(&tx, chat_id)?;
            report.updated_annotations.push(chat_id.clone());
        }
    }

    // 5. File-First contours sync (projects/*.json and passports/*.json) preserving is_manual=1
    let _contours = crate::archive_sync::sync_contours_from_archive_tx(&tx, store)?;

    tx.commit()?;
    Ok(report)
}

fn load_cached_states(conn: &Connection) -> Result<HashMap<String, CachedChatState>, IndexError> {
    let mut stmt = conn.prepare(
        "SELECT chat_id, content_hash, chat_mtime_ns, chat_size_bytes, ann_mtime_ns, ann_size_bytes
         FROM chats",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            CachedChatState {
                content_hash: row.get(1)?,
                chat_mtime_ns: row.get(2)?,
                chat_size_bytes: row.get(3)?,
                ann_mtime_ns: row.get(4)?,
                ann_size_bytes: row.get(5)?,
            },
        ))
    })?;

    let mut map = HashMap::new();
    for item in rows {
        let (id, state) = item?;
        map.insert(id, state);
    }
    Ok(map)
}

fn upsert_chat_and_messages(
    conn: &Connection,
    doc: &ChatDocument,
    mtime_ns: i64,
    size_bytes: i64,
) -> Result<(), IndexError> {
    let message_count = doc.nodes.len() as i64;
    let attachment_count: i64 = doc.nodes.values().map(|n| n.attachments.len() as i64).sum();
    let widget_count: i64 = doc.nodes.values().map(|n| n.widgets.len() as i64).sum();
    let is_pinned = i64::from(
        doc.metadata
            .get("gemini_pinned")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
    );
    let title_norm = normalize_yo(&doc.title);
    let account_id = doc
        .metadata
        .get("account_id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let account_label = doc
        .metadata
        .get("account_label")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    let mut upsert_chat_stmt = conn.prepare_cached(
        "INSERT INTO chats (
            chat_id, external_id, provider, account_id, account_label,
            title, title_norm, model,
            created_at, updated_at, source_url, content_hash,
            is_pinned, message_count, attachment_count, widget_count,
            chat_mtime_ns, chat_size_bytes
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)
        ON CONFLICT(chat_id) DO UPDATE SET
            external_id = excluded.external_id,
            provider = excluded.provider,
            account_id = excluded.account_id,
            account_label = excluded.account_label,
            title = excluded.title,
            title_norm = excluded.title_norm,
            model = excluded.model,
            created_at = excluded.created_at,
            updated_at = excluded.updated_at,
            source_url = excluded.source_url,
            content_hash = excluded.content_hash,
            is_pinned = MAX(chats.is_pinned, excluded.is_pinned),
            message_count = excluded.message_count,
            attachment_count = excluded.attachment_count,
            widget_count = excluded.widget_count,
            chat_mtime_ns = excluded.chat_mtime_ns,
            chat_size_bytes = excluded.chat_size_bytes",
    )?;
    upsert_chat_stmt.execute(params![
        doc.id,
        doc.external_id,
        doc.provider.as_str(),
        account_id,
        account_label,
        doc.title,
        title_norm,
        doc.model,
        doc.created_at.to_rfc3339(),
        doc.updated_at.to_rfc3339(),
        doc.source_url,
        doc.content_hash,
        is_pinned,
        message_count,
        attachment_count,
        widget_count,
        mtime_ns,
        size_bytes,
    ])?;

    let mut del_msg_stmt = conn.prepare_cached("DELETE FROM messages WHERE chat_id = ?1")?;
    del_msg_stmt.execute([&doc.id])?;

    let active_branch = compute_active_branch_set(doc);
    let mut stmt = conn.prepare_cached(
        "INSERT INTO messages (
            chat_id, node_id, role, is_active_branch, timestamp,
            thinking, thinking_norm, content_md, content_md_norm,
            input_tokens, output_tokens, cache_read_tokens
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
    )?;

    for node in doc.nodes.values() {
        let is_active = i64::from(active_branch.contains(&node.id));
        let ts = node.timestamp.map(|t| t.to_rfc3339());
        let thinking = node.thinking.as_deref().unwrap_or("");
        let thinking_norm = normalize_yo(thinking);
        let content_norm = normalize_yo(&node.content_md);
        let role_str = match node.role {
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::System => "system",
            Role::Tool => "tool",
        };
        let input_tokens = node.metadata.get("input_tokens").and_then(|v| v.as_i64());
        let output_tokens = node.metadata.get("output_tokens").and_then(|v| v.as_i64());
        let cache_read_tokens = node
            .metadata
            .get("cache_read_tokens")
            .and_then(|v| v.as_i64());

        stmt.execute(params![
            doc.id,
            node.id,
            role_str,
            is_active,
            ts,
            thinking,
            thinking_norm,
            node.content_md,
            content_norm,
            input_tokens,
            output_tokens,
            cache_read_tokens,
        ])?;
    }

    Ok(())
}

fn apply_annotation(
    conn: &Connection,
    ann: &ChatAnnotation,
    mtime_ns: i64,
    size_bytes: i64,
) -> Result<(), IndexError> {
    let custom_title_norm = ann
        .custom_title
        .as_deref()
        .map(normalize_yo)
        .unwrap_or_default();
    let notes_norm = normalize_yo(&ann.notes_md);

    conn.execute(
        "UPDATE chats
         SET custom_title = ?1,
             custom_title_norm = ?2,
             notes_md = ?3,
             notes_md_norm = ?4,
             ann_mtime_ns = ?5,
             ann_size_bytes = ?6,
             is_pinned = MAX(is_pinned, ?7)
         WHERE chat_id = ?8",
        params![
            ann.custom_title,
            custom_title_norm,
            ann.notes_md,
            notes_norm,
            mtime_ns,
            size_bytes,
            i64::from(ann.is_pinned()),
            ann.chat_id,
        ],
    )?;

    conn.execute("DELETE FROM chat_tags WHERE chat_id = ?1", [&ann.chat_id])?;
    let mut tag_stmt =
        conn.prepare_cached("INSERT OR IGNORE INTO chat_tags (chat_id, tag) VALUES (?1, ?2)")?;
    for tag in &ann.tags {
        let trimmed = tag.trim();
        if !trimmed.is_empty() {
            tag_stmt.execute(params![ann.chat_id, trimmed])?;
        }
    }

    Ok(())
}

fn clear_annotation(conn: &Connection, chat_id: &str) -> Result<(), IndexError> {
    conn.execute(
        "UPDATE chats
         SET custom_title = NULL,
             custom_title_norm = '',
             notes_md = '',
             notes_md_norm = '',
             ann_mtime_ns = NULL,
             ann_size_bytes = NULL
         WHERE chat_id = ?1",
        [chat_id],
    )?;
    conn.execute("DELETE FROM chat_tags WHERE chat_id = ?1", [chat_id])?;
    conn.execute(
        "DELETE FROM graph_edges WHERE source_chat_id = ?1 AND edge_type = 'manual'",
        [chat_id],
    )?;
    Ok(())
}

fn compute_active_branch_set(doc: &ChatDocument) -> HashSet<NodeId> {
    let mut active = HashSet::new();
    let mut cursor = doc.active_leaf_id.as_deref();
    while let Some(id) = cursor {
        if !active.insert(id.to_string()) {
            break;
        }
        cursor = doc.nodes.get(id).and_then(|n| n.parent_id.as_deref());
    }
    active
}

pub(crate) fn is_ignored_sync_file(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return true;
    };
    if name.starts_with('.')
        || name.ends_with(".tmp")
        || name.ends_with(".part")
        || name.ends_with(".crdownload")
    {
        return true;
    }
    !name.ends_with(".json")
}

fn scan_json_dir(dir: &Path) -> Result<HashMap<String, (PathBuf, i64, i64)>, IndexError> {
    let mut map = HashMap::new();
    if !dir.exists() {
        return Ok(map);
    }

    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if !path.is_file() || is_ignored_sync_file(&path) {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let meta = entry.metadata()?;
        let mtime_ns = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| i64::try_from(d.as_nanos()).unwrap_or(i64::MAX))
            .unwrap_or(0);
        let size_bytes = i64::try_from(meta.len()).unwrap_or(i64::MAX);
        map.insert(stem.to_string(), (path, mtime_ns, size_bytes));
    }

    Ok(map)
}
