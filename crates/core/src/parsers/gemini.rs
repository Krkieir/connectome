use std::collections::{BTreeMap, HashSet};

use chrono::{DateTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tracing::warn;

use crate::{
    AttachmentRef, CURRENT_CHAT_SCHEMA, ChatDocument, CoreError, MessageNode, NodeId, Provider,
    Role, UnknownBlock, WidgetKind, WidgetRef,
};

/// Configurable positional index mapping for Gemini `hNvQHb` `batchexecute` payloads.
///
/// Google occasionally shifts positional indices in `batchexecute` responses.
/// Keeping all indices in this struct allows quick adaptation without rewriting parser logic.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GeminiIndexMap {
    /// Index in `hNvQHb` root payload containing the array of turns.
    pub turns_array_idx: usize,
    /// Index in a turn containing `[chat_id, turn_id]`.
    pub turn_ids_idx: usize,
    /// Index in `turn[turn_ids_idx]` containing the turn ID (`r_...`).
    pub turn_id_sub_idx: usize,
    /// Index in a turn containing parent reference `[chat_id, parent_turn_id, parent_cand_id]`.
    pub parent_ref_idx: usize,
    /// Index in `turn[parent_ref_idx]` containing `parent_turn_id`.
    pub parent_turn_id_sub_idx: usize,
    /// Index in `turn[parent_ref_idx]` containing `parent_candidate_id`.
    pub parent_cand_id_sub_idx: usize,
    /// Index in a turn containing the user message block.
    pub user_block_idx: usize,
    /// Index in `turn[user_block_idx]` containing user content array.
    pub user_content_sub_idx: usize,
    /// Index in `turn[user_block_idx]` containing user attachments (if present).
    pub user_attachments_sub_idx: usize,
    /// Index in a turn containing the assistant response block.
    pub assistant_block_idx: usize,
    /// Index in `turn[assistant_block_idx]` containing the candidates array.
    pub assistant_candidates_sub_idx: usize,
    /// Index in `turn[assistant_block_idx]` containing assistant timestamp wrapper.
    pub assistant_timestamp_sub_idx: usize,
    /// Index in `turn[assistant_block_idx]` containing the selected candidate ID (`rc_...`).
    pub assistant_selected_cand_sub_idx: usize,
    /// Index in `turn[assistant_block_idx]` containing human-readable model name.
    pub assistant_model_name_sub_idx: usize,
    /// Index in `turn[assistant_block_idx]` containing model identifier.
    pub assistant_model_id_sub_idx: usize,
    /// Index in a candidate array containing candidate ID (`rc_...`).
    pub cand_id_idx: usize,
    /// Index in a candidate array containing candidate markdown text array.
    pub cand_content_idx: usize,
    /// Index in a candidate array containing thinking/reasoning blocks.
    pub cand_thinking_idx: usize,
    /// Index in a turn containing turn timestamp `[seconds, nanos]`.
    pub turn_timestamp_idx: usize,
}

