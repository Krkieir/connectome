use std::convert::Infallible;
use std::path::PathBuf;
use std::time::Duration;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::http::{HeaderValue, StatusCode};
use axum::response::Response;
use axum::response::sse::{Event, KeepAlive, Sse};
use connectome_core::{MarkdownExportOptions, ProjectExportMeta, export_project_to_obsidian_zip};
use connectome_ai::{
    AiConfig, ApplySynthesisReport, ApplySynthesisRequest, ProjectSynthesisPreview,
    RouteChatResult, SynthesizeProjectsRequest, apply_project_synthesis, extract_chat_passports,
    preview_project_synthesis, route_chat_to_project,
};
use connectome_index::{
    ChatProjectContext, ChatProjectLink, CreateProjectInput, InboxChatItem, Project,
    ProjectChatItem, ProjectLinkRole, ProjectSummary, UpdateProjectInput, create_project,
    delete_project, export_all_contours_to_archive, export_contours_after_removals, export_chat_passport_and_links_to_archive,
    export_project_to_archive, get_chat_project_context, get_project, list_inbox_chats,
    list_project_chats, list_projects, merge_projects, pin_chat_to_project,
    remove_project_from_archive, unpin_chat_from_project, update_project,
};
use futures_util::stream::Stream;
use serde::Deserialize;
use tokio::sync::mpsc;

use crate::routes::api::{ApiErrorBody, ApiResult, api_err};
use crate::state::AppState;

fn ai_config_path(cache_dir: &std::path::Path) -> PathBuf {
    cache_dir.join("ai_config.json")
}

async fn load_ai_config(state: &AppState) -> Result<AiConfig, (StatusCode, Json<ApiErrorBody>)> {
    let path = {
        let rt = state.runtime.read().await;
        ai_config_path(&rt.local_cache_dir)
    };
    AiConfig::load_or_default(&path)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

#[derive(Debug, Deserialize)]
pub struct InboxQuery {
    pub limit: Option<usize>,
    pub offset: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct MergeProjectsRequest {
    pub source_id: String,
    pub target_id: String,
}

#[derive(Debug, serde::Serialize)]
pub struct ProjectDetailResponse {
    pub project: ProjectSummary,
    pub chats: Vec<ProjectChatItem>,
}

#[derive(Debug, serde::Serialize)]
pub struct DeleteProjectResponse {
    pub deleted: bool,
}

pub async fn list_projects_route(State(state): State<AppState>) -> ApiResult<Vec<ProjectSummary>> {
    let db = state.runtime.read().await.db.clone();
    let projects = tokio::task::spawn_blocking(move || list_projects(&db))
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(projects))
}

pub async fn get_project_route(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<ProjectDetailResponse> {
    let db = state.runtime.read().await.db.clone();
    let res = tokio::task::spawn_blocking(move || -> Result<Option<ProjectDetailResponse>, connectome_index::IndexError> {
        let Some(project) = get_project(&db, &id)? else {
            return Ok(None);
        };
        let chats = list_project_chats(&db, &id)?;
        Ok(Some(ProjectDetailResponse { project, chats }))
    })
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    match res {
        Some(detail) => Ok(Json(detail)),
        None => Err(api_err(StatusCode::NOT_FOUND, "Project not found")),
    }
}

pub async fn list_project_chats_route(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Vec<ProjectChatItem>> {
    let db = state.runtime.read().await.db.clone();
    let chats = tokio::task::spawn_blocking(move || list_project_chats(&db, &id))
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(chats))
}

pub async fn create_project_route(
    State(state): State<AppState>,
    Json(input): Json<CreateProjectInput>,
) -> ApiResult<Project> {
    let (db, store) = {
        let rt = state.runtime.read().await;
        (rt.db.clone(), rt.store.clone())
    };
    let proj = tokio::task::spawn_blocking(move || {
        let p = create_project(&db, &input)?;
        if let Some(ref s) = store {
            let _ = export_project_to_archive(&db, s, &p.id);
        }
        Ok::<_, connectome_index::IndexError>(p)
    })
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(proj))
}

pub async fn update_project_route(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<UpdateProjectInput>,
) -> ApiResult<Project> {
    let (db, store) = {
        let rt = state.runtime.read().await;
        (rt.db.clone(), rt.store.clone())
    };
    let proj = tokio::task::spawn_blocking(move || {
        let p = update_project(&db, &id, &input)?;
        if let Some(ref s) = store {
            let _ = export_project_to_archive(&db, s, &p.id);
        }
        Ok::<_, connectome_index::IndexError>(p)
    })
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(proj))
}

pub async fn delete_project_route(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<DeleteProjectResponse> {
    let (db, store) = {
        let rt = state.runtime.read().await;
        (rt.db.clone(), rt.store.clone())
    };
    let deleted = tokio::task::spawn_blocking(move || {
        let ok = delete_project(&db, &id)?;
        if ok && let Some(ref s) = store {
            let _ = remove_project_from_archive(s, &id);
            let _ = export_all_contours_to_archive(&db, s);
        }
        Ok::<_, connectome_index::IndexError>(ok)
    })
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(DeleteProjectResponse { deleted }))
}

