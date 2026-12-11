pub mod gemini_client;
pub mod myactivity_client;

use std::collections::{HashMap, HashSet};
use std::future::Future;

use sha2::{Digest, Sha256};

use crate::{ArchiveStore, AttachmentRef, ChatDocument, CoreError, write_atomic};

pub use gemini_client::{
    CHROME_USER_AGENT, GeminiSessionTokens, GeminiSyncClient, build_batchexecute_form_body,
    build_batchexecute_url, extract_wiz_global_data,
};
pub use myactivity_client::MyActivityClient;

/// Validate that a downloaded media payload is non-empty and not an HTML/protobuf/error page.
pub fn validate_media_response(url: &str, mime: &str, bytes: &[u8]) -> Result<(), CoreError> {
    if bytes.is_empty() {
        return Err(CoreError::Sync(format!(
            "Пустой ответ при скачивании медиа {url}"
        )));
    }
    let lower = mime.to_ascii_lowercase();
    if lower == "application/protobuf" || lower == "application/x-protobuf" {
        return Err(CoreError::Sync(format!(
            "Внутренний protobuf-объект пропущен: {url}"
        )));
    }
    if lower.starts_with("text/") || lower == "application/json" || lower == "application/xml" {
        return Err(CoreError::Sync(format!(
            "Некорректный тип медиа ({mime}) для {url}"
        )));
    }
    Ok(())
}

/// Persist downloaded attachment bytes into `assets/media/<sha>.<ext>` and return
/// `(sha256, mime_type, size_bytes, relative_path)`.
pub fn persist_attachment_bytes(
    store: &ArchiveStore,
    url_or_path: &str,
    bytes: &[u8],
    mime: String,
) -> Result<(String, String, u64, String), CoreError> {
    validate_media_response(url_or_path, &mime, bytes)?;
    let sha = hex::encode(Sha256::digest(bytes));
    let ext = mime
        .split('/')
        .nth(1)
        .and_then(|s| s.split('+').next())
        .filter(|s| !s.is_empty())
        .unwrap_or("bin");
    let rel = format!("assets/media/{sha}.{ext}");
    let dest = store.resolve_safe(&rel)?;
    if !dest.exists() {
        write_atomic(&dest, bytes)?;
    }
    Ok((sha, mime, bytes.len() as u64, rel))
}

/// Persist downloaded attachment bytes into `assets/media/<sha>.<ext>` and update `att`.
pub fn store_downloaded_attachment(
    store: &ArchiveStore,
    att: &mut AttachmentRef,
    bytes: &[u8],
    mime: String,
) -> Result<bool, CoreError> {
    let (sha, mime, size_bytes, rel) =
        persist_attachment_bytes(store, &att.relative_path, bytes, mime)?;
    att.sha256 = sha;
    att.mime_type = mime;
    att.size_bytes = size_bytes;
    att.relative_path = rel;
    Ok(true)
}

/// Downloads all remote (`http://` / `https://`) attachments in `doc` concurrently
/// (up to `max_concurrency` at a time, deduplicating identical URLs), stores them in
/// `<ARCHIVE_DIR>/assets/media/`, and cleans up failed synthetic placeholders.
pub async fn download_doc_attachments<F, Fut>(
    store: &ArchiveStore,
    doc: &mut ChatDocument,
    max_concurrency: usize,
    fetch: F,
) -> usize
where
    F: Fn(String) -> Fut,
    Fut: Future<Output = Result<(Vec<u8>, String), CoreError>> + Send + 'static,
{
    let mut unique_urls: Vec<String> = Vec::new();
    let mut seen_urls: HashSet<String> = HashSet::new();
    for node in doc.nodes.values() {
        for att in &node.attachments {
            if (att.relative_path.starts_with("http://")
                || att.relative_path.starts_with("https://"))
                && seen_urls.insert(att.relative_path.clone())
            {
                unique_urls.push(att.relative_path.clone());
            }
        }
    }

    let mut downloaded: HashMap<String, (String, String, u64, String)> = HashMap::new();
    if !unique_urls.is_empty() {
        let concurrency = max_concurrency.max(1);
        let mut iter = unique_urls.into_iter();
        let mut join_set = tokio::task::JoinSet::new();

        for _ in 0..concurrency {
            let Some(url) = iter.next() else { break };
            let store_c = store.clone();
            let fut = fetch(url.clone());
            join_set.spawn(async move {
                let (bytes, mime) = fut.await.ok()?;
                let persisted = persist_attachment_bytes(&store_c, &url, &bytes, mime).ok()?;
                Some((url, persisted))
            });
        }

        while let Some(res) = join_set.join_next().await {
            if let Ok(Some((url, persisted))) = res {
                downloaded.insert(url, persisted);
            }
            if let Some(url) = iter.next() {
                let store_c = store.clone();
                let fut = fetch(url.clone());
                join_set.spawn(async move {
                    let (bytes, mime) = fut.await.ok()?;
                    let persisted = persist_attachment_bytes(&store_c, &url, &bytes, mime).ok()?;
                    Some((url, persisted))
                });
            }
        }
    }

    let mut count = 0usize;
    for node in doc.nodes.values_mut() {
        for att in &mut node.attachments {
            if let Some((sha, mime, size_bytes, rel)) = downloaded.get(&att.relative_path) {
                att.sha256 = sha.clone();
                att.mime_type = mime.clone();
                att.size_bytes = *size_bytes;
                att.relative_path = rel.clone();
                count += 1;
            }
        }
        cleanup_node_attachments(&mut node.attachments);
    }
    count
}

