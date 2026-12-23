use std::collections::HashMap;
use std::path::Path;

use connectome_core::{AntigravitySummaryMeta, parse_antigravity_timestamp};
use rusqlite::{Connection, OpenFlags};

use crate::IndexError;

/// Opens Antigravity's `conversation_summaries.db` strictly read-only and extracts conversation
/// metadata plus aggregated FTS5 text bodies (used as fallback for legacy `.pb` conversations).
pub fn read_antigravity_summaries_readonly(
    antigravity_root: &Path,
) -> Result<HashMap<String, AntigravitySummaryMeta>, IndexError> {
    let db_path = antigravity_root.join("conversation_summaries.db");
    if !db_path.is_file() {
        return Ok(HashMap::new());
    }

    let conn = Connection::open_with_flags(
        &db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;

    let mut map: HashMap<String, AntigravitySummaryMeta> = HashMap::new();
    {
        let mut stmt = conn.prepare(
            "SELECT conversation_id, title, preview, step_count, last_modified_time,
                    workspace_uris, project_id, parent_conversation_id, agent_name
             FROM conversation_summaries",
        )?;
        let rows = stmt.query_map([], |row| {
            let cid: String = row.get(0)?;
            let title: String = row.get::<_, Option<String>>(1)?.unwrap_or_default();
            let preview: String = row.get::<_, Option<String>>(2)?.unwrap_or_default();
            let step_count: i64 = row.get::<_, Option<i64>>(3)?.unwrap_or(0);
            let last_mod_raw: String = row.get::<_, Option<String>>(4)?.unwrap_or_default();
            let ws_raw: String = row.get::<_, Option<String>>(5)?.unwrap_or_default();
            let project_id: Option<String> = row.get::<_, Option<String>>(6)?.filter(|s| !s.is_empty());
            let parent_id: Option<String> = row.get::<_, Option<String>>(7)?.filter(|s| !s.is_empty());
            let agent_name: Option<String> = row.get::<_, Option<String>>(8)?.filter(|s| !s.is_empty());

            let last_modified_time = parse_antigravity_timestamp(&last_mod_raw);
            let workspace_uris: Vec<String> = serde_json::from_str(&ws_raw)
                .unwrap_or_else(|_| {
                    ws_raw
                        .split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(ToString::to_string)
                        .collect()
                });

            Ok(AntigravitySummaryMeta {
                conversation_id: cid,
                title,
                preview,
                step_count: step_count.max(0) as usize,
                last_modified_time,
                workspace_uris,
                project_id,
                parent_conversation_id: parent_id,
                agent_name,
                fts_user_body: None,
                fts_agent_body: None,
            })
        })?;

        for row in rows {
            let meta = row?;
            map.insert(meta.conversation_id.clone(), meta);
        }
    }

    // Best-effort read of FTS5 text bodies for legacy `.pb` conversations without transcripts.
    if let Ok(mut stmt) = conn.prepare(
        "SELECT conversation_id, chunk_index, user_body, agent_body
         FROM conversations_fts
         ORDER BY conversation_id ASC, chunk_index ASC",
    ) {
        let fts_rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                row.get::<_, Option<String>>(3)?.unwrap_or_default(),
            ))
        });
        if let Ok(rows) = fts_rows {
            for item in rows.flatten() {
                let (cid, user_b, agent_b) = item;
                if let Some(entry) = map.get_mut(&cid) {
                    if !user_b.trim().is_empty() {
                        let slot = entry.fts_user_body.get_or_insert_with(String::new);
                        if !slot.is_empty() {
                            slot.push_str("\n\n");
                        }
                        slot.push_str(user_b.trim());
                    }
                    if !agent_b.trim().is_empty() {
                        let slot = entry.fts_agent_body.get_or_insert_with(String::new);
                        if !slot.is_empty() {
                            slot.push_str("\n\n");
                        }
                        slot.push_str(agent_b.trim());
                    }
                }
            }
        }
    }

    Ok(map)
}
