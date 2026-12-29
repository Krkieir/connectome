use connectome_ai::{
    AiConfig, ApplySynthesisReport, ApplySynthesisRequest, ExtractPassportsReport,
    ProjectSynthesisPreview, RouteChatResult, SynthesizeProjectsRequest, apply_project_synthesis,
    extract_chat_passports, preview_project_synthesis, route_chat_to_project,
};
use connectome_core::{
    MarkdownExportOptions, ProjectExportMeta, ProjectExportStats, export_project_to_obsidian_zip,
    write_atomic,
};
use connectome_index::{
    ChatProjectContext, ChatProjectLink, CreateProjectInput, InboxChatItem, Project,
    ProjectChatItem, ProjectLinkRole, ProjectSummary, UpdateProjectInput, create_project,
    delete_project, export_all_contours_to_archive, export_contours_after_removals, export_chat_passport_and_links_to_archive,
    export_project_to_archive, get_chat_project_context, get_project, list_inbox_chats,
    list_project_chats, list_projects, merge_projects, pin_chat_to_project,
    remove_project_from_archive, unpin_chat_from_project, update_project,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};

use crate::state::AppState;

#[derive(Debug, Clone, Serialize)]
pub struct ProjectDetailResponse {
    pub project: ProjectSummary,
    pub chats: Vec<ProjectChatItem>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PassportsProgressPayload {
    pub processed: usize,
    pub total: usize,
}

async fn load_ai_config(state: &AppState) -> Result<AiConfig, String> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    AiConfig::load_or_default(&cache_dir.join("ai_config.json")).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn list_projects_cmd(state: State<'_, AppState>) -> Result<Vec<ProjectSummary>, String> {
    let db = state.runtime.read().await.db.clone();
    tokio::task::spawn_blocking(move || list_projects(&db).map_err(|e| e.to_string()))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn get_project_cmd(
    id: String,
    state: State<'_, AppState>,
) -> Result<ProjectDetailResponse, String> {
    let db = state.runtime.read().await.db.clone();
    tokio::task::spawn_blocking(move || -> Result<ProjectDetailResponse, String> {
        let project = get_project(&db, &id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Project '{id}' not found"))?;
        let chats = list_project_chats(&db, &id).map_err(|e| e.to_string())?;
        Ok(ProjectDetailResponse { project, chats })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn list_project_chats_cmd(
    id: String,
    state: State<'_, AppState>,
) -> Result<Vec<ProjectChatItem>, String> {
    let db = state.runtime.read().await.db.clone();
    tokio::task::spawn_blocking(move || list_project_chats(&db, &id).map_err(|e| e.to_string()))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn create_project_cmd(
    input: CreateProjectInput,
    state: State<'_, AppState>,
) -> Result<Project, String> {
    let (db, store) = {
        let rt = state.runtime.read().await;
        (rt.db.clone(), rt.store.clone())
    };
    tokio::task::spawn_blocking(move || {
        let p = create_project(&db, &input).map_err(|e| e.to_string())?;
        if let Some(ref s) = store {
            let _ = export_project_to_archive(&db, s, &p.id);
        }
        Ok(p)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn update_project_cmd(
    id: String,
    input: UpdateProjectInput,
    state: State<'_, AppState>,
) -> Result<Project, String> {
    let (db, store) = {
        let rt = state.runtime.read().await;
        (rt.db.clone(), rt.store.clone())
    };
    tokio::task::spawn_blocking(move || {
        let p = update_project(&db, &id, &input).map_err(|e| e.to_string())?;
        if let Some(ref s) = store {
            let _ = export_project_to_archive(&db, s, &p.id);
        }
        Ok(p)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn delete_project_cmd(id: String, state: State<'_, AppState>) -> Result<bool, String> {
    let (db, store) = {
        let rt = state.runtime.read().await;
        (rt.db.clone(), rt.store.clone())
    };
    tokio::task::spawn_blocking(move || {
        let ok = delete_project(&db, &id).map_err(|e| e.to_string())?;
        if ok && let Some(ref s) = store {
            let _ = remove_project_from_archive(s, &id);
            let _ = export_all_contours_to_archive(&db, s);
        }
        Ok(ok)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn merge_projects_cmd(
    source_id: String,
    target_id: String,
    state: State<'_, AppState>,
) -> Result<ProjectSummary, String> {
    let (db, store) = {
        let rt = state.runtime.read().await;
        (rt.db.clone(), rt.store.clone())
    };
    tokio::task::spawn_blocking(move || {
        let m = merge_projects(&db, &source_id, &target_id).map_err(|e| e.to_string())?;
        if let Some(ref s) = store {
            let _ = remove_project_from_archive(s, &source_id);
            let _ = export_all_contours_to_archive(&db, s);
        }
        Ok(m)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn get_chat_project_context_cmd(
    chat_id: String,
    state: State<'_, AppState>,
) -> Result<ChatProjectContext, String> {
    let db = state.runtime.read().await.db.clone();
    tokio::task::spawn_blocking(move || {
        get_chat_project_context(&db, &chat_id).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn pin_chat_to_project_cmd(
    project_id: String,
    chat_id: String,
    role: Option<ProjectLinkRole>,
    context_note: Option<String>,
    replace_primary: Option<bool>,
    state: State<'_, AppState>,
) -> Result<ChatProjectLink, String> {
    let (db, store) = {
        let rt = state.runtime.read().await;
        (rt.db.clone(), rt.store.clone())
    };
    let role = role.unwrap_or(ProjectLinkRole::Primary);
    let replace_primary = replace_primary.unwrap_or(true);
    tokio::task::spawn_blocking(move || {
        let l = pin_chat_to_project(
            &db,
            &project_id,
            &chat_id,
            role,
            context_note.as_deref(),
            replace_primary,
        )
        .map_err(|e| e.to_string())?;
        if let Some(ref s) = store {
            let _ = export_project_to_archive(&db, s, &project_id);
            let _ = export_chat_passport_and_links_to_archive(&db, s, &chat_id);
        }
        Ok(l)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn unpin_chat_from_project_cmd(
    project_id: String,
    chat_id: String,
    state: State<'_, AppState>,
) -> Result<bool, String> {
    let (db, store) = {
        let rt = state.runtime.read().await;
        (rt.db.clone(), rt.store.clone())
    };
    tokio::task::spawn_blocking(move || {
        let ok = unpin_chat_from_project(&db, &project_id, &chat_id).map_err(|e| e.to_string())?;
        if let Some(ref s) = store {
            let _ = export_project_to_archive(&db, s, &project_id);
            let _ = export_chat_passport_and_links_to_archive(&db, s, &chat_id);
        }
        Ok(ok)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn list_inbox_chats_cmd(
    limit: Option<usize>,
    offset: Option<usize>,
    state: State<'_, AppState>,
) -> Result<Vec<InboxChatItem>, String> {
    let db = state.runtime.read().await.db.clone();
    let limit = limit.unwrap_or(200).min(5000);
    let offset = offset.unwrap_or(0);
    tokio::task::spawn_blocking(move || {
        list_inbox_chats(&db, limit, offset).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn ai_extract_passports_cmd(
    force: Option<bool>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ExtractPassportsReport, String> {
    let cfg = load_ai_config(&state).await?;
    let (db, store) = {
        let rt = state.runtime.read().await;
        (rt.db.clone(), rt.store.clone())
    };
    let report = extract_chat_passports(&cfg, &db, force.unwrap_or(false), |processed, total| {
        let _ = app.emit(
            "ai-passports-progress",
            PassportsProgressPayload { processed, total },
        );
    })
    .await
    .map_err(|e| e.to_string())?;
    if let Some(ref s) = store {
        let db_e = db.clone();
        let s_e = s.clone();
        let _ = tokio::task::spawn_blocking(move || export_all_contours_to_archive(&db_e, &s_e)).await;
    }
    Ok(report)
}

#[tauri::command]
pub async fn ai_synthesize_projects_preview_cmd(
    req: Option<SynthesizeProjectsRequest>,
    state: State<'_, AppState>,
) -> Result<ProjectSynthesisPreview, String> {
    let cfg = load_ai_config(&state).await?;
    let db = state.runtime.read().await.db.clone();
    preview_project_synthesis(&cfg, &db, &req.unwrap_or_default())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn ai_synthesize_projects_apply_cmd(
    req: ApplySynthesisRequest,
    state: State<'_, AppState>,
) -> Result<ApplySynthesisReport, String> {
    let (db, store) = {
        let rt = state.runtime.read().await;
        (rt.db.clone(), rt.store.clone())
    };
    tokio::task::spawn_blocking(move || {
        let r = apply_project_synthesis(&db, &req).map_err(|e| e.to_string())?;
        if let Some(ref s) = store {
            let _ = export_contours_after_removals(&db, s, &r.removed_project_ids);
        }
        Ok(r)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn ai_route_chat_to_project_cmd(
    chat_id: String,
    state: State<'_, AppState>,
) -> Result<RouteChatResult, String> {
    let cfg = load_ai_config(&state).await?;
    let (db, store) = {
        let rt = state.runtime.read().await;
        (rt.db.clone(), rt.store.clone())
    };
    let res = route_chat_to_project(&cfg, &db, &chat_id)
        .await
        .map_err(|e| e.to_string())?;
    if let Some(ref s) = store {
        let cid = chat_id.clone();
        let db_e = db.clone();
        let s_e = s.clone();
        let _ = tokio::task::spawn_blocking(move || {
            let _ = export_chat_passport_and_links_to_archive(&db_e, &s_e, &cid);
        })
        .await;
    }
    Ok(res)
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportProjectResponse {
    pub exported_chats: usize,
    pub skipped_chats: usize,
    pub included_media: usize,
    pub target_path: String,
}

#[tauri::command]
pub async fn export_project_obsidian_zip_cmd(
    id: String,
    target_path: String,
    include_thinking: Option<bool>,
    include_images: Option<bool>,
    state: State<'_, AppState>,
) -> Result<ExportProjectResponse, String> {
    let (db, store) = {
        let rt = state.runtime.read().await;
        let store = rt
            .store
            .clone()
            .ok_or_else(|| "Archive directory is not configured".to_string())?;
        (rt.db.clone(), store)
    };
    let thinking = include_thinking.unwrap_or(true);
    let images = include_images.unwrap_or(true);
    let out_path = std::path::PathBuf::from(&target_path);

    let stats: ProjectExportStats = tokio::task::spawn_blocking(move || -> Result<ProjectExportStats, String> {
        let summary = get_project(&db, &id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Project '{id}' not found"))?;
        let chats = list_project_chats(&db, &id).map_err(|e| e.to_string())?;
        let meta = ProjectExportMeta {
            id: summary.id,
            name: summary.name,
            kind: summary.kind.as_str().to_string(),
            status: summary.status.as_str().to_string(),
            summary_md: summary.summary,
            chat_ids: chats.into_iter().map(|c| c.chat_id).collect(),
        };
        let opts = MarkdownExportOptions {
            include_thinking: thinking,
            ..MarkdownExportOptions::default()
        };
        let (zip, stats) = export_project_to_obsidian_zip(&meta, &store, &opts, images)
            .map_err(|e| e.to_string())?;
        write_atomic(&out_path, &zip).map_err(|e| e.to_string())?;
        Ok(stats)
    })
    .await
    .map_err(|e| e.to_string())??;

    Ok(ExportProjectResponse {
        exported_chats: stats.exported_chats,
        skipped_chats: stats.skipped_chats,
        included_media: stats.included_media,
        target_path,
    })
}
