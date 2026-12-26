use std::collections::{HashMap, HashSet};

use rusqlite::params_from_iter;
use rusqlite::types::Value as SqlValue;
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

/// Extracts lowercase, `ё -> е` normalized alphanumeric word tokens from a raw query.
fn extract_search_tokens(raw: &str) -> Vec<String> {
    let normalized = normalize_yo(raw).to_lowercase();
    let mut seen = HashSet::new();
    let mut tokens = Vec::new();
    for tok in normalized.split(|c: char| !c.is_alphanumeric()) {
        if tok.is_empty() {
            continue;
        }
        if seen.insert(tok.to_string()) {
            tokens.push(tok.to_string());
        }
    }
    tokens
}

/// Builds a safe FTS5 prefix AND query (e.g. `"само"* "лет"*`) from alphanumeric tokens.
fn build_fts5_prefix_query(tokens: &[String]) -> Option<String> {
    if tokens.is_empty() || !tokens.iter().any(|t| t.chars().count() >= 2) {
        return None;
    }
    let parts: Vec<String> = tokens
        .iter()
        .map(|tok| {
            if tok.chars().count() >= 2 {
                format!("\"{tok}\"*")
            } else {
                format!("\"{tok}\"")
            }
        })
        .collect();
    Some(parts.join(" "))
}

/// Builds a safe FTS5 prefix OR query for multi-word fallback.
fn build_fts5_or_query(tokens: &[String]) -> Option<String> {
    if tokens.len() < 2 {
        return None;
    }
    let parts: Vec<String> = tokens
        .iter()
        .map(|tok| {
            if tok.chars().count() >= 2 {
                format!("\"{tok}\"*")
            } else {
                format!("\"{tok}\"")
            }
        })
        .collect();
    Some(parts.join(" OR "))
}

/// Allowed edit distance for a query token length.
fn max_edit_distance(query_len: usize) -> usize {
    match query_len {
        0..=3 => 0,
        4..=6 => 1,
        _ => 2,
    }
}

/// Optimal String Alignment (Damerau-Levenshtein with adjacent transpositions) with early exit.
/// Returns `max_dist + 1` if the distance exceeds `max_dist`.
fn damerau_levenshtein_bounded(a: &[char], b: &[char], max_dist: usize) -> usize {
    let alen = a.len();
    let blen = b.len();
    if alen.abs_diff(blen) > max_dist {
        return max_dist + 1;
    }
    if alen == 0 {
        return blen;
    }
    if blen == 0 {
        return alen;
    }

    let mut prev_prev = vec![0usize; blen + 1];
    let mut prev: Vec<usize> = (0..=blen).collect();
    let mut curr = vec![0usize; blen + 1];

    for i in 1..=alen {
        curr[0] = i;
        let mut row_min = curr[0];
        let ca = a[i - 1];
        for j in 1..=blen {
            let cb = b[j - 1];
            let cost = usize::from(ca != cb);
            let mut val = (prev[j] + 1)
                .min(curr[j - 1] + 1)
                .min(prev[j - 1] + cost);
            if i > 1 && j > 1 && ca == b[j - 2] && a[i - 2] == cb {
                val = val.min(prev_prev[j - 2] + cost);
            }
            curr[j] = val;
            if val < row_min {
                row_min = val;
            }
        }
        if row_min > max_dist {
            return max_dist + 1;
        }
        std::mem::swap(&mut prev_prev, &mut prev);
        std::mem::swap(&mut prev, &mut curr);
    }

    prev[blen].min(max_dist + 1)
}

