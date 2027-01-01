use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::parsers::zip_reader::ZipArchive;
use crate::sync::{
    chat_matches_local_with_cached_media, find_cached_local_attachment,
    store_downloaded_attachment,
};
use crate::{
    ArchiveStore, AttachmentRef, ChatGptAssetRef, CoreError, parse_chatgpt_conversations_export,
};

const MAX_JSON_ENTRY_BYTES: u64 = 512 * 1024 * 1024;
const MAX_MEDIA_ENTRY_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChatGptZipImportReport {
    pub imported: usize,
    pub skipped: usize,
    pub media_imported: usize,
    pub conversations_found: usize,
}

fn is_macos_junk(name: &str) -> bool {
    name.starts_with("__MACOSX/") || name.contains("/__MACOSX/")
}

fn basename(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

fn is_conversations_json(name: &str) -> bool {
    if is_macos_junk(name) {
        return false;
    }
    let lower = basename(name).to_ascii_lowercase();
    if lower == "conversations.json" {
        return true;
    }
    if let Some(rest) = lower
        .strip_prefix("conversations-")
        .and_then(|s| s.strip_suffix(".json"))
    {
        return !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit());
    }
    false
}

fn is_metadata_export_file(name: &str) -> bool {
    let lower = basename(name).to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "user.json"
            | "shared_conversations.json"
            | "message_feedback.json"
            | "model_comparisons.json"
            | "group_chats.json"
            | "shopping.json"
            | "user_settings.json"
            | "export_manifest.json"
            | "ads.json"
            | "conversation_asset_file_names.json"
            | "library_files.json"
            | "sectioned_conversations.json"
            | "third_party_notices.txt"
            | "chat.html"
            | "index.html"
    ) || is_conversations_json(name)
}

fn load_asset_file_names<R: std::io::Read + std::io::Seek>(
    zip: &mut ZipArchive<R>,
) -> HashMap<String, String> {
    let map_idx = zip.entries().iter().position(|e| {
        !e.is_dir
            && !is_macos_junk(&e.name)
            && basename(&e.name).eq_ignore_ascii_case("conversation_asset_file_names.json")
    });
    let Some(idx) = map_idx else {
        return HashMap::new();
    };
    let Ok(bytes) = zip.read_entry(idx, MAX_JSON_ENTRY_BYTES) else {
        return HashMap::new();
    };
    let Ok(Value::Object(obj)) = serde_json::from_slice::<Value>(&bytes) else {
        return HashMap::new();
    };
    let mut out = HashMap::with_capacity(obj.len());
    for (k, v) in obj {
        if let Some(name) = v.as_str().map(str::trim).filter(|s| !s.is_empty()) {
            let clean = basename(&name.replace('\\', "/")).to_string();
            if !clean.is_empty() {
                out.insert(basename(&k).to_ascii_lowercase(), clean);
            }
        }
    }
    out
}

fn resolve_display_filename(candidate: &str, rel_path: &str) -> String {
    let detected_ext = rel_path
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .filter(|ext| !ext.is_empty() && ext != "dat" && ext != "bin");
    let Some(ext) = detected_ext else {
        return candidate.to_string();
    };
    let normalized_ext = if ext == "jpeg" { "jpg" } else { ext.as_str() };
    match candidate.rsplit_once('.') {
        Some((stem, cur_ext)) if !stem.is_empty() => {
            if cur_ext.eq_ignore_ascii_case("dat") || cur_ext.eq_ignore_ascii_case("bin") {
                format!("{stem}.{normalized_ext}")
            } else {
                candidate.to_string()
            }
        }
        _ => format!("{candidate}.{normalized_ext}"),
    }
}

fn extract_leading_file_id_token(base_lower: &str) -> Option<String> {
    let prefix_len = if base_lower.starts_with("file-") || base_lower.starts_with("file_") {
        5
    } else {
        return None;
    };
    let rest = &base_lower[prefix_len..];
    let id_len = rest
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric())
        .count();
    if id_len == 0 {
        return None;
    }
    Some(base_lower[..prefix_len + id_len].to_string())
}

struct AssetIndex {
    by_token: HashMap<String, Vec<usize>>,
    by_basename: HashMap<String, Vec<usize>>,
}

impl AssetIndex {
    fn build<R: std::io::Read + std::io::Seek>(zip: &ZipArchive<R>) -> Self {
        let mut by_token: HashMap<String, Vec<usize>> = HashMap::new();
        let mut by_basename: HashMap<String, Vec<usize>> = HashMap::new();

        for (idx, entry) in zip.entries().iter().enumerate() {
            if entry.is_dir || is_macos_junk(&entry.name) || is_metadata_export_file(&entry.name) {
                continue;
            }
            let base_lower = basename(&entry.name).to_ascii_lowercase();
            if base_lower.is_empty() {
                continue;
            }
            by_basename.entry(base_lower.clone()).or_default().push(idx);

            let stem_lower = base_lower
                .rsplit_once('.')
                .map(|(s, _)| s)
                .unwrap_or(&base_lower);
            if !stem_lower.is_empty() {
                by_token.entry(stem_lower.to_string()).or_default().push(idx);
            }
            if let Some(tok) = extract_leading_file_id_token(&base_lower)
                && tok != stem_lower
            {
                by_token.entry(tok).or_default().push(idx);
            }
        }

        Self {
            by_token,
            by_basename,
        }
    }

