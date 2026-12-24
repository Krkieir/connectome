use rusqlite::types::Value as SqlValue;
use rusqlite::{params_from_iter};
use serde::{Deserialize, Serialize};

use crate::{IndexDb, IndexError, normalize_yo};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchQuery {
    pub query: String,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub account_id: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub date_from: Option<String>,
    #[serde(default)]
    pub date_to: Option<String>,
    #[serde(default)]
    pub only_active_branch: bool,
    #[serde(default = "default_true")]
    pub include_thinking: bool,
    #[serde(default = "default_limit")]
    pub limit: usize,
    #[serde(default)]
    pub offset: usize,
}

fn default_true() -> bool {
    true
}

fn default_limit() -> usize {
    20
}

impl Default for SearchQuery {
    fn default() -> Self {
        Self {
            query: String::new(),
            provider: None,
            account_id: None,
            project_id: None,
            tags: Vec::new(),
            date_from: None,
            date_to: None,
            only_active_branch: false,
            include_thinking: true,
            limit: 20,
            offset: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SearchHit {
    pub chat_id: String,
    pub title: String,
    pub custom_title: Option<String>,
    pub provider: String,
    #[serde(default)]
    pub account_id: Option<String>,
    #[serde(default)]
    pub account_label: Option<String>,
    pub updated_at: String,
    pub node_id: Option<String>,
    pub snippet: String,
    pub score: f64,
}

/// Normalizes `ё/Ё -> е/Е` and wraps each alphanumeric-containing token in FTS5 double quotes
/// so characters like `+`, `-`, `:`, or unbalanced `"` never trigger `fts5: syntax error`.
pub fn sanitize_fts5_query(raw: &str) -> Option<String> {
    let normalized = normalize_yo(raw);
    let terms: Vec<String> = normalized
        .split_whitespace()
        .filter(|tok| tok.chars().any(char::is_alphanumeric))
        .map(|tok| {
            let escaped = tok.replace('"', "\"\"");
            format!("\"{escaped}\"")
        })
        .collect();

    if terms.is_empty() {
        None
    } else {
        Some(terms.join(" "))
    }
}

pub fn search_archive(db: &IndexDb, q: &SearchQuery) -> Result<Vec<SearchHit>, IndexError> {
    let conn = db.lock_conn()?;
    let limit = q.limit.clamp(1, 500) as i64;
    let offset = q.offset as i64;

    let Some(fts_terms) = sanitize_fts5_query(&q.query) else {
        return browse_filtered_chats(&conn, q, limit, offset);
    };

    let msg_match = if q.include_thinking {
        fts_terms.clone()
    } else {
        format!("content_md_norm : ({fts_terms})")
    };

    let mut params: Vec<SqlValue> = Vec::new();
    let mut filter_sql = String::new();
    append_chat_filters(q, &mut filter_sql, &mut params);

    // Build UNION ALL across messages_fts and chats_fts using numbered parameters
    // ?1 is msg_match, ?2 is fts_terms (for chats_fts), followed by chat filters, then limit & offset.
    let mut all_params = Vec::with_capacity(params.len() + 4);
    all_params.push(SqlValue::Text(msg_match));
    all_params.push(SqlValue::Text(fts_terms));
    all_params.extend(params);

    let active_clause = if q.only_active_branch {
        " AND m.is_active_branch = 1"
    } else {
        ""
    };

    let limit_idx = all_params.len() + 1;
    let offset_idx = all_params.len() + 2;
    all_params.push(SqlValue::Integer(limit));
    all_params.push(SqlValue::Integer(offset));

    let sql = format!(
        "SELECT chat_id, title, custom_title, provider, account_id, account_label, updated_at, node_id, snippet, score
         FROM (
             SELECT
                 c.chat_id AS chat_id,
                 c.title AS title,
                 c.custom_title AS custom_title,
                 c.provider AS provider,
                 c.account_id AS account_id,
                 c.account_label AS account_label,
                 c.updated_at AS updated_at,
                 m.node_id AS node_id,
                 snippet(messages_fts, -1, '[', ']', '...', 16) AS snippet,
                 -bm25(messages_fts) AS score
             FROM messages_fts
             JOIN messages m ON m.id = messages_fts.rowid
             JOIN chats c ON c.chat_id = m.chat_id
             WHERE messages_fts MATCH ?1{active_clause}{filter_sql}

             UNION ALL

             SELECT
                 c.chat_id AS chat_id,
                 c.title AS title,
                 c.custom_title AS custom_title,
                 c.provider AS provider,
                 c.account_id AS account_id,
                 c.account_label AS account_label,
                 c.updated_at AS updated_at,
                 NULL AS node_id,
                 snippet(chats_fts, -1, '[', ']', '...', 16) AS snippet,
                 -bm25(chats_fts) * 1.2 AS score
             FROM chats_fts
             JOIN chats c ON c.rowid = chats_fts.rowid
             WHERE chats_fts MATCH ?2{filter_sql}
         )
         ORDER BY score DESC, updated_at DESC
         LIMIT ?{limit_idx} OFFSET ?{offset_idx}"
    );

    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(all_params), |row| {
        Ok(SearchHit {
            chat_id: row.get(0)?,
            title: row.get(1)?,
            custom_title: row.get(2)?,
            provider: row.get(3)?,
            account_id: row.get(4)?,
            account_label: row.get(5)?,
            updated_at: row.get(6)?,
            node_id: row.get(7)?,
            snippet: row.get(8)?,
            score: row.get(9)?,
        })
    })?;

    let mut hits = Vec::new();
    for row in rows {
        hits.push(row?);
    }
    Ok(hits)
}

fn browse_filtered_chats(
    conn: &rusqlite::Connection,
    q: &SearchQuery,
    limit: i64,
    offset: i64,
) -> Result<Vec<SearchHit>, IndexError> {
    let mut params: Vec<SqlValue> = Vec::new();
    let mut filter_sql = String::new();
    // Placeholder offset: filters start at ?1
    if let Some(provider) = q.provider.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        params.push(SqlValue::Text(provider.to_string()));
        filter_sql.push_str(&format!(" AND c.provider = ?{}", params.len()));
    }
    if let Some(acc) = q.account_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(lbl) = acc.strip_prefix("label:") {
            params.push(SqlValue::Text(lbl.to_string()));
            filter_sql.push_str(&format!(" AND c.account_label = ?{}", params.len()));
        } else {
            params.push(SqlValue::Text(acc.to_string()));
            filter_sql.push_str(&format!(" AND c.account_id = ?{}", params.len()));
        }
    }
    if let Some(pid) = q.project_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        params.push(SqlValue::Text(pid.to_string()));
        filter_sql.push_str(&format!(
            " AND EXISTS (SELECT 1 FROM chat_projects cp WHERE cp.chat_id = c.chat_id AND cp.project_id = ?{})",
            params.len()
        ));
    }
    if let Some(from) = &q.date_from {
        params.push(SqlValue::Text(from.clone()));
        filter_sql.push_str(&format!(" AND c.updated_at >= ?{}", params.len()));
    }
    if let Some(to) = &q.date_to {
        params.push(SqlValue::Text(to.clone()));
        filter_sql.push_str(&format!(" AND c.updated_at <= ?{}", params.len()));
    }
    for tag in &q.tags {
        params.push(SqlValue::Text(tag.clone()));
        filter_sql.push_str(&format!(
            " AND EXISTS (SELECT 1 FROM chat_tags ct WHERE ct.chat_id = c.chat_id AND ct.tag = ?{})",
            params.len()
        ));
    }

    let limit_idx = params.len() + 1;
    let offset_idx = params.len() + 2;
    params.push(SqlValue::Integer(limit));
    params.push(SqlValue::Integer(offset));

    let sql = format!(
        "SELECT c.chat_id, c.title, c.custom_title, c.provider, c.account_id, c.account_label, c.updated_at
         FROM chats c
         WHERE 1=1{filter_sql}
         ORDER BY c.updated_at DESC
         LIMIT ?{limit_idx} OFFSET ?{offset_idx}"
    );

    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(params), |row| {
        let title: String = row.get(1)?;
        Ok(SearchHit {
            chat_id: row.get(0)?,
            title: title.clone(),
            custom_title: row.get(2)?,
            provider: row.get(3)?,
            account_id: row.get(4)?,
            account_label: row.get(5)?,
            updated_at: row.get(6)?,
            node_id: None,
            snippet: title,
            score: 0.0,
        })
    })?;

    let mut hits = Vec::new();
    for row in rows {
        hits.push(row?);
    }
    Ok(hits)
}

