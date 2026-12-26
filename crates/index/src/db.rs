use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use connectome_core::ArchiveStore;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::{IndexError, SCHEMA_SQL, SyncReport, sync_from_archive};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IndexStats {
    pub total_chats: i64,
    pub total_messages: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChatSummaryItem {
    pub chat_id: String,
    pub external_id: String,
    pub provider: String,
    #[serde(default)]
    pub account_id: Option<String>,
    #[serde(default)]
    pub account_label: Option<String>,
    pub title: String,
    pub custom_title: Option<String>,
    pub model: Option<String>,
    pub updated_at: String,
    pub message_count: i64,
    pub attachment_count: i64,
    pub widget_count: i64,
    pub is_pinned: bool,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AccountFilterOption {
    pub provider: String,
    pub account_id: Option<String>,
    pub account_label: String,
    pub chat_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TagCount {
    pub tag: String,
    pub count: i64,
}

pub const INDEX_SCHEMA_VERSION: &str = "8";

/// Normalizes Cyrillic `'ё'` / `'Ё'` to `'е'` / `'Е'` for consistent FTS5 indexing and querying.
pub fn normalize_yo(input: &str) -> String {
    if !input.contains(['ё', 'Ё']) {
        return input.to_string();
    }
    input
        .chars()
        .map(|c| match c {
            'ё' => 'е',
            'Ё' => 'Е',
            other => other,
        })
        .collect()
}

#[derive(Clone)]
pub struct IndexDb {
    conn: Arc<Mutex<Connection>>,
}

impl IndexDb {
    /// Opens or initializes `<LOCAL_CACHE_DIR>/cache.sqlite`.
    /// If an incompatible `schema_version` is detected in `meta`, resets the schema cleanly.
    pub fn open(db_path: impl AsRef<Path>) -> Result<Self, IndexError> {
        let path = db_path.as_ref();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        Self::init_connection(conn)
    }

    pub fn open_in_memory() -> Result<Self, IndexError> {
        let conn = Connection::open_in_memory()?;
        Self::init_connection(conn)
    }

    fn init_connection(conn: Connection) -> Result<Self, IndexError> {
        apply_pragmas(&conn)?;

        let meta_exists: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='meta')",
            [],
            |row| row.get(0),
        )?;

        let needs_reset = if meta_exists {
            let version: Option<String> = conn
                .query_row(
                    "SELECT value FROM meta WHERE key = 'schema_version'",
                    [],
                    |row| row.get(0),
                )
                .optional()?;
            !matches!(
                version.as_deref(),
                Some("5") | Some("6") | Some("7") | Some(INDEX_SCHEMA_VERSION)
            )
        } else {
            false
        };

        if needs_reset {
            drop_all_objects(&conn)?;
        } else if meta_exists {
            migrate_to_v7(&conn)?;
            migrate_to_v8(&conn)?;
        }

        conn.execute_batch(SCHEMA_SQL)?;
        conn.execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('schema_version', ?1)",
            [INDEX_SCHEMA_VERSION],
        )?;

        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    pub(crate) fn lock_conn(&self) -> Result<MutexGuard<'_, Connection>, IndexError> {
        self.conn
            .lock()
            .map_err(|_| IndexError::Join("SQLite connection mutex poisoned".to_string()))
    }

    /// Drops and recreates all tables in `cache.sqlite`, then re-indexes the entire `<ARCHIVE_DIR>`.
    pub fn rebuild_from_archive(&self, store: &ArchiveStore) -> Result<SyncReport, IndexError> {
        {
            let conn = self.lock_conn()?;
            drop_all_objects(&conn)?;
            conn.execute_batch(SCHEMA_SQL)?;
            conn.execute(
                "INSERT OR REPLACE INTO meta (key, value) VALUES ('schema_version', ?1)",
                [INDEX_SCHEMA_VERSION],
            )?;
        }
        sync_from_archive(self, store)
    }

    /// Verifies external-content FTS5 tables (`messages_fts`, `chats_fts`) via SQLite `integrity-check`.
    pub fn verify_fts_integrity(&self) -> Result<(), IndexError> {
        let conn = self.lock_conn()?;
        conn.execute_batch(
            "INSERT INTO messages_fts(messages_fts) VALUES('integrity-check');
             INSERT INTO chats_fts(chats_fts) VALUES('integrity-check');",
        )?;
        Ok(())
    }

    pub fn get_stats(&self) -> Result<IndexStats, IndexError> {
        let conn = self.lock_conn()?;
        let total_chats: i64 =
            conn.query_row("SELECT COUNT(*) FROM chats", [], |r| r.get(0))?;
        let total_messages: i64 =
            conn.query_row("SELECT COUNT(*) FROM messages", [], |r| r.get(0))?;
        Ok(IndexStats {
            total_chats,
            total_messages,
        })
    }

    pub fn list_chats(
        &self,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<ChatSummaryItem>, IndexError> {
        self.list_chats_filtered(None, None, limit, offset)
    }

    /// Same as [`Self::list_chats`], with provider/account filters applied before `LIMIT`.
    pub fn list_chats_filtered(
        &self,
        provider: Option<&str>,
        account_id: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<ChatSummaryItem>, IndexError> {
        let provider = provider.map(str::trim).filter(|s| !s.is_empty());
        let account_id = account_id.map(str::trim).filter(|s| !s.is_empty());
        let conn = self.lock_conn()?;
        let mut tags_by_chat: HashMap<String, Vec<String>> = HashMap::new();
        {
            let mut stmt = conn.prepare("SELECT chat_id, tag FROM chat_tags ORDER BY tag")?;
            let rows =
                stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            for row in rows {
                let (cid, tag) = row?;
                tags_by_chat.entry(cid).or_default().push(tag);
            }
        }

        let limit = limit.clamp(1, 10_000) as i64;
        let offset = offset as i64;
        let mut stmt = conn.prepare(
            "SELECT chat_id, external_id, provider, account_id, account_label,
                    title, custom_title, model,
                    updated_at, message_count, attachment_count, widget_count, is_pinned
             FROM chats
             WHERE (?3 IS NULL OR provider = ?3)
               AND (?4 IS NULL OR account_id = ?4)
             ORDER BY is_pinned DESC, updated_at DESC
             LIMIT ?1 OFFSET ?2",
        )?;
        let rows = stmt.query_map(params![limit, offset, provider, account_id], |r| {
            let chat_id: String = r.get(0)?;
            let pinned_int: i64 = r.get(12)?;
            Ok(ChatSummaryItem {
                tags: tags_by_chat.remove(&chat_id).unwrap_or_default(),
                chat_id,
                external_id: r.get(1)?,
                provider: r.get(2)?,
                account_id: r.get(3)?,
                account_label: r.get(4)?,
                title: r.get(5)?,
                custom_title: r.get(6)?,
                model: r.get(7)?,
                updated_at: r.get(8)?,
                message_count: r.get(9)?,
                attachment_count: r.get(10)?,
                widget_count: r.get(11)?,
                is_pinned: pinned_int != 0,
            })
        })?;

        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn list_tags(&self) -> Result<Vec<TagCount>, IndexError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT tag, COUNT(*) AS cnt FROM chat_tags GROUP BY tag ORDER BY cnt DESC, tag ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(TagCount {
                tag: r.get(0)?,
                count: r.get(1)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn set_chat_pinned(&self, chat_id: &str, pinned: bool) -> Result<(), IndexError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE chats SET is_pinned = ?1 WHERE chat_id = ?2",
            params![i64::from(pinned), chat_id],
        )?;
        Ok(())
    }

    /// Returns `(chat_id -> ChatSyncMarker)` for fast O(1) incremental & diff sync checks.
    pub fn get_chat_sync_markers(&self) -> Result<HashMap<String, ChatSyncMarker>, IndexError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT chat_id, updated_at, is_pinned, title, content_hash FROM chats",
        )?;
        let rows = stmt.query_map([], |r| {
            let id: String = r.get(0)?;
            let updated_at: String = r.get(1)?;
            let pinned: i64 = r.get(2)?;
            let title: String = r.get(3)?;
            let content_hash: String = r.get(4)?;
            Ok((
                id,
                ChatSyncMarker {
                    updated_at,
                    is_pinned: pinned != 0,
                    title,
                    content_hash,
                },
            ))
        })?;
        let mut map = HashMap::new();
        for row in rows {
            let (id, val) = row?;
            map.insert(id, val);
        }
        Ok(map)
    }

    /// Returns lightweight headers for all chats that have at least one attachment.
    pub fn list_chats_with_attachments(&self) -> Result<Vec<ChatMediaHeader>, IndexError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT chat_id, title, custom_title, provider, account_id, account_label, updated_at
             FROM chats
             WHERE attachment_count > 0
             ORDER BY updated_at DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(ChatMediaHeader {
                chat_id: r.get(0)?,
                title: r.get(1)?,
                custom_title: r.get(2)?,
                provider: r.get(3)?,
                account_id: r.get(4)?,
                account_label: r.get(5)?,
                updated_at: r.get(6)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }
}

#[derive(Debug, Clone)]
pub struct ChatMediaHeader {
    pub chat_id: String,
    pub title: String,
    pub custom_title: Option<String>,
    pub provider: String,
    pub account_id: Option<String>,
    pub account_label: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone)]
pub struct ChatSyncMarker {
    pub updated_at: String,
    pub is_pinned: bool,
    pub title: String,
    pub content_hash: String,
}

fn apply_pragmas(conn: &Connection) -> Result<(), IndexError> {
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA foreign_keys = ON;
         PRAGMA synchronous = NORMAL;
         PRAGMA temp_store = MEMORY;
         PRAGMA cache_size = -16000;
         PRAGMA busy_timeout = 5000;",
    )?;
    Ok(())
}

