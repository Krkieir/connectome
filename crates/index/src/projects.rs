use std::collections::{HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::{IndexDb, IndexError};

pub const CURRENT_PASSPORT_VERSION: i64 = 2;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum ProjectKind {
    #[default]
    Project,
    Sphere,
    State,
}

impl ProjectKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Sphere => "sphere",
            Self::State => "state",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "sphere" => Self::Sphere,
            "state" => Self::State,
            _ => Self::Project,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum ProjectStatus {
    #[default]
    Active,
    Paused,
    Done,
    Ongoing,
}

impl ProjectStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Paused => "paused",
            Self::Done => "done",
            Self::Ongoing => "ongoing",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "paused" => Self::Paused,
            "done" => Self::Done,
            "ongoing" => Self::Ongoing,
            _ => Self::Active,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum ProjectLinkRole {
    #[default]
    Primary,
    Facet,
}

impl ProjectLinkRole {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Primary => "primary",
            Self::Facet => "facet",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "facet" => Self::Facet,
            _ => Self::Primary,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum FacetKind {
    #[default]
    Project,
    Sphere,
    State,
    OneOff,
}

impl FacetKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Sphere => "sphere",
            Self::State => "state",
            Self::OneOff => "one_off",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ChatPassportFacet {
    #[serde(default)]
    pub kind: FacetKind,
    pub topic: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub signals: Vec<String>,
    #[serde(default)]
    pub emotional_tone: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ProjectLinkSource {
    Reduce,
    Incremental,
    Manual,
}

impl ProjectLinkSource {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Reduce => "reduce",
            Self::Incremental => "incremental",
            Self::Manual => "manual",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "incremental" => Self::Incremental,
            "manual" => Self::Manual,
            _ => Self::Reduce,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Project {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub kind: ProjectKind,
    pub summary: String,
    pub status: ProjectStatus,
    pub anchors: Vec<String>,
    pub domains: Vec<String>,
    pub is_manual: bool,
    pub first_activity_at: Option<i64>,
    pub last_activity_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProjectSummary {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub kind: ProjectKind,
    pub summary: String,
    pub status: ProjectStatus,
    pub anchors: Vec<String>,
    pub domains: Vec<String>,
    pub is_manual: bool,
    pub first_activity_at: Option<i64>,
    pub last_activity_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    pub chat_count: i64,
    pub manual_chat_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CreateProjectInput {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub kind: ProjectKind,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub status: ProjectStatus,
    #[serde(default)]
    pub anchors: Vec<String>,
    #[serde(default)]
    pub domains: Vec<String>,
    #[serde(default = "default_true")]
    pub is_manual: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UpdateProjectInput {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub kind: Option<ProjectKind>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub status: Option<ProjectStatus>,
    #[serde(default)]
    pub anchors: Option<Vec<String>>,
    #[serde(default)]
    pub domains: Option<Vec<String>>,
    #[serde(default)]
    pub is_manual: Option<bool>,
}

fn default_true() -> bool {
    true
}

fn default_passport_version() -> i64 {
    CURRENT_PASSPORT_VERSION
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ChatPassport {
    pub chat_id: String,
    pub content_hash: String,
    #[serde(default = "default_passport_version")]
    pub passport_version: i64,
    pub intent: String,
    #[serde(default)]
    pub project_hint: Option<String>,
    #[serde(default)]
    pub artifacts: Vec<String>,
    #[serde(default)]
    pub domains: Vec<String>,
    #[serde(default)]
    pub continuations: Vec<String>,
    #[serde(default)]
    pub facets: Vec<ChatPassportFacet>,
    #[serde(default)]
    pub is_one_off: bool,
    #[serde(default)]
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ChatProjectLink {
    pub chat_id: String,
    pub project_id: String,
    #[serde(default)]
    pub role: ProjectLinkRole,
    #[serde(default)]
    pub context_note: Option<String>,
    pub confidence: f64,
    pub is_manual: bool,
    pub source: ProjectLinkSource,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProjectChatItem {
    pub chat_id: String,
    pub title: String,
    pub custom_title: Option<String>,
    pub provider: String,
    pub created_at: String,
    pub updated_at: String,
    pub message_count: i64,
    #[serde(default)]
    pub role: ProjectLinkRole,
    #[serde(default)]
    pub context_note: Option<String>,
    pub confidence: f64,
    pub is_manual: bool,
    pub source: ProjectLinkSource,
    pub intent: Option<String>,
    pub artifacts: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ChatProjectContextLink {
    pub project_id: String,
    pub project_name: String,
    pub project_kind: ProjectKind,
    pub project_status: ProjectStatus,
    pub role: ProjectLinkRole,
    #[serde(default)]
    pub context_note: Option<String>,
    pub confidence: f64,
    pub is_manual: bool,
    pub source: ProjectLinkSource,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ChatProjectContext {
    pub chat_id: String,
    pub passport: Option<ChatPassport>,
    pub links: Vec<ChatProjectContextLink>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct ClearAutoAssignmentsReport {
    pub deleted_links: usize,
    pub deleted_projects: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct InboxChatItem {
    pub chat_id: String,
    pub title: String,
    pub custom_title: Option<String>,
    pub provider: String,
    pub updated_at: String,
    pub message_count: i64,
    pub intent: Option<String>,
    pub project_hint: Option<String>,
    pub artifacts: Vec<String>,
    pub domains: Vec<String>,
    #[serde(default)]
    pub facets: Vec<ChatPassportFacet>,
}

pub fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Parses an RFC3339 / ISO-8601 date-time string (`YYYY-MM-DDTHH:MM:SS...`) into Unix seconds.
pub fn parse_rfc3339_unix_secs(s: &str) -> Option<i64> {
    let bytes = s.trim().as_bytes();
    if bytes.len() < 10 {
        return None;
    }
    let year: i64 = std::str::from_utf8(bytes.get(0..4)?).ok()?.parse().ok()?;
    if bytes.get(4) != Some(&b'-') {
        return None;
    }
    let month: i64 = std::str::from_utf8(bytes.get(5..7)?).ok()?.parse().ok()?;
    if bytes.get(7) != Some(&b'-') {
        return None;
    }
    let day: i64 = std::str::from_utf8(bytes.get(8..10)?).ok()?.parse().ok()?;

    let (hour, min, sec) = if bytes.len() >= 19 && (bytes[10] == b'T' || bytes[10] == b' ') {
        let h: i64 = std::str::from_utf8(bytes.get(11..13)?).ok()?.parse().ok()?;
        let m: i64 = std::str::from_utf8(bytes.get(14..16)?).ok()?.parse().ok()?;
        let sc: i64 = std::str::from_utf8(bytes.get(17..19)?).ok()?.parse().ok()?;
        (h, m, sc)
    } else {
        (0, 0, 0)
    };

    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }

    // Howard Hinnant's days_from_civil algorithm
    let y = year - i64::from(month <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(days * 86400 + hour * 3600 + min * 60 + sec)
}

pub fn dedup_strings_preserve_order(items: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for raw in items {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let key = trimmed.to_lowercase();
        if seen.insert(key) {
            out.push(trimmed.to_string());
        }
    }
    out
}

pub fn slugify_project_id(name: &str, suffix: i64) -> String {
    let mut slug = String::new();
    let mut prev_dash = false;
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() && slug.len() < 32 {
            slug.push('-');
            prev_dash = true;
        }
        if slug.len() >= 32 {
            break;
        }
    }
    let slug = slug.trim_matches('-');
    if slug.is_empty() {
        format!("proj_{suffix}")
    } else {
        format!("proj_{slug}_{suffix}")
    }
}

pub fn create_project(db: &IndexDb, input: &CreateProjectInput) -> Result<Project, IndexError> {
    let name = input.name.trim();
    if name.is_empty() {
        return Err(IndexError::InvalidInput(
            "Project name cannot be empty".to_string(),
        ));
    }
    let now = now_unix_secs();
    let id = input
        .id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .unwrap_or_else(|| slugify_project_id(name, now));

    let anchors = dedup_strings_preserve_order(input.anchors.iter().cloned());
    let domains = dedup_strings_preserve_order(input.domains.iter().cloned());
    let anchors_json = serde_json::to_string(&anchors)?;
    let domains_json = serde_json::to_string(&domains)?;

    let conn = db.lock_conn()?;
    conn.execute(
        "INSERT INTO projects (
            id, name, kind, summary, status, anchors_json, domains_json,
            is_manual, first_activity_at, last_activity_at, created_at, updated_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, NULL, NULL, ?9, ?9)",
        params![
            id,
            name,
            input.kind.as_str(),
            input.summary.trim(),
            input.status.as_str(),
            anchors_json,
            domains_json,
            i64::from(input.is_manual),
            now,
        ],
    )?;

    Ok(Project {
        id,
        name: name.to_string(),
        kind: input.kind,
        summary: input.summary.trim().to_string(),
        status: input.status,
        anchors,
        domains,
        is_manual: input.is_manual,
        first_activity_at: None,
        last_activity_at: None,
        created_at: now,
        updated_at: now,
    })
}

pub fn update_project(
    db: &IndexDb,
    project_id: &str,
    input: &UpdateProjectInput,
) -> Result<Project, IndexError> {
    let mut conn = db.lock_conn()?;
    let tx = conn.transaction()?;

    let mut current = load_project_tx(&tx, project_id)?.ok_or_else(|| {
        IndexError::InvalidInput(format!("Project '{project_id}' not found"))
    })?;

    let mut passport_changed = false;
    if let Some(ref name) = input.name {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(IndexError::InvalidInput(
                "Project name cannot be empty".to_string(),
            ));
        }
        if trimmed != current.name {
            current.name = trimmed.to_string();
            passport_changed = true;
        }
    }
    if let Some(kind) = input.kind
        && kind != current.kind
    {
        current.kind = kind;
        passport_changed = true;
    }
    if let Some(ref summary) = input.summary {
        let trimmed = summary.trim().to_string();
        if trimmed != current.summary {
            current.summary = trimmed;
            passport_changed = true;
        }
    }
    if let Some(status) = input.status {
        current.status = status;
    }
    if let Some(ref anchors) = input.anchors {
        let deduped = dedup_strings_preserve_order(anchors.iter().cloned());
        if deduped != current.anchors {
            current.anchors = deduped;
            passport_changed = true;
        }
    }
    if let Some(ref domains) = input.domains {
        current.domains = dedup_strings_preserve_order(domains.iter().cloned());
    }
    if let Some(is_manual) = input.is_manual {
        current.is_manual = is_manual;
    }

    current.updated_at = now_unix_secs();
    let anchors_json = serde_json::to_string(&current.anchors)?;
    let domains_json = serde_json::to_string(&current.domains)?;

    tx.execute(
        "UPDATE projects
         SET name = ?1, kind = ?2, summary = ?3, status = ?4, anchors_json = ?5, domains_json = ?6,
             is_manual = ?7, updated_at = ?8
         WHERE id = ?9",
        params![
            current.name,
            current.kind.as_str(),
            current.summary,
            current.status.as_str(),
            anchors_json,
            domains_json,
            i64::from(current.is_manual),
            current.updated_at,
            current.id,
        ],
    )?;

    if passport_changed {
        tx.execute(
            "DELETE FROM project_embeddings WHERE project_id = ?1",
            params![current.id],
        )?;
    }

    tx.commit()?;
    Ok(current)
}

pub fn delete_project(db: &IndexDb, project_id: &str) -> Result<bool, IndexError> {
    let conn = db.lock_conn()?;
    let rows = conn.execute("DELETE FROM projects WHERE id = ?1", params![project_id])?;
    Ok(rows > 0)
}

pub fn get_project(db: &IndexDb, project_id: &str) -> Result<Option<ProjectSummary>, IndexError> {
    let conn = db.lock_conn()?;
    let row = conn
        .query_row(
            "SELECT p.id, p.name, p.kind, p.summary, p.status, p.anchors_json, p.domains_json,
                    p.is_manual, p.first_activity_at, p.last_activity_at, p.created_at, p.updated_at,
                    COUNT(cp.chat_id) AS chat_count,
                    COALESCE(SUM(CASE WHEN cp.is_manual = 1 THEN 1 ELSE 0 END), 0) AS manual_chat_count
             FROM projects p
             LEFT JOIN chat_projects cp ON cp.project_id = p.id
             WHERE p.id = ?1
             GROUP BY p.id",
            params![project_id],
            map_project_summary_row,
        )
        .optional()?;
    Ok(row)
}

pub fn list_projects(db: &IndexDb) -> Result<Vec<ProjectSummary>, IndexError> {
    let conn = db.lock_conn()?;
    let mut stmt = conn.prepare(
        "SELECT p.id, p.name, p.kind, p.summary, p.status, p.anchors_json, p.domains_json,
                p.is_manual, p.first_activity_at, p.last_activity_at, p.created_at, p.updated_at,
                COUNT(cp.chat_id) AS chat_count,
                COALESCE(SUM(CASE WHEN cp.is_manual = 1 THEN 1 ELSE 0 END), 0) AS manual_chat_count
         FROM projects p
         LEFT JOIN chat_projects cp ON cp.project_id = p.id
         GROUP BY p.id
         ORDER BY COALESCE(p.last_activity_at, p.updated_at) DESC, p.name ASC",
    )?;
    let rows = stmt.query_map([], map_project_summary_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub fn list_project_chats(
    db: &IndexDb,
    project_id: &str,
) -> Result<Vec<ProjectChatItem>, IndexError> {
    let conn = db.lock_conn()?;
    let mut stmt = conn.prepare(
        "SELECT c.chat_id, c.title, c.custom_title, c.provider, c.created_at, c.updated_at,
                c.message_count, cp.role, cp.context_note, cp.confidence, cp.is_manual, cp.source,
                p.intent, COALESCE(p.artifacts_json, '[]')
         FROM chat_projects cp
         JOIN chats c ON c.chat_id = cp.chat_id
         LEFT JOIN chat_passports p ON p.chat_id = cp.chat_id
         WHERE cp.project_id = ?1
         ORDER BY CASE WHEN cp.role = 'primary' THEN 0 ELSE 1 END, c.created_at ASC, c.updated_at ASC",
    )?;
    let rows = stmt.query_map(params![project_id], |r| {
        let role_str: String = r.get(7)?;
        let source_str: String = r.get(11)?;
        let artifacts_json: String = r.get(13)?;
        let artifacts: Vec<String> = serde_json::from_str(&artifacts_json).unwrap_or_default();
        Ok(ProjectChatItem {
            chat_id: r.get(0)?,
            title: r.get(1)?,
            custom_title: r.get(2)?,
            provider: r.get(3)?,
            created_at: r.get(4)?,
            updated_at: r.get(5)?,
            message_count: r.get(6)?,
            role: ProjectLinkRole::from_db(&role_str),
            context_note: r.get(8)?,
            confidence: r.get(9)?,
            is_manual: r.get::<_, i64>(10)? != 0,
            source: ProjectLinkSource::from_db(&source_str),
            intent: r.get(12)?,
            artifacts,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// Returns the full multi-layer project context for a chat: its passport (with facets)
/// and all attached project/sphere/state links (primary + facets) with `context_note`.
pub fn get_chat_project_context(
    db: &IndexDb,
    chat_id: &str,
) -> Result<ChatProjectContext, IndexError> {
    let passport = get_chat_passport(db, chat_id)?;
    let conn = db.lock_conn()?;
    let mut stmt = conn.prepare(
        "SELECT cp.project_id, p.name, p.kind, p.status, cp.role, cp.context_note,
                cp.confidence, cp.is_manual, cp.source
         FROM chat_projects cp
         JOIN projects p ON p.id = cp.project_id
         WHERE cp.chat_id = ?1
         ORDER BY CASE WHEN cp.role = 'primary' THEN 0 ELSE 1 END, cp.is_manual DESC, cp.confidence DESC",
    )?;
    let rows = stmt.query_map(params![chat_id], |r| {
        let kind_str: String = r.get(2)?;
        let status_str: String = r.get(3)?;
        let role_str: String = r.get(4)?;
        let source_str: String = r.get(8)?;
        Ok(ChatProjectContextLink {
            project_id: r.get(0)?,
            project_name: r.get(1)?,
            project_kind: ProjectKind::from_db(&kind_str),
            project_status: ProjectStatus::from_db(&status_str),
            role: ProjectLinkRole::from_db(&role_str),
            context_note: r.get(5)?,
            confidence: r.get(6)?,
            is_manual: r.get::<_, i64>(7)? != 0,
            source: ProjectLinkSource::from_db(&source_str),
        })
    })?;
    let mut links = Vec::new();
    for row in rows {
        links.push(row?);
    }
    Ok(ChatProjectContext {
        chat_id: chat_id.to_string(),
        passport,
        links,
    })
}

/// Pins/links a chat to `project_id` with `is_manual = 1` and the given `role`/`context_note`.
/// When `role == ProjectLinkRole::Primary && replace_primary`, clears previous `primary` links
/// for this chat while keeping its `facet` links intact.
pub fn pin_chat_to_project(
    db: &IndexDb,
    project_id: &str,
    chat_id: &str,
    role: ProjectLinkRole,
    context_note: Option<&str>,
    replace_primary: bool,
) -> Result<ChatProjectLink, IndexError> {
    let mut conn = db.lock_conn()?;
    let tx = conn.transaction()?;

    let mut project = load_project_tx(&tx, project_id)?.ok_or_else(|| {
        IndexError::InvalidInput(format!("Project '{project_id}' not found"))
    })?;

    let chat_exists: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM chats WHERE chat_id = ?1)",
        params![chat_id],
        |r| r.get(0),
    )?;
    if !chat_exists {
        return Err(IndexError::InvalidInput(format!(
            "Chat '{chat_id}' not found"
        )));
    }

    let now = now_unix_secs();
    let note_clean = context_note
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    if role == ProjectLinkRole::Primary && replace_primary {
        tx.execute(
            "DELETE FROM chat_projects WHERE chat_id = ?1 AND project_id != ?2 AND role = 'primary'",
            params![chat_id, project_id],
        )?;
    }

    tx.execute(
        "INSERT INTO chat_projects (chat_id, project_id, role, context_note, confidence, is_manual, source, updated_at)
         VALUES (?1, ?2, ?3, ?4, 1.0, 1, 'manual', ?5)
         ON CONFLICT(chat_id, project_id) DO UPDATE SET
             role = excluded.role,
             context_note = COALESCE(excluded.context_note, chat_projects.context_note),
             confidence = 1.0,
             is_manual = 1,
             source = 'manual',
             updated_at = excluded.updated_at",
        params![chat_id, project_id, role.as_str(), note_clean, now],
    )?;

    // Pull unique artifacts from chat_passports into project anchors
    let artifacts_json_opt: Option<String> = tx
        .query_row(
            "SELECT artifacts_json FROM chat_passports WHERE chat_id = ?1",
            params![chat_id],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(aj) = artifacts_json_opt {
        let chat_artifacts: Vec<String> = serde_json::from_str(&aj).unwrap_or_default();
        if !chat_artifacts.is_empty() {
            let mut merged = project.anchors.clone();
            merged.extend(chat_artifacts);
            let deduped = dedup_strings_preserve_order(merged);
            if deduped != project.anchors {
                project.anchors = deduped;
                let new_anchors_json = serde_json::to_string(&project.anchors)?;
                tx.execute(
                    "UPDATE projects SET anchors_json = ?1, updated_at = ?2 WHERE id = ?3",
                    params![new_anchors_json, now, project_id],
                )?;
                tx.execute(
                    "DELETE FROM project_embeddings WHERE project_id = ?1",
                    params![project_id],
                )?;
            }
        }
    }

    refresh_project_activity_tx(&tx, project_id)?;
    tx.commit()?;

    Ok(ChatProjectLink {
        chat_id: chat_id.to_string(),
        project_id: project_id.to_string(),
        role,
        context_note: note_clean,
        confidence: 1.0,
        is_manual: true,
        source: ProjectLinkSource::Manual,
        updated_at: now,
    })
}

pub fn unpin_chat_from_project(
    db: &IndexDb,
    project_id: &str,
    chat_id: &str,
) -> Result<bool, IndexError> {
    let mut conn = db.lock_conn()?;
    let tx = conn.transaction()?;
    let deleted = tx.execute(
        "DELETE FROM chat_projects WHERE project_id = ?1 AND chat_id = ?2",
        params![project_id, chat_id],
    )?;
    if deleted > 0 {
        refresh_project_activity_tx(&tx, project_id)?;
    }
    tx.commit()?;
    Ok(deleted > 0)
}

/// Merges `source_id` into `target_id`: transfers chat links (preserving manual pins),
/// unions anchors and domains, updates activity bounds, and deletes `source_id`.
pub fn merge_projects(
    db: &IndexDb,
    source_id: &str,
    target_id: &str,
) -> Result<ProjectSummary, IndexError> {
    if source_id == target_id {
        return Err(IndexError::InvalidInput(
            "Cannot merge a project into itself".to_string(),
        ));
    }
    let mut conn = db.lock_conn()?;
    let tx = conn.transaction()?;

    let source = load_project_tx(&tx, source_id)?.ok_or_else(|| {
        IndexError::InvalidInput(format!("Source project '{source_id}' not found"))
    })?;
    let mut target = load_project_tx(&tx, target_id)?.ok_or_else(|| {
        IndexError::InvalidInput(format!("Target project '{target_id}' not found"))
    })?;

    let mut links_stmt = tx.prepare(
        "SELECT chat_id, role, context_note, confidence, is_manual, source, updated_at
         FROM chat_projects WHERE project_id = ?1",
    )?;
    let source_links = links_stmt
        .query_map(params![source_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, f64>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, i64>(6)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    drop(links_stmt);

    let now = now_unix_secs();
    for (chat_id, role_str, note_opt, conf, is_man, src_str, upd) in source_links {
        let existing: Option<(String, Option<String>, f64, i64, String)> = tx
            .query_row(
                "SELECT role, context_note, confidence, is_manual, source FROM chat_projects
                 WHERE chat_id = ?1 AND project_id = ?2",
                params![chat_id, target_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()?;

        match existing {
            Some((ex_role, ex_note, ex_conf, ex_man, ex_src)) => {
                let merged_man = ex_man.max(is_man);
                let merged_role = if ex_role == "primary" || role_str == "primary" {
                    "primary".to_string()
                } else {
                    "facet".to_string()
                };
                let merged_note = ex_note
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| note_opt.filter(|s| !s.trim().is_empty()));
                let merged_conf = ex_conf.max(conf);
                let merged_src = if merged_man != 0 {
                    "manual".to_string()
                } else if ex_src == "incremental" || src_str == "incremental" {
                    "incremental".to_string()
                } else {
                    "reduce".to_string()
                };
                tx.execute(
                    "UPDATE chat_projects
                     SET role = ?1, context_note = ?2, confidence = ?3, is_manual = ?4, source = ?5, updated_at = ?6
                     WHERE chat_id = ?7 AND project_id = ?8",
                    params![merged_role, merged_note, merged_conf, merged_man, merged_src, now, chat_id, target_id],
                )?;
            }
            None => {
                tx.execute(
                    "INSERT INTO chat_projects (chat_id, project_id, role, context_note, confidence, is_manual, source, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![chat_id, target_id, role_str, note_opt, conf, is_man, src_str, upd.max(now)],
                )?;
            }
        }
    }

    target.anchors = dedup_strings_preserve_order(
        target.anchors.into_iter().chain(source.anchors),
    );
    target.domains = dedup_strings_preserve_order(
        target.domains.into_iter().chain(source.domains),
    );
    target.is_manual = target.is_manual || source.is_manual;
    target.updated_at = now;

    let anchors_json = serde_json::to_string(&target.anchors)?;
    let domains_json = serde_json::to_string(&target.domains)?;

    tx.execute(
        "UPDATE projects
         SET anchors_json = ?1, domains_json = ?2, is_manual = ?3, updated_at = ?4
         WHERE id = ?5",
        params![
            anchors_json,
            domains_json,
            i64::from(target.is_manual),
            now,
            target_id,
        ],
    )?;
    tx.execute("DELETE FROM projects WHERE id = ?1", params![source_id])?;
    tx.execute(
        "DELETE FROM project_embeddings WHERE project_id = ?1",
        params![target_id],
    )?;
    refresh_project_activity_tx(&tx, target_id)?;

    tx.commit()?;
    drop(conn);
    get_project(db, target_id)?.ok_or_else(|| {
        IndexError::InvalidInput(format!("Target project '{target_id}' missing after merge"))
    })
}

pub fn list_inbox_chats(
    db: &IndexDb,
    limit: usize,
    offset: usize,
) -> Result<Vec<InboxChatItem>, IndexError> {
    let conn = db.lock_conn()?;
    let limit = limit.clamp(1, 5000) as i64;
    let offset = offset as i64;
    let mut stmt = conn.prepare(
        "SELECT c.chat_id, c.title, c.custom_title, c.provider, c.updated_at, c.message_count,
                p.intent, p.project_hint, COALESCE(p.artifacts_json, '[]'), COALESCE(p.domains_json, '[]'),
                COALESCE(p.facets_json, '[]')
         FROM chats c
         LEFT JOIN chat_passports p ON p.chat_id = c.chat_id
         WHERE NOT EXISTS (SELECT 1 FROM chat_projects cp WHERE cp.chat_id = c.chat_id)
           AND COALESCE(p.is_one_off, 0) = 0
         ORDER BY c.updated_at DESC
         LIMIT ?1 OFFSET ?2",
    )?;
    let rows = stmt.query_map(params![limit, offset], |r| {
        let artifacts_json: String = r.get(8)?;
        let domains_json: String = r.get(9)?;
        let facets_json: String = r.get(10)?;
        Ok(InboxChatItem {
            chat_id: r.get(0)?,
            title: r.get(1)?,
            custom_title: r.get(2)?,
            provider: r.get(3)?,
            updated_at: r.get(4)?,
            message_count: r.get(5)?,
            intent: r.get(6)?,
            project_hint: r.get(7)?,
            artifacts: serde_json::from_str(&artifacts_json).unwrap_or_default(),
            domains: serde_json::from_str(&domains_json).unwrap_or_default(),
            facets: serde_json::from_str(&facets_json).unwrap_or_default(),
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub fn upsert_chat_passport(db: &IndexDb, passport: &ChatPassport) -> Result<(), IndexError> {
    let mut conn = db.lock_conn()?;
    let tx = conn.transaction()?;
    let now = if passport.updated_at > 0 {
        passport.updated_at
    } else {
        now_unix_secs()
    };
    let version = if passport.passport_version > 0 {
        passport.passport_version
    } else {
        CURRENT_PASSPORT_VERSION
    };
    let artifacts = dedup_strings_preserve_order(passport.artifacts.iter().cloned());
    let domains = dedup_strings_preserve_order(passport.domains.iter().cloned());
    let continuations = dedup_strings_preserve_order(passport.continuations.iter().cloned());

    let artifacts_json = serde_json::to_string(&artifacts)?;
    let domains_json = serde_json::to_string(&domains)?;
    let continuations_json = serde_json::to_string(&continuations)?;
    let facets_json = serde_json::to_string(&passport.facets)?;

    tx.execute(
        "INSERT INTO chat_passports (
            chat_id, content_hash, passport_version, intent, project_hint,
            artifacts_json, domains_json, continuations_json, facets_json, is_one_off, updated_at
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
            passport.chat_id,
            passport.content_hash,
            version,
            passport.intent.trim(),
            passport.project_hint.as_deref().map(str::trim).filter(|s| !s.is_empty()),
            artifacts_json,
            domains_json,
            continuations_json,
            facets_json,
            i64::from(passport.is_one_off),
            now,
        ],
    )?;
    // Invalidate stale passport embedding when passport is refreshed
    tx.execute(
        "DELETE FROM chat_passport_embeddings WHERE chat_id = ?1",
        params![passport.chat_id],
    )?;
    tx.commit()?;
    Ok(())
}

pub fn get_chat_passport(
    db: &IndexDb,
    chat_id: &str,
) -> Result<Option<ChatPassport>, IndexError> {
    let conn = db.lock_conn()?;
    conn.query_row(
        "SELECT chat_id, content_hash, passport_version, intent, project_hint,
                artifacts_json, domains_json, continuations_json, facets_json, is_one_off, updated_at
         FROM chat_passports
         WHERE chat_id = ?1",
        params![chat_id],
        map_chat_passport_row,
    )
    .optional()
    .map_err(Into::into)
}

pub fn list_all_chat_passports(db: &IndexDb) -> Result<Vec<ChatPassport>, IndexError> {
    let conn = db.lock_conn()?;
    let mut stmt = conn.prepare(
        "SELECT p.chat_id, p.content_hash, p.passport_version, p.intent, p.project_hint,
                p.artifacts_json, p.domains_json, p.continuations_json, p.facets_json, p.is_one_off, p.updated_at
         FROM chat_passports p
         JOIN chats c ON c.chat_id = p.chat_id
         ORDER BY c.created_at ASC, c.updated_at ASC",
    )?;
    let rows = stmt.query_map([], map_chat_passport_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// Returns `(chat_id, content_hash, title, updated_at)` for chats that have no passport,
/// whose `content_hash` has changed, whose `passport_version < CURRENT_PASSPORT_VERSION`,
/// or all chats when `force == true`.
pub fn list_chats_needing_passport(
    db: &IndexDb,
    limit: usize,
    force: bool,
) -> Result<Vec<(String, String, String, String)>, IndexError> {
    let conn = db.lock_conn()?;
    let limit = limit.clamp(1, 5000) as i64;
    let sql = if force {
        "SELECT c.chat_id, c.content_hash, COALESCE(NULLIF(trim(c.custom_title), ''), c.title), c.updated_at
         FROM chats c
         ORDER BY c.updated_at DESC
         LIMIT ?1"
    } else {
        "SELECT c.chat_id, c.content_hash, COALESCE(NULLIF(trim(c.custom_title), ''), c.title), c.updated_at
         FROM chats c
         LEFT JOIN chat_passports p ON p.chat_id = c.chat_id
         WHERE p.chat_id IS NULL OR p.content_hash != c.content_hash OR p.passport_version < ?2
         ORDER BY c.updated_at DESC
         LIMIT ?1"
    };
    let mut stmt = conn.prepare(sql)?;
    let map_row = |r: &rusqlite::Row<'_>| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
        ))
    };
    let mut out = Vec::new();
    if force {
        let rows = stmt.query_map(params![limit], map_row)?;
        for row in rows {
            out.push(row?);
        }
    } else {
        let rows = stmt.query_map(params![limit, CURRENT_PASSPORT_VERSION], map_row)?;
        for row in rows {
            out.push(row?);
        }
    }
    Ok(out)
}

pub fn refresh_project_activity_tx(conn: &Connection, project_id: &str) -> Result<(), IndexError> {
    let mut stmt = conn.prepare(
        "SELECT c.created_at, c.updated_at
         FROM chat_projects cp
         JOIN chats c ON c.chat_id = cp.chat_id
         WHERE cp.project_id = ?1",
    )?;
    let rows = stmt.query_map(params![project_id], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;

    let mut min_ts: Option<i64> = None;
    let mut max_ts: Option<i64> = None;
    for row in rows {
        let (created, updated) = row?;
        for ts_str in [&created, &updated] {
            if let Some(ts) = parse_rfc3339_unix_secs(ts_str) {
                min_ts = Some(min_ts.map_or(ts, |m| m.min(ts)));
                max_ts = Some(max_ts.map_or(ts, |m| m.max(ts)));
            }
        }
    }

    conn.execute(
        "UPDATE projects SET first_activity_at = ?1, last_activity_at = ?2 WHERE id = ?3",
        params![min_ts, max_ts, project_id],
    )?;
    Ok(())
}

pub fn find_manual_project_for_chat(
    db: &IndexDb,
    chat_id: &str,
) -> Result<Option<String>, IndexError> {
    let conn = db.lock_conn()?;
    conn.query_row(
        "SELECT project_id FROM chat_projects WHERE chat_id = ?1 AND is_manual = 1 LIMIT 1",
        params![chat_id],
        |r| r.get(0),
    )
    .optional()
    .map_err(Into::into)
}

/// Assigns `chat_id` to `project_id` with `is_manual = 0`, preserving multi-layer links:
/// - `role == Primary`: replaces only previous auto `primary` links (leaves `facet` and `is_manual = 1` intact).
/// - `role == Facet`: upserts by `(chat_id, project_id)` without touching `primary` or other `facet` links.
/// Returns `Ok(false)` if protected by a manual pin or if chat/project does not exist.
pub fn assign_chat_to_project(
    db: &IndexDb,
    chat_id: &str,
    project_id: &str,
    confidence: f64,
    source: ProjectLinkSource,
    role: ProjectLinkRole,
    context_note: Option<&str>,
) -> Result<bool, IndexError> {
    let mut conn = db.lock_conn()?;
    let tx = conn.transaction()?;
    let proj_exists: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM projects WHERE id = ?1)",
        params![project_id],
        |r| r.get(0),
    )?;
    let chat_exists: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM chats WHERE chat_id = ?1)",
        params![chat_id],
        |r| r.get(0),
    )?;
    if !proj_exists || !chat_exists {
        return Ok(false);
    }

    let note_clean = context_note
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    match role {
        ProjectLinkRole::Primary => {
            let has_manual_primary: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM chat_projects WHERE chat_id = ?1 AND is_manual = 1 AND role = 'primary')",
                params![chat_id],
                |r| r.get(0),
            )?;
            if has_manual_primary {
                return Ok(false);
            }
            // Only replace previous auto primary links; keep facets and manual pins.
            tx.execute(
                "DELETE FROM chat_projects WHERE chat_id = ?1 AND is_manual = 0 AND role = 'primary' AND project_id != ?2",
                params![chat_id, project_id],
            )?;
        }
        ProjectLinkRole::Facet => {
            let existing_manual: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM chat_projects WHERE chat_id = ?1 AND project_id = ?2 AND is_manual = 1)",
                params![chat_id, project_id],
                |r| r.get(0),
            )?;
            if existing_manual {
                return Ok(false);
            }
        }
    }

    let now = now_unix_secs();
    tx.execute(
        "INSERT INTO chat_projects (chat_id, project_id, role, context_note, confidence, is_manual, source, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6, ?7)
         ON CONFLICT(chat_id, project_id) DO UPDATE SET
             role = CASE WHEN chat_projects.is_manual = 1 THEN chat_projects.role ELSE excluded.role END,
             context_note = COALESCE(excluded.context_note, chat_projects.context_note),
             confidence = CASE WHEN chat_projects.is_manual = 1 THEN chat_projects.confidence ELSE excluded.confidence END,
             source = CASE WHEN chat_projects.is_manual = 1 THEN chat_projects.source ELSE excluded.source END,
             updated_at = excluded.updated_at",
        params![
            chat_id,
            project_id,
            role.as_str(),
            note_clean,
            confidence.clamp(0.0, 1.0),
            source.as_str(),
            now
        ],
    )?;
    refresh_project_activity_tx(&tx, project_id)?;
    tx.commit()?;
    Ok(true)
}

/// Removes all auto-assigned (`is_manual = 0`) links and any auto-created (`is_manual = 0`)
/// projects that have no remaining links. Manual projects and manual pins are preserved.
pub fn clear_auto_project_assignments(
    db: &IndexDb,
) -> Result<ClearAutoAssignmentsReport, IndexError> {
    let mut conn = db.lock_conn()?;
    let tx = conn.transaction()?;
    let deleted_links = tx.execute("DELETE FROM chat_projects WHERE is_manual = 0", [])?;
    let deleted_projects = tx.execute(
        "DELETE FROM projects
         WHERE is_manual = 0
           AND NOT EXISTS (SELECT 1 FROM chat_projects cp WHERE cp.project_id = projects.id)",
        [],
    )?;
    let remaining_pids: Vec<String> = {
        let mut stmt = tx.prepare("SELECT id FROM projects")?;
        stmt.query_map([], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?
    };
    for pid in remaining_pids {
        refresh_project_activity_tx(&tx, &pid)?;
    }
    tx.commit()?;
    Ok(ClearAutoAssignmentsReport {
        deleted_links,
        deleted_projects,
    })
}

/// Marks `chat_id` as `is_one_off = 1` in `chat_passports` unless it has a manual project pin.
/// Returns `Ok(true)` if updated.
pub fn mark_chat_one_off(db: &IndexDb, chat_id: &str) -> Result<bool, IndexError> {
    let mut conn = db.lock_conn()?;
    let tx = conn.transaction()?;
    let has_manual_pin: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM chat_projects WHERE chat_id = ?1 AND is_manual = 1)",
        params![chat_id],
        |r| r.get(0),
    )?;
    if has_manual_pin {
        return Ok(false);
    }
    let now = now_unix_secs();
    let updated = tx.execute(
        "UPDATE chat_passports SET is_one_off = 1, updated_at = ?1 WHERE chat_id = ?2",
        params![now, chat_id],
    )?;
    if updated > 0 {
        tx.execute(
            "DELETE FROM chat_projects WHERE chat_id = ?1 AND is_manual = 0",
            params![chat_id],
        )?;
    }
    tx.commit()?;
    Ok(updated > 0)
}

/// Clears the `is_one_off` flag of `chat_id` without touching its project links.
/// Returns `Ok(true)` if the flag was set before.
pub fn clear_chat_one_off(db: &IndexDb, chat_id: &str) -> Result<bool, IndexError> {
    let conn = db.lock_conn()?;
    let updated = conn.execute(
        "UPDATE chat_passports SET is_one_off = 0, updated_at = ?1
         WHERE chat_id = ?2 AND is_one_off != 0",
        params![now_unix_secs(), chat_id],
    )?;
    Ok(updated > 0)
}

pub fn get_chat_header_for_passport(
    db: &IndexDb,
    chat_id: &str,
) -> Result<Option<(String, String, String)>, IndexError> {
    let conn = db.lock_conn()?;
    conn.query_row(
        "SELECT content_hash, COALESCE(NULLIF(trim(custom_title), ''), title), updated_at
         FROM chats WHERE chat_id = ?1",
        params![chat_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .optional()
    .map_err(Into::into)
}

pub fn load_chat_dates_map(db: &IndexDb) -> Result<HashMap<String, String>, IndexError> {
    let conn = db.lock_conn()?;
    let mut stmt = conn.prepare("SELECT chat_id, updated_at FROM chats")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let mut map = HashMap::new();
    for row in rows {
        let (cid, upd) = row?;
        map.insert(cid, upd);
    }
    Ok(map)
}

fn load_project_tx(conn: &Connection, project_id: &str) -> Result<Option<Project>, IndexError> {
    conn.query_row(
        "SELECT id, name, kind, summary, status, anchors_json, domains_json,
                is_manual, first_activity_at, last_activity_at, created_at, updated_at
         FROM projects WHERE id = ?1",
        params![project_id],
        |r| {
            let kind_str: String = r.get(2)?;
            let status_str: String = r.get(4)?;
            let anchors_json: String = r.get(5)?;
            let domains_json: String = r.get(6)?;
            Ok(Project {
                id: r.get(0)?,
                name: r.get(1)?,
                kind: ProjectKind::from_db(&kind_str),
                summary: r.get(3)?,
                status: ProjectStatus::from_db(&status_str),
                anchors: serde_json::from_str(&anchors_json).unwrap_or_default(),
                domains: serde_json::from_str(&domains_json).unwrap_or_default(),
                is_manual: r.get::<_, i64>(7)? != 0,
                first_activity_at: r.get(8)?,
                last_activity_at: r.get(9)?,
                created_at: r.get(10)?,
                updated_at: r.get(11)?,
            })
        },
    )
    .optional()
    .map_err(Into::into)
}

fn map_project_summary_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ProjectSummary> {
    let kind_str: String = r.get(2)?;
    let status_str: String = r.get(4)?;
    let anchors_json: String = r.get(5)?;
    let domains_json: String = r.get(6)?;
    Ok(ProjectSummary {
        id: r.get(0)?,
        name: r.get(1)?,
        kind: ProjectKind::from_db(&kind_str),
        summary: r.get(3)?,
        status: ProjectStatus::from_db(&status_str),
        anchors: serde_json::from_str(&anchors_json).unwrap_or_default(),
        domains: serde_json::from_str(&domains_json).unwrap_or_default(),
        is_manual: r.get::<_, i64>(7)? != 0,
        first_activity_at: r.get(8)?,
        last_activity_at: r.get(9)?,
        created_at: r.get(10)?,
        updated_at: r.get(11)?,
        chat_count: r.get(12)?,
        manual_chat_count: r.get(13)?,
    })
}

fn map_chat_passport_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ChatPassport> {
    let artifacts_json: String = r.get(5)?;
    let domains_json: String = r.get(6)?;
    let continuations_json: String = r.get(7)?;
    let facets_json: String = r.get(8)?;
    Ok(ChatPassport {
        chat_id: r.get(0)?,
        content_hash: r.get(1)?,
        passport_version: r.get(2)?,
        intent: r.get(3)?,
        project_hint: r.get(4)?,
        artifacts: serde_json::from_str(&artifacts_json).unwrap_or_default(),
        domains: serde_json::from_str(&domains_json).unwrap_or_default(),
        continuations: serde_json::from_str(&continuations_json).unwrap_or_default(),
        facets: serde_json::from_str(&facets_json).unwrap_or_default(),
        is_one_off: r.get::<_, i64>(9)? != 0,
        updated_at: r.get(10)?,
    })
}