fn contains_subslice(haystack: &[char], needle: &[char]) -> bool {
    if needle.is_empty() || needle.len() > haystack.len() {
        return false;
    }
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// Fast necessary-condition check before allocating/running Damerau-Levenshtein:
/// counts how many characters from `query` are absent in `target`.
fn missing_char_lower_bound(query: &[char], target: &[char], max_dist: usize) -> bool {
    let mut missing = 0usize;
    for &qc in query {
        if !target.contains(&qc) {
            missing += 1;
            if missing > max_dist {
                return false;
            }
        }
    }
    true
}

/// Scores how well a single normalized query token matches a single normalized target word.
/// Returns `Some(score)` in `(0.0, 1.0]` when matched, or `None` otherwise.
fn fuzzy_match_token(query: &[char], target: &[char]) -> Option<f64> {
    if query.is_empty() || target.is_empty() {
        return None;
    }
    if query == target {
        return Some(1.0);
    }
    if query.len() >= 2 && target.starts_with(query) {
        let ratio = query.len() as f64 / target.len() as f64;
        return Some(0.84 + 0.12 * ratio);
    }
    if query.len() >= 3 && contains_subslice(target, query) {
        let ratio = query.len() as f64 / target.len() as f64;
        return Some(0.72 + 0.10 * ratio);
    }

    let max_dist = max_edit_distance(query.len());
    if max_dist == 0 {
        return None;
    }

    // Whole-word Damerau-Levenshtein
    if query.len().abs_diff(target.len()) <= max_dist
        && missing_char_lower_bound(query, target, max_dist)
    {
        let dist = damerau_levenshtein_bounded(query, target, max_dist);
        if dist <= max_dist {
            return Some((0.76 - 0.16 * dist as f64).max(0.35));
        }
    }

    // Prefix Damerau-Levenshtein (handles Russian endings + typo, e.g. "програмиров" vs "программирование")
    if query.len() >= 4 && target.len() > query.len() {
        let prefix_max_dist = if query.len() >= 8 { 2 } else { 1 };
        let mut best: Option<usize> = None;
        for end in [query.len(), query.len() + 1] {
            if end > target.len() {
                continue;
            }
            let slice = &target[..end];
            if !missing_char_lower_bound(query, slice, prefix_max_dist) {
                continue;
            }
            let dist = damerau_levenshtein_bounded(query, slice, prefix_max_dist);
            if dist <= prefix_max_dist && best.is_none_or(|b| dist < b) {
                best = Some(dist);
            }
        }
        if let Some(dist) = best {
            return Some((0.68 - 0.16 * dist as f64).max(0.30));
        }
    }

    None
}

/// Evaluates how well a normalized text matches all query tokens.
/// Returns `(matched_token_count, avg_score)` where `matched_token_count` is `0..=query_tokens.len()`.
fn score_text_tokens(text_norm_lower: &str, query_tokens: &[Vec<char>]) -> (usize, f64) {
    if query_tokens.is_empty() || text_norm_lower.is_empty() {
        return (0, 0.0);
    }

    let mut best_scores = vec![0.0f64; query_tokens.len()];
    let mut matched_count = 0usize;
    let mut word_chars: Vec<char> = Vec::with_capacity(32);

    for raw_word in text_norm_lower.split(|c: char| !c.is_alphanumeric()) {
        if raw_word.is_empty() {
            continue;
        }
        word_chars.clear();
        word_chars.extend(raw_word.chars());

        for (i, qt) in query_tokens.iter().enumerate() {
            if best_scores[i] >= 1.0 {
                continue;
            }
            if let Some(sc) = fuzzy_match_token(qt, &word_chars) {
                if best_scores[i] == 0.0 {
                    matched_count += 1;
                }
                if sc > best_scores[i] {
                    best_scores[i] = sc;
                }
            }
        }

        // Early exit if every token already has an exact match.
        if matched_count == query_tokens.len() && best_scores.iter().all(|&s| s >= 1.0) {
            break;
        }
    }

    if matched_count == 0 {
        return (0, 0.0);
    }
    let sum: f64 = best_scores.iter().sum();
    (matched_count, sum / query_tokens.len() as f64)
}

/// Builds a compact snippet around the first fuzzy-matched word in `text`, highlighting it with `[...]`.
fn build_fuzzy_snippet(text: &str, query_tokens: &[Vec<char>]) -> String {
    let text_lower = normalize_yo(text).to_lowercase();
    let mut match_range: Option<(usize, usize)> = None;
    let mut best_score = 0.0f64;
    let mut word_chars: Vec<char> = Vec::with_capacity(32);

    let mut byte_idx = 0usize;
    for chunk in text_lower.split_inclusive(|c: char| !c.is_alphanumeric()) {
        let word = chunk.trim_end_matches(|c: char| !c.is_alphanumeric());
        let word_start = byte_idx;
        let word_end = byte_idx + word.len();
        byte_idx += chunk.len();

        if word.is_empty() {
            continue;
        }
        word_chars.clear();
        word_chars.extend(word.chars());

        for qt in query_tokens {
            if let Some(sc) = fuzzy_match_token(qt, &word_chars)
                && sc > best_score
            {
                best_score = sc;
                match_range = Some((word_start, word_end));
                if sc >= 1.0 {
                    break;
                }
            }
        }
        if best_score >= 1.0 {
            break;
        }
    }

    // Use `text_lower` for safe slicing on the same byte offsets as `match_range`;
    // fall back to prefix of `text` if no range found.
    let Some((ms, me)) = match_range else {
        return truncate_chars(text, 140);
    };
    let source = if text.len() == text_lower.len() && text.is_char_boundary(ms) && text.is_char_boundary(me) {
        text
    } else {
        &text_lower
    };

    let char_indices: Vec<(usize, char)> = source.char_indices().collect();
    let total_chars = char_indices.len();
    let m_start_char = char_indices
        .iter()
        .position(|(bi, _)| *bi >= ms)
        .unwrap_or(0);
    let m_end_char = char_indices
        .iter()
        .position(|(bi, _)| *bi >= me)
        .unwrap_or(total_chars);

    let win_start = m_start_char.saturating_sub(45);
    let win_end = (m_end_char + 85).min(total_chars);

    let s_byte = if win_start < total_chars {
        char_indices[win_start].0
    } else {
        0
    };
    let e_byte = if win_end < total_chars {
        char_indices[win_end].0
    } else {
        source.len()
    };

    let prefix = if win_start > 0 { "..." } else { "" };
    let suffix = if win_end < total_chars { "..." } else { "" };
    let before = source[s_byte..ms.max(s_byte).min(e_byte)].replace('\n', " ");
    let matched = source[ms.max(s_byte).min(e_byte)..me.max(s_byte).min(e_byte)].replace('\n', " ");
    let after = source[me.max(s_byte).min(e_byte)..e_byte].replace('\n', " ");
    format!("{prefix}{before}[{matched}]{after}{suffix}")
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let cleaned = s.replace('\n', " ");
    let mut chars = cleaned.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}...")
    } else {
        head
    }
}

