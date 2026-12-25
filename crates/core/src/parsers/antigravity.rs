use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    CURRENT_CHAT_SCHEMA, ChatDocument, CoreError, MessageNode, Provider, Role, UnknownBlock,
};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AntigravityArtifactRef {
    pub name: String,
    pub relative_path: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AntigravitySummaryMeta {
    pub conversation_id: String,
    pub title: String,
    pub preview: String,
    pub step_count: usize,
    pub last_modified_time: Option<DateTime<Utc>>,
    #[serde(default)]
    pub workspace_uris: Vec<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub parent_conversation_id: Option<String>,
    #[serde(default)]
    pub agent_name: Option<String>,
    #[serde(default)]
    pub fts_user_body: Option<String>,
    #[serde(default)]
    pub fts_agent_body: Option<String>,
}

pub fn parse_antigravity_timestamp(raw: &str) -> Option<DateTime<Utc>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(trimmed) {
        return Some(dt.with_timezone(&Utc));
    }
    // Antigravity SQLite sometimes stores "YYYY-MM-DD HH:MM:SS.fff+00:00"
    let normalized = trimmed.replacen(' ', "T", 1);
    DateTime::parse_from_rfc3339(&normalized)
        .ok()
        .map(|dt| dt.with_timezone(&Utc))
}

fn parse_rfc3339(val: Option<&Value>) -> Option<DateTime<Utc>> {
    parse_antigravity_timestamp(val?.as_str()?)
}

fn truncate_title(raw: &str, max_chars: usize) -> String {
    let cleaned = raw
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
        .trim();
    if cleaned.is_empty() {
        return String::new();
    }
    let mut chars = cleaned.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}

fn extract_xml_tag_block(input: &str, tag: &str) -> (Option<String>, String) {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let Some(start) = input.find(&open) else {
        return (None, input.to_string());
    };
    let inner_start = start + open.len();
    let Some(rel_end) = input[inner_start..].find(&close) else {
        return (None, input.to_string());
    };
    let inner = input[inner_start..inner_start + rel_end].trim().to_string();
    let end = inner_start + rel_end + close.len();
    let mut rest = String::with_capacity(input.len());
    rest.push_str(&input[..start]);
    rest.push_str(&input[end..]);
    ((!inner.is_empty()).then_some(inner), rest)
}

fn unwrap_antigravity_user_input(raw: &str) -> (String, Option<String>, Option<String>) {
    let (user_req, after_req) = extract_xml_tag_block(raw, "USER_REQUEST");
    let (add_meta, after_meta) = extract_xml_tag_block(&after_req, "ADDITIONAL_METADATA");
    let (settings, rest) = extract_xml_tag_block(&after_meta, "USER_SETTINGS_CHANGE");

    let body = if let Some(req) = user_req {
        let extra = rest.trim();
        if extra.is_empty() {
            req
        } else {
            format!("{req}\n\n{extra}")
        }
    } else if add_meta.is_some() || settings.is_some() {
        rest.trim().to_string()
    } else {
        raw.trim().to_string()
    };
    (body, add_meta, settings)
}

fn unwrap_antigravity_system_message(raw: &str) -> (String, Option<String>, Option<String>) {
    let open = "<SYSTEM_MESSAGE>";
    let close = "</SYSTEM_MESSAGE>";
    let Some(end) = raw.rfind(close) else {
        return (raw.trim().to_string(), None, None);
    };
    let Some(start) = raw[..end].rfind(open) else {
        return (raw.trim().to_string(), None, None);
    };
    let inner = raw[start + open.len()..end].trim();
    if let Some(rest) = inner.strip_prefix("[Message]") {
        let mut sender = None;
        let mut priority = None;
        if let Some(idx) = rest.find(" content=") {
            let header = &rest[..idx];
            let content = rest[idx + " content=".len()..].trim().to_string();
            for part in header.split_whitespace() {
                if let Some(s) = part.strip_prefix("sender=") {
                    sender = Some(s.to_string());
                } else if let Some(p) = part.strip_prefix("priority=") {
                    priority = Some(p.to_string());
                }
            }
            if !content.is_empty() {
                return (content, sender, priority);
            }
        }
    }
    (inner.to_string(), None, None)
}

fn strip_generic_timestamps(raw: &str) -> (String, Option<String>, Option<String>) {
    let mut started_at = None;
    let mut completed_at = None;
    let mut lines = raw.lines().peekable();
    while let Some(line) = lines.peek().copied() {
        if let Some(v) = line.strip_prefix("Created At:") {
            started_at = Some(v.trim().to_string());
            lines.next();
        } else if let Some(v) = line.strip_prefix("Completed At:") {
            completed_at = Some(v.trim().to_string());
            lines.next();
        } else {
            break;
        }
    }
    let body = lines.collect::<Vec<_>>().join("\n").trim().to_string();
    (body, started_at, completed_at)
}

