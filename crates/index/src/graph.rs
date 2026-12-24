use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;

use connectome_core::{ArchiveStore, ChatAnnotation};
use rayon::prelude::*;
use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::embeddings::{cosine_similarity, load_all_chat_passport_embeddings};
use crate::projects::{ProjectKind, ProjectStatus, list_projects, parse_rfc3339_unix_secs};
use crate::sync::is_ignored_sync_file;
use crate::{IndexDb, IndexError, normalize_yo};

#[derive(Debug, Clone)]
pub struct GraphConfig {
    pub min_similarity: f64,
    pub top_k: usize,
    pub temporal_tau_days: f64,
}

impl Default for GraphConfig {
    fn default() -> Self {
        Self {
            min_similarity: 0.14,
            top_k: 5,
            temporal_tau_days: 3.0,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EdgeType {
    Semantic,
    Manual,
    Tag,
    SameProject,
    SharedFacet,
    SharedEntity,
    SharedTopic,
    Continuation,
}

impl EdgeType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Semantic => "semantic",
            Self::Manual => "manual",
            Self::Tag => "tag",
            Self::SameProject => "same_project",
            Self::SharedFacet => "shared_facet",
            Self::SharedEntity => "shared_entity",
            Self::SharedTopic => "shared_topic",
            Self::Continuation => "continuation",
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
    #[serde(default)]
    pub project_ids: Vec<String>,
    #[serde(default)]
    pub cluster_id: Option<usize>,
    #[serde(default)]
    pub cluster_label: Option<String>,
    #[serde(default)]
    pub is_bridge: bool,
    #[serde(default)]
    pub facets_count: usize,
    #[serde(default)]
    pub emotional_tone: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GraphClusterSummary {
    pub id: usize,
    pub label: String,
    pub size: usize,
    pub bridge_count: usize,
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
pub struct ProjectNode {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub kind: ProjectKind,
    pub summary: String,
    pub status: ProjectStatus,
    pub anchors: Vec<String>,
    pub domains: Vec<String>,
    pub chat_count: i64,
    pub first_activity_at: Option<i64>,
    pub last_activity_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProjectEdge {
    pub source_project_id: String,
    pub target_project_id: String,
    pub weight: f64,
    pub shared_anchors: Vec<String>,
    pub shared_domains: Vec<String>,
    #[serde(default)]
    pub shared_chat_count: usize,
    pub label: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GraphData {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    #[serde(default)]
    pub projects: Vec<ProjectNode>,
    #[serde(default)]
    pub project_edges: Vec<ProjectEdge>,
    #[serde(default)]
    pub clusters: Vec<GraphClusterSummary>,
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

struct PassportRow {
    intent: String,
    project_hint: Option<String>,
    artifacts: Vec<String>,
    domains: Vec<String>,
    continuations: Vec<String>,
}

type EdgeCandidate = (usize, EdgeType, f64, Option<String>);
type EdgeKey = (String, String, &'static str);
type EdgeValue = (EdgeType, f64, Option<String>);

struct ChatGraphInput {
    chat_id: String,
    header_text: String,
    user_text: String,
    assistant_text: String,
    updated_ts: Option<i64>,
    artifacts: HashSet<String>,
    domains: HashSet<String>,
    continuations: HashSet<String>,
    primary_project_ids: HashSet<String>,
    facet_project_ids: HashSet<String>,
    passport_vec: Option<Vec<f32>>,
}

/// Recomputes `graph_edges` from multi-factor scoring (entity IDF, passport embeddings / TF-IDF,
/// explicit continuations, temporal burst with bridge guard, shared projects, minimal-weight domains),
/// shared tags, and `manual_links` in `<ARCHIVE_DIR>/annotations/`.
pub fn rebuild_graph_edges(
    db: &IndexDb,
    store: &ArchiveStore,
    config: &GraphConfig,
) -> Result<usize, IndexError> {
    let passport_embs = load_all_chat_passport_embeddings(db, None)?;

    let (inputs, project_names, tag_pairs, active_ids) = {
        let conn = db.lock_conn()?;
        let mut active_ids = HashSet::new();

        let mut project_names: HashMap<String, String> = HashMap::new();
        {
            let mut stmt = conn.prepare("SELECT id, name FROM projects")?;
            let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            for row in rows {
                let (pid, name) = row?;
                project_names.insert(pid, name);
            }
        }

        let mut primary_projects_map: HashMap<String, HashSet<String>> = HashMap::new();
        let mut facet_projects_map: HashMap<String, HashSet<String>> = HashMap::new();
        {
            let mut stmt = conn.prepare("SELECT chat_id, project_id, role FROM chat_projects")?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?;
            for row in rows {
                let (cid, pid, role) = row?;
                if role == "facet" {
                    facet_projects_map.entry(cid).or_default().insert(pid);
                } else {
                    primary_projects_map.entry(cid).or_default().insert(pid);
                }
            }
        }

        let mut passports_map: HashMap<String, PassportRow> = HashMap::new();
        {
            let mut stmt = conn.prepare(
                "SELECT chat_id, intent, project_hint, artifacts_json, domains_json, continuations_json
                 FROM chat_passports",
            )?;
            let rows = stmt.query_map([], |r| {
                let aj: String = r.get(3)?;
                let dj: String = r.get(4)?;
                let cj: String = r.get(5)?;
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    serde_json::from_str::<Vec<String>>(&aj).unwrap_or_default(),
                    serde_json::from_str::<Vec<String>>(&dj).unwrap_or_default(),
                    serde_json::from_str::<Vec<String>>(&cj).unwrap_or_default(),
                ))
            })?;
            for row in rows {
                let (cid, intent, hint, arts, doms, conts) = row?;
                passports_map.insert(
                    cid,
                    PassportRow {
                        intent,
                        project_hint: hint,
                        artifacts: arts,
                        domains: doms,
                        continuations: conts,
                    },
                );
            }
        }

        let mut inputs = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT c.chat_id,
                        c.updated_at,
                        c.title_norm || ' ' || c.custom_title_norm || ' ' || c.notes_md_norm,
                        COALESCE((SELECT group_concat(m.content_md_norm, ' ') FROM messages m WHERE m.chat_id = c.chat_id AND m.role = 'user'), ''),
                        COALESCE((SELECT group_concat(m.content_md_norm, ' ') FROM messages m WHERE m.chat_id = c.chat_id AND m.role != 'user'), '')
                 FROM chats c",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })?;
            for row in rows {
                let (id, updated_at, header_txt, user_txt, assistant_txt) = row?;
                active_ids.insert(id.clone());
                let updated_ts = parse_rfc3339_unix_secs(&updated_at);
                let (header_text, user_text, assistant_text, artifacts, domains, continuations) =
                    if let Some(PassportRow {
                        intent,
                        project_hint: hint,
                        artifacts: arts,
                        domains: doms,
                        continuations: conts,
                    }) = passports_map.remove(&id)
                    {
                        let compact = format!(
                            "{} {} {}",
                            intent,
                            hint.as_deref().unwrap_or(""),
                            arts.join(" ")
                        );
                        (
                            compact,
                            String::new(),
                            String::new(),
                            arts.into_iter().map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()).collect(),
                            doms.into_iter().map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()).collect(),
                            conts.into_iter().map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()).collect(),
                        )
                    } else {
                        (
                            header_txt,
                            user_txt,
                            assistant_txt,
                            HashSet::new(),
                            HashSet::new(),
                            HashSet::new(),
                        )
                    };
                let primary_project_ids = primary_projects_map.remove(&id).unwrap_or_default();
                let facet_project_ids = facet_projects_map.remove(&id).unwrap_or_default();
                let passport_vec = passport_embs.get(&id).cloned();
                inputs.push(ChatGraphInput {
                    chat_id: id,
                    header_text,
                    user_text,
                    assistant_text,
                    updated_ts,
                    artifacts,
                    domains,
                    continuations,
                    primary_project_ids,
                    facet_project_ids,
                    passport_vec,
                });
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

        (inputs, project_names, tag_map, active_ids)
    };

    let multifactor_edges = compute_multifactor_edges(&inputs, &project_names, config);
    let tag_edges = compute_tag_edges(&tag_pairs);
    let manual_edges = load_manual_edges(store, &active_ids)?;

    let total_count = multifactor_edges.len() + tag_edges.len() + manual_edges.len();

    let mut conn = db.lock_conn()?;
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM graph_edges", [])?;

    {
        let mut stmt = tx.prepare_cached(
            "INSERT OR REPLACE INTO graph_edges (source_chat_id, target_chat_id, edge_type, weight, label)
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )?;
        for edge in multifactor_edges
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
    let project_summaries = list_projects(db)?;
    let projects: Vec<ProjectNode> = project_summaries
        .iter()
        .map(|p| ProjectNode {
            id: p.id.clone(),
            name: p.name.clone(),
            kind: p.kind,
            summary: p.summary.clone(),
            status: p.status,
            anchors: p.anchors.clone(),
            domains: p.domains.clone(),
            chat_count: p.chat_count,
            first_activity_at: p.first_activity_at,
            last_activity_at: p.last_activity_at,
        })
        .collect();

    let conn = db.lock_conn()?;

    let mut chats_by_project: HashMap<String, HashSet<String>> = HashMap::new();
    let mut projects_by_chat: HashMap<String, Vec<String>> = HashMap::new();
    {
        let mut stmt = conn.prepare(
            "SELECT chat_id, project_id FROM chat_projects
             ORDER BY CASE WHEN role = 'primary' THEN 0 ELSE 1 END, is_manual DESC, confidence DESC",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        for row in rows {
            let (cid, pid) = row?;
            chats_by_project
                .entry(pid.clone())
                .or_default()
                .insert(cid.clone());
            projects_by_chat.entry(cid).or_default().push(pid);
        }
    }
    let project_edges = compute_project_edges(&projects, &chats_by_project);

    let mut tags_by_chat: HashMap<String, Vec<String>> = HashMap::new();
    {
        let mut stmt = conn.prepare("SELECT chat_id, tag FROM chat_tags ORDER BY tag")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        for row in rows {
            let (cid, tag) = row?;
            tags_by_chat.entry(cid).or_default().push(tag);
        }
    }

    let mut passport_meta_by_chat: HashMap<String, (usize, Option<String>)> = HashMap::new();
    if let Ok(mut stmt) = conn.prepare("SELECT chat_id, facets_json FROM chat_passports") {
        let rows = stmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        });
        if let Ok(iter) = rows {
            for item in iter.flatten() {
                let (cid, fj) = item;
                if let Ok(facets) =
                    serde_json::from_str::<Vec<crate::projects::ChatPassportFacet>>(&fj)
                {
                    let tone = facets
                        .iter()
                        .find_map(|f| f.emotional_tone.as_deref().map(str::trim).filter(|s| !s.is_empty()))
                        .map(ToString::to_string);
                    passport_meta_by_chat.insert(cid, (facets.len(), tone));
                }
            }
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
            let (facets_count, emotional_tone) =
                passport_meta_by_chat.remove(&chat_id).unwrap_or((0, None));
            Ok(GraphNode {
                tags: tags_by_chat.remove(&chat_id).unwrap_or_default(),
                project_ids: projects_by_chat.remove(&chat_id).unwrap_or_default(),
                chat_id,
                title: r.get(1)?,
                custom_title: r.get(2)?,
                provider: r.get(3)?,
                account_id: r.get(4)?,
                account_label: r.get(5)?,
                updated_at: r.get(6)?,
                message_count: r.get(7)?,
                cluster_id: None,
                cluster_label: None,
                is_bridge: false,
                facets_count,
                emotional_tone,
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

    // Clustering is CPU-only: release the connection so other queries are not blocked by it.
    drop(conn);
    let clusters = detect_communities_and_bridges(&mut nodes, &edges, &projects);

    Ok(GraphData {
        nodes,
        edges,
        projects,
        project_edges,
        clusters,
    })
}

fn edge_community_multiplier(et: EdgeType) -> f64 {
    match et {
        EdgeType::Manual => 2.0,
        EdgeType::Continuation => 1.8,
        EdgeType::SameProject => 1.5,
        EdgeType::SharedEntity => 1.2,
        EdgeType::Semantic => 1.0,
        EdgeType::Tag => 0.7,
        EdgeType::SharedFacet => 0.5,
        EdgeType::SharedTopic => 0.4,
    }
}

/// Deterministic weighted Label Propagation community detection + bridge node flagging.
/// Pure Rust, no extra crates required. Assigns `cluster_id`, `cluster_label`, and `is_bridge`
/// on every node and returns cluster summaries sorted by size descending.
pub fn detect_communities_and_bridges(
    nodes: &mut [GraphNode],
    edges: &[GraphEdge],
    projects: &[ProjectNode],
) -> Vec<GraphClusterSummary> {
    if nodes.is_empty() {
        return Vec::new();
    }

    let mut id_to_idx: HashMap<String, usize> = HashMap::with_capacity(nodes.len());
    for (idx, n) in nodes.iter().enumerate() {
        id_to_idx.insert(n.chat_id.clone(), idx);
    }

    let mut adj: Vec<Vec<(usize, f64)>> = vec![Vec::new(); nodes.len()];
    for e in edges {
        let (Some(&a), Some(&b)) = (id_to_idx.get(&e.source_chat_id), id_to_idx.get(&e.target_chat_id)) else {
            continue;
        };
        if a == b {
            continue;
        }
        let w = (e.weight.max(0.05)) * edge_community_multiplier(e.edge_type);
        adj[a].push((b, w));
        adj[b].push((a, w));
    }

    // Deterministic node traversal order sorted by chat_id
    let mut order: Vec<usize> = (0..nodes.len()).collect();
    order.sort_by(|&a, &b| nodes[a].chat_id.cmp(&nodes[b].chat_id));

    let mut labels: Vec<usize> = (0..nodes.len()).collect();
    for _iter in 0..16 {
        let mut changed = false;
        for &u in &order {
            if adj[u].is_empty() {
                continue;
            }
            let mut votes: HashMap<usize, f64> = HashMap::new();
            for &(v, w) in &adj[u] {
                *votes.entry(labels[v]).or_insert(0.0) += w;
            }
            let mut best_label = labels[u];
            let mut best_score = votes.get(&best_label).copied().unwrap_or(0.0);
            for (lbl, score) in votes {
                if score > best_score + 1e-9 || ((score - best_score).abs() <= 1e-9 && lbl < best_label) {
                    best_score = score;
                    best_label = lbl;
                }
            }
            if best_label != labels[u] {
                labels[u] = best_label;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    // Remap surviving raw labels into dense IDs 0..K sorted by cluster size descending
    let mut members_by_raw: HashMap<usize, Vec<usize>> = HashMap::new();
    for (idx, &raw_lbl) in labels.iter().enumerate() {
        members_by_raw.entry(raw_lbl).or_default().push(idx);
    }
    let mut sorted_groups: Vec<(usize, Vec<usize>)> = members_by_raw.into_iter().collect();
    sorted_groups.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));

    let project_name_map: HashMap<&str, &str> = projects
        .iter()
        .map(|p| (p.id.as_str(), p.name.as_str()))
        .collect();

    let mut dense_of_node = vec![0usize; nodes.len()];
    for (dense_id, (_raw, idxs)) in sorted_groups.iter().enumerate() {
        for &idx in idxs {
            dense_of_node[idx] = dense_id;
        }
    }

    // Edge labels inside each cluster (fallback label source), collected in a single pass over edges
    let mut edge_lbl_counts_by_cluster: Vec<HashMap<&str, usize>> =
        vec![HashMap::new(); sorted_groups.len()];
    for e in edges {
        if let Some(ref lbl) = e.label
            && let (Some(&a), Some(&b)) = (id_to_idx.get(&e.source_chat_id), id_to_idx.get(&e.target_chat_id))
            && dense_of_node[a] == dense_of_node[b]
        {
            let counts = &mut edge_lbl_counts_by_cluster[dense_of_node[a]];
            for part in lbl.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                *counts.entry(part).or_insert(0) += 1;
            }
        }
    }

    let mut summaries = Vec::with_capacity(sorted_groups.len());

    for (dense_id, (_raw, idxs)) in sorted_groups.iter().enumerate() {
        let mut proj_counts: HashMap<&str, usize> = HashMap::new();
        let mut tag_counts: HashMap<&str, usize> = HashMap::new();
        let edge_lbl_counts = std::mem::take(&mut edge_lbl_counts_by_cluster[dense_id]);

        for &idx in idxs {
            for pid in &nodes[idx].project_ids {
                if let Some(&pname) = project_name_map.get(pid.as_str()) {
                    *proj_counts.entry(pname).or_insert(0) += 1;
                }
            }
            for tag in &nodes[idx].tags {
                *tag_counts.entry(tag.as_str()).or_insert(0) += 1;
            }
        }

        let label = proj_counts
            .into_iter()
            .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(a.0)))
            .map(|(k, _)| k.to_string())
            .or_else(|| {
                edge_lbl_counts
                    .into_iter()
                    .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(a.0)))
                    .map(|(k, _)| k.to_string())
            })
            .or_else(|| {
                tag_counts
                    .into_iter()
                    .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(a.0)))
                    .map(|(k, _)| format!("#{k}"))
            })
            .unwrap_or_else(|| format!("Кластер #{}", dense_id + 1));

        for &idx in idxs {
            nodes[idx].cluster_id = Some(dense_id);
            nodes[idx].cluster_label = Some(label.clone());
        }

        summaries.push(GraphClusterSummary {
            id: dense_id,
            label,
            size: idxs.len(),
            bridge_count: 0,
        });
    }

    // Mark bridge nodes: belong to >=2 distinct projects/spheres OR connect across clusters with weight >= 0.25
    let mut is_bridge = vec![false; nodes.len()];
    for (idx, n) in nodes.iter().enumerate() {
        let distinct_projs: HashSet<&str> = n.project_ids.iter().map(String::as_str).collect();
        if distinct_projs.len() >= 2 {
            is_bridge[idx] = true;
        }
    }
    for e in edges {
        if e.weight < 0.25 {
            continue;
        }
        if let (Some(&a), Some(&b)) = (id_to_idx.get(&e.source_chat_id), id_to_idx.get(&e.target_chat_id))
            && dense_of_node[a] != dense_of_node[b]
        {
            is_bridge[a] = true;
            is_bridge[b] = true;
        }
    }
    for (idx, n) in nodes.iter_mut().enumerate() {
        n.is_bridge = is_bridge[idx];
        if n.is_bridge
            && let Some(cid) = n.cluster_id
            && let Some(summary) = summaries.get_mut(cid)
        {
            summary.bridge_count += 1;
        }
    }

    summaries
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
        "same_project" => EdgeType::SameProject,
        "shared_facet" => EdgeType::SharedFacet,
        "shared_entity" => EdgeType::SharedEntity,
        "shared_topic" => EdgeType::SharedTopic,
        "continuation" => EdgeType::Continuation,
        _ => EdgeType::Semantic,
    }
}