pub fn search_archive(db: &IndexDb, q: &SearchQuery) -> Result<Vec<SearchHit>, IndexError> {
    let conn = db.lock_conn()?;
    let limit = q.limit.clamp(1, 500);
    let offset = q.offset;

    let Some(fts_terms) = sanitize_fts5_query(&q.query) else {
        return browse_filtered_chats(&conn, q, limit as i64, offset as i64);
    };

    let needed = (limit + offset).min(1500);
    let tokens = extract_search_tokens(&q.query);
    let query_chars: Vec<Vec<char>> = tokens.iter().map(|t| t.chars().collect()).collect();

    // Tiered result bucket: (tier, SearchHit).
    // Lower tier always ranks higher:
    //   0 = exact FTS5 match
    //   1 = prefix FTS5 match (AND)
    //   2 = fuzzy metadata match (all query tokens matched)
    //   3 = fuzzy message match (all query tokens matched)
    //   4 = partial multi-word match (FTS5 OR or fuzzy partial)
    let mut results: Vec<(u8, SearchHit)> = Vec::new();
    let mut seen_exact_pairs: HashSet<(String, Option<String>)> = HashSet::new();
    let mut seen_chats: HashSet<String> = HashSet::new();

    // Tier 0: Exact FTS5 query (fast path)
    let tier0 = run_fts_query(&conn, q, &fts_terms, needed as i64, 0)?;
    for hit in tier0 {
        seen_chats.insert(hit.chat_id.clone());
        seen_exact_pairs.insert((hit.chat_id.clone(), hit.node_id.clone()));
        results.push((0, hit));
    }

    // Tier 1: Prefix FTS5 AND query (finds morphological endings, e.g. "програм" -> "программирование")
    if results.len() < needed
        && let Some(prefix_fts) = build_fts5_prefix_query(&tokens)
        && prefix_fts != fts_terms
    {
        let tier1 = run_fts_query(&conn, q, &prefix_fts, (needed * 2) as i64, 0)?;
        for hit in tier1 {
            if seen_exact_pairs.contains(&(hit.chat_id.clone(), hit.node_id.clone())) {
                continue;
            }
            if seen_chats.contains(&hit.chat_id) && results.iter().any(|(t, h)| *t == 0 && h.chat_id == hit.chat_id) {
                continue;
            }
            seen_chats.insert(hit.chat_id.clone());
            seen_exact_pairs.insert((hit.chat_id.clone(), hit.node_id.clone()));
            results.push((1, hit));
        }
    }

    // Tier 2: Fuzzy match on chat metadata (title, custom_title, notes, tags)
    let mut partial_hits: Vec<(u8, SearchHit)> = Vec::new();
    if results.len() < needed && !query_chars.is_empty() {
        let meta_hits = fuzzy_search_metadata(&conn, q, &query_chars, &seen_chats, needed)?;
        for (all_matched, hit) in meta_hits {
            if all_matched {
                seen_chats.insert(hit.chat_id.clone());
                results.push((2, hit));
            } else {
                partial_hits.push((4, hit));
            }
        }
    }

    // Tier 3: Fuzzy match on message body (+ optional thinking)
    if results.len() < needed && !query_chars.is_empty() && tokens.iter().any(|t| t.chars().count() >= 3) {
        let msg_hits = fuzzy_search_messages(&conn, q, &query_chars, &seen_chats, needed)?;
        for (all_matched, hit) in msg_hits {
            if all_matched {
                seen_chats.insert(hit.chat_id.clone());
                results.push((3, hit));
            } else {
                partial_hits.push((4, hit));
            }
        }
    }

    // Tier 4: Partial multi-word fallback (FTS5 OR + partial fuzzy hits)
    if results.len() < needed && tokens.len() >= 2 {
        if let Some(or_fts) = build_fts5_or_query(&tokens) {
            let or_hits = run_fts_query(&conn, q, &or_fts, (needed * 2) as i64, 0)?;
            for hit in or_hits {
                if seen_chats.contains(&hit.chat_id) {
                    continue;
                }
                seen_chats.insert(hit.chat_id.clone());
                results.push((4, hit));
            }
        }
        partial_hits.sort_by(|a, b| {
            b.1.score
                .total_cmp(&a.1.score)
                .then_with(|| b.1.updated_at.cmp(&a.1.updated_at))
        });
        for (tier, hit) in partial_hits {
            if seen_chats.contains(&hit.chat_id) {
                continue;
            }
            seen_chats.insert(hit.chat_id.clone());
            results.push((tier, hit));
            if results.len() >= needed {
                break;
            }
        }
    }

    results.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| b.1.score.total_cmp(&a.1.score))
            .then_with(|| b.1.updated_at.cmp(&a.1.updated_at))
    });

    Ok(results
        .into_iter()
        .skip(offset)
        .take(limit)
        .map(|(_, hit)| hit)
        .collect())
}

