pub mod accounts;
pub mod antigravity_client;
pub mod auto_sync;
pub mod chatgpt_client;
pub mod cloud;
pub mod deepseek_client;
pub mod gemini_client;
pub mod grok_client;
pub mod myactivity_client;
pub mod perplexity_client;
pub mod provider_accounts;
pub mod providers;
mod session_identity;

use std::collections::{HashMap, HashSet};
use std::future::Future;

use sha2::{Digest, Sha256};

use crate::{ArchiveStore, AttachmentRef, ChatDocument, CoreError, write_atomic};

pub use accounts::{
    GeminiSessionFile, GoogleAccountRecord, GoogleAccountSummary, GoogleAccountsStore,
    account_profile_dir, chat_matches_local_with_cached_media, collect_sync_accounts,
    is_default_account_label, load_gemini_session_file, load_google_accounts,
    load_myactivity_session_file, next_new_account_id_and_label, save_gemini_session_file,
    save_google_accounts, save_myactivity_session_file, set_account_myactivity_cookies,
    summarize_google_accounts, update_account_label_if_default, upsert_google_account_cookies,
};
pub use antigravity_client::{
    AntigravitySyncReport, antigravity_device_account_id, current_device_name,
    default_antigravity_dir, sanitize_device_id, sync_antigravity_archive,
};
pub use auto_sync::{
    AutoSyncConfig, AutoSyncStatus, DEFAULT_EARLY_STOP_THRESHOLD, DeltaEarlyStop,
    is_auto_pause_error, is_sync_history_complete, load_auto_sync_config, save_auto_sync_config,
    set_sync_history_complete,
};
pub use chatgpt_client::{
    ChatGptSessionFile, ChatGptSessionInfo, ChatGptSyncClient, load_chatgpt_session_file,
    remove_chatgpt_session_file, save_chatgpt_session_file, update_chatgpt_session_identity,
};
pub use deepseek_client::{
    DeepSeekChatSummary, DeepSeekSessionFile, DeepSeekSyncClient, DeepSeekUserInfo,
    load_deepseek_session_file, parse_deepseek_user_token, remove_deepseek_session_file, save_deepseek_session_file,
    update_deepseek_session_identity,
};
pub use grok_client::{
    GrokConversationSummary, GrokSessionFile, GrokSessionInfo, GrokSyncClient,
    load_grok_session_file, remove_grok_session_file, save_grok_session_file,
    update_grok_session_identity,
};
pub use perplexity_client::{
    PerplexitySessionFile, PerplexitySessionInfo, PerplexitySyncClient, PerplexityThreadSummary,
    load_perplexity_session_file, remove_perplexity_session_file, save_perplexity_session_file,
    update_perplexity_session_identity,
};
pub use gemini_client::{
    CHROME_USER_AGENT, GeminiChatListing, GeminiSessionTokens, GeminiSyncClient, build_batchexecute_form_body,
    build_batchexecute_url, detect_google_account_email, extract_account_email_from_html,
    extract_wiz_global_data, is_plausible_email, parse_list_accounts_email,
};
pub use myactivity_client::MyActivityClient;
pub use provider_accounts::{
    ProviderAccountRecord, ProviderAccountSummary, ProviderAccountsStore,
    collect_provider_sync_accounts, is_supported_multi_account_provider, list_provider_accounts,
    load_provider_accounts, next_provider_account_id_and_label, remove_provider_account,
    rename_provider_account, save_provider_accounts, set_active_provider_account,
    summarize_provider_accounts, update_provider_account_identity, upsert_provider_account,
};
pub use providers::{
    AccountHealthStatus, ProviderDescriptor, ProviderSyncSource, ProvidersSnapshot,
    ServiceAccountSummary, all_provider_descriptors, build_providers_snapshot,
    check_all_accounts_health, collect_all_service_accounts,
};

/// Validate that a downloaded media/document payload is non-empty and not an HTML/protobuf/error page.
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
    if lower == "text/html" || lower == "application/xhtml+xml" {
        return Err(CoreError::Sync(format!(
            "Некорректный тип медиа ({mime}) для {url}"
        )));
    }
    let prefix = std::str::from_utf8(&bytes[..bytes.len().min(256)])
        .unwrap_or("")
        .trim_start()
        .to_ascii_lowercase();
    if prefix.starts_with("<!doctype html") || prefix.starts_with("<html") {
        return Err(CoreError::Sync(format!(
            "Получена HTML-страница вместо файла для {url}"
        )));
    }
    if (lower.contains("xml") || prefix.starts_with("<?xml")) && prefix.contains("<error>") {
        return Err(CoreError::Sync(format!(
            "Получен XML-ответ с ошибкой вместо файла для {url}"
        )));
    }
    Ok(())
}

