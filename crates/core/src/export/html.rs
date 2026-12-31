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

pub(crate) fn crc32(bytes: &[u8]) -> u32 {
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

fn is_safe_href(url: &str) -> bool {
    let trimmed = url.trim().to_ascii_lowercase();
    trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("mailto:")
        || trimmed.starts_with('#')
        || trimmed.starts_with('/')
}

fn render_inline_md(input: &str) -> String {
    let mut out = String::new();
    let bytes = input.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        // Inline code: `...`
        if bytes[i] == b'`'
            && let Some(end) = input[i + 1..].find('`')
        {
            let code = &input[i + 1..i + 1 + end];
            out.push_str("<code class=\"inline-code\">");
            out.push_str(&escape_html(code));
            out.push_str("</code>");
            i += 1 + end + 1;
            continue;
        }

        // Link: [label](url)
        if bytes[i] == b'['
            && let Some(close_bracket) = input[i + 1..].find(']')
        {
            let after_bracket = i + 1 + close_bracket + 1;
            if after_bracket < bytes.len()
                && bytes[after_bracket] == b'('
                && let Some(close_paren) = input[after_bracket + 1..].find(')')
            {
                let label = &input[i + 1..i + 1 + close_bracket];
                let url = &input[after_bracket + 1..after_bracket + 1 + close_paren];
                if is_safe_href(url) {
                    out.push_str(&format!(
                        "<a href=\"{}\" target=\"_blank\" rel=\"noopener noreferrer\">{}</a>",
                        escape_html(url.trim()),
                        render_inline_md(label)
                    ));
                    i = after_bracket + 1 + close_paren + 1;
                    continue;
                }
            }
        }

        // Bold: **...** or __...__
        if input[i..].starts_with("**")
            && let Some(end) = input[i + 2..].find("**")
            && end > 0
        {
            let inner = &input[i + 2..i + 2 + end];
            out.push_str("<strong>");
            out.push_str(&render_inline_md(inner));
            out.push_str("</strong>");
            i += 2 + end + 2;
            continue;
        }
        if input[i..].starts_with("__")
            && let Some(end) = input[i + 2..].find("__")
            && end > 0
        {
            let inner = &input[i + 2..i + 2 + end];
            out.push_str("<strong>");
            out.push_str(&render_inline_md(inner));
            out.push_str("</strong>");
            i += 2 + end + 2;
            continue;
        }

        // Strikethrough: ~~...~~
        if input[i..].starts_with("~~")
            && let Some(end) = input[i + 2..].find("~~")
            && end > 0
        {
            let inner = &input[i + 2..i + 2 + end];
            out.push_str("<del>");
            out.push_str(&render_inline_md(inner));
            out.push_str("</del>");
            i += 2 + end + 2;
            continue;
        }

        // Italic: *...*
        if bytes[i] == b'*'
            && !input[i..].starts_with("**")
            && let Some(end) = input[i + 1..].find('*')
            && end > 0
        {
            let inner = &input[i + 1..i + 1 + end];
            out.push_str("<em>");
            out.push_str(&render_inline_md(inner));
            out.push_str("</em>");
            i += 1 + end + 1;
            continue;
        }

        let ch = input[i..].chars().next().unwrap_or('\0');
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
        i += ch.len_utf8();
    }

    out
}

fn parse_ordered_item(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    let digits_len = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits_len == 0 {
        return None;
    }
    let rest = &trimmed[digits_len..];
    rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") "))
}

fn parse_unordered_item(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))
        .or_else(|| trimmed.strip_prefix("+ "))
}

fn is_hr(trimmed: &str) -> bool {
    trimmed.len() >= 3
        && (trimmed.bytes().all(|b| b == b'-' || b == b' ')
            && trimmed.bytes().filter(|&b| b == b'-').count() >= 3
            || trimmed.bytes().all(|b| b == b'*' || b == b' ')
                && trimmed.bytes().filter(|&b| b == b'*').count() >= 3
            || trimmed.bytes().all(|b| b == b'_' || b == b' ')
                && trimmed.bytes().filter(|&b| b == b'_').count() >= 3)
}

