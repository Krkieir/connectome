use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{
    AntigravityArtifactRef, AntigravitySummaryMeta, ArchiveStore, CoreError,
    parse_antigravity_legacy_summary, parse_antigravity_transcript,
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

/// Returns the default Antigravity data directory (`%USERPROFILE%\.gemini\antigravity` on Windows,
/// `~/.gemini/antigravity` on Unix) if present.
pub fn default_antigravity_dir() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)?;
    let dir = home.join(".gemini").join("antigravity");
    dir.is_dir().then_some(dir)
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
        if name.ends_with(".metadata.json") || name.contains(".resolved.") {
            continue;
        }
        if name.ends_with(".md") || name.ends_with(".png") || name.ends_with(".webp") {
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
            let summary_same = match (
                summary.and_then(|s| s.last_modified_time),
                Some(ex.updated_at),
            ) {
                (Some(remote), Some(loc)) => remote <= loc,
                (None, _) => true,
                _ => false,
            };
            if (transcript_path.is_some() && mtime_same && size_same && summary_same)
                || (transcript_path.is_none() && summary_same)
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

        if let Some(meta_obj) = doc.metadata.as_object_mut() {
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