fn extension_for_mime(mime: &str, url_or_path: &str) -> String {
    let lower = mime.split(';').next().unwrap_or(mime).trim().to_ascii_lowercase();
    let mapped = match lower.as_str() {
        "application/pdf" => Some("pdf"),
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => Some("docx"),
        "application/msword" => Some("doc"),
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => Some("xlsx"),
        "application/vnd.ms-excel" => Some("xls"),
        "application/vnd.openxmlformats-officedocument.presentationml.presentation" => Some("pptx"),
        "application/vnd.ms-powerpoint" => Some("ppt"),
        "application/vnd.oasis.opendocument.text" => Some("odt"),
        "application/vnd.oasis.opendocument.spreadsheet" => Some("ods"),
        "application/vnd.oasis.opendocument.presentation" => Some("odp"),
        "text/plain" => Some("txt"),
        "text/markdown" => Some("md"),
        "text/csv" => Some("csv"),
        "text/tab-separated-values" => Some("tsv"),
        "application/json" => Some("json"),
        "application/xml" | "text/xml" => Some("xml"),
        "application/rtf" | "text/rtf" => Some("rtf"),
        "application/epub+zip" => Some("epub"),
        "application/zip" => Some("zip"),
        "application/gzip" => Some("gz"),
        "application/x-tar" => Some("tar"),
        "image/svg+xml" => Some("svg"),
        "image/jpeg" => Some("jpeg"),
        "image/png" => Some("png"),
        "image/webp" => Some("webp"),
        "image/gif" => Some("gif"),
        "audio/mpeg" | "audio/mp3" => Some("mp3"),
        "audio/mp4" | "audio/x-m4a" | "audio/m4a" => Some("m4a"),
        "audio/aac" => Some("aac"),
        "audio/ogg" => Some("ogg"),
        "audio/flac" => Some("flac"),
        "audio/webm" => Some("webm"),
        "audio/wav" | "audio/x-wav" => Some("wav"),
        "video/mp4" => Some("mp4"),
        "video/webm" => Some("webm"),
        _ => None,
    };
    if let Some(ext) = mapped {
        return ext.to_string();
    }

    if lower != "application/octet-stream"
        && let Some(sub) = lower.split('/').nth(1).and_then(|s| s.split('+').next())
        && !sub.is_empty()
        && sub.len() <= 10
        && sub.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return sub.to_string();
    }

    // Try extracting extension from ?filename= or path
    if let Some(name) = extract_query_filename(url_or_path)
        && let Some((_, ext)) = name.rsplit_once('.')
        && !ext.is_empty()
        && ext.len() <= 10
        && ext.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return ext.to_ascii_lowercase();
    }

    "bin".to_string()
}