impl Default for GeminiIndexMap {
    fn default() -> Self {
        Self {
            turns_array_idx: 0,
            turn_ids_idx: 0,
            turn_id_sub_idx: 1,
            parent_ref_idx: 1,
            parent_turn_id_sub_idx: 1,
            parent_cand_id_sub_idx: 2,
            user_block_idx: 2,
            user_content_sub_idx: 0,
            user_attachments_sub_idx: 10,
            assistant_block_idx: 3,
            assistant_candidates_sub_idx: 0,
            assistant_timestamp_sub_idx: 2,
            assistant_selected_cand_sub_idx: 3,
            assistant_model_name_sub_idx: 21,
            assistant_model_id_sub_idx: 31,
            cand_id_idx: 0,
            cand_content_idx: 1,
            cand_thinking_idx: 37,
            turn_timestamp_idx: 4,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BatchExecuteFrame {
    pub rpc_id: String,
    pub payload: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GeminiChatSummary {
    pub external_id: String,
    pub title: String,
    pub updated_at: Option<DateTime<Utc>>,
    pub source_url: String,
    #[serde(default)]
    pub is_pinned: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GeminiRawCapture {
    pub rpc_id: String,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub captured_at: Option<String>,
    pub raw_text: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GeminiDomBlock {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub html: Option<String>,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub relative_path: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GeminiDomFallback {
    #[serde(default)]
    pub captured_at: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub canvas_blocks: Vec<GeminiDomBlock>,
    #[serde(default)]
    pub svg_blocks: Vec<GeminiDomBlock>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GeminiFixture {
    pub provider: String,
    pub external_id: String,
    #[serde(default)]
    pub captured_at: Option<String>,
    #[serde(default)]
    pub raw_captures: Vec<GeminiRawCapture>,
    #[serde(default)]
    pub dom_fallback_snapshot: Option<GeminiDomFallback>,
}

/// Parses Google's `batchexecute` response format:
/// - Strips anti-XSSI prefix `)]}'`
/// - Skips numeric length-prefixed framing lines
/// - Extracts `wrb.fr` RPC envelopes and parses their inner JSON payload string
pub fn parse_batchexecute_response(raw_text: &str) -> Vec<BatchExecuteFrame> {
    let mut text = raw_text.trim();
    if text.starts_with(")]}'") {
        text = match text.find('\n') {
            Some(idx) => text[idx + 1..].trim(),
            None => "",
        };
    }
    if text.is_empty() {
        return Vec::new();
    }

    let mut frames = Vec::new();
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        if let Ok(parsed) = serde_json::from_str::<Value>(line) {
            collect_wrb_frames(&parsed, &mut frames);
        }
    }
    frames
}

fn collect_wrb_frames(node: &Value, out: &mut Vec<BatchExecuteFrame>) {
    let Some(arr) = node.as_array() else {
        return;
    };

    if arr.first().and_then(Value::as_str) == Some("wrb.fr")
        && let Some(rpc_id) = arr.get(1).and_then(Value::as_str)
    {
        let payload = match arr.get(2) {
            Some(Value::String(inner)) => {
                serde_json::from_str::<Value>(inner).unwrap_or_else(|_| Value::String(inner.clone()))
            }
            Some(other) => other.clone(),
            None => Value::Null,
        };
        out.push(BatchExecuteFrame {
            rpc_id: rpc_id.to_string(),
            payload,
        });
        return;
    }

    for child in arr {
        if child.is_array() {
            collect_wrb_frames(child, out);
        }
    }
}

/// Best-effort extraction of Gemini chat list from `MaZiqc` payload.
pub fn parse_gemini_chat_list(payload: &Value) -> (Vec<GeminiChatSummary>, Vec<UnknownBlock>) {
    let mut chats = Vec::new();
    let mut unknown_blocks = Vec::new();
    let mut seen = HashSet::new();

    fn walk(node: &Value, chats: &mut Vec<GeminiChatSummary>, seen: &mut HashSet<String>) {
        let Some(arr) = node.as_array() else {
            return;
        };

        if let (Some(id), Some(title)) = (
            arr.first().and_then(Value::as_str),
            arr.get(1).and_then(Value::as_str),
        ) && id.starts_with("c_")
            && !title.trim().is_empty()
        {
            if seen.insert(id.to_string()) {
                let clean_id = id.strip_prefix("c_").unwrap_or(id);
                let is_pinned = arr.get(2) == Some(&Value::Bool(true))
                    || arr.get(4) == Some(&Value::Bool(true))
                    || arr.get(5) == Some(&Value::Bool(true))
                    || arr.get(5).and_then(Value::as_i64) == Some(1)
                    || arr.get(6) == Some(&Value::Bool(true));
                chats.push(GeminiChatSummary {
                    external_id: clean_id.to_string(),
                    title: title.trim().to_string(),
                    updated_at: extract_timestamp_recursive(arr),
                    source_url: format!("https://gemini.google.com/app/{clean_id}"),
                    is_pinned,
                });
            }
            return;
        }

        for child in arr {
            if child.is_array() {
                walk(child, chats, seen);
            }
        }
    }

    if payload.is_array() {
        walk(payload, &mut chats, &mut seen);
    } else if !payload.is_null() {
        warn!("Unexpected non-array MaZiqc payload");
        unknown_blocks.push(UnknownBlock {
            context: "MaZiqc.root".to_string(),
            raw: payload.clone(),
        });
    }

    (chats, unknown_blocks)
}

#[derive(Debug)]
struct ParsedTurn {
    turn_id: String,
    parent_turn_id: Option<String>,
    parent_cand_id: Option<String>,
    user_text: Option<String>,
    user_attachments: Vec<AttachmentRef>,
    user_timestamp: Option<DateTime<Utc>>,
    candidates: Vec<ParsedCandidate>,
    selected_cand_id: Option<String>,
    model_id: Option<String>,
    model_name: Option<String>,
}

#[derive(Debug)]
struct ParsedCandidate {
    id: String,
    content_md: String,
    thinking: Option<String>,
    timestamp: Option<DateTime<Utc>>,
    attachments: Vec<AttachmentRef>,
    widgets: Vec<WidgetRef>,
    pending_widgets: Vec<(String, String)>,
    extra_meta: serde_json::Map<String, Value>,
}

/// Parses a `hNvQHb` payload into a `ChatDocument` using the provided `GeminiIndexMap`.
pub fn parse_gemini_h_nv_q_hb(
    external_id: &str,
    title: Option<&str>,
    payload: &Value,
    index_map: &GeminiIndexMap,
    fallback_now: DateTime<Utc>,
) -> Result<ChatDocument, CoreError> {
    let mut unknown_blocks = Vec::new();
    let Some(root_arr) = payload.as_array() else {
        warn!(external_id, "hNvQHb root payload is not an array");
        unknown_blocks.push(UnknownBlock {
            context: "hNvQHb.root".to_string(),
            raw: payload.clone(),
        });
        return build_empty_chat(external_id, title, fallback_now, unknown_blocks);
    };

    let turns_val = root_arr
        .get(index_map.turns_array_idx)
        .filter(|v| v.is_array())
        .unwrap_or(payload);

    let Some(turns_arr) = turns_val.as_array() else {
        unknown_blocks.push(UnknownBlock {
            context: "hNvQHb.turns".to_string(),
            raw: turns_val.clone(),
        });
        return build_empty_chat(external_id, title, fallback_now, unknown_blocks);
    };

    let mut parsed_turns = Vec::with_capacity(turns_arr.len());
    for (idx, turn_val) in turns_arr.iter().enumerate() {
        let Some(turn) = turn_val.as_array() else {
            warn!(idx, "Gemini turn is not an array");
            unknown_blocks.push(UnknownBlock {
                context: format!("hNvQHb.turn[{idx}]"),
                raw: turn_val.clone(),
            });
            continue;
        };

        let turn_id = turn
            .get(index_map.turn_ids_idx)
            .and_then(Value::as_array)
            .and_then(|ids| ids.get(index_map.turn_id_sub_idx))
            .and_then(Value::as_str)
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("turn_{idx}"));

        let parent_ref = turn.get(index_map.parent_ref_idx).and_then(Value::as_array);
        let parent_turn_id = parent_ref
            .and_then(|r| r.get(index_map.parent_turn_id_sub_idx))
            .and_then(Value::as_str)
            .map(ToString::to_string);
        let parent_cand_id = parent_ref
            .and_then(|r| r.get(index_map.parent_cand_id_sub_idx))
            .and_then(Value::as_str)
            .map(ToString::to_string);

        let turn_timestamp = turn
            .get(index_map.turn_timestamp_idx)
            .and_then(parse_gemini_timestamp)
            .or_else(|| extract_timestamp_recursive(turn));

        let (user_text, user_attachments) =
            parse_user_block(turn.get(index_map.user_block_idx), idx, index_map, &mut unknown_blocks);

        let (candidates, selected_cand_id, assistant_ts, model_id, model_name) =
            parse_assistant_block(
                turn.get(index_map.assistant_block_idx),
                idx,
                &turn_id,
                index_map,
                &mut unknown_blocks,
            );

        if user_text.is_none() && candidates.is_empty() {
            warn!(idx, turn_id, "Gemini turn has neither user text nor assistant candidates");
            unknown_blocks.push(UnknownBlock {
                context: format!("hNvQHb.turn[{idx}].unrecognized"),
                raw: turn_val.clone(),
            });
            continue;
        }

        let candidates = candidates
            .into_iter()
            .map(|mut c| {
                if c.timestamp.is_none() {
                    c.timestamp = assistant_ts.or(turn_timestamp);
                }
                c
            })
            .collect();

        parsed_turns.push(ParsedTurn {
            turn_id,
            parent_turn_id,
            parent_cand_id,
            user_text,
            user_attachments,
            user_timestamp: turn_timestamp,
            candidates,
            selected_cand_id,
            model_id,
            model_name,
        });
    }

    // `hNvQHb` returns turns newest-first. Reverse to chronological order (oldest-first)
    // so parents are inserted before children and `children_ids` preserve chronological order.
    parsed_turns.reverse();

    let mut nodes: BTreeMap<NodeId, MessageNode> = BTreeMap::new();
    let mut root_ids: Vec<NodeId> = Vec::new();
    let mut active_leaf_id: Option<NodeId> = None;

    for pt in &parsed_turns {
        let resolved_parent = resolve_parent_node_id(
            &nodes,
            pt.parent_cand_id.as_deref(),
            pt.parent_turn_id.as_deref(),
        );

        let mut turn_anchor = resolved_parent.clone();

        if pt.user_text.is_some() || !pt.user_attachments.is_empty() {
            let user_id = pt.turn_id.clone();
            let node = MessageNode {
                id: user_id.clone(),
                parent_id: resolved_parent.clone(),
                children_ids: Vec::new(),
                role: Role::User,
                timestamp: pt.user_timestamp,
                thinking: None,
                content_md: pt.user_text.clone().unwrap_or_default(),
                attachments: pt.user_attachments.clone(),
                widgets: Vec::new(),
                metadata: Value::Null,
            };
            link_node(&mut nodes, &mut root_ids, node);
            turn_anchor = Some(user_id.clone());
            active_leaf_id = Some(user_id);
        }

        if !pt.candidates.is_empty() {
            let mut chosen_in_turn: Option<NodeId> = None;
            for cand in &pt.candidates {
                let mut meta = serde_json::Map::new();
                if let Some(m) = &pt.model_id {
                    meta.insert("model_id".to_string(), Value::String(m.clone()));
                }
                if let Some(m) = &pt.model_name {
                    meta.insert("model_name".to_string(), Value::String(m.clone()));
                }
                if !cand.pending_widgets.is_empty() {
                    let mut pending = serde_json::Map::new();
                    for (sha, html) in &cand.pending_widgets {
                        pending.insert(sha.clone(), Value::String(html.clone()));
                    }
                    meta.insert("_pending_widgets".to_string(), Value::Object(pending));
                }
                for (k, v) in &cand.extra_meta {
                    meta.insert(k.clone(), v.clone());
                }

                let node = MessageNode {
                    id: cand.id.clone(),
                    parent_id: turn_anchor.clone(),
                    children_ids: Vec::new(),
                    role: Role::Assistant,
                    timestamp: cand.timestamp,
                    thinking: cand.thinking.clone(),
                    content_md: cand.content_md.clone(),
                    attachments: cand.attachments.clone(),
                    widgets: cand.widgets.clone(),
                    metadata: if meta.is_empty() {
                        Value::Null
                    } else {
                        Value::Object(meta)
                    },
                };
                link_node(&mut nodes, &mut root_ids, node);

                if pt.selected_cand_id.as_deref() == Some(cand.id.as_str()) {
                    chosen_in_turn = Some(cand.id.clone());
                }
            }

            active_leaf_id = chosen_in_turn.or_else(|| pt.candidates.first().map(|c| c.id.clone()));
        }
    }

    let created_at = nodes
        .values()
        .filter_map(|n| n.timestamp)
        .min()
        .unwrap_or(fallback_now);
    let updated_at = nodes
        .values()
        .filter_map(|n| n.timestamp)
        .max()
        .unwrap_or(fallback_now);

    let model = parsed_turns
        .iter()
        .rev()
        .find_map(|t| t.model_id.clone().or_else(|| t.model_name.clone()));

    let inferred_title = title
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .unwrap_or_else(|| infer_title_from_nodes(&nodes, &root_ids, external_id));

    let clean_ext = external_id.strip_prefix("c_").unwrap_or(external_id);
    let mut doc = ChatDocument {
        schema_version: CURRENT_CHAT_SCHEMA,
        id: format!("gemini_{clean_ext}"),
        external_id: clean_ext.to_string(),
        provider: Provider::Gemini,
        title: inferred_title,
        model,
        created_at,
        updated_at,
        source_url: Some(format!("https://gemini.google.com/app/{clean_ext}")),
        content_hash: String::new(),
        root_ids,
        active_leaf_id,
        nodes,
        metadata: Value::Null,
        unknown_blocks,
    };
    doc.refresh_content_hash()?;
    Ok(doc)
}

/// Parses a full Gemini fixture JSON (such as `extractors/bulk-cdp/fixtures/gemini_*.fixture.json`).
pub fn parse_gemini_fixture_json(
    fixture_json: &str,
    index_map: &GeminiIndexMap,
) -> Result<ChatDocument, CoreError> {
    let fixture: GeminiFixture = serde_json::from_str(fixture_json)?;
    let fallback_now = fixture
        .captured_at
        .as_deref()
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|dt| dt.with_timezone(&Utc))
        .unwrap_or_else(Utc::now);

    let mut frames = Vec::new();
    let mut extra_unknown = Vec::new();
    for cap in &fixture.raw_captures {
        let parsed = parse_batchexecute_response(&cap.raw_text);
        if parsed.is_empty() && !cap.raw_text.trim().is_empty() {
            extra_unknown.push(UnknownBlock {
                context: format!("fixture.rawCapture.{}", cap.rpc_id),
                raw: Value::String(cap.raw_text.chars().take(512).collect()),
            });
        }
        frames.extend(parsed);
    }

    let mut chat_title: Option<String> = None;
    let mut h_payload: Option<Value> = None;

    for frame in &frames {
        match frame.rpc_id.as_str() {
            "MaZiqc" => {
                let (chats, mut unk) = parse_gemini_chat_list(&frame.payload);
                extra_unknown.append(&mut unk);
                let clean_ext = fixture
                    .external_id
                    .strip_prefix("c_")
                    .unwrap_or(&fixture.external_id);
                if let Some(found) = chats.into_iter().find(|c| c.external_id == clean_ext) {
                    chat_title = Some(found.title);
                }
            }
            "hNvQHb" => {
                h_payload = Some(frame.payload.clone());
            }
            other => {
                extra_unknown.push(UnknownBlock {
                    context: format!("batchexecute.rpc.{other}"),
                    raw: frame.payload.clone(),
                });
            }
        }
    }

    let mut doc = match h_payload {
        Some(payload) => parse_gemini_h_nv_q_hb(
            &fixture.external_id,
            chat_title.as_deref(),
            &payload,
            index_map,
            fallback_now,
        )?,
        None => build_empty_chat(
            &fixture.external_id,
            chat_title.as_deref(),
            fallback_now,
            Vec::new(),
        )?,
    };

    doc.unknown_blocks.extend(extra_unknown);

    if let Some(dom) = &fixture.dom_fallback_snapshot {
        attach_dom_fallback_widgets(&mut doc, dom);
    }

    doc.refresh_content_hash()?;
    Ok(doc)
}

fn attach_dom_fallback_widgets(doc: &mut ChatDocument, dom: &GeminiDomFallback) {
    let Some(leaf_id) = doc.active_leaf_id.clone() else {
        return;
    };
    let Some(leaf_node) = doc.nodes.get_mut(&leaf_id) else {
        return;
    };

    for (i, block) in dom.canvas_blocks.iter().enumerate() {
        if let (Some(sha), Some(rel)) = (&block.sha256, &block.relative_path) {
            leaf_node.widgets.push(WidgetRef {
                id: block.id.clone().unwrap_or_else(|| format!("canvas_{i}")),
                sha256: sha.clone(),
                title: block.title.clone(),
                kind: WidgetKind::Canvas,
                relative_path: rel.clone(),
                vendor_hashes: Vec::new(),
            });
        }
    }
    for (i, block) in dom.svg_blocks.iter().enumerate() {
        if let (Some(sha), Some(rel)) = (&block.sha256, &block.relative_path) {
            leaf_node.widgets.push(WidgetRef {
                id: block.id.clone().unwrap_or_else(|| format!("svg_{i}")),
                sha256: sha.clone(),
                title: block.title.clone(),
                kind: WidgetKind::Svg,
                relative_path: rel.clone(),
                vendor_hashes: Vec::new(),
            });
        }
    }
}

fn build_empty_chat(
    external_id: &str,
    title: Option<&str>,
    fallback_now: DateTime<Utc>,
    unknown_blocks: Vec<UnknownBlock>,
) -> Result<ChatDocument, CoreError> {
    let clean_ext = external_id.strip_prefix("c_").unwrap_or(external_id);
    let mut doc = ChatDocument {
        schema_version: CURRENT_CHAT_SCHEMA,
        id: format!("gemini_{clean_ext}"),
        external_id: clean_ext.to_string(),
        provider: Provider::Gemini,
        title: title
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("Gemini Chat {clean_ext}")),
        model: None,
        created_at: fallback_now,
        updated_at: fallback_now,
        source_url: Some(format!("https://gemini.google.com/app/{clean_ext}")),
        content_hash: String::new(),
        root_ids: Vec::new(),
        active_leaf_id: None,
        nodes: BTreeMap::new(),
        metadata: Value::Null,
        unknown_blocks,
    };
    doc.refresh_content_hash()?;
    Ok(doc)
}

fn resolve_parent_node_id(
    nodes: &BTreeMap<NodeId, MessageNode>,
    parent_cand_id: Option<&str>,
    parent_turn_id: Option<&str>,
) -> Option<NodeId> {
    if let Some(cand_id) = parent_cand_id
        && nodes.contains_key(cand_id)
    {
        return Some(cand_id.to_string());
    }
    if let Some(turn_id) = parent_turn_id
        && nodes.contains_key(turn_id)
    {
        return Some(turn_id.to_string());
    }
    None
}

fn link_node(
    nodes: &mut BTreeMap<NodeId, MessageNode>,
    root_ids: &mut Vec<NodeId>,
    node: MessageNode,
) {
    let id = node.id.clone();
    if let Some(parent_id) = &node.parent_id {
        if let Some(parent) = nodes.get_mut(parent_id) {
            if !parent.children_ids.contains(&id) {
                parent.children_ids.push(id.clone());
            }
        } else if !root_ids.contains(&id) {
            root_ids.push(id.clone());
        }
    } else if !root_ids.contains(&id) {
        root_ids.push(id.clone());
    }
    nodes.insert(id, node);
}

fn parse_user_block(
    val: Option<&Value>,
    turn_idx: usize,
    index_map: &GeminiIndexMap,
    unknown_blocks: &mut Vec<UnknownBlock>,
) -> (Option<String>, Vec<AttachmentRef>) {
    let Some(arr) = val.and_then(Value::as_array) else {
        return (None, Vec::new());
    };

    let text = arr
        .get(index_map.user_content_sub_idx)
        .and_then(|sub| match sub {
            Value::Array(items) => items
                .first()
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(ToString::to_string),
            Value::String(s) if !s.trim().is_empty() => Some(s.clone()),
            _ => None,
        });

    let mut attachments = Vec::new();
    if let Some(att_arr) = arr
        .get(index_map.user_attachments_sub_idx)
        .and_then(Value::as_array)
        && !att_arr.is_empty()
    {
        for (a_idx, item) in att_arr.iter().enumerate() {
            if let Some(att) = try_parse_attachment(item, turn_idx, a_idx) {
                attachments.push(att);
            } else if !item.is_null() {
                unknown_blocks.push(UnknownBlock {
                    context: format!("hNvQHb.turn[{turn_idx}].user.attachment[{a_idx}]"),
                    raw: item.clone(),
                });
            }
        }
    }

    // In live Gemini hNvQHb, user attachments also appear inside user[0][4] or other user slots
    // as [null, 1, filename, "https://lh3.googleusercontent.com/gg/..."] or contribution.usercontent.google.com/download
    let mut seen_urls: HashSet<String> = attachments
        .iter()
        .filter(|a| !a.relative_path.is_empty())
        .map(|a| crate::sync::normalize_full_size_media_url(&a.relative_path))
        .collect();
    for (sub_idx, sub_val) in arr.iter().enumerate() {
        if sub_idx == index_map.user_attachments_sub_idx {
            continue;
        }
        collect_gemini_media_attachments(
            sub_val,
            &format!("uatt_{turn_idx}"),
            &mut attachments,
            &mut seen_urls,
        );
    }

    (text, attachments)
}

fn try_parse_attachment(val: &Value, turn_idx: usize, att_idx: usize) -> Option<AttachmentRef> {
    let arr = val.as_array()?;
    let url = arr
        .iter()
        .filter_map(Value::as_str)
        .find(|s| is_gemini_media_url(s))
        .map(ToString::to_string)
        .unwrap_or_default();
    let explicit_mime = arr
        .iter()
        .filter_map(Value::as_str)
        .find(|s| s.contains('/') && !s.starts_with("http"))
        .map(ToString::to_string);
    let filename = extract_filename_from_slice(arr)
        .or_else(|| extract_filename_from_url(&url))
        .or_else(|| {
            if url.is_empty() {
                None
            } else {
                Some(default_filename_for_mime(
                    explicit_mime.as_deref(),
                    &url,
                    att_idx,
                ))
            }
        })?;
    let mime_type = explicit_mime.unwrap_or_else(|| guess_mime_from_filename(&filename, &url));

    Some(AttachmentRef {
        id: format!("att_{turn_idx}_{att_idx}"),
        sha256: String::new(),
        filename,
        mime_type,
        size_bytes: 0,
        relative_path: url,
    })
}

fn is_gemini_media_url(s: &str) -> bool {
    if !s.starts_with("https://") {
        return false;
    }
    let host_part = s.strip_prefix("https://").unwrap_or("");
    let host = host_part.split('/').next().unwrap_or("");
    let is_googleusercontent = host == "googleusercontent.com"
        || host.ends_with(".googleusercontent.com")
        || host == "usercontent.google.com"
        || host.ends_with(".usercontent.google.com");
    let is_other_media = s.starts_with("https://encrypted-tbn0.gstatic.com/images?")
        || s.starts_with("https://storage.googleapis.com/");
    (is_googleusercontent || is_other_media)
        && !s.starts_with("https://lh3.googleusercontent.com/a/")
        && !s.ends_with("=s72-p")
        && !s.ends_with("=s64")
}

fn is_gemini_document_link(s: &str) -> bool {
    s.starts_with("https://drive.google.com/file/d/")
        || s.starts_with("https://docs.google.com/document/d/")
        || s.starts_with("https://docs.google.com/spreadsheets/d/")
        || s.starts_with("https://docs.google.com/presentation/d/")
}

fn extract_filename_from_slice(arr: &[Value]) -> Option<String> {
    arr.iter()
        .filter_map(Value::as_str)
        .find(|s| {
            !s.starts_with("http://")
                && !s.starts_with("https://")
                && !s.contains('/')
                && s.contains('.')
                && s.len() <= 160
        })
        .map(ToString::to_string)
}

fn extract_filename_from_url(url: &str) -> Option<String> {
    let (_, query) = url.split_once('?')?;
    for part in query.split('&') {
        if let Some(raw_name) = part.strip_prefix("filename=") {
            let decoded = percent_decode(raw_name.trim());
            if !decoded.is_empty() && decoded.len() <= 160 {
                return Some(decoded);
            }
        }
    }
    None
}

fn percent_decode(input: &str) -> String {
    let mut bytes = Vec::with_capacity(input.len());
    let raw = input.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%'
            && i + 2 < raw.len()
            && let (Some(hi), Some(lo)) = (hex_val(raw[i + 1]), hex_val(raw[i + 2]))
        {
            bytes.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        if raw[i] == b'+' {
            bytes.push(b' ');
        } else {
            bytes.push(raw[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn default_filename_for_mime(mime: Option<&str>, url: &str, idx: usize) -> String {
    if let Some(m) = mime {
        let lower = m.to_ascii_lowercase();
        if lower == "application/pdf" {
            return format!("document_{idx}.pdf");
        }
        if lower.contains("wordprocessingml") || lower == "application/msword" {
            return format!("document_{idx}.docx");
        }
        if lower.contains("spreadsheetml") || lower == "application/vnd.ms-excel" {
            return format!("spreadsheet_{idx}.xlsx");
        }
        if lower.contains("presentationml") || lower == "application/vnd.ms-powerpoint" {
            return format!("presentation_{idx}.pptx");
        }
        if lower == "text/plain" {
            return format!("document_{idx}.txt");
        }
        if lower == "text/csv" {
            return format!("table_{idx}.csv");
        }
        if lower == "text/markdown" {
            return format!("document_{idx}.md");
        }
    }
    if url.contains("contribution.usercontent.google.com/download")
        || url.contains("usercontent.google.com/download")
        || url.contains("storage.googleapis.com/")
    {
        return format!("attachment_{idx}");
    }
    format!("image_{idx}.jpg")
}

fn collect_image_agent_entries(
    media_slot: &Value,
    out: &mut Vec<AttachmentRef>,
    seen_urls: &mut HashSet<String>,
) {
    let Some(entries) = media_slot
        .as_array()
        .and_then(|arr| arr.get(1))
        .and_then(Value::as_array)
    else {
        return;
    };

    for entry in entries {
        let Some(fields) = entry.as_array() else {
            continue;
        };
        let tag = fields
            .get(7)
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(Value::as_str)
            .and_then(|s| s.strip_prefix("http://googleusercontent.com/"))
            .filter(|s| s.starts_with("image_agent_tag_") || s.starts_with("lmdx_image/"));

        let thumb_url = fields
            .get(3)
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(Value::as_str)
            .or_else(|| {
                fields
                    .first()
                    .and_then(Value::as_array)
                    .and_then(|a| a.first())
                    .and_then(Value::as_array)
                    .and_then(|a| a.first())
                    .and_then(Value::as_str)
            });

        if let (Some(tag_id), Some(url)) = (tag, thumb_url)
            && (url.starts_with("https://") || url.starts_with("http://"))
            && seen_urls.insert(crate::sync::normalize_full_size_media_url(url))
        {
            out.push(AttachmentRef {
                id: tag_id.to_string(),
                sha256: String::new(),
                filename: format!("{tag_id}.jpg"),
                mime_type: "image/jpeg".to_string(),
                size_bytes: 0,
                relative_path: url.to_string(),
            });
        }
    }
}

fn is_valid_mime_type(s: &str) -> bool {
    if s.is_empty() || s.len() > 100 || s.starts_with('$') || s.contains(' ') {
        return false;
    }
    let Some((kind, sub)) = s.split_once('/') else {
        return false;
    };
    if sub.contains('/') || sub.is_empty() {
        return false;
    }
    let valid_kind = matches!(
        kind,
        "image" | "audio" | "video" | "text" | "application" | "font" | "model" | "multipart"
    );
    valid_kind
        && sub
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'+' | b'-'))
}

fn guess_mime_from_filename(filename: &str, url: &str) -> String {
    let lower = filename.to_ascii_lowercase();
    let ext = lower.rsplit('.').next().unwrap_or("");
    match ext {
        "png" => return "image/png".to_string(),
        "webp" => return "image/webp".to_string(),
        "gif" => return "image/gif".to_string(),
        "jpg" | "jpeg" => return "image/jpeg".to_string(),
        "svg" => return "image/svg+xml".to_string(),
        "pdf" => return "application/pdf".to_string(),
        "docx" => {
            return "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
                .to_string()
        }
        "doc" => return "application/msword".to_string(),
        "xlsx" => {
            return "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet".to_string()
        }
        "xls" => return "application/vnd.ms-excel".to_string(),
        "pptx" => {
            return "application/vnd.openxmlformats-officedocument.presentationml.presentation"
                .to_string()
        }
        "ppt" => return "application/vnd.ms-powerpoint".to_string(),
        "odt" => return "application/vnd.oasis.opendocument.text".to_string(),
        "ods" => return "application/vnd.oasis.opendocument.spreadsheet".to_string(),
        "odp" => return "application/vnd.oasis.opendocument.presentation".to_string(),
        "txt" | "log" | "py" | "rs" | "js" | "ts" | "tsx" | "jsx" | "c" | "cpp" | "h"
        | "java" | "go" | "rb" | "sh" | "yaml" | "yml" | "toml" | "ini" | "sql" => {
            return "text/plain".to_string()
        }
        "md" | "markdown" => return "text/markdown".to_string(),
        "csv" => return "text/csv".to_string(),
        "tsv" => return "text/tab-separated-values".to_string(),
        "json" => return "application/json".to_string(),
        "xml" => return "application/xml".to_string(),
        "html" | "htm" => return "text/html".to_string(),
        "rtf" => return "application/rtf".to_string(),
        "epub" => return "application/epub+zip".to_string(),
        "zip" => return "application/zip".to_string(),
        "gz" | "tgz" => return "application/gzip".to_string(),
        "tar" => return "application/x-tar".to_string(),
        "mp3" => return "audio/mpeg".to_string(),
        "m4a" => return "audio/mp4".to_string(),
        "aac" => return "audio/aac".to_string(),
        "ogg" | "opus" => return "audio/ogg".to_string(),
        "flac" => return "audio/flac".to_string(),
        "wav" => return "audio/wav".to_string(),
        "mp4" => return "video/mp4".to_string(),
        "webm" => return "video/webm".to_string(),
        _ => {}
    }

    if url.contains("=m140") || url.contains("=m139") || url.contains("=m141") {
        return "audio/mp4".to_string();
    }
    if url.contains("=m18") || url.contains("=m22") || url.contains("=m37") {
        return "video/mp4".to_string();
    }

    if url.starts_with("https://lh3.googleusercontent.com/")
        || url.starts_with("https://lh4.googleusercontent.com/")
        || url.starts_with("https://lh5.googleusercontent.com/")
        || url.starts_with("https://lh6.googleusercontent.com/")
        || url.starts_with("https://encrypted-tbn0.gstatic.com/images?")
    {
        "image/jpeg".to_string()
    } else {
        "application/octet-stream".to_string()
    }
}

fn collect_gemini_media_attachments(
    val: &Value,
    id_prefix: &str,
    out: &mut Vec<AttachmentRef>,
    seen_urls: &mut HashSet<String>,
) {
    collect_gemini_media_attachments_with_parent(val, None, id_prefix, out, seen_urls);
}

fn collect_gemini_media_attachments_with_parent(
    val: &Value,
    parent_arr: Option<&[Value]>,
    id_prefix: &str,
    out: &mut Vec<AttachmentRef>,
    seen_urls: &mut HashSet<String>,
) {
    match val {
        Value::Array(arr) => {
            if let Some(url) = arr
                .iter()
                .filter_map(Value::as_str)
                .find(|s| is_gemini_media_url(s) || is_gemini_document_link(s))
            {
                if seen_urls.insert(crate::sync::normalize_full_size_media_url(url)) {
                    let idx = out.len();
                    let explicit_mime = arr
                        .iter()
                        .filter_map(Value::as_str)
                        .find(|s| is_valid_mime_type(s))
                        .or_else(|| {
                            parent_arr.and_then(|p| {
                                p.iter()
                                    .filter_map(Value::as_str)
                                    .find(|s| is_valid_mime_type(s))
                            })
                        })
                        .map(ToString::to_string);
                    let filename = extract_filename_from_slice(arr)
                        .or_else(|| parent_arr.and_then(extract_filename_from_slice))
                        .or_else(|| extract_filename_from_url(url))
                        .unwrap_or_else(|| {
                            default_filename_for_mime(explicit_mime.as_deref(), url, idx)
                        });
                    let mime_type =
                        explicit_mime.unwrap_or_else(|| guess_mime_from_filename(&filename, url));
                    if mime_type == "application/protobuf"
                        || mime_type == "application/x-protobuf"
                        || filename.ends_with(".pb")
                    {
                        return;
                    }
                    // Skip duplicate signed URLs for the same generated `watermarked_img_*`
                    // (Gemini often repeats the same generated image in both `cand[12][2]` and `cand[12][7]`).
                    if filename.starts_with("watermarked_img_")
                        && out.iter().any(|existing| existing.filename == filename)
                    {
                        return;
                    }
                    out.push(AttachmentRef {
                        id: format!("{id_prefix}_{idx}"),
                        sha256: String::new(),
                        filename,
                        mime_type,
                        size_bytes: 0,
                        relative_path: url.to_string(),
                    });
                }
                return;
            }
            for child in arr {
                if child.is_array() || child.is_object() {
                    collect_gemini_media_attachments_with_parent(
                        child,
                        Some(arr),
                        id_prefix,
                        out,
                        seen_urls,
                    );
                }
            }
        }
        Value::Object(map) => {
            for v in map.values() {
                collect_gemini_media_attachments_with_parent(
                    v,
                    parent_arr,
                    id_prefix,
                    out,
                    seen_urls,
                );
            }
        }
        _ => {}
    }
}

fn extract_immersive_chip_markers(md: &str) -> Vec<String> {
    let mut ids = Vec::new();
    for line in md.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("http://googleusercontent.com/immersive_entry_chip/")
        {
            let id = rest.trim().to_string();
            if !id.is_empty() && !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    ids
}

fn collect_immersive_html_widgets(
    cand: &[Value],
    index_map: &GeminiIndexMap,
    turn_idx: usize,
    c_idx: usize,
    widgets: &mut Vec<WidgetRef>,
    pending_widgets: &mut Vec<(String, String)>,
) {
    let mut seen_sha = HashSet::new();
    for (slot_idx, slot_val) in cand.iter().enumerate() {
        if slot_idx == index_map.cand_id_idx
            || slot_idx == index_map.cand_content_idx
            || slot_idx == index_map.cand_thinking_idx
        {
            continue;
        }
        scan_value_for_html_widgets(
            slot_val,
            turn_idx,
            c_idx,
            widgets,
            pending_widgets,
            &mut seen_sha,
        );
    }
}

fn scan_value_for_html_widgets(
    val: &Value,
    turn_idx: usize,
    c_idx: usize,
    widgets: &mut Vec<WidgetRef>,
    pending_widgets: &mut Vec<(String, String)>,
    seen_sha: &mut HashSet<String>,
) {
    match val {
        Value::Array(arr) => {
            // Live Gemini cand[30][0] shape:
            // [widget_id ("...html"), null, title, ..., filename ("ege_inf_cards.html"), ..., [null, 1, "<!DOCTYPE html>..."]]
            // Prefer descending into child arrays that carry the HTML so we capture the record's own id/title.
            let child_has_html = arr
                .iter()
                .any(|c| c.as_array().is_some_and(|sub| find_html_document_string(sub).is_some()));
            let has_record_id = arr.first().is_some_and(|v| v.is_string());
            if !has_record_id && child_has_html {
                for child in arr {
                    if child.is_array() || child.is_object() {
                        scan_value_for_html_widgets(
                            child,
                            turn_idx,
                            c_idx,
                            widgets,
                            pending_widgets,
                            seen_sha,
                        );
                    }
                }
                return;
            }
            if let Some(html) = find_html_document_string(arr) {
                let sha = hex::encode(Sha256::digest(html.as_bytes()));
                if seen_sha.insert(sha.clone()) {
                    let idx = widgets.len();
                    let widget_id = arr
                        .first()
                        .and_then(|v| {
                            v.as_str().or_else(|| {
                                v.as_array()
                                    .and_then(|a| a.first())
                                    .and_then(Value::as_str)
                            })
                        })
                        .and_then(|s| {
                            let trimmed = s.trim();
                            if trimmed.is_empty() || trimmed.len() > 160 {
                                None
                            } else if let Some(ve) = trimmed
                                .strip_prefix("http://googleusercontent.com/")
                                .or_else(|| trimmed.strip_prefix("https://googleusercontent.com/"))
                                .filter(|rest| rest.starts_with("visual_element_"))
                            {
                                Some(ve.to_string())
                            } else if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
                                None
                            } else {
                                Some(trimmed.to_string())
                            }
                        })
                        .unwrap_or_else(|| format!("canvas_{turn_idx}_{c_idx}_{idx}"));
                    let title = arr
                        .get(2)
                        .and_then(Value::as_str)
                        .filter(|s| is_sane_widget_title(s))
                        .or_else(|| {
                            arr.get(9)
                                .and_then(Value::as_str)
                                .filter(|s| is_sane_widget_title(s))
                        })
                        .map(|s| s.trim().to_string())
                        .or_else(|| extract_html_title(&html));
                    widgets.push(WidgetRef {
                        id: widget_id,
                        sha256: sha.clone(),
                        title,
                        kind: WidgetKind::Canvas,
                        relative_path: format!("widgets/{sha}.html"),
                        vendor_hashes: Vec::new(),
                    });
                    pending_widgets.push((sha, html));
                }
                return;
            }
            for child in arr {
                if child.is_array() || child.is_object() {
                    scan_value_for_html_widgets(
                        child,
                        turn_idx,
                        c_idx,
                        widgets,
                        pending_widgets,
                        seen_sha,
                    );
                }
            }
        }
        Value::Object(map) => {
            for v in map.values() {
                scan_value_for_html_widgets(v, turn_idx, c_idx, widgets, pending_widgets, seen_sha);
            }
        }
        _ => {}
    }
}

fn is_sane_widget_title(s: &str) -> bool {
    let trimmed = s.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 200 {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    !lower.starts_with("<!doctype")
        && !lower.starts_with("<html")
        && !lower.contains("<head")
        && !lower.contains("<style")
        && !lower.contains("<script")
        && !lower.contains('\n')
}

fn extract_html_title(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let start = lower.find("<title")?;
    let after_open = html[start..].find('>')? + start + 1;
    let end = lower[after_open..].find("</title>")? + after_open;
    let raw = html[after_open..end].trim();
    if raw.is_empty() {
        return None;
    }
    // Strip any inline tags like <b>...</b>
    let mut cleaned = String::with_capacity(raw.len());
    let mut in_tag = false;
    for ch in raw.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => cleaned.push(ch),
            _ => {}
        }
    }
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn unwrap_html_code_fence(s: &str) -> Option<String> {
    let trimmed = s.trim();
    if looks_like_html_document(trimmed) {
        return Some(trimmed.to_string());
    }
    let after_open = trimmed
        .strip_prefix("```html")
        .or_else(|| trimmed.strip_prefix("```HTML"))
        .or_else(|| trimmed.strip_prefix("```htm"))
        .or_else(|| trimmed.strip_prefix("```"))?;
    let body = after_open.trim_start_matches([' ', '\t']);
    let body = body
        .strip_prefix("\r\n")
        .or_else(|| body.strip_prefix('\n'))
        .unwrap_or(body);
    let inner = body
        .trim_end()
        .strip_suffix("```")
        .unwrap_or(body)
        .trim();
    if looks_like_html_document(inner) {
        Some(inner.to_string())
    } else {
        None
    }
}

fn find_html_document_string(arr: &[Value]) -> Option<String> {
    for item in arr {
        match item {
            Value::String(s) => {
                if let Some(html) = unwrap_html_code_fence(s) {
                    return Some(html);
                }
            }
            Value::Array(sub) => {
                for sub_item in sub {
                    if let Some(s) = sub_item.as_str()
                        && let Some(html) = unwrap_html_code_fence(s)
                    {
                        return Some(html);
                    }
                }
            }
            _ => {}
        }
    }
    None
}

fn looks_like_html_document(s: &str) -> bool {
    let trimmed = s.trim_start().to_ascii_lowercase();
    (trimmed.starts_with("<!doctype html") || trimmed.starts_with("<html")) && s.len() >= 64
}

fn collect_immersive_entry_chips(
    cand: &[Value],
    index_map: &GeminiIndexMap,
    chip_ids: &[String],
    turn_idx: usize,
    c_idx: usize,
    out: &mut Vec<AttachmentRef>,
    seen_urls: &mut HashSet<String>,
    cand_widgets: &[WidgetRef],
) {
    let mut chips_found = Vec::new();
    for (slot_idx, slot_val) in cand.iter().enumerate() {
        if slot_idx == index_map.cand_id_idx
            || slot_idx == index_map.cand_content_idx
            || slot_idx == index_map.cand_thinking_idx
        {
            continue;
        }
        scan_value_for_immersive_chips(slot_val, chip_ids, &mut chips_found);
    }

    for (idx, chip) in chips_found.into_iter().enumerate() {
        let filename = ensure_extension_for_mime(&chip.title, &chip.mime_type);
        if let Some(url) = chip.url {
            let norm = crate::sync::normalize_full_size_media_url(&url);
            if seen_urls.insert(norm.clone()) {
                out.push(AttachmentRef {
                    id: format!("chip_{turn_idx}_{c_idx}_{idx}"),
                    sha256: String::new(),
                    filename,
                    mime_type: chip.mime_type,
                    size_bytes: 0,
                    relative_path: url,
                });
            } else if let Some(existing) = out
                .iter_mut()
                .find(|a| crate::sync::normalize_full_size_media_url(&a.relative_path) == norm)
                && (crate::sync::is_synthetic_image_filename(&existing.filename)
                    || existing.filename.starts_with("attachment_")
                    || existing.filename.starts_with("document_"))
            {
                existing.filename = filename;
                if existing.mime_type == "application/octet-stream" {
                    existing.mime_type = chip.mime_type;
                }
            }
        } else {
            let matches_widget = cand_widgets
                .iter()
                .any(|w| w.title.as_deref() == Some(chip.title.as_str()));
            let already_has = matches_widget
                || out
                    .iter()
                    .any(|a| a.filename == filename && a.mime_type == chip.mime_type);
            if !already_has {
                out.push(AttachmentRef {
                    id: format!("chip_{turn_idx}_{c_idx}_{idx}"),
                    sha256: String::new(),
                    filename,
                    mime_type: chip.mime_type,
                    size_bytes: 0,
                    relative_path: String::new(),
                });
            }
        }
    }
}

struct ExtractedImmersiveChip {
    title: String,
    mime_type: String,
    url: Option<String>,
}

fn scan_value_for_immersive_chips(
    val: &Value,
    chip_ids: &[String],
    out: &mut Vec<ExtractedImmersiveChip>,
) {
    match val {
        Value::Array(arr) => {
            let has_chip_marker = arr.iter().any(|item| {
                item.as_str().is_some_and(|s| {
                    s.starts_with("http://googleusercontent.com/immersive_entry_chip/")
                        || s.contains("immersive_entry_chip")
                        || chip_ids
                            .iter()
                            .any(|cid| cid.len() >= 4 && s == cid.as_str())
                })
            });
            let has_doc_mime = arr.iter().any(|item| {
                item.as_str().is_some_and(|s| {
                    s == "application/pdf"
                        || s.starts_with("application/vnd.openxmlformats-officedocument.")
                        || s == "application/msword"
                        || s == "application/vnd.ms-excel"
                        || s == "application/vnd.ms-powerpoint"
                })
            });

            if has_chip_marker || (has_doc_mime && !chip_ids.is_empty()) {
                let mut strings = Vec::new();
                collect_shallow_strings(arr, &mut strings);

                let url = strings
                    .iter()
                    .find(|s| is_gemini_media_url(s) || is_gemini_document_link(s))
                    .cloned();
                let explicit_mime = strings
                    .iter()
                    .find(|s| is_valid_mime_type(s))
                    .cloned();
                let title = strings
                    .iter()
                    .filter(|s| {
                        !s.starts_with("http://")
                            && !s.starts_with("https://")
                            && !s.starts_with("r_")
                            && !s.starts_with("rc_")
                            && !s.starts_with("c_")
                            && !s.contains("immersive_entry_chip")
                            && !chip_ids.iter().any(|cid| cid == *s)
                            && explicit_mime.as_deref() != Some(s.as_str())
                            && s.chars().count() >= 2
                            && s.chars().count() <= 200
                    })
                    .max_by_key(|s| (s.contains(' '), s.len()))
                    .cloned();

                if let Some(title) = title {
                    let mime_type = explicit_mime.unwrap_or_else(|| {
                        let guessed = guess_mime_from_filename(&title, url.as_deref().unwrap_or(""));
                        if guessed == "application/octet-stream"
                            && (has_chip_marker || title.to_ascii_lowercase().contains("pdf"))
                        {
                            "application/pdf".to_string()
                        } else {
                            guessed
                        }
                    });
                    out.push(ExtractedImmersiveChip {
                        title,
                        mime_type,
                        url,
                    });
                    return;
                }
            }

            for child in arr {
                if child.is_array() || child.is_object() {
                    scan_value_for_immersive_chips(child, chip_ids, out);
                }
            }
        }
        Value::Object(map) => {
            for v in map.values() {
                scan_value_for_immersive_chips(v, chip_ids, out);
            }
        }
        _ => {}
    }
}

fn collect_shallow_strings(arr: &[Value], out: &mut Vec<String>) {
    for item in arr {
        match item {
            Value::String(s) if !s.trim().is_empty() => {
                out.push(s.trim().to_string());
            }
            Value::Array(sub) => {
                for sub_item in sub {
                    if let Some(s) = sub_item.as_str()
                        && !s.trim().is_empty()
                    {
                        out.push(s.trim().to_string());
                    }
                }
            }
            _ => {}
        }
    }
}

fn ensure_extension_for_mime(title: &str, mime: &str) -> String {
    let lower = title.to_ascii_lowercase();
    let ext = match mime {
        "application/pdf" => Some("pdf"),
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => Some("docx"),
        "application/msword" => Some("doc"),
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => Some("xlsx"),
        "application/vnd.ms-excel" => Some("xls"),
        "application/vnd.openxmlformats-officedocument.presentationml.presentation" => Some("pptx"),
        "application/vnd.ms-powerpoint" => Some("ppt"),
        "text/plain" => Some("txt"),
        "text/csv" => Some("csv"),
        "text/markdown" => Some("md"),
        _ => None,
    };
    if let Some(ext) = ext
        && !lower.ends_with(&format!(".{ext}"))
    {
        return format!("{title}.{ext}");
    }
    title.to_string()
}

fn clean_gemini_internal_markers(md: &str) -> String {
    let mut kept = Vec::new();
    for line in md.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("[file-tag:") && trimmed.ends_with(']') {
            continue;
        }
        let rest = trimmed
            .strip_prefix("http://googleusercontent.com/")
            .or_else(|| trimmed.strip_prefix("https://googleusercontent.com/"));
        let is_marker = rest.is_some_and(|r| {
            r.starts_with("image_generation_content/")
                || r.starts_with("image_collection/")
                || r.starts_with("map_content/")
                || r.starts_with("youtube_content/")
                || r.starts_with("deep_research_confirmation_content/")
                || r.starts_with("action_card_content/")
                || r.starts_with("audio_gen_chip/")
                || r.starts_with("generated_music_content/")
                || r.starts_with("generated_video_content/")
                || r.starts_with("image_agent_tag_")
                || r.starts_with("lmdx_image/")
                || r.starts_with("file_content/")
        });
        if !is_marker {
            kept.push(line);
        }
    }
    kept.join("\n").trim().to_string()
}

/// Reads a field from `cand[12]` whether Gemini serialized it as a dense positional array
/// (`cand[12][56]`) or as a sparse protobuf extension map (`cand[12][0]["56"]`).
fn find_slot12_field<'a>(cand: &'a [Value], field_num: usize) -> Vec<(&'a Value, Option<&'a serde_json::Map<String, Value>>)> {
    let mut hits = Vec::new();
    let Some(slot12) = cand.get(12).and_then(Value::as_array) else {
        return hits;
    };
    let key = field_num.to_string();
    if let Some(val) = slot12.get(field_num)
        && !val.is_null()
    {
        hits.push((val, None));
    }
    for entry in slot12 {
        if let Some(obj) = entry.as_object()
            && let Some(val) = obj.get(&key)
            && !val.is_null()
        {
            hits.push((val, Some(obj)));
        }
    }
    hits
}

/// Extracts Gemini Audio Overview cards (`cand[12][0]["35"]` or `cand[12][35]` containing `"audio_gen"` + `"124"`).
/// Ensures the attachment uses the real MIME type and prefers the direct download URL.
fn extract_audio_overviews(
    cand: &[Value],
    turn_idx: usize,
    c_idx: usize,
    out_attachments: &mut Vec<AttachmentRef>,
    seen_urls: &mut HashSet<String>,
) -> Vec<Value> {
    let mut results = Vec::new();
    for (cards_val, _) in find_slot12_field(cand, 35) {
        let Some(cards) = cards_val.as_array() else {
            continue;
        };
        for card_val in cards {
            let Some(card) = card_val.as_array() else {
                continue;
            };
            let header = card.first().and_then(Value::as_array);
            let is_audio_gen = header.is_some_and(|h| {
                let is_action = h
                    .first()
                    .and_then(Value::as_str)
                    .is_some_and(|s| s.contains("action_card_content/"));
                let has_kind = h
                    .get(6)
                    .and_then(Value::as_array)
                    .and_then(|k| k.get(3))
                    .and_then(Value::as_str)
                    .is_some_and(|k| k == "audio_gen");
                is_action && has_kind
            });
            let Some(payload_124) = card
                .get(1)
                .and_then(Value::as_object)
                .and_then(|m| m.get("124"))
                .and_then(Value::as_array)
            else {
                continue;
            };
            if !is_audio_gen {
                continue;
            }
            let file_info = payload_124.get(1).and_then(Value::as_array);
            let filename = file_info
                .and_then(|f| f.get(2))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("audio_overview.mp3")
                .to_string();
            let urls: Vec<&str> = file_info
                .and_then(|f| f.get(7))
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .filter(|s| s.starts_with("https://"))
                        .collect()
                })
                .unwrap_or_default();
            for u in &urls {
                seen_urls.insert(crate::sync::normalize_full_size_media_url(u));
            }
            let download_url = urls
                .iter()
                .copied()
                .find(|u| u.contains("contribution.usercontent.google.com/download"))
                .or_else(|| urls.first().copied());
            let stream_url = urls
                .iter()
                .copied()
                .find(|u| u.contains("lh3.googleusercontent.com/") || u.contains("=m140"))
                .or_else(|| urls.first().copied());
            let explicit_mime = file_info
                .and_then(|f| f.get(11))
                .and_then(Value::as_str)
                .filter(|s| is_valid_mime_type(s));
            let chosen_url = download_url.or(stream_url).unwrap_or("");
            let mime_type = explicit_mime
                .map(ToString::to_string)
                .unwrap_or_else(|| {
                    let guessed = guess_mime_from_filename(&filename, chosen_url);
                    if guessed.starts_with("audio/") {
                        guessed
                    } else {
                        "audio/mpeg".to_string()
                    }
                });
            let duration_secs = file_info
                .and_then(|f| f.get(16))
                .and_then(Value::as_array)
                .and_then(|d| d.first())
                .and_then(Value::as_array)
                .and_then(|pair| {
                    let secs = pair.first()?.as_f64()?;
                    let nanos = pair.get(1).and_then(Value::as_f64).unwrap_or(0.0);
                    if secs >= 0.0 {
                        Some(secs + nanos / 1_000_000_000.0)
                    } else {
                        None
                    }
                });
            let subtitle = payload_124
                .get(2)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);
            let title = payload_124
                .get(4)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);

            let att_id = if !chosen_url.is_empty() {
                let norm = crate::sync::normalize_full_size_media_url(chosen_url);
                if let Some(existing) = out_attachments
                    .iter_mut()
                    .find(|a| crate::sync::normalize_full_size_media_url(&a.relative_path) == norm)
                {
                    existing.filename = filename.clone();
                    existing.mime_type = mime_type.clone();
                    existing.relative_path = chosen_url.to_string();
                    Some(existing.id.clone())
                } else {
                    let idx = out_attachments.len();
                    let id = format!("audio_ov_{turn_idx}_{c_idx}_{idx}");
                    seen_urls.insert(norm);
                    out_attachments.push(AttachmentRef {
                        id: id.clone(),
                        sha256: String::new(),
                        filename: filename.clone(),
                        mime_type: mime_type.clone(),
                        size_bytes: 0,
                        relative_path: chosen_url.to_string(),
                    });
                    Some(id)
                }
            } else {
                None
            };

            let mut item = serde_json::Map::new();
            item.insert(
                "title".to_string(),
                Value::String(title.unwrap_or_else(|| "Аудиопересказ".to_string())),
            );
            item.insert(
                "subtitle".to_string(),
                Value::String(
                    subtitle.unwrap_or_else(|| "Аудиопересказ, сгенерированный Gemini".to_string()),
                ),
            );
            item.insert("filename".to_string(), Value::String(filename));
            item.insert("mime_type".to_string(), Value::String(mime_type));
            if let Some(dur) = duration_secs {
                item.insert("duration_secs".to_string(), json!(dur));
            }
            if let Some(id) = att_id {
                item.insert("attachment_id".to_string(), Value::String(id));
            }
            if let Some(u) = download_url {
                item.insert("download_url".to_string(), Value::String(u.to_string()));
            }
            if let Some(u) = stream_url {
                item.insert("stream_url".to_string(), Value::String(u.to_string()));
            }
            results.push(Value::Object(item));
        }
    }
    results
}

/// Extracts Gemini Deep Research confirmation plan widget (`cand[12][0]["56"]` or `cand[12][56]`).
fn extract_deep_research_plan(cand: &[Value], raw_content_md: &str) -> Option<Value> {
    let slot12 = cand.get(12).and_then(Value::as_array);
    for (plan_val, obj_opt) in find_slot12_field(cand, 56) {
        let Some(plan) = plan_val.as_array() else {
            continue;
        };
        let has_marker = plan
            .get(4)
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(Value::as_str)
            .is_some_and(|s| s.contains("deep_research_confirmation_content/"))
            || raw_content_md.contains("deep_research_confirmation_content/");
        if !has_marker {
            continue;
        }
        let Some(title) = plan.first().and_then(Value::as_str).map(str::trim) else {
            continue;
        };
        let Some(raw_steps) = plan.get(1).and_then(Value::as_array) else {
            continue;
        };
        let mut steps = Vec::new();
        for st in raw_steps {
            let Some(st_arr) = st.as_array() else {
                continue;
            };
            let icon_code = st_arr.first().and_then(Value::as_i64).unwrap_or(0);
            let icon = match icon_code {
                1 => "research",
                2 => "analyze",
                3 => "report",
                _ => "step",
            };
            let Some(step_title) = st_arr.get(1).and_then(Value::as_str).map(str::trim) else {
                continue;
            };
            let description = st_arr
                .get(2)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let mut step_obj = serde_json::Map::new();
            step_obj.insert("icon".to_string(), Value::String(icon.to_string()));
            step_obj.insert("title".to_string(), Value::String(step_title.to_string()));
            if let Some(d) = description {
                step_obj.insert("description".to_string(), Value::String(d.to_string()));
            }
            steps.push(Value::Object(step_obj));
        }
        if steps.is_empty() {
            continue;
        }
        let time_estimate = plan
            .get(2)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let confirm_label = plan
            .get(3)
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let edit_arr = plan.get(5).and_then(Value::as_array);
        let edit_label = edit_arr
            .and_then(|a| a.first())
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let edit_tooltip = edit_arr
            .and_then(|a| a.get(1))
            .and_then(Value::as_array)
            .and_then(|a| a.get(3))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let status_code = obj_opt
            .and_then(|o| o.get("70"))
            .or_else(|| slot12.and_then(|s| s.get(70)))
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let status = match status_code {
            2 => "finished",
            1 => "running",
            _ => "pending",
        };
        let mut out = serde_json::Map::new();
        out.insert("title".to_string(), Value::String(title.to_string()));
        out.insert("steps".to_string(), Value::Array(steps));
        if let Some(t) = time_estimate {
            out.insert("time_estimate".to_string(), Value::String(t.to_string()));
        }
        if let Some(c) = confirm_label {
            out.insert("confirm_label".to_string(), Value::String(c.to_string()));
        }
        if let Some(e) = edit_label {
            out.insert("edit_label".to_string(), Value::String(e.to_string()));
        }
        if let Some(tip) = edit_tooltip {
            out.insert("edit_tooltip".to_string(), Value::String(tip.to_string()));
        }
        out.insert("status".to_string(), Value::String(status.to_string()));
        return Some(Value::Object(out));
    }
    None
}

/// Extracts Gemini Deep Research report card (`immersive_entry_chip` + `cand[30][0]` markdown & citations).
fn extract_deep_research_report(
    cand: &[Value],
    raw_content_md: &str,
    cand_widgets: &[WidgetRef],
) -> Option<Value> {
    if !raw_content_md.contains("immersive_entry_chip/") {
        return None;
    }
    let mut chip_id: Option<String> = None;
    let mut chip_title: Option<String> = None;
    let mut chip_ts: Option<DateTime<Utc>> = None;
    let mut chip_kind: Option<i64> = None;

    for (chips_val, _) in find_slot12_field(cand, 56) {
        let Some(chips) = chips_val.as_array() else {
            continue;
        };
        for c_val in chips {
            let Some(c) = c_val.as_array() else {
                continue;
            };
            let has_marker = c
                .first()
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .and_then(Value::as_str)
                .is_some_and(|s| s.contains("immersive_entry_chip/"));
            if !has_marker {
                continue;
            }
            chip_id = c
                .get(1)
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(ToString::to_string);
            chip_title = c
                .get(3)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);
            chip_ts = c.get(5).and_then(parse_gemini_timestamp);
            chip_kind = c.get(7).and_then(Value::as_i64);
            if chip_id.is_some() {
                break;
            }
        }
        if chip_id.is_some() {
            break;
        }
    }

