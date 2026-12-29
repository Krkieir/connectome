use std::convert::Infallible;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::sse::{Event, KeepAlive, Sse};
use chrono::Utc;
use connectome_ai::{
    AgentRequest, AiConfig, AiProviderProfile, AskRequest, BatchTagApplyRequest, BatchTagCandidate,
    BatchTagPreviewRequest, ChatActionRequest, ChatActionResponse, CliAgentsView, CliChatRequest,
    ContinueChatRequest, LlmClient, SynthesizeRequest, agent_turn, apply_batch_tag, ask_archive,
    attach_chat_to_project, cli_agent_chat, continue_connectome_chat, list_cli_agents,
    persist_connectome_exchange_auto_title, preview_batch_tag, rebuild_embeddings, run_chat_action,
    synthesize_scope,
};
use connectome_core::{
    ArchiveStore, CURRENT_ANNOTATION_SCHEMA, ChatAnnotation, ChatDocument, fork_chat, write_atomic,
};
use connectome_index::{EmbeddingStatus, get_embedding_status, sync_from_archive};
use futures_util::stream::Stream;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use crate::routes::api::{ApiResult, api_err};
use crate::state::{AppState, ServerEvent};

fn ai_config_path(cache_dir: &std::path::Path) -> PathBuf {
    cache_dir.join("ai_config.json")
}

async fn load_ai_config(state: &AppState) -> Result<AiConfig, (StatusCode, Json<crate::routes::api::ApiErrorBody>)> {
    let path = {
        let rt = state.runtime.read().await;
        ai_config_path(&rt.local_cache_dir)
    };
    AiConfig::load_or_default(&path).map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

async fn require_store_and_db(
    state: &AppState,
) -> Result<(ArchiveStore, std::sync::Arc<connectome_index::IndexDb>), (StatusCode, Json<crate::routes::api::ApiErrorBody>)> {
    let rt = state.runtime.read().await;
    let store = rt
        .store
        .clone()
        .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "Archive directory is not configured"))?;
    Ok((store, rt.db.clone()))
}

pub async fn get_ai_config(State(state): State<AppState>) -> ApiResult<AiConfig> {
    let cfg = load_ai_config(&state).await?;
    Ok(Json(cfg.masked()))
}

pub async fn save_ai_config(
    State(state): State<AppState>,
    Json(incoming): Json<AiConfig>,
) -> ApiResult<AiConfig> {
    let path = {
        let rt = state.runtime.read().await;
        ai_config_path(&rt.local_cache_dir)
    };
    let existing = AiConfig::load_or_default(&path)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let merged = AiConfig::merge_from_client(&existing, incoming);
    merged
        .save(&path)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(merged.masked()))
}

#[derive(Debug, Deserialize)]
pub struct ListModelsRequest {
    pub profile: AiProviderProfile,
}

pub async fn list_ai_models(
    State(state): State<AppState>,
    Json(mut req): Json<ListModelsRequest>,
) -> ApiResult<Vec<String>> {
    if req.profile.api_key.as_deref().map(|k| k.contains("***")).unwrap_or(false) {
        let existing = load_ai_config(&state).await?;
        req.profile.api_key = existing
            .profiles
            .into_iter()
            .find(|p| p.id == req.profile.id)
            .and_then(|p| p.api_key);
    }
    let client =
        LlmClient::new(req.profile).map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    let models = client
        .list_models()
        .await
        .map_err(|e| api_err(StatusCode::BAD_GATEWAY, e.to_string()))?;
    Ok(Json(models))
}

pub async fn ai_agent_sse(
    State(state): State<AppState>,
    Json(req): Json<AgentRequest>,
) -> Result<
    Sse<impl Stream<Item = Result<Event, Infallible>>>,
    (StatusCode, Json<crate::routes::api::ApiErrorBody>),
> {
    let cfg = load_ai_config(&state).await?.with_model(req.model.as_ref());
    let (store, db) = require_store_and_db(&state).await?;
    let (tx, rx) = mpsc::channel::<Result<Event, Infallible>>(64);

    tokio::spawn(async move {
        let tx_delta = tx.clone();
        let tx_status = tx.clone();
        let res = agent_turn(
            &cfg,
            &store,
            &db,
            state.active_gateway().map(|g| g.as_ref()),
            &req,
            |delta| {
                let payload = serde_json::json!({ "delta": delta }).to_string();
                let _ = tx_delta.try_send(Ok(Event::default().event("delta").data(payload)));
            },
            |status| {
                let payload = serde_json::json!({ "status": status }).to_string();
                let _ = tx_status.try_send(Ok(Event::default().event("status").data(payload)));
            },
        )
        .await;

        match res {
            Ok(resp) => {
                if let Ok(json) = serde_json::to_string(&resp) {
                    let _ = tx.send(Ok(Event::default().event("done").data(json))).await;
                }
            }
            Err(err) => {
                let payload = serde_json::json!({ "error": err.to_string() }).to_string();
                let _ = tx.send(Ok(Event::default().event("error").data(payload))).await;
            }
        }
    });

    let stream = async_stream_from_rx(rx);
    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15))))
}