fn extract_query_filename(url: &str) -> Option<String> {
    let (_, query) = url.split_once('?')?;
    for part in query.split('&') {
        if let Some(raw) = part.strip_prefix("filename=") {
            let trimmed = raw.trim();
            if !trimmed.is_empty() && trimmed.len() <= 160 {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn is_extensionless_placeholder(filename: &str) -> bool {
    if filename.contains('.') {
        return false;
    }
    ["attachment_", "media_", "featured_", "bmedia_", "bimg_", "bfeat_", "bitem_"]
        .iter()
        .any(|prefix| {
            filename
                .strip_prefix(prefix)
                .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
        })
}

fn reconcile_downloaded_filename(
    att: &mut AttachmentRef,
    original_url: &str,
    rel_path: &str,
    mime: &str,
) {
    let is_synthetic = is_synthetic_image_filename(&att.filename);
    let is_ext_placeholder = is_extensionless_placeholder(&att.filename);
    if !is_synthetic && !is_ext_placeholder {
        return;
    }
    if let Some(qname) = extract_query_filename(original_url) {
        att.filename = qname;
        return;
    }
    let ext = rel_path
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if is_ext_placeholder {
        if !ext.is_empty() && ext != "bin" {
            att.filename = format!("{}.{ext}", att.filename);
        }
        return;
    }
    if !ext.is_empty() && !matches!(ext.as_str(), "jpg" | "jpeg" | "bin") {
        let prefix = if mime.starts_with("image/") {
            "image"
        } else {
            "document"
        };
        let suffix_num = att
            .filename
            .split('_')
            .nth(1)
            .and_then(|s| s.split('.').next())
            .unwrap_or("0");
        att.filename = format!("{prefix}_{suffix_num}.{ext}");
    }
}

fn infer_mime_from_bytes_and_name(bytes: &[u8], url_or_path: &str) -> Option<&'static str> {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("image/jpeg");
    }
    if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some("image/png");
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if bytes.starts_with(b"%PDF-") {
        return Some("application/pdf");
    }
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        return Some("video/mp4");
    }
    if bytes.starts_with(b"ID3") || (bytes.len() >= 2 && bytes[0] == 0xFF && (bytes[1] & 0xE0) == 0xE0) {
        return Some("audio/mpeg");
    }

    let path_only = url_or_path.split('?').next().unwrap_or(url_or_path);
    let ext = path_only.rsplit('.').next()?.trim().to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" => Some("image/jpeg"),
        "png" => Some("image/png"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        "svg" => Some("image/svg+xml"),
        "pdf" => Some("application/pdf"),
        "mp4" => Some("video/mp4"),
        "webm" => Some("video/webm"),
        "mp3" => Some("audio/mpeg"),
        "wav" => Some("audio/wav"),
        "txt" => Some("text/plain"),
        "md" => Some("text/markdown"),
        "csv" => Some("text/csv"),
        "json" => Some("application/json"),
        _ => None,
    }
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
    let lower = mime.split(';').next().unwrap_or(&mime).trim().to_ascii_lowercase();
    let effective_mime = if lower.is_empty()
        || lower == "application/octet-stream"
        || lower == "binary/octet-stream"
    {
        infer_mime_from_bytes_and_name(bytes, url_or_path)
            .map(str::to_string)
            .unwrap_or(mime)
    } else {
        mime
    };
    let sha = hex::encode(Sha256::digest(bytes));
    let ext = extension_for_mime(&effective_mime, url_or_path);
    let rel = format!("assets/media/{sha}.{ext}");
    let dest = store.resolve_safe(&rel)?;
    if !dest.exists() {
        write_atomic(&dest, bytes)?;
    }
    Ok((sha, effective_mime, bytes.len() as u64, rel))
}

/// Persist downloaded attachment bytes into `assets/media/<sha>.<ext>` and update `att`.
pub fn store_downloaded_attachment(
    store: &ArchiveStore,
    att: &mut AttachmentRef,
    bytes: &[u8],
    mime: String,
) -> Result<bool, CoreError> {
    let original_url = att.relative_path.clone();
    let (sha, mime, size_bytes, rel) =
        persist_attachment_bytes(store, &original_url, bytes, mime)?;
    reconcile_downloaded_filename(att, &original_url, &rel, &mime);
    att.sha256 = sha;
    att.mime_type = mime;
    att.size_bytes = size_bytes;
    att.relative_path = rel;
    Ok(true)
}

/// Persist any `_pending_widgets` HTML payloads stashed in `node.metadata` into
/// `<ARCHIVE_DIR>/widgets/<sha256>.html` and clean up `_pending_widgets` from metadata.
pub fn persist_pending_widgets(store: &ArchiveStore, doc: &mut ChatDocument) -> usize {
    let mut written = 0usize;
    for node in doc.nodes.values_mut() {
        let Some(meta_obj) = node.metadata.as_object_mut() else {
            continue;
        };
        let Some(pending_val) = meta_obj.remove("_pending_widgets") else {
            continue;
        };
        if let Some(pending_map) = pending_val.as_object() {
            for (sha, html_val) in pending_map {
                if let Some(html) = html_val.as_str() {
                    let rel = format!("widgets/{sha}.html");
                    if let Ok(dest) = store.resolve_safe(&rel) {
                        if !dest.exists() && write_atomic(&dest, html.as_bytes()).is_ok() {
                            written += 1;
                        } else if dest.exists() {
                            written += 1;
                        }
                    }
                }
            }
        }
        if meta_obj.is_empty() {
            node.metadata = serde_json::Value::Null;
        }
    }
    written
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
    persist_pending_widgets(store, doc);
    let mut unique_urls: Vec<(String, String)> = Vec::new();
    let mut seen_urls: HashSet<String> = HashSet::new();
    for node in doc.nodes.values() {
        for att in &node.attachments {
            if (att.relative_path.starts_with("http://")
                || att.relative_path.starts_with("https://"))
                && seen_urls.insert(att.relative_path.clone())
            {
                let lower_mime = att.mime_type.to_ascii_lowercase();
                let lower_name = att.filename.to_ascii_lowercase();
                let looks_video = lower_mime.starts_with("video/")
                    || lower_name.ends_with(".mp4")
                    || lower_name.ends_with(".webm");
                // Request a video stream param for Google FIFE URLs instead of letting
                // `normalize_full_size_media_url` rewrite them to `=s0` (which returns a JPEG poster).
                let fetch_url = if looks_video {
                    fife_video_url_with_param(&att.relative_path, "dv")
                        .unwrap_or_else(|| att.relative_path.clone())
                } else {
                    att.relative_path.clone()
                };
                unique_urls.push((att.relative_path.clone(), fetch_url));
            }
        }
    }

    let mut downloaded: HashMap<String, (String, String, u64, String)> = HashMap::new();
    if !unique_urls.is_empty() {
        let concurrency = max_concurrency.max(1);
        let mut iter = unique_urls.into_iter();
        let mut join_set = tokio::task::JoinSet::new();

        for _ in 0..concurrency {
            let Some((orig_url, fetch_url)) = iter.next() else { break };
            let store_c = store.clone();
            let fut = fetch(fetch_url);
            join_set.spawn(async move {
                let (bytes, mime) = fut.await.ok()?;
                let persisted = persist_attachment_bytes(&store_c, &orig_url, &bytes, mime).ok()?;
                Some((orig_url, persisted))
            });
        }

        while let Some(res) = join_set.join_next().await {
            if let Ok(Some((url, persisted))) = res {
                downloaded.insert(url, persisted);
            }
            if let Some((orig_url, fetch_url)) = iter.next() {
                let store_c = store.clone();
                let fut = fetch(fetch_url);
                join_set.spawn(async move {
                    let (bytes, mime) = fut.await.ok()?;
                    let persisted = persist_attachment_bytes(&store_c, &orig_url, &bytes, mime).ok()?;
                    Some((orig_url, persisted))
                });
            }
        }
    }

    let mut count = 0usize;
    for node in doc.nodes.values_mut() {
        let mut had_video_fallback = false;
        let mut had_video_success = false;
        for att in &mut node.attachments {
            let original_url = att.relative_path.clone();
            let lower_mime_before = att.mime_type.to_ascii_lowercase();
            let lower_name_before = att.filename.to_ascii_lowercase();
            let expected_video = lower_mime_before.starts_with("video/")
                || lower_name_before.ends_with(".mp4")
                || lower_name_before.ends_with(".webm");
            if let Some((sha, mime, size_bytes, rel)) = downloaded.get(&original_url) {
                if expected_video {
                    if mime.to_ascii_lowercase().starts_with("video/") {
                        had_video_success = true;
                    } else {
                        had_video_fallback = true;
                    }
                }
                reconcile_downloaded_filename(att, &original_url, rel, mime);
                att.sha256 = sha.clone();
                att.mime_type = mime.clone();
                att.size_bytes = *size_bytes;
                att.relative_path = rel.clone();
                count += 1;
            }
        }
        if had_video_success || had_video_fallback {
            if node.metadata.is_null() {
                node.metadata = serde_json::Value::Object(serde_json::Map::new());
            }
            if let Some(obj) = node.metadata.as_object_mut() {
                if had_video_fallback && !had_video_success {
                    obj.insert("video_fetch_attempted".to_string(), serde_json::Value::Bool(true));
                } else {
                    obj.remove("video_fetch_attempted");
                }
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

/// Looks up a previously persisted local attachment by `att_id` inside `existing` and returns
/// it only if its file still exists on disk inside `store`.
pub fn find_cached_local_attachment(
    store: &ArchiveStore,
    existing: Option<&ChatDocument>,
    node_id: &str,
    att_id: &str,
) -> Option<AttachmentRef> {
    let ex = existing?;
    let node = ex.nodes.get(node_id)?;
    node.attachments.iter().find(|a| {
        a.id == att_id
            && !a.sha256.is_empty()
            && !a.relative_path.starts_with("http://")
            && !a.relative_path.starts_with("https://")
            && !a.relative_path.is_empty()
            && store.resolve_safe(&a.relative_path).is_ok_and(|p| p.exists())
    }).cloned()
}

fn record_unavailable_attachment(node: &mut crate::MessageNode, att: &AttachmentRef, reason: &str) {
    if node.metadata.is_null() {
        node.metadata = serde_json::Value::Object(serde_json::Map::new());
    }
    if let Some(obj) = node.metadata.as_object_mut() {
        let arr = obj
            .entry("unavailable_attachments".to_string())
            .or_insert_with(|| serde_json::Value::Array(Vec::new()));
        if let Some(list) = arr.as_array_mut()
            && !list
                .iter()
                .any(|x| x.get("id").and_then(|v| v.as_str()) == Some(att.id.as_str()))
        {
            list.push(serde_json::json!({
                "id": att.id,
                "filename": att.filename,
                "mime_type": att.mime_type,
                "reason": reason,
            }));
        }
    }
}

fn is_synthetic_deepseek_file_id(att_id: &str, node_id: &str) -> bool {
    att_id
        .strip_prefix(node_id)
        .and_then(|rest| rest.strip_prefix("_file_"))
        .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
}

/// Downloads DeepSeek `FILE` attachments in `doc`, reusing already-saved local files from
/// `existing` and moving expired/deleted/failed files into `node.metadata["unavailable_attachments"]`.
pub async fn download_deepseek_doc_attachments(
    store: &ArchiveStore,
    client: &DeepSeekSyncClient,
    doc: &mut ChatDocument,
    existing: Option<&ChatDocument>,
) -> usize {
    let mut downloaded = 0usize;
    let node_ids: Vec<String> = doc.nodes.keys().cloned().collect();
    let chat_id = doc.id.clone();
    let chat_session_id = doc.external_id.clone();

    for nid in node_ids {
        let Some(pending) = doc.nodes.get(&nid).map(|n| n.attachments.clone()) else {
            continue;
        };
        if pending.is_empty() {
            continue;
        }
        let mut resolved = Vec::new();
        let mut unavailable = Vec::new();

        for mut att in pending {
            if !att.sha256.is_empty()
                && !att.relative_path.is_empty()
                && !att.relative_path.starts_with("http://")
                && !att.relative_path.starts_with("https://")
                && store.resolve_safe(&att.relative_path).is_ok_and(|p| p.exists())
            {
                resolved.push(att);
                continue;
            }
            if let Some(cached) = find_cached_local_attachment(store, existing, &nid, &att.id) {
                resolved.push(cached);
                continue;
            }

            let direct_url = (att.relative_path.starts_with("http://")
                || att.relative_path.starts_with("https://"))
            .then(|| att.relative_path.clone());
            let is_synthetic_id = is_synthetic_deepseek_file_id(&att.id, &nid);

            let fetch_res = if let Some(ref url) = direct_url {
                match client.download_direct_url(url).await {
                    Ok(Some(pair)) => Ok(Some(pair)),
                    Ok(None) if !is_synthetic_id => {
                        client.download_file(&att.id, &chat_session_id).await
                    }
                    Err(e) if !is_synthetic_id => {
                        tracing::debug!(
                            chat_id = %chat_id,
                            node_id = %nid,
                            att_id = %att.id,
                            error = %e,
                            "DeepSeek direct file URL failed, retrying via file API"
                        );
                        client.download_file(&att.id, &chat_session_id).await
                    }
                    other => other,
                }
            } else if is_synthetic_id {
                Err(CoreError::Sync(
                    "У вложения DeepSeek отсутствует идентификатор файла (id)".to_string(),
                ))
            } else {
                client.download_file(&att.id, &chat_session_id).await
            };

            match fetch_res {
                Ok(Some((bytes, mime))) => {
                    let name_hint = att.filename.clone();
                    match persist_attachment_bytes(store, &name_hint, &bytes, mime) {
                        Ok((sha, resolved_mime, size_bytes, rel_path)) => {
                            reconcile_downloaded_filename(
                                &mut att,
                                direct_url.as_deref().unwrap_or(&name_hint),
                                &rel_path,
                                &resolved_mime,
                            );
                            att.sha256 = sha;
                            att.mime_type = resolved_mime;
                            att.size_bytes = size_bytes;
                            att.relative_path = rel_path;
                            resolved.push(att);
                            downloaded += 1;
                        }
                        Err(e) => {
                            let reason = e.to_string();
                            tracing::warn!(
                                chat_id = %chat_id,
                                node_id = %nid,
                                att_id = %att.id,
                                filename = %att.filename,
                                error = %reason,
                                "Failed to persist DeepSeek attachment"
                            );
                            unavailable.push((att, reason));
                        }
                    }
                }
                Ok(None) => {
                    let reason = "Файл удалён или срок хранения на сервере DeepSeek истёк".to_string();
                    tracing::warn!(
                        chat_id = %chat_id,
                        node_id = %nid,
                        att_id = %att.id,
                        filename = %att.filename,
                        "DeepSeek attachment unavailable: {reason}"
                    );
                    unavailable.push((att, reason));
                }
                Err(e) => {
                    let reason = e.to_string();
                    tracing::warn!(
                        chat_id = %chat_id,
                        node_id = %nid,
                        att_id = %att.id,
                        filename = %att.filename,
                        error = %reason,
                        "Failed to download DeepSeek attachment"
                    );
                    unavailable.push((att, reason));
                }
            }
        }

        if let Some(node) = doc.nodes.get_mut(&nid) {
            node.attachments = resolved;
            for (att, reason) in unavailable {
                record_unavailable_attachment(node, &att, &reason);
            }
        }
    }
    downloaded
}

/// Downloads Perplexity attachments (user S3 uploads + answer `media_items`/`featured_images`)
/// in `doc`, reusing already-saved local files from `existing`, deduplicating identical URLs, and
/// moving expired/failed attachments into `node.metadata["unavailable_attachments"]`.
pub async fn download_perplexity_doc_attachments(
    store: &ArchiveStore,
    client: &PerplexitySyncClient,
    doc: &mut ChatDocument,
    existing: Option<&ChatDocument>,
) -> usize {
    let mut downloaded = 0usize;
    let node_ids: Vec<String> = doc.nodes.keys().cloned().collect();
    let chat_id = doc.id.clone();
    let mut url_cache: HashMap<String, (String, String, u64, String)> = HashMap::new();

    for nid in node_ids {
        let Some(pending) = doc.nodes.get(&nid).map(|n| n.attachments.clone()) else {
            continue;
        };
        if pending.is_empty() {
            continue;
        }
        let mut resolved = Vec::new();
        let mut unavailable = Vec::new();

        for mut att in pending {
            if !att.sha256.is_empty()
                && !att.relative_path.starts_with("http://")
                && !att.relative_path.starts_with("https://")
                && store.resolve_safe(&att.relative_path).is_ok_and(|p| p.exists())
            {
                resolved.push(att);
                continue;
            }
            if let Some(cached) = find_cached_local_attachment(store, existing, &nid, &att.id) {
                resolved.push(cached);
                continue;
            }
            if att.relative_path.starts_with("http://")
                || att.relative_path.starts_with("https://")
            {
                let url = att.relative_path.clone();
                if let Some((sha, resolved_mime, size_bytes, rel_path)) = url_cache.get(&url) {
                    reconcile_downloaded_filename(&mut att, &url, rel_path, resolved_mime);
                    att.sha256 = sha.clone();
                    att.mime_type = resolved_mime.clone();
                    att.size_bytes = *size_bytes;
                    att.relative_path = rel_path.clone();
                    resolved.push(att);
                    continue;
                }
                match client.download_attachment(&url).await {
                    Ok((bytes, mime)) => {
                        match persist_attachment_bytes(store, &url, &bytes, mime) {
                            Ok((sha, resolved_mime, size_bytes, rel_path)) => {
                                url_cache.insert(
                                    url.clone(),
                                    (sha.clone(), resolved_mime.clone(), size_bytes, rel_path.clone()),
                                );
                                reconcile_downloaded_filename(&mut att, &url, &rel_path, &resolved_mime);
                                att.sha256 = sha;
                                att.mime_type = resolved_mime;
                                att.size_bytes = size_bytes;
                                att.relative_path = rel_path;
                                resolved.push(att);
                                downloaded += 1;
                            }
                            Err(e) => {
                                let reason = e.to_string();
                                tracing::warn!(
                                    chat_id = %chat_id,
                                    node_id = %nid,
                                    att_id = %att.id,
                                    filename = %att.filename,
                                    error = %reason,
                                    "Failed to persist Perplexity attachment"
                                );
                                unavailable.push((att, reason));
                            }
                        }
                    }
                    Err(e) => {
                        let reason = e.to_string();
                        tracing::warn!(
                            chat_id = %chat_id,
                            node_id = %nid,
                            att_id = %att.id,
                            filename = %att.filename,
                            error = %reason,
                            "Failed to download Perplexity attachment"
                        );
                        unavailable.push((att, reason));
                    }
                }
            } else {
                let reason = "Недоступный URL вложения".to_string();
                tracing::warn!(
                    chat_id = %chat_id,
                    node_id = %nid,
                    att_id = %att.id,
                    filename = %att.filename,
                    "Perplexity attachment skipped: {reason}"
                );
                unavailable.push((att, reason));
            }
        }

        if let Some(node) = doc.nodes.get_mut(&nid) {
            node.attachments = resolved;
            for (att, reason) in unavailable {
                record_unavailable_attachment(node, &att, &reason);
            }
        }
    }
    downloaded
}

/// Drops failed synthetic `image_*.jpg` placeholders and deduplicates attachments by `sha256`.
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
        if is_google_media_itag_params(params) {
            return url.to_string();
        }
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

/// Re-fetches a single Gemini generated video attachment for an already-archived chat.
/// Tries the saved `download_url` across video stream params (`=dv`, `=m37`, `=m22`, `=m18`,
/// `=mm,22`, `=mm,18`); if expired or poster-only, refreshes the chat via `hNvQHb` and retries.
pub async fn refetch_gemini_video_for_chat(
    store: &ArchiveStore,
    local_cache_dir: &std::path::Path,
    chat_id: &str,
    node_id: &str,
    attachment_id: Option<&str>,
) -> Result<ChatDocument, CoreError> {
    let mut doc = store
        .read_chat(chat_id)?
        .ok_or_else(|| CoreError::Sync("Чат не найден в архиве".to_string()))?;
    if doc.provider != crate::Provider::Gemini {
        return Err(CoreError::Sync("Повторная загрузка видео поддерживается только для Gemini".to_string()));
    }

    let mut accounts = collect_sync_accounts(local_cache_dir);
    if accounts.is_empty() {
        return Err(CoreError::Sync("Не выполнена авторизация в Gemini".to_string()));
    }
    if let Some(acc_id) = doc.metadata.get("account_id").and_then(|v| v.as_str()) {
        accounts.sort_by_key(|a| if a.id == acc_id { 0 } else { 1 });
    }

    let saved_download_url: Option<String> = doc.nodes.get(node_id).and_then(|node| {
        let vids = node.metadata.get("generated_videos")?.as_array()?;
        let found = if let Some(aid) = attachment_id {
            vids.iter().find(|v| v.get("attachment_id").and_then(|x| x.as_str()) == Some(aid))
        } else {
            vids.first()
        };
        found
            .and_then(|v| v.get("download_url"))
            .and_then(|u| u.as_str())
            .filter(|s| s.starts_with("http://") || s.starts_with("https://"))
            .map(ToString::to_string)
    });

    let external_id = doc.external_id.clone();
    let title = doc.title.clone();
    let mut video_result: Option<(Vec<u8>, String, String)> = None;
    let mut last_err: Option<String> = None;

    for account in &accounts {
        let client = match GeminiSyncClient::new(&account.cookie_header) {
            Ok(c) => c,
            Err(e) => {
                last_err = Some(e.to_string());
                continue;
            }
        };

        // 1. Fast path: try the stored download URL with video stream parameters.
        if let Some(ref raw_url) = saved_download_url {
            let fetch_url = fife_video_url_with_param(raw_url, "dv")
                .unwrap_or_else(|| raw_url.clone());
            match client.download_attachment(&fetch_url).await {
                Ok((bytes, mime)) if is_video_bytes_or_mime(&mime, &bytes) => {
                    video_result = Some((bytes, mime, raw_url.clone()));
                    break;
                }
                Ok((_, mime)) => {
                    last_err = Some(format!("Gemini вернул {mime} вместо видео"));
                }
                Err(e) => {
                    last_err = Some(e.to_string());
                }
            }
        }

        // 2. Fallback: fetch fresh hNvQHb URLs (signed URLs expire after some time).
        let tokens = match client.fetch_session_tokens().await {
            Ok(t) => t,
            Err(e) => {
                last_err = Some(e.to_string());
                continue;
            }
        };
        let index_map = crate::GeminiIndexMap::default();
        let fresh_doc = match client
            .fetch_chat(&tokens, &external_id, Some(&title), &index_map)
            .await
        {
            Ok(d) => d,
            Err(e) => {
                last_err = Some(e.to_string());
                continue;
            }
        };
        let fresh_url = fresh_doc.nodes.get(node_id).and_then(|node| {
            let vids = node.metadata.get("generated_videos").and_then(|x| x.as_array());
            let from_meta = vids.and_then(|list| {
                let item = if let Some(aid) = attachment_id {
                    list.iter().find(|v| v.get("attachment_id").and_then(|x| x.as_str()) == Some(aid))
                } else {
                    list.first()
                };
                item.and_then(|v| v.get("download_url")).and_then(|x| x.as_str())
            });
            let from_att = node.attachments.iter().find(|a| {
                if let Some(aid) = attachment_id
                    && a.id == aid
                {
                    return true;
                }
                let lm = a.mime_type.to_ascii_lowercase();
                let ln = a.filename.to_ascii_lowercase();
                lm.starts_with("video/") || ln.ends_with(".mp4") || ln.ends_with(".webm")
            }).map(|a| a.relative_path.as_str());
            from_meta
                .or(from_att)
                .filter(|s| s.starts_with("http://") || s.starts_with("https://"))
                .map(ToString::to_string)
        });
        if let Some(raw_url) = fresh_url {
            let fetch_url = fife_video_url_with_param(&raw_url, "dv")
                .unwrap_or_else(|| raw_url.clone());
            match client.download_attachment(&fetch_url).await {
                Ok((bytes, mime)) if is_video_bytes_or_mime(&mime, &bytes) => {
                    video_result = Some((bytes, mime, raw_url));
                    break;
                }
                Ok((_, mime)) => {
                    last_err = Some(format!("Gemini вернул {mime} вместо видео (возможно, Google отдаёт только постер по этому URL)"));
                }
                Err(e) => {
                    last_err = Some(e.to_string());
                }
            }
        }
    }

    let Some((bytes, mime, used_url)) = video_result else {
        let reason = last_err.unwrap_or_else(|| "Google не вернул видеопоток".to_string());
        return Err(CoreError::Sync(reason));
    };

    let (sha, resolved_mime, size_bytes, rel_path) =
        persist_attachment_bytes(store, &used_url, &bytes, mime)?;

    let node = doc
        .nodes
        .get_mut(node_id)
        .ok_or_else(|| CoreError::Sync("Сообщение не найдено в чате".to_string()))?;

    let target_att = if let Some(aid) = attachment_id {
        node.attachments.iter_mut().find(|a| a.id == aid)
    } else {
        node.attachments.iter_mut().find(|a| {
            let ln = a.filename.to_ascii_lowercase();
            ln.ends_with(".mp4") || ln.ends_with(".webm")
        })
    };

    if let Some(att) = target_att {
        reconcile_downloaded_filename(att, &used_url, &rel_path, &resolved_mime);
        att.sha256 = sha;
        att.mime_type = resolved_mime;
        att.size_bytes = size_bytes;
        att.relative_path = rel_path;
    } else {
        let new_id = attachment_id
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("vid_{}", node.attachments.len()));
        node.attachments.push(AttachmentRef {
            id: new_id,
            sha256: sha,
            filename: "video.mp4".to_string(),
            mime_type: resolved_mime,
            size_bytes,
            relative_path: rel_path,
        });
    }

    if let Some(obj) = node.metadata.as_object_mut() {
        obj.remove("video_fetch_attempted");
    }
    doc.refresh_content_hash()?;
    store.write_chat(&doc)?;
    Ok(doc)
}

fn is_fife_media_host(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    (host.starts_with("lh") && host.ends_with(".googleusercontent.com"))
        || host.ends_with(".ggpht.com")
}

/// Rewrites a Google FIFE media URL (`lh*.googleusercontent.com` / `*.ggpht.com`) to request
/// a specific video parameter (e.g. `dv`, `m37`, `m22`, `m18`) while keeping query params intact.
pub fn fife_video_url_with_param(url: &str, param: &str) -> Option<String> {
    if !is_fife_media_host(url) {
        return None;
    }
    let (base, query) = match url.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (url, None),
    };
    let last_slash = base.rfind('/').unwrap_or(0);
    let prefix = &base[..=last_slash];
    let last_seg = &base[last_slash + 1..];
    if last_seg.is_empty() {
        return None;
    }
    let id_part = match last_seg.split_once('=') {
        Some((id, params)) if looks_like_fife_params(params) || is_google_media_itag_params(params) => id,
        _ => last_seg,
    };
    Some(match query {
        Some(q) => format!("{prefix}{id_part}={param}?{q}"),
        None => format!("{prefix}{id_part}={param}"),
    })
}

/// Returns ordered Google FIFE video download candidates when `url` explicitly asks for video.
pub fn fife_video_candidate_urls(url: &str) -> Vec<String> {
    if !is_fife_media_host(url) {
        return Vec::new();
    }
    let (base, _) = url.split_once('?').unwrap_or((url, ""));
    let last_seg = base.rsplit('/').next().unwrap_or("");
    let Some((_, params)) = last_seg.split_once('=') else {
        return Vec::new();
    };
    let is_video_param = params.split('-').any(|tok| {
        matches!(tok, "dv" | "mm" | "m18" | "m22" | "m37") || tok.starts_with("mm,")
    });
    if !is_video_param {
        return Vec::new();
    }
    let mut out = vec![url.to_string()];
    for p in ["dv", "m37", "m22", "m18", "mm,22", "mm,18"] {
        if let Some(cand) = fife_video_url_with_param(url, p)
            && !out.contains(&cand)
        {
            out.push(cand);
        }
    }
    out
}

/// Returns `true` when the MIME header or magic bytes represent a real video container (MP4/WebM).
pub fn is_video_bytes_or_mime(mime: &str, bytes: &[u8]) -> bool {
    let lower = mime.split(';').next().unwrap_or(mime).trim().to_ascii_lowercase();
    if lower.starts_with("video/") {
        return true;
    }
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        return true;
    }
    bytes.len() >= 4 && bytes[0..4] == [0x1A, 0x45, 0xDF, 0xA3]
}

fn is_google_media_itag_params(params: &str) -> bool {
    params.split('-').any(|tok| {
        matches!(tok, "dv" | "mm")
            || tok.starts_with("mm,")
            || tok
                .strip_prefix('m')
                .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
    })
}

fn looks_like_fife_params(params: &str) -> bool {
    !params.is_empty()
        && params.split('-').all(|tok| {
            let mut chars = tok.chars();
            matches!(
                chars.next(),
                Some(
                    's' | 'w'
                        | 'h'
                        | 'c'
                        | 'p'
                        | 'k'
                        | 'n'
                        | 'r'
                        | 'f'
                        | 'd'
                        | 'l'
                        | 'b'
                        | 'g'
                        | 'o'
                        | 'v'
                        | 'm'
                )
            )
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
        assert_eq!(
            normalize_full_size_media_url("https://lh3.googleusercontent.com/gg/AUDIO123=m140"),
            "https://lh3.googleusercontent.com/gg/AUDIO123=m140"
        );
        assert_eq!(
            normalize_full_size_media_url("https://lh3.googleusercontent.com/gg/VID123=dv"),
            "https://lh3.googleusercontent.com/gg/VID123=dv"
        );
        assert_eq!(
            normalize_full_size_media_url("https://lh3.googleusercontent.com/gg/VID123=m22"),
            "https://lh3.googleusercontent.com/gg/VID123=m22"
        );
        let cands = super::fife_video_candidate_urls("https://lh3.googleusercontent.com/gg/VID123=dv?authuser=0");
        assert_eq!(cands[0], "https://lh3.googleusercontent.com/gg/VID123=dv?authuser=0");
        assert!(cands.iter().any(|u| u.ends_with("=m22?authuser=0")));
        assert!(cands.iter().any(|u| u.ends_with("=m18?authuser=0")));
        assert!(super::fife_video_candidate_urls("https://lh3.googleusercontent.com/gg/IMG123=s0").is_empty());
        assert!(super::is_video_bytes_or_mime("application/octet-stream", b"\x00\x00\x00\x18ftypmp42\x00\x00"));
        assert!(!super::is_video_bytes_or_mime("image/jpeg", b"\xFF\xD8\xFF\xE0\x00\x10JFIF"));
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
        assert!(
            validate_media_response(
                "https://s3.amazonaws.com/bucket/missing.docx",
                "application/xml",
                b"<?xml version=\"1.0\"?><Error><Code>NoSuchKey</Code></Error>"
            )
            .is_err()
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

    #[tokio::test]
    async fn persists_documents_with_clean_extensions_and_reconciles_synthetic_filenames() {
        use std::collections::BTreeMap;
        use chrono::Utc;
        use crate::{
            ArchiveStore, AttachmentRef, ChatDocument, MessageNode, Provider, Role,
        };

        assert!(super::validate_media_response("https://example.com/a.txt", "text/plain", b"hello").is_ok());
        assert!(super::validate_media_response("https://example.com/a.csv", "text/csv", b"a,b\n1,2").is_ok());
        assert!(super::validate_media_response("https://example.com/login", "text/plain", b"<!DOCTYPE html><html></html>").is_err());

        let tmp = std::env::temp_dir().join(format!(
            "connectome_doc_dl_test_{}_{}",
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
                role: Role::User,
                content_md: "doc".into(),
                thinking: None,
                timestamp: None,
                attachments: vec![
                    AttachmentRef {
                        id: "uatt_0_0".into(),
                        sha256: String::new(),
                        filename: "image_0.jpg".into(),
                        mime_type: "image/jpeg".into(),
                        size_bytes: 0,
                        relative_path: "https://contribution.usercontent.google.com/download?c=pdf1".into(),
                    },
                    AttachmentRef {
                        id: "uatt_0_1".into(),
                        sha256: String::new(),
                        filename: "image_1.jpg".into(),
                        mime_type: "image/jpeg".into(),
                        size_bytes: 0,
                        relative_path: "https://contribution.usercontent.google.com/download?c=doc1&filename=report.docx".into(),
                    },
                ],
                widgets: Vec::new(),
                metadata: serde_json::Value::Null,
            },
        );

        let mut doc = ChatDocument {
            schema_version: crate::CURRENT_CHAT_SCHEMA,
            id: "gemini_doc_test".into(),
            external_id: "doc_test".into(),
            provider: Provider::Gemini,
            title: "Doc Test".into(),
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

        let count = super::download_doc_attachments(&store, &mut doc, 2, |url| async move {
            if url.contains("c=pdf1") {
                Ok((b"%PDF-1.4".to_vec(), "application/pdf".to_string()))
            } else {
                Ok((
                    b"PK\x03\x04".to_vec(),
                    "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
                        .to_string(),
                ))
            }
        })
        .await;

        assert_eq!(count, 2);
        let atts = &doc.nodes["n1"].attachments;
        assert_eq!(atts.len(), 2);
        assert_eq!(atts[0].filename, "document_0.pdf");
        assert!(atts[0].relative_path.ends_with(".pdf"));
        assert_eq!(atts[1].filename, "report.docx");
        assert!(atts[1].relative_path.ends_with(".docx"));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn reconciles_media_placeholders_and_detects_synthetic_deepseek_ids() {
        use super::{
            AttachmentRef, is_synthetic_deepseek_file_id, reconcile_downloaded_filename,
        };

        let mut att = AttachmentRef {
            id: "px_media_0".into(),
            sha256: String::new(),
            filename: "media_0".into(),
            mime_type: "image/jpeg".into(),
            size_bytes: 0,
            relative_path: "https://images.example.com/photo".into(),
        };
        reconcile_downloaded_filename(
            &mut att,
            "https://images.example.com/photo",
            "assets/media/abc.webp",
            "image/webp",
        );
        assert_eq!(att.filename, "media_0.webp");

        let mut feat = AttachmentRef {
            id: "px_featured_1".into(),
            sha256: String::new(),
            filename: "featured_1".into(),
            mime_type: "image/jpeg".into(),
            size_bytes: 0,
            relative_path: "https://images.example.com/hero".into(),
        };
        reconcile_downloaded_filename(
            &mut feat,
            "https://images.example.com/hero",
            "assets/media/def.png",
            "image/png",
        );
        assert_eq!(feat.filename, "featured_1.png");

        assert!(is_synthetic_deepseek_file_id("ds_1_file_0", "ds_1"));
        assert!(is_synthetic_deepseek_file_id("m2_file_12", "m2"));
        assert!(!is_synthetic_deepseek_file_id("file-abc-123", "ds_1"));
        assert!(!is_synthetic_deepseek_file_id("98765", "ds_1"));
    }
}