/// Returns `true` for synthetic fallback filenames like `image_4.jpg` generated when Gemini
/// omits a real filename for a media URL.
pub fn is_synthetic_image_filename(filename: &str) -> bool {
    let Some(rest) = filename.strip_prefix("image_") else {
        return false;
    };
    let Some(digits) = rest.strip_suffix(".jpg") else {
        return false;
    };
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

/// Drop failed synthetic `image_*.jpg` placeholders and deduplicate attachments by `sha256`.
pub fn cleanup_node_attachments(attachments: &mut Vec<AttachmentRef>) {
    let mut seen_sha = HashSet::new();
    attachments.retain(|att| {
        if att.sha256.is_empty() && att.size_bytes == 0 && is_synthetic_image_filename(&att.filename)
        {
            return false;
        }
        if !att.sha256.is_empty() && !seen_sha.insert(att.sha256.clone()) {
            return false;
        }
        true
    });
}

/// Rewrite Google `lh*.googleusercontent.com` / `*.ggpht.com` FIFE image URLs to request
/// full original resolution (`=s0`) instead of resized previews (`=w...`, `=h...`, `=s72-p`, etc.).
pub fn normalize_full_size_media_url(url: &str) -> String {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return url.to_string();
    };
    let Some(host) = parsed.host_str() else {
        return url.to_string();
    };
    let is_fife_host = (host.starts_with("lh") && host.ends_with(".googleusercontent.com"))
        || host.ends_with(".ggpht.com");
    if !is_fife_host {
        return url.to_string();
    }

    let (base, query) = match url.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (url, None),
    };

    let last_slash = base.rfind('/').unwrap_or(0);
    let prefix = &base[..=last_slash];
    let last_seg = &base[last_slash + 1..];
    if last_seg.is_empty() {
        return url.to_string();
    }

    let normalized_seg = if let Some((id_part, params)) = last_seg.split_once('=') {
        if looks_like_fife_params(params) {
            format!("{id_part}=s0")
        } else {
            format!("{last_seg}=s0")
        }
    } else {
        format!("{last_seg}=s0")
    };

    match query {
        Some(q) => format!("{prefix}{normalized_seg}?{q}"),
        None => format!("{prefix}{normalized_seg}"),
    }
}

fn looks_like_fife_params(params: &str) -> bool {
    !params.is_empty()
        && params.split('-').all(|tok| {
            let mut chars = tok.chars();
            match chars.next() {
                Some('s' | 'w' | 'h' | 'c' | 'p' | 'k' | 'n' | 'r' | 'f' | 'd' | 'l' | 'b' | 'g' | 'o' | 'v' | 'm') => true,
                _ => false,
            }
        })
}

#[cfg(test)]
mod tests {
    use super::normalize_full_size_media_url;

    #[test]
    fn rewrites_fife_urls_to_s0_and_leaves_non_fife_unchanged() {
        assert_eq!(
            normalize_full_size_media_url("https://lh3.googleusercontent.com/gg/ABC123=w512-h512"),
            "https://lh3.googleusercontent.com/gg/ABC123=s0"
        );
        assert_eq!(
            normalize_full_size_media_url("https://lh3.googleusercontent.com/gg/ABC123=s1024-rj"),
            "https://lh3.googleusercontent.com/gg/ABC123=s0"
        );
        assert_eq!(
            normalize_full_size_media_url("https://lh3.googleusercontent.com/gg/ABC123"),
            "https://lh3.googleusercontent.com/gg/ABC123=s0"
        );
        assert_eq!(
            normalize_full_size_media_url("https://lh3.googleusercontent.com/gg/ABC123=s0"),
            "https://lh3.googleusercontent.com/gg/ABC123=s0"
        );
        assert_eq!(
            normalize_full_size_media_url("https://lh3.googleusercontent.com/gg/ABC123=w400?authuser=0"),
            "https://lh3.googleusercontent.com/gg/ABC123=s0?authuser=0"
        );
        assert_eq!(
            normalize_full_size_media_url("https://contribution.usercontent.google.com/download?c=1&filename=a.png"),
            "https://contribution.usercontent.google.com/download?c=1&filename=a.png"
        );
    }

