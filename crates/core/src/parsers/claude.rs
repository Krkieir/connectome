use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{
    CURRENT_CHAT_SCHEMA, ChatDocument, CoreError, MessageNode, Provider, Role, UnknownBlock,
    WidgetKind, WidgetRef,
};

fn parse_ts(val: Option<&Value>, fallback: DateTime<Utc>) -> DateTime<Utc> {
    val.and_then(Value::as_str)
        .and_then(|s| DateTime::parse_from_rfc3339(s.trim()).ok())
        .map(|dt| dt.with_timezone(&Utc))
        .unwrap_or(fallback)
}

fn map_sender_role(sender: &str) -> Role {
    match sender.trim().to_ascii_lowercase().as_str() {
        "human" | "user" => Role::User,
        "assistant" | "claude" => Role::Assistant,
        "system" => Role::System,
        "tool" => Role::Tool,
        _ => Role::Assistant,
    }
}

fn detect_widget_kind(mime_or_type: &str) -> WidgetKind {
    let lower = mime_or_type.to_ascii_lowercase();
    if lower.contains("svg") {
        WidgetKind::Svg
    } else if lower.contains("html") || lower.contains("react") {
        WidgetKind::Html
    } else if lower.contains("canvas") {
        WidgetKind::Canvas
    } else {
        WidgetKind::Other
    }
}