    let im_entry = cand.get(30).and_then(Value::as_array).and_then(|arr| {
        if let Some(cid) = &chip_id {
            arr.iter()
                .find(|e| e.as_array().and_then(|a| a.first()).and_then(Value::as_str) == Some(cid.as_str()))
                .or_else(|| arr.first())
        } else {
            arr.first()
        }
    })?.as_array()?;

    let report_md = im_entry
        .get(4)
        .and_then(Value::as_str)
        .filter(|s| s.trim().len() >= 200)?;

    // Ensure it really is a prose/markdown report (not raw/fenced HTML Canvas app or fenced quiz)
    if unwrap_html_code_fence(report_md).is_some() {
        return None;
    }
    let lower_start = report_md.trim_start().to_ascii_lowercase();
    if lower_start.starts_with("<!doctype html")
        || lower_start.starts_with("<html")
        || lower_start.starts_with("```quiz")
    {
        return None;
    }

    let id = chip_id
        .or_else(|| im_entry.first().and_then(Value::as_str).map(ToString::to_string))
        .unwrap_or_else(|| "deep_research_report".to_string());
    let title = chip_title
        .or_else(|| {
            im_entry
                .get(2)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
        })
        .unwrap_or_else(|| "Отчёт Deep Research".to_string());

    let mut sources = Vec::new();
    let mut seen_src_urls = HashSet::new();
    let mut seen_src_indices = HashSet::new();
    if let Some(cite_root) = im_entry.get(5) {
        collect_report_sources(
            cite_root,
            &mut sources,
            &mut seen_src_urls,
            &mut seen_src_indices,
        );
    }
    sources.sort_by_key(|v| {
        v.get("index")
            .and_then(Value::as_u64)
            .unwrap_or(u64::MAX)
    });