fn table_exists(conn: &Connection, table: &str) -> Result<bool, IndexError> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
        params![table],
        |r| r.get(0),
    )
    .map_err(Into::into)
}

fn table_has_column(conn: &Connection, table: &str, col: &str) -> Result<bool, IndexError> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(1))?;
    for row in rows {
        if row? == col {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Idempotent in-place migration from schema v5/v6 to v7 without dropping chats, tags, or manual projects.
fn migrate_to_v7(conn: &Connection) -> Result<(), IndexError> {
    // 1. projects: add `kind` and widen `status` CHECK to include 'ongoing'
    if table_exists(conn, "projects")? {
        let has_kind = table_has_column(conn, "projects", "kind")?;
        let table_sql: Option<String> = conn
            .query_row(
                "SELECT sql FROM sqlite_master WHERE type='table' AND name='projects'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        let has_ongoing_check = table_sql
            .as_deref()
            .map(|s| s.contains("'ongoing'"))
            .unwrap_or(false);

        if !has_kind || !has_ongoing_check {
            let kind_expr = if has_kind { "kind" } else { "'project'" };
            conn.execute_batch(&format!(
                "PRAGMA foreign_keys = OFF;
                 CREATE TABLE projects_v7 (
                     id                TEXT PRIMARY KEY,
                     name              TEXT NOT NULL,
                     kind              TEXT NOT NULL DEFAULT 'project' CHECK (kind IN ('project', 'sphere', 'state')),
                     summary           TEXT NOT NULL DEFAULT '',
                     status            TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'paused', 'done', 'ongoing')),
                     anchors_json      TEXT NOT NULL DEFAULT '[]',
                     domains_json      TEXT NOT NULL DEFAULT '[]',
                     is_manual         INTEGER NOT NULL DEFAULT 0,
                     first_activity_at INTEGER,
                     last_activity_at  INTEGER,
                     created_at        INTEGER NOT NULL,
                     updated_at        INTEGER NOT NULL
                 );
                 INSERT INTO projects_v7 (
                     id, name, kind, summary, status, anchors_json, domains_json,
                     is_manual, first_activity_at, last_activity_at, created_at, updated_at
                 )
                 SELECT
                     id, name, {kind_expr}, summary, status, anchors_json, domains_json,
                     is_manual, first_activity_at, last_activity_at, created_at, updated_at
                 FROM projects;
                 DROP TABLE projects;
                 ALTER TABLE projects_v7 RENAME TO projects;
                 PRAGMA foreign_keys = ON;"
            ))?;
        }
    }

    // 2. chat_passports: add `passport_version` (default 1) and `facets_json` (default '[]')
    if table_exists(conn, "chat_passports")? {
        if !table_has_column(conn, "chat_passports", "passport_version")? {
            conn.execute(
                "ALTER TABLE chat_passports ADD COLUMN passport_version INTEGER NOT NULL DEFAULT 1",
                [],
            )?;
        }
        if !table_has_column(conn, "chat_passports", "facets_json")? {
            conn.execute(
                "ALTER TABLE chat_passports ADD COLUMN facets_json TEXT NOT NULL DEFAULT '[]'",
                [],
            )?;
        }
    }

    // 3. chat_projects: add `role` (default 'primary') and `context_note`
    if table_exists(conn, "chat_projects")? {
        if !table_has_column(conn, "chat_projects", "role")? {
            conn.execute(
                "ALTER TABLE chat_projects ADD COLUMN role TEXT NOT NULL DEFAULT 'primary' CHECK (role IN ('primary', 'facet'))",
                [],
            )?;
        }
        if !table_has_column(conn, "chat_projects", "context_note")? {
            conn.execute(
                "ALTER TABLE chat_projects ADD COLUMN context_note TEXT",
                [],
            )?;
        }
    }

    Ok(())
}

/// Non-destructive migration to schema v8:
/// adds optional exact token usage columns (`input_tokens`, `output_tokens`, `cache_read_tokens`) to `messages`.
fn migrate_to_v8(conn: &Connection) -> Result<(), IndexError> {
    if table_exists(conn, "messages")? {
        for col in ["input_tokens", "output_tokens", "cache_read_tokens"] {
            if !table_has_column(conn, "messages", col)? {
                conn.execute(
                    &format!("ALTER TABLE messages ADD COLUMN {col} INTEGER"),
                    [],
                )?;
            }
        }
    }
    Ok(())
}

fn drop_all_objects(conn: &Connection) -> Result<(), IndexError> {
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TRIGGER IF EXISTS messages_ai;
         DROP TRIGGER IF EXISTS messages_ad;
         DROP TRIGGER IF EXISTS messages_au;
         DROP TRIGGER IF EXISTS chats_ai;
         DROP TRIGGER IF EXISTS chats_ad;
         DROP TRIGGER IF EXISTS chats_au;
         DROP TABLE IF EXISTS messages_fts;
         DROP TABLE IF EXISTS chats_fts;
         DROP TABLE IF EXISTS chat_passport_embeddings;
         DROP TABLE IF EXISTS project_embeddings;
         DROP TABLE IF EXISTS chat_projects;
         DROP TABLE IF EXISTS chat_passports;
         DROP TABLE IF EXISTS projects;
         DROP TABLE IF EXISTS ai_chat_summaries;
         DROP TABLE IF EXISTS embedding_meta;
         DROP TABLE IF EXISTS graph_edges;
         DROP TABLE IF EXISTS chat_tags;
         DROP TABLE IF EXISTS messages;
         DROP TABLE IF EXISTS chats;
         DROP TABLE IF EXISTS meta;
         PRAGMA foreign_keys = ON;",
    )?;
    Ok(())
}
