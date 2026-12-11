use std::collections::{BTreeMap, HashSet};

use chrono::{DateTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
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

    // In live Gemini hNvQHb, user images also appear inside user[0][4] as [null, 1, filename, "https://lh3.googleusercontent.com/gg/..."]
    let mut seen_urls: HashSet<String> = attachments
        .iter()
        .filter(|a| !a.relative_path.is_empty())
        .map(|a| a.relative_path.clone())
        .collect();
    if let Some(v) = arr.first() {
        collect_gemini_media_attachments(
            v,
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
    let filename = arr
        .iter()
        .filter_map(Value::as_str)
        .find(|s| !s.starts_with("http://") && !s.starts_with("https://"))
        .or_else(|| arr.iter().find_map(Value::as_str))
        .map(ToString::to_string)?;
    let mime_type = arr
        .iter()
        .filter_map(Value::as_str)
        .find(|s| s.contains('/') && !s.starts_with("http"))
        .map(ToString::to_string)
        .unwrap_or_else(|| guess_mime_from_filename(&filename, &url));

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
    (s.starts_with("https://lh3.googleusercontent.com/")
        || s.starts_with("https://contribution.usercontent.google.com/download?c=")
        || s.starts_with("https://encrypted-tbn0.gstatic.com/images?"))
        && !s.starts_with("https://lh3.googleusercontent.com/a/")
        && !s.ends_with("=s72-p")
        && !s.ends_with("=s64")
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

fn guess_mime_from_filename(filename: &str, url: &str) -> String {
    let lower = filename.to_ascii_lowercase();
    if lower.ends_with(".png") {
        "image/png".to_string()
    } else if lower.ends_with(".webp") {
        "image/webp".to_string()
    } else if lower.ends_with(".gif") {
        "image/gif".to_string()
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        "image/jpeg".to_string()
    } else if lower.ends_with(".pdf") {
        "application/pdf".to_string()
    } else if url.contains("googleusercontent.com") {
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
    match val {
        Value::Array(arr) => {
            if let Some(url) = arr
                .iter()
                .filter_map(Value::as_str)
                .find(|s| is_gemini_media_url(s))
            {
                if seen_urls.insert(crate::sync::normalize_full_size_media_url(url)) {
                    let idx = out.len();
                    let filename = arr
                        .iter()
                        .filter_map(Value::as_str)
                        .find(|s| {
                            !s.starts_with("http://")
                                && !s.starts_with("https://")
                                && s.contains('.')
                                && s.len() <= 120
                        })
                        .map(ToString::to_string)
                        .unwrap_or_else(|| format!("image_{idx}.jpg"));
                    let mime_type = guess_mime_from_filename(&filename, url);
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
                if child.is_array() {
                    collect_gemini_media_attachments(child, id_prefix, out, seen_urls);
                }
            }
        }
        Value::Object(map) => {
            for v in map.values() {
                collect_gemini_media_attachments(v, id_prefix, out, seen_urls);
            }
        }
        _ => {}
    }
}

fn clean_gemini_internal_markers(md: &str) -> String {
    let mut kept = Vec::new();
    for line in md.lines() {
        let trimmed = line.trim();
        let is_marker = trimmed.starts_with("http://googleusercontent.com/")
            && (trimmed.contains("/image_generation_content/")
                || trimmed.contains("/immersive_entry_chip/")
                || trimmed.contains("/image_collection/")
                || trimmed.contains("/map_content/")
                || trimmed.contains("/youtube_content/")
                || trimmed.contains("/deep_research_confirmation_content/")
                || trimmed.contains("/generated_music_content/")
                || trimmed.contains("/generated_video_content/"));
        if !is_marker {
            kept.push(line);
        }
    }
    kept.join("\n").trim().to_string()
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

        let mut cand_attachments = Vec::new();
        let mut seen_urls = HashSet::new();
        if let Some(media_slot) = cand.get(12) {
            collect_image_agent_entries(media_slot, &mut cand_attachments, &mut seen_urls);
            collect_gemini_media_attachments(
                media_slot,
                &format!("matt_{turn_idx}_{c_idx}"),
                &mut cand_attachments,
                &mut seen_urls,
            );
        }

        candidates.push(ParsedCandidate {
            id: cand_id,
            content_md: if cleaned_md.is_empty() && !cand_attachments.is_empty() {
                raw_content_md
            } else {
                cleaned_md
            },
            thinking,
            timestamp: assistant_ts,
            attachments: cand_attachments,
            widgets: Vec::new(),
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