    // Reject non-DR artifacts (Canvas cheat-sheets, markdown docs with 0 sources and wrong kind)
    let entry_kind = im_entry.get(10).and_then(Value::as_i64);
    let has_dr_signal = chip_kind == Some(3)
        || entry_kind == Some(3)
        || !sources.is_empty()
        || report_md.contains("[cite:");
    if !has_dr_signal {
        return None;
    }

    let mut unused_sources = Vec::new();
    let mut seen_unused_urls = seen_src_urls.clone();
    if let Some(slot12_57) = cand
        .get(12)
        .and_then(Value::as_array)
        .and_then(|s12| s12.get(57))
    {
        collect_unused_report_sources(slot12_57, &mut unused_sources, &mut seen_unused_urls);
    }

    let mut visual_elements = Vec::new();
    let mut seen_ve = HashSet::new();
    if let Some(blocks_root) = im_entry.get(8) {
        collect_report_visual_elements(blocks_root, cand_widgets, &mut visual_elements, &mut seen_ve);
    }
    if let Some(cite_root) = im_entry.get(5) {
        collect_report_visual_elements(cite_root, cand_widgets, &mut visual_elements, &mut seen_ve);
    }

    let widget_ids: Vec<Value> = cand_widgets
        .iter()
        .map(|w| Value::String(w.id.clone()))
        .collect();

