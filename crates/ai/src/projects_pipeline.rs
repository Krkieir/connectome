use std::collections::{HashMap, HashSet};

use connectome_index::{
    ChatPassport, CreateProjectInput, IndexDb, Project, ProjectLinkSource, ProjectStatus,
    ProjectSummary, UpdateProjectInput, assign_chat_to_project, compute_entity_idf,
    cosine_similarity, create_project, dedup_strings_preserve_order, find_manual_project_for_chat,
    get_chat_header_for_passport, get_chat_passport, list_all_chat_passports,
    list_chats_needing_passport, list_pending_passport_embedding_chats,
    list_pending_project_embeddings, list_projects, load_active_messages_for_ai,
    load_all_chat_passport_embeddings, load_all_project_embeddings, load_chat_dates_map,
    mark_chat_one_off, merge_projects, now_unix_secs, parse_rfc3339_unix_secs, temporal_burst,
    update_project, upsert_chat_passport, upsert_chat_passport_embedding, upsert_project_embedding,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{AiConfig, AiError, ChatMessage, EmbeddingConfig, LlmClient, LlmRequest};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractPassportsReport {
    pub processed: usize,
    pub skipped: usize,
    pub errors: usize,
    pub total_pending: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SynthesizeProjectsRequest {
    #[serde(default = "default_batch_size")]
    pub batch_size: usize,
}

fn default_batch_size() -> usize {
    60
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProposedNewProject {
    pub temp_id: String,
    pub name: String,
    pub summary: String,
    #[serde(default)]
    pub status: ProjectStatus,
    #[serde(default)]
    pub anchors: Vec<String>,
    #[serde(default)]
    pub domains: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProposedProjectUpdate {
    pub project_id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub add_anchors: Vec<String>,
    #[serde(default)]
    pub add_domains: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProposedChatAssignment {
    pub chat_id: String,
    /// Either an existing `projects.id` or a `temp_id` from `new_projects`.
    pub project_ref: String,
    #[serde(default = "default_confidence")]
    pub confidence: f64,
    #[serde(default)]
    pub reason: Option<String>,
}

fn default_confidence() -> f64 {
    0.85
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProposedProjectMerge {
    pub source_project_id: String,
    pub target_project_id: String,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct ProjectSynthesisPreview {
    #[serde(default)]
    pub new_projects: Vec<ProposedNewProject>,
    #[serde(default)]
    pub project_updates: Vec<ProposedProjectUpdate>,
    #[serde(default)]
    pub chat_assignments: Vec<ProposedChatAssignment>,
    #[serde(default)]
    pub merge_suggestions: Vec<ProposedProjectMerge>,
    #[serde(default)]
    pub one_off_chat_ids: Vec<String>,
    #[serde(default)]
    pub model: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApplySynthesisRequest {
    pub plan: ProjectSynthesisPreview,
    #[serde(default)]
    pub apply_merges: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct ApplySynthesisReport {
    pub created_projects: Vec<Project>,
    pub updated_projects: usize,
    pub assigned_chats: usize,
    pub skipped_manual_chats: usize,
    pub skipped_manual_projects: usize,
    pub marked_one_off: usize,
    pub merged_projects: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum RouteDecision {
    AutoAssigned,
    LlmMatched,
    Inbox,
    OneOff,
    PreservedManual,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RouteChatResult {
    pub chat_id: String,
    pub assigned_project_id: Option<String>,
    pub confidence: f64,
    pub decision: RouteDecision,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProjectCandidateScore {
    pub project_id: String,
    pub project_name: String,
    pub score: f64,
    pub emb_sim: f64,
    pub anchor_score: f64,
    pub temporal_score: f64,
}

/// Pass 1 (Map): extracts compact `ChatPassport`s for chats without a passport or with a changed `content_hash`.
pub async fn extract_chat_passports<F>(
    config: &AiConfig,
    db: &IndexDb,
    mut on_progress: F,
) -> Result<ExtractPassportsReport, AiError>
where
    F: FnMut(usize, usize) + Send,
{
    let (profile, model) = config.resolve_fast_target()?;
    let client = LlmClient::new(profile.clone())?;

    let pending = list_chats_needing_passport(db, 5000)?;
    let total_pending = pending.len();
    let mut processed = 0usize;
    let mut skipped = 0usize;
    let mut errors = 0usize;

    on_progress(0, total_pending);

    for (chat_id, content_hash, title, _updated_at) in pending {
        let messages = load_active_messages_for_ai(db, &chat_id)?;
        if messages.is_empty() {
            skipped += 1;
            on_progress(processed + skipped + errors, total_pending);
            continue;
        }

        let transcript = build_compact_transcript(&title, &messages);
        let req = LlmRequest {
            model: model.clone(),
            messages: vec![
                ChatMessage {
                    role: "system".to_string(),
                    content: PASSPORT_SYSTEM_PROMPT.to_string(),
                },
                ChatMessage {
                    role: "user".to_string(),
                    content: transcript,
                },
            ],
            temperature: Some(0.1),
            max_tokens: Some(260),
            json_mode: true,
        };

        match client.complete(&req).await {
            Ok(resp) => match parse_passport_json(&chat_id, &content_hash, &resp.content) {
                Ok(passport) => {
                    upsert_chat_passport(db, &passport)?;
                    processed += 1;
                }
                Err(err) => {
                    tracing::warn!(chat_id = %chat_id, "Failed to parse passport JSON: {err}");
                    errors += 1;
                }
            },
            Err(err) => {
                tracing::warn!(chat_id = %chat_id, "LLM error extracting passport: {err}");
                errors += 1;
            }
        }
        on_progress(processed + skipped + errors, total_pending);
    }

    // Best-effort refresh of passport & project embeddings if embeddings are enabled
    if let Err(err) = refresh_passport_and_project_embeddings(config, db).await {
        tracing::debug!("Skipping passport embedding refresh: {err}");
    }

    Ok(ExtractPassportsReport {
        processed,
        skipped,
        errors,
        total_pending,
    })
}

/// Pass 2 (Reduce): synthesizes global projects and chat-to-project assignments in preview mode
/// without mutating the database. Handles large archives via hierarchical batch folding.
pub async fn preview_project_synthesis(
    config: &AiConfig,
    db: &IndexDb,
    req: &SynthesizeProjectsRequest,
) -> Result<ProjectSynthesisPreview, AiError> {
    let (profile, model) = config.resolve_chat_target()?;
    let client = LlmClient::new(profile.clone())?;

    let passports = list_all_chat_passports(db)?;
    if passports.is_empty() {
        return Ok(ProjectSynthesisPreview {
            model,
            ..Default::default()
        });
    }

    let existing_projects = list_projects(db)?;
    let chat_dates = load_chat_dates_map(db)?;
    let batch_size = req.batch_size.clamp(10, 120);

    let mut accumulated = ProjectSynthesisPreview {
        model: model.clone(),
        ..Default::default()
    };

    for chunk in passports.chunks(batch_size) {
        let user_prompt = build_reduce_prompt(chunk, &chat_dates, &existing_projects, &accumulated);
        let llm_req = LlmRequest {
            model: model.clone(),
            messages: vec![
                ChatMessage {
                    role: "system".to_string(),
                    content: REDUCE_SYSTEM_PROMPT.to_string(),
                },
                ChatMessage {
                    role: "user".to_string(),
                    content: user_prompt,
                },
            ],
            temperature: Some(0.15),
            max_tokens: Some(4096),
            json_mode: true,
        };
        let resp = client.complete(&llm_req).await?;
        let batch_preview = parse_synthesis_preview_json(&resp.content, &model)?;
        merge_preview_batches(&mut accumulated, batch_preview);
    }

    Ok(accumulated)
}

/// Applies a `ProjectSynthesisPreview` plan to SQLite, strictly preserving `is_manual = 1`
/// on both projects and chat-to-project pins.
pub fn apply_project_synthesis(
    db: &IndexDb,
    req: &ApplySynthesisRequest,
) -> Result<ApplySynthesisReport, AiError> {
    let mut report = ApplySynthesisReport::default();
    let mut temp_to_real: HashMap<String, String> = HashMap::new();
    let mut touched_projects: HashSet<String> = HashSet::new();

    // 1. Create proposed new projects (is_manual = false)
    for np in &req.plan.new_projects {
        if np.name.trim().is_empty() {
            continue;
        }
        let created = create_project(
            db,
            &CreateProjectInput {
                id: None,
                name: np.name.clone(),
                summary: np.summary.clone(),
                status: np.status,
                anchors: np.anchors.clone(),
                domains: np.domains.clone(),
                is_manual: false,
            },
        )?;
        temp_to_real.insert(np.temp_id.clone(), created.id.clone());
        touched_projects.insert(created.id.clone());
        report.created_projects.push(created);
    }

    // 2. Apply project updates (never overwrite name/summary of manual projects)
    let existing_map: HashMap<String, ProjectSummary> = list_projects(db)?
        .into_iter()
        .map(|p| (p.id.clone(), p))
        .collect();

    for upd in &req.plan.project_updates {
        let Some(existing) = existing_map.get(&upd.project_id) else {
            continue;
        };
        let mut merged_anchors = existing.anchors.clone();
        merged_anchors.extend(upd.add_anchors.iter().cloned());
        let merged_anchors = dedup_strings_preserve_order(merged_anchors);

        let mut merged_domains = existing.domains.clone();
        merged_domains.extend(upd.add_domains.iter().cloned());
        let merged_domains = dedup_strings_preserve_order(merged_domains);

        if existing.is_manual {
            report.skipped_manual_projects += 1;
            if merged_anchors != existing.anchors || merged_domains != existing.domains {
                update_project(
                    db,
                    &upd.project_id,
                    &UpdateProjectInput {
                        anchors: Some(merged_anchors),
                        domains: Some(merged_domains),
                        ..Default::default()
                    },
                )?;
                touched_projects.insert(upd.project_id.clone());
            }
        } else {
            update_project(
                db,
                &upd.project_id,
                &UpdateProjectInput {
                    name: upd.name.clone(),
                    summary: upd.summary.clone(),
                    anchors: Some(merged_anchors),
                    domains: Some(merged_domains),
                    is_manual: Some(false),
                    ..Default::default()
                },
            )?;
            report.updated_projects += 1;
            touched_projects.insert(upd.project_id.clone());
        }
    }

    // 3. Apply chat assignments, strictly respecting is_manual = 1
    for assign in &req.plan.chat_assignments {
        let resolved_project_id = temp_to_real
            .get(&assign.project_ref)
            .cloned()
            .unwrap_or_else(|| assign.project_ref.clone());

        if find_manual_project_for_chat(db, &assign.chat_id)?.is_some() {
            report.skipped_manual_chats += 1;
            continue;
        }
        if assign_chat_to_project(
            db,
            &assign.chat_id,
            &resolved_project_id,
            assign.confidence,
            ProjectLinkSource::Reduce,
        )? {
            report.assigned_chats += 1;
        }
    }

    // 4. Mark one-off chats (only if they don't have manual pins)
    for chat_id in &req.plan.one_off_chat_ids {
        if find_manual_project_for_chat(db, chat_id)?.is_some() {
            report.skipped_manual_chats += 1;
            continue;
        }
        if mark_chat_one_off(db, chat_id)? {
            report.marked_one_off += 1;
        }
    }
    let _ = touched_projects;

    // 5. Optional merge suggestions
    if req.apply_merges {
        for m in &req.plan.merge_suggestions {
            if m.source_project_id != m.target_project_id
                && merge_projects(db, &m.source_project_id, &m.target_project_id).is_ok()
            {
                report.merged_projects += 1;
            }
        }
    }

    Ok(report)
}

/// Incrementally routes a single chat to an existing project (or Inbox / OneOff).
/// Respects existing `is_manual = 1` pins.
pub async fn route_chat_to_project(
    config: &AiConfig,
    db: &IndexDb,
    chat_id: &str,
) -> Result<RouteChatResult, AiError> {
    // Respect manual pin
    if let Some(manual_pid) = find_manual_project_for_chat(db, chat_id)? {
        return Ok(RouteChatResult {
            chat_id: chat_id.to_string(),
            assigned_project_id: Some(manual_pid),
            confidence: 1.0,
            decision: RouteDecision::PreservedManual,
            reason: "Chat has a manual project pin".to_string(),
        });
    }

    // Ensure passport exists for chat
    let passport = match get_chat_passport(db, chat_id)? {
        Some(p) => p,
        None => extract_single_passport(config, db, chat_id).await?,
    };

    if passport.is_one_off {
        return Ok(RouteChatResult {
            chat_id: chat_id.to_string(),
            assigned_project_id: None,
            confidence: 1.0,
            decision: RouteDecision::OneOff,
            reason: "Passport marked as one-off".to_string(),
        });
    }

    let projects = list_projects(db)?;
    if projects.is_empty() {
        return Ok(RouteChatResult {
            chat_id: chat_id.to_string(),
            assigned_project_id: None,
            confidence: 0.0,
            decision: RouteDecision::Inbox,
            reason: "No existing projects yet".to_string(),
        });
    }

    let chat_ts = load_chat_dates_map(db)?
        .get(chat_id)
        .and_then(|s| parse_rfc3339_unix_secs(s));
    let chat_embs = load_all_chat_passport_embeddings(db, None)?;
    let proj_embs = load_all_project_embeddings(db, None)?;

    let candidates = score_chat_against_projects(
        &passport,
        chat_ts,
        chat_embs.get(chat_id).map(|v| v.as_slice()),
        &projects,
        &proj_embs,
    );

    let Some(top) = candidates.first() else {
        return Ok(RouteChatResult {
            chat_id: chat_id.to_string(),
            assigned_project_id: None,
            confidence: 0.0,
            decision: RouteDecision::Inbox,
            reason: "No candidate projects".to_string(),
        });
    };
    let second_score = candidates.get(1).map(|c| c.score).unwrap_or(0.0);

    // High confidence auto-assign
    if top.score >= 0.72 && (top.score - second_score) >= 0.12 {
        assign_chat_to_project(
            db,
            chat_id,
            &top.project_id,
            top.score,
            ProjectLinkSource::Incremental,
        )?;
        return Ok(RouteChatResult {
            chat_id: chat_id.to_string(),
            assigned_project_id: Some(top.project_id.clone()),
            confidence: top.score,
            decision: RouteDecision::AutoAssigned,
            reason: format!("High-confidence local match ({:.2})", top.score),
        });
    }

    // Borderline zone: fast LLM matching against top-5 candidates
    if top.score >= 0.30
        && let Ok((profile, model)) = config.resolve_fast_target()
        && let Ok(client) = LlmClient::new(profile.clone())
    {
        let top5: Vec<&ProjectCandidateScore> = candidates.iter().take(5).collect();
        let prompt = build_route_llm_prompt(&passport, &top5, &projects);
        let llm_req = LlmRequest {
            model,
            messages: vec![
                ChatMessage {
                    role: "system".to_string(),
                    content: ROUTE_SYSTEM_PROMPT.to_string(),
                },
                ChatMessage {
                    role: "user".to_string(),
                    content: prompt,
                },
            ],
            temperature: Some(0.1),
            max_tokens: Some(150),
            json_mode: true,
        };
        if let Ok(resp) = client.complete(&llm_req).await
            && let Some(val) = parse_json_lenient(&resp.content)
        {
            let pid_opt = val
                .get("project_id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty() && *s != "null" && *s != "none");
            let reason = val
                .get("reason")
                .and_then(|v| v.as_str())
                .unwrap_or("LLM borderline match")
                .to_string();
            let is_one_off = val
                .get("is_one_off")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);

            if let Some(pid) = pid_opt
                && projects.iter().any(|p| p.id == pid)
            {
                let conf = val
                    .get("confidence")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.75)
                    .clamp(0.0, 1.0);
                assign_chat_to_project(db, chat_id, pid, conf, ProjectLinkSource::Incremental)?;
                return Ok(RouteChatResult {
                    chat_id: chat_id.to_string(),
                    assigned_project_id: Some(pid.to_string()),
                    confidence: conf,
                    decision: RouteDecision::LlmMatched,
                    reason,
                });
            } else if is_one_off {
                mark_chat_one_off(db, chat_id)?;
                return Ok(RouteChatResult {
                    chat_id: chat_id.to_string(),
                    assigned_project_id: None,
                    confidence: 0.8,
                    decision: RouteDecision::OneOff,
                    reason,
                });
            }
        }
    }

    Ok(RouteChatResult {
        chat_id: chat_id.to_string(),
        assigned_project_id: None,
        confidence: top.score,
        decision: RouteDecision::Inbox,
        reason: format!("Low match ({:.2}), left in Inbox", top.score),
    })
}

/// Scores a `ChatPassport` against all existing projects using embedding cosine similarity
/// (or lexical overlap fallback), IDF-weighted anchor overlap, and temporal proximity.
pub fn score_chat_against_projects(
    passport: &ChatPassport,
    chat_ts: Option<i64>,
    chat_emb: Option<&[f32]>,
    projects: &[ProjectSummary],
    proj_embs: &HashMap<String, Vec<f32>>,
) -> Vec<ProjectCandidateScore> {
    let mut all_sets: Vec<HashSet<String>> = projects
        .iter()
        .map(|p| {
            p.anchors
                .iter()
                .map(|s| s.trim().to_lowercase())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .collect();
    let chat_arts: HashSet<String> = passport
        .artifacts
        .iter()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    all_sets.push(chat_arts.clone());
    let idf = compute_entity_idf(&all_sets);

    let chat_tokens = tokenize_simple(&format!(
        "{} {} {}",
        passport.intent,
        passport.project_hint.as_deref().unwrap_or(""),
        passport.artifacts.join(" ")
    ));

    let mut out = Vec::with_capacity(projects.len());
    for proj in projects {
        let proj_arts: HashSet<String> = proj
            .anchors
            .iter()
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
            .collect();

        let idf_sum: f64 = chat_arts
            .intersection(&proj_arts)
            .map(|a| idf.get(a).copied().unwrap_or(0.05))
            .sum();
        let anchor_score = if idf_sum > 0.0 {
            1.0 - (-0.40 * idf_sum).exp()
        } else {
            0.0
        };

        let emb_sim = match (chat_emb, proj_embs.get(&proj.id)) {
            (Some(ce), Some(pe)) => (cosine_similarity(ce, pe) as f64).clamp(0.0, 1.0),
            _ => {
                let proj_tokens = tokenize_simple(&format!(
                    "{} {} {}",
                    proj.name,
                    proj.summary,
                    proj.anchors.join(" ")
                ));
                jaccard_tokens(&chat_tokens, &proj_tokens)
            }
        };

        let hint_boost = passport
            .project_hint
            .as_deref()
            .map(|h| {
                let hl = h.trim().to_lowercase();
                let pl = proj.name.trim().to_lowercase();
                if !hl.is_empty() && (pl.contains(&hl) || hl.contains(&pl)) {
                    0.20
                } else {
                    0.0
                }
            })
            .unwrap_or(0.0);

        let has_bridge = anchor_score > 0.05 || emb_sim > 0.15 || hint_boost > 0.0;
        let temporal_score = if has_bridge {
            0.15 * temporal_burst(chat_ts, proj.last_activity_at, 7.0)
        } else {
            0.0
        };

        let score = (0.45 * emb_sim + 0.40 * anchor_score + hint_boost + temporal_score).min(1.0);
        out.push(ProjectCandidateScore {
            project_id: proj.id.clone(),
            project_name: proj.name.clone(),
            score,
            emb_sim,
            anchor_score,
            temporal_score,
        });
    }

    out.sort_by(|a, b| b.score.total_cmp(&a.score));
    out
}

pub async fn refresh_passport_and_project_embeddings(
    config: &AiConfig,
    db: &IndexDb,
) -> Result<(), AiError> {
    let EmbeddingConfig::Http { profile_id, model } = &config.roles.embeddings else {
        return Ok(());
    };
    let profile = config
        .profiles
        .iter()
        .find(|p| &p.id == profile_id)
        .ok_or_else(|| AiError::Config(format!("Embedding profile not found: {profile_id}")))?
        .clone();
    let client = LlmClient::new(profile)?;

    loop {
        let pending = list_pending_passport_embedding_chats(db, model, 32)?;
        if pending.is_empty() {
            break;
        }
        let texts: Vec<&str> = pending.iter().map(|(_, _, t)| t.as_str()).collect();
        let vecs = client.embed(model, &texts).await?;
        for ((chat_id, content_hash, _), vec) in pending.into_iter().zip(vecs) {
            upsert_chat_passport_embedding(db, &chat_id, model, &content_hash, &vec)?;
        }
    }

    let pending_projs = list_pending_project_embeddings(db, model)?;
    for chunk in pending_projs.chunks(32) {
        let texts: Vec<&str> = chunk.iter().map(|(_, _, t)| t.as_str()).collect();
        let vecs = client.embed(model, &texts).await?;
        for ((project_id, passport_hash, _), vec) in chunk.iter().zip(vecs) {
            upsert_project_embedding(db, project_id, model, passport_hash, &vec)?;
        }
    }

    Ok(())
}

/// Parses the strict JSON output of Pass 1 (Map) into a `ChatPassport`.
pub fn parse_passport_json(
    chat_id: &str,
    content_hash: &str,
    raw: &str,
) -> Result<ChatPassport, AiError> {
    let val = parse_json_lenient(raw)
        .ok_or_else(|| AiError::Config("Model did not return valid passport JSON".into()))?;
    let intent = val
        .get("intent")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AiError::Config("Passport JSON missing non-empty 'intent'".into()))?
        .to_string();
    let project_hint = val
        .get("project_hint")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "null")
        .map(ToString::to_string);

    Ok(ChatPassport {
        chat_id: chat_id.to_string(),
        content_hash: content_hash.to_string(),
        intent,
        project_hint,
        artifacts: parse_str_array(val.get("artifacts")),
        domains: parse_str_array(val.get("domains")),
        continuations: parse_str_array(val.get("continuations")),
        is_one_off: val
            .get("is_one_off")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        updated_at: now_unix_secs(),
    })
}

/// Parses the JSON output of Pass 2 (Reduce) into a `ProjectSynthesisPreview`.
pub fn parse_synthesis_preview_json(
    raw: &str,
    model: &str,
) -> Result<ProjectSynthesisPreview, AiError> {
    let val = parse_json_lenient(raw)
        .ok_or_else(|| AiError::Config("Model did not return valid synthesis JSON".into()))?;
    let mut preview: ProjectSynthesisPreview = serde_json::from_value(val)?;
    preview.model = model.to_string();
    Ok(preview)
}

async fn extract_single_passport(
    config: &AiConfig,
    db: &IndexDb,
    chat_id: &str,
) -> Result<ChatPassport, AiError> {
    let (content_hash, title, _updated_at) = get_chat_header_for_passport(db, chat_id)?
        .ok_or_else(|| AiError::Config(format!("Chat '{chat_id}' not found")))?;
    let messages = load_active_messages_for_ai(db, chat_id)?;
    let transcript = build_compact_transcript(&title, &messages);
    let (profile, model) = config.resolve_fast_target()?;
    let client = LlmClient::new(profile.clone())?;
    let req = LlmRequest {
        model,
        messages: vec![
            ChatMessage {
                role: "system".to_string(),
                content: PASSPORT_SYSTEM_PROMPT.to_string(),
            },
            ChatMessage {
                role: "user".to_string(),
                content: transcript,
            },
        ],
        temperature: Some(0.1),
        max_tokens: Some(260),
        json_mode: true,
    };
    let resp = client.complete(&req).await?;
    let passport = parse_passport_json(chat_id, &content_hash, &resp.content)?;
    upsert_chat_passport(db, &passport)?;
    Ok(passport)
}

fn build_compact_transcript(
    title: &str,
    messages: &[connectome_index::AiChatMessageRow],
) -> String {
    let mut buf = format!("Title: {title}\n");
    for msg in messages.iter().take(6) {
        let snippet: String = msg.content_md.chars().take(450).collect();
        buf.push_str(&format!("[{}]: {}\n", msg.role, snippet));
    }
    if messages.len() > 6
        && let Some(last) = messages.last()
    {
        let snippet: String = last.content_md.chars().take(450).collect();
        buf.push_str(&format!("...[{}]: {}\n", last.role, snippet));
    }
    buf
}

fn build_reduce_prompt(
    batch: &[ChatPassport],
    chat_dates: &HashMap<String, String>,
    existing_projects: &[ProjectSummary],
    accumulated: &ProjectSynthesisPreview,
) -> String {
    let mut out = String::from("Existing confirmed projects:\n");
    for p in existing_projects {
        out.push_str(&format!(
            "- id={} | name={} | status={} | anchors={:?} | summary={}\n",
            p.id, p.name, p.status.as_str(), p.anchors, p.summary
        ));
    }
    if !accumulated.new_projects.is_empty() {
        out.push_str("\nProposed projects from previous batches:\n");
        for p in &accumulated.new_projects {
            out.push_str(&format!(
                "- temp_id={} | name={} | anchors={:?} | summary={}\n",
                p.temp_id, p.name, p.anchors, p.summary
            ));
        }
    }
    out.push_str("\nChat passports batch:\n");
    for cp in batch {
        let date = chat_dates.get(&cp.chat_id).map(|s| s.as_str()).unwrap_or("");
        out.push_str(&format!(
            "- chat_id={} | date={} | intent={} | hint={:?} | artifacts={:?} | domains={:?} | one_off={}\n",
            cp.chat_id, date, cp.intent, cp.project_hint, cp.artifacts, cp.domains, cp.is_one_off
        ));
    }
    out
}

fn build_route_llm_prompt(
    passport: &ChatPassport,
    top5: &[&ProjectCandidateScore],
    projects: &[ProjectSummary],
) -> String {
    let proj_map: HashMap<&str, &ProjectSummary> =
        projects.iter().map(|p| (p.id.as_str(), p)).collect();
    let mut out = format!(
        "New chat passport:\nintent={}\nhint={:?}\nartifacts={:?}\ndomains={:?}\n\nCandidate projects:\n",
        passport.intent, passport.project_hint, passport.artifacts, passport.domains
    );
    for c in top5 {
        if let Some(p) = proj_map.get(c.project_id.as_str()) {
            out.push_str(&format!(
                "- id={} | name={} | score={:.2} | anchors={:?} | summary={}\n",
                p.id, p.name, c.score, p.anchors, p.summary
            ));
        }
    }
    out
}

fn merge_preview_batches(acc: &mut ProjectSynthesisPreview, next: ProjectSynthesisPreview) {
    let mut existing_temp_ids: HashSet<String> =
        acc.new_projects.iter().map(|p| p.temp_id.clone()).collect();
    for np in next.new_projects {
        if existing_temp_ids.insert(np.temp_id.clone()) {
            acc.new_projects.push(np);
        }
    }
    acc.project_updates.extend(next.project_updates);
    acc.chat_assignments.extend(next.chat_assignments);
    acc.merge_suggestions.extend(next.merge_suggestions);
    for cid in next.one_off_chat_ids {
        if !acc.one_off_chat_ids.contains(&cid) {
            acc.one_off_chat_ids.push(cid);
        }
    }
}

fn parse_str_array(val: Option<&Value>) -> Vec<String> {
    val.and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(str::trim))
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn parse_json_lenient(raw: &str) -> Option<Value> {
    let trimmed = raw.trim();
    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        return Some(v);
    }
    if let Some(start) = trimmed.find('{')
        && let Some(end) = trimmed.rfind('}')
        && end >= start
    {
        return serde_json::from_str::<Value>(&trimmed[start..=end]).ok();
    }
    None
}

fn tokenize_simple(text: &str) -> HashSet<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| s.chars().count() >= 2)
        .map(ToString::to_string)
        .collect()
}

fn jaccard_tokens(a: &HashSet<String>, b: &HashSet<String>) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let inter = a.intersection(b).count() as f64;
    let union = a.union(b).count() as f64;
    if union <= 0.0 { 0.0 } else { inter / union }
}

const PASSPORT_SYSTEM_PROMPT: &str = r#"You extract a compact structured passport for a chat transcript.
Return ONLY valid JSON (no markdown, no commentary) with keys:
{
  "intent": "1 short sentence describing what problem was solved",
  "project_hint": "project/initiative name if obvious, or null",
  "artifacts": ["repo names, crate names, file paths, hardware boards, custom terms"],
  "domains": ["broad topics like rust, linux, css, math"],
  "continuations": ["unique IDs, URLs, file paths, or explicit references to past decisions"],
  "is_one_off": false
}"#;

const REDUCE_SYSTEM_PROMPT: &str = r#"You synthesize global projects from chat passports.
Rules:
1. Identify distinct global projects (even 2-3 chats if it's a clear dedicated initiative).
2. Attach single or cross-disciplinary chats to the right project by meaning, anchors, and chronology.
3. Separate one-off/reference questions into one_off_chat_ids.
4. Reuse existing project IDs or proposed temp_ids when chats belong to them.
Return ONLY valid JSON matching:
{
  "new_projects": [{"temp_id": "new_1", "name": "...", "summary": "3-5 sentences", "status": "active", "anchors": [], "domains": []}],
  "project_updates": [{"project_id": "...", "name": null, "summary": null, "add_anchors": [], "add_domains": []}],
  "chat_assignments": [{"chat_id": "...", "project_ref": "existing_id_or_temp_id", "confidence": 0.9, "reason": "..."}],
  "merge_suggestions": [{"source_project_id": "...", "target_project_id": "...", "reason": "..."}],
  "one_off_chat_ids": ["..."]
}"#;

const ROUTE_SYSTEM_PROMPT: &str = r#"Match a chat passport to one of the candidate projects, or mark as inbox/one-off.
Return ONLY valid JSON:
{"project_id": "candidate_id_or_null", "confidence": 0.0, "is_one_off": false, "reason": "short reason"}"#;