/// Parses a single Claude (`claude.ai`) JSON conversation export into a `ChatDocument`.
///
/// Supports `text`, `thinking`, `tool_use`, `tool_result`, `citations`, `attachments`/`files`,
/// and embedded artifact metadata. Unrecognized content block types are preserved in
/// `unknown_blocks` without dropping data.
pub fn parse_claude_conversation(val: &Value) -> Result<ChatDocument, CoreError> {
    let obj = val
        .as_object()
        .ok_or_else(|| CoreError::Sync("Claude conversation must be a JSON object".to_string()))?;

    let external_id = obj
        .get("uuid")
        .or_else(|| obj.get("id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| CoreError::Sync("Claude conversation missing uuid/id".to_string()))?
        .to_string();

    let title = obj
        .get("name")
        .or_else(|| obj.get("title"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Claude conversation")
        .to_string();

    let now = Utc::now();
    let created_at = parse_ts(obj.get("created_at"), now);
    let updated_at = parse_ts(obj.get("updated_at"), created_at);
    let model = obj
        .get("model")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    let mut nodes: BTreeMap<String, MessageNode> = BTreeMap::new();
    let mut root_ids: Vec<String> = Vec::new();
    let mut prev_id: Option<String> = None;
    let mut unknown_blocks: Vec<UnknownBlock> = Vec::new();

    let messages = obj
        .get("chat_messages")
        .or_else(|| obj.get("messages"))
        .and_then(Value::as_array)
        .map(|v| v.as_slice())
        .unwrap_or(&[]);

    for (idx, msg) in messages.iter().enumerate() {
        let Some(m) = msg.as_object() else {
            unknown_blocks.push(UnknownBlock {
                context: format!("claude_message_{idx}"),
                raw: msg.clone(),
            });
            continue;
        };

        let node_id = m
            .get("uuid")
            .or_else(|| m.get("id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("msg_{idx}"));

        let role = m
            .get("sender")
            .or_else(|| m.get("role"))
            .and_then(Value::as_str)
            .map(map_sender_role)
            .unwrap_or(Role::Assistant);

        let ts = m
            .get("created_at")
            .or_else(|| m.get("updated_at"))
            .and_then(Value::as_str)
            .and_then(|s| DateTime::parse_from_rfc3339(s.trim()).ok())
            .map(|dt| dt.with_timezone(&Utc));

        let mut text_parts: Vec<String> = Vec::new();
        let mut thinking_parts: Vec<String> = Vec::new();
        let mut citations: Vec<Value> = Vec::new();
        let mut tool_calls: Vec<Value> = Vec::new();
        let mut widgets: Vec<WidgetRef> = Vec::new();
        let mut meta = serde_json::Map::new();

        if let Some(blocks) = m.get("content").and_then(Value::as_array) {
            for (b_idx, block) in blocks.iter().enumerate() {
                let Some(b) = block.as_object() else {
                    unknown_blocks.push(UnknownBlock {
                        context: format!("claude_content_{node_id}_{b_idx}"),
                        raw: block.clone(),
                    });
                    continue;
                };
                let btype = b
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();
                match btype.as_str() {
                    "text" => {
                        if let Some(t) = b.get("text").and_then(Value::as_str)
                            && !t.is_empty()
                        {
                            text_parts.push(t.to_string());
                        }
                        if let Some(cits) = b.get("citations").and_then(Value::as_array) {
                            for c in cits {
                                citations.push(c.clone());
                            }
                        }
                    }
                    "thinking" => {
                        if let Some(t) = b
                            .get("thinking")
                            .or_else(|| b.get("text"))
                            .and_then(Value::as_str)
                            && !t.trim().is_empty()
                        {
                            thinking_parts.push(t.trim().to_string());
                        }
                    }
                    "tool_use" => {
                        let name = b
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("tool")
                            .to_string();
                        let input = b.get("input").cloned().unwrap_or(Value::Null);
                        tool_calls.push(json!({ "name": name, "args": input }));
                    }
                    "tool_result" => {
                        let content_str = b
                            .get("content")
                            .map(|v| {
                                if let Some(s) = v.as_str() {
                                    s.to_string()
                                } else {
                                    v.to_string()
                                }
                            })
                            .unwrap_or_default();
                        if !content_str.trim().is_empty() {
                            text_parts.push(format!(
                                "<details>\n<summary>Tool result</summary>\n\n```\n{}\n```\n\n</details>",
                                content_str.trim()
                            ));
                        }
                    }
                    "artifact" => {
                        let art_title = b
                            .get("title")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(ToString::to_string);
                        let art_type = b
                            .get("artifact_type")
                            .or_else(|| b.get("mime_type"))
                            .and_then(Value::as_str)
                            .unwrap_or("text/html");
                        let art_body = b
                            .get("content")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        let sha = hex::encode(Sha256::digest(art_body.as_bytes()));
                        let kind = detect_widget_kind(art_type);
                        if !art_body.is_empty()
                            && matches!(kind, WidgetKind::Html | WidgetKind::Svg)
                        {
                            widgets.push(WidgetRef {
                                id: b
                                    .get("id")
                                    .and_then(Value::as_str)
                                    .map(ToString::to_string)
                                    .unwrap_or_else(|| format!("art_{idx}_{b_idx}")),
                                sha256: sha.clone(),
                                title: art_title.clone(),
                                kind,
                                relative_path: format!("widgets/{sha}.html"),
                                vendor_hashes: vec![],
                            });
                        }
                        if !art_body.trim().is_empty() {
                            let label = art_title.as_deref().unwrap_or("Artifact");
                            text_parts.push(format!("### {label}\n\n{art_body}"));
                        }
                    }
                    _ => {
                        unknown_blocks.push(UnknownBlock {
                            context: format!("claude_block_{}", if btype.is_empty() { "unknown" } else { &btype }),
                            raw: block.clone(),
                        });
                    }
                }
            }
        }

        if text_parts.is_empty()
            && let Some(raw_text) = m.get("text").and_then(Value::as_str)
            && !raw_text.is_empty()
        {
            text_parts.push(raw_text.to_string());
        }

        if !citations.is_empty() {
            meta.insert("citations".to_string(), Value::Array(citations));
        }
        if !tool_calls.is_empty() {
            meta.insert("tool_calls".to_string(), Value::Array(tool_calls));
        }
        for key in ["attachments", "files"] {
            if let Some(arr) = m.get(key).and_then(Value::as_array)
                && !arr.is_empty()
            {
                meta.insert(key.to_string(), Value::Array(arr.clone()));
            }
        }

        if let Some(ref pid) = prev_id
            && let Some(parent) = nodes.get_mut(pid)
        {
            parent.children_ids.push(node_id.clone());
        } else {
            root_ids.push(node_id.clone());
        }

        let node = MessageNode {
            id: node_id.clone(),
            parent_id: prev_id.clone(),
            children_ids: vec![],
            role,
            timestamp: ts,
            thinking: (!thinking_parts.is_empty()).then(|| thinking_parts.join("\n\n")),
            content_md: text_parts.join("\n\n"),
            attachments: vec![],
            widgets,
            metadata: if meta.is_empty() {
                Value::Null
            } else {
                Value::Object(meta)
            },
        };
        nodes.insert(node_id.clone(), node);
        prev_id = Some(node_id);
    }

    let mut doc = ChatDocument {
        schema_version: CURRENT_CHAT_SCHEMA,
        id: format!("claude_{external_id}"),
        external_id: external_id.clone(),
        provider: Provider::Claude,
        title,
        model,
        created_at,
        updated_at,
        source_url: Some(format!("https://claude.ai/chat/{external_id}")),
        content_hash: String::new(),
        root_ids,
        active_leaf_id: prev_id,
        nodes,
        metadata: Value::Null,
        unknown_blocks,
    };
    doc.refresh_content_hash()?;
    Ok(doc)
}

/// Parses a Claude `conversations.json` export array (or single conversation object).
pub fn parse_claude_export(raw_json: &str) -> Result<Vec<ChatDocument>, CoreError> {
    let val: Value = serde_json::from_str(raw_json)?;
    if let Some(arr) = val.as_array() {
        let mut docs = Vec::with_capacity(arr.len());
        for item in arr {
            docs.push(parse_claude_conversation(item)?);
        }
        Ok(docs)
    } else if val.is_object() {
        Ok(vec![parse_claude_conversation(&val)?])
    } else {
        Err(CoreError::Sync(
            "Expected Claude JSON export object or array".to_string(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_claude_conversation_with_thinking_tools_citations_artifact_and_unknown() {
        let raw = r#"{
          "uuid": "c-100",
          "name": "Architecture Review",
          "model": "claude-sonnet-4",
          "created_at": "2026-01-01T10:00:00Z",
          "updated_at": "2026-01-01T10:05:00Z",
          "chat_messages": [
            {
              "uuid": "m-1",
              "sender": "human",
              "text": "Build an SVG badge",
              "created_at": "2026-01-01T10:00:00Z",
              "files": [{ "file_name": "spec.md", "file_size": 120 }]
            },
            {
              "uuid": "m-2",
              "sender": "assistant",
              "created_at": "2026-01-01T10:01:00Z",
              "content": [
                { "type": "thinking", "thinking": "Planning clean layout." },
                { "type": "tool_use", "name": "web_search", "input": { "query": "svg badge" } },
                { "type": "text", "text": "Here is your badge.", "citations": [{ "url": "https://example.com", "title": "Example" }] },
                { "type": "artifact", "id": "a1", "title": "Badge", "artifact_type": "image/svg+xml", "content": "<svg></svg>" },
                { "type": "future_widget", "foo": "bar" }
              ]
            }
          ]
        }"#;

        let docs = parse_claude_export(raw).expect("parse ok");
        assert_eq!(docs.len(), 1);
        let doc = &docs[0];
        assert_eq!(doc.id, "claude_c-100");
        assert_eq!(doc.provider, Provider::Claude);
        assert_eq!(doc.nodes.len(), 2);
        assert_eq!(doc.unknown_blocks.len(), 1);
        assert_eq!(doc.unknown_blocks[0].context, "claude_block_future_widget");

        let reply = doc.nodes.get("m-2").expect("assistant node");
        assert_eq!(reply.thinking.as_deref(), Some("Planning clean layout."));
        assert_eq!(reply.widgets.len(), 1);
        assert_eq!(reply.widgets[0].kind, WidgetKind::Svg);
        assert!(reply.metadata.get("tool_calls").is_some());
        assert!(reply.metadata.get("citations").is_some());
        assert_eq!(doc.content_hash.len(), 64);
    }
}