fn format_tool_calls_summary(tool_calls: &Value) -> String {
    let Some(arr) = tool_calls.as_array() else {
        return String::new();
    };
    let names: Vec<String> = arr
        .iter()
        .filter_map(|tc| tc.get("name").and_then(Value::as_str))
        .map(|n| format!("`{n}`"))
        .collect();
    if names.is_empty() {
        String::new()
    } else {
        format!("*Вызов инструментов:* {}", names.join(", "))
    }
}

fn append_linear_node(
    nodes: &mut BTreeMap<String, MessageNode>,
    root_ids: &mut Vec<String>,
    last_id: &mut Option<String>,
    node_id: String,
    role: Role,
    timestamp: Option<DateTime<Utc>>,
    thinking: Option<String>,
    content_md: String,
    metadata: Value,
) {
    let parent_id = last_id.clone();
    if let Some(ref pid) = parent_id
        && let Some(parent) = nodes.get_mut(pid)
    {
        parent.children_ids.push(node_id.clone());
    } else {
        root_ids.push(node_id.clone());
    }

    nodes.insert(
        node_id.clone(),
        MessageNode {
            id: node_id.clone(),
            parent_id,
            children_ids: Vec::new(),
            role,
            timestamp,
            thinking,
            content_md,
            attachments: Vec::new(),
            widgets: Vec::new(),
            metadata,
        },
    );
    *last_id = Some(node_id);
}

