use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    AntigravityArtifactRef, AntigravitySummaryMeta, ArchiveStore, AttachmentRef, ChatDocument,
    CoreError, parse_antigravity_legacy_summary, parse_antigravity_transcript,
    sync::persist_attachment_bytes,
};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AntigravitySyncReport {
    pub total_found: usize,
    pub imported: usize,
    pub updated: usize,
    pub skipped: usize,
    pub errors: usize,
    pub updated_chat_ids: Vec<String>,
    pub last_error: Option<String>,
}

/// Returns a human-readable identifier for this machine (`COMPUTERNAME` on Windows,
/// `HOSTNAME` on Unix, falling back to `hostname` command or `"local"`).
pub fn current_device_name() -> &'static str {
    static DEVICE_NAME: OnceLock<String> = OnceLock::new();
    DEVICE_NAME
        .get_or_init(|| {
            let from_env = std::env::var("COMPUTERNAME")
                .or_else(|_| std::env::var("HOSTNAME"))
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            if let Some(name) = from_env {
                return name;
            }
            #[cfg(not(target_os = "android"))]
            if let Ok(out) = std::process::Command::new("hostname").output()
                && out.status.success()
                && let Ok(name) = String::from_utf8(out.stdout)
            {
                let trimmed = name.trim().to_string();
                if !trimmed.is_empty() {
                    return trimmed;
                }
            }
            #[cfg(target_os = "android")]
            return "android".to_string();
            #[cfg(not(target_os = "android"))]
            "local".to_string()
        })
        .as_str()
}

/// Converts a device hostname into a stable lowercase slug safe for `account_id` keys.
pub fn sanitize_device_id(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut last_dash = true;
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "local".to_string()
    } else {
        out
    }
}

/// Returns the `account_id` used for Antigravity chats imported from this machine.
pub fn antigravity_device_account_id() -> String {
    format!("antigravity_{}", sanitize_device_id(current_device_name()))
}

/// Returns the default Antigravity data directory (`%USERPROFILE%\.gemini\antigravity` on Windows,
/// `~/.gemini/antigravity` on Unix) if present.
pub fn default_antigravity_dir() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)?;
    let dir = home.join(".gemini").join("antigravity");
    dir.is_dir().then_some(dir)
}

fn is_supported_artifact_name(name: &str) -> bool {
    if name.ends_with(".metadata.json") || name.contains(".resolved.") || name.ends_with(".resolved")
    {
        return false;
    }
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "md" | "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "pdf" | "txt" | "csv" | "json" | "html"
    )
}

fn mime_for_filename(name: &str) -> String {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "md" => "text/markdown",
        "txt" | "log" => "text/plain",
        "csv" => "text/csv",
        "json" => "application/json",
        "html" => "text/html",
        _ => "application/octet-stream",
    }
    .to_string()
}