/// Computes `IDF = ln(N / df)` (clamped to `>= 0.05`) for each artifact across all chats.
pub fn compute_entity_idf(chat_artifacts: &[HashSet<String>]) -> HashMap<String, f64> {
    let n = chat_artifacts.len().max(1) as f64;
    let mut df: HashMap<String, usize> = HashMap::new();
    for arts in chat_artifacts {
        for a in arts {
            *df.entry(a.clone()).or_insert(0) += 1;
        }
    }
    df.into_iter()
        .map(|(k, count)| {
            let idf = (n / (count.max(1) as f64)).ln().max(0.05);
            (k, idf)
        })
        .collect()
}

/// Exponential temporal burst `exp(-delta_days / tau)`.
pub fn temporal_burst(ts_a: Option<i64>, ts_b: Option<i64>, tau_days: f64) -> f64 {
    let (Some(a), Some(b)) = (ts_a, ts_b) else {
        return 0.0;
    };
    if tau_days <= 0.0 {
        return 0.0;
    }
    let delta_days = ((a - b).abs() as f64) / 86_400.0;
    (-delta_days / tau_days).exp()
}

fn compute_multifactor_edges(
    inputs: &[ChatGraphInput],
    project_names: &HashMap<String, String>,
    config: &GraphConfig,
) -> Vec<GraphEdge> {
    let n = inputs.len();
    if n < 2 || config.top_k == 0 {
        return Vec::new();
    }

    let tokenized: Vec<HashMap<String, f64>> = inputs
        .par_iter()
        .map(tokenize_chat_weighted)
        .collect();

    let mut df: HashMap<String, usize> = HashMap::new();
    for counts in &tokenized {
        for term in counts.keys() {
            *df.entry(term.clone()).or_insert(0) += 1;
        }
    }

    let n_f = n as f64;
    let tfidf_vecs = build_tfidf_vecs(&tokenized, n_f, &df);

    let title_tokenized: Vec<HashMap<String, f64>> = inputs
        .par_iter()
        .map(|item| {
            let mut c = HashMap::new();
            add_weighted_tokens_and_bigrams(&item.header_text, 1.0, &mut c);
            c
        })
        .collect();
    let mut title_df: HashMap<String, usize> = HashMap::new();
    for counts in &title_tokenized {
        for term in counts.keys() {
            *title_df.entry(term.clone()).or_insert(0) += 1;
        }
    }
    let title_tfidf_vecs = build_tfidf_vecs(&title_tokenized, n_f, &title_df);

    let all_artifacts: Vec<HashSet<String>> =
        inputs.iter().map(|i| i.artifacts.clone()).collect();
    let entity_idf = compute_entity_idf(&all_artifacts);

    let per_node_neighbors: Vec<Vec<EdgeCandidate>> = (0..n)
        .into_par_iter()
        .map(|i| {
            let a = &inputs[i];
            let mut candidates: Vec<(usize, EdgeType, f64, Option<String>)> = Vec::new();
            for j in 0..n {
                if i == j {
                    continue;
                }
                let b = &inputs[j];

                // 1. Entity IDF
                let mut shared_entities: Vec<(&String, f64)> = a
                    .artifacts
                    .intersection(&b.artifacts)
                    .map(|art| (art, entity_idf.get(art).copied().unwrap_or(0.05)))
                    .collect();
                shared_entities.sort_by(|x, y| y.1.total_cmp(&x.1));
                let idf_sum: f64 = shared_entities.iter().map(|(_, w)| *w).sum();
                let entity_score = if idf_sum > 0.0 {
                    1.0 - (-0.35 * idf_sum).exp()
                } else {
                    0.0
                };

                // 2. Passport Embedding (with title-blended TF-IDF fallback)
                let emb_sim = match (&a.passport_vec, &b.passport_vec) {
                    (Some(va), Some(vb)) => (cosine_similarity(va, vb) as f64).clamp(0.0, 1.0),
                    _ => {
                        let (cos_full, shared_terms) =
                            cosine_sparse_with_overlap(&tfidf_vecs[i], &tfidf_vecs[j]);
                        if shared_terms < 4 && cos_full < 0.28 {
                            0.0
                        } else {
                            let (cos_title, _) = cosine_sparse_with_overlap(
                                &title_tfidf_vecs[i],
                                &title_tfidf_vecs[j],
                            );
                            0.78 * cos_full + 0.22 * cos_title
                        }
                    }
                };

                // 3. Explicit Continuations
                let mut shared_conts: Vec<&String> =
                    a.continuations.intersection(&b.continuations).collect();
                shared_conts.sort();
                let continuation_score = if shared_conts.is_empty() {
                    0.0
                } else {
                    0.85 + 0.15 * (shared_conts.len().min(3) as f64 / 3.0)
                };

                // Same primary project ONLY (prevents shared state facets from collapsing the graph into a star)
                let mut shared_projs: Vec<&String> = a
                    .primary_project_ids
                    .intersection(&b.primary_project_ids)
                    .collect();
                shared_projs.sort();

                // Shared facet contours (separate toggleable lens, lower weight)
                let mut shared_facets: Vec<&String> = a
                    .facet_project_ids
                    .intersection(&b.facet_project_ids)
                    .collect();
                shared_facets.sort();

                // Domains (minimal weight)
                let mut shared_doms: Vec<&String> = a.domains.intersection(&b.domains).collect();
                shared_doms.sort();
                let domain_score = 0.08 * (shared_doms.len().min(3) as f64 / 3.0);

                // 4. Temporal Burst: strictly multiplicative and gated on a strong base bridge
                let has_passport_vecs = a.passport_vec.is_some() && b.passport_vec.is_some();
                let emb_weight = if has_passport_vecs { 0.55 } else { 0.80 };
                let base_score =
                    (emb_weight * emb_sim + 0.40 * entity_score + domain_score).min(1.0);
                let has_strong_bridge = entity_score >= 0.25
                    || emb_sim >= 0.25
                    || continuation_score > 0.0
                    || !shared_projs.is_empty();
                let burst_multiplier = if has_strong_bridge {
                    1.0 + 0.20 * temporal_burst(a.updated_ts, b.updated_ts, config.temporal_tau_days)
                } else {
                    1.0
                };

                let mut score = (base_score * burst_multiplier).min(1.0);
                if !shared_projs.is_empty() {
                    score = score.max(0.75);
                }
                if continuation_score > 0.0 {
                    score = score.max(continuation_score);
                }
                if entity_score >= 0.25 {
                    score = score.max((0.35 + 0.55 * entity_score).min(1.0));
                }

                // Emit separate lower-weight SharedFacet edge if chats share a facet contour
                if !shared_facets.is_empty() && shared_projs.is_empty() {
                    let facet_weight = (0.22 + 0.06 * (shared_facets.len().min(3) as f64)).min(0.40);
                    let lbl = shared_facets
                        .iter()
                        .take(2)
                        .map(|pid| project_names.get(*pid).cloned().unwrap_or_else(|| (*pid).clone()))
                        .collect::<Vec<_>>()
                        .join(", ");
                    candidates.push((j, EdgeType::SharedFacet, facet_weight, Some(lbl)));
                }

                if score < config.min_similarity {
                    continue;
                }

                let (edge_type, label) = if !shared_conts.is_empty() {
                    let lbl = shared_conts
                        .into_iter()
                        .take(2)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ");
                    (EdgeType::Continuation, Some(lbl))
                } else if !shared_projs.is_empty() {
                    let lbl = shared_projs
                        .into_iter()
                        .take(2)
                        .map(|pid| project_names.get(pid).cloned().unwrap_or_else(|| pid.clone()))
                        .collect::<Vec<_>>()
                        .join(", ");
                    (EdgeType::SameProject, Some(lbl))
                } else if entity_score >= 0.25 {
                    let lbl = shared_entities
                        .into_iter()
                        .take(3)
                        .map(|(art, _)| art.clone())
                        .collect::<Vec<_>>()
                        .join(", ");
                    (EdgeType::SharedEntity, Some(lbl))
                } else if emb_sim >= config.min_similarity {
                    (EdgeType::Semantic, None)
                } else if !shared_doms.is_empty() {
                    let lbl = shared_doms
                        .into_iter()
                        .take(3)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ");
                    (EdgeType::SharedTopic, Some(lbl))
                } else {
                    (EdgeType::Semantic, None)
                };

                candidates.push((j, edge_type, score, label));
            }
            candidates.sort_by(|x, y| y.2.total_cmp(&x.2));
            let k_cap = if a.passport_vec.is_some() {
                config.top_k
            } else {
                config.top_k.min(3)
            };
            candidates.truncate(k_cap);
            candidates
        })
        .collect();

    let mut edge_map: HashMap<EdgeKey, EdgeValue> = HashMap::new();
    for (i, neighbors) in per_node_neighbors.into_iter().enumerate() {
        for (j, edge_type, weight, label) in neighbors {
            let id_a = &inputs[i].chat_id;
            let id_b = &inputs[j].chat_id;
            let (src, dst) = if id_a < id_b {
                (id_a.clone(), id_b.clone())
            } else if id_b < id_a {
                (id_b.clone(), id_a.clone())
            } else {
                continue;
            };
            let key = (src, dst, edge_type.as_str());
            edge_map
                .entry(key)
                .and_modify(|e| {
                    if weight > e.1 {
                        e.1 = weight;
                        e.2 = label.clone();
                    }
                })
                .or_insert((edge_type, weight, label));
        }
    }

    edge_map
        .into_iter()
        .map(|((source_chat_id, target_chat_id, _), (edge_type, weight, label))| GraphEdge {
            source_chat_id,
            target_chat_id,
            edge_type,
            weight,
            label,
        })
        .collect()
}