/// Parses an Antigravity `transcript.jsonl` / `transcript_full.jsonl` into a deterministic `ChatDocument`.
/// Captures `thinking`, structured `tool_calls` in node metadata, artifacts, and unknown step types.
pub fn parse_antigravity_transcript(
    conversation_id: &str,
    jsonl_text: &str,
    summary: Option<&AntigravitySummaryMeta>,
    artifacts: &[AntigravityArtifactRef],
) -> Result<ChatDocument, CoreError> {
    let mut nodes: BTreeMap<String, MessageNode> = BTreeMap::new();
    let mut root_ids: Vec<String> = Vec::new();
    let mut last_id: Option<String> = None;
    let mut unknown_blocks: Vec<UnknownBlock> = Vec::new();
    let mut first_ts: Option<DateTime<Utc>> = None;
    let mut last_ts: Option<DateTime<Utc>> = None;
    let mut model_name: Option<String> = None;
    let mut first_user_text: Option<String> = None;
    let mut tool_calls_count: usize = 0;

    for (line_idx, raw_line) in jsonl_text.lines().enumerate() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let val: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(err) => {
                unknown_blocks.push(UnknownBlock {
                    context: format!("antigravity.transcript.line[{line_idx}].parse_error"),
                    raw: json!({ "error": err.to_string() }),
                });
                continue;
            }
        };

        let step_type = val
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("UNKNOWN");
        let step_index = val
            .get("step_index")
            .and_then(Value::as_u64)
            .unwrap_or(line_idx as u64);
        let ts = parse_rfc3339(val.get("created_at"));
        if let Some(t) = ts {
            first_ts = Some(first_ts.map_or(t, |cur| cur.min(t)));
            last_ts = Some(last_ts.map_or(t, |cur| cur.max(t)));
        }

        let node_id = format!("ag_{step_index}_{line_idx}");
        let mut meta = serde_json::Map::new();
        meta.insert("step_type".to_string(), json!(step_type));
        meta.insert("step_index".to_string(), json!(step_index));
        if let Some(src) = val.get("source") {
            meta.insert("source".to_string(), src.clone());
        }
        if let Some(status) = val.get("status") {
            meta.insert("status".to_string(), status.clone());
        }

        match step_type {
            "USER_INPUT" => {
                let raw_content = val
                    .get("content")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                let (content, additional_meta, settings_change) =
                    unwrap_antigravity_user_input(raw_content);
                if let Some(m) = additional_meta {
                    meta.insert("additional_metadata".to_string(), json!(m));
                }
                if let Some(sc) = settings_change {
                    meta.insert("settings_change".to_string(), json!(sc));
                }
                if first_user_text.is_none() && !content.is_empty() {
                    first_user_text = Some(content.clone());
                }
                if let Some(media) = val.get("media") {
                    meta.insert("media".to_string(), media.clone());
                }
                if content.is_empty() && !meta.contains_key("media") {
                    continue;
                }
                append_linear_node(
                    &mut nodes,
                    &mut root_ids,
                    &mut last_id,
                    node_id,
                    Role::User,
                    ts,
                    None,
                    content,
                    Value::Object(meta),
                );
            }
            "PLANNER_RESPONSE" => {
                if let Some(m) = val.get("model").and_then(Value::as_str)
                    && !m.trim().is_empty()
                {
                    model_name = Some(m.trim().to_string());
                    meta.insert("model".to_string(), json!(m.trim()));
                }
                for key in ["input_tokens", "output_tokens", "cache_read_tokens"] {
                    if let Some(v) = val.get(key) {
                        meta.insert(key.to_string(), v.clone());
                    }
                }
                let thinking = val
                    .get("thinking")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string);
                let mut content = val
                    .get("content")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if let Some(tcs) = val.get("tool_calls") {
                    if let Some(arr) = tcs.as_array() {
                        tool_calls_count += arr.len();
                    }
                    meta.insert("tool_calls".to_string(), tcs.clone());
                    if content.is_empty() {
                        content = format_tool_calls_summary(tcs);
                    }
                }
                if content.is_empty() && thinking.is_none() {
                    continue;
                }
                append_linear_node(
                    &mut nodes,
                    &mut root_ids,
                    &mut last_id,
                    node_id,
                    Role::Assistant,
                    ts,
                    thinking,
                    content,
                    Value::Object(meta),
                );
            }
            "GENERIC" => {
                let raw_content = val
                    .get("content")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                let (content, started_at, completed_at) = strip_generic_timestamps(raw_content);
                if let Some(sa) = started_at {
                    meta.insert("started_at".to_string(), json!(sa));
                }
                if let Some(ca) = completed_at {
                    meta.insert("completed_at".to_string(), json!(ca));
                }
                let err_str = val
                    .get("error")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                if let Some(code) = val.get("exit_code") {
                    meta.insert("exit_code".to_string(), code.clone());
                }
                if let Some(e) = err_str {
                    meta.insert("error".to_string(), json!(e));
                }
                let body = if !content.is_empty() {
                    content
                } else if let Some(e) = err_str {
                    format!("**Tool error:** {e}")
                } else {
                    continue;
                };
                append_linear_node(
                    &mut nodes,
                    &mut root_ids,
                    &mut last_id,
                    node_id,
                    Role::Tool,
                    ts,
                    None,
                    body,
                    Value::Object(meta),
                );
            }
            "SYSTEM_MESSAGE" => {
                let raw_content = val
                    .get("content")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                let (content, sender, priority) = unwrap_antigravity_system_message(raw_content);
                if content.is_empty() {
                    continue;
                }
                if let Some(s) = sender {
                    meta.insert("system_sender".to_string(), json!(s));
                }
                if let Some(p) = priority {
                    meta.insert("system_priority".to_string(), json!(p));
                }
                append_linear_node(
                    &mut nodes,
                    &mut root_ids,
                    &mut last_id,
                    node_id,
                    Role::System,
                    ts,
                    None,
                    content,
                    Value::Object(meta),
                );
            }
            "CHECKPOINT" => {
                let content = val
                    .get("content")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if content.is_empty() {
                    continue;
                }
                append_linear_node(
                    &mut nodes,
                    &mut root_ids,
                    &mut last_id,
                    node_id,
                    Role::System,
                    ts,
                    None,
                    content,
                    Value::Object(meta),
                );
            }
            "ERROR_MESSAGE" => {
                let err_text = val
                    .get("error")
                    .and_then(Value::as_str)
                    .unwrap_or("Unknown error")
                    .trim();
                append_linear_node(
                    &mut nodes,
                    &mut root_ids,
                    &mut last_id,
                    node_id,
                    Role::System,
                    ts,
                    None,
                    format!("**Error:** {err_text}"),
                    Value::Object(meta),
                );
            }
            other => {
                unknown_blocks.push(UnknownBlock {
                    context: format!("antigravity.step[{other}@{step_index}]"),
                    raw: val,
                });
            }
        }
    }

    let now = Utc::now();
    let created_at = first_ts
        .or_else(|| summary.and_then(|s| s.last_modified_time))
        .unwrap_or(now);
    let updated_at = summary
        .and_then(|s| s.last_modified_time)
        .or(last_ts)
        .unwrap_or(created_at);

    let title = summary
        .map(|s| s.title.trim())
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .or_else(|| {
            summary
                .map(|s| truncate_title(&s.preview, 80))
                .filter(|s| !s.is_empty())
        })
        .or_else(|| {
            first_user_text
                .as_deref()
                .map(|t| truncate_title(t, 80))
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| {
            let short: String = conversation_id.chars().take(8).collect();
            format!("Antigravity {short}")
        });

    let mut doc_meta = serde_json::Map::new();
    doc_meta.insert("source_format".to_string(), json!("transcript_jsonl"));
    doc_meta.insert("tool_calls_count".to_string(), json!(tool_calls_count));
    doc_meta.insert("account_id".to_string(), json!("antigravity_local"));
    doc_meta.insert("account_label".to_string(), json!("Antigravity"));
    if !artifacts.is_empty() {
        doc_meta.insert("artifacts".to_string(), json!(artifacts));
    }
    if let Some(s) = summary {
        if !s.workspace_uris.is_empty() {
            doc_meta.insert("workspace_uris".to_string(), json!(s.workspace_uris));
        }
        if let Some(ref pid) = s.project_id
            && !pid.is_empty()
        {
            doc_meta.insert("antigravity_project_id".to_string(), json!(pid));
        }
        if let Some(ref parent) = s.parent_conversation_id
            && !parent.is_empty()
        {
            doc_meta.insert("parent_conversation_id".to_string(), json!(parent));
        }
        if let Some(ref agent) = s.agent_name
            && !agent.is_empty()
        {
            doc_meta.insert("agent_name".to_string(), json!(agent));
        }
    }

    let mut doc = ChatDocument {
        schema_version: CURRENT_CHAT_SCHEMA,
        id: format!("antigravity_{conversation_id}"),
        external_id: conversation_id.to_string(),
        provider: Provider::Antigravity,
        title,
        model: model_name,
        created_at,
        updated_at,
        source_url: Some(format!("conversation://{conversation_id}")),
        content_hash: String::new(),
        root_ids,
        active_leaf_id: last_id,
        nodes,
        metadata: Value::Object(doc_meta),
        unknown_blocks,
    };
    doc.refresh_content_hash()?;
    Ok(doc)
}

