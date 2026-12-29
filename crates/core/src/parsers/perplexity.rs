use std::collections::{BTreeMap, HashSet};

use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use crate::{
    AttachmentRef, CURRENT_CHAT_SCHEMA, ChatDocument, CoreError, MessageNode, Provider, Role,
    UnknownBlock,
};

fn parse_iso(val: Option<&Value>, fallback: DateTime<Utc>) -> DateTime<Utc> {
    val.and_then(Value::as_str)
        .and_then(|s| DateTime::parse_from_rfc3339(s.trim()).ok())
        .map(|dt| dt.with_timezone(&Utc))
        .unwrap_or(fallback)
}

fn push_unique_citation(citations: &mut Vec<Value>, item: &Value) {
    let url = item.get("url").and_then(Value::as_str).unwrap_or("");
    if !url.is_empty()
        && citations
            .iter()
            .any(|c| c.get("url").and_then(Value::as_str) == Some(url))
    {
        return;
    }
    citations.push(item.clone());
}

fn infer_filename_and_mime_from_url(url: &str, idx: usize) -> (String, String) {
    let path_only = url.split('?').next().unwrap_or(url);
    let raw_name = path_only
        .rsplit('/')
        .next()
        .unwrap_or("")
        .trim();
    let filename = if !raw_name.is_empty() && raw_name.contains('.') && raw_name.len() <= 180 {
        raw_name.to_string()
    } else {
        format!("attachment_{idx}")
    };
    let ext = filename
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let mime = match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "pdf" => "application/pdf",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "doc" => "application/msword",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "xls" => "application/vnd.ms-excel",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "txt" | "log" => "text/plain",
        "md" => "text/markdown",
        "csv" => "text/csv",
        "json" => "application/json",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        _ => "application/octet-stream",
    };
    (filename, mime.to_string())
}

fn is_likely_media_url(url: &str) -> bool {
    let (_, mime) = infer_filename_and_mime_from_url(url, 0);
    mime.starts_with("image/")
        || mime.starts_with("video/")
        || mime.starts_with("audio/")
        || matches!(
            mime.as_str(),
            "application/pdf"
                | "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
                | "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
                | "application/vnd.openxmlformats-officedocument.presentationml.presentation"
        )
}

fn first_http_url<'a>(obj: &'a serde_json::Map<String, Value>, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|k| {
        obj.get(*k)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|u| u.starts_with("http://") || u.starts_with("https://"))
    })
}

