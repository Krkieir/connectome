use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use connectome_core::{ArchiveStore, write_atomic};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::projects::{
    ChatPassport, ChatProjectLink, Project, ProjectKind, ProjectLinkRole, ProjectLinkSource,
    ProjectStatus, get_chat_passport, get_project, list_projects,
    now_unix_secs,
};
use crate::sync::is_ignored_sync_file;
use crate::{IndexDb, IndexError};

pub const CURRENT_PROJECT_FILE_SCHEMA: u32 = 1;
pub const CURRENT_PASSPORT_FILE_SCHEMA: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ArchiveProjectFile {
    pub schema_version: u32,
    pub project: Project,
    /// Deletion marker: the project was removed at this Unix time. The file stays in the archive so
    /// that other devices delete their copy instead of exporting it back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleted_at: Option<i64>,
}

/// Deletion marker for a chat-project link that is no longer listed in `project_links`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RemovedProjectLink {
    pub project_id: String,
    #[serde(default)]
    pub is_manual: bool,
    pub removed_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ArchivePassportFile {
    pub schema_version: u32,
    pub chat_id: String,
    #[serde(default)]
    pub passport: Option<ChatPassport>,
    #[serde(default)]
    pub project_links: Vec<ChatProjectLink>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed_links: Vec<RemovedProjectLink>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContoursSyncReport {
    pub upserted_projects: usize,
    pub upserted_passports: usize,
    pub upserted_links: usize,
    pub skipped_conflicts: usize,
    #[serde(default)]
    pub removed_projects: usize,
    #[serde(default)]
    pub removed_links: usize,
}

pub fn ensure_contours_layout(store: &ArchiveStore) -> Result<(), IndexError> {
    fs::create_dir_all(store.root().join("projects"))?;
    fs::create_dir_all(store.root().join("passports"))?;
    Ok(())
}

fn validate_json_stem(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

pub fn export_project_to_archive(
    db: &IndexDb,
    store: &ArchiveStore,
    project_id: &str,
) -> Result<bool, IndexError> {
    ensure_contours_layout(store)?;
    let Some(ps) = get_project(db, project_id)? else {
        return Ok(false);
    };
    let project = Project {
        id: ps.id,
        name: ps.name,
        kind: ps.kind,
        summary: ps.summary,
        status: ps.status,
        anchors: ps.anchors,
        domains: ps.domains,
        is_manual: ps.is_manual,
        first_activity_at: ps.first_activity_at,
        last_activity_at: ps.last_activity_at,
        created_at: ps.created_at,
        updated_at: ps.updated_at,
    };
    let file = ArchiveProjectFile {
        schema_version: CURRENT_PROJECT_FILE_SCHEMA,
        project,
        deleted_at: None,
    };
    let rel = format!("projects/{}.json", validate_json_stem(project_id));
    let path = store.resolve_safe(&rel)?;
    let bytes = serde_json::to_vec_pretty(&file)?;
    write_atomic(&path, &bytes)?;
    Ok(true)
}

/// Replaces `projects/<id>.json` with a deletion marker, so the removal reaches other devices.
pub fn remove_project_from_archive(
    store: &ArchiveStore,
    project_id: &str,
) -> Result<(), IndexError> {
    let rel = format!("projects/{}.json", validate_json_stem(project_id));
    let path = store.resolve_safe(&rel)?;
    if !path.exists() {
        return Ok(());
    }
    let Ok(mut file) = serde_json::from_slice::<ArchiveProjectFile>(&fs::read(&path)?) else {
        fs::remove_file(path)?;
        return Ok(());
    };
    if file.deleted_at.is_none() {
        file.deleted_at = Some(now_unix_secs().max(file.project.updated_at));
        write_atomic(&path, &serde_json::to_vec_pretty(&file)?)?;
    }
    Ok(())
}

/// Marks `removed_project_ids` as deleted in the archive and exports all current contours.
/// Only ids known to be removed are marked: a project file missing from SQLite may simply be
/// a new one from another device that has not been imported yet.
pub fn export_contours_after_removals(
    db: &IndexDb,
    store: &ArchiveStore,
    removed_project_ids: &[String],
) -> Result<ContoursSyncReport, IndexError> {
    for id in removed_project_ids {
        remove_project_from_archive(store, id)?;
    }
    export_all_contours_to_archive(db, store)
}

/// Links that the previous passport file had and SQLite no longer has, plus older markers.
fn collect_removed_links(
    db: &IndexDb,
    previous: Option<ArchivePassportFile>,
    current: &[ChatProjectLink],
) -> Result<Vec<RemovedProjectLink>, IndexError> {
    let Some(previous) = previous else {
        return Ok(Vec::new());
    };
    let is_linked = |pid: &str| current.iter().any(|l| l.project_id == pid);
    let mut removed: Vec<RemovedProjectLink> = previous
        .removed_links
        .into_iter()
        .filter(|r| !is_linked(&r.project_id))
        .collect();

    let now = now_unix_secs();
    let conn = db.lock_conn()?;
    for link in previous.project_links {
        if is_linked(&link.project_id) {
            continue;
        }
        // A deleted project has its own marker; an unknown one may not be imported yet.
        let project_known: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM projects WHERE id = ?1)",
            [&link.project_id],
            |r| r.get(0),
        )?;
        if !project_known {
            continue;
        }
        removed.retain(|r| r.project_id != link.project_id);
        removed.push(RemovedProjectLink {
            project_id: link.project_id,
            is_manual: link.is_manual,
            removed_at: now.max(link.updated_at),
        });
    }
    removed.sort_by(|a, b| a.project_id.cmp(&b.project_id));
    Ok(removed)
}