/// CLI agents use the accounts signed in on this computer. CORS is permissive, so without a token
/// any web page could spend them.
fn require_auth_for_cli(
    state: &AppState,
) -> Result<(), (StatusCode, Json<crate::routes::api::ApiErrorBody>)> {
    if state.auth_token.is_some() {
        Ok(())
    } else {
        Err(api_err(
            StatusCode::FORBIDDEN,
            "CLI agents are disabled while the server runs without authentication",
        ))
    }
}

/// Installing and signing in need the computer itself, so only the desktop app offers them.
pub async fn get_cli_agents(State(state): State<AppState>) -> ApiResult<CliAgentsView> {
    require_auth_for_cli(&state)?;
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    Ok(Json(list_cli_agents(&cache_dir, false).await))
}

pub async fn cli_agent_chat_sse(
    State(state): State<AppState>,
    Json(req): Json<CliChatRequest>,
) -> Result<
    Sse<impl Stream<Item = Result<Event, Infallible>>>,
    (StatusCode, Json<crate::routes::api::ApiErrorBody>),
> {
    require_auth_for_cli(&state)?;
    let (store, db) = require_store_and_db(&state).await?;
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let (tx, rx) = mpsc::channel::<Result<Event, Infallible>>(64);

    tokio::spawn(async move {
        let tx_delta = tx.clone();
        let tx_status = tx.clone();
        let chat = cli_agent_chat(
            &store,
            &db,
            &cache_dir,
            &req,
            |delta| {
                let payload = serde_json::json!({ "delta": delta }).to_string();
                let _ = tx_delta.try_send(Ok(Event::default().event("delta").data(payload)));
            },
            |status| {
                let payload = serde_json::json!({ "status": status }).to_string();
                let _ = tx_status.try_send(Ok(Event::default().event("status").data(payload)));
            },
        );
        let event = match chat.await {
            Ok(resp) => serde_json::to_string(&resp)
                .map(|json| Event::default().event("done").data(json))
                .unwrap_or_default(),
            Err(err) => Event::default()
                .event("error")
                .data(serde_json::json!({ "error": err.to_string() }).to_string()),
        };
        let _ = tx.send(Ok(event)).await;
    });

    let stream = async_stream_from_rx(rx);
    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15))))
}

pub async fn ai_ask_sse(
    State(state): State<AppState>,
    Json(req): Json<AskRequest>,
) -> Result<
    Sse<impl Stream<Item = Result<Event, Infallible>>>,
    (StatusCode, Json<crate::routes::api::ApiErrorBody>),
> {
    let cfg = load_ai_config(&state).await?.with_model(req.model.as_ref());
    let (store_opt, db) = {
        let rt = state.runtime.read().await;
        (rt.store.clone(), rt.db.clone())
    };
    let (tx, rx) = mpsc::channel::<Result<Event, Infallible>>(64);

    tokio::spawn(async move {
        let tx_delta = tx.clone();
        let res = ask_archive(&cfg, &db, &req, |delta| {
            let payload = serde_json::json!({ "delta": delta }).to_string();
            let _ = tx_delta.try_send(Ok(Event::default().event("delta").data(payload)));
        })
        .await;

        match res {
            Ok(mut resp) => {
                if req.persist {
                    if let Some(store) = &store_opt {
                        if let Ok(saved_id) = persist_connectome_exchange_auto_title(
                            &cfg,
                            store,
                            &db,
                            req.chat_id.as_deref(),
                            &req.question,
                            &resp.answer,
                            &resp.model,
                            serde_json::json!({
                                "model": resp.model,
                                "citations": resp.citations,
                                "project_id": req.scope.project_id(),
                            }),
                        )
                        .await {
                            if let Some(pid) = req.scope.project_id() {
                                if let Err(err) = attach_chat_to_project(store, &db, &saved_id, pid) {
                                    tracing::warn!("Failed to attach chat {saved_id} to project {pid}: {err}");
                                }
                            }
                            resp.saved_chat_id = Some(saved_id);
                        }
                    }
                }
                if let Ok(json) = serde_json::to_string(&resp) {
                    let _ = tx.send(Ok(Event::default().event("done").data(json))).await;
                }
            }
            Err(err) => {
                let payload = serde_json::json!({ "error": err.to_string() }).to_string();
                let _ = tx.send(Ok(Event::default().event("error").data(payload))).await;
            }
        }
    });

    let stream = async_stream_from_rx(rx);
    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15))))
}

