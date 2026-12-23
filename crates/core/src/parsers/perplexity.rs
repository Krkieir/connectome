use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use crate::{
    CURRENT_CHAT_SCHEMA, ChatDocument, CoreError, MessageNode, Provider, Role,
};

fn parse_iso(val: Option<&Value>, fallback: DateTime<Utc>) -> DateTime<Utc> {
    val.and_then(Value::as_str)
        .and_then(|s| DateTime::parse_from_rfc3339(s.trim()).ok())
        .map(|dt| dt.with_timezone(&Utc))
        .unwrap_or(fallback)
}

/// Extracts Markdown text and citations from Perplexity's `entry.text` (which may be plain Markdown
/// or a JSON-encoded string containing `answer`, `blocks`, `chunks`, or `web_results`).
fn extract_entry_answer_and_sources(entry: &Value) -> (String, Vec<Value>) {
    let mut answer_parts = Vec::new();
    let mut citations = Vec::new();

    if let Some(raw_text) = entry.get("text").and_then(Value::as_str) {
        let trimmed = raw_text.trim();
        if trimmed.starts_with('{') || trimmed.starts_with('[') {
            if let Ok(parsed) = serde_json::from_str::<Value>(trimmed) {
                extract_from_json_payload(&parsed, &mut answer_parts, &mut citations);
            } else {
                answer_parts.push(trimmed.to_string());
            }
        } else if !trimmed.is_empty() {
            answer_parts.push(trimmed.to_string());
        }
    }

    if answer_parts.is_empty()
        && let Some(ans) = entry.get("answer").and_then(Value::as_str)
        && !ans.trim().is_empty()
    {
        answer_parts.push(ans.trim().to_string());
    }

    if let Some(results) = entry.get("web_results").and_then(Value::as_array) {
        citations.extend(results.iter().cloned());
    }

    let mut md = answer_parts.join("\n\n");
    if !citations.is_empty() {
        md.push_str("\n\n---\n**Источники:**\n");
        for (idx, c) in citations.iter().enumerate() {
            let name = c
                .get("name")
                .or_else(|| c.get("title"))
                .and_then(Value::as_str)
                .unwrap_or("Source");
            let url = c.get("url").and_then(Value::as_str).unwrap_or("");
            if !url.is_empty() {
                md.push_str(&format!("{}. [{}]({})\n", idx + 1, name, url));
            } else {
                md.push_str(&format!("{}. {}\n", idx + 1, name));
            }
        }
    }

    (md, citations)
}

fn extract_from_json_payload(
    val: &Value,
    answer_parts: &mut Vec<String>,
    citations: &mut Vec<Value>,
) {
    if let Some(arr) = val.as_array() {
        for item in arr {
            extract_from_json_payload(item, answer_parts, citations);
        }
        return;
    }
    if let Some(obj) = val.as_object() {
        if let Some(ans) = obj.get("answer").and_then(Value::as_str)
            && !ans.trim().is_empty()
        {
            answer_parts.push(ans.trim().to_string());
        }
        if let Some(wr) = obj.get("web_results").and_then(Value::as_array) {
            citations.extend(wr.iter().cloned());
        }
        if let Some(content) = obj.get("content") {
            if let Some(s) = content.as_str()
                && !s.trim().is_empty()
            {
                answer_parts.push(s.trim().to_string());
            } else if content.is_object() {
                extract_from_json_payload(content, answer_parts, citations);
            }
        }
        if let Some(blocks) = obj.get("blocks").and_then(Value::as_array) {
            for b in blocks {
                extract_from_json_payload(b, answer_parts, citations);
            }
        }
        if let Some(chunks) = obj.get("chunks").and_then(Value::as_array) {
            let joined: Vec<&str> = chunks
                .iter()
                .filter_map(Value::as_str)
                .collect();
            if !joined.is_empty() {
                answer_parts.push(joined.join(""));
            }
        }
    }
}