pub async fn merge_projects_route(
    State(state): State<AppState>,
    Json(req): Json<MergeProjectsRequest>,
) -> ApiResult<ProjectSummary> {
    let (db, store) = {
        let rt = state.runtime.read().await;
        (rt.db.clone(), rt.store.clone())
    };
    let merged = tokio::task::spawn_blocking(move || {
        let m = merge_projects(&db, &req.source_id, &req.target_id)?;
        if let Some(ref s) = store {
            let _ = remove_project_from_archive(s, &req.source_id);
            let _ = export_all_contours_to_archive(&db, s);
        }
        Ok::<_, connectome_index::IndexError>(m)
    })
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(merged))
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize, Default)]
pub struct PinChatRequest {
    #[serde(default)]
    pub role: ProjectLinkRole,
    #[serde(default)]
    pub context_note: Option<String>,
    #[serde(default = "default_true")]
    pub replace_primary: bool,
}

#[derive(Debug, Deserialize, Default)]
pub struct ExtractPassportsRequest {
    #[serde(default)]
    pub force: bool,
}

pub async fn get_chat_project_context_route(
    State(state): State<AppState>,
    Path(chat_id): Path<String>,
) -> ApiResult<ChatProjectContext> {
    let db = state.runtime.read().await.db.clone();
    let ctx = tokio::task::spawn_blocking(move || get_chat_project_context(&db, &chat_id))
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(ctx))
}

pub async fn pin_chat_to_project_route(
    State(state): State<AppState>,
    Path((id, chat_id)): Path<(String, String)>,
    body: Option<Json<PinChatRequest>>,
) -> ApiResult<ChatProjectLink> {
    let req = body.map(|Json(r)| r).unwrap_or_else(|| PinChatRequest {
        role: ProjectLinkRole::Primary,
        context_note: None,
        replace_primary: true,
    });
    let (db, store) = {
        let rt = state.runtime.read().await;
        (rt.db.clone(), rt.store.clone())
    };
    let link = tokio::task::spawn_blocking(move || {
        let l = pin_chat_to_project(
            &db,
            &id,
            &chat_id,
            req.role,
            req.context_note.as_deref(),
            req.replace_primary,
        )?;
        if let Some(ref s) = store {
            let _ = export_project_to_archive(&db, s, &id);
            let _ = export_chat_passport_and_links_to_archive(&db, s, &chat_id);
        }
        Ok::<_, connectome_index::IndexError>(l)
    })
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(link))
}

pub async fn unpin_chat_from_project_route(
    State(state): State<AppState>,
    Path((id, chat_id)): Path<(String, String)>,
) -> ApiResult<DeleteProjectResponse> {
    let (db, store) = {
        let rt = state.runtime.read().await;
        (rt.db.clone(), rt.store.clone())
    };
    let deleted = tokio::task::spawn_blocking(move || {
        let ok = unpin_chat_from_project(&db, &id, &chat_id)?;
        if let Some(ref s) = store {
            let _ = export_project_to_archive(&db, s, &id);
            let _ = export_chat_passport_and_links_to_archive(&db, s, &chat_id);
        }
        Ok::<_, connectome_index::IndexError>(ok)
    })
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(DeleteProjectResponse { deleted }))
}

pub async fn list_inbox_route(
    State(state): State<AppState>,
    Query(q): Query<InboxQuery>,
) -> ApiResult<Vec<InboxChatItem>> {
    let db = state.runtime.read().await.db.clone();
    let limit = q.limit.unwrap_or(200).min(5000);
    let offset = q.offset.unwrap_or(0);
    let items = tokio::task::spawn_blocking(move || list_inbox_chats(&db, limit, offset))
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(items))
}

pub async fn ai_extract_passports_sse(
    State(state): State<AppState>,
    body: Option<Json<ExtractPassportsRequest>>,
) -> Result<
    Sse<impl Stream<Item = Result<Event, Infallible>>>,
    (StatusCode, Json<ApiErrorBody>),
> {
    let force = body.map(|Json(r)| r.force).unwrap_or(false);
    let cfg = load_ai_config(&state).await?;
    let (db, store) = {
        let rt = state.runtime.read().await;
        (rt.db.clone(), rt.store.clone())
    };
    let (tx, mut rx) = mpsc::channel::<Result<Event, Infallible>>(64);

    tokio::spawn(async move {
        let tx_prog = tx.clone();
        let res = extract_chat_passports(&cfg, &db, force, |processed, total| {
            let payload = serde_json::json!({
                "processed": processed,
                "total": total,
            })
            .to_string();
            let _ = tx_prog.try_send(Ok(Event::default().event("progress").data(payload)));
        })
        .await;

        match res {
            Ok(report) => {
                if let Some(ref s) = store {
                    let db_e = db.clone();
                    let s_e = s.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        let _ = export_all_contours_to_archive(&db_e, &s_e);
                    })
                    .await;
                }
                if let Ok(json) = serde_json::to_string(&report) {
                    let _ = tx.send(Ok(Event::default().event("done").data(json))).await;
                }
            }
            Err(err) => {
                let payload = serde_json::json!({ "error": err.to_string() }).to_string();
                let _ = tx.send(Ok(Event::default().event("error").data(payload))).await;
            }
        }
    });

    let stream = futures_util::stream::poll_fn(move |cx| rx.poll_recv(cx));
    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15))))
}

