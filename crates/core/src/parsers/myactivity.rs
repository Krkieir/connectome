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
    pub gemini_chat_id: Option<String>,
}

/// Parses `myactivity.google.com/product/gemini` HTML page (`AF_initDataCallback` JSON blobs)
/// and extracts activity entries + optional pagination cursor (`ct` token).
pub fn parse_myactivity_html(html: &str) -> (Vec<MyActivityEntry>, Option<String>) {
    let mut entries = Vec::new();
    let mut next_cursor: Option<String> = None;
    let mut seen_keys = HashSet::new();

    for data_str in extract_af_init_data_blobs(html) {
        if let Ok(val) = serde_json::from_str::<Value>(&data_str) {
            let (ds4_entries, ds4_cursor) = parse_myactivity_ds4_value_with_seen(&val, &mut seen_keys);
            if !ds4_entries.is_empty() {
                entries.extend(ds4_entries);
            } else {
                collect_entries_from_value(&val, &mut entries, &mut seen_keys);
            }
            if next_cursor.is_none() {
                next_cursor = ds4_cursor.or_else(|| find_pagination_cursor(&val));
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

/// Parses the JSON payload of `ds:4` / `y3VFHd` `batchexecute` response:
/// `[ [ item0, item1, ... ], next_cursor_token ]`.
pub fn parse_myactivity_ds4_value(val: &Value) -> (Vec<MyActivityEntry>, Option<String>) {
    let mut seen_keys = HashSet::new();
    parse_myactivity_ds4_value_with_seen(val, &mut seen_keys)
}

fn parse_myactivity_ds4_value_with_seen(
    val: &Value,
    seen_keys: &mut HashSet<String>,
) -> (Vec<MyActivityEntry>, Option<String>) {
    let mut entries = Vec::new();
    let Some(root) = val.as_array() else {
        return (entries, None);
    };

    let next_cursor = root
        .get(1)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    if let Some(items) = root.first().and_then(Value::as_array) {
        for item in items {
            if let Some(entry) = parse_ds4_item(item) {
                let dedup_key = format!("{}:{}", entry.timestamp.timestamp_micros(), entry.prompt);
                if seen_keys.insert(dedup_key) {
                    entries.push(entry);
                }
            }
        }
    }

    (entries, next_cursor)
}

fn parse_ds4_item(item: &Value) -> Option<MyActivityEntry> {
    let arr = item.as_array()?;
    if arr.len() < 10 {
        return None;
    }

    let ts_raw = arr.get(4)?.as_i64()?;
    let timestamp = if ts_raw > 1_600_000_000_000_000 {
        DateTime::from_timestamp_micros(ts_raw)?
    } else if ts_raw > 1_600_000_000_000 {
        DateTime::from_timestamp_millis(ts_raw)?
    } else {
        return None;
    };

    let prompt_arr = arr.get(9)?.as_array()?;
    let prompt = prompt_arr.first()?.as_str()?.trim();
    if prompt.is_empty() || prompt == "Предыдущий отзыв удален." {
        return None;
    }

    let response_html = arr
        .get(34)
        .and_then(|v| v.get(0))
        .and_then(|v| v.get(0))
        .and_then(|v| v.get(1))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let mut response_md = strip_basic_html(response_html);

    // If response HTML is empty, check item[32] summary lines (e.g. "1 сгенерированное изображение.")
    if response_md.is_empty()
        && let Some(summary_lines) = arr.get(32).and_then(Value::as_array)
    {
        let mut parts = Vec::new();
        for line in summary_lines {
            if let Some(line_arr) = line.as_array()
                && line_arr.first().is_some_and(Value::is_null)
                && let Some(text) = line_arr.get(1).and_then(Value::as_str)
            {
                let t = text.trim();
                if !t.is_empty() {
                    parts.push(t.to_string());
                }
            }
        }
        if !parts.is_empty() {
            response_md = parts.join("\n");
        }
    }

    let mut media_urls = Vec::new();
    // Primary source: item[35] contains full-resolution download URLs (`contribution.usercontent.google.com/download?...`)
    if let Some(media_list) = arr.get(35).and_then(Value::as_array) {
        for m in media_list {
            if let Some(url) = m.get(1).and_then(Value::as_str)
                && url.starts_with("https://")
                && !media_urls.contains(&url.to_string())
            {
                media_urls.push(url.to_string());
            }
        }
    }
    // Fallback: item[32] attachment links or item[17][1] full download URL (skipping item[17][0] =s72-p thumbnail)
    if media_urls.is_empty() {
        if let Some(summary_lines) = arr.get(32).and_then(Value::as_array) {
            for line in summary_lines {
                if let Some(url) = line.get(3).and_then(Value::as_str)
                    && url.starts_with("https://")
                    && !media_urls.contains(&url.to_string())
                {
                    media_urls.push(url.to_string());
                }
            }
        }
        if let Some(url) = arr.get(17).and_then(|v| v.get(1)).and_then(Value::as_str)
            && url.starts_with("https://")
            && !media_urls.contains(&url.to_string())
        {
            media_urls.push(url.to_string());
        }
    }

    let gemini_chat_id = arr
        .get(25)
        .and_then(Value::as_array)
        .and_then(|links| {
            links.iter().find_map(|link| {
                link.get(0)
                    .and_then(Value::as_str)
                    .and_then(extract_gemini_chat_id)
            })
        });

    Some(MyActivityEntry {
        title: prompt.chars().take(120).collect(),
        prompt: prompt.to_string(),
        response_md,
        timestamp,
        media_urls,
        gemini_chat_id,
    })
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
        let gemini_chat_id = item
            .get("titleUrl")
            .and_then(Value::as_str)
            .and_then(extract_gemini_chat_id);

        entries.push(MyActivityEntry {
            title: prompt.clone(),
            prompt,
            response_md: response_parts.join("\n\n"),
            timestamp,
            media_urls,
            gemini_chat_id,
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
        docs.push(myactivity_entry_to_chat_document(entry)?);
    }
    Ok(docs)
}

/// Converts a single `MyActivityEntry` into a deterministic `ChatDocument`.
pub fn myactivity_entry_to_chat_document(entry: &MyActivityEntry) -> Result<ChatDocument, CoreError> {
    let mut key_hasher = Sha256::new();
    key_hasher.update(entry.timestamp.to_rfc3339().as_bytes());
    key_hasher.update(b"|");
    key_hasher.update(entry.prompt.as_bytes());
    let short_id = hex::encode(&key_hasher.finalize()[..8]);
    let external_id = format!("myactivity_{short_id}");

    let mut nodes = BTreeMap::new();
    let user_id = "u_0".to_string();
    let mut user_attachments = Vec::new();
    let mut assistant_attachments = Vec::new();
    for (i, url) in entry.media_urls.iter().enumerate() {
        let filename = url
            .split(['?', '&'])
            .find_map(|part| part.strip_prefix("filename="))
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("attachment_{i}"));
        let lower = filename.to_ascii_lowercase();
        let mime_type = if lower.ends_with(".png") {
            "image/png"
        } else if lower.ends_with(".webp") {
            "image/webp"
        } else if lower.ends_with(".gif") {
            "image/gif"
        } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
            "image/jpeg"
        } else if lower.ends_with(".pdf") {
            "application/pdf"
        } else {
            "application/octet-stream"
        }
        .to_string();

        let att = AttachmentRef {
            id: format!("myact_att_{i}"),
            sha256: String::new(),
            filename,
            mime_type,
            size_bytes: 0,
            relative_path: url.clone(),
        };
        if url.contains("contribution.usercontent.google.com") {
            user_attachments.push(att);
        } else {
            assistant_attachments.push(att);
        }
    }

    let has_response = !entry.response_md.trim().is_empty() || !assistant_attachments.is_empty();
    let assistant_id = "a_0".to_string();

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
            attachments: user_attachments,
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
                attachments: assistant_attachments,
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

    let source_url = entry
        .gemini_chat_id
        .as_ref()
        .map(|cid| format!("https://gemini.google.com/app/{cid}"))
        .unwrap_or_else(|| "https://myactivity.google.com/product/gemini".to_string());
    let metadata = match &entry.gemini_chat_id {
        Some(cid) => json!({ "source": "myactivity", "gemini_chat_id": cid }),
        None => json!({ "source": "myactivity" }),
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
        source_url: Some(source_url),
        content_hash: String::new(),
        root_ids: vec![user_id],
        active_leaf_id: Some(leaf_id),
        nodes,
        metadata,
        unknown_blocks: Vec::new(),
    };
    doc.refresh_content_hash()?;
    Ok(doc)
}

fn extract_gemini_chat_id(url: &str) -> Option<String> {
    let idx = url.find("gemini.google.com/app/")?;
    let rest = &url[idx + "gemini.google.com/app/".len()..];
    let seg = rest.split(['?', '#', '/']).next()?.trim();
    let clean = seg.strip_prefix("c_").unwrap_or(seg);
    if clean.len() >= 8
        && clean
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        Some(clean.to_string())
    } else {
        None
    }
}

fn extract_af_init_data_blobs(html: &str) -> Vec<String> {
    let mut blobs = Vec::new();
    let mut search_from = 0usize;
    while let Some(pos) = html[search_from..].find("AF_initDataCallback(") {
        let block_start = search_from + pos;
        let rest = &html[block_start..];
        if let Some(data_pos) = rest.find("data:") {
            let after_data = rest[data_pos + 5..].trim_start();
            if (after_data.starts_with('[') || after_data.starts_with('{'))
                && let Some(end_idx) = find_balanced_json_end(after_data)
            {
                blobs.push(after_data[..=end_idx].to_string());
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
                    gemini_chat_id: None,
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
        Value::String(s) if (s.starts_with("AODP23Y") || s.starts_with("Ch")) && s.len() >= 16 => {
            Some(s.clone())
        }
        Value::Array(arr) => arr.iter().find_map(find_pagination_cursor),
        _ => None,
    }
}

fn strip_basic_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    let mut in_pre = false;
    let mut link_href: Option<String> = None;
    let mut list_depth = 0usize;
    let mut ol_index: Option<usize> = None;

    while let Some(rel_lt) = input[i..].find('<') {
        let text = &input[i..i + rel_lt];
        out.push_str(text);
        let tag_start = i + rel_lt;
        let Some(rel_gt) = input[tag_start..].find('>') else {
            break;
        };
        let raw_tag = input[tag_start + 1..tag_start + rel_gt].trim();
        i = tag_start + rel_gt + 1;

        let is_close = raw_tag.starts_with('/');
        let tag_body = raw_tag.trim_start_matches('/').trim_end_matches('/').trim();
        let tag_name = tag_body
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();

        match (is_close, tag_name.as_str()) {
            (false, "br") => out.push('\n'),
            (false, "hr") => out.push_str("\n---\n"),
            (true, "p") => out.push_str("\n\n"),
            (false, "p") => {}
            (false, "h1") => out.push_str("\n\n# "),
            (false, "h2") => out.push_str("\n\n## "),
            (false, "h3") => out.push_str("\n\n### "),
            (false, "h4") => out.push_str("\n\n#### "),
            (true, "h1" | "h2" | "h3" | "h4") => out.push_str("\n\n"),
            (false, "strong" | "b") if !in_pre => out.push_str("**"),
            (true, "strong" | "b") if !in_pre => out.push_str("**"),
            (false, "em" | "i") if !in_pre => out.push('*'),
            (true, "em" | "i") if !in_pre => out.push('*'),
            (false, "pre") => {
                in_pre = true;
                out.push_str("\n\n```\n");
            }
            (true, "pre") => {
                in_pre = false;
                if !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str("```\n\n");
            }
            (false, "code") if !in_pre => out.push('`'),
            (true, "code") if !in_pre => out.push('`'),
            (false, "blockquote") => out.push_str("\n> "),
            (true, "blockquote") => out.push_str("\n\n"),
            (false, "ul") => {
                list_depth += 1;
                if list_depth == 1 {
                    out.push('\n');
                }
            }
            (true, "ul") => {
                list_depth = list_depth.saturating_sub(1);
                if list_depth == 0 {
                    out.push('\n');
                }
            }
            (false, "ol") => {
                list_depth += 1;
                ol_index = Some(1);
                if list_depth == 1 {
                    out.push('\n');
                }
            }
            (true, "ol") => {
                list_depth = list_depth.saturating_sub(1);
                ol_index = None;
                if list_depth == 0 {
                    out.push('\n');
                }
            }
            (false, "li") => {
                let indent = "  ".repeat(list_depth.saturating_sub(1));
                if let Some(ref mut idx) = ol_index {
                    out.push_str(&format!("{indent}{idx}. "));
                    *idx += 1;
                } else {
                    out.push_str(&format!("{indent}- "));
                }
            }
            (true, "li") => {
                if !out.ends_with('\n') {
                    out.push('\n');
                }
            }
            (false, "a") if !in_pre => {
                link_href = extract_href_attr(tag_body);
                if link_href.is_some() {
                    out.push('[');
                }
            }
            (true, "a") if !in_pre => {
                if let Some(href) = link_href.take() {
                    out.push_str(&format!("]({href})"));
                }
            }
            _ => {}
        }
    }
    out.push_str(&input[i..]);

    out.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .trim()
        .to_string()
}

fn extract_href_attr(tag_body: &str) -> Option<String> {
    let lower = tag_body.to_ascii_lowercase();
    let idx = lower.find("href=")?;
    let rest = tag_body[idx + 5..].trim_start();
    let (quote, after_q) = if let Some(r) = rest.strip_prefix('"') {
        ('"', r)
    } else if let Some(r) = rest.strip_prefix('\'') {
        ('\'', r)
    } else {
        let val = rest.split_whitespace().next().unwrap_or("").trim();
        return (val.starts_with("https://") || val.starts_with("http://"))
            .then(|| val.to_string());
    };
    let end = after_q.find(quote)?;
    let val = after_q[..end].trim();
    (val.starts_with("https://") || val.starts_with("http://")).then(|| val.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_ds4_payload_with_cursor_and_media() {
        let html = r#"
<script>AF_initDataCallback({key: 'ds:4', hash: '9', data:[[
  [null,null,null,[70],1796815004967617,"AODP23YAAAAgItem1",null,["Приложения Gemini",null,"//www.gstatic.com/myactivity/producticons/gemini.png"],null,["А теперь по животным",null,"Отправлен запрос"],null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,[["https://gemini.google.com/app/fdbed63955b2ef8d","https://gemini.google.com/app/fdbed63955b2ef8d","https://fonts.gstatic.com/link.svg"]],null,[[11,"История Gemini"]],[[70,"Приложения Gemini"]],null,null,null,null,null,[[[null,"<p>Ответ про животных</p>\n"]]]],
  [null,null,null,[70],1796812717743808,"AODP23YAAAAgItem2",null,["Приложения Gemini",null,"//www.gstatic.com/myactivity/producticons/gemini.png"],null,["Сделай",null,"Отправлен запрос"],null,null,null,null,null,null,null,["https://lh3.googleusercontent.com/gg/thumb=s72-p","https://contribution.usercontent.google.com/download?c=1&filename=1000169043.jpg",72,72,1],null,null,null,null,null,null,null,[["https://gemini.google.com/app/ade7d30de62010a0"]],null,[[11,"История Gemini"]],[[70,"Приложения Gemini"]],null,null,null,[[null,"1 сгенерированное изображение."]],null,[[[null,"<p></p>\n"]]],[["watermarked.jpg","https://contribution.usercontent.google.com/download?c=resp&filename=watermarked.jpg",3,["/blob",12345],"https://lh3.googleusercontent.com/gg/thumb2=s72-p","image/png"]]],
  [null,null,null,[70],1796811267015509,"AODP23YAAAAgDeleted",null,["Приложения Gemini",null,"//www.gstatic.com/myactivity/producticons/gemini.png"],null,["Предыдущий отзыв удален."],null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,[[11,"История Gemini"]],[[70,"Приложения Gemini"]]]
],"AODP23YAAACYCursorToken12345"], sideChannel: {}});</script>
"#;

        let (entries, cursor) = parse_myactivity_html(html);
        assert_eq!(cursor.as_deref(), Some("AODP23YAAACYCursorToken12345"));
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].prompt, "А теперь по животным");
        assert_eq!(entries[0].response_md, "Ответ про животных");
        assert_eq!(
            entries[0].gemini_chat_id.as_deref(),
            Some("fdbed63955b2ef8d")
        );
        assert!(entries[0].media_urls.is_empty());

        assert_eq!(entries[1].prompt, "Сделай");
        assert_eq!(entries[1].response_md, "1 сгенерированное изображение.");
        assert_eq!(
            entries[1].gemini_chat_id.as_deref(),
            Some("ade7d30de62010a0")
        );
        assert_eq!(
            entries[1].media_urls,
            vec!["https://contribution.usercontent.google.com/download?c=resp&filename=watermarked.jpg"]
        );
    }
}