fn compute_project_edges(
    projects: &[ProjectNode],
    chats_by_project: &HashMap<String, HashSet<String>>,
) -> Vec<ProjectEdge> {
    let mut edges = Vec::new();
    for i in 0..projects.len() {
        let a = &projects[i];
        let a_anchors: HashSet<String> = a.anchors.iter().map(|s| s.to_lowercase()).collect();
        let a_domains: HashSet<String> = a.domains.iter().map(|s| s.to_lowercase()).collect();
        let a_chats = chats_by_project.get(&a.id);
        for b in projects.iter().skip(i + 1) {
            let b_anchors: HashSet<String> = b.anchors.iter().map(|s| s.to_lowercase()).collect();
            let b_domains: HashSet<String> = b.domains.iter().map(|s| s.to_lowercase()).collect();
            let b_chats = chats_by_project.get(&b.id);

            let mut shared_anchors: Vec<String> =
                a_anchors.intersection(&b_anchors).cloned().collect();
            shared_anchors.sort();
            let mut shared_domains: Vec<String> =
                a_domains.intersection(&b_domains).cloned().collect();
            shared_domains.sort();
            let shared_chat_count = match (a_chats, b_chats) {
                (Some(ac), Some(bc)) => ac.intersection(bc).count(),
                _ => 0,
            };

            if shared_chat_count == 0 && shared_anchors.is_empty() && shared_domains.len() < 2 {
                continue;
            }

            let weight = (0.35 * shared_anchors.len() as f64
                + 0.08 * shared_domains.len() as f64
                + 0.25 * (shared_chat_count.min(4) as f64))
                .min(1.0);
            if weight < 0.15 {
                continue;
            }
            let (source_project_id, target_project_id) = if a.id < b.id {
                (a.id.clone(), b.id.clone())
            } else {
                (b.id.clone(), a.id.clone())
            };
            let mut label_parts: Vec<String> = shared_anchors
                .iter()
                .take(3)
                .cloned()
                .chain(shared_domains.iter().take(2).cloned())
                .collect();
            if shared_chat_count > 0 && label_parts.is_empty() {
                label_parts.push(format!("{shared_chat_count} общ."));
            }
            edges.push(ProjectEdge {
                source_project_id,
                target_project_id,
                weight,
                shared_anchors,
                shared_domains,
                shared_chat_count,
                label: if label_parts.is_empty() {
                    None
                } else {
                    Some(label_parts.join(", "))
                },
            });
        }
    }
    edges.sort_by(|a, b| b.weight.total_cmp(&a.weight));
    edges
}