    let mut out = serde_json::Map::new();
    out.insert("id".to_string(), Value::String(id));
    out.insert("title".to_string(), Value::String(title));
    if let Some(ts) = chip_ts {
        out.insert("timestamp".to_string(), Value::String(ts.to_rfc3339()));
    }
    out.insert("content_md".to_string(), Value::String(report_md.to_string()));
    if !sources.is_empty() {
        out.insert("sources".to_string(), Value::Array(sources));
    }
    if !unused_sources.is_empty() {
        out.insert("unused_sources".to_string(), Value::Array(unused_sources));
    }
    if !visual_elements.is_empty() {
        out.insert("visual_elements".to_string(), Value::Array(visual_elements));
    }
    if !widget_ids.is_empty() {
        out.insert("widget_ids".to_string(), Value::Array(widget_ids));
    }
    Some(Value::Object(out))
}

fn host_from_url_str(url: &str) -> String {
    let without_scheme = url
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(url);
    let host_port = without_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or(without_scheme);
    host_port
        .strip_prefix("www.")
        .unwrap_or(host_port)
        .to_string()
}

fn strip_simple_html_tags(raw: &str) -> String {
    let mut cleaned = String::with_capacity(raw.len());
    let mut in_tag = false;
    for ch in raw.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => cleaned.push(ch),
            _ => {}
        }
    }
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn collect_report_sources(
    val: &Value,
    out: &mut Vec<Value>,
    seen_urls: &mut HashSet<String>,
    seen_indices: &mut HashSet<u64>,
) {
    match val {
        Value::Array(arr) => {
            // Web citation tuple shape: [[favicon_url, url, title_or_null, null, null, highlight_url], cite_index, ...]
            if let (Some(inner), Some(idx)) = (
                arr.first().and_then(Value::as_array),
                arr.get(1).and_then(Value::as_u64),
            ) && let Some(url) = inner
                .get(1)
                .and_then(Value::as_str)
                .filter(|s| s.starts_with("http://") || s.starts_with("https://"))
                && !url.contains("googleusercontent.com/immersive_entry_chip")
                && seen_indices.insert(idx)
            {
                let title = inner
                    .get(2)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
                    .unwrap_or_else(|| host_from_url_str(url));
                let favicon = inner
                    .first()
                    .and_then(Value::as_str)
                    .filter(|s| s.starts_with("https://"));
                seen_urls.insert(url.to_string());
                let mut src = serde_json::Map::new();
                src.insert("index".to_string(), json!(idx));
                src.insert("url".to_string(), Value::String(url.to_string()));
                src.insert("title".to_string(), Value::String(title));
                if let Some(fav) = favicon {
                    src.insert("favicon_url".to_string(), Value::String(fav.to_string()));
                }
                out.push(Value::Object(src));
                return;
            }
            for child in arr {
                if child.is_array() || child.is_object() {
                    collect_report_sources(child, out, seen_urls, seen_indices);
                }
            }
        }
        Value::Object(map) => {
            for v in map.values() {
                collect_report_sources(v, out, seen_urls, seen_indices);
            }
        }
        _ => {}
    }
}

