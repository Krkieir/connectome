use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use chrono::{DateTime, TimeZone, Utc};
use serde_json::Value;

use crate::{
    CURRENT_CHAT_SCHEMA, ChatDocument, CoreError, MessageNode, Provider, Role, UnknownBlock,
};

const CHATGPT_BASE_URL: &str = "https://chatgpt.com";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatGptChatSummary {
    pub external_id: String,
    pub title: String,
    pub updated_at: DateTime<Utc>,
    pub source_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatGptListPage {
    pub chats: Vec<ChatGptChatSummary>,
    pub total: usize,
    pub has_more: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatGptAssetRef {
    pub node_id: String,
    pub pointer: String,
    pub file_id: String,
    pub filename: Option<String>,
    pub mime_type: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ParsedChatGptConversation {
    pub document: ChatDocument,
    pub asset_refs: Vec<ChatGptAssetRef>,
}

fn timestamp_from_value(val: Option<&Value>, fallback: DateTime<Utc>) -> DateTime<Utc> {
    let Some(v) = val else {
        return fallback;
    };
    if let Some(secs) = v.as_f64()
        && secs.is_finite()
        && secs > 0.0
    {
        let whole = secs.trunc() as i64;
        let nanos = ((secs.fract()) * 1_000_000_000.0).round() as u32;
        if let Some(dt) = Utc.timestamp_opt(whole, nanos.min(999_999_999)).single() {
            return dt;
        }
    }
    if let Some(s) = v.as_str()
        && let Ok(dt) = DateTime::parse_from_rfc3339(s.trim())
    {
        return dt.with_timezone(&Utc);
    }
    fallback
}

pub fn extract_chatgpt_file_id(pointer: &str) -> Option<String> {
    let trimmed = pointer.trim();
    if let Some(rest) = trimmed
        .strip_prefix("file-service://")
        .or_else(|| trimmed.strip_prefix("sediment://"))
    {
        if !rest.is_empty() {
            return Some(rest.to_string());
        }
    }
    if (trimmed.starts_with("file-") || trimmed.starts_with("file_"))
        && trimmed.len() > 5
        && trimmed[5..].bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return Some(trimmed.to_string());
    }
    None
}

pub fn parse_chatgpt_conversation_list(raw: &Value) -> ChatGptListPage {
    let now = Utc::now();
    let Some(items) = raw.get("items").and_then(Value::as_array) else {
        return ChatGptListPage {
            chats: Vec::new(),
            total: 0,
            has_more: false,
        };
    };

    let mut chats = Vec::with_capacity(items.len());
    for item in items {
        let Some(id) = item.get("id").and_then(Value::as_str).map(str::trim) else {
            continue;
        };
        if id.is_empty() {
            continue;
        }
        let title = item
            .get("title")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Untitled Chat")
            .to_string();
        let updated_at = timestamp_from_value(
            item.get("update_time").or_else(|| item.get("create_time")),
            now,
        );
        chats.push(ChatGptChatSummary {
            external_id: id.to_string(),
            title,
            updated_at,
            source_url: format!("{CHATGPT_BASE_URL}/c/{id}"),
        });
    }

    let total = raw
        .get("total")
        .and_then(Value::as_u64)
        .map(|n| n as usize)
        .unwrap_or(chats.len());
    let offset = raw
        .get("offset")
        .and_then(Value::as_u64)
        .map(|n| n as usize)
        .unwrap_or(0);
    let has_more = !items.is_empty() && offset + items.len() < total;

    ChatGptListPage {
        chats,
        total,
        has_more,
    }
}

fn map_role(raw_role: Option<&str>, node_id: &str, unknown: &mut Vec<UnknownBlock>) -> Role {
    match raw_role {
        Some("user") => Role::User,
        Some("assistant") => Role::Assistant,
        Some("system") => Role::System,
        Some("tool") => Role::Tool,
        other => {
            unknown.push(UnknownBlock {
                context: format!("chatgpt.node[{node_id}].role"),
                raw: other.map(|s| Value::String(s.to_string())).unwrap_or(Value::Null),
            });
            Role::Assistant
        }
    }
}

fn wrap_code_fence(lang: &str, text: &str) -> String {
    let mut max_run = 0usize;
    let mut cur = 0usize;
    for ch in text.chars() {
        if ch == '`' {
            cur += 1;
            if cur > max_run {
                max_run = cur;
            }
        } else {
            cur = 0;
        }
    }
    let fence = "`".repeat((max_run + 1).max(3));
    format!("{fence}{lang}\n{text}\n{fence}")
}

fn push_asset_pointer(
    node_id: &str,
    pointer: &str,
    mime_type: Option<String>,
    asset_refs: &mut Vec<ChatGptAssetRef>,
) {
    if let Some(file_id) = extract_chatgpt_file_id(pointer) {
        asset_refs.push(ChatGptAssetRef {
            node_id: node_id.to_string(),
            pointer: pointer.to_string(),
            file_id,
            filename: None,
            mime_type,
        });
    }
}

fn extract_message_content(
    node_id: &str,
    msg: &Value,
    unknown: &mut Vec<UnknownBlock>,
    asset_refs: &mut Vec<ChatGptAssetRef>,
) -> (String, Option<String>) {
    let Some(content) = msg.get("content").and_then(Value::as_object) else {
        return (String::new(), None);
    };

    let content_type = content
        .get("content_type")
        .and_then(Value::as_str)
        .unwrap_or("text");

    match content_type {
        "text" | "multimodal_text" => {
            let mut chunks = Vec::new();
            if let Some(parts) = content.get("parts").and_then(Value::as_array) {
                for (idx, part) in parts.iter().enumerate() {
                    if let Some(s) = part.as_str() {
                        if !s.is_empty() {
                            chunks.push(s.to_string());
                        }
                        continue;
                    }
                    if let Some(obj) = part.as_object() {
                        let part_type = obj
                            .get("content_type")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        if let Some(pointer) = obj.get("asset_pointer").and_then(Value::as_str) {
                            push_asset_pointer(
                                node_id,
                                pointer,
                                obj.get("mime_type")
                                    .and_then(Value::as_str)
                                    .map(str::to_string),
                                asset_refs,
                            );
                            continue;
                        }
                        if part_type == "real_time_user_audio_video_asset_pointer" {
                            if let Some(audio) = obj
                                .get("audio_asset_pointer")
                                .and_then(Value::as_object)
                                && let Some(pointer) =
                                    audio.get("asset_pointer").and_then(Value::as_str)
                            {
                                let fmt = audio
                                    .get("format")
                                    .and_then(Value::as_str)
                                    .unwrap_or("wav");
                                push_asset_pointer(
                                    node_id,
                                    pointer,
                                    Some(format!("audio/{fmt}")),
                                    asset_refs,
                                );
                            }
                            if let Some(video) = obj
                                .get("video_container_asset_pointer")
                                .and_then(Value::as_object)
                                && let Some(pointer) =
                                    video.get("asset_pointer").and_then(Value::as_str)
                            {
                                let fmt = video
                                    .get("format")
                                    .and_then(Value::as_str)
                                    .unwrap_or("mp4");
                                push_asset_pointer(
                                    node_id,
                                    pointer,
                                    Some(format!("video/{fmt}")),
                                    asset_refs,
                                );
                            }
                            if let Some(frames) =
                                obj.get("frames_asset_pointers").and_then(Value::as_array)
                            {
                                for frame in frames {
                                    if let Some(pointer) = frame
                                        .get("asset_pointer")
                                        .and_then(Value::as_str)
                                    {
                                        push_asset_pointer(
                                            node_id,
                                            pointer,
                                            frame
                                                .get("mime_type")
                                                .and_then(Value::as_str)
                                                .map(str::to_string),
                                            asset_refs,
                                        );
                                    }
                                }
                            }
                            continue;
                        }
                        if part_type == "audio_transcription" {
                            if let Some(text) = obj.get("text").and_then(Value::as_str)
                                && !text.trim().is_empty()
                            {
                                chunks.push(text.to_string());
                            }
                            continue;
                        }
                        if let Some(text) = obj.get("text").and_then(Value::as_str)
                            && !text.is_empty()
                        {
                            chunks.push(text.to_string());
                            continue;
                        }
                        unknown.push(UnknownBlock {
                            context: format!("chatgpt.node[{node_id}].parts[{idx}]"),
                            raw: part.clone(),
                        });
                    }
                }
            }
            (chunks.join("\n\n").trim().to_string(), None)
        }
        "thoughts" => {
            let mut lines = Vec::new();
            if let Some(thoughts) = content.get("thoughts").and_then(Value::as_array) {
                for t in thoughts {
                    let summary = t
                        .get("summary")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .unwrap_or("");
                    let body = t
                        .get("content")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .unwrap_or("");
                    match (!summary.is_empty(), !body.is_empty()) {
                        (true, true) => lines.push(format!("**{summary}**\n{body}")),
                        (false, true) => lines.push(body.to_string()),
                        (true, false) => lines.push(summary.to_string()),
                        (false, false) => {}
                    }
                }
            }
            let joined = lines.join("\n\n").trim().to_string();
            (
                String::new(),
                if joined.is_empty() { None } else { Some(joined) },
            )
        }
        "reasoning_recap" => {
            let recap = content
                .get("content")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            (
                String::new(),
                if recap.is_empty() {
                    None
                } else {
                    Some(recap.to_string())
                },
            )
        }
        "code" => {
            let lang = content.get("language").and_then(Value::as_str).unwrap_or("");
            let text = content.get("text").and_then(Value::as_str).unwrap_or("");
            let md = if text.trim().is_empty() {
                String::new()
            } else {
                wrap_code_fence(lang, text)
            };
            (md, None)
        }
        "execution_output" => {
            let text = content.get("text").and_then(Value::as_str).unwrap_or("");
            let md = if text.trim().is_empty() {
                String::new()
            } else {
                wrap_code_fence("text", text)
            };
            (md, None)
        }
        "tether_quote" | "sonic_webpage" => {
            let title = content
                .get("title")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            let url = content
                .get("url")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            let text = content
                .get("text")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            let header = match (!title.is_empty(), !url.is_empty()) {
                (true, true) => format!("[{title}]({url})"),
                (false, true) => url.to_string(),
                (true, false) => title.to_string(),
                (false, false) => String::new(),
            };
            let parts: Vec<&str> = [header.as_str(), text]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect();
            (parts.join("\n\n"), None)
        }
        "tether_browsing_display" => {
            let result = content
                .get("result")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            (result.to_string(), None)
        }
        "system_error" | "stderr" => {
            let text = content
                .get("text")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            let md = if text.is_empty() {
                String::new()
            } else {
                format!("> **Error:** {text}")
            };
            (md, None)
        }
        other => {
            unknown.push(UnknownBlock {
                context: format!("chatgpt.node[{node_id}].content_type.{other}"),
                raw: Value::Object(content.clone()),
            });
            let fallback = content
                .get("text")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            (fallback.to_string(), None)
        }
    }
}

fn collect_chatgpt_citations(msg: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let Some(meta) = msg.get("metadata") else {
        return out;
    };
    let mut push_item = |url: &str, title: Option<&str>, snippet: Option<&str>| {
        let u = url.trim();
        if u.is_empty() || (!u.starts_with("http://") && !u.starts_with("https://")) {
            return;
        }
        if !seen.insert(u.to_string()) {
            return;
        }
        let mut obj = serde_json::Map::new();
        obj.insert("url".to_string(), Value::String(u.to_string()));
        if let Some(t) = title.map(str::trim).filter(|s| !s.is_empty()) {
            obj.insert("title".to_string(), Value::String(t.to_string()));
        }
        if let Some(s) = snippet.map(str::trim).filter(|s| !s.is_empty()) {
            obj.insert("snippet".to_string(), Value::String(s.to_string()));
        }
        out.push(Value::Object(obj));
    };

    if let Some(refs) = meta.get("content_references").and_then(Value::as_array) {
        for r in refs {
            if let Some(items) = r.get("items").and_then(Value::as_array) {
                for it in items {
                    if let Some(u) = it.get("url").and_then(Value::as_str) {
                        push_item(
                            u,
                            it.get("title").and_then(Value::as_str),
                            it.get("snippet").and_then(Value::as_str),
                        );
                    }
                }
            }
            if let Some(safe_urls) = r.get("safe_urls").and_then(Value::as_array) {
                for u in safe_urls.iter().filter_map(Value::as_str) {
                    push_item(u, r.get("alt").and_then(Value::as_str), None);
                }
            }
        }
    }
    if let Some(groups) = meta.get("search_result_groups").and_then(Value::as_array) {
        for g in groups {
            if let Some(entries) = g.get("entries").and_then(Value::as_array) {
                for e in entries {
                    if let Some(u) = e.get("url").and_then(Value::as_str) {
                        push_item(
                            u,
                            e.get("title").and_then(Value::as_str),
                            e.get("snippet").and_then(Value::as_str),
                        );
                    }
                }
            }
        }
    }
    if let Some(anns) = meta.get("citations").and_then(Value::as_array) {
        for a in anns {
            if let Some(m) = a.get("metadata")
                && let Some(u) = m.get("url").and_then(Value::as_str)
            {
                push_item(
                    u,
                    m.get("title").and_then(Value::as_str),
                    m.get("text").and_then(Value::as_str),
                );
            }
        }
    }
    out
}

fn collect_metadata_attachments(
    node_id: &str,
    msg: &Value,
    asset_refs: &mut Vec<ChatGptAssetRef>,
) {
    let Some(atts) = msg
        .get("metadata")
        .and_then(|m| m.get("attachments"))
        .and_then(Value::as_array)
    else {
        return;
    };

    let mut seen: HashSet<String> = asset_refs
        .iter()
        .filter(|r| r.node_id == node_id)
        .map(|r| r.file_id.clone())
        .collect();

    for att in atts {
        let Some(raw_id) = att.get("id").and_then(Value::as_str).map(str::trim) else {
            continue;
        };
        if raw_id.is_empty() {
            continue;
        }
        let file_id = extract_chatgpt_file_id(raw_id).unwrap_or_else(|| raw_id.to_string());
        if !seen.insert(file_id.clone()) {
            continue;
        }
        let filename = att
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.rsplit('/').next().unwrap_or(s).to_string());
        let mime_type = att
            .get("mime_type")
            .and_then(Value::as_str)
            .map(str::to_string);

        asset_refs.push(ChatGptAssetRef {
            node_id: node_id.to_string(),
            pointer: raw_id.to_string(),
            file_id,
            filename,
            mime_type,
        });
    }
}

struct IntermediateNode {
    id: String,
    raw_parent: Option<String>,
    role: Role,
    timestamp: Option<DateTime<Utc>>,
    thinking: Option<String>,
    content_md: String,
    is_intermediate_step: bool,
    step_label: Option<String>,
    metadata: Value,
}

pub fn parse_chatgpt_conversation(
    raw: &Value,
    external_id_fallback: Option<&str>,
    title_fallback: Option<&str>,
) -> Result<ParsedChatGptConversation, CoreError> {
    let now = Utc::now();
    let external_id = raw
        .get("conversation_id")
        .or_else(|| raw.get("id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or(external_id_fallback)
        .unwrap_or("unknown")
        .to_string();

    let title = raw
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or(title_fallback)
        .unwrap_or("Untitled Chat")
        .to_string();

    let created_at = timestamp_from_value(raw.get("create_time"), now);
    let updated_at = timestamp_from_value(
        raw.get("update_time").or_else(|| raw.get("create_time")),
        created_at,
    );
    let source_url = Some(format!("{CHATGPT_BASE_URL}/c/{external_id}"));

    let mapping = raw
        .get("mapping")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();

    let mut raw_parents: HashMap<String, Option<String>> = HashMap::with_capacity(mapping.len());
    let mut raw_children: HashMap<String, Vec<String>> = HashMap::with_capacity(mapping.len());
    for (k, v) in &mapping {
        raw_parents.insert(
            k.clone(),
            v.get("parent")
                .and_then(Value::as_str)
                .map(str::to_string),
        );
        let children = v
            .get("children")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        raw_children.insert(k.clone(), children);
    }

    let mut unknown_blocks = Vec::new();
    let mut asset_refs = Vec::new();
    let mut kept: BTreeMap<String, IntermediateNode> = BTreeMap::new();

    let mut detected_model: Option<String> = raw
        .get("default_model_slug")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "auto")
        .map(str::to_string);

    let mut sorted_keys: Vec<String> = mapping.keys().cloned().collect();
    sorted_keys.sort();

    for node_id in &sorted_keys {
        let Some(raw_node) = mapping.get(node_id) else {
            continue;
        };
        let Some(msg) = raw_node.get("message").filter(|m| !m.is_null()) else {
            continue;
        };

        let hidden = msg
            .get("metadata")
            .and_then(|m| m.get("is_visually_hidden_from_conversation"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if hidden {
            continue;
        }

        let before_assets = asset_refs.len();
        let (content_md, thinking) =
            extract_message_content(node_id, msg, &mut unknown_blocks, &mut asset_refs);
        collect_metadata_attachments(node_id, msg, &mut asset_refs);
        let has_assets = asset_refs.len() > before_assets;

        if content_md.is_empty() && thinking.is_none() && !has_assets {
            asset_refs.truncate(before_assets);
            continue;
        }

        let role = map_role(
            msg.get("author")
                .and_then(|a| a.get("role"))
                .and_then(Value::as_str),
            node_id,
            &mut unknown_blocks,
        );

        let model_slug = msg
            .get("metadata")
            .and_then(|m| m.get("model_slug"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());

        if detected_model.is_none()
            && role == Role::Assistant
            && let Some(slug) = model_slug
            && slug != "auto"
        {
            detected_model = Some(slug.to_string());
        }

        let content_type = msg
            .get("content")
            .and_then(|c| c.get("content_type"))
            .and_then(Value::as_str)
            .unwrap_or("text");
        let author_name = msg
            .get("author")
            .and_then(|a| a.get("name"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty());

        let mut meta_obj = serde_json::Map::new();
        if let Some(slug) = model_slug {
            meta_obj.insert("model_slug".to_string(), Value::String(slug.to_string()));
        }
        if let Some(name) = author_name {
            meta_obj.insert("author_name".to_string(), Value::String(name.to_string()));
        }
        let citations = collect_chatgpt_citations(msg);
        if !citations.is_empty() {
            meta_obj.insert("citations".to_string(), Value::Array(citations));
        }

        let is_intermediate_step = role == Role::Tool
            || (role == Role::Assistant
                && matches!(
                    content_type,
                    "thoughts" | "reasoning_recap" | "code" | "execution_output" | "system_error" | "stderr"
                ));

        let step_label = if role == Role::Tool {
            Some(
                author_name
                    .map(|n| format!("**Tool ({n}):**"))
                    .unwrap_or_else(|| "**Tool:**".to_string()),
            )
        } else if content_type == "code" {
            Some("**Step:**".to_string())
        } else {
            None
        };

        let ts = msg
            .get("create_time")
            .filter(|v| !v.is_null())
            .map(|v| timestamp_from_value(Some(v), created_at));

        kept.insert(
            node_id.clone(),
            IntermediateNode {
                id: node_id.clone(),
                raw_parent: raw_parents.get(node_id).cloned().flatten(),
                role,
                timestamp: ts,
                thinking,
                content_md,
                is_intermediate_step,
                step_label,
                metadata: if meta_obj.is_empty() {
                    Value::Null
                } else {
                    Value::Object(meta_obj)
                },
            },
        );
    }

    // Fold intermediate reasoning/tool steps (thoughts, reasoning_recap, code, tool outputs)
    // into the following assistant response's `thinking` block, preserving branches.
    loop {
        let mut merge_pair: Option<(String, String, String)> = None;
        for (node_id, item) in &kept {
            if !item.is_intermediate_step {
                continue;
            }
            let mut direct = Vec::new();
            let mut queue: VecDeque<String> = raw_children
                .get(node_id)
                .cloned()
                .unwrap_or_default()
                .into();
            let mut seen = HashSet::new();
            while let Some(cid) = queue.pop_front() {
                if !seen.insert(cid.clone()) {
                    continue;
                }
                if kept.contains_key(&cid) {
                    direct.push(cid);
                } else if let Some(next) = raw_children.get(&cid) {
                    queue.extend(next.iter().cloned());
                }
            }

            if direct.len() == 1
                && let Some(target) = kept.get(&direct[0])
                && (target.role == Role::Assistant || target.is_intermediate_step)
            {
                let mut parts = Vec::new();
                if let Some(t) = &item.thinking
                    && !t.is_empty()
                {
                    parts.push(t.clone());
                }
                if !item.content_md.is_empty() {
                    if let Some(lbl) = &item.step_label {
                        parts.push(format!("{lbl}\n{}", item.content_md));
                    } else {
                        parts.push(item.content_md.clone());
                    }
                }
                merge_pair = Some((node_id.clone(), direct[0].clone(), parts.join("\n\n")));
                break;
            }
        }

        if let Some((src_id, dst_id, src_thinking)) = merge_pair {
            if !src_thinking.is_empty()
                && let Some(dst) = kept.get_mut(&dst_id)
            {
                dst.thinking = Some(match &dst.thinking {
                    Some(existing) if !existing.is_empty() => format!("{src_thinking}\n\n{existing}"),
                    _ => src_thinking,
                });
            }
            for asset_ref in &mut asset_refs {
                if asset_ref.node_id == src_id {
                    asset_ref.node_id = dst_id.clone();
                }
            }
            kept.remove(&src_id);
        } else {
            break;
        }
    }

    let resolve_kept_ancestor = |start: Option<&str>| -> Option<String> {
        let mut visited = HashSet::new();
        let mut cur = start.map(str::to_string);
        while let Some(id) = cur {
            if !visited.insert(id.clone()) {
                break;
            }
            if kept.contains_key(&id) {
                return Some(id);
            }
            cur = raw_parents.get(&id).cloned().flatten();
        }
        None
    };

    let mut nodes: BTreeMap<String, MessageNode> = BTreeMap::new();
    let mut root_ids = Vec::new();

    for (node_id, item) in &kept {
        let parent_id = resolve_kept_ancestor(item.raw_parent.as_deref());
        if parent_id.is_none() {
            root_ids.push(node_id.clone());
        }
        nodes.insert(
            node_id.clone(),
            MessageNode {
                id: item.id.clone(),
                parent_id,
                children_ids: Vec::new(),
                role: item.role,
                timestamp: item.timestamp,
                thinking: item.thinking.clone(),
                content_md: item.content_md.clone(),
                attachments: Vec::new(),
                widgets: Vec::new(),
                metadata: item.metadata.clone(),
            },
        );
    }

    let node_ids: Vec<String> = nodes.keys().cloned().collect();
    for node_id in node_ids {
        if let Some(pid) = nodes.get(&node_id).and_then(|n| n.parent_id.clone())
            && let Some(parent) = nodes.get_mut(&pid)
        {
            parent.children_ids.push(node_id);
        }
    }

    for (parent_id, parent) in &mut nodes {
        if parent.children_ids.len() <= 1 {
            continue;
        }
        let order: HashMap<&str, usize> = raw_children
            .get(parent_id)
            .map(|v| v.iter().enumerate().map(|(i, id)| (id.as_str(), i)).collect())
            .unwrap_or_default();
        parent.children_ids.sort_by(|a, b| {
            let ia = order.get(a.as_str()).copied().unwrap_or(usize::MAX);
            let ib = order.get(b.as_str()).copied().unwrap_or(usize::MAX);
            ia.cmp(&ib).then_with(|| a.cmp(b))
        });
    }

    let active_leaf_id = raw
        .get("current_node")
        .and_then(Value::as_str)
        .and_then(|id| resolve_kept_ancestor(Some(id)))
        .or_else(|| nodes.keys().next_back().cloned());

    let mut document = ChatDocument {
        schema_version: CURRENT_CHAT_SCHEMA,
        id: format!("chatgpt_{external_id}"),
        external_id,
        provider: Provider::ChatGpt,
        title,
        model: detected_model,
        created_at,
        updated_at,
        source_url,
        content_hash: String::new(),
        root_ids,
        active_leaf_id,
        nodes,
        metadata: Value::Null,
        unknown_blocks,
    };
    document.refresh_content_hash()?;

    Ok(ParsedChatGptConversation {
        document,
        asset_refs,
    })
}

pub fn parse_chatgpt_conversations_export(
    raw: &Value,
) -> Result<Vec<ParsedChatGptConversation>, CoreError> {
    let arr = raw.as_array().ok_or_else(|| {
        CoreError::Sync("Ожидался JSON-массив разговоров из conversations.json".to_string())
    })?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        out.push(parse_chatgpt_conversation(item, None, None)?);
    }
    Ok(out)
}