fn run_fts_query(
    conn: &rusqlite::Connection,
    q: &SearchQuery,
    fts_terms: &str,
    limit: i64,
    offset: i64,
) -> Result<Vec<SearchHit>, IndexError> {
    let msg_match = if q.include_thinking {
        fts_terms.to_string()
    } else {
        format!("content_md_norm : ({fts_terms})")
    };

    let mut params: Vec<SqlValue> = Vec::new();
    let mut filter_sql = String::new();
    append_chat_filters(q, 2, &mut filter_sql, &mut params);

    let mut all_params = Vec::with_capacity(params.len() + 4);
    all_params.push(SqlValue::Text(msg_match));
    all_params.push(SqlValue::Text(fts_terms.to_string()));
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

fn fuzzy_search_metadata(
    conn: &rusqlite::Connection,
    q: &SearchQuery,
    query_tokens: &[Vec<char>],
    seen_chats: &HashSet<String>,
    needed: usize,
) -> Result<Vec<(bool, SearchHit)>, IndexError> {
    let mut params: Vec<SqlValue> = Vec::new();
    let mut filter_sql = String::new();
    append_chat_filters(q, 0, &mut filter_sql, &mut params);

    // Load tags per chat in one quick pass.
    let mut tags_by_chat: HashMap<String, Vec<String>> = HashMap::new();
    {
        let mut tstmt = conn.prepare("SELECT chat_id, tag FROM chat_tags")?;
        let trows = tstmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        for r in trows {
            let (cid, tag) = r?;
            tags_by_chat.entry(cid).or_default().push(tag);
        }
    }

    let sql = format!(
        "SELECT c.chat_id, c.title, c.custom_title, c.provider, c.account_id, c.account_label, c.updated_at, c.notes_md
         FROM chats c
         WHERE 1=1{filter_sql}
         ORDER BY c.updated_at DESC"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(params), |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, Option<String>>(4)?,
            row.get::<_, Option<String>>(5)?,
            row.get::<_, String>(6)?,
            row.get::<_, String>(7)?,
        ))
    })?;

    let mut out: Vec<(bool, SearchHit)> = Vec::new();
    let token_count = query_tokens.len();

    for row in rows {
        let (chat_id, title, custom_title, provider, account_id, account_label, updated_at, notes_md) = row?;
        if seen_chats.contains(&chat_id) {
            continue;
        }
        let tags_joined = tags_by_chat
            .get(&chat_id)
            .map(|t| t.join(" "))
            .unwrap_or_default();
        let display_title = custom_title.as_deref().unwrap_or(&title);
        let combined = format!(
            "{} {} {} {}",
            normalize_yo(display_title).to_lowercase(),
            normalize_yo(&title).to_lowercase(),
            normalize_yo(&notes_md).to_lowercase(),
            normalize_yo(&tags_joined).to_lowercase()
        );

        let (matched, avg_score) = score_text_tokens(&combined, query_tokens);
        if matched == 0 {
            continue;
        }
        let all_matched = matched == token_count;
        // Require at least half the tokens for partial multi-word matches, or meaningful score.
        if !all_matched && (token_count < 2 || avg_score < 0.25) {
            continue;
        }

        let title_norm = normalize_yo(display_title).to_lowercase();
        let (title_matched, title_score) = score_text_tokens(&title_norm, query_tokens);
        let snippet_source = if title_matched > 0 {
            display_title
        } else if !notes_md.is_empty() {
            &notes_md
        } else if !tags_joined.is_empty() {
            &tags_joined
        } else {
            display_title
        };
        let snippet = build_fuzzy_snippet(snippet_source, query_tokens);
        let score = if title_matched > 0 {
            (avg_score + title_score * 0.25) * 1.2
        } else {
            avg_score
        };

        out.push((
            all_matched,
            SearchHit {
                chat_id,
                title,
                custom_title,
                provider,
                account_id,
                account_label,
                updated_at,
                node_id: None,
                snippet,
                score,
            },
        ));
    }

    out.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.score.total_cmp(&a.1.score))
            .then_with(|| b.1.updated_at.cmp(&a.1.updated_at))
    });
    out.truncate(needed * 2);
    Ok(out)
}

