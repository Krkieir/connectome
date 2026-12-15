use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;

use connectome_core::{ArchiveStore, ChatAnnotation};
use rayon::prelude::*;
use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::sync::is_ignored_sync_file;
use crate::{IndexDb, IndexError, normalize_yo};

#[derive(Debug, Clone)]
pub struct GraphConfig {
    pub min_similarity: f64,
    pub top_k: usize,
}

impl Default for GraphConfig {
    fn default() -> Self {
        Self {
            min_similarity: 0.15,
            top_k: 5,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum EdgeType {
    Semantic,
    Manual,
    Tag,
}

impl EdgeType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Semantic => "semantic",
            Self::Manual => "manual",
            Self::Tag => "tag",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GraphNode {
    pub chat_id: String,
    pub title: String,
    pub custom_title: Option<String>,
    pub provider: String,
    #[serde(default)]
    pub account_id: Option<String>,
    #[serde(default)]
    pub account_label: Option<String>,
    pub updated_at: String,
    pub message_count: i64,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GraphEdge {
    pub source_chat_id: String,
    pub target_chat_id: String,
    pub edge_type: EdgeType,
    pub weight: f64,
    pub label: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GraphData {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RelatedChat {
    pub chat_id: String,
    pub title: String,
    pub custom_title: Option<String>,
    pub provider: String,
    pub edge_type: EdgeType,
    pub weight: f64,
    pub label: Option<String>,
}

/// Recomputes `graph_edges` from semantic TF-IDF similarity (`rayon`), shared tags,
/// and `manual_links` in `<ARCHIVE_DIR>/annotations/`.
pub fn rebuild_graph_edges(
    db: &IndexDb,
    store: &ArchiveStore,
    config: &GraphConfig,
) -> Result<usize, IndexError> {
    let (chat_texts, tag_pairs, active_ids) = {
        let conn = db.lock_conn()?;
        let mut active_ids = HashSet::new();
        let mut chat_texts: Vec<(String, String)> = Vec::new();

        {
            let mut stmt = conn.prepare(
                "SELECT c.chat_id,
                        c.title_norm || ' ' || c.custom_title_norm || ' ' || c.notes_md_norm || ' ' ||
                        COALESCE((SELECT group_concat(m.content_md_norm, ' ') FROM messages m WHERE m.chat_id = c.chat_id), '')
                 FROM chats c",
            )?;
            let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            for row in rows {
                let (id, txt) = row?;
                active_ids.insert(id.clone());
                chat_texts.push((id, txt));
            }
        }

        let mut tag_map: HashMap<String, Vec<String>> = HashMap::new();
        {
            let mut stmt = conn.prepare("SELECT chat_id, tag FROM chat_tags")?;
            let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            for row in rows {
                let (chat_id, tag) = row?;
                tag_map.entry(tag).or_default().push(chat_id);
            }
        }

        (chat_texts, tag_map, active_ids)
    };

    let semantic_edges = compute_semantic_edges(&chat_texts, config);
    let tag_edges = compute_tag_edges(&tag_pairs);
    let manual_edges = load_manual_edges(store, &active_ids)?;

    let total_count = semantic_edges.len() + tag_edges.len() + manual_edges.len();

    let mut conn = db.lock_conn()?;
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM graph_edges", [])?;

    {
        let mut stmt = tx.prepare_cached(
            "INSERT OR REPLACE INTO graph_edges (source_chat_id, target_chat_id, edge_type, weight, label)
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )?;
        for edge in semantic_edges
            .into_iter()
            .chain(tag_edges)
            .chain(manual_edges)
        {
            stmt.execute(params![
                edge.source_chat_id,
                edge.target_chat_id,
                edge.edge_type.as_str(),
                edge.weight,
                edge.label,
            ])?;
        }
    }

    tx.commit()?;
    Ok(total_count)
}

pub fn get_graph(db: &IndexDb, min_weight: Option<f64>) -> Result<GraphData, IndexError> {
    let conn = db.lock_conn()?;

    let mut tags_by_chat: HashMap<String, Vec<String>> = HashMap::new();
    {
        let mut stmt = conn.prepare("SELECT chat_id, tag FROM chat_tags ORDER BY tag")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        for row in rows {
            let (cid, tag) = row?;
            tags_by_chat.entry(cid).or_default().push(tag);
        }
    }

    let mut nodes = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT chat_id, title, custom_title, provider, account_id, account_label, updated_at, message_count
             FROM chats ORDER BY updated_at DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            let chat_id: String = r.get(0)?;
            Ok(GraphNode {
                tags: tags_by_chat.remove(&chat_id).unwrap_or_default(),
                chat_id,
                title: r.get(1)?,
                custom_title: r.get(2)?,
                provider: r.get(3)?,
                account_id: r.get(4)?,
                account_label: r.get(5)?,
                updated_at: r.get(6)?,
                message_count: r.get(7)?,
            })
        })?;
        for row in rows {
            nodes.push(row?);
        }
    }

    let threshold = min_weight.unwrap_or(0.0);
    let mut edges = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT source_chat_id, target_chat_id, edge_type, weight, label
             FROM graph_edges
             WHERE weight >= ?1
             ORDER BY weight DESC",
        )?;
        let rows = stmt.query_map([threshold], |r| {
            let et: String = r.get(2)?;
            Ok(GraphEdge {
                source_chat_id: r.get(0)?,
                target_chat_id: r.get(1)?,
                edge_type: parse_edge_type(&et),
                weight: r.get(3)?,
                label: r.get(4)?,
            })
        })?;
        for row in rows {
            edges.push(row?);
        }
    }

    Ok(GraphData { nodes, edges })
}

pub fn get_related_chats(
    db: &IndexDb,
    chat_id: &str,
    limit: usize,
) -> Result<Vec<RelatedChat>, IndexError> {
    let conn = db.lock_conn()?;
    let limit = limit.clamp(1, 200) as i64;
    let mut stmt = conn.prepare(
        "SELECT c.chat_id, c.title, c.custom_title, c.provider, g.edge_type, g.weight, g.label
         FROM graph_edges g
         JOIN chats c ON c.chat_id = CASE
             WHEN g.source_chat_id = ?1 THEN g.target_chat_id
             ELSE g.source_chat_id
         END
         WHERE g.source_chat_id = ?1 OR g.target_chat_id = ?1
         ORDER BY g.weight DESC
         LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![chat_id, limit], |r| {
        let et: String = r.get(4)?;
        Ok(RelatedChat {
            chat_id: r.get(0)?,
            title: r.get(1)?,
            custom_title: r.get(2)?,
            provider: r.get(3)?,
            edge_type: parse_edge_type(&et),
            weight: r.get(5)?,
            label: r.get(6)?,
        })
    })?;

    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

fn parse_edge_type(s: &str) -> EdgeType {
    match s {
        "manual" => EdgeType::Manual,
        "tag" => EdgeType::Tag,
        _ => EdgeType::Semantic,
    }
}

fn compute_semantic_edges(chat_texts: &[(String, String)], config: &GraphConfig) -> Vec<GraphEdge> {
    let n = chat_texts.len();
    if n < 2 || config.top_k == 0 {
        return Vec::new();
    }

    let tokenized: Vec<HashMap<String, usize>> = chat_texts
        .par_iter()
        .map(|(_, text)| tokenize_counts(text))
        .collect();

    let mut df: HashMap<String, usize> = HashMap::new();
    for counts in &tokenized {
        for term in counts.keys() {
            *df.entry(term.clone()).or_insert(0) += 1;
        }
    }

    let n_f = n as f64;
    let tfidf_vecs: Vec<HashMap<String, f64>> = tokenized
        .par_iter()
        .map(|counts| {
            let total: usize = counts.values().sum();
            if total == 0 {
                return HashMap::new();
            }
            let total_f = total as f64;
            let mut vec = HashMap::with_capacity(counts.len());
            let mut norm_sq = 0.0;
            for (term, &cnt) in counts {
                let tf = (cnt as f64) / total_f;
                let doc_freq = df.get(term).copied().unwrap_or(1) as f64;
                let idf = ((n_f + 1.0) / (doc_freq + 1.0)).ln() + 1.0;
                let w = tf * idf;
                norm_sq += w * w;
                vec.insert(term.clone(), w);
            }
            let norm = norm_sq.sqrt();
            if norm > 0.0 {
                for w in vec.values_mut() {
                    *w /= norm;
                }
            }
            vec
        })
        .collect();

    // Compute top_k neighbors per node in parallel, then deduplicate into canonical (a < b)
    let per_node_neighbors: Vec<Vec<(usize, f64)>> = (0..n)
        .into_par_iter()
        .map(|i| {
            let vi = &tfidf_vecs[i];
            if vi.is_empty() {
                return Vec::new();
            }
            let mut sims = Vec::new();
            for (j, vj) in tfidf_vecs.iter().enumerate() {
                if i == j || vj.is_empty() {
                    continue;
                }
                let sim = cosine_sparse(vi, vj);
                if sim >= config.min_similarity {
                    sims.push((j, sim));
                }
            }
            sims.sort_by(|a, b| b.1.total_cmp(&a.1));
            sims.truncate(config.top_k);
            sims
        })
        .collect();

    let mut edge_map: HashMap<(String, String), f64> = HashMap::new();
    for (i, neighbors) in per_node_neighbors.into_iter().enumerate() {
        for (j, sim) in neighbors {
            let id_a = &chat_texts[i].0;
            let id_b = &chat_texts[j].0;
            let key = if id_a < id_b {
                (id_a.clone(), id_b.clone())
            } else if id_b < id_a {
                (id_b.clone(), id_a.clone())
            } else {
                continue;
            };
            edge_map
                .entry(key)
                .and_modify(|w| {
                    if sim > *w {
                        *w = sim;
                    }
                })
                .or_insert(sim);
        }
    }

    edge_map
        .into_iter()
        .map(|((source_chat_id, target_chat_id), weight)| GraphEdge {
            source_chat_id,
            target_chat_id,
            edge_type: EdgeType::Semantic,
            weight,
            label: None,
        })
        .collect()
}

fn cosine_sparse(a: &HashMap<String, f64>, b: &HashMap<String, f64>) -> f64 {
    let (small, large) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    let mut dot = 0.0;
    for (k, v) in small {
        if let Some(other) = large.get(k) {
            dot += v * other;
        }
    }
    dot
}

fn compute_tag_edges(tag_map: &HashMap<String, Vec<String>>) -> Vec<GraphEdge> {
    let mut pair_tags: HashMap<(String, String), BTreeSet<String>> = HashMap::new();
    for (tag, chat_ids) in tag_map {
        for i in 0..chat_ids.len() {
            for j in (i + 1)..chat_ids.len() {
                let a = &chat_ids[i];
                let b = &chat_ids[j];
                let key = if a < b {
                    (a.clone(), b.clone())
                } else if b < a {
                    (b.clone(), a.clone())
                } else {
                    continue;
                };
                pair_tags.entry(key).or_default().insert(tag.clone());
            }
        }
    }

    pair_tags
        .into_iter()
        .map(|((source_chat_id, target_chat_id), tags)| {
            let weight = tags.len() as f64;
            let label = tags.into_iter().collect::<Vec<_>>().join(", ");
            GraphEdge {
                source_chat_id,
                target_chat_id,
                edge_type: EdgeType::Tag,
                weight,
                label: Some(label),
            }
        })
        .collect()
}

fn load_manual_edges(
    store: &ArchiveStore,
    active_ids: &HashSet<String>,
) -> Result<Vec<GraphEdge>, IndexError> {
    let anns_dir = store.root().join("annotations");
    if !anns_dir.exists() {
        return Ok(Vec::new());
    }

    let mut edges = Vec::new();
    for entry in fs::read_dir(&anns_dir)? {
        let entry = entry?;
        let path = entry.path();
        if !path.is_file() || is_ignored_sync_file(&path) {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        let Ok(ann) = serde_json::from_slice::<ChatAnnotation>(&bytes) else {
            continue;
        };
        if !active_ids.contains(&ann.chat_id) {
            continue;
        }
        for link in ann.manual_links {
            // Skip dangling manual links whose target_chat_id is not yet in `chats`
            if link.target_chat_id != ann.chat_id && active_ids.contains(&link.target_chat_id) {
                edges.push(GraphEdge {
                    source_chat_id: ann.chat_id.clone(),
                    target_chat_id: link.target_chat_id,
                    edge_type: EdgeType::Manual,
                    weight: 1.0,
                    label: link.label,
                });
            }
        }
    }
    Ok(edges)
}

fn tokenize_counts(text: &str) -> HashMap<String, usize> {
    let norm = normalize_yo(text).to_lowercase();
    let mut counts = HashMap::new();
    for tok in norm.split(|c: char| !c.is_alphanumeric()) {
        if tok.chars().count() < 2 || is_stop_word(tok) {
            continue;
        }
        *counts.entry(tok.to_string()).or_insert(0) += 1;
    }
    counts
}

fn is_stop_word(tok: &str) -> bool {
    matches!(
        tok,
        // English stop words
        "the" | "and" | "for" | "that" | "this" | "with" | "from" | "are" | "was" | "were"
            | "have" | "has" | "had" | "not" | "but" | "you" | "your" | "can" | "will" | "just"
            | "about" | "into" | "than" | "then" | "what" | "when" | "where" | "which" | "how"
            | "all" | "any" | "use" | "using" | "used"
            // Russian stop words (normalized ё -> е)
            | "и" | "в" | "во" | "не" | "что" | "он" | "на" | "я" | "с" | "со" | "как" | "а"
            | "то" | "все" | "она" | "так" | "его" | "но" | "да" | "ты" | "к" | "у" | "же" | "вы"
            | "за" | "бы" | "по" | "только" | "ее" | "мне" | "было" | "вот" | "от" | "меня"
            | "еще" | "нет" | "о" | "из" | "ему" | "теперь" | "когда" | "даже" | "ну" | "ли"
            | "если" | "уже" | "или" | "ни" | "быть" | "был" | "него" | "до" | "вас" | "для"
            | "это" | "при" | "про" | "без" | "под" | "над" | "где" | "чем"
    )
}
