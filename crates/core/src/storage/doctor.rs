use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::{ArchiveStore, ChatAnnotation, ChatDocument, CoreError};

const MAX_ISSUES_PER_CATEGORY: usize = 200;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DoctorIssueKind {
    InvalidJson,
    InvalidPath,
    MissingMedia,
    MissingWidget,
    MissingVendor,
    HashMismatch,
    ContentHashMismatch,
    OrphanedAnnotation,
    OrphanedPassport,
    MissingProjectRef,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DoctorIssue {
    pub kind: DoctorIssueKind,
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ref_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actual_sha256: Option<String>,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UnknownBlockSummary {
    pub provider: String,
    pub context: String,
    pub count: usize,
    /// Top-level JSON object keys observed (never raw text values).
    pub sample_keys: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ArchiveDoctorCounts {
    pub chats: usize,
    pub annotations: usize,
    pub projects: usize,
    pub passports: usize,
    pub media_files: usize,
    pub vendor_files: usize,
    pub widgets: usize,
    pub invalid_json: usize,
    pub invalid_paths: usize,
    pub missing_media: usize,
    pub missing_widgets: usize,
    pub missing_vendor: usize,
    pub hash_mismatches: usize,
    #[serde(default)]
    pub content_hash_mismatches: usize,
    pub orphaned_annotations: usize,
    #[serde(default)]
    pub orphaned_passports: usize,
    #[serde(default)]
    pub missing_project_refs: usize,
    pub unreferenced_media: usize,
    pub unreferenced_vendor: usize,
    pub unknown_blocks_total: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ArchiveDoctorReport {
    pub ok: bool,
    pub counts: ArchiveDoctorCounts,
    pub issues: Vec<DoctorIssue>,
    pub truncated_issues: usize,
    #[serde(default)]
    pub unreferenced_media: Vec<String>,
    #[serde(default)]
    pub unreferenced_vendor: Vec<String>,
    pub unknown_blocks: Vec<UnknownBlockSummary>,
}

fn push_issue(
    issues: &mut Vec<DoctorIssue>,
    per_kind: &mut BTreeMap<String, usize>,
    truncated: &mut usize,
    issue: DoctorIssue,
) {
    let key = format!("{:?}", issue.kind);
    let n = per_kind.entry(key).or_insert(0);
    if *n < MAX_ISSUES_PER_CATEGORY {
        *n += 1;
        issues.push(issue);
    } else {
        *truncated += 1;
    }
}

fn is_remote_url(path: &str) -> bool {
    let lower = path.trim().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("data:")
}

fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn sha256_file(path: &Path) -> Result<String, CoreError> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buf)?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn list_json_files(dir: &Path) -> Vec<std::path::PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<std::path::PathBuf> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().and_then(|s| s.to_str()) == Some("json"))
        .collect();
    out.sort();
    out
}

fn collect_files_recursive(base: &Path, current: &Path, out: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(current) else {
        return;
    };
    for entry in entries.filter_map(|e| e.ok()) {
        let path = entry.path();
        if path.is_dir() {
            collect_files_recursive(base, &path, out);
        } else if path.is_file()
            && let Ok(rel) = path.strip_prefix(base)
        {
            let norm = rel
                .components()
                .filter_map(|c| c.as_os_str().to_str())
                .collect::<Vec<_>>()
                .join("/");
            if !norm.is_empty() {
                out.push(norm);
            }
        }
    }
}

fn list_all_files(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    collect_files_recursive(dir, dir, &mut out);
    out.sort();
    out
}

fn collect_raw_keys(value: &Value, target: &mut BTreeSet<String>) {
    match value {
        Value::Object(map) => {
            for k in map.keys() {
                if target.len() >= 16 {
                    break;
                }
                target.insert(k.chars().take(48).collect());
            }
        }
        Value::Array(items) => {
            target.insert(format!("[array:len={}]", items.len()));
        }
        Value::String(_) => {
            target.insert("[string]".to_string());
        }
        Value::Number(_) => {
            target.insert("[number]".to_string());
        }
        Value::Bool(_) => {
            target.insert("[bool]".to_string());
        }
        Value::Null => {
            target.insert("[null]".to_string());
        }
    }
}

fn short_err(err: impl std::fmt::Display) -> String {
    let s = err.to_string();
    s.chars().take(180).collect()
}

/// Runs a read-only integrity and diagnostic scan over `<ARCHIVE_DIR>`.
/// Never modifies any file in the archive and never includes private message text in the report.
pub fn run_archive_doctor(store: &ArchiveStore) -> Result<ArchiveDoctorReport, CoreError> {
    let root = store.root();
    let mut counts = ArchiveDoctorCounts::default();
    let mut issues = Vec::new();
    let mut per_kind = BTreeMap::new();
    let mut truncated_issues = 0usize;

    let mut chat_ids = BTreeSet::new();
    let mut referenced_media = BTreeSet::new();
    let mut referenced_vendor_hashes = BTreeSet::new();
    let mut verified_hashes: BTreeMap<String, String> = BTreeMap::new();
    let mut unknown_map: BTreeMap<(String, String), (usize, BTreeSet<String>)> = BTreeMap::new();

    // Check manifest.json if present.
    let manifest_path = root.join("manifest.json");
    if manifest_path.is_file() {
        match fs::read(&manifest_path).map_err(CoreError::Io) {
            Ok(bytes) => {
                if let Err(err) = serde_json::from_slice::<Value>(&bytes) {
                    counts.invalid_json += 1;
                    push_issue(
                        &mut issues,
                        &mut per_kind,
                        &mut truncated_issues,
                        DoctorIssue {
                            kind: DoctorIssueKind::InvalidJson,
                            path: "manifest.json".to_string(),
                            ref_path: None,
                            expected_sha256: None,
                            actual_sha256: None,
                            detail: short_err(err),
                        },
                    );
                }
            }
            Err(err) => {
                counts.invalid_json += 1;
                push_issue(
                    &mut issues,
                    &mut per_kind,
                    &mut truncated_issues,
                    DoctorIssue {
                        kind: DoctorIssueKind::InvalidJson,
                        path: "manifest.json".to_string(),
                        ref_path: None,
                        expected_sha256: None,
                        actual_sha256: None,
                        detail: short_err(err),
                    },
                );
            }
        }
    }

    // Index existing vendor filenames for prefix matching (<sha256> or <sha256>.<ext>).
    let media_files = list_all_files(&root.join("assets/media"));
    let vendor_files = list_all_files(&root.join("assets/vendor"));
    let widget_files = list_all_files(&root.join("widgets"));
    counts.media_files = media_files.len();
    counts.vendor_files = vendor_files.len();
    counts.widgets = widget_files.len();

    let vendor_by_prefix: BTreeMap<String, Vec<String>> = {
        let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for rel in &vendor_files {
            let fname = rel.rsplit('/').next().unwrap_or(rel);
            let prefix = fname.split('.').next().unwrap_or(fname).to_ascii_lowercase();
            map.entry(prefix).or_default().push(rel.clone());
        }
        map
    };

    // 1. Scan chats/*.json
    let chat_paths = list_json_files(&root.join("chats"));
    counts.chats = chat_paths.len();
    for path in chat_paths {
        let fname = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown.json");
        let rel_chat = format!("chats/{fname}");
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(err) => {
                counts.invalid_json += 1;
                push_issue(
                    &mut issues,
                    &mut per_kind,
                    &mut truncated_issues,
                    DoctorIssue {
                        kind: DoctorIssueKind::InvalidJson,
                        path: rel_chat,
                        ref_path: None,
                        expected_sha256: None,
                        actual_sha256: None,
                        detail: short_err(err),
                    },
                );
                continue;
            }
        };
        let chat: ChatDocument = match serde_json::from_slice(&bytes) {
            Ok(c) => c,
            Err(err) => {
                counts.invalid_json += 1;
                push_issue(
                    &mut issues,
                    &mut per_kind,
                    &mut truncated_issues,
                    DoctorIssue {
                        kind: DoctorIssueKind::InvalidJson,
                        path: rel_chat,
                        ref_path: None,
                        expected_sha256: None,
                        actual_sha256: None,
                        detail: short_err(err),
                    },
                );
                continue;
            }
        };
        chat_ids.insert(chat.id.clone());

        // Verify deterministic content_hash when stored.
        if !chat.content_hash.trim().is_empty()
            && let Ok(computed) = chat.compute_content_hash()
            && !computed.eq_ignore_ascii_case(chat.content_hash.trim())
        {
            counts.content_hash_mismatches += 1;
            push_issue(
                &mut issues,
                &mut per_kind,
                &mut truncated_issues,
                DoctorIssue {
                    kind: DoctorIssueKind::ContentHashMismatch,
                    path: rel_chat.clone(),
                    ref_path: None,
                    expected_sha256: Some(chat.content_hash.trim().to_ascii_lowercase()),
                    actual_sha256: Some(computed),
                    detail: "Chat content_hash does not match canonical payload".to_string(),
                },
            );
        }

        // Check unknown blocks summary (keys only).
        for ub in &chat.unknown_blocks {
            counts.unknown_blocks_total += 1;
            let entry = unknown_map
                .entry((chat.provider.as_str().to_string(), ub.context.clone()))
                .or_insert_with(|| (0, BTreeSet::new()));
            entry.0 += 1;
            collect_raw_keys(&ub.raw, &mut entry.1);
        }

        // Check attachments & widgets across nodes.
        for node in chat.nodes.values() {
            for att in &node.attachments {
                if att.relative_path.is_empty() || is_remote_url(&att.relative_path) {
                    continue;
                }
                let resolved = match store.resolve_safe(&att.relative_path) {
                    Ok(p) => p,
                    Err(_) => {
                        counts.invalid_paths += 1;
                        push_issue(
                            &mut issues,
                            &mut per_kind,
                            &mut truncated_issues,
                            DoctorIssue {
                                kind: DoctorIssueKind::InvalidPath,
                                path: rel_chat.clone(),
                                ref_path: Some(att.relative_path.clone()),
                                expected_sha256: None,
                                actual_sha256: None,
                                detail: "Unsafe attachment path".to_string(),
                            },
                        );
                        continue;
                    }
                };
                if let Some(sub_rel) = att
                    .relative_path
                    .trim_start_matches("./")
                    .strip_prefix("assets/media/")
                {
                    let norm = sub_rel.replace('\\', "/");
                    referenced_media.insert(norm);
                }
                if !resolved.is_file() {
                    counts.missing_media += 1;
                    push_issue(
                        &mut issues,
                        &mut per_kind,
                        &mut truncated_issues,
                        DoctorIssue {
                            kind: DoctorIssueKind::MissingMedia,
                            path: rel_chat.clone(),
                            ref_path: Some(att.relative_path.clone()),
                            expected_sha256: is_sha256_hex(&att.sha256)
                                .then(|| att.sha256.to_ascii_lowercase()),
                            actual_sha256: None,
                            detail: "Referenced media file is missing".to_string(),
                        },
                    );
                    continue;
                }
                if is_sha256_hex(&att.sha256) {
                    let expected = att.sha256.to_ascii_lowercase();
                    let actual = if let Some(cached) = verified_hashes.get(&att.relative_path) {
                        cached.clone()
                    } else {
                        match sha256_file(&resolved) {
                            Ok(h) => {
                                verified_hashes.insert(att.relative_path.clone(), h.clone());
                                h
                            }
                            Err(_) => continue,
                        }
                    };
                    if actual != expected {
                        counts.hash_mismatches += 1;
                        push_issue(
                            &mut issues,
                            &mut per_kind,
                            &mut truncated_issues,
                            DoctorIssue {
                                kind: DoctorIssueKind::HashMismatch,
                                path: rel_chat.clone(),
                                ref_path: Some(att.relative_path.clone()),
                                expected_sha256: Some(expected),
                                actual_sha256: Some(actual),
                                detail: "Attachment SHA-256 does not match file contents"
                                    .to_string(),
                            },
                        );
                    }
                }
            }

            for w in &node.widgets {
                if !w.relative_path.is_empty() && !is_remote_url(&w.relative_path) {
                    match store.resolve_safe(&w.relative_path) {
                        Ok(resolved) => {
                            if !resolved.is_file() {
                                counts.missing_widgets += 1;
                                push_issue(
                                    &mut issues,
                                    &mut per_kind,
                                    &mut truncated_issues,
                                    DoctorIssue {
                                        kind: DoctorIssueKind::MissingWidget,
                                        path: rel_chat.clone(),
                                        ref_path: Some(w.relative_path.clone()),
                                        expected_sha256: is_sha256_hex(&w.sha256)
                                            .then(|| w.sha256.to_ascii_lowercase()),
                                        actual_sha256: None,
                                        detail: "Referenced widget file is missing".to_string(),
                                    },
                                );
                            } else if is_sha256_hex(&w.sha256) {
                                let expected = w.sha256.to_ascii_lowercase();
                                let actual =
                                    if let Some(cached) = verified_hashes.get(&w.relative_path) {
                                        cached.clone()
                                    } else {
                                        match sha256_file(&resolved) {
                                            Ok(h) => {
                                                verified_hashes
                                                    .insert(w.relative_path.clone(), h.clone());
                                                h
                                            }
                                            Err(_) => continue,
                                        }
                                    };
                                if actual != expected {
                                    counts.hash_mismatches += 1;
                                    push_issue(
                                        &mut issues,
                                        &mut per_kind,
                                        &mut truncated_issues,
                                        DoctorIssue {
                                            kind: DoctorIssueKind::HashMismatch,
                                            path: rel_chat.clone(),
                                            ref_path: Some(w.relative_path.clone()),
                                            expected_sha256: Some(expected),
                                            actual_sha256: Some(actual),
                                            detail: "Widget SHA-256 does not match file contents"
                                                .to_string(),
                                        },
                                    );
                                }
                            }
                        }
                        Err(_) => {
                            counts.invalid_paths += 1;
                            push_issue(
                                &mut issues,
                                &mut per_kind,
                                &mut truncated_issues,
                                DoctorIssue {
                                    kind: DoctorIssueKind::InvalidPath,
                                    path: rel_chat.clone(),
                                    ref_path: Some(w.relative_path.clone()),
                                    expected_sha256: None,
                                    actual_sha256: None,
                                    detail: "Unsafe widget path".to_string(),
                                },
                            );
                        }
                    }
                }

                for vh in &w.vendor_hashes {
                    let norm = vh.to_ascii_lowercase();
                    referenced_vendor_hashes.insert(norm.clone());
                    if !vendor_by_prefix.contains_key(&norm) {
                        counts.missing_vendor += 1;
                        push_issue(
                            &mut issues,
                            &mut per_kind,
                            &mut truncated_issues,
                            DoctorIssue {
                                kind: DoctorIssueKind::MissingVendor,
                                path: rel_chat.clone(),
                                ref_path: Some(format!("assets/vendor/{norm}")),
                                expected_sha256: is_sha256_hex(&norm).then_some(norm),
                                actual_sha256: None,
                                detail: "Referenced vendor asset is missing".to_string(),
                            },
                        );
                    }
                }
            }
        }
    }

    // 2. Scan annotations/*.json
    let ann_paths = list_json_files(&root.join("annotations"));
    counts.annotations = ann_paths.len();
    for path in ann_paths {
        let fname = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown.json");
        let rel = format!("annotations/{fname}");
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(err) => {
                counts.invalid_json += 1;
                push_issue(
                    &mut issues,
                    &mut per_kind,
                    &mut truncated_issues,
                    DoctorIssue {
                        kind: DoctorIssueKind::InvalidJson,
                        path: rel,
                        ref_path: None,
                        expected_sha256: None,
                        actual_sha256: None,
                        detail: short_err(err),
                    },
                );
                continue;
            }
        };
        match serde_json::from_slice::<ChatAnnotation>(&bytes) {
            Ok(ann) => {
                if !chat_ids.contains(&ann.chat_id) {
                    counts.orphaned_annotations += 1;
                    push_issue(
                        &mut issues,
                        &mut per_kind,
                        &mut truncated_issues,
                        DoctorIssue {
                            kind: DoctorIssueKind::OrphanedAnnotation,
                            path: rel,
                            ref_path: Some(format!("chats/{}.json", ann.chat_id)),
                            expected_sha256: None,
                            actual_sha256: None,
                            detail: "Annotation references a missing chat".to_string(),
                        },
                    );
                }
            }
            Err(err) => {
                counts.invalid_json += 1;
                push_issue(
                    &mut issues,
                    &mut per_kind,
                    &mut truncated_issues,
                    DoctorIssue {
                        kind: DoctorIssueKind::InvalidJson,
                        path: rel,
                        ref_path: None,
                        expected_sha256: None,
                        actual_sha256: None,
                        detail: short_err(err),
                    },
                );
            }
        }
    }

    // 3. Scan projects/*.json and passports/*.json for JSON validity and cross-references
    let mut known_project_ids = BTreeSet::new();
    let project_paths = list_json_files(&root.join("projects"));
    counts.projects = project_paths.len();
    for path in project_paths {
        let fname = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown.json");
        let rel = format!("projects/{fname}");
        let parsed = fs::read(&path)
            .map_err(short_err)
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).map_err(short_err));
        match parsed {
            Ok(val) => {
                if let Some(pid) = val
                    .get("project")
                    .and_then(|p| p.get("id"))
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                {
                    known_project_ids.insert(pid.to_string());
                } else if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                    known_project_ids.insert(stem.to_string());
                }
            }
            Err(detail) => {
                counts.invalid_json += 1;
                push_issue(
                    &mut issues,
                    &mut per_kind,
                    &mut truncated_issues,
                    DoctorIssue {
                        kind: DoctorIssueKind::InvalidJson,
                        path: rel,
                        ref_path: None,
                        expected_sha256: None,
                        actual_sha256: None,
                        detail,
                    },
                );
            }
        }
    }

    let passport_paths = list_json_files(&root.join("passports"));
    counts.passports = passport_paths.len();
    for path in passport_paths {
        let fname = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown.json");
        let rel = format!("passports/{fname}");
        let parsed = fs::read(&path)
            .map_err(short_err)
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).map_err(short_err));
        match parsed {
            Ok(val) => {
                if let Some(cid) = val
                    .get("chat_id")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    && !chat_ids.contains(cid)
                {
                    counts.orphaned_passports += 1;
                    push_issue(
                        &mut issues,
                        &mut per_kind,
                        &mut truncated_issues,
                        DoctorIssue {
                            kind: DoctorIssueKind::OrphanedPassport,
                            path: rel.clone(),
                            ref_path: Some(format!("chats/{cid}.json")),
                            expected_sha256: None,
                            actual_sha256: None,
                            detail: "Passport references a missing chat".to_string(),
                        },
                    );
                }
                if !known_project_ids.is_empty()
                    && let Some(links) = val.get("project_links").and_then(Value::as_array)
                {
                    for link in links {
                        if let Some(pid) = link
                            .get("project_id")
                            .and_then(Value::as_str)
                            .filter(|s| !s.trim().is_empty())
                            && !known_project_ids.contains(pid)
                        {
                            counts.missing_project_refs += 1;
                            push_issue(
                                &mut issues,
                                &mut per_kind,
                                &mut truncated_issues,
                                DoctorIssue {
                                    kind: DoctorIssueKind::MissingProjectRef,
                                    path: rel.clone(),
                                    ref_path: Some(format!("projects/{pid}.json")),
                                    expected_sha256: None,
                                    actual_sha256: None,
                                    detail: "Passport link references a missing project"
                                        .to_string(),
                                },
                            );
                        }
                    }
                }
            }
            Err(detail) => {
                counts.invalid_json += 1;
                push_issue(
                    &mut issues,
                    &mut per_kind,
                    &mut truncated_issues,
                    DoctorIssue {
                        kind: DoctorIssueKind::InvalidJson,
                        path: rel,
                        ref_path: None,
                        expected_sha256: None,
                        actual_sha256: None,
                        detail,
                    },
                );
            }
        }
    }

    // 4. Collect unreferenced media/vendor blobs (informational, not a failure)
    let all_unreferenced_media: Vec<String> = media_files
        .iter()
        .filter(|rel| !referenced_media.contains(*rel))
        .cloned()
        .collect();
    counts.unreferenced_media = all_unreferenced_media.len();
    let unreferenced_media: Vec<String> = all_unreferenced_media
        .into_iter()
        .take(MAX_ISSUES_PER_CATEGORY)
        .collect();

    let all_unreferenced_vendor: Vec<String> = vendor_files
        .iter()
        .filter(|rel| {
            let fname = rel.rsplit('/').next().unwrap_or(rel);
            let prefix = fname.split('.').next().unwrap_or(fname).to_ascii_lowercase();
            !referenced_vendor_hashes.contains(&prefix)
        })
        .cloned()
        .collect();
    counts.unreferenced_vendor = all_unreferenced_vendor.len();
    let unreferenced_vendor: Vec<String> = all_unreferenced_vendor
        .into_iter()
        .take(MAX_ISSUES_PER_CATEGORY)
        .collect();

    let mut unknown_blocks: Vec<UnknownBlockSummary> = unknown_map
        .into_iter()
        .map(|((provider, context), (count, keys))| UnknownBlockSummary {
            provider,
            context,
            count,
            sample_keys: keys.into_iter().collect(),
        })
        .collect();
    unknown_blocks.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.provider.cmp(&b.provider)));

    let ok = counts.invalid_json == 0
        && counts.invalid_paths == 0
        && counts.missing_media == 0
        && counts.missing_widgets == 0
        && counts.missing_vendor == 0
        && counts.hash_mismatches == 0
        && counts.content_hash_mismatches == 0;

    Ok(ArchiveDoctorReport {
        ok,
        counts,
        issues,
        truncated_issues,
        unreferenced_media,
        unreferenced_vendor,
        unknown_blocks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AttachmentRef, ChatDocument, MessageNode, Provider, Role, WidgetKind, WidgetRef};
    use chrono::Utc;
    use std::collections::BTreeMap;

    fn make_temp_store() -> (std::path::PathBuf, ArchiveStore) {
        let dir = std::env::temp_dir().join(format!("connectome-doctor-{}", uuid::Uuid::new_v4()));
        let store = ArchiveStore::new(&dir);
        let _ = store.ensure_layout();
        (dir, store)
    }

    fn write_sample_chat(store: &ArchiveStore, id: &str, media_bytes: &[u8]) -> String {
        let sha = hex::encode(Sha256::digest(media_bytes));
        let media_rel = format!("assets/media/{sha}.bin");
        let _ = fs::write(store.root().join(&media_rel), media_bytes);

        let widget_bytes = b"<html><body>ok</body></html>";
        let w_sha = hex::encode(Sha256::digest(widget_bytes));
        let widget_rel = format!("widgets/{w_sha}.html");
        let _ = fs::write(store.root().join(&widget_rel), widget_bytes);

        let v_sha = hex::encode(Sha256::digest(b"vendor-js"));
        let _ = fs::write(store.root().join(format!("assets/vendor/{v_sha}.js")), b"vendor-js");

        let now = Utc::now();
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
                content_md: "secret private text".to_string(),
                attachments: vec![AttachmentRef {
                    id: "a1".to_string(),
                    sha256: sha.clone(),
                    filename: "file.bin".to_string(),
                    mime_type: "application/octet-stream".to_string(),
                    size_bytes: media_bytes.len() as u64,
                    relative_path: media_rel,
                }],
                widgets: vec![WidgetRef {
                    id: "w1".to_string(),
                    sha256: w_sha,
                    title: Some("w".to_string()),
                    kind: WidgetKind::Html,
                    relative_path: widget_rel,
                    vendor_hashes: vec![v_sha],
                }],
                metadata: Value::Null,
            },
        );
        let mut chat = ChatDocument {
            schema_version: 1,
            id: id.to_string(),
            external_id: "1".to_string(),
            provider: Provider::Gemini,
            title: "Test".to_string(),
            model: None,
            created_at: now,
            updated_at: now,
            source_url: None,
            content_hash: String::new(),
            root_ids: vec!["n1".to_string()],
            active_leaf_id: Some("n1".to_string()),
            nodes,
            metadata: Value::Null,
            unknown_blocks: vec![crate::UnknownBlock {
                context: "custom_card".to_string(),
                raw: serde_json::json!({ "card_type": "alpha", "private_body": "do not leak" }),
            }],
        };
        let _ = chat.refresh_content_hash();
        let _ = store.write_chat(&chat);
        sha
    }

    fn sample_annotation(chat_id: &str) -> ChatAnnotation {
        ChatAnnotation {
            schema_version: 1,
            chat_id: chat_id.to_string(),
            custom_title: None,
            tags: vec![],
            pinned: false,
            remote_pinned: false,
            pinned_node_ids: vec![],
            notes_md: String::new(),
            manual_links: vec![],
            updated_at: Utc::now(),
        }
    }

    #[test]
    fn doctor_reports_clean_archive_and_unknown_keys_only() {
        let (dir, store) = make_temp_store();
        write_sample_chat(&store, "gemini_ok", b"hello-media");
        let _ = store.write_annotation(&sample_annotation("gemini_ok"));

        let report = run_archive_doctor(&store).expect("doctor ok");
        assert!(report.ok);
        assert_eq!(report.counts.chats, 1);
        assert_eq!(report.counts.annotations, 1);
        assert_eq!(report.counts.orphaned_annotations, 0);
        assert_eq!(report.counts.unknown_blocks_total, 1);
        assert_eq!(report.unknown_blocks[0].provider, "gemini");
        assert_eq!(report.unknown_blocks[0].context, "custom_card");
        let serialized = serde_json::to_string(&report).expect("json");
        assert!(!serialized.contains("do not leak"));
        assert!(!serialized.contains("secret private text"));

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn doctor_detects_missing_media_hash_mismatch_invalid_json_and_orphan_annotation() {
        let (dir, store) = make_temp_store();
        let sha = write_sample_chat(&store, "gemini_bad", b"original-bytes");
        // Corrupt the media file content.
        let _ = fs::write(store.root().join(format!("assets/media/{sha}.bin")), b"corrupted");
        // Write invalid JSON in projects/.
        let _ = fs::write(store.root().join("projects/broken.json"), b"{bad json");
        // Write orphaned annotation.
        let _ = store.write_annotation(&sample_annotation("gemini_missing"));
        // Add an unreferenced media file.
        let _ = fs::write(store.root().join("assets/media/orphan.png"), b"png");

        let report = run_archive_doctor(&store).expect("doctor ok");
        assert!(!report.ok);
        assert_eq!(report.counts.hash_mismatches, 1);
        assert_eq!(report.counts.invalid_json, 1);
        assert_eq!(report.counts.orphaned_annotations, 1);
        assert_eq!(report.counts.unreferenced_media, 1);
        assert_eq!(report.unreferenced_media, vec!["orphan.png".to_string()]);

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn doctor_detects_content_hash_mismatch_and_passport_refs() {
        let (dir, store) = make_temp_store();
        write_sample_chat(&store, "gemini_ok", b"hello-media");
        // Corrupt stored content_hash in chat JSON.
        let chat_path = store.root().join("chats/gemini_ok.json");
        let mut raw: Value =
            serde_json::from_slice(&fs::read(&chat_path).expect("read")).expect("parse");
        raw["content_hash"] = Value::String("0".repeat(64));
        let _ = fs::write(&chat_path, serde_json::to_vec(&raw).expect("ser"));

        // Add one valid project and one passport pointing at a missing chat & missing project.
        let _ = fs::write(
            store.root().join("projects/p1.json"),
            serde_json::json!({ "schema_version": 1, "project": { "id": "p1" } }).to_string(),
        );
        let _ = fs::write(
            store.root().join("passports/missing.json"),
            serde_json::json!({
                "schema_version": 1,
                "chat_id": "gemini_gone",
                "project_links": [{ "project_id": "p_missing" }]
            })
            .to_string(),
        );
        // Add nested unreferenced media file.
        let nested_dir = store.root().join("assets/media/nested");
        let _ = fs::create_dir_all(&nested_dir);
        let _ = fs::write(nested_dir.join("extra.png"), b"png");

        let report = run_archive_doctor(&store).expect("doctor ok");
        assert!(!report.ok);
        assert_eq!(report.counts.content_hash_mismatches, 1);
        assert_eq!(report.counts.orphaned_passports, 1);
        assert_eq!(report.counts.missing_project_refs, 1);
        assert_eq!(report.counts.unreferenced_media, 1);
        assert_eq!(
            report.unreferenced_media,
            vec!["nested/extra.png".to_string()]
        );

        let _ = fs::remove_dir_all(dir);
    }
}