fn extract_media_item_ref(
    item: &Value,
    id: String,
    prefix: &str,
    idx: usize,
    is_featured: bool,
) -> Option<AttachmentRef> {
    let (url, explicit_mime, is_video_hint, is_image_hint) = if let Some(s) = item.as_str() {
        let u = s.trim();
        if !u.starts_with("http://") && !u.starts_with("https://") {
            return None;
        }
        (u.to_string(), None, false, is_featured)
    } else if let Some(obj) = item.as_object() {
        let explicit_mime = obj
            .get("mime_type")
            .or_else(|| obj.get("content_type"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let medium = obj
            .get("medium")
            .or_else(|| obj.get("type"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        let is_video_hint = medium.contains("video")
            || explicit_mime
                .as_deref()
                .is_some_and(|m| m.to_ascii_lowercase().starts_with("video/"));
        let is_image_hint = is_featured
            || medium.contains("image")
            || explicit_mime
                .as_deref()
                .is_some_and(|m| m.to_ascii_lowercase().starts_with("image/"));

        let primary_keys: &[&str] = if is_video_hint {
            &["video", "video_url", "signed_url", "image", "image_url", "thumbnail", "src"]
        } else {
            &["image", "image_url", "signed_url", "thumbnail", "src", "video", "video_url"]
        };
        let mut chosen = first_http_url(obj, primary_keys).map(ToString::to_string);
        if chosen.is_none()
            && let Some(u) = first_http_url(obj, &["url"])
            && (explicit_mime.as_deref().is_some_and(|m| {
                let ml = m.to_ascii_lowercase();
                ml.starts_with("image/") || ml.starts_with("video/") || ml.starts_with("audio/")
            }) || is_likely_media_url(u))
        {
            chosen = Some(u.to_string());
        }
        let url = chosen?;
        let came_from_image = first_http_url(obj, &["image", "image_url", "thumbnail"]).is_some();
        (url, explicit_mime, is_video_hint, is_image_hint || came_from_image)
    } else {
        return None;
    };

    let (inferred_name, inferred_mime) = infer_filename_and_mime_from_url(&url, idx);
    let filename = if inferred_name == format!("attachment_{idx}") {
        format!("{prefix}_{idx}")
    } else {
        inferred_name
    };
    let mime_type = if let Some(m) = explicit_mime {
        m
    } else if inferred_mime != "application/octet-stream" {
        inferred_mime
    } else if is_video_hint {
        "video/mp4".to_string()
    } else if is_image_hint {
        "image/jpeg".to_string()
    } else {
        "application/octet-stream".to_string()
    };

    Some(AttachmentRef {
        id,
        sha256: String::new(),
        filename,
        mime_type,
        size_bytes: 0,
        relative_path: url,
    })
}

fn push_unique_media_array(
    arr: &[Value],
    base_id: &str,
    prefix: &str,
    is_featured: bool,
    out: &mut Vec<AttachmentRef>,
    seen_urls: &mut HashSet<String>,
) {
    for (idx, item) in arr.iter().enumerate() {
        let id = format!("{base_id}_{prefix}_{idx}");
        if let Some(att) = extract_media_item_ref(item, id, prefix, idx, is_featured)
            && seen_urls.insert(att.relative_path.clone())
        {
            out.push(att);
        }
    }
}

fn extract_entry_attachments(entry: &Value, base_id: &str) -> Vec<AttachmentRef> {
    let mut out = Vec::new();
    let Some(arr) = entry.get("attachments").and_then(Value::as_array) else {
        return out;
    };
    for (idx, item) in arr.iter().enumerate() {
        let (url, explicit_name, explicit_mime, size) = if let Some(s) = item.as_str() {
            (s.trim().to_string(), None, None, 0u64)
        } else if let Some(obj) = item.as_object() {
            let u = obj
                .get("url")
                .or_else(|| obj.get("signed_url"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let n = obj
                .get("filename")
                .or_else(|| obj.get("name"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);
            let m = obj
                .get("mime_type")
                .or_else(|| obj.get("content_type"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);
            let sz = obj
                .get("size_bytes")
                .or_else(|| obj.get("size"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            (u, n, m, sz)
        } else {
            continue;
        };
        if url.is_empty() || (!url.starts_with("http://") && !url.starts_with("https://")) {
            continue;
        }
        let (inferred_name, inferred_mime) = infer_filename_and_mime_from_url(&url, idx);
        out.push(AttachmentRef {
            id: format!("{base_id}_att_{idx}"),
            sha256: String::new(),
            filename: explicit_name.unwrap_or(inferred_name),
            mime_type: explicit_mime.unwrap_or(inferred_mime),
            size_bytes: size,
            relative_path: url,
        });
    }
    out
}

#[derive(Default)]
struct PerplexityResearchPlan {
    goals: Vec<String>,
    queries: Vec<String>,
}

fn extract_from_blocks(
    blocks: &[Value],
    answer_parts: &mut Vec<String>,
    thinking_parts: &mut Vec<String>,
    research_plan: &mut PerplexityResearchPlan,
    citations: &mut Vec<Value>,
    media_attachments: &mut Vec<AttachmentRef>,
    seen_media_urls: &mut HashSet<String>,
    unknown: &mut Vec<UnknownBlock>,
    entry_id: &str,
) {
    // Perplexity's schematized API emits both `ask_text_0_markdown` and `ask_text` with the exact
    // same `markdown_block.answer`. Skip `ask_text` when an `ask_text_*_markdown` block exists.
    let has_indexed_markdown = blocks.iter().any(|b| {
        let u = b.get("intended_usage").and_then(Value::as_str).unwrap_or("");
        u.starts_with("ask_text_") && u.ends_with("_markdown")
    });

    for block in blocks {
        let usage = block
            .get("intended_usage")
            .and_then(Value::as_str)
            .unwrap_or("");
        if let Some(md) = block.get("markdown_block") {
            if has_indexed_markdown && usage == "ask_text" {
                continue;
            }
            let text = if let Some(ans) = md.get("answer").and_then(Value::as_str)
                && !ans.trim().is_empty()
            {
                Some(ans.trim().to_string())
            } else if let Some(chunks) = md.get("chunks").and_then(Value::as_array) {
                let joined: Vec<&str> = chunks.iter().filter_map(Value::as_str).collect();
                let combined = joined.join("");
                (!combined.trim().is_empty()).then(|| combined.trim().to_string())
            } else {
                None
            };
            if let Some(t) = text
                && !answer_parts.iter().any(|existing| existing == &t)
            {
                answer_parts.push(t);
            }
            continue;
        }
        if let Some(wr) = block.get("web_result_block") {
            if let Some(arr) = wr.get("web_results").and_then(Value::as_array) {
                for item in arr {
                    push_unique_citation(citations, item);
                }
            }
            continue;
        }
        if let Some(pb) = block.get("plan_block") {
            if let Some(goals) = pb.get("goals").and_then(Value::as_array) {
                for g in goals {
                    if let Some(desc) = g
                        .get("description")
                        .or_else(|| g.get("text"))
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        if !thinking_parts.iter().any(|existing| existing == desc) {
                            thinking_parts.push(desc.to_string());
                        }
                        if !research_plan.goals.iter().any(|existing| existing == desc) {
                            research_plan.goals.push(desc.to_string());
                        }
                    } else if let Some(s) = g.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                        if !thinking_parts.iter().any(|existing| existing == s) {
                            thinking_parts.push(s.to_string());
                        }
                        if !research_plan.goals.iter().any(|existing| existing == s) {
                            research_plan.goals.push(s.to_string());
                        }
                    }
                }
            }
            if let Some(steps) = pb.get("steps").and_then(Value::as_array) {
                for step in steps {
                    if let Some(queries) = step
                        .get("web_search_queries")
                        .or_else(|| {
                            step.get("initial_query_content")
                                .and_then(|c| c.get("query").map(|_| c))
                                .and_then(|_| None)
                        })
                        .and_then(Value::as_array)
                    {
                        for q in queries {
                            if let Some(qs) = q.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                                let line = format!("Поиск: {qs}");
                                if !thinking_parts.iter().any(|existing| existing == &line) {
                                    thinking_parts.push(line);
                                }
                                if !research_plan.queries.iter().any(|existing| existing == qs) {
                                    research_plan.queries.push(qs.to_string());
                                }
                            }
                        }
                    }
                }
            }
            continue;
        }
        if let Some(mb) = block
            .get("media_block")
            .or_else(|| block.get("image_block"))
            .or_else(|| block.get("media_items_block"))
        {
            let before = media_attachments.len();
            for (field, prefix, is_feat) in [
                ("media_items", "bmedia", false),
                ("images", "bimg", true),
                ("featured_images", "bfeat", true),
                ("items", "bitem", false),
            ] {
                if let Some(arr) = mb.get(field).and_then(Value::as_array) {
                    push_unique_media_array(
                        arr,
                        entry_id,
                        prefix,
                        is_feat,
                        media_attachments,
                        seen_media_urls,
                    );
                }
            }
            if media_attachments.len() == before
                && let Some(att) = extract_media_item_ref(
                    mb,
                    format!("{entry_id}_bmedia_0"),
                    "bmedia",
                    0,
                    block.get("image_block").is_some(),
                )
                && seen_media_urls.insert(att.relative_path.clone())
            {
                media_attachments.push(att);
            }
            continue;
        }
        if !usage.is_empty() {
            unknown.push(UnknownBlock {
                context: format!("perplexity.entry[{entry_id}].block[{usage}]"),
                raw: block.clone(),
            });
        }
    }
}

/// Extracts Markdown text, optional plan/reasoning `thinking`, citations, and media attachments
/// from a Perplexity entry. Supports both live schematized `entry.blocks[]` and legacy `entry.text`.
fn extract_entry_answer_and_sources(
    entry: &Value,
    entry_id: &str,
    unknown: &mut Vec<UnknownBlock>,
) -> (String, Option<String>, Vec<Value>, Vec<AttachmentRef>, Option<Value>) {
    let mut answer_parts = Vec::new();
    let mut thinking_parts = Vec::new();
    let mut citations = Vec::new();
    let mut media_attachments = Vec::new();
    let mut seen_media_urls = HashSet::new();
    let mut research_plan = PerplexityResearchPlan::default();

    if let Some(blocks) = entry.get("blocks").and_then(Value::as_array) {
        extract_from_blocks(
            blocks,
            &mut answer_parts,
            &mut thinking_parts,
            &mut research_plan,
            &mut citations,
            &mut media_attachments,
            &mut seen_media_urls,
            unknown,
            entry_id,
        );
    }

    if let Some(media_items) = entry.get("media_items").and_then(Value::as_array) {
        push_unique_media_array(
            media_items,
            entry_id,
            "media",
            false,
            &mut media_attachments,
            &mut seen_media_urls,
        );
    }
    if let Some(featured) = entry.get("featured_images").and_then(Value::as_array) {
        push_unique_media_array(
            featured,
            entry_id,
            "featured",
            true,
            &mut media_attachments,
            &mut seen_media_urls,
        );
    }

    if answer_parts.is_empty()
        && let Some(raw_text) = entry.get("text").and_then(Value::as_str)
    {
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
        for r in results {
            push_unique_citation(&mut citations, r);
        }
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

    let thinking = (!thinking_parts.is_empty()).then(|| thinking_parts.join("\n"));
    let plan_meta = if !research_plan.goals.is_empty() || !research_plan.queries.is_empty() {
        Some(json!({
            "goals": research_plan.goals,
            "queries": research_plan.queries,
        }))
    } else {
        None
    };
    (md, thinking, citations, media_attachments, plan_meta)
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
            let trimmed = ans.trim().to_string();
            if !answer_parts.iter().any(|existing| existing == &trimmed) {
                answer_parts.push(trimmed);
            }
        }
        if let Some(wr) = obj.get("web_results").and_then(Value::as_array) {
            for item in wr {
                push_unique_citation(citations, item);
            }
        }
        if let Some(content) = obj.get("content") {
            if let Some(s) = content.as_str()
                && !s.trim().is_empty()
            {
                let trimmed = s.trim().to_string();
                if !answer_parts.iter().any(|existing| existing == &trimmed) {
                    answer_parts.push(trimmed);
                }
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
            let joined: Vec<&str> = chunks.iter().filter_map(Value::as_str).collect();
            if !joined.is_empty() {
                let combined = joined.join("");
                if !combined.trim().is_empty()
                    && !answer_parts.iter().any(|existing| existing == combined.trim())
                {
                    answer_parts.push(combined.trim().to_string());
                }
            }
        }
    }
}

/// Parses a Perplexity `/rest/thread/<slug>` JSON response or exported thread object.
pub fn parse_perplexity_thread(raw: &Value, slug_fallback: Option<&str>) -> Result<ChatDocument, CoreError> {
    let now = Utc::now();
    let meta_obj = raw.get("thread_metadata").unwrap_or(&Value::Null);
    let entries = raw
        .get("entries")
        .or_else(|| raw.get("messages"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut unknown_blocks: Vec<UnknownBlock> = Vec::new();

    let ext_id = raw
        .get("id")
        .or_else(|| raw.get("uuid"))
        .or_else(|| raw.get("slug"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            entries.first().and_then(|e| {
                e.get("thread_url_slug")
                    .or_else(|| e.get("backend_uuid"))
                    .and_then(Value::as_str)
            })
        })
        .or(slug_fallback)
        .unwrap_or("unknown")
        .to_string();

    let created_at = parse_iso(
        meta_obj
            .get("created_at")
            .or_else(|| raw.get("created_at"))
            .or_else(|| entries.first().and_then(|e| e.get("entry_created_datetime"))),
        now,
    );
    let updated_at = parse_iso(
        raw.get("updated_at")
            .or_else(|| raw.get("last_query_datetime"))
            .or_else(|| {
                entries.last().and_then(|e| {
                    e.get("entry_updated_datetime")
                        .or_else(|| e.get("updated_datetime"))
                })
            }),
        created_at,
    );

    let mut nodes: BTreeMap<String, MessageNode> = BTreeMap::new();
    let mut root_ids: Vec<String> = Vec::new();
    let mut last_id: Option<String> = None;
    let mut title = raw
        .get("title")
        .or_else(|| entries.first().and_then(|e| e.get("thread_title")))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let mut model_name: Option<String> = None;

    let mut push_node = |id: String,
                         role: Role,
                         content_md: String,
                         thinking: Option<String>,
                         attachments: Vec<AttachmentRef>,
                         ts: DateTime<Utc>,
                         metadata: Value| {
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
                timestamp: Some(ts),
                thinking,
                content_md,
                attachments,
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
        let entry_ts = parse_iso(
            entry
                .get("entry_updated_datetime")
                .or_else(|| entry.get("updated_datetime"))
                .or_else(|| entry.get("entry_created_datetime")),
            created_at,
        );

        let user_attachments = extract_entry_attachments(entry, &base_id);
        let query_str = entry
            .get("query_str")
            .or_else(|| entry.get("query"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());

        if query_str.is_some() || !user_attachments.is_empty() {
            let q = query_str.unwrap_or("");
            if title.is_none() && !q.is_empty() {
                title = Some(q.chars().take(80).collect());
            }
            push_node(
                format!("{base_id}_u"),
                Role::User,
                q.to_string(),
                None,
                user_attachments,
                entry_ts,
                Value::Null,
            );
        }

        if let Some(m) = entry.get("display_model").and_then(Value::as_str)
            && !m.trim().is_empty()
        {
            model_name = Some(m.trim().to_string());
        }

        let (answer_md, thinking, citations, assistant_attachments, research_plan) =
            extract_entry_answer_and_sources(entry, &base_id, &mut unknown_blocks);
        if !answer_md.is_empty() || !assistant_attachments.is_empty() {
            let mut m = serde_json::Map::new();
            if !citations.is_empty() {
                m.insert("citations".to_string(), Value::Array(citations));
            }
            if let Some(plan) = research_plan {
                m.insert("research_plan".to_string(), plan);
            }
            if let Some(src) = entry.get("sources") {
                m.insert("sources".to_string(), src.clone());
            }
            if let Some(rq) = entry.get("related_queries") {
                m.insert("related_queries".to_string(), rq.clone());
            }
            if let Some(media_items) = entry.get("media_items").and_then(Value::as_array)
                && !media_items.is_empty()
            {
                m.insert("media_items".to_string(), Value::Array(media_items.clone()));
            }
            if let Some(featured) = entry.get("featured_images").and_then(Value::as_array)
                && !featured.is_empty()
            {
                m.insert("featured_images".to_string(), Value::Array(featured.clone()));
            }
            push_node(
                format!("{base_id}_a"),
                Role::Assistant,
                answer_md,
                thinking,
                assistant_attachments,
                entry_ts,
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
        unknown_blocks,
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
