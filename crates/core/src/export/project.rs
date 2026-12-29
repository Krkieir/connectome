use std::collections::HashSet;
use std::fs;
use std::path::Path;

use crate::export::html::build_stored_zip;
use crate::{
    ArchiveStore, CoreError, MarkdownExportOptions, collect_branch_nodes, export_chat_to_markdown,
};

/// Metadata describing a project/contour to export as a bundle.
#[derive(Debug, Clone)]
pub struct ProjectExportMeta {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub status: String,
    pub summary_md: String,
    pub chat_ids: Vec<String>,
}

/// Summary statistics for a completed project export bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectExportStats {
    pub exported_chats: usize,
    pub skipped_chats: usize,
    pub included_media: usize,
}

fn sanitize_filename_segment(raw: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in raw.trim().chars() {
        let forbidden = matches!(
            ch,
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '[' | ']' | '#'
        );
        if forbidden || ch.is_control() {
            if !last_dash && !out.is_empty() {
                out.push('-');
                last_dash = true;
            }
        } else if ch.is_whitespace() {
            if !last_dash && !out.is_empty() {
                out.push('-');
                last_dash = true;
            }
        } else {
            out.push(ch);
            last_dash = false;
        }
        if out.chars().count() >= max_chars {
            break;
        }
    }
    let trimmed = out.trim_matches(|c| c == '-' || c == '.' || c == ' ');
    if trimmed.is_empty() {
        "untitled".to_string()
    } else {
        trimmed.to_string()
    }
}

fn yaml_escape(s: &str) -> String {
    let escaped = s.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
}

