use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::{ArchiveStore, ChatAnnotation, ChatDocument, CoreError, MessageNode, NodeId, Role, write_atomic};

#[derive(Debug, Clone)]
pub struct MarkdownExportOptions {
    /// Specific leaf node ID to export; if `None`, uses `chat.active_leaf_id`.
    pub branch_leaf_id: Option<NodeId>,
    /// Whether to include `thinking` blocks in the exported Markdown.
    pub include_thinking: bool,
    /// Whether to include YAML frontmatter.
    pub include_frontmatter: bool,
    /// Whether to include `notes_md` from `ChatAnnotation` (if provided).
    pub include_notes: bool,
    /// Optional relative prefix for attachment links (e.g. `"media/"`).
    pub media_link_prefix: Option<String>,
}

impl Default for MarkdownExportOptions {
    fn default() -> Self {
        Self {
            branch_leaf_id: None,
            include_thinking: true,
            include_frontmatter: true,
            include_notes: true,
            media_link_prefix: None,
        }
    }
}

/// Collects the ordered list of `MessageNode`s from root to the selected leaf.
pub fn collect_branch_nodes<'a>(
    chat: &'a ChatDocument,
    branch_leaf_id: Option<&str>,
) -> Vec<&'a MessageNode> {
    let target_leaf = branch_leaf_id
        .or(chat.active_leaf_id.as_deref())
        .filter(|id| chat.nodes.contains_key(*id));

    if let Some(leaf_id) = target_leaf {
        let mut chain = Vec::new();
        let mut visited = HashSet::new();
        let mut cursor = Some(leaf_id);

        while let Some(id) = cursor {
            if !visited.insert(id) {
                break;
            }
            let Some(node) = chat.nodes.get(id) else {
                break;
            };
            chain.push(node);
            cursor = node.parent_id.as_deref();
        }
        chain.reverse();
        return chain;
    }

    // Fallback: walk down the first child from `root_ids[0]`
    let mut chain = Vec::new();
    let mut visited = HashSet::new();
    let mut cursor = chat.root_ids.first().map(String::as_str);

    while let Some(id) = cursor {
        if !visited.insert(id) {
            break;
        }
        let Some(node) = chat.nodes.get(id) else {
            break;
        };
        chain.push(node);
        cursor = node.children_ids.first().map(String::as_str);
    }

    chain
}

/// Renders the selected chat branch (and optional annotation) into a Markdown string.
pub fn export_chat_to_markdown(
    chat: &ChatDocument,
    annotation: Option<&ChatAnnotation>,
    options: &MarkdownExportOptions,
) -> Result<String, CoreError> {
    let mut out = String::new();
    let effective_title = annotation
        .and_then(|a| a.custom_title.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&chat.title);

    if options.include_frontmatter {
        out.push_str("---\n");
        out.push_str(&format!("id: {}\n", yaml_escape(&chat.id)));
        out.push_str(&format!("title: {}\n", yaml_escape(effective_title)));
        out.push_str(&format!("provider: {}\n", chat.provider.as_str()));
        if let Some(model) = &chat.model {
            out.push_str(&format!("model: {}\n", yaml_escape(model)));
        }
        out.push_str(&format!("created_at: {}\n", chat.created_at.to_rfc3339()));
        out.push_str(&format!("updated_at: {}\n", chat.updated_at.to_rfc3339()));
        if let Some(url) = &chat.source_url {
            out.push_str(&format!("source_url: {}\n", yaml_escape(url)));
        }
        if let Some(ann) = annotation
            && !ann.tags.is_empty()
        {
            out.push_str("tags:\n");
            for tag in &ann.tags {
                out.push_str(&format!("  - {}\n", yaml_escape(tag)));
            }
        }
        out.push_str("---\n\n");
    }

    out.push_str(&format!("# {effective_title}\n\n"));

    let branch = collect_branch_nodes(chat, options.branch_leaf_id.as_deref());
    for node in branch {
        let role_label = match node.role {
            Role::User => "User",
            Role::Assistant => "Assistant",
            Role::System => "System",
            Role::Tool => "Tool",
        };
        if let Some(ts) = node.timestamp {
            out.push_str(&format!("## {role_label} ({})\n\n", ts.to_rfc3339()));
        } else {
            out.push_str(&format!("## {role_label}\n\n"));
        }

        if options.include_thinking
            && let Some(thinking) = &node.thinking
            && !thinking.trim().is_empty()
        {
            out.push_str("<details>\n<summary>Thinking</summary>\n\n");
            out.push_str(thinking.trim());
            out.push_str("\n\n</details>\n\n");
        }

        out.push_str(node.content_md.trim_end());
        out.push_str("\n\n");

        if !node.attachments.is_empty() {
            out.push_str("**Attachments:**\n");
            for att in &node.attachments {
                let link = match &options.media_link_prefix {
                    Some(prefix) => {
                        let name = Path::new(&att.relative_path)
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or(&att.filename);
                        format!("{prefix}{name}")
                    }
                    None => {
                        if att.relative_path.is_empty() {
                            att.filename.clone()
                        } else {
                            att.relative_path.clone()
                        }
                    }
                };
                out.push_str(&format!("- [{}]({link})\n", att.filename));
            }
            out.push('\n');
        }

        if !node.widgets.is_empty() {
            out.push_str("**Widgets:**\n");
            for w in &node.widgets {
                let title = w.title.as_deref().unwrap_or(&w.id);
                out.push_str(&format!("- {title} ({:?}): `{}`\n", w.kind, w.relative_path));
            }
            out.push('\n');
        }
    }

    if options.include_notes
        && let Some(ann) = annotation
        && !ann.notes_md.trim().is_empty()
    {
        out.push_str("---\n\n## Notes\n\n");
        out.push_str(ann.notes_md.trim());
        out.push('\n');
    }

    Ok(out)
}

/// Exports a chat branch to `target_md_path` atomically, and optionally copies referenced
/// media files from `store` into `media_dest_dir` (when both are provided).
pub fn export_chat_to_file(
    chat: &ChatDocument,
    annotation: Option<&ChatAnnotation>,
    target_md_path: &Path,
    store: Option<&ArchiveStore>,
    media_dest_dir: Option<&Path>,
    options: &MarkdownExportOptions,
) -> Result<Vec<PathBuf>, CoreError> {
    let mut copied_files = Vec::new();
    let mut effective_opts = options.clone();

    if let (Some(archive), Some(dest_dir)) = (store, media_dest_dir) {
        fs::create_dir_all(dest_dir)?;
        let branch = collect_branch_nodes(chat, options.branch_leaf_id.as_deref());
        for node in branch {
            for att in &node.attachments {
                if att.relative_path.is_empty() {
                    continue;
                }
                let src = archive.resolve_safe(&att.relative_path)?;
                if src.exists() {
                    let file_name = Path::new(&att.relative_path)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(&att.filename);
                    let dst = dest_dir.join(file_name);
                    fs::copy(&src, &dst)?;
                    copied_files.push(dst);
                }
            }
        }
        if effective_opts.media_link_prefix.is_none()
            && let Some(dir_name) = dest_dir.file_name().and_then(|n| n.to_str())
        {
            effective_opts.media_link_prefix = Some(format!("{dir_name}/"));
        }
    }

    let md = export_chat_to_markdown(chat, annotation, &effective_opts)?;
    write_atomic(target_md_path, md.as_bytes())?;
    Ok(copied_files)
}

fn yaml_escape(s: &str) -> String {
    let escaped = s.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
}