fn split_table_row(line: &str) -> Vec<&str> {
    let mut s = line.trim();
    if let Some(stripped) = s.strip_prefix('|') {
        s = stripped;
    }
    if let Some(stripped) = s.strip_suffix('|') {
        s = stripped;
    }
    s.split('|').map(str::trim).collect()
}

fn is_table_separator(line: &str) -> bool {
    let trimmed = line.trim();
    if !trimmed.contains('|') && !trimmed.contains('-') {
        return false;
    }
    let cells = split_table_row(trimmed);
    !cells.is_empty()
        && cells.iter().all(|c| {
            !c.is_empty()
                && c.bytes()
                    .all(|b| b == b'-' || b == b':' || b == b' ')
                && c.contains('-')
        })
}

fn render_markdown_html(md: &str) -> String {
    let lines: Vec<&str> = md.lines().collect();
    let mut out = String::new();
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();

        if trimmed.is_empty() {
            i += 1;
            continue;
        }

        // Fenced code block
        if let Some(rest) = trimmed.strip_prefix("```") {
            let lang = rest.trim();
            let mut code_buf = String::new();
            i += 1;
            while i < lines.len() && !lines[i].trim().starts_with("```") {
                code_buf.push_str(lines[i]);
                code_buf.push('\n');
                i += 1;
            }
            if i < lines.len() {
                i += 1;
            }
            let lang_label = if lang.is_empty() { "text" } else { lang };
            out.push_str(&format!(
                "<div class=\"code-wrapper\"><div class=\"code-header\"><span>{}</span></div><pre class=\"code-block\"><code class=\"language-{}\">{}</code></pre></div>\n",
                escape_html(lang_label),
                escape_html(lang),
                escape_html(code_buf.trim_end_matches('\n'))
            ));
            continue;
        }

        // Horizontal rule
        if is_hr(trimmed) {
            out.push_str("<hr/>\n");
            i += 1;
            continue;
        }

        // Headings
        if let Some(h) = trimmed.strip_prefix("#### ") {
            out.push_str(&format!("<h4>{}</h4>\n", render_inline_md(h)));
            i += 1;
            continue;
        }
        if let Some(h) = trimmed.strip_prefix("### ") {
            out.push_str(&format!("<h3>{}</h3>\n", render_inline_md(h)));
            i += 1;
            continue;
        }
        if let Some(h) = trimmed.strip_prefix("## ") {
            out.push_str(&format!("<h2>{}</h2>\n", render_inline_md(h)));
            i += 1;
            continue;
        }
        if let Some(h) = trimmed.strip_prefix("# ") {
            out.push_str(&format!("<h1>{}</h1>\n", render_inline_md(h)));
            i += 1;
            continue;
        }

        // Table
        if trimmed.contains('|')
            && i + 1 < lines.len()
            && is_table_separator(lines[i + 1])
        {
            let headers = split_table_row(trimmed);
            i += 2;
            out.push_str("<div class=\"gem-table-card\"><div class=\"gem-table-wrap\"><table><thead><tr>");
            for h in &headers {
                out.push_str(&format!("<th>{}</th>", render_inline_md(h)));
            }
            out.push_str("</tr></thead><tbody>");
            while i < lines.len() {
                let row_trimmed = lines[i].trim();
                if row_trimmed.is_empty() || !row_trimmed.contains('|') {
                    break;
                }
                let cells = split_table_row(row_trimmed);
                out.push_str("<tr>");
                for c in &cells {
                    out.push_str(&format!("<td>{}</td>", render_inline_md(c)));
                }
                out.push_str("</tr>");
                i += 1;
            }
            out.push_str("</tbody></table></div></div>\n");
            continue;
        }

        // Blockquote
        if trimmed.starts_with("> ") || trimmed == ">" {
            let mut q_lines = Vec::new();
            while i < lines.len() {
                let qt = lines[i].trim();
                if let Some(q) = qt.strip_prefix("> ") {
                    q_lines.push(render_inline_md(q));
                    i += 1;
                } else if qt == ">" {
                    q_lines.push(String::new());
                    i += 1;
                } else {
                    break;
                }
            }
            out.push_str(&format!("<blockquote>{}</blockquote>\n", q_lines.join("<br/>")));
            continue;
        }

        // Unordered list
        if parse_unordered_item(line).is_some() {
            out.push_str("<ul>\n");
            while i < lines.len()
                && let Some(item) = parse_unordered_item(lines[i])
            {
                out.push_str(&format!("<li>{}</li>\n", render_inline_md(item)));
                i += 1;
            }
            out.push_str("</ul>\n");
            continue;
        }

        // Ordered list
        if parse_ordered_item(line).is_some() {
            out.push_str("<ol>\n");
            while i < lines.len()
                && let Some(item) = parse_ordered_item(lines[i])
            {
                out.push_str(&format!("<li>{}</li>\n", render_inline_md(item)));
                i += 1;
            }
            out.push_str("</ol>\n");
            continue;
        }

        // Paragraph
        let mut p_lines = Vec::new();
        while i < lines.len() {
            let pt = lines[i].trim();
            if pt.is_empty()
                || pt.starts_with("```")
                || pt.starts_with("# ")
                || pt.starts_with("## ")
                || pt.starts_with("### ")
                || pt.starts_with("#### ")
                || pt.starts_with("> ")
                || is_hr(pt)
                || parse_unordered_item(lines[i]).is_some()
                || parse_ordered_item(lines[i]).is_some()
            {
                break;
            }
            p_lines.push(render_inline_md(pt));
            i += 1;
        }
        if !p_lines.is_empty() {
            out.push_str(&format!("<p>{}</p>\n", p_lines.join("<br/>")));
        }
    }

    out
}