const MAX_FUZZY_MESSAGE_SCAN: i64 = 15_000;

fn fuzzy_search_messages(
    conn: &rusqlite::Connection,
    q: &SearchQuery,
    query_tokens: &[Vec<char>],
    seen_chats: &HashSet<String>,
    needed: usize,
) -> Result<Vec<(bool, SearchHit)>, IndexError> {
    let mut params: Vec<SqlValue> = Vec::new();
    let mut filter_sql = String::new();
    append_chat_filters(q, 0, &mut filter_sql, &mut params);

    let active_clause = if q.only_active_branch {
        " AND m.is_active_branch = 1"
    } else {
        ""
    };
    let think_col = if q.include_thinking {
        "m.thinking_norm"
    } else {
        "''"
    };

    let limit_idx = params.len() + 1;
    params.push(SqlValue::Integer(MAX_FUZZY_MESSAGE_SCAN));

    let sql = format!(
        "SELECT c.chat_id, c.title, c.custom_title, c.provider, c.account_id, c.account_label, c.updated_at,
                m.node_id, m.content_md_norm, {think_col}
         FROM messages m
         JOIN chats c ON c.chat_id = m.chat_id
         WHERE 1=1{active_clause}{filter_sql}
         ORDER BY c.updated_at DESC
         LIMIT ?{limit_idx}"
    );

    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(params), |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, Option<String>>(4)?,
            row.get::<_, Option<String>>(5)?,
            row.get::<_, String>(6)?,
            row.get::<_, String>(7)?,
            row.get::<_, String>(8)?,
            row.get::<_, String>(9)?,
        ))
    })?;

    let token_count = query_tokens.len();
    let mut best_by_chat: HashMap<String, (bool, SearchHit)> = HashMap::new();

    for row in rows {
        let (chat_id, title, custom_title, provider, account_id, account_label, updated_at, node_id, content, thinking) = row?;
        if seen_chats.contains(&chat_id) {
            continue;
        }
        // Skip checking lower-scoring rows if this chat already has a strong full match.
        if let Some((true, existing)) = best_by_chat.get(&chat_id)
            && existing.score >= 0.92
        {
            continue;
        }

        let content_lower = content.to_lowercase();
        let (c_matched, c_score) = score_text_tokens(&content_lower, query_tokens);
        let (matched, score, snippet_text) = if q.include_thinking && !thinking.is_empty() && c_matched < token_count {
            let thinking_lower = thinking.to_lowercase();
            let (t_matched, t_score) = score_text_tokens(&thinking_lower, query_tokens);
            if t_matched > c_matched || (t_matched == c_matched && t_score > c_score) {
                (t_matched, t_score, thinking.as_str())
            } else {
                (c_matched, c_score, content.as_str())
            }
        } else {
            (c_matched, c_score, content.as_str())
        };

        if matched == 0 {
            continue;
        }
        let all_matched = matched == token_count;
        if !all_matched && (token_count < 2 || score < 0.25) {
            continue;
        }

        // Slightly stricter threshold for fuzzy body matches to avoid noise.
        if score < 0.45 && all_matched {
            continue;
        }

        let should_replace = match best_by_chat.get(&chat_id) {
            None => true,
            Some((prev_all, prev_hit)) => {
                (all_matched && !*prev_all) || (all_matched == *prev_all && score > prev_hit.score)
            }
        };

        if should_replace {
            let snippet = build_fuzzy_snippet(snippet_text, query_tokens);
            best_by_chat.insert(
                chat_id.clone(),
                (
                    all_matched,
                    SearchHit {
                        chat_id,
                        title,
                        custom_title,
                        provider,
                        account_id,
                        account_label,
                        updated_at,
                        node_id: Some(node_id),
                        snippet,
                        score,
                    },
                ),
            );
        }
    }

    let mut out: Vec<(bool, SearchHit)> = best_by_chat.into_values().collect();
    out.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.score.total_cmp(&a.1.score))
            .then_with(|| b.1.updated_at.cmp(&a.1.updated_at))
    });
    out.truncate(needed * 2);
    Ok(out)
}

