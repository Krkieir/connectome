use std::collections::{BTreeMap, HashSet};

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{
    AttachmentRef, CURRENT_CHAT_SCHEMA, ChatDocument, CoreError, MessageNode, Provider, Role,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MyActivityEntry {
    pub title: String,
    pub prompt: String,
    pub response_md: String,
    pub timestamp: DateTime<Utc>,
    pub media_urls: Vec<String>,
}

/// Parses `myactivity.google.com/product/gemini` HTML page (`AF_initDataCallback` JSON blobs)
/// and extracts activity entries + optional pagination cursor (`ct` token).
pub fn parse_myactivity_html(html: &str) -> (Vec<MyActivityEntry>, Option<String>) {
    let mut entries = Vec::new();
    let mut next_cursor: Option<String> = None;
    let mut seen_keys = HashSet::new();

    for data_str in extract_af_init_data_blobs(html) {
        if let Ok(val) = serde_json::from_str::<Value>(&data_str) {
            collect_entries_from_value(&val, &mut entries, &mut seen_keys);
            if next_cursor.is_none() {
                next_cursor = find_pagination_cursor(&val);
            }
        }
    }

    // Fallback: extract any `ct=<token>` pagination link if present in HTML
    if next_cursor.is_none()
        && let Some(pos) = html.find("ct=")
    {
        let rest = &html[pos + 3..];
        let token: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_' || *c == '=')
            .collect();
        if token.len() >= 12 {
            next_cursor = Some(token);
        }
    }

    (entries, next_cursor)
}

/// Parses Google Takeout `MyActivity.json` array into `MyActivityEntry` records.
pub fn parse_myactivity_json(raw: &[u8]) -> Result<Vec<MyActivityEntry>, CoreError> {
    let arr: Vec<Value> = serde_json::from_slice(raw)?;
    let mut entries = Vec::new();
    for item in arr {
        let title = item
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("Gemini Activity")
            .to_string();
        let prompt = title
            .strip_prefix("Prompted ")
            .or_else(|| title.strip_prefix("Запрос: "))
            .unwrap_or(&title)
            .trim()
            .to_string();
        let time_str = item.get("time").and_then(Value::as_str).unwrap_or_default();
        let timestamp = DateTime::parse_from_rfc3339(time_str)
            .map(|dt| dt.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now());

        let mut response_parts = Vec::new();
        if let Some(subtitles) = item.get("subtitles").and_then(Value::as_array) {
            for sub in subtitles {
                if let Some(name) = sub.get("name").and_then(Value::as_str) {
                    response_parts.push(name.to_string());
                }
            }
        }
        if let Some(safe_html) = item.get("safeHtmlItem").and_then(Value::as_array) {
            for block in safe_html {
                if let Some(h) = block.get("html").and_then(Value::as_str) {
                    response_parts.push(strip_basic_html(h));
                }
            }
        }

        let mut media_urls = Vec::new();
        collect_media_urls(&item, &mut media_urls);

        entries.push(MyActivityEntry {
            title: prompt.clone(),
            prompt,
            response_md: response_parts.join("\n\n"),
            timestamp,
            media_urls,
        });
    }
    Ok(entries)
}

/// Converts `MyActivityEntry` items into deterministic `ChatDocument`s.
pub fn myactivity_entries_to_chat_documents(
    entries: &[MyActivityEntry],
) -> Result<Vec<ChatDocument>, CoreError> {
    let mut docs = Vec::with_capacity(entries.len());

    for entry in entries {
        let mut key_hasher = Sha256::new();
        key_hasher.update(entry.timestamp.to_rfc3339().as_bytes());
        key_hasher.update(b"|");
        key_hasher.update(entry.prompt.as_bytes());
        let short_id = hex::encode(&key_hasher.finalize()[..8]);
        let external_id = format!("myactivity_{short_id}");

        let mut nodes = BTreeMap::new();
        let user_id = "u_0".to_string();
        let has_response = !entry.response_md.trim().is_empty() || !entry.media_urls.is_empty();
        let assistant_id = "a_0".to_string();

        let attachments: Vec<AttachmentRef> = entry
            .media_urls
            .iter()
            .enumerate()
            .map(|(i, url)| AttachmentRef {
                id: format!("myact_att_{i}"),
                sha256: String::new(),
                filename: format!("attachment_{i}"),
                mime_type: "application/octet-stream".to_string(),
                size_bytes: 0,
                relative_path: url.clone(),
            })
            .collect();

        nodes.insert(
            user_id.clone(),
            MessageNode {
                id: user_id.clone(),
                parent_id: None,
                children_ids: if has_response {
                    vec![assistant_id.clone()]
                } else {
                    Vec::new()
                },
                role: Role::User,
                timestamp: Some(entry.timestamp),
                thinking: None,
                content_md: entry.prompt.clone(),
                attachments: Vec::new(),
                widgets: Vec::new(),
                metadata: Value::Null,
            },
        );

        let leaf_id = if has_response {
            nodes.insert(
                assistant_id.clone(),
                MessageNode {
                    id: assistant_id.clone(),
                    parent_id: Some(user_id.clone()),
                    children_ids: Vec::new(),
                    role: Role::Assistant,
                    timestamp: Some(entry.timestamp),
                    thinking: None,
                    content_md: entry.response_md.clone(),
                    attachments,
                    widgets: Vec::new(),
                    metadata: Value::Null,
                },
            );
            assistant_id
        } else {
            user_id.clone()
        };

        let title = if entry.title.trim().is_empty() {
            "Gemini MyActivity".to_string()
        } else {
            entry.title.chars().take(120).collect()
        };

        let mut doc = ChatDocument {
            schema_version: CURRENT_CHAT_SCHEMA,
            id: format!("gemini_{external_id}"),
            external_id,
            provider: Provider::Gemini,
            title,
            model: None,
            created_at: entry.timestamp,
            updated_at: entry.timestamp,
            source_url: Some("https://myactivity.google.com/product/gemini".to_string()),
            content_hash: String::new(),
            root_ids: vec![user_id],
            active_leaf_id: Some(leaf_id),
            nodes,
            metadata: json!({ "source": "myactivity" }),
            unknown_blocks: Vec::new(),
        };
        doc.refresh_content_hash()?;
        docs.push(doc);
    }

    Ok(docs)
}

fn extract_af_init_data_blobs(html: &str) -> Vec<String> {
    let mut blobs = Vec::new();
    let mut search_from = 0usize;
    while let Some(pos) = html[search_from..].find("AF_initDataCallback(") {
        let block_start = search_from + pos;
        let rest = &html[block_start..];
        if let Some(data_pos) = rest.find("data:") {
            let after_data = rest[data_pos + 5..].trim_start();
            if after_data.starts_with('[') || after_data.starts_with('{') {
                if let Some(end_idx) = find_balanced_json_end(after_data) {
                    blobs.push(after_data[..=end_idx].to_string());
                }
            }
        }
        search_from = block_start + 20;
    }
    blobs
}

fn find_balanced_json_end(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escaped = false;

    for (i, &b) in bytes.iter().enumerate() {
        if in_string {
            if escaped {
                escaped = false;
                continue;
            }
            if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
            }
            continue;
        }
        match b {
            b'"' => in_string = true,
            b'[' | b'{' => depth += 1,
            b']' | b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn collect_entries_from_value(
    val: &Value,
    out: &mut Vec<MyActivityEntry>,
    seen: &mut HashSet<String>,
) {
    let Some(arr) = val.as_array() else {
        return;
    };

    // Heuristic for MyActivity SSR item arrays: contains prompt text, optional response text/html,
    // and microsecond/millisecond epoch timestamp.
    if arr.len() >= 4
        && let Some(prompt_raw) = arr.iter().find_map(|v| {
            v.as_str()
                .filter(|s| s.len() >= 3 && !s.starts_with("http") && !s.starts_with("gds:"))
        })
        && let Some(ts) = find_timestamp_in_array(arr)
    {
        let mut strings = Vec::new();
        collect_meaningful_strings(arr, &mut strings);
        let mut media_urls = Vec::new();
        collect_media_urls(val, &mut media_urls);

        if !strings.is_empty() {
            let prompt = strings[0].clone();
            let response_md = if strings.len() > 1 {
                strings[1..].join("\n\n")
            } else {
                String::new()
            };
            let dedup_key = format!("{}:{}", ts.timestamp(), prompt);
            if seen.insert(dedup_key) {
                let title = prompt_raw.chars().take(120).collect();
                out.push(MyActivityEntry {
                    title,
                    prompt,
                    response_md,
                    timestamp: ts,
                    media_urls,
                });
                return;
            }
        }
    }

    for child in arr {
        if child.is_array() {
            collect_entries_from_value(child, out, seen);
        }
    }
}

fn find_timestamp_in_array(arr: &[Value]) -> Option<DateTime<Utc>> {
    for item in arr {
        if let Some(n) = item.as_i64() {
            // Microseconds (16 digits) or milliseconds (13 digits)
            if n > 1_600_000_000_000_000 {
                return DateTime::from_timestamp(n / 1_000_000, 0);
            }
            if n > 1_600_000_000_000 {
                return DateTime::from_timestamp_millis(n);
            }
        }
    }
    None
}

fn collect_meaningful_strings(arr: &[Value], out: &mut Vec<String>) {
    for item in arr {
        match item {
            Value::String(s) => {
                let trimmed = s.trim();
                if trimmed.len() >= 2
                    && !trimmed.starts_with("http://")
                    && !trimmed.starts_with("https://")
                    && !trimmed.starts_with("gds:")
                    && !trimmed.starts_with("C_")
                {
                    let clean = strip_basic_html(trimmed);
                    if !clean.is_empty() && !out.contains(&clean) {
                        out.push(clean);
                    }
                }
            }
            Value::Array(sub) => collect_meaningful_strings(sub, out),
            _ => {}
        }
    }
}

fn collect_media_urls(val: &Value, out: &mut Vec<String>) {
    match val {
        Value::String(s) => {
            if (s.starts_with("https://lh3.googleusercontent.com/")
                || s.starts_with("https://googleusercontent.com/")
                || (s.starts_with("https://") && s.contains("googleusercontent.com/")))
                && !out.contains(s)
            {
                out.push(s.clone());
            }
        }
        Value::Array(arr) => {
            for item in arr {
                collect_media_urls(item, out);
            }
        }
        Value::Object(map) => {
            for v in map.values() {
                collect_media_urls(v, out);
            }
        }
        _ => {}
    }
}

fn find_pagination_cursor(val: &Value) -> Option<String> {
    match val {
        Value::String(s) if s.starts_with("Ch") && s.len() >= 16 => Some(s.clone()),
        Value::Array(arr) => arr.iter().find_map(find_pagination_cursor),
        _ => None,
    }
}

fn strip_basic_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .trim()
        .to_string()
}