/// Parses a single Perplexity `/rest/thread/<slug>` JSON response or exported thread object.
pub fn parse_perplexity_thread(raw: &Value, slug_fallback: Option<&str>) -> Result<ChatDocument, CoreError> {
    let now = Utc::now();
    let meta_obj = raw.get("thread_metadata").unwrap_or(&Value::Null);
    let entries = raw
        .get("entries")
        .or_else(|| raw.get("messages"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let ext_id = raw
        .get("id")
        .or_else(|| raw.get("uuid"))
        .or_else(|| raw.get("slug"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            entries
                .first()
                .and_then(|e| e.get("backend_uuid").and_then(Value::as_str))
        })
        .or(slug_fallback)
        .unwrap_or("unknown")
        .to_string();

    let created_at = parse_iso(
        meta_obj.get("created_at").or_else(|| raw.get("created_at")),
        now,
    );
    let updated_at = parse_iso(raw.get("updated_at"), created_at);

    let mut nodes: BTreeMap<String, MessageNode> = BTreeMap::new();
    let mut root_ids: Vec<String> = Vec::new();
    let mut last_id: Option<String> = None;
    let mut title = raw
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let mut model_name: Option<String> = None;

    let mut push_node = |id: String, role: Role, content_md: String, metadata: Value| {
        let parent_id = last_id.clone();
        if let Some(ref pid) = parent_id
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
                parent_id,
                children_ids: Vec::new(),
                role,
                timestamp: Some(created_at),
                thinking: None,
                content_md,
                attachments: Vec::new(),
                widgets: Vec::new(),
                metadata,
            },
        );
        last_id = Some(id);
    };

    for (idx, entry) in entries.iter().enumerate() {
        let base_id = entry
            .get("backend_uuid")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("px_{idx}"));

        if let Some(q) = entry
            .get("query_str")
            .or_else(|| entry.get("query"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if title.is_none() {
                title = Some(q.chars().take(80).collect());
            }
            push_node(
                format!("{base_id}_u"),
                Role::User,
                q.to_string(),
                Value::Null,
            );
        }

        if let Some(m) = entry.get("display_model").and_then(Value::as_str)
            && !m.trim().is_empty()
        {
            model_name = Some(m.trim().to_string());
        }

        let (answer_md, citations) = extract_entry_answer_and_sources(entry);
        if !answer_md.is_empty() {
            let mut m = serde_json::Map::new();
            if !citations.is_empty() {
                m.insert("citations".to_string(), Value::Array(citations));
            }
            if let Some(src) = entry.get("sources") {
                m.insert("sources".to_string(), src.clone());
            }
            if let Some(rq) = entry.get("related_queries") {
                m.insert("related_queries".to_string(), rq.clone());
            }
            push_node(
                format!("{base_id}_a"),
                Role::Assistant,
                answer_md,
                if m.is_empty() { Value::Null } else { Value::Object(m) },
            );
        }
    }

    let mut doc = ChatDocument {
        schema_version: CURRENT_CHAT_SCHEMA,
        id: format!("perplexity_{ext_id}"),
        external_id: ext_id.clone(),
        provider: Provider::Perplexity,
        title: title.unwrap_or_else(|| "Perplexity Thread".to_string()),
        model: model_name,
        created_at,
        updated_at,
        source_url: Some(format!("https://www.perplexity.ai/session/{ext_id}")),
        content_hash: String::new(),
        root_ids,
        active_leaf_id: last_id,
        nodes,
        metadata: json!({
            "source_format": "perplexity_rest_thread",
            "mode": meta_obj.get("mode").cloned().unwrap_or(Value::Null),
        }),
        unknown_blocks: Vec::new(),
    };
    doc.refresh_content_hash()?;
    Ok(doc)
}

/// Parses a Perplexity JSON export (array of threads, `{ threads: [...] }`, or single thread).
pub fn parse_perplexity_export(raw: &Value) -> Result<Vec<ChatDocument>, CoreError> {
    if let Some(arr) = raw.as_array() {
        return arr
            .iter()
            .enumerate()
            .map(|(i, item)| parse_perplexity_thread(item, Some(&format!("thread_{i}"))))
            .collect();
    }
    if let Some(arr) = raw.get("threads").and_then(Value::as_array) {
        return arr
            .iter()
            .enumerate()
            .map(|(i, item)| parse_perplexity_thread(item, Some(&format!("thread_{i}"))))
            .collect();
    }
    Ok(vec![parse_perplexity_thread(raw, None)?])
}