fn collect_unused_report_sources(
    val: &Value,
    out: &mut Vec<Value>,
    seen_urls: &mut HashSet<String>,
) {
    match val {
        Value::Array(arr) => {
            if arr.len() >= 3
                && let Some(fav) = arr.first().and_then(Value::as_str).filter(|s| s.contains("faviconV2"))
                && let Some(url) = arr
                    .get(1)
                    .and_then(Value::as_str)
                    .filter(|s| s.starts_with("http://") || s.starts_with("https://"))
                && !url.contains("googleusercontent.com")
                && seen_urls.insert(url.to_string())
            {
                let title = arr
                    .get(2)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
                    .unwrap_or_else(|| host_from_url_str(url));
                let mut src = serde_json::Map::new();
                src.insert("url".to_string(), Value::String(url.to_string()));
                src.insert("title".to_string(), Value::String(title));
                src.insert("favicon_url".to_string(), Value::String(fav.to_string()));
                out.push(Value::Object(src));
                return;
            }
            for child in arr {
                if child.is_array() || child.is_object() {
                    collect_unused_report_sources(child, out, seen_urls);
                }
            }
        }
        Value::Object(map) => {
            for v in map.values() {
                collect_unused_report_sources(v, out, seen_urls);
            }
        }
        _ => {}
    }
}

fn collect_report_visual_elements(
    val: &Value,
    cand_widgets: &[WidgetRef],
    out: &mut Vec<Value>,
    seen_markers: &mut HashSet<String>,
) {
    match val {
        Value::Array(arr) => {
            if let Some(meta) = arr.first().and_then(Value::as_array)
                && let Some(raw_marker) = meta.first().and_then(Value::as_str)
                && let Some(marker) = raw_marker
                    .strip_prefix("http://googleusercontent.com/")
                    .or_else(|| raw_marker.strip_prefix("https://googleusercontent.com/"))
                    .filter(|s| s.starts_with("visual_element_"))
                && seen_markers.insert(marker.to_string())
            {
                let title = meta
                    .get(2)
                    .and_then(Value::as_str)
                    .map(strip_simple_html_tags)
                    .filter(|s| !s.is_empty());
                let description = meta
                    .get(3)
                    .and_then(Value::as_str)
                    .map(strip_simple_html_tags)
                    .filter(|s| !s.is_empty());
                let html_sha = arr
                    .get(1)
                    .and_then(Value::as_str)
                    .filter(|s| looks_like_html_document(s))
                    .map(|html| hex::encode(Sha256::digest(html.as_bytes())));
                let widget_id = html_sha
                    .as_deref()
                    .and_then(|sha| cand_widgets.iter().find(|w| w.sha256 == sha))
                    .or_else(|| cand_widgets.iter().find(|w| w.id == marker))
                    .map(|w| w.id.clone());
                let mut obj = serde_json::Map::new();
                obj.insert("marker".to_string(), Value::String(marker.to_string()));
                if let Some(wid) = widget_id {
                    obj.insert("widget_id".to_string(), Value::String(wid));
                }
                if let Some(t) = title {
                    obj.insert("title".to_string(), Value::String(t));
                }
                if let Some(d) = description {
                    obj.insert("description".to_string(), Value::String(d));
                }
                out.push(Value::Object(obj));
                return;
            }
            for child in arr {
                if child.is_array() || child.is_object() {
                    collect_report_visual_elements(child, cand_widgets, out, seen_markers);
                }
            }
        }
        Value::Object(map) => {
            for v in map.values() {
                collect_report_visual_elements(v, cand_widgets, out, seen_markers);
            }
        }
        _ => {}
    }
}

/// Links `image_generation_content/<id>` tags in `cand[12][7]` to their generated image URLs
/// so `<Image src="image_generation_content/..." />` renders inline instead of leaking raw tags.
fn collect_generated_image_entries(
    cand: &[Value],
    out: &mut Vec<AttachmentRef>,
    seen_urls: &mut HashSet<String>,
) {
    let Some(slot12) = cand.get(12).and_then(Value::as_array) else {
        return;
    };
    let Some(gen_slot) = slot12.get(7) else {
        return;
    };
    let mut entries = Vec::new();
    scan_generated_images(gen_slot, &mut entries);
    for (tag_id, url, filename, mime) in entries {
        let norm = crate::sync::normalize_full_size_media_url(&url);
        if seen_urls.insert(norm) {
            out.push(AttachmentRef {
                id: tag_id,
                sha256: String::new(),
                filename,
                mime_type: mime,
                size_bytes: 0,
                relative_path: url,
            });
        }
    }
}

fn scan_generated_images(val: &Value, out: &mut Vec<(String, String, String, String)>) {
    match val {
        Value::Array(arr) => {
            let tag = arr.get(1).and_then(Value::as_array).and_then(|a| {
                a.first()
                    .and_then(Value::as_str)
                    .and_then(|s| s.strip_prefix("http://googleusercontent.com/"))
                    .filter(|s| s.starts_with("image_generation_content/"))
            });
            if let Some(tag_id) = tag
                && let Some(first) = arr.first()
            {
                let mut strings = Vec::new();
                collect_deep_strings(first, &mut strings);
                if let Some(url) = strings
                    .iter()
                    .find(|s| s.starts_with("https://lh") && is_gemini_media_url(s))
                {
                    let filename = strings
                        .iter()
                        .find(|s| {
                            !s.starts_with("http")
                                && !s.starts_with('$')
                                && (s.ends_with(".jpg")
                                    || s.ends_with(".jpeg")
                                    || s.ends_with(".png")
                                    || s.ends_with(".webp"))
                        })
                        .cloned()
                        .unwrap_or_else(|| "generated.jpg".to_string());
                    let mime = strings
                        .iter()
                        .find(|s| is_valid_mime_type(s) && s.starts_with("image/"))
                        .cloned()
                        .unwrap_or_else(|| "image/jpeg".to_string());
                    out.push((tag_id.to_string(), url.clone(), filename, mime));
                    return;
                }
            }
            for child in arr {
                if child.is_array() || child.is_object() {
                    scan_generated_images(child, out);
                }
            }
        }
        Value::Object(map) => {
            for v in map.values() {
                scan_generated_images(v, out);
            }
        }
        _ => {}
    }
}

fn collect_deep_strings(val: &Value, out: &mut Vec<String>) {
    match val {
        Value::String(s) if !s.trim().is_empty() => out.push(s.trim().to_string()),
        Value::Array(arr) => {
            for item in arr {
                collect_deep_strings(item, out);
            }
        }
        Value::Object(map) => {
            for v in map.values() {
                collect_deep_strings(v, out);
            }
        }
        _ => {}
    }
}