/// Builds a fallback `ChatDocument` for legacy Antigravity `.pb` conversations using metadata
/// and FTS5 body text extracted read-only from `conversation_summaries.db`.
pub fn parse_antigravity_legacy_summary(
    summary: &AntigravitySummaryMeta,
    artifacts: &[AntigravityArtifactRef],
) -> Result<ChatDocument, CoreError> {
    let mut nodes: BTreeMap<String, MessageNode> = BTreeMap::new();
    let mut root_ids: Vec<String> = Vec::new();
    let mut last_id: Option<String> = None;
    let ts = summary.last_modified_time;

    let user_body = summary
        .fts_user_body
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            let p = summary.preview.trim();
            (!p.is_empty()).then_some(p)
        });
    if let Some(body) = user_body {
        append_linear_node(
            &mut nodes,
            &mut root_ids,
            &mut last_id,
            "ag_pb_user".to_string(),
            Role::User,
            ts,
            None,
            body.to_string(),
            json!({ "source_format": "pb_summary_fts" }),
        );
    }

    if let Some(agent_body) = summary
        .fts_agent_body
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        append_linear_node(
            &mut nodes,
            &mut root_ids,
            &mut last_id,
            "ag_pb_assistant".to_string(),
            Role::Assistant,
            ts,
            None,
            agent_body.to_string(),
            json!({ "source_format": "pb_summary_fts" }),
        );
    }

    let now = Utc::now();
    let created_at = ts.unwrap_or(now);
    let title = {
        let t = summary.title.trim();
        if !t.is_empty() {
            t.to_string()
        } else {
            let p = truncate_title(&summary.preview, 80);
            if !p.is_empty() {
                p
            } else {
                let short: String = summary.conversation_id.chars().take(8).collect();
                format!("Antigravity {short}")
            }
        }
    };

    let mut doc_meta = serde_json::Map::new();
    doc_meta.insert("source_format".to_string(), json!("pb_summary_fts"));
    doc_meta.insert("legacy_pb".to_string(), json!(true));
    doc_meta.insert("account_id".to_string(), json!("antigravity_local"));
    doc_meta.insert("account_label".to_string(), json!("Antigravity"));
    doc_meta.insert("step_count".to_string(), json!(summary.step_count));
    if !artifacts.is_empty() {
        doc_meta.insert("artifacts".to_string(), json!(artifacts));
    }
    if !summary.workspace_uris.is_empty() {
        doc_meta.insert("workspace_uris".to_string(), json!(summary.workspace_uris));
    }
    if let Some(ref pid) = summary.project_id
        && !pid.is_empty()
    {
        doc_meta.insert("antigravity_project_id".to_string(), json!(pid));
    }

    let mut doc = ChatDocument {
        schema_version: CURRENT_CHAT_SCHEMA,
        id: format!("antigravity_{}", summary.conversation_id),
        external_id: summary.conversation_id.clone(),
        provider: Provider::Antigravity,
        title,
        model: None,
        created_at,
        updated_at: created_at,
        source_url: Some(format!("conversation://{}", summary.conversation_id)),
        content_hash: String::new(),
        root_ids,
        active_leaf_id: last_id,
        nodes,
        metadata: Value::Object(doc_meta),
        unknown_blocks: Vec::new(),
    };
    doc.refresh_content_hash()?;
    Ok(doc)
}