const GEMINI_SPARKLE_SVG: &str = r##"<svg width="22" height="22" viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="M12 2C12.4 7.3 16.7 11.6 22 12C16.7 12.4 12.4 16.7 12 22C11.6 16.7 7.3 12.4 2 12C7.3 11.6 11.6 7.3 12 2Z" fill="url(#gemSparkGrad)"/><defs><linearGradient id="gemSparkGrad" x1="2" y1="2" x2="22" y2="22" gradientUnits="userSpaceOnUse"><stop stop-color="#4285f4"/><stop offset="0.5" stop-color="#9b72cb"/><stop offset="1" stop-color="#d96570"/></linearGradient></defs></svg>"##;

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
        let mut attachments_html = String::new();
        if !node.attachments.is_empty() {
            attachments_html.push_str("<div class=\"attachments-row\">");
            for att in &node.attachments {
                if embed_images
                    && att.mime_type.starts_with("image/")
                    && let Some(st) = store
                    && let Some(uri) =
                        read_attachment_data_uri(st, &att.relative_path, &att.mime_type)
                {
                    attachments_html.push_str(&format!(
                        "<figure class=\"attachment-thumb\"><img src=\"{uri}\" alt=\"{}\" /><figcaption>{}</figcaption></figure>",
                        escape_html(&att.filename),
                        escape_html(&att.filename)
                    ));
                } else {
                    attachments_html.push_str(&format!(
                        "<span class=\"attachment-chip\">{}</span>",
                        escape_html(&att.filename)
                    ));
                }
            }
            attachments_html.push_str("</div>");
        }

        if node.role == Role::User {
            body.push_str("<div class=\"gem-turn gem-turn-user\">");
            body.push_str("<div class=\"gem-user-bubble\"><div class=\"markdown-body\">");
            body.push_str(&render_markdown_html(node.content_md.trim_end()));
            body.push_str("</div>");
            body.push_str(&attachments_html);
            body.push_str("</div>");
            if let Some(ts) = node.timestamp {
                body.push_str(&format!(
                    "<span class=\"gem-msg-time\">{}</span>",
                    escape_html(&ts.format("%Y-%m-%d %H:%M").to_string())
                ));
            }
            body.push_str("</div>\n");
            continue;
        }

        body.push_str("<div class=\"gem-turn gem-turn-model\"><div class=\"gem-model-row\">");
        body.push_str(&format!(
            "<div class=\"gem-model-avatar\" title=\"{}\">{GEMINI_SPARKLE_SVG}</div>",
            escape_html(chat.provider.as_str())
        ));
        body.push_str("<div class=\"gem-model-body\">");

        if include_thinking
            && let Some(thinking) = &node.thinking
            && !thinking.trim().is_empty()
        {
            body.push_str("<details class=\"gem-thinking-wrap\"><summary class=\"gem-thinking-pill\">Показать рассуждения</summary><div class=\"gem-thinking-content markdown-body\">");
            body.push_str(&render_markdown_html(thinking.trim()));
            body.push_str("</div></details>");
        }

        body.push_str("<div class=\"markdown-body\">");
        body.push_str(&render_markdown_html(node.content_md.trim_end()));
        body.push_str("</div>");
        body.push_str(&attachments_html);

        if let Some(ts) = node.timestamp {
            body.push_str(&format!(
                "<div class=\"gem-model-actions\"><span class=\"gem-msg-time\">{}</span></div>",
                escape_html(&ts.format("%Y-%m-%d %H:%M").to_string())
            ));
        }
        body.push_str("</div></div></div>\n");
    }

    if let Some(ann) = annotation
        && !ann.notes_md.trim().is_empty()
    {
        body.push_str("<section class=\"notes\"><h2>Заметки</h2><div class=\"markdown-body\">");
        body.push_str(&render_markdown_html(ann.notes_md.trim()));
        body.push_str("</div></section>");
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
:root {{
  color-scheme: light dark;
  --surface: #ffffff;
  --surface-container-low: #f8fafd;
  --surface-container: #f0f4f9;
  --surface-container-high: #e9eef6;
  --on-surface: #1f1f1f;
  --on-surface-strong: #000000;
  --on-surface-variant: #444746;
  --on-surface-low: #747775;
  --primary: #0b57d0;
  --outline-variant: #e0e2e0;
  --outline: #747775;
}}
@media (prefers-color-scheme: dark) {{
  :root {{
    --surface: #131314;
    --surface-container-low: #1b1b1b;
    --surface-container: #1e1f20;
    --surface-container-high: #282a2c;
    --on-surface: #e3e3e3;
    --on-surface-strong: #ffffff;
    --on-surface-variant: #c4c7c5;
    --on-surface-low: #8e918f;
    --primary: #a8c7fa;
    --outline-variant: #444746;
    --outline: #8e918f;
  }}
}}
* {{ box-sizing: border-box; }}
body {{
  margin: 0;
  font-family: "Google Sans Text", "Google Sans", system-ui, -apple-system, "Segoe UI", Roboto, sans-serif;
  background: var(--surface);
  color: var(--on-surface);
  line-height: 1.6;
}}
main {{
  max-width: 764px;
  margin: 0 auto;
  padding: 28px 20px 64px;
}}
header {{
  border-bottom: 1px solid var(--outline-variant);
  padding-bottom: 16px;
  margin-bottom: 28px;
}}
header h1 {{
  margin: 0 0 8px;
  font-size: 1.5rem;
  font-weight: 500;
  color: var(--on-surface-strong);
}}
.meta {{
  font-size: 0.82rem;
  color: var(--on-surface-low);
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 10px;
}}
.tag {{
  display: inline-block;
  padding: 2px 10px;
  border-radius: 9999px;
  background: var(--surface-container-high);
  color: var(--on-surface-variant);
  font-size: 0.78rem;
}}
.gem-chat-column {{
  max-width: 724px;
  margin: 0 auto;
  display: flex;
  flex-direction: column;
  gap: 28px;
}}
.gem-turn-user {{
  display: flex;
  flex-direction: column;
  align-items: flex-end;
  gap: 6px;
}}
.gem-user-bubble {{
  max-width: 78%;
  background: var(--surface-container-high);
  color: var(--on-surface);
  border-radius: 20px 20px 4px 20px;
  padding: 12px 16px;
  font-size: 15.5px;
  line-height: 1.55;
}}
.gem-user-bubble .markdown-body {{
  font-size: 15.5px;
  line-height: 1.55;
}}
.gem-user-bubble .markdown-body > *:first-child {{ margin-top: 0; }}
.gem-user-bubble .markdown-body > *:last-child {{ margin-bottom: 0; }}
.gem-turn-model {{
  display: flex;
  flex-direction: column;
}}
.gem-model-row {{
  display: flex;
  align-items: flex-start;
  gap: 16px;
}}
.gem-model-avatar {{
  width: 28px;
  height: 28px;
  flex-shrink: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  margin-top: 2px;
}}
.gem-model-body {{
  flex: 1;
  min-width: 0;
}}
.gem-thinking-wrap {{
  margin-bottom: 12px;
}}
.gem-thinking-pill {{
  display: inline-flex;
  align-items: center;
  gap: 8px;
  padding: 6px 12px;
  border-radius: 9999px;
  border: 1px solid var(--outline-variant);
  background: var(--surface-container);
  color: var(--on-surface-variant);
  font-size: 12.5px;
  font-weight: 500;
  cursor: pointer;
  list-style: none;
}}
.gem-thinking-pill:hover {{
  background: var(--surface-container-high);
}}
.gem-thinking-content {{
  margin-top: 10px;
  padding: 4px 0 4px 16px;
  border-left: 2px solid var(--outline-variant);
  color: var(--on-surface-variant);
  font-size: 14px;
}}
.gem-model-actions {{
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: 10px;
}}
.gem-msg-time {{
  font-size: 11.5px;
  color: var(--on-surface-low);
}}
.markdown-body {{
  font-size: 16px;
  line-height: 1.65;
  overflow-wrap: anywhere;
  color: var(--on-surface);
}}
.markdown-body > *:first-child {{ margin-top: 0; }}
.markdown-body > *:last-child {{ margin-bottom: 0; }}
.markdown-body p {{ margin: 0 0 12px; }}
.markdown-body strong {{ color: var(--on-surface-strong); font-weight: 600; }}
.markdown-body h1, .markdown-body h2, .markdown-body h3, .markdown-body h4 {{
  margin: 22px 0 10px;
  font-weight: 500;
  line-height: 1.35;
  color: var(--on-surface-strong);
}}
.markdown-body h1 {{ font-size: 1.375rem; }}
.markdown-body h2 {{ font-size: 1.15rem; }}
.markdown-body h3 {{ font-size: 1.05rem; }}
.markdown-body ul {{ margin: 10px 0 16px; padding-left: 24px; list-style-type: circle; }}
.markdown-body ol {{ margin: 10px 0 16px; padding-left: 24px; }}
.markdown-body li {{ margin: 8px 0; line-height: 1.65; padding-left: 4px; }}
.markdown-body li::marker {{ color: var(--on-surface-variant); }}
.markdown-body a {{ color: var(--primary); text-decoration: none; }}
.markdown-body a:hover {{ text-decoration: underline; }}
.markdown-body hr {{ border: none; border-top: 1px solid var(--outline-variant); margin: 20px 0; }}
.markdown-body blockquote {{
  position: relative;
  margin: 14px 0;
  padding: 2px 0 2px 20px;
  color: var(--on-surface-variant);
}}
.markdown-body blockquote::before {{
  content: "";
  position: absolute;
  left: 4px;
  top: 4px;
  bottom: 4px;
  border-left: 2px dotted var(--outline);
}}
.gem-table-card {{ margin: 16px 0; }}
.gem-table-wrap {{
  overflow-x: auto;
  border-top: 1px solid var(--outline-variant);
  border-bottom: 1px solid var(--outline-variant);
}}
.markdown-body table {{ border-collapse: separate; border-spacing: 0; width: 100%; font-size: 14px; line-height: 1.5; }}
.markdown-body th, .markdown-body td {{
  padding: 12px 16px;
  text-align: left;
  border-bottom: 1px solid var(--outline-variant);
  vertical-align: top;
}}
.markdown-body th {{ font-weight: 500; color: var(--on-surface); background: var(--surface-container); }}
.markdown-body tbody tr:last-child td {{ border-bottom: none; }}
.code-wrapper {{
  margin: 14px 0;
  border-radius: 16px;
  overflow: hidden;
  background: var(--surface-container-low);
  border: 1px solid var(--outline-variant);
}}
.code-header {{
  display: flex;
  align-items: center;
  padding: 8px 16px;
  background: var(--surface-container);
  border-bottom: 1px solid var(--outline-variant);
  font-size: 12px;
  color: var(--on-surface-variant);
}}
.code-block {{
  margin: 0;
  padding: 14px 16px;
  overflow-x: auto;
  font-size: 13.5px;
  line-height: 1.55;
  font-family: "Google Sans Code", "JetBrains Mono", "Fira Code", ui-monospace, monospace;
}}
.inline-code {{
  display: inline-block;
  background: var(--surface-container-high);
  border: 1px solid rgba(142, 145, 143, 0.28);
  color: var(--on-surface);
  padding: 1px 9px;
  border-radius: 9999px;
  font-size: 0.875em;
  font-family: "Google Sans Code", "JetBrains Mono", ui-monospace, monospace;
}}
.attachments-row {{ display: flex; flex-wrap: wrap; gap: 10px; margin-top: 12px; }}
.attachment-thumb {{ margin: 0; }}
.attachment-thumb img {{ max-width: 100%; max-height: 460px; border-radius: 12px; border: 1px solid var(--outline-variant); }}
.attachment-thumb figcaption {{ font-size: 0.78rem; color: var(--on-surface-low); margin-top: 4px; }}
.attachment-chip {{
  display: inline-flex;
  align-items: center;
  padding: 4px 10px;
  border-radius: 9999px;
  border: 1px solid var(--outline-variant);
  background: var(--surface-container);
  font-size: 0.8rem;
  color: var(--on-surface-variant);
}}
.notes {{
  margin-top: 28px;
  padding: 16px 20px;
  border-radius: 16px;
  border: 1px solid var(--outline-variant);
  background: var(--surface-container);
}}
.notes h2 {{ margin: 0 0 10px; font-size: 1.05rem; }}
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
<div class="gem-chat-column">
{body}
</div>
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ChatDocument, MessageNode, Provider};
    use chrono::Utc;
    use std::collections::BTreeMap;

    #[test]
    fn renders_rich_markdown_in_html_export() {
        let now = Utc::now();
        let mut nodes = BTreeMap::new();
        nodes.insert(
            "u1".to_string(),
            MessageNode {
                id: "u1".to_string(),
                parent_id: None,
                children_ids: vec!["a1".to_string()],
                role: Role::User,
                timestamp: Some(now),
                content_md: "Привет! Проверь `code` и **жирный** текст.".to_string(),
                thinking: None,
                attachments: vec![],
                widgets: vec![],
                metadata: serde_json::Value::Null,
            },
        );
        nodes.insert(
            "a1".to_string(),
            MessageNode {
                id: "a1".to_string(),
                parent_id: Some("u1".to_string()),
                children_ids: vec![],
                role: Role::Assistant,
                timestamp: Some(now),
                content_md: "## Заголовок\n\n- Пункт 1\n- [Ссылка](https://example.com)\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n\n```rust\nfn main() {}\n```".to_string(),
                thinking: Some("Мысль **внутри**".to_string()),
                attachments: vec![],
                widgets: vec![],
                metadata: serde_json::Value::Null,
            },
        );

        let chat = ChatDocument {
            schema_version: 1,
            id: "chat-1".to_string(),
            external_id: "src-1".to_string(),
            provider: Provider::Gemini,
            title: "Test Chat".to_string(),
            model: None,
            created_at: now,
            updated_at: now,
            source_url: None,
            root_ids: vec!["u1".to_string()],
            active_leaf_id: Some("a1".to_string()),
            nodes,
            content_hash: "hash".to_string(),
            metadata: serde_json::Value::Null,
            unknown_blocks: vec![],
        };

        let html = export_chat_to_html(&chat, None, None, true, false).unwrap();
        assert!(html.contains("class=\"gem-user-bubble\""));
        assert!(html.contains("class=\"gem-model-row\""));
        assert!(html.contains("<code class=\"inline-code\">code</code>"));
        assert!(html.contains("<strong>жирный</strong>"));
        assert!(html.contains("<ul>"));
        assert!(html.contains("<a href=\"https://example.com\""));
        assert!(html.contains("<table><thead><tr><th>A</th><th>B</th></tr></thead>"));
        assert!(html.contains("class=\"code-wrapper\""));
        assert!(html.contains("Показать рассуждения"));
    }
}