pub async fn ai_synthesize_projects_preview(
    State(state): State<AppState>,
    req: Option<Json<SynthesizeProjectsRequest>>,
) -> ApiResult<ProjectSynthesisPreview> {
    let cfg = load_ai_config(&state).await?;
    let db = state.runtime.read().await.db.clone();
    let body = req.map(|Json(r)| r).unwrap_or_default();
    let preview = preview_project_synthesis(&cfg, &db, &body)
        .await
        .map_err(|e| api_err(StatusCode::BAD_GATEWAY, e.to_string()))?;
    Ok(Json(preview))
}

pub async fn ai_synthesize_projects_apply(
    State(state): State<AppState>,
    Json(req): Json<ApplySynthesisRequest>,
) -> ApiResult<ApplySynthesisReport> {
    let (db, store) = {
        let rt = state.runtime.read().await;
        (rt.db.clone(), rt.store.clone())
    };
    let report = tokio::task::spawn_blocking(move || {
        let r = apply_project_synthesis(&db, &req)?;
        if let Some(ref s) = store {
            let _ = export_contours_after_removals(&db, s, &r.removed_project_ids);
        }
        Ok::<_, connectome_ai::AiError>(r)
    })
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(report))
}

pub async fn ai_route_chat_to_project(
    State(state): State<AppState>,
    Path(chat_id): Path<String>,
) -> ApiResult<RouteChatResult> {
    let cfg = load_ai_config(&state).await?;
    let (db, store) = {
        let rt = state.runtime.read().await;
        (rt.db.clone(), rt.store.clone())
    };
    let res = route_chat_to_project(&cfg, &db, &chat_id)
        .await
        .map_err(|e| api_err(StatusCode::BAD_GATEWAY, e.to_string()))?;
    if let Some(ref s) = store {
        let cid = chat_id.clone();
        let db_e = db.clone();
        let s_e = s.clone();
        let _ = tokio::task::spawn_blocking(move || {
            let _ = export_chat_passport_and_links_to_archive(&db_e, &s_e, &cid);
        })
        .await;
    }
    Ok(Json(res))
}

#[derive(Debug, Deserialize)]
pub struct ExportProjectQuery {
    pub thinking: Option<bool>,
    pub images: Option<bool>,
}

pub async fn export_project_obsidian_zip_route(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(params): Query<ExportProjectQuery>,
) -> Result<Response, (StatusCode, Json<ApiErrorBody>)> {
    let (db, store) = {
        let rt = state.runtime.read().await;
        let store = rt
            .store
            .clone()
            .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "Archive directory not configured"))?;
        (rt.db.clone(), store)
    };

    let include_thinking = params.thinking.unwrap_or(true);
    let include_images = params.images.unwrap_or(true);

    let result = tokio::task::spawn_blocking(move || -> Result<Option<(String, Vec<u8>)>, String> {
        let Some(summary) = get_project(&db, &id).map_err(|e| e.to_string())? else {
            return Ok(None);
        };
        let chats = list_project_chats(&db, &id).map_err(|e| e.to_string())?;
        let meta = ProjectExportMeta {
            id: summary.id.clone(),
            name: summary.name.clone(),
            kind: summary.kind.as_str().to_string(),
            status: summary.status.as_str().to_string(),
            summary_md: summary.summary.clone(),
            chat_ids: chats.into_iter().map(|c| c.chat_id).collect(),
        };
        let opts = MarkdownExportOptions {
            include_thinking,
            ..MarkdownExportOptions::default()
        };
        let (zip, _stats) = export_project_to_obsidian_zip(&meta, &store, &opts, include_images)
            .map_err(|e| e.to_string())?;
        let safe_slug: String = summary
            .name
            .chars()
            .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
            .take(48)
            .collect();
        let slug = if safe_slug.trim_matches('_').is_empty() {
            summary.id
        } else {
            safe_slug.trim_matches('_').to_string()
        };
        Ok(Some((slug, zip)))
    })
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;

    let Some((slug, zip)) = result else {
        return Err(api_err(StatusCode::NOT_FOUND, "Project not found"));
    };

    let mut resp = Response::new(axum::body::Body::from(zip));
    *resp.status_mut() = StatusCode::OK;
    if let Ok(ct) = HeaderValue::from_str("application/zip") {
        resp.headers_mut().insert(CONTENT_TYPE, ct);
    }
    if let Ok(cd) = HeaderValue::from_str(&format!("attachment; filename=\"{slug}.zip\"")) {
        resp.headers_mut().insert(CONTENT_DISPOSITION, cd);
    }
    Ok(resp)
}
