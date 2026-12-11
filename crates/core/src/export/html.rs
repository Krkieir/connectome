use std::fs;
use std::path::Path;

use crate::{
    ArchiveStore, ChatAnnotation, ChatDocument, CoreError, Role, collect_branch_nodes,
    export::markdown::{MarkdownExportOptions, export_chat_to_markdown},
};

const BASE64_TABLE: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn encode_base64(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(BASE64_TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(BASE64_TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(BASE64_TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(BASE64_TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in bytes {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Builds a valid uncompressed (STORED) ZIP archive in memory.
pub fn build_stored_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central_dir = Vec::new();

    for (name, data) in entries {
        let name_bytes = name.as_bytes();
        let crc = crc32(data);
        let size = data.len() as u32;
        let offset = out.len() as u32;

        // Local file header
        out.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 flag
        out.extend_from_slice(&0u16.to_le_bytes()); // compression: 0 (STORED)
        out.extend_from_slice(&0u16.to_le_bytes()); // mod time
        out.extend_from_slice(&0u16.to_le_bytes()); // mod date
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);

        // Central directory header
        central_dir.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
        central_dir.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central_dir.extend_from_slice(&20u16.to_le_bytes()); // version needed
        central_dir.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // compression
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&crc.to_le_bytes());
        central_dir.extend_from_slice(&size.to_le_bytes());
        central_dir.extend_from_slice(&size.to_le_bytes());
        central_dir.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0u32.to_le_bytes());
        central_dir.extend_from_slice(&offset.to_le_bytes());
        central_dir.extend_from_slice(name_bytes);
    }

    let cd_offset = out.len() as u32;
    let cd_size = central_dir.len() as u32;
    out.extend_from_slice(&central_dir);

    // End of central directory
    let count = entries.len() as u16;
    out.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());

    out
}

fn read_attachment_data_uri(
    store: &ArchiveStore,
    relative_path: &str,
    mime_type: &str,
) -> Option<String> {
    if relative_path.is_empty()
        || relative_path.starts_with("http://")
        || relative_path.starts_with("https://")
    {
        return None;
    }
    let path = store.resolve_safe(relative_path).ok()?;
    let bytes = fs::read(path).ok()?;
    let mime = if mime_type.is_empty() {
        "application/octet-stream"
    } else {
        mime_type
    };
    Some(format!("data:{mime};base64,{}", encode_base64(&bytes)))
}

/// Exports chat to Markdown, optionally embedding local images as `data:...;base64,...` URIs.
pub fn export_chat_to_markdown_with_images(
    chat: &ChatDocument,
    annotation: Option<&ChatAnnotation>,
    store: Option<&ArchiveStore>,
    options: &MarkdownExportOptions,
    embed_base64_images: bool,
) -> Result<String, CoreError> {
    let mut md = export_chat_to_markdown(chat, annotation, options)?;
    if !embed_base64_images {
        return Ok(md);
    }
    let Some(store) = store else {
        return Ok(md);
    };

    let branch = collect_branch_nodes(chat, options.branch_leaf_id.as_deref());
    for node in branch {
        for att in &node.attachments {
            if !att.mime_type.starts_with("image/") {
                continue;
            }
            if let Some(data_uri) = read_attachment_data_uri(store, &att.relative_path, &att.mime_type)
            {
                let old_link = format!("- [{}]({})", att.filename, att.relative_path);
                let new_img = format!("![{}]({data_uri})", att.filename);
                md = md.replace(&old_link, &new_img);
            }
        }
    }
    Ok(md)
}

/// Exports chat as an Obsidian-friendly `.zip` containing `chat.md` and `media/<file>` assets.
pub fn export_chat_to_obsidian_zip(
    chat: &ChatDocument,
    annotation: Option<&ChatAnnotation>,
    store: Option<&ArchiveStore>,
    options: &MarkdownExportOptions,
    include_images: bool,
) -> Result<Vec<u8>, CoreError> {
    let mut effective_opts = options.clone();
    if include_images {
        effective_opts.media_link_prefix = Some("media/".to_string());
    }
    let md = export_chat_to_markdown(chat, annotation, &effective_opts)?;
    let mut files: Vec<(String, Vec<u8>)> = vec![("chat.md".to_string(), md.into_bytes())];

    if include_images && let Some(store) = store {
        let mut seen = std::collections::HashSet::new();
        for node in collect_branch_nodes(chat, effective_opts.branch_leaf_id.as_deref()) {
            for att in &node.attachments {
                if att.relative_path.is_empty()
                    || att.relative_path.starts_with("http://")
                    || att.relative_path.starts_with("https://")
                {
                    continue;
                }
                if let Ok(src) = store.resolve_safe(&att.relative_path)
                    && let Ok(bytes) = fs::read(&src)
                {
                    let name = Path::new(&att.relative_path)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(&att.filename);
                    let entry_name = format!("media/{name}");
                    if seen.insert(entry_name.clone()) {
                        files.push((entry_name, bytes));
                    }
                }
            }
        }
    }

    let refs: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    Ok(build_stored_zip(&refs))
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn render_markdown_simple_html(md: &str) -> String {
    let mut out = String::new();
    let mut in_code = false;
    let mut code_lang = String::new();
    let mut code_buf = String::new();

    for line in md.lines() {
        if let Some(rest) = line.strip_prefix("```") {
            if in_code {
                out.push_str(&format!(
                    "<pre><code class=\"language-{}\">{}</code></pre>\n",
                    escape_html(&code_lang),
                    escape_html(&code_buf)
                ));
                code_buf.clear();
                code_lang.clear();
                in_code = false;
            } else {
                in_code = true;
                code_lang = rest.trim().to_string();
            }
            continue;
        }
        if in_code {
            code_buf.push_str(line);
            code_buf.push('\n');
            continue;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            out.push_str("<br/>\n");
        } else if let Some(h) = trimmed.strip_prefix("### ") {
            out.push_str(&format!("<h3>{}</h3>\n", escape_html(h)));
        } else if let Some(h) = trimmed.strip_prefix("## ") {
            out.push_str(&format!("<h2>{}</h2>\n", escape_html(h)));
        } else if let Some(h) = trimmed.strip_prefix("# ") {
            out.push_str(&format!("<h1>{}</h1>\n", escape_html(h)));
        } else if let Some(q) = trimmed.strip_prefix("> ") {
            out.push_str(&format!("<blockquote>{}</blockquote>\n", escape_html(q)));
        } else {
            out.push_str(&format!("<p>{}</p>\n", escape_html(line)));
        }
    }
    if in_code && !code_buf.is_empty() {
        out.push_str(&format!(
            "<pre><code>{}</code></pre>\n",
            escape_html(&code_buf)
        ));
    }
    out
}

/// Exports chat as a self-contained HTML5 document with optional embedded base64 images.
pub fn export_chat_to_html(
    chat: &ChatDocument,
    annotation: Option<&ChatAnnotation>,
    store: Option<&ArchiveStore>,
    include_thinking: bool,
    embed_images: bool,
) -> Result<String, CoreError> {
    let effective_title = annotation
        .and_then(|a| a.custom_title.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&chat.title);

    let mut body = String::new();
    for node in collect_branch_nodes(chat, None) {
        let (role_cls, role_label) = match node.role {
            Role::User => ("user", "Вы"),
            Role::Assistant => ("assistant", "Ассистент"),
            Role::System => ("system", "Система"),
            Role::Tool => ("tool", "Инструмент"),
        };
        body.push_str(&format!("<section class=\"msg {role_cls}\">"));
        body.push_str("<div class=\"msg-head\">");
        body.push_str(&format!("<span class=\"role\">{role_label}</span>"));
        if let Some(ts) = node.timestamp {
            body.push_str(&format!(
                "<span class=\"ts\">{}</span>",
                escape_html(&ts.format("%Y-%m-%d %H:%M").to_string())
            ));
        }
        body.push_str("</div>");

        if include_thinking
            && let Some(thinking) = &node.thinking
            && !thinking.trim().is_empty()
        {
            body.push_str("<details class=\"thinking\"><summary>Thinking</summary><div class=\"thinking-body\">");
            body.push_str(&render_markdown_simple_html(thinking.trim()));
            body.push_str("</div></details>");
        }

        body.push_str("<div class=\"msg-body\">");
        body.push_str(&render_markdown_simple_html(node.content_md.trim_end()));
        body.push_str("</div>");

        if !node.attachments.is_empty() {
            body.push_str("<div class=\"attachments\">");
            for att in &node.attachments {
                if embed_images
                    && att.mime_type.starts_with("image/")
                    && let Some(st) = store
                    && let Some(uri) =
                        read_attachment_data_uri(st, &att.relative_path, &att.mime_type)
                {
                    body.push_str(&format!(
                        "<figure><img src=\"{uri}\" alt=\"{}\" /><figcaption>{}</figcaption></figure>",
                        escape_html(&att.filename),
                        escape_html(&att.filename)
                    ));
                } else {
                    body.push_str(&format!(
                        "<span class=\"att-chip\">{}</span>",
                        escape_html(&att.filename)
                    ));
                }
            }
            body.push_str("</div>");
        }
        body.push_str("</section>\n");
    }

    if let Some(ann) = annotation
        && !ann.notes_md.trim().is_empty()
    {
        body.push_str("<section class=\"notes\"><h2>Заметки</h2>");
        body.push_str(&render_markdown_simple_html(ann.notes_md.trim()));
        body.push_str("</section>");
    }

    let tags_html = annotation
        .map(|a| {
            a.tags
                .iter()
                .map(|t| format!("<span class=\"tag\">#{}</span>", escape_html(t)))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default();

    let html = format!(
        r#"<!doctype html>
<html lang="ru">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>{title}</title>
<style>
:root {{ color-scheme: light dark; --bg: #f8fafc; --fg: #0f172a; --card: #ffffff; --user: #e8f0fe; --border: #e2e8f0; --muted: #64748b; }}
@media (prefers-color-scheme: dark) {{
  :root {{ --bg: #0f1117; --fg: #e2e8f0; --card: #181b23; --user: #1e293b; --border: #2a3140; --muted: #94a3b8; }}
}}
body {{ margin: 0; font-family: system-ui, -apple-system, sans-serif; background: var(--bg); color: var(--fg); line-height: 1.6; }}
main {{ max-width: 860px; margin: 0 auto; padding: 32px 20px 64px; }}
header {{ border-bottom: 1px solid var(--border); padding-bottom: 16px; margin-bottom: 24px; }}
header h1 {{ margin: 0 0 8px; font-size: 1.6rem; }}
.meta {{ font-size: 0.85rem; color: var(--muted); display: flex; flex-wrap: wrap; gap: 12px; }}
.tag {{ display: inline-block; padding: 2px 8px; border-radius: 999px; background: var(--user); font-size: 0.78rem; }}
.msg {{ background: var(--card); border: 1px solid var(--border); border-radius: 12px; padding: 14px 18px; margin-bottom: 16px; }}
.msg.user {{ background: var(--user); }}
.msg-head {{ display: flex; justify-content: space-between; font-size: 0.82rem; color: var(--muted); margin-bottom: 8px; font-weight: 600; }}
.msg-body p {{ margin: 0 0 8px; }}
pre {{ background: rgba(0,0,0,0.22); padding: 12px; border-radius: 8px; overflow-x: auto; }}
details.thinking {{ border: 1px dashed var(--border); border-radius: 8px; padding: 8px 12px; margin-bottom: 10px; font-size: 0.9rem; }}
details.thinking summary {{ cursor: pointer; font-weight: 600; color: var(--muted); }}
.attachments {{ display: flex; flex-wrap: wrap; gap: 10px; margin-top: 10px; }}
figure {{ margin: 0; }}
figure img {{ max-width: 100%; max-height: 460px; border-radius: 8px; border: 1px solid var(--border); }}
figcaption {{ font-size: 0.78rem; color: var(--muted); margin-top: 4px; }}
.att-chip {{ padding: 4px 10px; border-radius: 6px; border: 1px solid var(--border); font-size: 0.8rem; }}
.notes {{ margin-top: 28px; padding: 16px; border-radius: 12px; border: 1px solid var(--border); background: var(--card); }}
</style>
</head>
<body>
<main>
<header>
  <h1>{title}</h1>
  <div class="meta">
    <span>Провайдер: {provider}</span>
    <span>ID: {id}</span>
    <span>Обновлён: {updated}</span>
    {tags}
  </div>
</header>
{body}
</main>
</body>
</html>"#,
        title = escape_html(effective_title),
        provider = escape_html(chat.provider.as_str()),
        id = escape_html(&chat.id),
        updated = escape_html(&chat.updated_at.format("%Y-%m-%d %H:%M UTC").to_string()),
        tags = tags_html,
        body = body,
    );

    Ok(html)
}