fn collect_brain_artifacts(brain_conv_dir: &Path, conv_id: &str) -> Vec<AntigravityArtifactRef> {
    let Ok(entries) = fs::read_dir(brain_conv_dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if is_supported_artifact_name(&name) {
            out.push(AntigravityArtifactRef {
                relative_path: format!("brain/{conv_id}/{name}"),
                name,
                size_bytes: meta.len(),
            });
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

fn resolve_local_media_uri(uri: &str, brain_conv: &Path) -> Option<PathBuf> {
    let trimmed = uri.trim();
    if trimmed.is_empty() || trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return None;
    }
    let path_str = trimmed
        .strip_prefix("file:///")
        .or_else(|| trimmed.strip_prefix("file://"))
        .unwrap_or(trimmed);
    let candidate = PathBuf::from(path_str);
    if !candidate.is_file() {
        return None;
    }
    // Only allow files residing inside this conversation's brain directory (prevent arbitrary reads).
    let canon_brain = fs::canonicalize(brain_conv).ok()?;
    let canon_file = fs::canonicalize(&candidate).ok()?;
    if !canon_file.starts_with(&canon_brain) {
        return None;
    }
    Some(canon_file)
}

fn persist_antigravity_media_and_artifacts(
    store: &ArchiveStore,
    doc: &mut ChatDocument,
    brain_conv: &Path,
    artifacts: &[AntigravityArtifactRef],
) {
    // 1. Copy user-uploaded media referenced in `node.metadata["media"]`.
    let node_ids: Vec<String> = doc.nodes.keys().cloned().collect();
    let mut attached_shas = HashSet::new();
    for nid in node_ids {
        let Some(media_items) = doc
            .nodes
            .get(&nid)
            .and_then(|n| n.metadata.get("media"))
            .and_then(Value::as_array)
            .cloned()
        else {
            continue;
        };
        let mut new_atts = Vec::new();
        for (idx, item) in media_items.iter().enumerate() {
            let Some(uri) = item.get("uri").and_then(Value::as_str) else {
                continue;
            };
            let explicit_mime = item
                .get("mime_type")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);
            let Some(src_path) = resolve_local_media_uri(uri, brain_conv) else {
                continue;
            };
            let filename = src_path
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| format!("media_{idx}"));
            let mime = explicit_mime.unwrap_or_else(|| mime_for_filename(&filename));
            let Ok(bytes) = fs::read(&src_path) else {
                continue;
            };
            if let Ok((sha, resolved_mime, size_bytes, rel_path)) =
                persist_attachment_bytes(store, &filename, &bytes, mime)
                && attached_shas.insert(format!("{nid}:{sha}"))
            {
                new_atts.push(AttachmentRef {
                    id: format!("ag_media_{idx}_{}", &sha[..sha.len().min(12)]),
                    sha256: sha,
                    filename,
                    mime_type: resolved_mime,
                    size_bytes,
                    relative_path: rel_path,
                });
            }
        }
        if !new_atts.is_empty()
            && let Some(node) = doc.nodes.get_mut(&nid)
        {
            node.attachments.extend(new_atts);
        }
    }

    // 2. Copy binary/document brain artifacts into assets/media/ and attach to the active leaf node.
    if artifacts.is_empty() {
        return;
    }
    let target_node_id = doc
        .active_leaf_id
        .clone()
        .or_else(|| doc.nodes.keys().next_back().cloned());
    let Some(target_nid) = target_node_id else {
        return;
    };

    let mut artifact_atts = Vec::new();
    for (idx, art) in artifacts.iter().enumerate() {
        let src_path = brain_conv.join(&art.name);
        if !src_path.is_file() {
            continue;
        }
        let mime = mime_for_filename(&art.name);
        // Skip HTML artifacts from persist_attachment_bytes validation (it blocks text/html).
        if mime == "text/html" {
            continue;
        }
        let Ok(bytes) = fs::read(&src_path) else {
            continue;
        };
        if let Ok((sha, resolved_mime, size_bytes, rel_path)) =
            persist_attachment_bytes(store, &art.name, &bytes, mime)
            && attached_shas.insert(format!("{target_nid}:{sha}"))
        {
            artifact_atts.push(AttachmentRef {
                id: format!("ag_art_{idx}_{}", &sha[..sha.len().min(12)]),
                sha256: sha,
                filename: art.name.clone(),
                mime_type: resolved_mime,
                size_bytes,
                relative_path: rel_path,
            });
        }
    }

    if !artifact_atts.is_empty()
        && let Some(node) = doc.nodes.get_mut(&target_nid)
    {
        let existing_shas: HashSet<String> =
            node.attachments.iter().map(|a| a.sha256.clone()).collect();
        for att in artifact_atts {
            if !existing_shas.contains(&att.sha256) {
                node.attachments.push(att);
            }
        }
    }
}

fn file_mtime_ns(path: &Path) -> Option<i64> {
    let mtime = fs::metadata(path).ok()?.modified().ok()?;
    let dur = mtime.duration_since(UNIX_EPOCH).ok()?;
    i64::try_from(dur.as_nanos()).ok()
}