    #[test]
    fn validates_media_response_and_cleans_synthetic_or_duplicate_attachments() {
        use super::{
            AttachmentRef, cleanup_node_attachments, is_synthetic_image_filename,
            validate_media_response,
        };

        assert!(validate_media_response("https://example.com/a.png", "image/png", b"png").is_ok());
        assert!(validate_media_response("https://example.com/a.png", "image/png", b"").is_err());
        assert!(validate_media_response("https://example.com/a", "text/html", b"<html>").is_err());
        assert!(
            validate_media_response("https://example.com/a", "application/protobuf", b"pb").is_err()
        );

        assert!(is_synthetic_image_filename("image_4.jpg"));
        assert!(!is_synthetic_image_filename("watermarked_img_4.jpg"));
        assert!(!is_synthetic_image_filename("image_abc.jpg"));

        let mut attachments = vec![
            AttachmentRef {
                id: "a1".into(),
                sha256: "deadbeef".into(),
                filename: "watermarked_img_1.png".into(),
                mime_type: "image/png".into(),
                size_bytes: 123,
                relative_path: "assets/media/deadbeef.png".into(),
            },
            AttachmentRef {
                id: "a2".into(),
                sha256: "deadbeef".into(),
                filename: "watermarked_img_1.png".into(),
                mime_type: "image/png".into(),
                size_bytes: 123,
                relative_path: "assets/media/deadbeef.png".into(),
            },
            AttachmentRef {
                id: "a3".into(),
                sha256: String::new(),
                filename: "image_4.jpg".into(),
                mime_type: "image/jpeg".into(),
                size_bytes: 0,
                relative_path: "https://lh3.googleusercontent.com/gg/failed".into(),
            },
        ];
        cleanup_node_attachments(&mut attachments);
        assert_eq!(attachments.len(), 1);
        assert_eq!(attachments[0].id, "a1");
    }

    #[tokio::test]
    async fn downloads_doc_attachments_concurrently_and_deduplicates_urls() {
        use std::collections::BTreeMap;
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use chrono::Utc;
        use crate::{
            ArchiveStore, AttachmentRef, ChatDocument, CoreError, MessageNode, Provider, Role,
        };

        let tmp = std::env::temp_dir().join(format!(
            "connectome_dl_test_{}_{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let store = ArchiveStore::new(&tmp);
        store.ensure_layout().unwrap();

        let mut nodes = BTreeMap::new();
        nodes.insert(
            "n1".into(),
            MessageNode {
                id: "n1".into(),
                parent_id: None,
                children_ids: Vec::new(),
                role: Role::Assistant,
                content_md: "hi".into(),
                thinking: None,
                timestamp: None,
                attachments: vec![
                    AttachmentRef {
                        id: "a1".into(),
                        sha256: String::new(),
                        filename: "pic1.png".into(),
                        mime_type: "image/png".into(),
                        size_bytes: 0,
                        relative_path: "https://example.com/1.png".into(),
                    },
                    AttachmentRef {
                        id: "a2".into(),
                        sha256: String::new(),
                        filename: "pic1_dup.png".into(),
                        mime_type: "image/png".into(),
                        size_bytes: 0,
                        relative_path: "https://example.com/1.png".into(),
                    },
                    AttachmentRef {
                        id: "a3".into(),
                        sha256: String::new(),
                        filename: "image_1.jpg".into(),
                        mime_type: "image/jpeg".into(),
                        size_bytes: 0,
                        relative_path: "https://example.com/fail.jpg".into(),
                    },
                ],
                widgets: Vec::new(),
                metadata: serde_json::Value::Null,
            },
        );

        let mut doc = ChatDocument {
            schema_version: crate::CURRENT_CHAT_SCHEMA,
            id: "gemini_test".into(),
            external_id: "test".into(),
            provider: Provider::Gemini,
            title: "Test".into(),
            model: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            source_url: None,
            root_ids: vec!["n1".into()],
            active_leaf_id: Some("n1".into()),
            content_hash: String::new(),
            nodes,
            unknown_blocks: Vec::new(),
            metadata: serde_json::Value::Null,
        };

        let calls = Arc::new(AtomicUsize::new(0));
        let count = super::download_doc_attachments(&store, &mut doc, 4, |url| {
            let calls = calls.clone();
            async move {
                calls.fetch_add(1, Ordering::SeqCst);
                if url.ends_with("1.png") {
                    Ok((b"pngbytes".to_vec(), "image/png".to_string()))
                } else {
                    Err(CoreError::Sync("404".into()))
                }
            }
        })
        .await;

        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(count, 2);
        let atts = &doc.nodes["n1"].attachments;
        assert_eq!(atts.len(), 1);
        assert!(atts[0].relative_path.starts_with("assets/media/"));
        assert!(!atts[0].sha256.is_empty());

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