fn build_tfidf_vecs(
    tokenized: &[HashMap<String, f64>],
    n_f: f64,
    df: &HashMap<String, usize>,
) -> Vec<HashMap<String, f64>> {
    tokenized
        .par_iter()
        .map(|counts| {
            if counts.is_empty() {
                return HashMap::new();
            }
            let mut vec = HashMap::with_capacity(counts.len());
            let mut norm_sq = 0.0;
            for (term, &cnt) in counts {
                let tf = 1.0 + cnt.ln();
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
        .collect()
}

fn cosine_sparse_with_overlap(a: &HashMap<String, f64>, b: &HashMap<String, f64>) -> (f64, usize) {
    let (small, large) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    let mut dot = 0.0;
    let mut overlap = 0usize;
    for (k, v) in small {
        if let Some(other) = large.get(k) {
            dot += v * other;
            overlap += 1;
        }
    }
    (dot, overlap)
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

fn tokenize_chat_weighted(item: &ChatGraphInput) -> HashMap<String, f64> {
    let mut counts = HashMap::new();
    add_weighted_tokens_and_bigrams(&item.header_text, 3.0, &mut counts);
    add_weighted_tokens_and_bigrams(&item.user_text, 2.0, &mut counts);
    add_weighted_tokens_and_bigrams(&item.assistant_text, 1.0, &mut counts);
    counts
}

fn add_weighted_tokens_and_bigrams(
    text: &str,
    weight: f64,
    counts: &mut HashMap<String, f64>,
) {
    if text.trim().is_empty() {
        return;
    }
    let norm = normalize_yo(text).to_lowercase();
    let mut prev_stem: Option<String> = None;
    for tok in norm.split(|c: char| !c.is_alphanumeric()) {
        if tok.chars().count() < 3
            || tok.chars().all(|c| c.is_ascii_digit())
            || is_stop_word(tok)
        {
            prev_stem = None;
            continue;
        }
        let stem = stem_token(tok);
        if stem.chars().count() < 3 || is_stop_word(&stem) {
            prev_stem = None;
            continue;
        }
        *counts.entry(stem.clone()).or_insert(0.0) += weight;
        if let Some(prev) = prev_stem {
            let bigram = format!("{prev}_{stem}");
            *counts.entry(bigram).or_insert(0.0) += weight * 0.6;
        }
        prev_stem = Some(stem);
    }
}

/// Lightweight RU/EN inflectional stemmer so case/plural/tense variations collapse to one stem.
fn stem_token(tok: &str) -> String {
    let char_count = tok.chars().count();
    if char_count < 5 {
        return tok.to_string();
    }
    if tok.is_ascii() {
        const EN_SUFFIXES: &[&str] = &[
            "ations", "ation", "tions", "tion", "ments", "ment", "ness", "ing", "ied", "ies", "ed",
            "es", "s",
        ];
        for suf in EN_SUFFIXES {
            if let Some(stem) = tok.strip_suffix(suf) {
                if *suf == "s" && tok.ends_with("ss") {
                    continue;
                }
                if stem.len() >= 3 {
                    return if *suf == "ies" {
                        format!("{stem}y")
                    } else {
                        stem.to_string()
                    };
                }
            }
        }
        return tok.to_string();
    }

    const RU_SUFFIXES: &[&str] = &[
        "иями", "ями", "ами", "ого", "его", "ому", "ему", "ыми", "ими", "иях", "ость", "ости",
        "ение", "ения", "ении", "ание", "ания", "ании", "ство", "ства", "ать", "ять", "ить",
        "еть", "уть", "ий", "ый", "ой", "ая", "яя", "ое", "ее", "ые", "ие", "ую", "юю", "ов",
        "ев", "ей", "ам", "ям", "ом", "ем", "ах", "ях", "ти", "а", "я", "о", "е", "у", "ю", "ы",
        "и", "ь",
    ];
    for suf in RU_SUFFIXES {
        if let Some(stem) = tok.strip_suffix(suf)
            && stem.chars().count() >= 4
        {
            return stem.to_string();
        }
    }
    tok.to_string()
}

fn is_stop_word(tok: &str) -> bool {
    matches!(
        tok,
        // English stop words
        "the" | "and" | "for" | "that" | "this" | "with" | "from" | "are" | "was" | "were"
            | "have" | "has" | "had" | "not" | "but" | "you" | "your" | "can" | "will" | "just"
            | "about" | "into" | "than" | "then" | "what" | "when" | "where" | "which" | "how"
            | "all" | "any" | "use" | "using" | "used" | "also" | "more" | "only" | "here"
            | "there" | "their" | "them" | "they" | "could" | "would" | "should" | "make"
            // Russian stop words & LLM boilerplate (normalized ё -> е)
            | "что" | "как" | "все" | "она" | "так" | "его" | "только" | "мне" | "было" | "вот"
            | "меня" | "еще" | "нет" | "ему" | "теперь" | "когда" | "даже" | "если" | "уже"
            | "или" | "быть" | "был" | "него" | "вас" | "для" | "это" | "при" | "про" | "без"
            | "под" | "над" | "где" | "чем" | "чтобы" | "очень" | "просто" | "можно" | "нужно"
            | "надо" | "более" | "менее" | "примерно" | "привет" | "пожалуйста" | "спасибо"
            | "скажи" | "напиши" | "сделай" | "вариант" | "задача" | "задачи" | "ответ"
            | "вопрос" | "текст" | "система" | "работа" | "время" | "секунду" | "данные"
            | "может" | "будет" | "есть" | "были" | "будут" | "этого" | "этом" | "этой"
            | "этот" | "эти" | "также" | "между" | "через" | "после" | "перед" | "около"
            | "давайте" | "разберем" | "шаг" | "шагом" | "обратите" | "внимание" | "пример"
            | "случае" | "итоге" | "итак" | "далее" | "затем" | "начала" | "сначала"
            | "обычно" | "конечно" | "хорошо" | "отлично" | "понял" | "какой" | "какая"
            | "какие" | "каких" | "случай" | "данном" | "данной"
    )
}
