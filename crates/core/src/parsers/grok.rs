use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use chrono::{DateTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::parsers::zip_reader::ZipArchive;
use crate::sync::{
    chat_matches_local_with_cached_media, find_cached_local_attachment,
    store_downloaded_attachment,
};
use crate::{
    ArchiveStore, AttachmentRef, CURRENT_CHAT_SCHEMA, ChatDocument, CoreError, MessageNode,
    Provider, Role, UnknownBlock,
};

const GROK_BASE_URL: &str = "https://grok.com";
const MAX_JSON_ENTRY_BYTES: u64 = 512 * 1024 * 1024;
const MAX_MEDIA_ENTRY_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrokAssetRef {
    pub node_id: String,
    pub asset_id: String,
    pub filename: Option<String>,
    pub mime_type: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ParsedGrokConversation {
    pub document: ChatDocument,
    pub asset_refs: Vec<GrokAssetRef>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct GrokZipImportReport {
    pub imported: usize,
    pub skipped: usize,
    pub media_imported: usize,
    pub conversations_found: usize,
}

fn ts_from_millis(ms: i64) -> Option<DateTime<Utc>> {
    if ms <= 0 {
        return None;
    }
    let secs = ms.div_euclid(1_000);
    let nanos = (ms.rem_euclid(1_000) as u32) * 1_000_000;
    Utc.timestamp_opt(secs, nanos).single()
}

fn ts_from_value(val: Option<&Value>) -> Option<DateTime<Utc>> {
    let v = val?;
    if let Some(s) = v.as_str() {
        let trimmed = s.trim();
        if let Ok(dt) = DateTime::parse_from_rfc3339(trimmed) {
            return Some(dt.with_timezone(&Utc));
        }
        if let Ok(n) = trimmed.parse::<i64>() {
            return if n.abs() >= 1_000_000_000_000 {
                ts_from_millis(n)
            } else {
                Utc.timestamp_opt(n, 0).single()
            };
        }
        return None;
    }
    if let Some(n) = v.as_i64() {
        return if n.abs() >= 1_000_000_000_000 {
            ts_from_millis(n)
        } else {
            Utc.timestamp_opt(n, 0).single()
        };
    }
    if let Some(f) = v.as_f64()
        && f.is_finite()
        && f > 0.0
    {
        if f >= 1_000_000_000_000.0 {
            return ts_from_millis(f.round() as i64);
        }
        let whole = f.trunc() as i64;
        let nanos = ((f.fract()) * 1_000_000_000.0).round() as u32;
        return Utc.timestamp_opt(whole, nanos.min(999_999_999)).single();
    }
    if let Some(obj) = v.as_object() {
        if let Some(date_val) = obj.get("$date") {
            return ts_from_value(Some(date_val));
        }
        if let Some(num_long) = obj.get("$numberLong") {
            return ts_from_value(Some(num_long));
        }
    }
    None
}

fn map_role(raw_sender: Option<&str>, node_id: &str, unknown: &mut Vec<UnknownBlock>) -> Role {
    match raw_sender.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("human") | Some("user") => Role::User,
        Some("assistant") | Some("grok") | Some("model") => Role::Assistant,
        Some("system") => Role::System,
        Some("tool") => Role::Tool,
        other => {
            unknown.push(UnknownBlock {
                context: format!("grok.response[{node_id}].sender"),
                raw: other
                    .map(|s| Value::String(s.to_string()))
                    .unwrap_or(Value::Null),
            });
            Role::Assistant
        }
    }
}

fn extract_citations(resp: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    let mut push_list = |arr: &[Value]| {
        for item in arr {
            let Some(url) = item.get("url").and_then(Value::as_str).map(str::trim) else {
                continue;
            };
            if url.is_empty() || (!url.starts_with("http://") && !url.starts_with("https://")) {
                continue;
            }
            if !seen.insert(url.to_string()) {
                continue;
            }
            let mut obj = serde_json::Map::new();
            obj.insert("url".to_string(), json!(url));
            let title = item
                .get("title")
                .or_else(|| item.get("metadata_title"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if let Some(t) = title {
                obj.insert("title".to_string(), json!(t));
            }
            let snippet = item
                .get("preview")
                .or_else(|| item.get("description"))
                .or_else(|| item.get("snippet"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if let Some(s) = snippet {
                obj.insert("snippet".to_string(), json!(s));
            }
            if let Some(site) = item
                .get("site_name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                obj.insert("site_name".to_string(), json!(site));
            }
            out.push(Value::Object(obj));
        }
    };

    for key in [
        "web_search_results",
        "webSearchResults",
        "cited_web_search_results",
        "citedWebSearchResults",
    ] {
        if let Some(arr) = resp.get(key).and_then(Value::as_array) {
            push_list(arr);
        }
    }
    if let Some(steps) = resp.get("steps").and_then(Value::as_array) {
        for step in steps {
            if let Some(arr) = step.get("web_search_results").and_then(Value::as_array) {
                push_list(arr);
            }
        }
    }

    out
}

fn extract_thinking(resp: &Value) -> Option<String> {
    let mut parts = Vec::new();
    for key in ["thinking_trace", "thinkingTrace"] {
        if let Some(s) = resp.get(key).and_then(Value::as_str) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                parts.push(trimmed.to_string());
            }
        }
    }
    if parts.is_empty()
        && let Some(steps) = resp.get("steps").and_then(Value::as_array)
    {
        for step in steps {
            if let Some(text) = step.get("tagged_text").and_then(Value::as_str) {
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    parts.push(trimmed.to_string());
                }
            }
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("\n\n"))
    }
}

fn extract_generated_id(path: &str) -> Option<String> {
    // Handles paths like "users/<user_uuid>/generated/<gen_id>/image.jpg"
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    if let Some(pos) = segments.iter().position(|s| *s == "generated")
        && let Some(id) = segments.get(pos + 1)
    {
        return Some((*id).to_string());
    }
    None
}

fn collect_asset_refs(node_id: &str, resp: &Value, out: &mut Vec<GrokAssetRef>) -> (Vec<String>, Vec<String>) {
    let mut meta_by_id: HashMap<String, (Option<String>, Option<String>)> = HashMap::new();
    let mut seen = HashSet::new();
    let mut raw_attachment_ids = Vec::new();
    let mut generated_urls = Vec::new();

    for key in ["file_attachments_metadata", "fileAttachmentsMetadata"] {
        if let Some(arr) = resp.get(key).and_then(Value::as_array) {
            for item in arr {
                let id = item
                    .get("fileMetadataId")
                    .or_else(|| item.get("file_id"))
                    .or_else(|| item.get("id"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let Some(id) = id else { continue };
                let filename = item
                    .get("fileName")
                    .or_else(|| item.get("name"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                let mime = item
                    .get("fileMimeType")
                    .or_else(|| item.get("mime_type"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                meta_by_id.insert(id.to_string(), (filename, mime));
            }
        }
    }

    for key in ["file_attachments", "fileAttachments"] {
        if let Some(arr) = resp.get(key).and_then(Value::as_array) {
            for item in arr {
                if let Some(s) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    raw_attachment_ids.push(s.to_string());
                    if seen.insert(s.to_string()) {
                        let (filename, mime_type) = meta_by_id.remove(s).unwrap_or((None, None));
                        out.push(GrokAssetRef {
                            node_id: node_id.to_string(),
                            asset_id: s.to_string(),
                            filename,
                            mime_type,
                        });
                    }
                } else if let Some(obj) = item.as_object() {
                    let id = obj
                        .get("fileMetadataId")
                        .or_else(|| obj.get("file_id"))
                        .or_else(|| obj.get("id"))
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty());
                    if let Some(id) = id {
                        raw_attachment_ids.push(id.to_string());
                        if seen.insert(id.to_string()) {
                            let filename = obj
                                .get("fileName")
                                .or_else(|| obj.get("name"))
                                .and_then(Value::as_str)
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_string);
                            let mime_type = obj
                                .get("fileMimeType")
                                .or_else(|| obj.get("mime_type"))
                                .and_then(Value::as_str)
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_string);
                            out.push(GrokAssetRef {
                                node_id: node_id.to_string(),
                                asset_id: id.to_string(),
                                filename,
                                mime_type,
                            });
                        }
                    }
                }
            }
        }
    }

    for (id, (filename, mime_type)) in meta_by_id {
        if seen.insert(id.clone()) {
            raw_attachment_ids.push(id.clone());
            out.push(GrokAssetRef {
                node_id: node_id.to_string(),
                asset_id: id,
                filename,
                mime_type,
            });
        }
    }

    for key in ["generated_image_urls", "generatedImageUrls"] {
        if let Some(arr) = resp.get(key).and_then(Value::as_array) {
            for item in arr.iter().filter_map(Value::as_str) {
                let trimmed = item.trim();
                if trimmed.is_empty() {
                    continue;
                }
                generated_urls.push(trimmed.to_string());
                if let Some(gen_id) = extract_generated_id(trimmed)
                    && seen.insert(gen_id.clone())
                {
                    let filename = trimmed
                        .rsplit('/')
                        .next()
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    out.push(GrokAssetRef {
                        node_id: node_id.to_string(),
                        asset_id: gen_id,
                        filename,
                        mime_type: None,
                    });
                }
            }
        }
    }

    (raw_attachment_ids, generated_urls)
}

pub fn parse_grok_conversation(raw: &Value) -> Result<ParsedGrokConversation, CoreError> {
    let now = Utc::now();
    let conv_meta = raw.get("conversation").unwrap_or(raw);

    let external_id = conv_meta
        .get("id")
        .or_else(|| conv_meta.get("conversationId"))
        .or_else(|| conv_meta.get("conversation_id"))
        .or_else(|| raw.get("conversationId"))
        .or_else(|| raw.get("id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("unknown")
        .to_string();

    let title = conv_meta
        .get("title")
        .or_else(|| raw.get("title"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Untitled Chat")
        .to_string();

    let responses = raw
        .get("responses")
        .or_else(|| raw.get("messages"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut unknown_blocks = Vec::new();
    let mut asset_refs = Vec::new();
    let mut nodes: BTreeMap<String, MessageNode> = BTreeMap::new();
    let mut raw_parents: HashMap<String, Option<String>> = HashMap::new();
    let mut detected_model: Option<String> = conv_meta
        .get("model")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let mut min_ts: Option<DateTime<Utc>> = None;
    let mut max_ts: Option<DateTime<Utc>> = None;

    for (idx, item) in responses.iter().enumerate() {
        let resp = item.get("response").unwrap_or(item);
        let node_id = resp
            .get("_id")
            .or_else(|| resp.get("responseId"))
            .or_else(|| resp.get("id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("msg_{idx}"));

        let parent_id = resp
            .get("parent_response_id")
            .or_else(|| resp.get("parentResponseId"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        raw_parents.insert(node_id.clone(), parent_id);

        let role = map_role(
            resp.get("sender")
                .or_else(|| resp.get("role"))
                .and_then(Value::as_str),
            &node_id,
            &mut unknown_blocks,
        );

        let ts = ts_from_value(
            resp.get("create_time").or_else(|| resp.get("createTime")),
        );
        if let Some(t) = ts {
            min_ts = Some(min_ts.map_or(t, |cur| cur.min(t)));
            max_ts = Some(max_ts.map_or(t, |cur| cur.max(t)));
        }

        let mut content_md = resp
            .get("message")
            .or_else(|| resp.get("content"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if content_md.is_empty()
            && role == Role::User
            && let Some(q) = resp.get("query").and_then(Value::as_str)
        {
            content_md = q.trim().to_string();
        }

        let thinking = extract_thinking(resp);
        let model = resp
            .get("model")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if detected_model.is_none()
            && role == Role::Assistant
            && let Some(m) = model
        {
            detected_model = Some(m.to_string());
        }

        let (raw_attachment_ids, generated_urls) =
            collect_asset_refs(&node_id, resp, &mut asset_refs);

        if content_md.is_empty()
            && thinking.is_none()
            && raw_attachment_ids.is_empty()
            && generated_urls.is_empty()
        {
            continue;
        }

        let mut meta_obj = serde_json::Map::new();
        if let Some(m) = model {
            meta_obj.insert("model".to_string(), json!(m));
        }
        let citations = extract_citations(resp);
        if !citations.is_empty() {
            meta_obj.insert("citations".to_string(), Value::Array(citations));
        }
        if !generated_urls.is_empty() {
            meta_obj.insert("generated_image_urls".to_string(), json!(generated_urls));
        }
        if !raw_attachment_ids.is_empty() {
            meta_obj.insert("file_attachments".to_string(), json!(raw_attachment_ids));
        }

        nodes.insert(
            node_id.clone(),
            MessageNode {
                id: node_id,
                parent_id: None,
                children_ids: Vec::new(),
                role,
                timestamp: ts,
                thinking,
                content_md,
                attachments: Vec::new(),
                widgets: Vec::new(),
                metadata: if meta_obj.is_empty() {
                    Value::Null
                } else {
                    Value::Object(meta_obj)
                },
            },
        );
    }

    let node_ids: Vec<String> = nodes.keys().cloned().collect();
    let kept_ids: HashSet<String> = node_ids.iter().cloned().collect();
    let resolve_kept_ancestor = |start: Option<&str>| -> Option<String> {
        let mut visited = HashSet::new();
        let mut cur = start.map(str::to_string);
        while let Some(id) = cur {
            if !visited.insert(id.clone()) {
                break;
            }
            if kept_ids.contains(&id) {
                return Some(id);
            }
            cur = raw_parents.get(&id).cloned().flatten();
        }
        None
    };

    let mut root_ids = Vec::new();
    let mut child_links: Vec<(String, String)> = Vec::new();
    for id in &node_ids {
        let parent_id = resolve_kept_ancestor(raw_parents.get(id).and_then(|p| p.as_deref()));
        if let Some(ref pid) = parent_id {
            child_links.push((pid.clone(), id.clone()));
        } else {
            root_ids.push(id.clone());
        }
        if let Some(node) = nodes.get_mut(id) {
            node.parent_id = parent_id;
        }
    }
    for (pid, cid) in child_links {
        if let Some(parent) = nodes.get_mut(&pid) {
            parent.children_ids.push(cid);
        }
    }

    // Sort root_ids and children_ids chronologically (then by id for determinism).
    let ts_map: HashMap<String, Option<DateTime<Utc>>> = nodes
        .iter()
        .map(|(k, v)| (k.clone(), v.timestamp))
        .collect();
    let cmp_ids = |a: &String, b: &String| {
        ts_map
            .get(a)
            .copied()
            .flatten()
            .cmp(&ts_map.get(b).copied().flatten())
            .then_with(|| a.cmp(b))
    };
    root_ids.sort_by(cmp_ids);
    for node in nodes.values_mut() {
        if node.children_ids.len() > 1 {
            node.children_ids.sort_by(cmp_ids);
        }
    }

    let active_leaf_id = conv_meta
        .get("leaf_response_id")
        .or_else(|| conv_meta.get("leafResponseId"))
        .and_then(Value::as_str)
        .and_then(|id| resolve_kept_ancestor(Some(id)))
        .or_else(|| {
            nodes
                .values()
                .filter(|n| n.children_ids.is_empty())
                .max_by(|a, b| a.timestamp.cmp(&b.timestamp).then_with(|| a.id.cmp(&b.id)))
                .map(|n| n.id.clone())
        })
        .or_else(|| nodes.keys().next_back().cloned());

    let created_at = ts_from_value(
        conv_meta
            .get("create_time")
            .or_else(|| conv_meta.get("createTime")),
    )
    .or(min_ts)
    .unwrap_or(now);
    let updated_at = ts_from_value(
        conv_meta
            .get("modify_time")
            .or_else(|| conv_meta.get("modifyTime"))
            .or_else(|| conv_meta.get("update_time")),
    )
    .or(max_ts)
    .unwrap_or(created_at);

    let mut document = ChatDocument {
        schema_version: CURRENT_CHAT_SCHEMA,
        id: format!("grok_{external_id}"),
        external_id,
        provider: Provider::Grok,
        title,
        model: detected_model,
        created_at,
        updated_at,
        source_url: None,
        content_hash: String::new(),
        root_ids,
        active_leaf_id,
        nodes,
        metadata: Value::Null,
        unknown_blocks,
    };
    document.source_url = Some(format!("{GROK_BASE_URL}/c/{}", document.external_id));
    document.refresh_content_hash()?;

    Ok(ParsedGrokConversation {
        document,
        asset_refs,
    })
}

pub fn parse_grok_export(raw: &Value) -> Result<Vec<ParsedGrokConversation>, CoreError> {
    if let Some(arr) = raw.as_array() {
        let mut out = Vec::with_capacity(arr.len());
        for item in arr {
            out.push(parse_grok_conversation(item)?);
        }
        return Ok(out);
    }
    if let Some(arr) = raw.get("conversations").and_then(Value::as_array) {
        let mut out = Vec::with_capacity(arr.len());
        for item in arr {
            out.push(parse_grok_conversation(item)?);
        }
        return Ok(out);
    }
    if raw.get("conversation").is_some()
        || raw.get("responses").is_some()
        || raw.get("messages").is_some()
    {
        return Ok(vec![parse_grok_conversation(raw)?]);
    }
    Err(CoreError::Sync(
        "Ожидался JSON экспорта Grok (prod-grok-backend.json с полем conversations или массив разговоров)".to_string(),
    ))
}

fn is_macos_junk(name: &str) -> bool {
    name.starts_with("__MACOSX/") || name.contains("/__MACOSX/")
}

fn basename(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

fn is_grok_backend_json(name: &str) -> bool {
    if is_macos_junk(name) {
        return false;
    }
    let lower = basename(name).to_ascii_lowercase();
    lower == "prod-grok-backend.json"
}

fn is_fallback_grok_json(name: &str) -> bool {
    if is_macos_junk(name) {
        return false;
    }
    let lower = basename(name).to_ascii_lowercase();
    lower.ends_with(".json")
        && (lower.contains("grok") || lower == "conversations.json")
        && !lower.contains("billing")
        && !lower.contains("auth-mgmt")
}

struct GrokAssetIndex {
    by_id: HashMap<String, Vec<usize>>,
    by_basename: HashMap<String, Vec<usize>>,
}

impl GrokAssetIndex {
    fn build<R: std::io::Read + std::io::Seek>(zip: &ZipArchive<R>) -> Self {
        let mut by_id: HashMap<String, Vec<usize>> = HashMap::new();
        let mut by_basename: HashMap<String, Vec<usize>> = HashMap::new();

        for (idx, entry) in zip.entries().iter().enumerate() {
            if entry.is_dir || is_macos_junk(&entry.name) {
                continue;
            }
            let lower_path = entry.name.to_ascii_lowercase();
            let base = basename(&lower_path);
            if base.is_empty() || base.ends_with(".json") {
                continue;
            }
            by_basename.entry(base.to_string()).or_default().push(idx);

            // In prod-mc-asset-server/<uuid>/content, the parent directory name is the asset ID.
            let segments: Vec<&str> = lower_path.split('/').filter(|s| !s.is_empty()).collect();
            if segments.len() >= 2 {
                let parent = segments[segments.len() - 2];
                if parent != "prod-mc-asset-server" && !parent.is_empty() {
                    by_id.entry(parent.to_string()).or_default().push(idx);
                }
            }
            let stem = base.rsplit_once('.').map(|(s, _)| s).unwrap_or(base);
            if !stem.is_empty() && stem != "content" {
                by_id.entry(stem.to_string()).or_default().push(idx);
            }
        }

        Self { by_id, by_basename }
    }

    fn find_entry<R: std::io::Read + std::io::Seek>(
        &self,
        zip: &ZipArchive<R>,
        asset_ref: &GrokAssetRef,
    ) -> Option<usize> {
        let id_lower = asset_ref.asset_id.trim().to_ascii_lowercase();
        let candidates = self.by_id.get(&id_lower).or_else(|| {
            asset_ref
                .filename
                .as_deref()
                .map(|f| basename(f).to_ascii_lowercase())
                .and_then(|f| self.by_basename.get(&f))
        });

        candidates?
            .iter()
            .copied()
            .max_by_key(|&idx| zip.entries()[idx].uncompressed_size)
    }
}

/// Imports an official Grok/xAI account data export `.zip` archive
/// (locating `prod-grok-backend.json` and linking files from `prod-mc-asset-server/`).
pub fn import_grok_zip_file(
    zip_path: &Path,
    store: &ArchiveStore,
) -> Result<GrokZipImportReport, CoreError> {
    let file = File::open(zip_path)?;
    let reader = BufReader::new(file);
    let mut zip = ZipArchive::open(reader)?;

    let mut json_entries: Vec<(usize, String)> = zip
        .entries()
        .iter()
        .enumerate()
        .filter(|(_, e)| !e.is_dir && is_grok_backend_json(&e.name))
        .map(|(i, e)| (i, e.name.clone()))
        .collect();

    if json_entries.is_empty() {
        json_entries = zip
            .entries()
            .iter()
            .enumerate()
            .filter(|(_, e)| !e.is_dir && is_fallback_grok_json(&e.name))
            .map(|(i, e)| (i, e.name.clone()))
            .collect();
    }

    if json_entries.is_empty() {
        return Err(CoreError::Sync(
            "В ZIP-архиве не найден prod-grok-backend.json".to_string(),
        ));
    }

    let asset_index = GrokAssetIndex::build(&zip);
    let mut persisted_cache: HashMap<usize, (String, String, u64, String)> = HashMap::new();
    let mut report = GrokZipImportReport::default();

    for (entry_idx, entry_name) in json_entries {
        let json_bytes = zip.read_entry(entry_idx, MAX_JSON_ENTRY_BYTES)?;
        let raw: Value = serde_json::from_slice(&json_bytes)
            .map_err(|e| CoreError::Sync(format!("Некорректный JSON в {entry_name}: {e}")))?;
        let parsed_list = parse_grok_export(&raw)?;
        report.conversations_found += parsed_list.len();

        for mut parsed in parsed_list {
            let existing = store.read_chat(&parsed.document.id).ok().flatten();

            if !parsed.asset_refs.is_empty() {
                for asset_ref in &parsed.asset_refs {
                    if let Some(cached) = find_cached_local_attachment(
                        store,
                        existing.as_ref(),
                        &asset_ref.node_id,
                        &asset_ref.asset_id,
                    ) && let Some(node) = parsed.document.nodes.get_mut(&asset_ref.node_id)
                    {
                        node.attachments.push(cached);
                        continue;
                    }

                    let Some(media_idx) = asset_index.find_entry(&zip, asset_ref) else {
                        continue;
                    };

                    let media_name = zip.entries()[media_idx].name.clone();
                    let fallback_name = asset_ref
                        .filename
                        .clone()
                        .unwrap_or_else(|| asset_ref.asset_id.clone());

                    let persisted = if let Some(cached) = persisted_cache.get(&media_idx) {
                        Some(cached.clone())
                    } else {
                        match zip.read_entry(media_idx, MAX_MEDIA_ENTRY_BYTES) {
                            Ok(bytes) => {
                                let mime_hint = asset_ref.mime_type.clone().unwrap_or_default();
                                let mut temp_att = AttachmentRef {
                                    id: asset_ref.asset_id.clone(),
                                    sha256: String::new(),
                                    filename: fallback_name.clone(),
                                    mime_type: mime_hint.clone(),
                                    size_bytes: 0,
                                    relative_path: media_name.clone(),
                                };
                                match store_downloaded_attachment(
                                    store,
                                    &mut temp_att,
                                    &bytes,
                                    mime_hint,
                                ) {
                                    Ok(_) => {
                                        let entry = (
                                            temp_att.sha256,
                                            temp_att.mime_type,
                                            temp_att.size_bytes,
                                            temp_att.relative_path,
                                        );
                                        persisted_cache.insert(media_idx, entry.clone());
                                        report.media_imported += 1;
                                        Some(entry)
                                    }
                                    Err(err) => {
                                        tracing::warn!(
                                            chat_id = %parsed.document.id,
                                            entry = %media_name,
                                            error = %err,
                                            "Skipping invalid Grok ZIP attachment"
                                        );
                                        None
                                    }
                                }
                            }
                            Err(err) => {
                                tracing::warn!(
                                    chat_id = %parsed.document.id,
                                    entry = %media_name,
                                    error = %err,
                                    "Failed to read Grok ZIP attachment"
                                );
                                None
                            }
                        }
                    };

                    if let Some((sha, mime, size_bytes, rel_path)) = persisted
                        && let Some(node) = parsed.document.nodes.get_mut(&asset_ref.node_id)
                    {
                        node.attachments.push(AttachmentRef {
                            id: asset_ref.asset_id.clone(),
                            sha256: sha,
                            filename: fallback_name,
                            mime_type: mime,
                            size_bytes,
                            relative_path: rel_path,
                        });
                    }
                }

                parsed.document.refresh_content_hash()?;
            }

            if let Some(ref ex) = existing
                && chat_matches_local_with_cached_media(ex, &parsed.document, store)
            {
                report.skipped += 1;
                continue;
            }

            store.write_chat(&parsed.document)?;
            report.imported += 1;
        }
    }

    Ok(report)
}
