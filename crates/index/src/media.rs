use std::collections::HashSet;

use connectome_core::ArchiveStore;
use serde::{Deserialize, Serialize};

use crate::{IndexDb, IndexError};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MediaItem {
    pub chat_id: String,
    pub chat_title: String,
    pub chat_custom_title: Option<String>,
    pub provider: String,
    #[serde(default)]
    pub account_id: Option<String>,
    #[serde(default)]
    pub account_label: Option<String>,
    pub chat_updated_at: String,
    pub node_id: String,
    pub node_role: String,
    pub node_timestamp: Option<String>,
    pub attachment_id: String,
    pub sha256: String,
    pub filename: String,
    pub mime_type: String,
    pub size_bytes: u64,
    pub relative_path: String,
}

fn is_synthetic_image_name(filename: &str) -> bool {
    let lower = filename.to_ascii_lowercase();
    let Some(stem) = lower.strip_prefix("image_") else {
        return false;
    };
    let Some(digits) = stem.strip_suffix(".jpg") else {
        return false;
    };
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

fn is_valid_local_media(relative_path: &str, filename: &str, sha256: &str, size_bytes: u64) -> bool {
    if relative_path.is_empty() {
        return false;
    }
    let lower_path = relative_path.to_ascii_lowercase();
    let is_remote = lower_path.starts_with("http://") || lower_path.starts_with("https://");
    if is_remote {
        return false;
    }
    if is_synthetic_image_name(filename) && (size_bytes == 0 || sha256.is_empty()) {
        return false;
    }
    size_bytes > 0 || !sha256.is_empty()
}

fn normalize_display_filename(filename: &str, mime_type: &str, relative_path: &str) -> String {
    if !is_synthetic_image_name(filename) {
        return filename.to_string();
    }
    let ext = relative_path
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if !ext.is_empty() && !matches!(ext.as_str(), "jpg" | "jpeg" | "bin") && !mime_type.starts_with("image/") {
        let num = filename
            .strip_prefix("image_")
            .and_then(|s| s.strip_suffix(".jpg"))
            .unwrap_or("0");
        return format!("document_{num}.{ext}");
    }
    filename.to_string()
}

/// Collects all locally stored attachments across indexed chats, sorted newest-first.
pub fn list_media_items(db: &IndexDb, store: &ArchiveStore) -> Result<Vec<MediaItem>, IndexError> {
    let headers = db.list_chats_with_attachments()?;
    let mut items = Vec::new();

    for header in headers {
        let Some(doc) = store.read_chat(&header.chat_id)? else {
            continue;
        };

        let mut seen_sha = HashSet::new();
        for node in doc.nodes.values() {
            if node.attachments.is_empty() {
                continue;
            }
            let role = serde_json::to_value(&node.role)
                .ok()
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or_else(|| "unknown".to_string());

            for att in &node.attachments {
                if !is_valid_local_media(
                    &att.relative_path,
                    &att.filename,
                    &att.sha256,
                    att.size_bytes,
                ) {
                    continue;
                }
                if !att.sha256.is_empty() && !seen_sha.insert(att.sha256.clone()) {
                    continue;
                }
                items.push(MediaItem {
                    chat_id: header.chat_id.clone(),
                    chat_title: header.title.clone(),
                    chat_custom_title: header.custom_title.clone(),
                    provider: header.provider.clone(),
                    account_id: header.account_id.clone(),
                    account_label: header.account_label.clone(),
                    chat_updated_at: header.updated_at.clone(),
                    node_id: node.id.clone(),
                    node_role: role.clone(),
                    node_timestamp: node.timestamp.map(|ts| ts.to_rfc3339()),
                    attachment_id: att.id.clone(),
                    sha256: att.sha256.clone(),
                    filename: normalize_display_filename(
                        &att.filename,
                        &att.mime_type,
                        &att.relative_path,
                    ),
                    mime_type: att.mime_type.clone(),
                    size_bytes: att.size_bytes,
                    relative_path: att.relative_path.clone(),
                });
            }
        }
    }

    items.sort_by(|a, b| {
        let ts_a = a.node_timestamp.as_deref().unwrap_or(&a.chat_updated_at);
        let ts_b = b.node_timestamp.as_deref().unwrap_or(&b.chat_updated_at);
        ts_b
            .cmp(ts_a)
            .then_with(|| b.chat_updated_at.cmp(&a.chat_updated_at))
            .then_with(|| a.chat_id.cmp(&b.chat_id))
            .then_with(|| a.attachment_id.cmp(&b.attachment_id))
    });

    Ok(items)
}