fn browse_filtered_chats(
    conn: &rusqlite::Connection,
    q: &SearchQuery,
    limit: i64,
    offset: i64,
) -> Result<Vec<SearchHit>, IndexError> {
    let mut params: Vec<SqlValue> = Vec::new();
    let mut filter_sql = String::new();
    append_chat_filters(q, 0, &mut filter_sql, &mut params);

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

fn append_chat_filters(
    q: &SearchQuery,
    base: usize,
    filter_sql: &mut String,
    params: &mut Vec<SqlValue>,
) {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn ch(s: &str) -> Vec<char> {
        normalize_yo(s).to_lowercase().chars().collect()
    }

    #[test]
    fn damerau_levenshtein_handles_edits_and_transpositions() {
        assert_eq!(damerau_levenshtein_bounded(&ch("самолет"), &ch("самолет"), 2), 0);
        assert_eq!(damerau_levenshtein_bounded(&ch("самолет"), &ch("самалет"), 2), 1);
        assert_eq!(damerau_levenshtein_bounded(&ch("самолет"), &ch("саомлет"), 2), 1);
        assert_eq!(damerau_levenshtein_bounded(&ch("самолет"), &ch("самолт"), 2), 1);
        assert_eq!(damerau_levenshtein_bounded(&ch("самолет"), &ch("саамолет"), 2), 1);
        assert_eq!(damerau_levenshtein_bounded(&ch("react"), &ch("raect"), 1), 1);
        assert!(damerau_levenshtein_bounded(&ch("самолет"), &ch("паровоз"), 2) > 2);
    }

    #[test]
    fn fuzzy_match_token_scores_exact_above_prefix_above_typo() {
        let exact = fuzzy_match_token(&ch("самолет"), &ch("самолет")).unwrap();
        let prefix = fuzzy_match_token(&ch("самол"), &ch("самолет")).unwrap();
        let typo = fuzzy_match_token(&ch("самалет"), &ch("самолет")).unwrap();
        let morph_typo = fuzzy_match_token(&ch("програмиров"), &ch("программирование")).unwrap();
        assert!(exact > prefix);
        assert!(prefix > typo);
        assert!(morph_typo > 0.3);
        assert!(fuzzy_match_token(&ch("паровоз"), &ch("дирижабль")).is_none());
        assert!(fuzzy_match_token(&ch("кот"), &ch("кит")).is_none());
    }
}