pub fn list_chat_project_links(
    db: &IndexDb,
    chat_id: &str,
) -> Result<Vec<ChatProjectLink>, IndexError> {
    let conn = db.lock_conn()?;
    let mut stmt = conn.prepare(
        "SELECT chat_id, project_id, role, context_note, confidence, is_manual, source, updated_at
         FROM chat_projects
         WHERE chat_id = ?1
         ORDER BY role ASC, project_id ASC",
    )?;
    let rows = stmt.query_map([chat_id], |r| {
        Ok(ChatProjectLink {
            chat_id: r.get(0)?,
            project_id: r.get(1)?,
            role: ProjectLinkRole::from_db(&r.get::<_, String>(2)?),
            context_note: r.get(3)?,
            confidence: r.get(4)?,
            is_manual: r.get::<_, i64>(5)? != 0,
            source: ProjectLinkSource::from_db(&r.get::<_, String>(6)?),
            updated_at: r.get(7)?,
        })
    })?;
    rows.collect::<Result<Vec<_>, _>>().map_err(IndexError::from)
}

pub fn export_chat_passport_and_links_to_archive(
    db: &IndexDb,
    store: &ArchiveStore,
    chat_id: &str,
) -> Result<bool, IndexError> {
    ensure_contours_layout(store)?;
    let passport = get_chat_passport(db, chat_id)?;
    let project_links = list_chat_project_links(db, chat_id)?;
    let rel = format!("passports/{}.json", validate_json_stem(chat_id));
    let path = store.resolve_safe(&rel)?;

    let previous = fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice::<ArchivePassportFile>(&b).ok());
    let removed_links = collect_removed_links(db, previous, &project_links)?;

    if passport.is_none() && project_links.is_empty() && removed_links.is_empty() {
        if path.exists() {
            let _ = fs::remove_file(path);
        }
        return Ok(false);
    }

    let file = ArchivePassportFile {
        schema_version: CURRENT_PASSPORT_FILE_SCHEMA,
        chat_id: chat_id.to_string(),
        passport,
        project_links,
        removed_links,
    };
    let bytes = serde_json::to_vec_pretty(&file)?;
    write_atomic(&path, &bytes)?;
    Ok(true)
}

pub fn export_all_contours_to_archive(
    db: &IndexDb,
    store: &ArchiveStore,
) -> Result<ContoursSyncReport, IndexError> {
    ensure_contours_layout(store)?;
    let mut report = ContoursSyncReport::default();

    let projects = list_projects(db)?;
    for p in &projects {
        if export_project_to_archive(db, store, &p.id)? {
            report.upserted_projects += 1;
        }
    }

    let chat_ids: Vec<String> = {
        let conn = db.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT chat_id FROM chat_passports
             UNION
             SELECT DISTINCT chat_id FROM chat_projects",
        )?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        rows.collect::<Result<Vec<_>, _>>()?
    };

    for cid in &chat_ids {
        let links_len = list_chat_project_links(db, cid)?.len();
        if export_chat_passport_and_links_to_archive(db, store, cid)? {
            report.upserted_passports += 1;
            report.upserted_links += links_len;
        }
    }

    Ok(report)
}