    fn find_entry<R: std::io::Read + std::io::Seek>(
        &self,
        zip: &ZipArchive<R>,
        asset_ref: &ChatGptAssetRef,
    ) -> Option<usize> {
        let id_lower = asset_ref.file_id.trim().to_ascii_lowercase();
        let candidates = self.by_token.get(&id_lower).or_else(|| {
            asset_ref
                .filename
                .as_deref()
                .map(|f| basename(f).to_ascii_lowercase())
                .and_then(|f| self.by_basename.get(&f))
        });

        let list = candidates?;
        // Prefer exact match or larger (non-thumbnail) file when multiple entries share an ID.
        list.iter()
            .copied()
            .max_by_key(|&idx| {
                let entry = &zip.entries()[idx];
                let base_lower = basename(&entry.name).to_ascii_lowercase();
                let is_thumb = base_lower.contains("thumb") || base_lower.contains("preview");
                (!is_thumb, entry.uncompressed_size)
            })
    }
}

/// Imports an official ChatGPT export `.zip` archive (supporting `conversations.json`,
/// chunked `conversations-NNN.json`, and embedded media assets referenced by `file_id`).
pub fn import_chatgpt_zip_file(
    zip_path: &Path,
    store: &ArchiveStore,
) -> Result<ChatGptZipImportReport, CoreError> {
    let file = File::open(zip_path)?;
    let reader = BufReader::new(file);
    let mut zip = ZipArchive::open(reader)?;

    let mut conv_entries: Vec<(usize, String)> = zip
        .entries()
        .iter()
        .enumerate()
        .filter(|(_, e)| !e.is_dir && is_conversations_json(&e.name))
        .map(|(i, e)| (i, e.name.clone()))
        .collect();

    if conv_entries.is_empty() {
        return Err(CoreError::Sync(
            "В ZIP-архиве не найден conversations.json (или conversations-000.json)".to_string(),
        ));
    }

    conv_entries.sort_by(|a, b| {
        let ba = basename(&a.1).to_ascii_lowercase();
        let bb = basename(&b.1).to_ascii_lowercase();
        let order = |s: &str| if s == "conversations.json" { 0 } else { 1 };
        order(&ba)
            .cmp(&order(&bb))
            .then_with(|| ba.cmp(&bb))
            .then_with(|| a.1.cmp(&b.1))
    });

    let asset_index = AssetIndex::build(&zip);
    let asset_file_names = load_asset_file_names(&mut zip);
    let mut persisted_cache: HashMap<usize, (String, String, u64, String)> = HashMap::new();
    let mut report = ChatGptZipImportReport::default();

    for (entry_idx, entry_name) in conv_entries {
        let json_bytes = zip.read_entry(entry_idx, MAX_JSON_ENTRY_BYTES)?;
        let raw: Value = serde_json::from_slice(&json_bytes).map_err(|e| {
            CoreError::Sync(format!("Некорректный JSON в {entry_name}: {e}"))
        })?;
        let parsed_list = parse_chatgpt_conversations_export(&raw)?;
        report.conversations_found += parsed_list.len();

        for mut parsed in parsed_list {
            let existing = store.read_chat(&parsed.document.id).ok().flatten();

            if !parsed.asset_refs.is_empty() {
                for asset_ref in &parsed.asset_refs {
                    if let Some(cached) = find_cached_local_attachment(
                        store,
                        existing.as_ref(),
                        &asset_ref.node_id,
                        &asset_ref.file_id,
                    ) && let Some(node) = parsed.document.nodes.get_mut(&asset_ref.node_id)
                    {
                        node.attachments.push(cached);
                        continue;
                    }

                    let Some(media_idx) = asset_index.find_entry(&zip, asset_ref) else {
                        continue;
                    };

                    let media_name = zip.entries()[media_idx].name.clone();
                    let raw_name = asset_ref
                        .filename
                        .as_deref()
                        .or_else(|| {
                            asset_file_names
                                .get(&basename(&media_name).to_ascii_lowercase())
                                .map(String::as_str)
                        })
                        .unwrap_or_else(|| basename(&media_name));

                    let persisted = if let Some(cached) = persisted_cache.get(&media_idx) {
                        Some(cached.clone())
                    } else {
                        match zip.read_entry(media_idx, MAX_MEDIA_ENTRY_BYTES) {
                            Ok(bytes) => {
                                let mime_hint = asset_ref.mime_type.clone().unwrap_or_default();
                                let mut temp_att = AttachmentRef {
                                    id: asset_ref.file_id.clone(),
                                    sha256: String::new(),
                                    filename: raw_name.to_string(),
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
                                            "Skipping invalid ChatGPT ZIP attachment"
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
                                    "Failed to read ChatGPT ZIP attachment"
                                );
                                None
                            }
                        }
                    };

                    if let Some((sha, mime, size_bytes, rel_path)) = persisted
                        && let Some(node) = parsed.document.nodes.get_mut(&asset_ref.node_id)
                    {
                        node.attachments.push(AttachmentRef {
                            id: asset_ref.file_id.clone(),
                            sha256: sha,
                            filename: resolve_display_filename(raw_name, &rel_path),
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