fn append_chat_filters(q: &SearchQuery, filter_sql: &mut String, params: &mut Vec<SqlValue>) {
    // ?1 and ?2 are reserved for FTS MATCH expressions
    let base = 2;
    if let Some(provider) = q.provider.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        params.push(SqlValue::Text(provider.to_string()));
        filter_sql.push_str(&format!(" AND c.provider = ?{}", base + params.len()));
    }
    if let Some(acc) = q.account_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(lbl) = acc.strip_prefix("label:") {
            params.push(SqlValue::Text(lbl.to_string()));
            filter_sql.push_str(&format!(" AND c.account_label = ?{}", base + params.len()));
        } else {
            params.push(SqlValue::Text(acc.to_string()));
            filter_sql.push_str(&format!(" AND c.account_id = ?{}", base + params.len()));
        }
    }
    if let Some(pid) = q.project_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        params.push(SqlValue::Text(pid.to_string()));
        filter_sql.push_str(&format!(
            " AND EXISTS (SELECT 1 FROM chat_projects cp WHERE cp.chat_id = c.chat_id AND cp.project_id = ?{})",
            base + params.len()
        ));
    }
    if let Some(from) = &q.date_from {
        params.push(SqlValue::Text(from.clone()));
        filter_sql.push_str(&format!(" AND c.updated_at >= ?{}", base + params.len()));
    }
    if let Some(to) = &q.date_to {
        params.push(SqlValue::Text(to.clone()));
        filter_sql.push_str(&format!(" AND c.updated_at <= ?{}", base + params.len()));
    }
    for tag in &q.tags {
        params.push(SqlValue::Text(tag.clone()));
        filter_sql.push_str(&format!(
            " AND EXISTS (SELECT 1 FROM chat_tags ct WHERE ct.chat_id = c.chat_id AND ct.tag = ?{})",
            base + params.len()
        ));
    }
}