/// Exports a project/contour as an Obsidian-ready `.zip` bundle containing:
/// - `<project-slug>.md` (index note with frontmatter, summary, and `[[chats/...|Title]]` wiki-links)
/// - `chats/<NN>-<title>-<short-id>.md` (each chat note with back-link to the index note)
/// - `media/<file>` (deduplicated local attachments when `include_images` is true)
pub fn export_project_to_obsidian_zip(
    project: &ProjectExportMeta,
    store: &ArchiveStore,
    options: &MarkdownExportOptions,
    include_images: bool,
) -> Result<(Vec<u8>, ProjectExportStats), CoreError> {
    let project_slug = sanitize_filename_segment(&project.name, 64);
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut index_links: Vec<String> = Vec::new();
    let mut seen_media: HashSet<String> = HashSet::new();
    let mut exported_chats = 0usize;
    let mut skipped_chats = 0usize;

    let mut chat_opts = options.clone();
    if include_images {
        chat_opts.media_link_prefix = Some("../media/".to_string());
    }

    for (idx, chat_id) in project.chat_ids.iter().enumerate() {
        let chat = match store.read_chat(chat_id) {
            Ok(Some(c)) => c,
            _ => {
                skipped_chats += 1;
                continue;
            }
        };
        let annotation = store.read_annotation(chat_id).ok().flatten();
        let title = annotation
            .as_ref()
            .and_then(|a| a.custom_title.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&chat.title)
            .to_string();

        let short_id: String = chat_id.chars().rev().take(8).collect::<Vec<_>>().into_iter().rev().collect();
        let chat_stem = format!(
            "{:02}-{}-{}",
            idx + 1,
            sanitize_filename_segment(&title, 48),
            sanitize_filename_segment(&short_id, 12)
        );
        let chat_rel = format!("chats/{chat_stem}.md");

        let mut md = export_chat_to_markdown(&chat, annotation.as_ref(), &chat_opts)?;
        // Add Obsidian back-link to the project index note right after frontmatter (or at top).
        let backlink = format!("> Project: [[{project_slug}|{}]]\n\n", project.name);
        if let Some(after_fm) = md.strip_prefix("---\n").and_then(|rest| rest.find("\n---\n").map(|pos| 4 + pos + 5)) {
            let mut updated = String::with_capacity(md.len() + backlink.len() + 2);
            updated.push_str(&md[..after_fm]);
            updated.push('\n');
            updated.push_str(&backlink);
            updated.push_str(md[after_fm..].trim_start_matches('\n'));
            md = updated;
        } else {
            md = format!("{backlink}{md}");
        }

        let safe_display = title.replace('|', "—").replace('\n', " ");
        index_links.push(format!(
            "- [[chats/{chat_stem}|{safe_display}]] (`{}` · {})",
            chat.provider.as_str(),
            chat.created_at.format("%Y-%m-%d")
        ));
        files.push((chat_rel, md.into_bytes()));
        exported_chats += 1;

        if include_images {
            for node in collect_branch_nodes(&chat, chat_opts.branch_leaf_id.as_deref()) {
                for att in &node.attachments {
                    if att.relative_path.is_empty()
                        || att.relative_path.starts_with("http://")
                        || att.relative_path.starts_with("https://")
                    {
                        continue;
                    }
                    let Ok(src) = store.resolve_safe(&att.relative_path) else {
                        continue;
                    };
                    let Ok(bytes) = fs::read(&src) else {
                        continue;
                    };
                    let name = Path::new(&att.relative_path)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(&att.filename);
                    let entry_name = format!("media/{name}");
                    if seen_media.insert(entry_name.clone()) {
                        files.push((entry_name, bytes));
                    }
                }
            }
        }
    }

    let mut index_md = String::new();
    index_md.push_str("---\n");
    index_md.push_str(&format!("id: {}\n", yaml_escape(&project.id)));
    index_md.push_str(&format!("title: {}\n", yaml_escape(&project.name)));
    index_md.push_str(&format!("kind: {}\n", yaml_escape(&project.kind)));
    index_md.push_str(&format!("status: {}\n", yaml_escape(&project.status)));
    index_md.push_str(&format!("chat_count: {exported_chats}\n"));
    index_md.push_str("---\n\n");
    index_md.push_str(&format!("# {}\n\n", project.name));
    if !project.summary_md.trim().is_empty() {
        index_md.push_str(project.summary_md.trim());
        index_md.push_str("\n\n");
    }
    index_md.push_str("## Dialogs\n\n");
    if index_links.is_empty() {
        index_md.push_str("_No exported dialogs._\n");
    } else {
        for line in &index_links {
            index_md.push_str(line);
            index_md.push('\n');
        }
    }

    let mut all_entries: Vec<(&str, &[u8])> = Vec::with_capacity(files.len() + 1);
    let index_name = format!("{project_slug}.md");
    let index_bytes = index_md.into_bytes();
    all_entries.push((&index_name, &index_bytes));
    for (name, bytes) in &files {
        all_entries.push((name.as_str(), bytes.as_slice()));
    }

    let zip = build_stored_zip(&all_entries);
    Ok((
        zip,
        ProjectExportStats {
            exported_chats,
            skipped_chats,
            included_media: seen_media.len(),
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AttachmentRef, ChatDocument, MessageNode, Provider, Role};
    use chrono::Utc;
    use serde_json::Value;
    use sha2::{Digest, Sha256};
    use std::collections::BTreeMap;

    #[test]
    fn project_obsidian_zip_contains_index_wikilinks_and_deduped_media() {
        let dir = std::env::temp_dir().join(format!("connectome-proj-exp-{}", uuid::Uuid::new_v4()));
        let store = ArchiveStore::new(&dir);
        let _ = store.ensure_layout();

        let media_bytes = b"shared-image-bytes";
        let sha = hex::encode(Sha256::digest(media_bytes));
        let media_rel = format!("assets/media/{sha}.png");
        let _ = fs::write(store.root().join(&media_rel), media_bytes);

        let now = Utc::now();
        for (id, title) in [("gemini_a1", "First Chat"), ("chatgpt_b2", "Second Chat")] {
            let mut nodes = BTreeMap::new();
            nodes.insert(
                "n1".to_string(),
                MessageNode {
                    id: "n1".to_string(),
                    parent_id: None,
                    children_ids: vec![],
                    role: Role::Assistant,
                    timestamp: Some(now),
                    thinking: None,
                    content_md: format!("Body for {title}"),
                    attachments: vec![AttachmentRef {
                        id: "att".to_string(),
                        sha256: sha.clone(),
                        filename: "img.png".to_string(),
                        mime_type: "image/png".to_string(),
                        size_bytes: media_bytes.len() as u64,
                        relative_path: media_rel.clone(),
                    }],
                    widgets: vec![],
                    metadata: Value::Null,
                },
            );
            let mut chat = ChatDocument {
                schema_version: 1,
                id: id.to_string(),
                external_id: id.to_string(),
                provider: Provider::Gemini,
                title: title.to_string(),
                model: None,
                created_at: now,
                updated_at: now,
                source_url: None,
                content_hash: String::new(),
                root_ids: vec!["n1".to_string()],
                active_leaf_id: Some("n1".to_string()),
                nodes,
                metadata: Value::Null,
                unknown_blocks: vec![],
            };
            let _ = chat.refresh_content_hash();
            let _ = store.write_chat(&chat);
        }

        let meta = ProjectExportMeta {
            id: "proj_1".to_string(),
            name: "My Research".to_string(),
            kind: "project".to_string(),
            status: "active".to_string(),
            summary_md: "Summary paragraph.".to_string(),
            chat_ids: vec![
                "gemini_a1".to_string(),
                "chatgpt_b2".to_string(),
                "missing_chat".to_string(),
            ],
        };
        let (zip, stats) = export_project_to_obsidian_zip(
            &meta,
            &store,
            &MarkdownExportOptions::default(),
            true,
        )
        .expect("export ok");

        assert_eq!(stats.exported_chats, 2);
        assert_eq!(stats.skipped_chats, 1);
        assert_eq!(stats.included_media, 1);
        let text = String::from_utf8_lossy(&zip);
        assert!(text.contains("My-Research.md"));
        assert!(text.contains("[[chats/01-First-Chat-"));
        assert!(text.contains("[[My-Research|My Research]]"));
        assert!(text.contains(&format!("media/{sha}.png")));

        let _ = fs::remove_dir_all(dir);
    }
}