/// Extracts Canvas / Document immersive entry chips (`cand[12]` field `57`) and links them
/// to their saved HTML `WidgetRef`.
fn extract_immersive_cards(cand: &[Value], cand_widgets: &[WidgetRef]) -> Vec<Value> {
    let mut results = Vec::new();
    let mut seen_ids = HashSet::new();
    for (val, _) in find_slot12_field(cand, 57) {
        let Some(arr) = val.as_array() else {
            continue;
        };
        for item_val in arr {
            let Some(item) = item_val.as_array() else {
                continue;
            };
            let is_chip = item
                .first()
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .and_then(Value::as_str)
                .is_some_and(|s| s.contains("immersive_entry_chip/"));
            if !is_chip {
                continue;
            }
            let Some(id) = item
                .get(1)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            if !seen_ids.insert(id.to_string()) {
                continue;
            }
            let title = item
                .get(3)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Canvas");
            let ts = item.get(5).and_then(parse_gemini_timestamp);
            let kind_code = item.get(7).and_then(Value::as_i64).unwrap_or(2);
            let kind = match kind_code {
                26 => "document",
                _ => "code",
            };
            let widget_id = cand_widgets
                .iter()
                .find(|w| w.id == id || w.title.as_deref() == Some(title))
                .map(|w| w.id.clone());
            let mut obj = serde_json::Map::new();
            obj.insert("id".to_string(), Value::String(id.to_string()));
            obj.insert("title".to_string(), Value::String(title.to_string()));
            obj.insert("kind".to_string(), Value::String(kind.to_string()));
            if let Some(t) = ts {
                obj.insert("timestamp".to_string(), Value::String(t.to_rfc3339()));
            }
            if let Some(wid) = widget_id {
                obj.insert("widget_id".to_string(), Value::String(wid));
            }
            results.push(Value::Object(obj));
        }
    }
    results
}

/// Extracts YouTube video cards from `cand[12][4]`.
fn extract_youtube_videos(cand: &[Value]) -> Vec<Value> {
    let mut results = Vec::new();
    let Some(slot12) = cand.get(12).and_then(Value::as_array) else {
        return results;
    };
    let Some(yt_slot) = slot12.get(4) else {
        return results;
    };
    let mut seen_ids = HashSet::new();
    scan_youtube_videos(yt_slot, &mut results, &mut seen_ids);
    results
}

fn scan_youtube_videos(val: &Value, out: &mut Vec<Value>, seen_ids: &mut HashSet<String>) {
    match val {
        Value::Array(arr) => {
            if let (Some(title), Some(vid), Some(url)) = (
                arr.first().and_then(Value::as_str).filter(|s| !s.trim().is_empty()),
                arr.get(1).and_then(Value::as_str).filter(|s| s.len() >= 6 && s.len() <= 20),
                arr.get(2)
                    .and_then(Value::as_str)
                    .filter(|s| s.contains("youtube.com/watch") || s.contains("youtu.be/")),
            ) && seen_ids.insert(vid.to_string())
            {
                let channel = arr
                    .get(3)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let avatar = arr
                    .get(4)
                    .and_then(Value::as_str)
                    .map(|s| if s.starts_with("//") { format!("https:{s}") } else { s.to_string() })
                    .filter(|s| s.starts_with("https://"));
                let snippet = arr
                    .get(5)
                    .and_then(Value::as_array)
                    .and_then(|a| a.first())
                    .and_then(Value::as_str)
                    .map(|s| s.replace("<b>", "").replace("</b>", "").trim().to_string())
                    .filter(|s| !s.is_empty());
                let views = arr.get(7).and_then(Value::as_u64);
                let likes = arr.get(8).and_then(Value::as_u64);
                let duration_iso = arr
                    .get(9)
                    .and_then(Value::as_str)
                    .filter(|s| s.starts_with("PT"));
                let published = arr
                    .get(10)
                    .and_then(Value::as_str)
                    .filter(|s| s.len() >= 8);
                let thumb = arr
                    .get(12)
                    .and_then(Value::as_str)
                    .filter(|s| s.starts_with("https://"));
                let mut obj = serde_json::Map::new();
                obj.insert("video_id".to_string(), Value::String(vid.to_string()));
                obj.insert("title".to_string(), Value::String(title.trim().to_string()));
                obj.insert("url".to_string(), Value::String(url.to_string()));
                if let Some(c) = channel {
                    obj.insert("channel".to_string(), Value::String(c.to_string()));
                }
                if let Some(a) = avatar {
                    obj.insert("avatar_url".to_string(), Value::String(a));
                }
                if let Some(sn) = snippet {
                    obj.insert("snippet".to_string(), Value::String(sn));
                }
                if let Some(v) = views {
                    obj.insert("views".to_string(), json!(v));
                }
                if let Some(l) = likes {
                    obj.insert("likes".to_string(), json!(l));
                }
                if let Some(d) = duration_iso {
                    obj.insert("duration_iso".to_string(), Value::String(d.to_string()));
                }
                if let Some(p) = published {
                    obj.insert("published_date".to_string(), Value::String(p.to_string()));
                }
                if let Some(t) = thumb {
                    obj.insert("thumbnail_url".to_string(), Value::String(t.to_string()));
                }
                out.push(Value::Object(obj));
                return;
            }
            for child in arr {
                if child.is_array() || child.is_object() {
                    scan_youtube_videos(child, out, seen_ids);
                }
            }
        }
        Value::Object(map) => {
            for v in map.values() {
                scan_youtube_videos(v, out, seen_ids);
            }
        }
        _ => {}
    }
}

/// Extracts Google Maps places and routes from `cand[12][3]`.
fn extract_maps_data(cand: &[Value]) -> (Vec<Value>, Option<Value>) {
    let mut places = Vec::new();
    let mut route: Option<Value> = None;
    let Some(slot12) = cand.get(12).and_then(Value::as_array) else {
        return (places, route);
    };
    let Some(maps_slot) = slot12.get(3).and_then(Value::as_array) else {
        return (places, route);
    };
    let mut seen_places = HashSet::new();
    for item in maps_slot {
        // Route card: item[1][1] is https://www.google.com/maps/dir/...
        if route.is_none()
            && let Some(item_arr) = item.as_array()
            && let Some(dir_url) = item_arr
                .get(1)
                .and_then(Value::as_array)
                .and_then(|a| a.get(1))
                .and_then(Value::as_str)
                .filter(|s| s.contains("google.com/maps/dir/"))
        {
            let title = item_arr
                .get(2)
                .and_then(Value::as_array)
                .and_then(|a| a.get(2))
                .and_then(Value::as_str)
                .unwrap_or("Маршрут в Google Картах");
            let summary = item_arr
                .get(1)
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .and_then(Value::as_array)
                .and_then(|a| a.get(1))
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .and_then(Value::as_str);
            let mut r_obj = serde_json::Map::new();
            r_obj.insert("title".to_string(), Value::String(title.to_string()));
            r_obj.insert("url".to_string(), Value::String(dir_url.to_string()));
            if let Some(s) = summary {
                r_obj.insert("summary".to_string(), Value::String(s.to_string()));
            }
            route = Some(Value::Object(r_obj));
        }
        scan_maps_places(item, &mut places, &mut seen_places);
    }
    (places, route)
}

fn scan_maps_places(val: &Value, out: &mut Vec<Value>, seen: &mut HashSet<String>) {
    match val {
        Value::Array(arr) => {
            if let Some(pid) = arr
                .first()
                .and_then(Value::as_str)
                .filter(|s| s.starts_with("places/"))
                && seen.insert(pid.to_string())
            {
                let phone = arr.get(6).and_then(Value::as_str);
                let address = arr.get(8).and_then(Value::as_str);
                let lat_lng = arr.get(11).and_then(Value::as_array);
                let lat = lat_lng.and_then(|a| a.first()).and_then(Value::as_f64);
                let lng = lat_lng.and_then(|a| a.get(1)).and_then(Value::as_f64);
                let rating = arr.get(13).and_then(Value::as_f64);
                let maps_url = arr
                    .get(14)
                    .and_then(Value::as_str)
                    .filter(|s| s.starts_with("https://"));
                let website = arr
                    .get(15)
                    .and_then(Value::as_str)
                    .filter(|s| s.starts_with("http"));
                let hours = arr
                    .get(20)
                    .and_then(Value::as_array)
                    .and_then(|a| a.get(2))
                    .and_then(Value::as_array)
                    .and_then(|a| a.first())
                    .and_then(Value::as_str);
                let review_count = arr.get(27).and_then(Value::as_u64);
                let name = arr
                    .get(30)
                    .and_then(Value::as_array)
                    .and_then(|a| a.first())
                    .and_then(Value::as_str)
                    .unwrap_or("Место");
                let category = arr
                    .get(31)
                    .and_then(Value::as_array)
                    .and_then(|a| a.first())
                    .and_then(Value::as_str);
                let mut p_obj = serde_json::Map::new();
                p_obj.insert("place_id".to_string(), Value::String(pid.to_string()));
                p_obj.insert("name".to_string(), Value::String(name.to_string()));
                if let Some(c) = category {
                    p_obj.insert("category".to_string(), Value::String(c.to_string()));
                }
                if let Some(a) = address {
                    p_obj.insert("address".to_string(), Value::String(a.to_string()));
                }
                if let Some(ph) = phone {
                    p_obj.insert("phone".to_string(), Value::String(ph.to_string()));
                }
                if let Some(r) = rating {
                    p_obj.insert("rating".to_string(), json!(r));
                }
                if let Some(rc) = review_count {
                    p_obj.insert("review_count".to_string(), json!(rc));
                }
                if let Some(h) = hours {
                    p_obj.insert("hours".to_string(), Value::String(h.to_string()));
                }
                if let Some(w) = website {
                    p_obj.insert("website".to_string(), Value::String(w.to_string()));
                }
                if let Some(u) = maps_url {
                    p_obj.insert("maps_url".to_string(), Value::String(u.to_string()));
                }
                if let (Some(la), Some(ln)) = (lat, lng) {
                    p_obj.insert("lat".to_string(), json!(la));
                    p_obj.insert("lng".to_string(), json!(ln));
                }
                out.push(Value::Object(p_obj));
                return;
            }
            for child in arr {
                if child.is_array() || child.is_object() {
                    scan_maps_places(child, out, seen);
                }
            }
        }
        Value::Object(map) => {
            for v in map.values() {
                scan_maps_places(v, out, seen);
            }
        }
        _ => {}
    }
}

/// Extracts Google Drive Docs / Sheets / Slides cards from `cand[12]` field `59`.
fn extract_drive_files(cand: &[Value]) -> Vec<Value> {
    let mut results = Vec::new();
    let mut seen_keys = HashSet::new();
    for (val, _) in find_slot12_field(cand, 59) {
        let Some(arr) = val.as_array() else {
            continue;
        };
        // Real `hNvQHb` wraps item lists inside an outer array of groups (`[[[tag, null, meta], ...]]`).
        let mut flat_items: Vec<&Value> = Vec::new();
        for entry in arr {
            if let Some(entry_arr) = entry.as_array()
                && entry_arr.first().is_some_and(Value::is_array)
            {
                flat_items.extend(entry_arr.iter());
            } else {
                flat_items.push(entry);
            }
        }
        for item_val in flat_items {
            let Some(item) = item_val.as_array() else {
                continue;
            };
            let tag = item.first().and_then(Value::as_str).unwrap_or("");
            let Some(meta) = item.get(2).and_then(Value::as_array) else {
                continue;
            };
            let Some(title) = meta
                .get(2)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let Some(url) = meta
                .get(3)
                .and_then(Value::as_str)
                .filter(|s| s.starts_with("https://"))
            else {
                continue;
            };
            let dedup_key = if !tag.is_empty() {
                tag.to_string()
            } else {
                url.to_string()
            };
            if !seen_keys.insert(dedup_key) {
                continue;
            }
            let mime = meta
                .get(11)
                .and_then(Value::as_str)
                .filter(|s| is_valid_mime_type(s))
                .unwrap_or("application/vnd.google-apps.file");
            let kind = if mime.contains("spreadsheet") {
                "spreadsheet"
            } else if mime.contains("document") {
                "document"
            } else if mime.contains("presentation") {
                "presentation"
            } else {
                "file"
            };
            let mut obj = serde_json::Map::new();
            obj.insert("title".to_string(), Value::String(title.to_string()));
            obj.insert("url".to_string(), Value::String(url.to_string()));
            obj.insert("mime_type".to_string(), Value::String(mime.to_string()));
            obj.insert("kind".to_string(), Value::String(kind.to_string()));
            if !tag.is_empty() {
                obj.insert("tag".to_string(), Value::String(tag.to_string()));
            }
            results.push(Value::Object(obj));
        }
    }
    results
}

