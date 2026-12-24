use std::collections::HashMap;
use std::hash::Hash;

use rusqlite::types::Value as SqlValue;
use rusqlite::{OptionalExtension, params, params_from_iter};
use serde::{Deserialize, Serialize};

use crate::{IndexDb, IndexError, SearchHit, SearchQuery, search_archive};

/// Abstraction for local or remote vector embedding engines.
pub trait EmbeddingEngine: Send + Sync {
    fn model_name(&self) -> &str;
    fn dim(&self) -> usize;
    fn embed_batch(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, IndexError>;
}

/// Default no-op embedding engine used when embeddings are disabled.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopEmbeddingEngine;

impl EmbeddingEngine for NoopEmbeddingEngine {
    fn model_name(&self) -> &str {
        "noop"
    }

    fn dim(&self) -> usize {
        0
    }

    fn embed_batch(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, IndexError> {
        Ok(vec![Vec::new(); texts.len()])
    }
}

/// Reciprocal Rank Fusion (RRF) for combining FTS5 and vector search rankings.
/// `k` is typically `60.0`.
pub fn reciprocal_rank_fusion<T: Eq + Hash + Clone>(
    ranked_lists: &[&[T]],
    k: f64,
) -> Vec<(T, f64)> {
    let mut scores: HashMap<T, f64> = HashMap::new();
    for list in ranked_lists {
        for (rank_zero, item) in list.iter().enumerate() {
            let contribution = 1.0 / (k + (rank_zero as f64) + 1.0);
            *scores.entry(item.clone()).or_insert(0.0) += contribution;
        }
    }
    let mut out: Vec<(T, f64)> = scores.into_iter().collect();
    out.sort_by(|a, b| b.1.total_cmp(&a.1));
    out
}

pub fn encode_f32_vec(vec: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(vec.len() * 4);
    for v in vec {
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    bytes
}

pub fn decode_f32_vec(bytes: &[u8]) -> Vec<f32> {
    bytes
        .chunks_exact(4)
        .map(|chunk| f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
        .collect()
}

pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let mut dot = 0.0_f32;
    let mut na = 0.0_f32;
    let mut nb = 0.0_f32;
    for (x, y) in a.iter().zip(b.iter()) {
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    let denom = na.sqrt() * nb.sqrt();
    if denom <= f32::EPSILON {
        0.0
    } else {
        dot / denom
    }
}

/// Splits long message text into overlapping character chunks aligned to char boundaries.
pub fn chunk_text(text: &str, max_chars: usize, overlap: usize) -> Vec<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() <= max_chars {
        return vec![trimmed.to_string()];
    }
    let step = max_chars.saturating_sub(overlap).max(1);
    let mut chunks = Vec::new();
    let mut start = 0;
    while start < chars.len() {
        let end = (start + max_chars).min(chars.len());
        let slice: String = chars[start..end].iter().collect();
        if !slice.trim().is_empty() {
            chunks.push(slice);
        }
        if end == chars.len() {
            break;
        }
        start += step;
    }
    chunks
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbeddingPendingItem {
    pub chat_id: String,
    pub node_id: String,
    pub chunk_idx: i64,
    pub role: String,
    pub content_hash: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbeddingRecord {
    pub chat_id: String,
    pub node_id: String,
    pub chunk_idx: i64,
    pub role: String,
    pub content_hash: String,
    pub vector: Vec<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbeddingStatus {
    pub model_name: String,
    pub embedded_chats: i64,
    pub total_chats: i64,
    pub embedded_chunks: i64,
}

pub fn list_pending_embedding_chats(
    db: &IndexDb,
    model_name: &str,
    limit: usize,
) -> Result<Vec<(String, String)>, IndexError> {
    let conn = db.lock_conn()?;
    let mut stmt = conn.prepare(
        "SELECT c.chat_id, c.content_hash
         FROM chats c
         WHERE EXISTS (
             SELECT 1 FROM messages m
             WHERE m.chat_id = c.chat_id AND m.is_active_branch = 1 AND length(trim(m.content_md)) > 0
         )
         AND NOT EXISTS (
             SELECT 1 FROM embedding_meta e
             WHERE e.chat_id = c.chat_id AND e.model_name = ?1 AND e.content_hash = c.content_hash
         )
         ORDER BY c.updated_at DESC
         LIMIT ?2",
    )?;
    let rows = stmt
        .query_map(params![model_name, limit as i64], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn load_chat_chunks_for_embedding(
    db: &IndexDb,
    chat_id: &str,
    content_hash: &str,
) -> Result<Vec<EmbeddingPendingItem>, IndexError> {
    let conn = db.lock_conn()?;
    let mut stmt = conn.prepare(
        "SELECT node_id, role, content_md
         FROM messages
         WHERE chat_id = ?1 AND is_active_branch = 1 AND length(trim(content_md)) > 0
         ORDER BY id ASC",
    )?;
    let rows = stmt
        .query_map(params![chat_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;

    let mut out = Vec::new();
    for (node_id, role, content_md) in rows {
        let chunks = chunk_text(&content_md, 1400, 150);
        for (idx, text) in chunks.into_iter().enumerate() {
            out.push(EmbeddingPendingItem {
                chat_id: chat_id.to_string(),
                node_id: node_id.clone(),
                chunk_idx: idx as i64,
                role: role.clone(),
                content_hash: content_hash.to_string(),
                text,
            });
        }
    }
    Ok(out)
}

pub fn replace_chat_embeddings(
    db: &IndexDb,
    chat_id: &str,
    model_name: &str,
    records: &[EmbeddingRecord],
) -> Result<(), IndexError> {
    let mut conn = db.lock_conn()?;
    let tx = conn.transaction()?;
    tx.execute(
        "DELETE FROM embedding_meta WHERE chat_id = ?1 AND model_name = ?2",
        params![chat_id, model_name],
    )?;
    {
        let mut stmt = tx.prepare(
            "INSERT INTO embedding_meta (chat_id, node_id, chunk_idx, role, model_name, content_hash, dim, vector_blob)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )?;
        for rec in records {
            let blob = encode_f32_vec(&rec.vector);
            stmt.execute(params![
                rec.chat_id,
                rec.node_id,
                rec.chunk_idx,
                rec.role,
                model_name,
                rec.content_hash,
                rec.vector.len() as i64,
                blob
            ])?;
        }
    }
    tx.commit()?;
    Ok(())
}

pub fn get_embedding_status(db: &IndexDb, model_name: &str) -> Result<EmbeddingStatus, IndexError> {
    let conn = db.lock_conn()?;
    let total_chats: i64 = conn.query_row("SELECT COUNT(*) FROM chats", [], |r| r.get(0))?;
    let embedded_chats: i64 = conn.query_row(
        "SELECT COUNT(DISTINCT chat_id) FROM embedding_meta WHERE model_name = ?1",
        params![model_name],
        |r| r.get(0),
    )?;
    let embedded_chunks: i64 = conn.query_row(
        "SELECT COUNT(*) FROM embedding_meta WHERE model_name = ?1",
        params![model_name],
        |r| r.get(0),
    )?;
    Ok(EmbeddingStatus {
        model_name: model_name.to_string(),
        embedded_chats,
        total_chats,
        embedded_chunks,
    })
}

#[allow(clippy::too_many_arguments)]
pub fn vector_search(
    db: &IndexDb,
    query_vec: &[f32],
    model_name: &str,
    provider: Option<&str>,
    account_id: Option<&str>,
    project_id: Option<&str>,
    tags: &[String],
    role_filter: Option<&str>,
    limit: usize,
) -> Result<Vec<SearchHit>, IndexError> {
    if query_vec.is_empty() {
        return Ok(Vec::new());
    }
    let conn = db.lock_conn()?;
    let mut sql = String::from(
        "SELECT e.chat_id, e.node_id, e.vector_blob, c.title, c.custom_title, c.provider,
                c.account_id, c.account_label, c.updated_at,
                substr(COALESCE(m.content_md, ''), 1, 240)
         FROM embedding_meta e
         JOIN chats c ON c.chat_id = e.chat_id
         LEFT JOIN messages m ON m.chat_id = e.chat_id AND m.node_id = e.node_id
         WHERE e.model_name = ?",
    );
    let mut params: Vec<SqlValue> = vec![SqlValue::Text(model_name.to_string())];

    if let Some(prov) = provider.filter(|p| !p.is_empty()) {
        sql.push_str(" AND c.provider = ?");
        params.push(SqlValue::Text(prov.to_string()));
    }
    if let Some(acc) = account_id.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(lbl) = acc.strip_prefix("label:") {
            sql.push_str(" AND c.account_label = ?");
            params.push(SqlValue::Text(lbl.to_string()));
        } else {
            sql.push_str(" AND c.account_id = ?");
            params.push(SqlValue::Text(acc.to_string()));
        }
    }
    if let Some(pid) = project_id.map(str::trim).filter(|s| !s.is_empty()) {
        sql.push_str(
            " AND EXISTS (SELECT 1 FROM chat_projects cp WHERE cp.chat_id = c.chat_id AND cp.project_id = ?)",
        );
        params.push(SqlValue::Text(pid.to_string()));
    }
    if let Some(role) = role_filter.filter(|r| !r.is_empty()) {
        sql.push_str(" AND e.role = ?");
        params.push(SqlValue::Text(role.to_string()));
    }
    for tag in tags {
        sql.push_str(
            " AND EXISTS (SELECT 1 FROM chat_tags ct WHERE ct.chat_id = c.chat_id AND ct.tag = ?)",
        );
        params.push(SqlValue::Text(tag.clone()));
    }

    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(params), |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Vec<u8>>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, Option<String>>(4)?,
            row.get::<_, String>(5)?,
            row.get::<_, Option<String>>(6)?,
            row.get::<_, Option<String>>(7)?,
            row.get::<_, String>(8)?,
            row.get::<_, String>(9)?,
        ))
    })?;

    let mut best_by_chat: HashMap<String, SearchHit> = HashMap::new();
    for row in rows {
        let (
            chat_id,
            node_id,
            blob,
            title,
            custom_title,
            prov,
            account_id,
            account_label,
            updated_at,
            snippet,
        ) = row?;
        let vec = decode_f32_vec(&blob);
        let sim = cosine_similarity(query_vec, &vec) as f64;
        if sim <= 0.0 {
            continue;
        }
        let replace = best_by_chat
            .get(&chat_id)
            .map(|existing| sim > existing.score)
            .unwrap_or(true);
        if replace {
            best_by_chat.insert(
                chat_id.clone(),
                SearchHit {
                    chat_id,
                    title,
                    custom_title,
                    provider: prov,
                    account_id,
                    account_label,
                    updated_at,
                    node_id: Some(node_id),
                    snippet,
                    score: sim,
                },
            );
        }
    }

    let mut out: Vec<SearchHit> = best_by_chat.into_values().collect();
    out.sort_by(|a, b| b.score.total_cmp(&a.score));
    out.truncate(limit.clamp(1, 500));
    Ok(out)
}

/// Combines FTS5 search (`search_archive`) and `vector_search` using Reciprocal Rank Fusion.
pub fn hybrid_search(
    db: &IndexDb,
    query: &SearchQuery,
    query_vec: Option<&[f32]>,
    model_name: Option<&str>,
    role_filter: Option<&str>,
) -> Result<Vec<SearchHit>, IndexError> {
    let fetch_limit = (query.limit * 3).clamp(20, 300);
    let mut fts_q = query.clone();
    fts_q.limit = fetch_limit;
    fts_q.offset = 0;

    let fts_hits = if query.query.trim().is_empty() {
        Vec::new()
    } else {
        search_archive(db, &fts_q)?
    };

    let vec_hits = match (query_vec, model_name) {
        (Some(v), Some(m)) if !v.is_empty() => vector_search(
            db,
            v,
            m,
            query.provider.as_deref(),
            query.account_id.as_deref(),
            query.project_id.as_deref(),
            &query.tags,
            role_filter,
            fetch_limit,
        )?,
        _ => Vec::new(),
    };

    if vec_hits.is_empty() {
        return Ok(fts_hits.into_iter().take(query.limit).collect());
    }
    if fts_hits.is_empty() {
        return Ok(vec_hits.into_iter().take(query.limit).collect());
    }

    let mut hit_map: HashMap<String, SearchHit> = HashMap::new();
    let fts_ids: Vec<String> = fts_hits
        .iter()
        .map(|h| {
            hit_map.entry(h.chat_id.clone()).or_insert_with(|| h.clone());
            h.chat_id.clone()
        })
        .collect();
    let vec_ids: Vec<String> = vec_hits
        .iter()
        .map(|h| {
            hit_map.entry(h.chat_id.clone()).or_insert_with(|| h.clone());
            h.chat_id.clone()
        })
        .collect();

    let fused = reciprocal_rank_fusion(&[&fts_ids, &vec_ids], 60.0);
    let mut out = Vec::with_capacity(query.limit.min(fused.len()));
    for (chat_id, rrf_score) in fused.into_iter().take(query.limit) {
        if let Some(mut hit) = hit_map.remove(&chat_id) {
            hit.score = rrf_score;
            out.push(hit);
        }
    }
    Ok(out)
}

pub fn get_cached_ai_summary(
    db: &IndexDb,
    chat_id: &str,
    content_hash: &str,
    model_name: &str,
) -> Result<Option<String>, IndexError> {
    let conn = db.lock_conn()?;
    let res = conn
        .query_row(
            "SELECT summary_json FROM ai_chat_summaries
             WHERE chat_id = ?1 AND content_hash = ?2 AND model_name = ?3",
            params![chat_id, content_hash, model_name],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    Ok(res)
}

pub fn upsert_ai_summary(
    db: &IndexDb,
    chat_id: &str,
    content_hash: &str,
    model_name: &str,
    summary_json: &str,
    updated_at: &str,
) -> Result<(), IndexError> {
    let conn = db.lock_conn()?;
    conn.execute(
        "INSERT INTO ai_chat_summaries (chat_id, content_hash, model_name, summary_json, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(chat_id, content_hash, model_name) DO UPDATE SET
           summary_json = excluded.summary_json,
           updated_at = excluded.updated_at",
        params![chat_id, content_hash, model_name, summary_json, updated_at],
    )?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VerifiedCitation {
    pub chat_id: String,
    pub node_id: Option<String>,
    pub title: String,
    pub updated_at: String,
    pub snippet: String,
}

/// Verifies that a cited `(chat_id, node_id)` actually exists in `cache.sqlite`
/// and returns its real title, timestamp, and text snippet.
pub fn verify_citation(
    db: &IndexDb,
    chat_id: &str,
    node_id: Option<&str>,
) -> Result<Option<VerifiedCitation>, IndexError> {
    let conn = db.lock_conn()?;
    let chat_row: Option<(String, Option<String>, String)> = conn
        .query_row(
            "SELECT title, custom_title, updated_at FROM chats WHERE chat_id = ?1",
            params![chat_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;

    let Some((title, custom_title, updated_at)) = chat_row else {
        return Ok(None);
    };
    let display_title = custom_title
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(title);

    let (resolved_node, snippet) = if let Some(nid) = node_id.filter(|s| !s.trim().is_empty()) {
        let msg: Option<String> = conn
            .query_row(
                "SELECT substr(content_md, 1, 280) FROM messages WHERE chat_id = ?1 AND node_id = ?2",
                params![chat_id, nid],
                |r| r.get(0),
            )
            .optional()?;
        match msg {
            Some(s) => (Some(nid.to_string()), s),
            None => return Ok(None),
        }
    } else {
        let first: Option<String> = conn
            .query_row(
                "SELECT substr(content_md, 1, 280) FROM messages WHERE chat_id = ?1 ORDER BY id ASC LIMIT 1",
                params![chat_id],
                |r| r.get(0),
            )
            .optional()?;
        (None, first.unwrap_or_default())
    };

    Ok(Some(VerifiedCitation {
        chat_id: chat_id.to_string(),
        node_id: resolved_node,
        title: display_title,
        updated_at,
        snippet,
    }))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiChatMessageRow {
    pub node_id: String,
    pub role: String,
    pub timestamp: Option<String>,
    pub content_md: String,
}

pub fn load_active_messages_for_ai(
    db: &IndexDb,
    chat_id: &str,
) -> Result<Vec<AiChatMessageRow>, IndexError> {
    let conn = db.lock_conn()?;
    let mut stmt = conn.prepare(
        "SELECT node_id, role, timestamp, content_md
         FROM messages
         WHERE chat_id = ?1 AND is_active_branch = 1
         ORDER BY id ASC",
    )?;
    let rows = stmt
        .query_map(params![chat_id], |row| {
            Ok(AiChatMessageRow {
                node_id: row.get(0)?,
                role: row.get(1)?,
                timestamp: row.get(2)?,
                content_md: row.get(3)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Formats a compact representation of a `ChatPassport` for vector embedding:
/// `intent + project_hint + artifacts + facets`.
pub fn format_chat_passport_embedding_text(
    intent: &str,
    project_hint: Option<&str>,
    artifacts: &[String],
    facets: &[crate::projects::ChatPassportFacet],
) -> String {
    let mut parts = Vec::new();
    let intent = intent.trim();
    if !intent.is_empty() {
        parts.push(intent.to_string());
    }
    if let Some(hint) = project_hint.map(str::trim).filter(|s| !s.is_empty()) {
        parts.push(format!("Project: {hint}"));
    }
    if !artifacts.is_empty() {
        parts.push(format!("Artifacts: {}", artifacts.join(", ")));
    }
    for facet in facets {
        let mut f_parts = Vec::new();
        let topic = facet.topic.trim();
        if !topic.is_empty() {
            f_parts.push(format!("[{}] {topic}", facet.kind.as_str()));
        }
        let summary = facet.summary.trim();
        if !summary.is_empty() {
            f_parts.push(summary.to_string());
        }
        if !facet.signals.is_empty() {
            f_parts.push(facet.signals.join(", "));
        }
        if !f_parts.is_empty() {
            parts.push(f_parts.join(" — "));
        }
    }
    parts.join("\n")
}

/// Formats a compact representation of a `Project` / `Sphere` / `State` for vector embedding:
/// `kind + name + summary + anchors`.
pub fn format_project_passport_embedding_text(
    name: &str,
    kind: crate::projects::ProjectKind,
    summary: &str,
    anchors: &[String],
) -> String {
    let mut parts = Vec::new();
    parts.push(format!("Type: {}", kind.as_str()));
    let name = name.trim();
    if !name.is_empty() {
        parts.push(name.to_string());
    }
    let summary = summary.trim();
    if !summary.is_empty() {
        parts.push(summary.to_string());
    }
    if !anchors.is_empty() {
        parts.push(format!("Anchors: {}", anchors.join(", ")));
    }
    parts.join("\n")
}

/// Deterministic 64-bit FNV-1a hash of a project's passport fields for cache invalidation.
pub fn compute_project_passport_hash(
    name: &str,
    kind: crate::projects::ProjectKind,
    summary: &str,
    anchors: &[String],
) -> String {
    let text = format_project_passport_embedding_text(name, kind, summary, anchors);
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in text.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

/// Lists chats whose compact passport embedding is missing or stale for `model_name`.
/// Uses `chat_passports` (`intent + project_hint + artifacts`) when present, with a clean
/// fallback to chat title + first active message snippet when a passport hasn't been extracted yet.
pub fn list_pending_passport_embedding_chats(
    db: &IndexDb,
    model_name: &str,
    limit: usize,
) -> Result<Vec<(String, String, String)>, IndexError> {
    let conn = db.lock_conn()?;
    let limit = limit.clamp(1, 5000) as i64;
    let mut stmt = conn.prepare(
        "SELECT c.chat_id,
                c.content_hash,
                COALESCE(NULLIF(trim(c.custom_title), ''), c.title) AS display_title,
                p.intent,
                p.project_hint,
                p.artifacts_json,
                p.facets_json
         FROM chats c
         LEFT JOIN chat_passports p ON p.chat_id = c.chat_id
         WHERE NOT EXISTS (
             SELECT 1 FROM chat_passport_embeddings e
             WHERE e.chat_id = c.chat_id
               AND e.model_name = ?1
               AND e.content_hash = c.content_hash
         )
         ORDER BY c.updated_at DESC
         LIMIT ?2",
    )?;
    let rows = stmt
        .query_map(params![model_name, limit], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, Option<String>>(6)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;

    let mut out = Vec::with_capacity(rows.len());
    for (chat_id, content_hash, title, intent_opt, hint_opt, artifacts_opt, facets_opt) in rows {
        let text = if let Some(intent) = intent_opt.filter(|s| !s.trim().is_empty()) {
            let artifacts: Vec<String> = artifacts_opt
                .as_deref()
                .and_then(|j| serde_json::from_str(j).ok())
                .unwrap_or_default();
            let facets: Vec<crate::projects::ChatPassportFacet> = facets_opt
                .as_deref()
                .and_then(|j| serde_json::from_str(j).ok())
                .unwrap_or_default();
            format_chat_passport_embedding_text(&intent, hint_opt.as_deref(), &artifacts, &facets)
        } else {
            let snippet: Option<String> = conn
                .query_row(
                    "SELECT substr(content_md, 1, 800)
                     FROM messages
                     WHERE chat_id = ?1 AND is_active_branch = 1 AND length(trim(content_md)) > 0
                     ORDER BY id ASC LIMIT 1",
                    params![chat_id],
                    |r| r.get(0),
                )
                .optional()?;
            match snippet {
                Some(s) if !s.trim().is_empty() => format!("{title}\n{s}"),
                _ => title,
            }
        };
        if !text.trim().is_empty() {
            out.push((chat_id, content_hash, text));
        }
    }
    Ok(out)
}

pub fn upsert_chat_passport_embedding(
    db: &IndexDb,
    chat_id: &str,
    model_name: &str,
    content_hash: &str,
    vector: &[f32],
) -> Result<(), IndexError> {
    if vector.is_empty() {
        return Ok(());
    }
    let conn = db.lock_conn()?;
    let blob = encode_f32_vec(vector);
    let now = crate::now_unix_secs();
    conn.execute(
        "INSERT INTO chat_passport_embeddings (chat_id, model_name, content_hash, dim, vector_blob, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(chat_id, model_name) DO UPDATE SET
             content_hash = excluded.content_hash,
             dim = excluded.dim,
             vector_blob = excluded.vector_blob,
             updated_at = excluded.updated_at",
        params![
            chat_id,
            model_name,
            content_hash,
            vector.len() as i64,
            blob,
            now
        ],
    )?;
    Ok(())
}

pub fn load_all_chat_passport_embeddings(
    db: &IndexDb,
    model_name: Option<&str>,
) -> Result<HashMap<String, Vec<f32>>, IndexError> {
    let conn = db.lock_conn()?;
    let mut out = HashMap::new();
    if let Some(m) = model_name {
        let mut stmt = conn.prepare(
            "SELECT chat_id, vector_blob FROM chat_passport_embeddings WHERE model_name = ?1",
        )?;
        let rows = stmt.query_map(params![m], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?))
        })?;
        for row in rows {
            let (cid, blob) = row?;
            out.insert(cid, decode_f32_vec(&blob));
        }
    } else {
        let mut stmt = conn.prepare(
            "SELECT chat_id, vector_blob FROM chat_passport_embeddings ORDER BY updated_at ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?))
        })?;
        for row in rows {
            let (cid, blob) = row?;
            out.insert(cid, decode_f32_vec(&blob));
        }
    }
    Ok(out)
}

pub fn list_pending_project_embeddings(
    db: &IndexDb,
    model_name: &str,
) -> Result<Vec<(String, String, String)>, IndexError> {
    let conn = db.lock_conn()?;
    let mut stmt = conn.prepare(
        "SELECT id, name, kind, summary, anchors_json FROM projects",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;

    let mut out = Vec::new();
    for (id, name, kind_str, summary, anchors_json) in rows {
        let kind = crate::projects::ProjectKind::from_db(&kind_str);
        let anchors: Vec<String> = serde_json::from_str(&anchors_json).unwrap_or_default();
        let hash = compute_project_passport_hash(&name, kind, &summary, &anchors);
        let up_to_date: bool = conn
            .query_row(
                "SELECT EXISTS(
                    SELECT 1 FROM project_embeddings
                    WHERE project_id = ?1 AND model_name = ?2 AND passport_hash = ?3
                )",
                params![id, model_name, hash],
                |r| r.get(0),
            )
            .unwrap_or(false);
        if !up_to_date {
            let text = format_project_passport_embedding_text(&name, kind, &summary, &anchors);
            if !text.trim().is_empty() {
                out.push((id, hash, text));
            }
        }
    }
    Ok(out)
}

pub fn upsert_project_embedding(
    db: &IndexDb,
    project_id: &str,
    model_name: &str,
    passport_hash: &str,
    vector: &[f32],
) -> Result<(), IndexError> {
    if vector.is_empty() {
        return Ok(());
    }
    let conn = db.lock_conn()?;
    let blob = encode_f32_vec(vector);
    let now = crate::now_unix_secs();
    conn.execute(
        "INSERT INTO project_embeddings (project_id, model_name, passport_hash, dim, vector_blob, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(project_id, model_name) DO UPDATE SET
             passport_hash = excluded.passport_hash,
             dim = excluded.dim,
             vector_blob = excluded.vector_blob,
             updated_at = excluded.updated_at",
        params![
            project_id,
            model_name,
            passport_hash,
            vector.len() as i64,
            blob,
            now
        ],
    )?;
    Ok(())
}

pub fn load_all_project_embeddings(
    db: &IndexDb,
    model_name: Option<&str>,
) -> Result<HashMap<String, Vec<f32>>, IndexError> {
    let conn = db.lock_conn()?;
    let mut out = HashMap::new();
    if let Some(m) = model_name {
        let mut stmt = conn.prepare(
            "SELECT project_id, vector_blob FROM project_embeddings WHERE model_name = ?1",
        )?;
        let rows = stmt.query_map(params![m], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?))
        })?;
        for row in rows {
            let (pid, blob) = row?;
            out.insert(pid, decode_f32_vec(&blob));
        }
    } else {
        let mut stmt = conn.prepare(
            "SELECT project_id, vector_blob FROM project_embeddings ORDER BY updated_at ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?))
        })?;
        for row in rows {
            let (pid, blob) = row?;
            out.insert(pid, decode_f32_vec(&blob));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_decode_and_cosine_work() {
        let a = vec![1.0_f32, 0.0, -0.5];
        let bytes = encode_f32_vec(&a);
        let decoded = decode_f32_vec(&bytes);
        assert_eq!(a, decoded);
        assert!((cosine_similarity(&a, &decoded) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn chunk_text_splits_with_overlap() {
        let text = "a".repeat(2500);
        let chunks = chunk_text(&text, 1000, 200);
        assert_eq!(chunks.len(), 3);
    }
}
