use std::collections::BTreeMap;

use chrono::{DateTime, TimeZone, Utc};
use serde_json::{Value, json};

use crate::{
    AttachmentRef, CURRENT_CHAT_SCHEMA, ChatDocument, CoreError, MessageNode, Provider, Role,
    UnknownBlock,
};

fn ts_from_value(val: Option<&Value>, fallback: DateTime<Utc>) -> DateTime<Utc> {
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

fn infer_mime_from_file_entry(f: &Value, filename: &str) -> String {
    if let Some(explicit) = f
        .get("mime_type")
        .or_else(|| f.get("content_type"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return explicit.to_string();
    }
    let ext = filename
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg".to_string(),
        "png" => "image/png".to_string(),
        "webp" => "image/webp".to_string(),
        "gif" => "image/gif".to_string(),
        "svg" => "image/svg+xml".to_string(),
        "pdf" => "application/pdf".to_string(),
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document".to_string(),
        "doc" => "application/msword".to_string(),
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet".to_string(),
        "xls" => "application/vnd.ms-excel".to_string(),
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation".to_string(),
        "txt" | "log" => "text/plain".to_string(),
        "md" => "text/markdown".to_string(),
        "csv" => "text/csv".to_string(),
        "json" => "application/json".to_string(),
        _ => {
            if f.get("is_image").and_then(Value::as_bool).unwrap_or(false) {
                "image/jpeg".to_string()
            } else {
                "application/octet-stream".to_string()
            }
        }
    }
}

struct ExtractedFragments {
    content_md: String,
    thinking: Option<String>,
    thinking_elapsed_secs: Option<f64>,
    files: Vec<Value>,
    attachments: Vec<AttachmentRef>,
    citations: Vec<Value>,
    search_queries: Vec<String>,
    tips: Vec<String>,
}

fn push_unique_ds_citation(citations: &mut Vec<Value>, raw: &Value) {
    let url = raw.get("url").and_then(Value::as_str).unwrap_or("").trim();
    let cite_idx = raw.get("cite_index").and_then(Value::as_u64);
    if url.is_empty() {
        return;
    }
    if citations.iter().any(|existing| {
        let e_url = existing.get("url").and_then(Value::as_str).unwrap_or("");
        let e_idx = existing.get("cite_index").and_then(Value::as_u64);
        e_url == url && e_idx == cite_idx
    }) {
        return;
    }
    let mut obj = serde_json::Map::new();
    obj.insert("url".to_string(), json!(url));
    if let Some(t) = raw.get("title").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
        obj.insert("title".to_string(), json!(t.trim()));
    }
    if let Some(s) = raw.get("snippet").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
        obj.insert("snippet".to_string(), json!(s.trim()));
    }
    if let Some(idx) = cite_idx {
        obj.insert("cite_index".to_string(), json!(idx));
    }
    if let Some(sn) = raw.get("site_name").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
        obj.insert("site_name".to_string(), json!(sn.trim()));
    }
    if let Some(pub_at) = raw.get("published_at").filter(|v| !v.is_null()) {
        obj.insert("published_at".to_string(), pub_at.clone());
    }
    citations.push(Value::Object(obj));
}