pub async fn ai_synthesize_sse(
    State(state): State<AppState>,
    Json(req): Json<SynthesizeRequest>,
) -> Result<
    Sse<impl Stream<Item = Result<Event, Infallible>>>,
    (StatusCode, Json<crate::routes::api::ApiErrorBody>),
> {
    let cfg = load_ai_config(&state).await?.with_model(req.model.as_ref());
    let (store_opt, db) = {
        let rt = state.runtime.read().await;
        (rt.store.clone(), rt.db.clone())
    };
    let (tx, rx) = mpsc::channel::<Result<Event, Infallible>>(64);

    tokio::spawn(async move {
        let tx_delta = tx.clone();
        let res = synthesize_scope(&cfg, &db, &req, |delta| {
            let payload = serde_json::json!({ "delta": delta }).to_string();
            let _ = tx_delta.try_send(Ok(Event::default().event("delta").data(payload)));
        })
        .await;

        match res {
            Ok(mut resp) => {
                if req.persist {
                    if let Some(store) = &store_opt {
                        if let Ok(saved_id) = persist_connectome_exchange_auto_title(
                            &cfg,
                            store,
                            &db,
                            req.chat_id.as_deref(),
                            &req.prompt,
                            &resp.answer,
                            &resp.model,
                            serde_json::json!({
                                "model": resp.model,
                                "citations": resp.citations,
                                "project_id": req.scope.project_id(),
                            }),
                        )
                        .await {
                            if let Some(pid) = req.scope.project_id() {
                                if let Err(err) = attach_chat_to_project(store, &db, &saved_id, pid) {
                                    tracing::warn!("Failed to attach chat {saved_id} to project {pid}: {err}");
                                }
                            }
                            resp.saved_chat_id = Some(saved_id);
                        }
                    }
                }
                if let Ok(json) = serde_json::to_string(&resp) {
                    let _ = tx.send(Ok(Event::default().event("done").data(json))).await;
                }
            }
            Err(err) => {
                let payload = serde_json::json!({ "error": err.to_string() }).to_string();
                let _ = tx.send(Ok(Event::default().event("error").data(payload))).await;
            }
        }
    });

    let stream = async_stream_from_rx(rx);
    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15))))
}

pub async fn ai_batch_tag_preview(
    State(state): State<AppState>,
    Json(req): Json<BatchTagPreviewRequest>,
) -> ApiResult<Vec<BatchTagCandidate>> {
    let cfg = load_ai_config(&state).await?.with_model(req.model.as_ref());
    let db = state.runtime.read().await.db.clone();
    let res = preview_batch_tag(&cfg, &db, &req)
        .await
        .map_err(|e| api_err(StatusCode::BAD_GATEWAY, e.to_string()))?;
    Ok(Json(res))
}

#[derive(Debug, Serialize)]
pub struct BatchTagApplyResponse {
    pub updated: usize,
}

pub async fn ai_batch_tag_apply(
    State(state): State<AppState>,
    Json(req): Json<BatchTagApplyRequest>,
) -> ApiResult<BatchTagApplyResponse> {
    let (store, db) = require_store_and_db(&state).await?;
    let updated = tokio::task::spawn_blocking(move || apply_batch_tag(&store, &db, &req))
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(BatchTagApplyResponse { updated }))
}

pub async fn ai_chat_action(
    State(state): State<AppState>,
    Path(chat_id): Path<String>,
    Json(mut req): Json<ChatActionRequest>,
) -> ApiResult<ChatActionResponse> {
    req.chat_id = chat_id;
    let cfg = load_ai_config(&state).await?;
    let (store, db) = require_store_and_db(&state).await?;
    let res = run_chat_action(&cfg, &store, &db, &req)
        .await
        .map_err(|e| api_err(StatusCode::BAD_GATEWAY, e.to_string()))?;
    Ok(Json(res))
}