/// Strictly read-only incremental importer from Antigravity's local directory into `<ARCHIVE_DIR>`.
/// Uses `transcript_full.jsonl` (falling back to `transcript.jsonl`) when present, and falls back
/// to `summaries_map` (from `conversation_summaries.db` read-only) for legacy `.pb` conversations.
pub fn sync_antigravity_archive(
    root_dir: &Path,
    store: &ArchiveStore,
    summaries_map: &HashMap<String, AntigravitySummaryMeta>,
    full_resync: bool,
) -> Result<AntigravitySyncReport, CoreError> {
    let mut conv_ids = BTreeSet::new();
    let brain_dir = root_dir.join("brain");
    if let Ok(entries) = fs::read_dir(&brain_dir) {
        for entry in entries.flatten() {
            if entry.path().is_dir() {
                let id = entry.file_name().to_string_lossy().to_string();
                if !id.is_empty() && !id.starts_with('.') {
                    conv_ids.insert(id);
                }
            }
        }
    }
    for id in summaries_map.keys() {
        conv_ids.insert(id.clone());
    }

    let device_name = current_device_name().to_string();
    let device_id = sanitize_device_id(&device_name);
    let device_account_id = format!("antigravity_{device_id}");
    let device_account_label = format!("Antigravity ({device_name})");

    let mut report = AntigravitySyncReport::default();

    for conv_id in conv_ids {
        let brain_conv = brain_dir.join(&conv_id);
        let logs_dir = brain_conv.join(".system_generated").join("logs");
        let full_path = logs_dir.join("transcript_full.jsonl");
        let compact_path = logs_dir.join("transcript.jsonl");
        let transcript_path = if full_path.is_file() {
            Some(full_path)
        } else if compact_path.is_file() {
            Some(compact_path)
        } else {
            None
        };

        let summary = summaries_map.get(&conv_id);
        let has_legacy_body = summary.is_some_and(|s| {
            s.fts_user_body.as_deref().is_some_and(|b| !b.trim().is_empty())
                || s.fts_agent_body.as_deref().is_some_and(|b| !b.trim().is_empty())
                || !s.preview.trim().is_empty()
        });

        if transcript_path.is_none() && !has_legacy_body {
            continue;
        }
        report.total_found += 1;

        let chat_id = format!("antigravity_{conv_id}");
        let local = store.read_chat(&chat_id).ok().flatten();
        let src_mtime_ns = transcript_path.as_deref().and_then(file_mtime_ns);
        let src_size = transcript_path
            .as_deref()
            .and_then(|p| fs::metadata(p).ok().map(|m| m.len()));

        if !full_resync
            && let Some(ref ex) = local
            && let Some(meta_obj) = ex.metadata.as_object()
        {
            let mtime_same = src_mtime_ns.is_some()
                && meta_obj.get("source_mtime_ns").and_then(|v| v.as_i64()) == src_mtime_ns;
            let size_same = src_size.is_some()
                && meta_obj.get("source_size").and_then(|v| v.as_u64()) == src_size;
            let has_device_id = meta_obj
                .get("device_id")
                .and_then(|v| v.as_str())
                .is_some_and(|s| !s.is_empty());
            let summary_same = match (
                summary.and_then(|s| s.last_modified_time),
                Some(ex.updated_at),
            ) {
                (Some(remote), Some(loc)) => remote <= loc,
                (None, _) => true,
                _ => false,
            };
            if has_device_id
                && ((transcript_path.is_some() && mtime_same && size_same && summary_same)
                    || (transcript_path.is_none() && summary_same))
            {
                report.skipped += 1;
                continue;
            }
        }

        let artifacts = collect_brain_artifacts(&brain_conv, &conv_id);
        let doc_res = if let Some(ref tpath) = transcript_path {
            fs::read_to_string(tpath)
                .map_err(CoreError::Io)
                .and_then(|txt| parse_antigravity_transcript(&conv_id, &txt, summary, &artifacts))
        } else if let Some(sum) = summary {
            parse_antigravity_legacy_summary(sum, &artifacts)
        } else {
            continue;
        };

        let mut doc = match doc_res {
            Ok(d) => d,
            Err(err) => {
                report.errors += 1;
                report.last_error = Some(format!("{conv_id}: {err}"));
                continue;
            }
        };

        if doc.nodes.is_empty() {
            report.skipped += 1;
            continue;
        }

        // Persist user-uploaded media and brain artifacts into assets/media/.
        persist_antigravity_media_and_artifacts(store, &mut doc, &brain_conv, &artifacts);

        if let Some(meta_obj) = doc.metadata.as_object_mut() {
            meta_obj.insert("device_id".to_string(), json!(device_id));
            meta_obj.insert("device_name".to_string(), json!(device_name));
            meta_obj.insert("account_id".to_string(), json!(device_account_id));
            meta_obj.insert("account_label".to_string(), json!(device_account_label));
            if let Some(m) = src_mtime_ns {
                meta_obj.insert("source_mtime_ns".to_string(), json!(m));
            }
            if let Some(sz) = src_size {
                meta_obj.insert("source_size".to_string(), json!(sz));
            }
        }
        if let Err(err) = doc.refresh_content_hash() {
            report.errors += 1;
            report.last_error = Some(format!("{conv_id}: {err}"));
            continue;
        }

        if !full_resync
            && let Some(ref ex) = local
            && ex.content_hash == doc.content_hash
        {
            report.skipped += 1;
            continue;
        }

        if let Err(err) = store.write_chat(&doc) {
            report.errors += 1;
            report.last_error = Some(format!("{conv_id}: {err}"));
            continue;
        }

        if local.is_some() {
            report.updated += 1;
        } else {
            report.imported += 1;
        }
        report.updated_chat_ids.push(doc.id);
    }

    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_device_id_normalizes_hostnames() {
        assert_eq!(sanitize_device_id("DESKTOP-AB12CD"), "desktop-ab12cd");
        assert_eq!(sanitize_device_id("MacBook Pro (Work).local"), "macbook-pro-work-local");
        assert_eq!(sanitize_device_id("   "), "local");
        assert_eq!(sanitize_device_id("Мой ПК"), "local");
    }
}
