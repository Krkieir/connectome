use std::collections::BTreeMap;

use chrono::{DateTime, TimeZone, Utc};
use serde_json::{Value, json};

use crate::{
    CURRENT_CHAT_SCHEMA, ChatDocument, CoreError, MessageNode, Provider, Role, UnknownBlock,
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

fn extract_fragments_text(fragments: &[Value], unknown: &mut Vec<UnknownBlock>, node_id: &str) -> (String, Option<String>, Vec<Value>) {
    let mut contents = Vec::new();
    let mut thoughts = Vec::new();
    let mut files = Vec::new();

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
            }
            "REQUEST" | "RESPONSE" => {
                if let Some(c) = frag.get("content").and_then(Value::as_str)
                    && !c.trim().is_empty()
                {
                    contents.push(c.trim().to_string());
                }
            }
            "FILE" => {
                if let Some(arr) = frag.get("files").and_then(Value::as_array) {
                    for f in arr {
                        files.push(f.clone());
                        if let Some(name) = f
                            .get("file_name")
                            .or_else(|| f.get("name"))
                            .or_else(|| f.get("filename"))
                            .and_then(Value::as_str)
                            .filter(|s| !s.trim().is_empty())
                        {
                            contents.push(format!("*[File: {name}]*"));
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

    let thinking = (!thoughts.is_empty()).then(|| thoughts.join("\n\n"));
    (contents.join("\n\n"), thinking, files)
}

fn map_ds_role(raw: Option<&str>) -> Role {
    match raw.unwrap_or("").to_ascii_uppercase().as_str() {
        "USER" => Role::User,
        "SYSTEM" => Role::System,
        "TOOL" => Role::Tool,
        _ => Role::Assistant,
    }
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
    let mut last_id: Option<String> = None;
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
        let (content_md, thinking, files) = extract_fragments_text(frags, &mut unknown_blocks, &mid);

        let mut meta = serde_json::Map::new();
        if let Some(mod_s) = m.get("model").and_then(Value::as_str) {
            meta.insert("model".to_string(), json!(mod_s));
        }
        if !files.is_empty() {
            meta.insert("files".to_string(), Value::Array(files));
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
                thinking,
                content_md,
                attachments: Vec::new(),
                widgets: Vec::new(),
                metadata: if meta.is_empty() { Value::Null } else { Value::Object(meta) },
            },
        );
        last_id = Some(mid);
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
        active_leaf_id: last_id,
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
            let (mut content_md, thinking, files) =
                extract_fragments_text(frags, &mut unknown_blocks, nid);

            if content_md.is_empty()
                && let Some(c) = msg_obj.get("content").and_then(Value::as_str)
            {
                content_md = c.trim().to_string();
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

            if parent_id.is_none() || !mapping.get(parent_id.as_deref().unwrap_or("")).is_some_and(|e| e.get("message").is_some_and(|m| !m.is_null())) {
                root_ids.push(nid.clone());
            }

            nodes.insert(
                nid.clone(),
                MessageNode {
                    id: nid.clone(),
                    parent_id,
                    children_ids,
                    role,
                    timestamp: ts,
                    thinking,
                    content_md,
                    attachments: Vec::new(),
                    widgets: Vec::new(),
                    metadata: if files.is_empty() {
                        Value::Null
                    } else {
                        json!({ "files": files })
                    },
                },
            );
        }
    }

    // Ids are numeric strings, so map order ("10" < "2") says nothing about recency.
    let active_leaf_id = nodes
        .values()
        .filter(|n| !n.children_ids.iter().any(|c| nodes.contains_key(c)))
        .max_by_key(|n| (n.timestamp, n.id.parse::<u64>().ok(), n.id.as_str()))
        .map(|n| n.id.clone());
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