/// Extracts generated music (`generated_music_content/`) and generated video
/// (`generated_video_content/`) structured player descriptors from candidate attachments.
fn extract_generated_media_cards(
    raw_content_md: &str,
    attachments: &[AttachmentRef],
    audio_overview_att_ids: &HashSet<String>,
) -> (Vec<Value>, Vec<Value>) {
    let has_music_marker = raw_content_md.contains("generated_music_content/");
    let has_video_marker = raw_content_md.contains("generated_video_content/");

    let mut music = Vec::new();
    let mut videos = Vec::new();

    for att in attachments {
        if audio_overview_att_ids.contains(&att.id) {
            continue;
        }
        let mime = att.mime_type.to_ascii_lowercase();
        let lower_name = att.filename.to_ascii_lowercase();
        let is_audio = mime.starts_with("audio/")
            || lower_name.ends_with(".mp3")
            || lower_name.ends_with(".m4a")
            || lower_name.ends_with(".wav")
            || lower_name.ends_with(".ogg")
            || lower_name.ends_with(".opus")
            || lower_name.ends_with(".flac");
        let is_video = mime.starts_with("video/")
            || lower_name.ends_with(".mp4")
            || lower_name.ends_with(".webm");

        if is_audio && (has_music_marker || lower_name.contains("music") || lower_name.contains("track")) {
            let title = att
                .filename
                .rsplit_once('.')
                .map(|(stem, _)| stem.replace('_', " "))
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "Сгенерированный трек".to_string());
            music.push(serde_json::json!({
                "title": title,
                "subtitle": "Аудио, сгенерированное Gemini",
                "filename": att.filename,
                "mime_type": att.mime_type,
                "attachment_id": att.id,
                "download_url": if att.relative_path.starts_with("http") { Value::String(att.relative_path.clone()) } else { Value::Null },
            }));
        } else if is_video && (has_video_marker || mime.starts_with("video/")) {
            let title = att
                .filename
                .rsplit_once('.')
                .map(|(stem, _)| stem.replace('_', " "))
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "Сгенерированное видео".to_string());
            videos.push(serde_json::json!({
                "title": title,
                "filename": att.filename,
                "mime_type": att.mime_type,
                "attachment_id": att.id,
                "download_url": if att.relative_path.starts_with("http") { Value::String(att.relative_path.clone()) } else { Value::Null },
            }));
        }
    }

    (music, videos)
}

#[allow(clippy::type_complexity)]
fn parse_assistant_block(
    val: Option<&Value>,
    turn_idx: usize,
    turn_id: &str,
    index_map: &GeminiIndexMap,
    unknown_blocks: &mut Vec<UnknownBlock>,
) -> (
    Vec<ParsedCandidate>,
    Option<String>,
    Option<DateTime<Utc>>,
    Option<String>,
    Option<String>,
) {
    let Some(arr) = val.and_then(Value::as_array) else {
        return (Vec::new(), None, None, None, None);
    };

    let selected_cand_id = arr
        .get(index_map.assistant_selected_cand_sub_idx)
        .and_then(Value::as_str)
        .map(ToString::to_string);

    let assistant_ts = arr
        .get(index_map.assistant_timestamp_sub_idx)
        .and_then(Value::as_array)
        .and_then(|ts_list| ts_list.first())
        .and_then(Value::as_array)
        .and_then(|ts| extract_timestamp_recursive(ts));

    let model_name = arr
        .get(index_map.assistant_model_name_sub_idx)
        .and_then(Value::as_str)
        .map(ToString::to_string);

    let model_id = arr
        .get(index_map.assistant_model_id_sub_idx)
        .and_then(Value::as_str)
        .map(ToString::to_string);

    let Some(cand_list) = arr
        .get(index_map.assistant_candidates_sub_idx)
        .and_then(Value::as_array)
    else {
        return (
            Vec::new(),
            selected_cand_id,
            assistant_ts,
            model_id,
            model_name,
        );
    };

    let mut candidates = Vec::new();
    for (c_idx, cand_val) in cand_list.iter().enumerate() {
        let Some(cand) = cand_val.as_array() else {
            unknown_blocks.push(UnknownBlock {
                context: format!("hNvQHb.turn[{turn_idx}].candidate[{c_idx}]"),
                raw: cand_val.clone(),
            });
            continue;
        };

        let cand_id = cand
            .get(index_map.cand_id_idx)
            .and_then(Value::as_str)
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("{turn_id}_c{c_idx}"));

        let content_md = cand
            .get(index_map.cand_content_idx)
            .and_then(extract_first_nonempty_string)
            .or_else(|| extract_first_nonempty_string(cand_val));

        let Some(raw_content_md) = content_md else {
            unknown_blocks.push(UnknownBlock {
                context: format!("hNvQHb.turn[{turn_idx}].candidate[{c_idx}].empty"),
                raw: cand_val.clone(),
            });
            continue;
        };
        let cleaned_md = clean_gemini_internal_markers(&raw_content_md);

        let thinking = cand
            .get(index_map.cand_thinking_idx)
            .and_then(extract_thinking_text);

        // Extract embedded Canvas / HTML immersive documents (e.g. cand[30] or cand[12]["68"])
        let mut cand_widgets = Vec::new();
        let mut pending_widgets = Vec::new();
        collect_immersive_html_widgets(
            cand,
            index_map,
            turn_idx,
            c_idx,
            &mut cand_widgets,
            &mut pending_widgets,
        );

        let mut extra_meta = serde_json::Map::new();
        let deep_research_report =
            extract_deep_research_report(cand, &raw_content_md, &cand_widgets);
        let deep_research_plan = extract_deep_research_plan(cand, &raw_content_md);

        let mut cand_attachments = Vec::new();
        let mut seen_urls = HashSet::new();
        let id_prefix = format!("matt_{turn_idx}_{c_idx}");

        // Extract Audio Overview structured metadata & ensure proper MIME/URL
        let audio_overviews = extract_audio_overviews(
            cand,
            turn_idx,
            c_idx,
            &mut cand_attachments,
            &mut seen_urls,
        );
        if !audio_overviews.is_empty() {
            extra_meta.insert("audio_overviews".to_string(), Value::Array(audio_overviews));
        }

        if let Some(plan) = deep_research_plan {
            extra_meta.insert("deep_research_plan".to_string(), plan);
        }

        let is_dr_report = deep_research_report.is_some();
        if let Some(report) = deep_research_report {
            extra_meta.insert("deep_research_report".to_string(), report);
        } else {
            let immersive_cards = extract_immersive_cards(cand, &cand_widgets);
            if !immersive_cards.is_empty() {
                extra_meta.insert("immersive_cards".to_string(), Value::Array(immersive_cards));
            }
        }

        let youtube_videos = extract_youtube_videos(cand);
        if !youtube_videos.is_empty() {
            extra_meta.insert("youtube_videos".to_string(), Value::Array(youtube_videos));
        }

        let (maps_places, maps_route) = extract_maps_data(cand);
        if !maps_places.is_empty() {
            extra_meta.insert("maps_places".to_string(), Value::Array(maps_places));
        }
        if let Some(route) = maps_route {
            extra_meta.insert("maps_route".to_string(), route);
        }

        let drive_files = extract_drive_files(cand);
        let has_drive_files = !drive_files.is_empty();
        if has_drive_files {
            extra_meta.insert("drive_files".to_string(), Value::Array(drive_files));
        }

        if !is_dr_report && extra_meta.get("audio_overviews").is_none() {
            // Link generated images (`cand[12][7]`) BEFORE generic attachment scan
            collect_generated_image_entries(cand, &mut cand_attachments, &mut seen_urls);

            if let Some(media_slot) = cand.get(12) {
                collect_image_agent_entries(media_slot, &mut cand_attachments, &mut seen_urls);
                if let Some(entries) = media_slot.as_array() {
                    for (sub_idx, sub_val) in entries.iter().enumerate() {
                        // Skip Maps (3), YouTube (4), Drive files (59) — rendered as rich cards
                        if matches!(sub_idx, 3 | 4 | 59) {
                            continue;
                        }
                        if has_drive_files
                            && sub_val.as_object().is_some_and(|o| o.contains_key("59"))
                        {
                            continue;
                        }
                        collect_gemini_media_attachments(
                            sub_val,
                            &id_prefix,
                            &mut cand_attachments,
                            &mut seen_urls,
                        );
                    }
                }
            }
            // Also scan other candidate slots (excluding id, prose content, thinking, slot 12,
            // and slot 30 which embeds immersive/Canvas history context and cached thumbnails)
            // for assistant-returned documents (PDF, DOCX, CSV, code-execution outputs, etc.).
            for (slot_idx, slot_val) in cand.iter().enumerate() {
                if slot_idx == 12
                    || slot_idx == 30
                    || slot_idx == index_map.cand_id_idx
                    || slot_idx == index_map.cand_content_idx
                    || slot_idx == index_map.cand_thinking_idx
                {
                    continue;
                }
                collect_gemini_media_attachments(
                    slot_val,
                    &id_prefix,
                    &mut cand_attachments,
                    &mut seen_urls,
                );
            }
        }

        // Extract Gemini immersive_entry_chip document/PDF cards (skip for full Deep Research reports)
        if !is_dr_report {
            let chip_ids = extract_immersive_chip_markers(&raw_content_md);
            collect_immersive_entry_chips(
                cand,
                index_map,
                &chip_ids,
                turn_idx,
                c_idx,
                &mut cand_attachments,
                &mut seen_urls,
                &cand_widgets,
            );
        }

        // Extract structured generated music / video players
        let overview_att_ids: HashSet<String> = extra_meta
            .get("audio_overviews")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|v| v.get("attachment_id").and_then(Value::as_str))
            .map(ToString::to_string)
            .collect();
        let (gen_music, gen_videos) =
            extract_generated_media_cards(&raw_content_md, &cand_attachments, &overview_att_ids);
        if !gen_music.is_empty() {
            extra_meta.insert("generated_music".to_string(), Value::Array(gen_music));
        }
        if !gen_videos.is_empty() {
            extra_meta.insert("generated_videos".to_string(), Value::Array(gen_videos));
        }

        candidates.push(ParsedCandidate {
            id: cand_id,
            content_md: if cleaned_md.is_empty() && !cand_attachments.is_empty() && extra_meta.is_empty() {
                raw_content_md
            } else {
                cleaned_md
            },
            thinking,
            timestamp: assistant_ts,
            attachments: cand_attachments,
            widgets: cand_widgets,
            pending_widgets,
            extra_meta,
        });
    }

    (
        candidates,
        selected_cand_id,
        assistant_ts,
        model_id,
        model_name,
    )
}

fn extract_thinking_text(val: &Value) -> Option<String> {
    match val {
        Value::String(s) if !s.trim().is_empty() => Some(s.clone()),
        Value::Array(arr) => {
            // In real Gemini `hNvQHb` responses, `cand[37]` is `[[<full_thinking_md>], ...detailed_steps...]`.
            // `cand[37][0]` holds the combined thinking markdown string.
            if let Some(first) = arr.first()
                && let Some(text) = extract_first_nonempty_string(first)
            {
                return Some(text);
            }
            extract_first_nonempty_string(val)
        }
        _ => None,
    }
}

fn extract_first_nonempty_string(val: &Value) -> Option<String> {
    match val {
        Value::String(s) if !s.trim().is_empty() => Some(s.clone()),
        Value::Array(arr) => {
            for item in arr {
                if let Some(found) = extract_first_nonempty_string(item) {
                    return Some(found);
                }
            }
            None
        }
        _ => None,
    }
}

/// Parses `[seconds, nanos]` pair into `DateTime<Utc>`.
fn parse_gemini_timestamp(val: &Value) -> Option<DateTime<Utc>> {
    let arr = val.as_array()?;
    let secs = arr.first()?.as_i64()?;
    if secs < 1_500_000_000 {
        return None;
    }
    let nanos = arr
        .get(1)
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .filter(|&n| n < 1_000_000_000)
        .unwrap_or(0);
    Utc.timestamp_opt(secs, nanos).single()
}

fn extract_timestamp_recursive(arr: &[Value]) -> Option<DateTime<Utc>> {
    for item in arr {
        if let Some(ts) = parse_gemini_timestamp(item) {
            return Some(ts);
        }
        if let Some(sub) = item.as_array()
            && let Some(ts) = extract_timestamp_recursive(sub)
        {
            return Some(ts);
        }
    }
    None
}

fn infer_title_from_nodes(
    nodes: &BTreeMap<NodeId, MessageNode>,
    root_ids: &[NodeId],
    external_id: &str,
) -> String {
    let first_user = root_ids
        .iter()
        .filter_map(|id| nodes.get(id))
        .find(|n| n.role == Role::User)
        .or_else(|| nodes.values().find(|n| n.role == Role::User));

    if let Some(node) = first_user {
        let first_line = node.content_md.lines().next().unwrap_or("").trim();
        let truncated: String = first_line.chars().take(72).collect();
        if !truncated.is_empty() {
            return if first_line.chars().count() > 72 {
                format!("{truncated}...")
            } else {
                truncated
            };
        }
    }

    format!("Gemini Chat {external_id}")
}

/// Helper to create a `UnknownBlock` with a JSON value.
#[allow(dead_code)]
fn unknown(context: impl Into<String>, raw: Value) -> UnknownBlock {
    UnknownBlock {
        context: context.into(),
        raw: if raw.is_null() { json!(null) } else { raw },
    }
}