fn extract_fragments(
    fragments: &[Value],
    unknown: &mut Vec<UnknownBlock>,
    node_id: &str,
) -> ExtractedFragments {
    let mut contents = Vec::new();
    let mut thoughts = Vec::new();
    let mut thinking_elapsed_secs: Option<f64> = None;
    let mut files = Vec::new();
    let mut attachments = Vec::new();
    let mut citations = Vec::new();
    let mut search_queries = Vec::new();
    let mut tips = Vec::new();

    for frag in fragments {
        let ftype = frag
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_uppercase();
        match ftype.as_str() {
            "THINK" => {
                if let Some(c) = frag.get("content").and_then(Value::as_str)
                    && !c.trim().is_empty()
                {
                    thoughts.push(c.trim().to_string());
                }
                if let Some(secs) = frag.get("elapsed_secs").and_then(Value::as_f64)
                    && secs.is_finite()
                    && secs > 0.0
                {
                    thinking_elapsed_secs =
                        Some(thinking_elapsed_secs.unwrap_or(0.0) + secs);
                }
            }
            "REQUEST" | "RESPONSE" => {
                if let Some(c) = frag.get("content").and_then(Value::as_str)
                    && !c.trim().is_empty()
                {
                    contents.push(c.trim().to_string());
                }
            }
            "SEARCH" => {
                if let Some(queries) = frag.get("queries").and_then(Value::as_array) {
                    for q in queries {
                        let q_str = q
                            .as_str()
                            .or_else(|| q.get("query").and_then(Value::as_str))
                            .map(str::trim)
                            .filter(|s| !s.is_empty());
                        if let Some(s) = q_str
                            && !search_queries.iter().any(|existing| existing == s)
                        {
                            search_queries.push(s.to_string());
                        }
                    }
                }
                if let Some(results) = frag.get("results").and_then(Value::as_array) {
                    for res in results {
                        push_unique_ds_citation(&mut citations, res);
                    }
                }
            }
            "TIP" => {
                if let Some(c) = frag.get("content").and_then(Value::as_str)
                    && !c.trim().is_empty()
                {
                    tips.push(c.trim().to_string());
                }
            }
            "FILE" => {
                if let Some(arr) = frag.get("files").and_then(Value::as_array) {
                    for (idx, f) in arr.iter().enumerate() {
                        files.push(f.clone());
                        let name = f
                            .get("file_name")
                            .or_else(|| f.get("name"))
                            .or_else(|| f.get("filename"))
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty());
                        if let Some(name) = name {
                            contents.push(format!("*[File: {name}]*"));
                            let file_id = f
                                .get("id")
                                .or_else(|| f.get("file_id"))
                                .and_then(|v| match v {
                                    Value::String(s) => {
                                        let trimmed = s.trim();
                                        (!trimmed.is_empty()).then(|| trimmed.to_string())
                                    }
                                    Value::Number(n) => Some(n.to_string()),
                                    _ => None,
                                })
                                .unwrap_or_else(|| format!("{node_id}_file_{idx}"));
                            let direct_url = ["download_url", "file_url", "url", "preview_url", "signed_url"]
                                .iter()
                                .find_map(|k| {
                                    f.get(*k)
                                        .and_then(Value::as_str)
                                        .map(str::trim)
                                        .filter(|u| u.starts_with("https://") || u.starts_with("http://"))
                                })
                                .unwrap_or("")
                                .to_string();
                            let mime_type = infer_mime_from_file_entry(f, name);
                            let size_bytes = f
                                .get("file_size")
                                .or_else(|| f.get("size"))
                                .and_then(Value::as_u64)
                                .unwrap_or(0);
                            attachments.push(AttachmentRef {
                                id: file_id,
                                sha256: String::new(),
                                filename: name.to_string(),
                                mime_type,
                                size_bytes,
                                relative_path: direct_url,
                            });
                        }
                    }
                }
            }
            other => {
                if let Some(c) = frag.get("content").and_then(Value::as_str)
                    && !c.trim().is_empty()
                {
                    contents.push(c.trim().to_string());
                } else if !other.is_empty() {
                    unknown.push(UnknownBlock {
                        context: format!("deepseek.node[{node_id}].fragment[{other}]"),
                        raw: frag.clone(),
                    });
                }
            }
        }
    }

    citations.sort_by_key(|c| c.get("cite_index").and_then(Value::as_u64).unwrap_or(u64::MAX));
    let thinking = (!thoughts.is_empty()).then(|| thoughts.join("\n\n"));
    ExtractedFragments {
        content_md: contents.join("\n\n"),
        thinking,
        thinking_elapsed_secs,
        files,
        attachments,
        citations,
        search_queries,
        tips,
    }
}

fn map_ds_role(raw: Option<&str>) -> Role {
    match raw.unwrap_or("").to_ascii_uppercase().as_str() {
        "USER" => Role::User,
        "SYSTEM" => Role::System,
        "TOOL" => Role::Tool,
        _ => Role::Assistant,
    }
}

fn pick_active_leaf_id(nodes: &BTreeMap<String, MessageNode>) -> Option<String> {
    nodes
        .values()
        .filter(|n| !n.children_ids.iter().any(|c| nodes.contains_key(c)))
        .max_by_key(|n| {
            let numeric_id = n
                .id
                .strip_prefix("ds_")
                .unwrap_or(&n.id)
                .parse::<u64>()
                .ok();
            (n.timestamp, numeric_id, n.id.as_str())
        })
        .map(|n| n.id.clone())
}