fn read_json_files(dir: &Path) -> Vec<std::path::PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() && !is_ignored_sync_file(&path) {
            out.push(path);
        }
    }
    out.sort();
    out
}

/// Imports `<ARCHIVE_DIR>/projects/*.json` and `<ARCHIVE_DIR>/passports/*.json` into SQLite.
/// Strictly preserves `is_manual=1` priority for both projects and chat-project links.
pub fn sync_contours_from_archive_tx(
    tx: &Connection,
    store: &ArchiveStore,
) -> Result<ContoursSyncReport, IndexError> {
    let mut report = ContoursSyncReport::default();

    let projects_dir = store.root().join("projects");
    for path in read_json_files(&projects_dir) {
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(err) => {
                warn!(path = %path.display(), "Skipping unreadable project JSON: {err}");
                continue;
            }
        };
        let file: ArchiveProjectFile = match serde_json::from_slice(&bytes) {
            Ok(f) => f,
            Err(err) => {
                warn!(path = %path.display(), "Skipping invalid project JSON: {err}");
                continue;
            }
        };
        let p = &file.project;
        if p.id.trim().is_empty() {
            continue;
        }

        // Conflict guard: never let a non-manual project overwrite a manual project,
        // and never let an older snapshot overwrite a newer one with equal manual priority.
        let existing: Option<(i64, i64)> = tx
            .query_row(
                "SELECT is_manual, updated_at FROM projects WHERE id = ?1",
                [&p.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((ex_manual_i64, ex_updated)) = existing {
            let ex_manual = ex_manual_i64 != 0;
            if let Some(deleted_at) = file.deleted_at {
                if (ex_manual && !p.is_manual) || ex_updated > deleted_at {
                    report.skipped_conflicts += 1;
                } else {
                    tx.execute("DELETE FROM projects WHERE id = ?1", [&p.id])?;
                    report.removed_projects += 1;
                }
                continue;
            }
            if (ex_manual && !p.is_manual) || (ex_manual == p.is_manual && ex_updated > p.updated_at) {
                report.skipped_conflicts += 1;
                continue;
            }
        }

        if file.deleted_at.is_some() {
            continue;
        }

        let anchors_json = serde_json::to_string(&p.anchors)?;
        let domains_json = serde_json::to_string(&p.domains)?;
        tx.execute(
            "INSERT INTO projects (
                id, name, kind, summary, status, anchors_json, domains_json,
                is_manual, first_activity_at, last_activity_at, created_at, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
            ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                kind = excluded.kind,
                summary = excluded.summary,
                status = excluded.status,
                anchors_json = excluded.anchors_json,
                domains_json = excluded.domains_json,
                is_manual = MAX(projects.is_manual, excluded.is_manual),
                first_activity_at = excluded.first_activity_at,
                last_activity_at = excluded.last_activity_at,
                updated_at = excluded.updated_at",
            params![
                p.id,
                p.name,
                p.kind.as_str(),
                p.summary,
                p.status.as_str(),
                anchors_json,
                domains_json,
                i64::from(p.is_manual),
                p.first_activity_at,
                p.last_activity_at,
                p.created_at,
                p.updated_at,
            ],
        )?;
        report.upserted_projects += 1;
    }

    let valid_chat_ids: HashSet<String> = {
        let mut stmt = tx.prepare("SELECT chat_id FROM chats")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        rows.collect::<Result<HashSet<_>, _>>()?
    };
    let valid_project_ids: HashSet<String> = {
        let mut stmt = tx.prepare("SELECT id FROM projects")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        rows.collect::<Result<HashSet<_>, _>>()?
    };

    let passports_dir = store.root().join("passports");
    for path in read_json_files(&passports_dir) {
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(err) => {
                warn!(path = %path.display(), "Skipping unreadable passport JSON: {err}");
                continue;
            }
        };
        let file: ArchivePassportFile = match serde_json::from_slice(&bytes) {
            Ok(f) => f,
            Err(err) => {
                warn!(path = %path.display(), "Skipping invalid passport JSON: {err}");
                continue;
            }
        };
        if !valid_chat_ids.contains(&file.chat_id) {
            continue;
        }

        if let Some(ref pass) = file.passport {
            let ex_updated: Option<i64> = tx
                .query_row(
                    "SELECT updated_at FROM chat_passports WHERE chat_id = ?1",
                    [&pass.chat_id],
                    |r| r.get(0),
                )
                .optional()?;
            let should_write = ex_updated.is_none_or(|prev| pass.updated_at >= prev);
            if should_write {
                let artifacts_json = serde_json::to_string(&pass.artifacts)?;
                let domains_json = serde_json::to_string(&pass.domains)?;
                let continuations_json = serde_json::to_string(&pass.continuations)?;
                let facets_json = serde_json::to_string(&pass.facets)?;
                tx.execute(
                    "INSERT INTO chat_passports (
                        chat_id, content_hash, passport_version, intent, project_hint,
                        artifacts_json, domains_json, continuations_json, facets_json,
                        is_one_off, updated_at
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                    ON CONFLICT(chat_id) DO UPDATE SET
                        content_hash = excluded.content_hash,
                        passport_version = excluded.passport_version,
                        intent = excluded.intent,
                        project_hint = excluded.project_hint,
                        artifacts_json = excluded.artifacts_json,
                        domains_json = excluded.domains_json,
                        continuations_json = excluded.continuations_json,
                        facets_json = excluded.facets_json,
                        is_one_off = excluded.is_one_off,
                        updated_at = excluded.updated_at",
                    params![
                        file.chat_id,
                        pass.content_hash,
                        pass.passport_version,
                        pass.intent,
                        pass.project_hint,
                        artifacts_json,
                        domains_json,
                        continuations_json,
                        facets_json,
                        i64::from(pass.is_one_off),
                        pass.updated_at,
                    ],
                )?;
                report.upserted_passports += 1;
            } else {
                report.skipped_conflicts += 1;
            }
        }

        // Load existing links for this chat to enforce manual-pin priority.
        let mut ex_links: HashMap<String, (bool, i64)> = HashMap::new();
        {
            let mut stmt = tx.prepare(
                "SELECT project_id, is_manual, updated_at FROM chat_projects WHERE chat_id = ?1",
            )?;
            let rows = stmt.query_map([&file.chat_id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)? != 0,
                    r.get::<_, i64>(2)?,
                ))
            })?;
            for row in rows {
                let (pid, is_m, upd) = row?;
                ex_links.insert(pid, (is_m, upd));
            }
        }

        for gone in &file.removed_links {
            let Some(&(ex_manual, ex_upd)) = ex_links.get(&gone.project_id) else {
                continue;
            };
            if (ex_manual && !gone.is_manual) || ex_upd > gone.removed_at {
                report.skipped_conflicts += 1;
                continue;
            }
            tx.execute(
                "DELETE FROM chat_projects WHERE chat_id = ?1 AND project_id = ?2",
                params![file.chat_id, gone.project_id],
            )?;
            ex_links.remove(&gone.project_id);
            report.removed_links += 1;
        }

        for link in &file.project_links {
            if !valid_project_ids.contains(&link.project_id) {
                continue;
            }
            if let Some(&(ex_manual, ex_upd)) = ex_links.get(&link.project_id) {
                if (ex_manual && !link.is_manual) || (ex_manual == link.is_manual && ex_upd > link.updated_at) {
                    report.skipped_conflicts += 1;
                    continue;
                }
            }
            tx.execute(
                "INSERT INTO chat_projects (
                    chat_id, project_id, role, context_note, confidence, is_manual, source, updated_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                ON CONFLICT(chat_id, project_id) DO UPDATE SET
                    role = excluded.role,
                    context_note = excluded.context_note,
                    confidence = excluded.confidence,
                    is_manual = MAX(chat_projects.is_manual, excluded.is_manual),
                    source = excluded.source,
                    updated_at = excluded.updated_at",
                params![
                    file.chat_id,
                    link.project_id,
                    link.role.as_str(),
                    link.context_note,
                    link.confidence,
                    i64::from(link.is_manual),
                    link.source.as_str(),
                    link.updated_at,
                ],
            )?;
            report.upserted_links += 1;
        }
    }

    // Keep unused imports clean for future callers referencing enums directly.
    let _ = (ProjectKind::Project, ProjectStatus::Active);

    Ok(report)
}
