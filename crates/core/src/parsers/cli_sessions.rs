//! Read-only parsers for local CLI agent session logs (Claude Code, Codex, OpenCode).
//!
//! Note: these parsers are implemented from documented JSONL/JSON session schemas and tested
//! against anonymized synthetic fixtures. Real on-disk formats may vary across CLI versions;
//! unrecognized events are preserved in `ChatDocument::unknown_blocks` without panicking.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use crate::{
    CURRENT_CHAT_SCHEMA, ChatDocument, CoreError, MessageNode, Provider, Role, UnknownBlock,
};

fn parse_ts_opt(val: Option<&Value>) -> Option<DateTime<Utc>> {
    let s = val.and_then(Value::as_str)?.trim();
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|dt| dt.with_timezone(&Utc))
}

fn extract_text_content(val: Option<&Value>) -> String {
    let Some(v) = val else {
        return String::new();
    };
    if let Some(s) = v.as_str() {
        return s.to_string();
    }
    if let Some(arr) = v.as_array() {
        let mut parts = Vec::new();
        for item in arr {
            if let Some(s) = item.as_str() {
                parts.push(s.to_string());
            } else if let Some(t) = item.get("text").and_then(Value::as_str) {
                parts.push(t.to_string());
            }
        }
        return parts.join("\n\n");
    }
    String::new()
}

fn build_linear_doc(
    external_id: &str,
    provider: Provider,
    source_tag: &str,
    title: String,
    model: Option<String>,
    items: Vec<(String, Role, Option<DateTime<Utc>>, Option<String>, String, Value)>,
    unknown_blocks: Vec<UnknownBlock>,
) -> Result<ChatDocument, CoreError> {
    let now = Utc::now();
    let created_at = items
        .iter()
        .find_map(|(_, _, ts, _, _, _)| *ts)
        .unwrap_or(now);
    let updated_at = items
        .iter()
        .rev()
        .find_map(|(_, _, ts, _, _, _)| *ts)
        .unwrap_or(created_at);

    let mut nodes: BTreeMap<String, MessageNode> = BTreeMap::new();
    let mut root_ids = Vec::new();
    let mut prev_id: Option<String> = None;

    for (id, role, ts, thinking, content_md, metadata) in items {
        if let Some(ref pid) = prev_id
            && let Some(parent) = nodes.get_mut(pid)
        {
            parent.children_ids.push(id.clone());
        } else {
            root_ids.push(id.clone());
        }
        nodes.insert(
            id.clone(),
            MessageNode {
                id: id.clone(),
                parent_id: prev_id.clone(),
                children_ids: vec![],
                role,
                timestamp: ts,
                thinking,
                content_md,
                attachments: vec![],
                widgets: vec![],
                metadata,
            },
        );
        prev_id = Some(id);
    }

    let mut doc = ChatDocument {
        schema_version: CURRENT_CHAT_SCHEMA,
        id: format!("{source_tag}_{external_id}"),
        external_id: external_id.to_string(),
        provider,
        title,
        model,
        created_at,
        updated_at,
        source_url: None,
        content_hash: String::new(),
        root_ids,
        active_leaf_id: prev_id,
        nodes,
        metadata: json!({ "cli_source": source_tag }),
        unknown_blocks,
    };
    doc.refresh_content_hash()?;
    Ok(doc)
}

/// Parses a read-only Claude Code JSONL session transcript.
pub fn parse_claude_code_jsonl(session_id: &str, jsonl: &str) -> Result<ChatDocument, CoreError> {
    let mut items = Vec::new();
    let mut unknown = Vec::new();
    let mut title: Option<String> = None;
    let mut model: Option<String> = None;

    for (idx, line) in jsonl.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let val: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(_) => {
                unknown.push(UnknownBlock {
                    context: format!("claude_code_invalid_line_{idx}"),
                    raw: Value::String(trimmed.chars().take(240).collect()),
                });
                continue;
            }
        };
        let role_str = val
            .get("type")
            .or_else(|| val.get("message").and_then(|m| m.get("role")))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        let role = match role_str.as_str() {
            "user" | "human" => Role::User,
            "assistant" => Role::Assistant,
            "system" => Role::System,
            "tool" => Role::Tool,
            _ => {
                unknown.push(UnknownBlock {
                    context: format!("claude_code_event_{role_str}"),
                    raw: val,
                });
                continue;
            }
        };
        let msg_obj = val.get("message").unwrap_or(&val);
        if model.is_none() {
            model = msg_obj
                .get("model")
                .and_then(Value::as_str)
                .map(ToString::to_string);
        }
        let content_md = extract_text_content(msg_obj.get("content"));
        if title.is_none() && role == Role::User && !content_md.trim().is_empty() {
            title = Some(content_md.trim().chars().take(80).collect());
        }
        let id = val
            .get("uuid")
            .and_then(Value::as_str)
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("cc_{idx}"));
        let ts = parse_ts_opt(val.get("timestamp"));
        items.push((id, role, ts, None, content_md, Value::Null));
    }

    build_linear_doc(
        session_id,
        Provider::Claude,
        "claudecode",
        title.unwrap_or_else(|| format!("Claude Code {session_id}")),
        model,
        items,
        unknown,
    )
}