/// Parses a DeepSeek live API `history_messages` response (`data.biz_data.{chat_session, chat_messages}`).
fn parse_deepseek_live_history(biz_data: &Value) -> Result<ChatDocument, CoreError> {
    let now = Utc::now();
    let session = biz_data.get("chat_session").unwrap_or(&Value::Null);
    let ext_id = session
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("unknown")
        .to_string();
    let title = session
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("DeepSeek Chat")
        .to_string();
    let model = session
        .get("model_type")
        .and_then(Value::as_str)
        .map(ToString::to_string);
    let created_at = ts_from_value(session.get("inserted_at"), now);
    let updated_at = ts_from_value(session.get("updated_at"), created_at);

    let msgs = biz_data
        .get("chat_messages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut nodes: BTreeMap<String, MessageNode> = BTreeMap::new();
    let mut root_ids: Vec<String> = Vec::new();
    let mut unknown_blocks: Vec<UnknownBlock> = Vec::new();

    for m in &msgs {
        let mid = m
            .get("message_id")
            .map(|v| match v {
                Value::Number(n) => format!("ds_{n}"),
                Value::String(s) => format!("ds_{s}"),
                _ => "ds_msg".to_string(),
            })
            .unwrap_or_else(|| format!("ds_{}", nodes.len()));
        let parent_id = m.get("parent_id").and_then(|v| {
            if v.is_null() {
                None
            } else if let Some(n) = v.as_u64() {
                Some(format!("ds_{n}"))
            } else {
                v.as_str().filter(|s| !s.is_empty()).map(|s| format!("ds_{s}"))
            }
        });
        let role = map_ds_role(m.get("role").and_then(Value::as_str));
        let ts = Some(ts_from_value(m.get("inserted_at"), created_at));
        let frags = m
            .get("fragments")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let extracted = extract_fragments(frags, &mut unknown_blocks, &mid);

        let mut meta = serde_json::Map::new();
        if let Some(mod_s) = m.get("model").and_then(Value::as_str) {
            meta.insert("model".to_string(), json!(mod_s));
        }
        if !extracted.files.is_empty() {
            meta.insert("files".to_string(), Value::Array(extracted.files));
        }
        if !extracted.citations.is_empty() {
            meta.insert("citations".to_string(), Value::Array(extracted.citations));
        }
        if !extracted.search_queries.is_empty() {
            meta.insert("search_queries".to_string(), json!(extracted.search_queries));
        }
        if let Some(secs) = extracted.thinking_elapsed_secs {
            meta.insert("thinking_elapsed_secs".to_string(), json!(secs));
        }
        if !extracted.tips.is_empty() {
            meta.insert("tips".to_string(), json!(extracted.tips));
        }
        if let Some(se) = m.get("search_enabled") {
            meta.insert("search_enabled".to_string(), se.clone());
        }

        if parent_id.is_none() {
            root_ids.push(mid.clone());
        }
        nodes.insert(
            mid.clone(),
            MessageNode {
                id: mid.clone(),
                parent_id,
                children_ids: Vec::new(),
                role,
                timestamp: ts,
                thinking: extracted.thinking,
                content_md: extracted.content_md,
                attachments: extracted.attachments,
                widgets: Vec::new(),
                metadata: if meta.is_empty() { Value::Null } else { Value::Object(meta) },
            },
        );
    }

    // Wire children_ids deterministically
    let edges: Vec<(String, String)> = nodes
        .values()
        .filter_map(|n| n.parent_id.clone().map(|p| (p, n.id.clone())))
        .collect();
    for (p, c) in edges {
        if let Some(parent) = nodes.get_mut(&p)
            && !parent.children_ids.contains(&c)
        {
            parent.children_ids.push(c);
        }
    }

    let active_leaf_id = pick_active_leaf_id(&nodes);

    let mut doc = ChatDocument {
        schema_version: CURRENT_CHAT_SCHEMA,
        id: format!("deepseek_{ext_id}"),
        external_id: ext_id.clone(),
        provider: Provider::DeepSeek,
        title,
        model,
        created_at,
        updated_at,
        source_url: Some(format!("https://chat.deepseek.com/a/chat/s/{ext_id}")),
        content_hash: String::new(),
        root_ids,
        active_leaf_id,
        nodes,
        metadata: json!({ "source_format": "deepseek_history_messages" }),
        unknown_blocks,
    };
    doc.refresh_content_hash()?;
    Ok(doc)
}

/// Parses a single DeepSeek official export conversation (`{ id, title, inserted_at, updated_at, mapping: {...} }`).
pub fn parse_deepseek_conversation(raw: &Value) -> Result<ChatDocument, CoreError> {
    if let Some(biz_data) = raw.get("data").and_then(|d| d.get("biz_data"))
        && biz_data.get("chat_messages").is_some()
    {
        return parse_deepseek_live_history(biz_data);
    }
    if raw.get("chat_messages").is_some() {
        return parse_deepseek_live_history(raw);
    }

    let now = Utc::now();
    let ext_id = raw
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("unknown")
        .to_string();
    let title = raw
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("DeepSeek Chat")
        .to_string();
    let created_at = ts_from_value(raw.get("inserted_at").or_else(|| raw.get("created_at")), now);
    let updated_at = ts_from_value(raw.get("updated_at"), created_at);

    let mut nodes: BTreeMap<String, MessageNode> = BTreeMap::new();
    let mut root_ids: Vec<String> = Vec::new();
    let mut unknown_blocks: Vec<UnknownBlock> = Vec::new();
    let mut model_name: Option<String> = None;

    if let Some(mapping) = raw.get("mapping").and_then(Value::as_object) {
        for (nid, entry) in mapping {
            let msg = entry.get("message");
            let Some(msg_obj) = msg.filter(|v| !v.is_null()) else {
                continue;
            };
            let parent_id = entry
                .get("parent")
                .and_then(Value::as_str)
                .filter(|p| !p.is_empty() && *p != "root")
                .map(ToString::to_string);
            let children_ids: Vec<String> = entry
                .get("children")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(ToString::to_string)
                .collect();

            if let Some(m) = msg_obj.get("model").and_then(Value::as_str)
                && !m.is_empty()
            {
                model_name = Some(m.to_string());
            }

            let frags = msg_obj
                .get("fragments")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let mut extracted = extract_fragments(frags, &mut unknown_blocks, nid);

            if extracted.content_md.is_empty()
                && let Some(c) = msg_obj.get("content").and_then(Value::as_str)
            {
                extracted.content_md = c.trim().to_string();
            }

            let role = map_ds_role(
                msg_obj
                    .get("role")
                    .and_then(Value::as_str)
                    .or_else(|| {
                        if frags
                            .iter()
                            .any(|f| f.get("type").and_then(Value::as_str) == Some("REQUEST"))
                        {
                            Some("USER")
                        } else {
                            Some("ASSISTANT")
                        }
                    }),
            );
            let ts = Some(ts_from_value(
                msg_obj.get("inserted_at").or_else(|| msg_obj.get("created_at")),
                created_at,
            ));

            if parent_id.is_none()
                || !mapping
                    .get(parent_id.as_deref().unwrap_or(""))
                    .is_some_and(|e| e.get("message").is_some_and(|m| !m.is_null()))
            {
                root_ids.push(nid.clone());
            }

            let mut meta = serde_json::Map::new();
            if !extracted.files.is_empty() {
                meta.insert("files".to_string(), Value::Array(extracted.files));
            }
            if !extracted.citations.is_empty() {
                meta.insert("citations".to_string(), Value::Array(extracted.citations));
            }
            if !extracted.search_queries.is_empty() {
                meta.insert("search_queries".to_string(), json!(extracted.search_queries));
            }
            if let Some(secs) = extracted.thinking_elapsed_secs {
                meta.insert("thinking_elapsed_secs".to_string(), json!(secs));
            }
            if !extracted.tips.is_empty() {
                meta.insert("tips".to_string(), json!(extracted.tips));
            }

            nodes.insert(
                nid.clone(),
                MessageNode {
                    id: nid.clone(),
                    parent_id,
                    children_ids,
                    role,
                    timestamp: ts,
                    thinking: extracted.thinking,
                    content_md: extracted.content_md,
                    attachments: extracted.attachments,
                    widgets: Vec::new(),
                    metadata: if meta.is_empty() {
                        Value::Null
                    } else {
                        Value::Object(meta)
                    },
                },
            );
        }
    }

    // Ids are numeric strings, so map order ("10" < "2") says nothing about recency.
    let active_leaf_id = pick_active_leaf_id(&nodes);
    let mut doc = ChatDocument {
        schema_version: CURRENT_CHAT_SCHEMA,
        id: format!("deepseek_{ext_id}"),
        external_id: ext_id.clone(),
        provider: Provider::DeepSeek,
        title,
        model: model_name,
        created_at,
        updated_at,
        source_url: Some(format!("https://chat.deepseek.com/a/chat/s/{ext_id}")),
        content_hash: String::new(),
        root_ids,
        active_leaf_id,
        nodes,
        metadata: json!({ "source_format": "deepseek_export_mapping" }),
        unknown_blocks,
    };
    doc.refresh_content_hash()?;
    Ok(doc)
}

/// Parses a DeepSeek JSON export (either an array of conversations, `{ conversations: [...] }`, or a single conversation).
pub fn parse_deepseek_export(raw: &Value) -> Result<Vec<ChatDocument>, CoreError> {
    if let Some(arr) = raw.as_array() {
        return arr.iter().map(parse_deepseek_conversation).collect();
    }
    if let Some(arr) = raw.get("conversations").and_then(Value::as_array) {
        return arr.iter().map(parse_deepseek_conversation).collect();
    }
    Ok(vec![parse_deepseek_conversation(raw)?])
}