#[derive(Debug, Deserialize, Default)]
pub struct ForkChatRequest {
    #[serde(default)]
    pub target_node_id: Option<String>,
    #[serde(default)]
    pub new_title: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ForkChatResponse {
    pub chat_id: String,
    pub forked_from: String,
}

pub async fn fork_chat_route(
    State(state): State<AppState>,
    Path(chat_id): Path<String>,
    Json(req): Json<ForkChatRequest>,
) -> ApiResult<ForkChatResponse> {
    let (store, db) = require_store_and_db(&state).await?;
    let res = tokio::task::spawn_blocking(move || {
        let src_path = store.resolve_safe(&format!("chats/{chat_id}.json"))?;
        let src_doc: ChatDocument = serde_json::from_slice(&fs::read(&src_path)?)?;
        let (forked, edge) = fork_chat(
            &src_doc,
            req.target_node_id.as_deref(),
            req.new_title,
        )?;
        let out_chat = store.resolve_safe(&format!("chats/{}.json", forked.id))?;
        write_atomic(&out_chat, &serde_json::to_vec_pretty(&forked)?)?;

        let ann = ChatAnnotation {
            schema_version: CURRENT_ANNOTATION_SCHEMA,
            chat_id: forked.id.clone(),
            custom_title: None,
            tags: Vec::new(),
            pinned: false,
            remote_pinned: false,
            pinned_node_ids: Vec::new(),
            notes_md: String::new(),
            manual_links: vec![edge],
            updated_at: Utc::now(),
        };
        let out_ann = store.resolve_safe(&format!("annotations/{}.json", forked.id))?;
        write_atomic(&out_ann, &serde_json::to_vec_pretty(&ann)?)?;
        sync_from_archive(&db, &store)?;
        Ok::<_, connectome_ai::AiError>(ForkChatResponse {
            chat_id: forked.id,
            forked_from: src_doc.id,
        })
    })
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(res))
}

pub async fn ai_continue_chat_sse(
    State(state): State<AppState>,
    Path(chat_id): Path<String>,
    Json(mut req): Json<ContinueChatRequest>,
) -> Result<
    Sse<impl Stream<Item = Result<Event, Infallible>>>,
    (StatusCode, Json<crate::routes::api::ApiErrorBody>),
> {
    req.chat_id = chat_id;
    let cfg = load_ai_config(&state).await?.with_model(req.model.as_ref());
    let (store, db) = require_store_and_db(&state).await?;
    let (tx, rx) = mpsc::channel::<Result<Event, Infallible>>(64);

    tokio::spawn(async move {
        let tx_delta = tx.clone();
        let res = continue_connectome_chat(&cfg, &store, &db, &req, |delta| {
            let payload = serde_json::json!({ "delta": delta }).to_string();
            let _ = tx_delta.try_send(Ok(Event::default().event("delta").data(payload)));
        })
        .await;

        match res {
            Ok(resp) => {
                if let Ok(json) = serde_json::to_string(&resp) {
                    let _ = tx.send(Ok(Event::default().event("done").data(json))).await;
                }
            }
            Err(err) => {
                let payload = serde_json::json!({ "error": err.to_string() }).to_string();
                let _ = tx.send(Ok(Event::default().event("error").data(payload))).await;
            }
        }
    });

    let stream = async_stream_from_rx(rx);
    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15))))
}

pub async fn ai_embedding_status(State(state): State<AppState>) -> ApiResult<EmbeddingStatus> {
    let cfg = load_ai_config(&state).await?;
    let db = state.runtime.read().await.db.clone();
    let model_name = match cfg.roles.embeddings {
        connectome_ai::EmbeddingConfig::Http { model, .. } => model,
        connectome_ai::EmbeddingConfig::Off => "off".to_string(),
    };
    let status = get_embedding_status(&db, &model_name)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(status))
}

pub async fn ai_rebuild_embeddings(State(state): State<AppState>) -> ApiResult<EmbeddingStatus> {
    let cfg = load_ai_config(&state).await?;
    let db = state.runtime.read().await.db.clone();
    let tx = state.events_tx.clone();
    let status = rebuild_embeddings(&cfg, &db, |embedded_chats, total_chats| {
        let _ = tx.send(ServerEvent::AiEmbeddingProgress {
            embedded_chats,
            total_chats,
        });
    })
    .await
    .map_err(|e| api_err(StatusCode::BAD_GATEWAY, e.to_string()))?;
    Ok(Json(status))
}

fn async_stream_from_rx(
    mut rx: mpsc::Receiver<Result<Event, Infallible>>,
) -> impl Stream<Item = Result<Event, Infallible>> {
    futures_util::stream::poll_fn(move |cx| rx.poll_recv(cx))
}