/// Parses a read-only Codex CLI JSONL session log.
pub fn parse_codex_jsonl(session_id: &str, jsonl: &str) -> Result<ChatDocument, CoreError> {
    let mut items = Vec::new();
    let mut unknown = Vec::new();
    let mut title: Option<String> = None;
    let mut model: Option<String> = None;

    for (idx, line) in jsonl.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let val: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(_) => {
                unknown.push(UnknownBlock {
                    context: format!("codex_invalid_line_{idx}"),
                    raw: Value::String(trimmed.chars().take(240).collect()),
                });
                continue;
            }
        };
        if let Some(m) = val
            .get("payload")
            .and_then(|p| p.get("model"))
            .or_else(|| val.get("model"))
            .and_then(Value::as_str)
        {
            model = Some(m.to_string());
        }
        let payload = val.get("payload").unwrap_or(&val);
        let role_str = payload
            .get("role")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        let role = match role_str.as_str() {
            "user" => Role::User,
            "assistant" => Role::Assistant,
            "system" => Role::System,
            "tool" => Role::Tool,
            _ => {
                unknown.push(UnknownBlock {
                    context: format!(
                        "codex_event_{}",
                        val.get("type").and_then(Value::as_str).unwrap_or("unknown")
                    ),
                    raw: val,
                });
                continue;
            }
        };
        let content_md = extract_text_content(payload.get("content"));
        if title.is_none() && role == Role::User && !content_md.trim().is_empty() {
            title = Some(content_md.trim().chars().take(80).collect());
        }
        let ts = parse_ts_opt(val.get("timestamp"));
        items.push((format!("cx_{idx}"), role, ts, None, content_md, Value::Null));
    }

    build_linear_doc(
        session_id,
        Provider::ChatGpt,
        "codex",
        title.unwrap_or_else(|| format!("Codex {session_id}")),
        model,
        items,
        unknown,
    )
}

/// Parses a read-only OpenCode JSON session document.
pub fn parse_opencode_json(session_id: &str, raw_json: &str) -> Result<ChatDocument, CoreError> {
    let val: Value = serde_json::from_str(raw_json)?;
    let obj = val
        .as_object()
        .ok_or_else(|| CoreError::Sync("OpenCode session must be a JSON object".to_string()))?;
    let title = obj
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let model = obj
        .get("model")
        .and_then(Value::as_str)
        .map(ToString::to_string);
    let messages = obj
        .get("messages")
        .and_then(Value::as_array)
        .map(|v| v.as_slice())
        .unwrap_or(&[]);

    let mut items = Vec::new();
    let mut unknown = Vec::new();
    for (idx, msg) in messages.iter().enumerate() {
        let Some(m) = msg.as_object() else {
            unknown.push(UnknownBlock {
                context: format!("opencode_msg_{idx}"),
                raw: msg.clone(),
            });
            continue;
        };
        let role = match m
            .get("role")
            .and_then(Value::as_str)
            .unwrap_or("assistant")
            .to_ascii_lowercase()
            .as_str()
        {
            "user" => Role::User,
            "system" => Role::System,
            "tool" => Role::Tool,
            _ => Role::Assistant,
        };
        let content_md = extract_text_content(m.get("content").or_else(|| m.get("parts")));
        let id = m
            .get("id")
            .and_then(Value::as_str)
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("oc_{idx}"));
        let ts = parse_ts_opt(m.get("created_at").or_else(|| m.get("timestamp")));
        items.push((id, role, ts, None, content_md, Value::Null));
    }

    build_linear_doc(
        session_id,
        Provider::Other,
        "opencode",
        title.unwrap_or_else(|| format!("OpenCode {session_id}")),
        model,
        items,
        unknown,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_claude_code_codex_and_opencode_anonymized_fixtures() {
        let cc = parse_claude_code_jsonl(
            "s1",
            concat!(
                r#"{"type":"user","uuid":"u1","timestamp":"2026-01-01T10:00:00Z","message":{"role":"user","content":"Check tests"}}"#,
                "\n",
                r#"{"type":"assistant","uuid":"a1","timestamp":"2026-01-01T10:00:05Z","message":{"role":"assistant","model":"claude-sonnet-4","content":[{"type":"text","text":"All green."}]}}"#,
                "\n",
                r#"{"type":"summary","summary":"ignored meta"}"#
            ),
        )
        .expect("cc ok");
        assert_eq!(cc.id, "claudecode_s1");
        assert_eq!(cc.nodes.len(), 2);
        assert_eq!(cc.unknown_blocks.len(), 1);

        let cx = parse_codex_jsonl(
            "x1",
            concat!(
                r#"{"type":"response_item","timestamp":"2026-01-02T10:00:00Z","payload":{"role":"user","content":"Refactor helper"}}"#,
                "\n",
                r#"{"type":"response_item","timestamp":"2026-01-02T10:00:04Z","payload":{"role":"assistant","model":"o4-mini","content":[{"type":"text","text":"Done."}]}}"#
            ),
        )
        .expect("codex ok");
        assert_eq!(cx.id, "codex_x1");
        assert_eq!(cx.nodes.len(), 2);
        assert_eq!(cx.model.as_deref(), Some("o4-mini"));

        let oc = parse_opencode_json(
            "o1",
            r#"{"title":"Quick fix","model":"local-model","messages":[{"id":"m1","role":"user","content":"Hi"},{"id":"m2","role":"assistant","content":"Hello"}]}"#,
        )
        .expect("opencode ok");
        assert_eq!(oc.id, "opencode_o1");
        assert_eq!(oc.nodes.len(), 2);
        assert_eq!(oc.title, "Quick fix");
    }
}
