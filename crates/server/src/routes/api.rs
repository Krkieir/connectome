use std::collections::HashMap;
use std::convert::Infallible;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::header::{
    ACCEPT_RANGES, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_SECURITY_POLICY,
    CONTENT_TYPE, RANGE, X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::Json;
use connectome_core::{ArchiveDoctorReport, ArchiveStore, ChatAnnotation, ChatDocument, run_archive_doctor};
use connectome_index::{
    ArchiveStats, ArchiveWatcher, GraphConfig, GraphData, IndexDb, IndexStats, MediaItem,
    SearchQuery, StatsQuery, SyncReport, TagCount, get_archive_stats, get_graph, list_media_items,
    rebuild_graph_edges, search_archive, sync_from_archive,
};
use connectome_widgets::{
    MapRouteGeometry, VendorHarvester, WIDGET_CSP, WidgetServer, fetch_and_cache_osm_tile,
    fetch_osrm_route, parse_lat_lng_pair,
};
use futures_util::stream::Stream;
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

use crate::assets::mime_for_path;
use crate::config::{load_or_init_config, save_config};
use crate::state::{AppState, ServerEvent};

#[derive(Debug, Serialize)]
pub struct ApiErrorBody {
    pub error: String,
}

pub type ApiResult<T> = Result<Json<T>, (StatusCode, Json<ApiErrorBody>)>;

pub fn api_err(status: StatusCode, msg: impl Into<String>) -> (StatusCode, Json<ApiErrorBody>) {
    (status, Json(ApiErrorBody { error: msg.into() }))
}

#[derive(Debug, Serialize)]
pub struct StatusResponse {
    pub status: &'static str,
    pub version: &'static str,
    pub auth_required: bool,
    pub archive_dir: Option<String>,
    pub local_cache_dir: String,
    pub stats: IndexStats,
}

#[derive(Debug, Serialize)]
pub struct AppConfigResponse {
    pub archive_dir: Option<String>,
    pub local_cache_dir: String,
    pub total_chats: usize,
    pub total_messages: usize,
    pub widget_server_base_url: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SetConfigRequest {
    pub archive_dir: Option<String>,
    pub path: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ListChatsQuery {
    pub limit: Option<usize>,
    pub offset: Option<usize>,
    pub q: Option<String>,
    pub provider: Option<String>,
    pub account_id: Option<String>,
    pub tag: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct GetChatResponse {
    pub chat: ChatDocument,
    pub annotation: Option<ChatAnnotation>,
    pub widget_urls: HashMap<String, String>,
}

#[derive(Debug, Deserialize)]
pub struct GraphQuery {
    pub min_weight: Option<f64>,
}

#[derive(Debug, Deserialize)]
pub struct PinRequest {
    pub pinned: bool,
}

pub async fn get_status(State(state): State<AppState>) -> ApiResult<StatusResponse> {
    let rt = state.runtime.read().await;
    let db = rt.db.clone();
    let archive_dir = rt.archive_dir.as_ref().map(|p| p.display().to_string());
    let local_cache_dir = rt.local_cache_dir.display().to_string();
    drop(rt);

    let stats = tokio::task::spawn_blocking(move || db.get_stats())
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(StatusResponse {
        status: "ok",
        version: env!("CARGO_PKG_VERSION"),
        auth_required: state.auth_token.is_some(),
        archive_dir,
        local_cache_dir,
        stats,
    }))
}

pub async fn get_config(State(state): State<AppState>) -> ApiResult<AppConfigResponse> {
    let rt = state.runtime.read().await;
    let db = rt.db.clone();
    let archive_dir = rt.archive_dir.as_ref().map(|p| p.display().to_string());
    let local_cache_dir = rt.local_cache_dir.display().to_string();
    let widget_server_base_url = rt.widget_server.as_ref().map(|w| w.base_url());
    drop(rt);

    let stats = tokio::task::spawn_blocking(move || db.get_stats())
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(AppConfigResponse {
        archive_dir,
        local_cache_dir,
        total_chats: stats.total_chats.max(0) as usize,
        total_messages: stats.total_messages.max(0) as usize,
        widget_server_base_url,
    }))
}

pub async fn set_config(
    State(state): State<AppState>,
    Json(req): Json<SetConfigRequest>,
) -> ApiResult<AppConfigResponse> {
    let raw_dir = req
        .archive_dir
        .or(req.path)
        .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "archive_dir is required"))?;
    let archive_path = PathBuf::from(raw_dir.trim());
    let store = ArchiveStore::new(&archive_path);
    store
        .ensure_layout()
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;

    let widget_handle = WidgetServer::start(store.clone())
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let (db, local_cache_dir) = {
        let rt = state.runtime.read().await;
        (rt.db.clone(), rt.local_cache_dir.clone())
    };

    let db_for_sync = db.clone();
    let store_for_sync = store.clone();
    tokio::task::spawn_blocking(move || {
        sync_from_archive(&db_for_sync, &store_for_sync)?;
        rebuild_graph_edges(&db_for_sync, &store_for_sync, &GraphConfig::default())?;
        Ok::<(), connectome_index::IndexError>(())
    })
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let watcher = if let Ok(watcher_db) = IndexDb::open(local_cache_dir.join("cache.sqlite"))
        && let Ok(w) = ArchiveWatcher::start(watcher_db, store.clone())
    {
        let mut rx = w.subscribe();
        let mut change_rx = w.subscribe_changes();
        let tx = state.events_tx.clone();
        let state_for_changes = state.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    res = rx.recv() => match res {
                        Ok(evt) => {
                            let _ = tx.send(ServerEvent::ArchiveUpdated(evt));
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    },
                    res = change_rx.recv() => match res {
                        Ok(()) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                            crate::routes::cloud_sync::request_cloud_sync_on_change(&state_for_changes);
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    },
                }
            }
        });
        Some(w)
    } else {
        None
    };

    {
        let mut rt = state.runtime.write().await;
        rt.archive_dir = Some(archive_path.clone());
        rt.store = Some(store);
        rt.widget_server = Some(widget_handle);
        rt.watcher = watcher;
    }

    if let Ok(mut persisted) = load_or_init_config(&local_cache_dir, None, None, false) {
        persisted.archive_dir = Some(archive_path);
        let _ = save_config(&local_cache_dir, &persisted);
    }

    get_config(State(state)).await
}

pub async fn rebuild_index(State(state): State<AppState>) -> ApiResult<SyncReport> {
    let (db, store) = {
        let rt = state.runtime.read().await;
        let store = rt
            .store
            .clone()
            .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "Archive directory not configured"))?;
        (rt.db.clone(), store)
    };

    let report = tokio::task::spawn_blocking(move || {
        let report = db.rebuild_from_archive(&store)?;
        rebuild_graph_edges(&db, &store, &GraphConfig::default())?;
        Ok::<SyncReport, connectome_index::IndexError>(report)
    })
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(report))
}

pub async fn run_archive_doctor_route(State(state): State<AppState>) -> ApiResult<ArchiveDoctorReport> {
    let store = {
        let rt = state.runtime.read().await;
        rt.store
            .clone()
            .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "Archive directory not configured"))?
    };

    let report = tokio::task::spawn_blocking(move || run_archive_doctor(&store))
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(report))
}

pub async fn list_chats(
    State(state): State<AppState>,
    Query(q): Query<ListChatsQuery>,
) -> Response {
    let db = state.runtime.read().await.db.clone();
    let limit = q.limit.unwrap_or(200).min(5000);
    let offset = q.offset.unwrap_or(0);

    if let Some(search_text) = q.q.filter(|s| !s.trim().is_empty()) {
        let sq = SearchQuery {
            query: search_text,
            provider: q.provider,
            account_id: q.account_id,
            project_id: None,
            tags: q.tag.into_iter().collect(),
            date_from: None,
            date_to: None,
            only_active_branch: true,
            include_thinking: true,
            limit,
            offset,
        };
        let res = tokio::task::spawn_blocking(move || search_archive(&db, &sq)).await;
        return match res {
            Ok(Ok(hits)) => Json(hits).into_response(),
            Ok(Err(e)) => api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
            Err(e) => api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
        };
    }

    let res = tokio::task::spawn_blocking(move || db.list_chats(limit, offset)).await;
    match res {
        Ok(Ok(items)) => Json(items).into_response(),
        Ok(Err(e)) => api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
        Err(e) => api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

pub async fn search_chats_post(
    State(state): State<AppState>,
    Json(sq): Json<SearchQuery>,
) -> ApiResult<Vec<connectome_index::SearchHit>> {
    let db = state.runtime.read().await.db.clone();
    let hits = tokio::task::spawn_blocking(move || search_archive(&db, &sq))
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(hits))
}

pub async fn get_chat(
    State(state): State<AppState>,
    Path(chat_id): Path<String>,
) -> ApiResult<GetChatResponse> {
    let store = {
        let rt = state.runtime.read().await;
        rt.store
            .clone()
            .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "Archive directory not configured"))?
    };

    let (chat, annotation) = tokio::task::spawn_blocking(move || -> Result<_, _> {
        let chat_path = store
            .resolve_safe(&format!("chats/{chat_id}.json"))
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
        let chat_bytes = match fs::read(&chat_path) {
            Ok(b) => b,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Err(api_err(
                    StatusCode::NOT_FOUND,
                    format!("Chat '{chat_id}' not found"),
                ));
            }
            Err(err) => return Err(api_err(StatusCode::INTERNAL_SERVER_ERROR, err.to_string())),
        };
        let chat: ChatDocument = serde_json::from_slice(&chat_bytes)
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

        let ann_path = store
            .resolve_safe(&format!("annotations/{chat_id}.json"))
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
        let annotation = match fs::read(&ann_path) {
            Ok(ann_bytes) => Some(
                serde_json::from_slice::<ChatAnnotation>(&ann_bytes)
                    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?,
            ),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            Err(err) => return Err(api_err(StatusCode::INTERNAL_SERVER_ERROR, err.to_string())),
        };

        Ok((chat, annotation))
    })
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))??;

    let token_qs = state
        .auth_token
        .as_deref()
        .map(|t| format!("?token={t}"))
        .unwrap_or_default();
    let mut widget_urls = HashMap::new();
    for node in chat.nodes.values() {
        for w in &node.widgets {
            widget_urls.insert(
                w.sha256.clone(),
                format!("/api/v1/widgets/{}{}", w.sha256, token_qs),
            );
        }
    }

    Ok(Json(GetChatResponse {
        chat,
        annotation,
        widget_urls,
    }))
}

pub async fn save_annotation(
    State(state): State<AppState>,
    Path(chat_id): Path<String>,
    Json(mut annotation): Json<ChatAnnotation>,
) -> ApiResult<ChatAnnotation> {
    if annotation.chat_id.is_empty() {
        annotation.chat_id = chat_id;
    }

    let (db, store) = {
        let rt = state.runtime.read().await;
        let store = rt
            .store
            .clone()
            .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "Archive directory not configured"))?;
        (rt.db.clone(), store)
    };

    store
        .write_annotation(&annotation)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    tokio::task::spawn_blocking(move || {
        sync_from_archive(&db, &store)?;
        rebuild_graph_edges(&db, &store, &GraphConfig::default())?;
        Ok::<(), connectome_index::IndexError>(())
    })
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(annotation))
}

pub async fn toggle_pin_chat(
    State(state): State<AppState>,
    Path(chat_id): Path<String>,
    Json(req): Json<PinRequest>,
) -> ApiResult<serde_json::Value> {
    let (db, store) = {
        let rt = state.runtime.read().await;
        (rt.db.clone(), rt.store.clone())
    };
    let cid = chat_id.clone();
    let pinned = req.pinned;
    tokio::task::spawn_blocking(move || {
        if let Some(store) = store {
            let mut ann = store.read_annotation(&cid).ok().flatten().unwrap_or_else(|| {
                connectome_core::ChatAnnotation {
                    schema_version: connectome_core::CURRENT_ANNOTATION_SCHEMA,
                    chat_id: cid.clone(),
                    custom_title: None,
                    tags: Vec::new(),
                    pinned: false,
                    remote_pinned: false,
                    pinned_node_ids: Vec::new(),
                    notes_md: String::new(),
                    manual_links: Vec::new(),
                    updated_at: chrono::Utc::now(),
                }
            });
            ann.pinned = pinned;
            if !pinned {
                ann.remote_pinned = false;
            }
            ann.updated_at = chrono::Utc::now();
            store.write_annotation(&ann).map_err(|e| e.to_string())?;
            db.set_chat_pinned(&cid, ann.is_pinned())
                .map_err(|e| e.to_string())
        } else {
            db.set_chat_pinned(&cid, pinned).map_err(|e| e.to_string())
        }
    })
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;

    let _ = state
        .events_tx
        .send(ServerEvent::ArchiveUpdated(connectome_index::IndexUpdateEvent {
            updated_chat_ids: vec![chat_id],
            removed_chat_ids: Vec::new(),
            updated_annotation_chat_ids: Vec::new(),
        }));

    Ok(Json(serde_json::json!({ "ok": true })))
}

pub async fn list_tags(State(state): State<AppState>) -> ApiResult<Vec<TagCount>> {
    let db = state.runtime.read().await.db.clone();
    let tags = tokio::task::spawn_blocking(move || db.list_tags())
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(tags))
}

pub async fn get_graph_route(
    State(state): State<AppState>,
    Query(q): Query<GraphQuery>,
) -> ApiResult<GraphData> {
    let db = state.runtime.read().await.db.clone();
    let graph = tokio::task::spawn_blocking(move || get_graph(&db, q.min_weight))
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(graph))
}

pub async fn get_stats_route(
    State(state): State<AppState>,
    Query(q): Query<StatsQuery>,
) -> ApiResult<ArchiveStats> {
    let db = state.runtime.read().await.db.clone();
    let stats = tokio::task::spawn_blocking(move || get_archive_stats(&db, &q))
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(stats))
}

pub async fn rebuild_graph_route(State(state): State<AppState>) -> ApiResult<usize> {
    let (db, store) = {
        let rt = state.runtime.read().await;
        let store = rt
            .store
            .clone()
            .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "Archive directory not configured"))?;
        (rt.db.clone(), store)
    };
    let count = tokio::task::spawn_blocking(move || {
        rebuild_graph_edges(&db, &store, &GraphConfig::default())
    })
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(count))
}

pub async fn list_media_route(State(state): State<AppState>) -> ApiResult<Vec<MediaItem>> {
    let (db, store) = {
        let rt = state.runtime.read().await;
        let Some(store) = rt.store.clone() else {
            return Ok(Json(Vec::new()));
        };
        (rt.db.clone(), store)
    };
    let items = tokio::task::spawn_blocking(move || list_media_items(&db, &store))
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(items))
}

pub async fn serve_media(
    State(state): State<AppState>,
    Path(rel_or_sha): Path<String>,
    headers: HeaderMap,
) -> Response {
    let store = {
        let rt = state.runtime.read().await;
        match rt.store.clone() {
            Some(s) => s,
            None => {
                return api_err(StatusCode::BAD_REQUEST, "Archive directory not configured")
                    .into_response();
            }
        }
    };

    let clean = rel_or_sha.trim_start_matches('/');
    let resolved = if clean.starts_with("assets/") {
        store.resolve_safe(clean)
    } else {
        // Support both exact filename (`<sha256>.png`) and bare `<sha256>` lookup
        let direct = store.resolve_safe(&format!("assets/media/{clean}"));
        match direct {
            Ok(p) if p.exists() => Ok(p),
            _ => {
                let prefix = format!("{clean}.");
                let media_dir = store.root().join("assets/media");
                let found = fs::read_dir(&media_dir)
                    .ok()
                    .and_then(|entries| {
                        entries
                            .filter_map(|e| e.ok())
                            .find(|e| e.file_name().to_string_lossy().starts_with(&prefix))
                            .map(|e| e.path())
                    });
                match found {
                    Some(p) => Ok(p),
                    None => direct,
                }
            }
        }
    };

    let path = match resolved {
        Ok(p) => p,
        Err(e) => return api_err(StatusCode::BAD_REQUEST, e.to_string()).into_response(),
    };

    let bytes = match fs::read(&path) {
        Ok(b) => b,
        Err(_) => return (StatusCode::NOT_FOUND, "Media not found").into_response(),
    };

    let mime = mime_for_path(&path.to_string_lossy());
    let total = bytes.len();

    if let Some(range_hdr) = headers.get(RANGE).and_then(|v| v.to_str().ok())
        && let Some((start, end)) = parse_byte_range(range_hdr, total)
    {
        let slice = bytes[start..=end].to_vec();
        let slice_len = slice.len();
        let mut resp = Response::new(axum::body::Body::from(slice));
        *resp.status_mut() = StatusCode::PARTIAL_CONTENT;
        if let Ok(val) = HeaderValue::from_str(mime) {
            resp.headers_mut().insert(CONTENT_TYPE, val);
        }
        resp.headers_mut()
            .insert(ACCEPT_RANGES, HeaderValue::from_static("bytes"));
        if let Ok(val) = HeaderValue::from_str(&format!("bytes {start}-{end}/{total}")) {
            resp.headers_mut().insert(CONTENT_RANGE, val);
        }
        if let Ok(val) = HeaderValue::from_str(&slice_len.to_string()) {
            resp.headers_mut().insert(CONTENT_LENGTH, val);
        }
        resp.headers_mut()
            .insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
        return resp;
    }

    let mut resp = Response::new(axum::body::Body::from(bytes));
    *resp.status_mut() = StatusCode::OK;
    if let Ok(val) = HeaderValue::from_str(mime) {
        resp.headers_mut().insert(CONTENT_TYPE, val);
    }
    resp.headers_mut()
        .insert(ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    if let Ok(val) = HeaderValue::from_str(&total.to_string()) {
        resp.headers_mut().insert(CONTENT_LENGTH, val);
    }
    resp.headers_mut()
        .insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    resp
}

fn parse_byte_range(header: &str, total: usize) -> Option<(usize, usize)> {
    if total == 0 {
        return None;
    }
    let spec = header.trim().strip_prefix("bytes=")?;
    let (start_s, end_s) = spec.split(',').next()?.trim().split_once('-')?;
    if start_s.is_empty() {
        let suffix: usize = end_s.parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = total.saturating_sub(suffix);
        return Some((start, total - 1));
    }
    let start: usize = start_s.parse().ok()?;
    if start >= total {
        return None;
    }
    let end = if end_s.is_empty() {
        total - 1
    } else {
        end_s.parse::<usize>().ok()?.min(total - 1)
    };
    if end < start {
        return None;
    }
    Some((start, end))
}

pub async fn proxy_widget(
    State(state): State<AppState>,
    Path(sha256): Path<String>,
) -> Response {
    let target_url = {
        let rt = state.runtime.read().await;
        match &rt.widget_server {
            Some(ws) => ws.widget_url(sha256.trim_end_matches(".html")),
            None => {
                return api_err(StatusCode::SERVICE_UNAVAILABLE, "WidgetServer not running")
                    .into_response();
            }
        }
    };

    let upstream = match state.http_client.get(&target_url).send().await {
        Ok(r) => r,
        Err(e) => return api_err(StatusCode::BAD_GATEWAY, e.to_string()).into_response(),
    };

    let status = StatusCode::from_u16(upstream.status().as_u16()).unwrap_or(StatusCode::OK);
    let body = match upstream.bytes().await {
        Ok(b) => b,
        Err(e) => return api_err(StatusCode::BAD_GATEWAY, e.to_string()).into_response(),
    };

    let mut resp = Response::new(axum::body::Body::from(body));
    *resp.status_mut() = status;
    resp.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    resp.headers_mut()
        .insert(CONTENT_SECURITY_POLICY, HeaderValue::from_static(WIDGET_CSP));
    resp
}

pub async fn proxy_vendor(
    State(state): State<AppState>,
    Path(file): Path<String>,
) -> Response {
    let Some((sha256, ext)) = file.rsplit_once('.') else {
        return (StatusCode::NOT_FOUND, "Vendor asset not found").into_response();
    };
    let target_url = {
        let rt = state.runtime.read().await;
        match &rt.widget_server {
            Some(ws) => ws.vendor_url(sha256, ext),
            None => {
                return api_err(StatusCode::SERVICE_UNAVAILABLE, "WidgetServer not running")
                    .into_response();
            }
        }
    };

    let upstream = match state.http_client.get(&target_url).send().await {
        Ok(r) => r,
        Err(e) => return api_err(StatusCode::BAD_GATEWAY, e.to_string()).into_response(),
    };

    let status = StatusCode::from_u16(upstream.status().as_u16()).unwrap_or(StatusCode::OK);
    let content_type = upstream
        .headers()
        .get(CONTENT_TYPE)
        .cloned()
        .unwrap_or_else(|| HeaderValue::from_static("application/octet-stream"));
    let body = match upstream.bytes().await {
        Ok(b) => b,
        Err(e) => return api_err(StatusCode::BAD_GATEWAY, e.to_string()).into_response(),
    };

    let mut resp = Response::new(axum::body::Body::from(body));
    *resp.status_mut() = status;
    resp.headers_mut().insert(CONTENT_TYPE, content_type);
    resp.headers_mut()
        .insert(CONTENT_SECURITY_POLICY, HeaderValue::from_static(WIDGET_CSP));
    resp.headers_mut()
        .insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    resp
}

pub async fn get_widget_source(
    State(state): State<AppState>,
    Path(sha256): Path<String>,
) -> ApiResult<String> {
    let store = {
        let rt = state.runtime.read().await;
        rt.store
            .clone()
            .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "Archive directory not configured"))?
    };

    let clean_hash = sha256.trim_end_matches(".html");
    let path = store
        .resolve_safe(&format!("widgets/{clean_hash}.html"))
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    let src = fs::read_to_string(&path)
        .map_err(|_| api_err(StatusCode::NOT_FOUND, "Widget source not found"))?;
    Ok(Json(src))
}

#[derive(Debug, Deserialize)]
pub struct ExportChatParams {
    pub format: Option<String>,
    pub thinking: Option<bool>,
    pub images: Option<bool>,
}

pub async fn export_chat(
    State(state): State<AppState>,
    Path(chat_id): Path<String>,
    Query(params): Query<ExportChatParams>,
) -> Result<Response, (StatusCode, Json<ApiErrorBody>)> {
    let store = {
        let rt = state.runtime.read().await;
        rt.store
            .clone()
            .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "Archive directory not configured"))?
    };

    let chat_path = store
        .resolve_safe(&format!("chats/{chat_id}.json"))
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    let chat_bytes = fs::read(&chat_path)
        .map_err(|_| api_err(StatusCode::NOT_FOUND, format!("Chat not found: {chat_id}")))?;
    let chat: ChatDocument = serde_json::from_slice(&chat_bytes)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let annotation = store.read_annotation(&chat_id).ok().flatten();

    let include_thinking = params.thinking.unwrap_or(true);
    let include_images = params.images.unwrap_or(true);
    let format = params.format.as_deref().unwrap_or("md");

    let safe_slug: String = chat
        .title
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .take(48)
        .collect();
    let base_name = if safe_slug.trim_matches('_').is_empty() {
        chat.id.clone()
    } else {
        safe_slug.trim_matches('_').to_string()
    };

    let md_opts = connectome_core::MarkdownExportOptions {
        include_thinking,
        ..connectome_core::MarkdownExportOptions::default()
    };

    let (bytes, mime, ext): (Vec<u8>, &'static str, &'static str) = match format {
        "html" => {
            let html = connectome_core::export_chat_to_html(
                &chat,
                annotation.as_ref(),
                Some(&store),
                include_thinking,
                include_images,
            )
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
            (html.into_bytes(), "text/html; charset=utf-8", "html")
        }
        "md-zip" | "zip" => {
            let zip = connectome_core::export_chat_to_obsidian_zip(
                &chat,
                annotation.as_ref(),
                Some(&store),
                &md_opts,
                include_images,
            )
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
            (zip, "application/zip", "zip")
        }
        _ => {
            let md = connectome_core::export_chat_to_markdown_with_images(
                &chat,
                annotation.as_ref(),
                Some(&store),
                &md_opts,
                include_images,
            )
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
            (md.into_bytes(), "text/markdown; charset=utf-8", "md")
        }
    };

    let mut resp = Response::new(axum::body::Body::from(bytes));
    *resp.status_mut() = StatusCode::OK;
    if let Ok(ct) = HeaderValue::from_str(mime) {
        resp.headers_mut().insert(CONTENT_TYPE, ct);
    }
    if let Ok(cd) = HeaderValue::from_str(&format!(
        "attachment; filename=\"{base_name}.{ext}\""
    )) {
        resp.headers_mut().insert(CONTENT_DISPOSITION, cd);
    }
    Ok(resp)
}

#[derive(Debug, Serialize)]
pub struct ReharvestWidgetsResponse {
    pub harvested: usize,
}

#[derive(Debug, Deserialize)]
pub struct MapRouteQuery {
    pub from: String,
    pub to: String,
}

pub async fn reharvest_chat_widgets(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<ReharvestWidgetsResponse> {
    let store = {
        let rt = state.runtime.read().await;
        match rt.store.clone() {
            Some(s) => s,
            None => {
                return Err(api_err(
                    StatusCode::BAD_REQUEST,
                    "Archive directory not configured",
                ));
            }
        }
    };

    let mut doc = store
        .read_chat(&id)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| api_err(StatusCode::NOT_FOUND, "Chat not found"))?;

    let harvester = VendorHarvester::with_defaults()
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let harvested = harvester.harvest_chat_widgets(&store, &mut doc).await;

    if harvested > 0 {
        let _ = doc.refresh_content_hash();
        store
            .write_chat(&doc)
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        let db = state.runtime.read().await.db.clone();
        let store_c = store.clone();
        let _ = tokio::task::spawn_blocking(move || sync_from_archive(&db, &store_c)).await;
    }

    Ok(Json(ReharvestWidgetsResponse { harvested }))
}

#[derive(Debug, Deserialize)]
pub struct RefetchChatVideoRequest {
    pub node_id: String,
    #[serde(default)]
    pub attachment_id: Option<String>,
}

pub async fn refetch_chat_video(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<RefetchChatVideoRequest>,
) -> ApiResult<ChatDocument> {
    let (store, db, local_cache_dir) = {
        let rt = state.runtime.read().await;
        match rt.store.clone() {
            Some(s) => (s, rt.db.clone(), rt.local_cache_dir.clone()),
            None => {
                return Err(api_err(
                    StatusCode::BAD_REQUEST,
                    "Archive directory not configured",
                ));
            }
        }
    };
    let updated = connectome_core::refetch_gemini_video_for_chat(
        &store,
        &local_cache_dir,
        &id,
        &req.node_id,
        req.attachment_id.as_deref(),
    )
    .await
    .map_err(|e| api_err(StatusCode::BAD_GATEWAY, e.to_string()))?;
    let store_c = store.clone();
    let _ = tokio::task::spawn_blocking(move || sync_from_archive(&db, &store_c)).await;
    Ok(Json(updated))
}

pub async fn serve_map_tile(
    State(state): State<AppState>,
    Path((z, x, y)): Path<(u32, u32, String)>,
) -> Response {
    let Ok(y_num) = y.trim_end_matches(".png").parse::<u32>() else {
        return (StatusCode::BAD_REQUEST, "Invalid tile y").into_response();
    };
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    match fetch_and_cache_osm_tile(&cache_dir, z, x, y_num).await {
        Ok(bytes) => {
            let mut resp = Response::new(axum::body::Body::from(bytes));
            *resp.status_mut() = StatusCode::OK;
            resp.headers_mut()
                .insert(CONTENT_TYPE, HeaderValue::from_static("image/png"));
            resp.headers_mut().insert(
                axum::http::header::CACHE_CONTROL,
                HeaderValue::from_static("public, max-age=604800"),
            );
            resp.headers_mut()
                .insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
            resp
        }
        Err(_) => (StatusCode::BAD_GATEWAY, "Tile unavailable").into_response(),
    }
}

pub async fn get_map_route_route(
    Query(q): Query<MapRouteQuery>,
) -> ApiResult<Option<MapRouteGeometry>> {
    let from = parse_lat_lng_pair(&q.from)
        .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "Invalid 'from' coordinate"))?;
    let to = parse_lat_lng_pair(&q.to)
        .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "Invalid 'to' coordinate"))?;
    let route = fetch_osrm_route(from, to).await.unwrap_or(None);
    Ok(Json(route))
}

pub async fn sse_events(
    State(state): State<AppState>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let rx = state.events_tx.subscribe();
    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
        loop {
            match rx.recv().await {
                Ok(evt) => {
                    let event_name = match &evt {
                        ServerEvent::ArchiveUpdated(_) => "archive-updated",
                        ServerEvent::SyncProgress(_) => "gemini-sync-progress",
                        ServerEvent::AiEmbeddingProgress { .. } => "ai-embedding-progress",
                        ServerEvent::CloudSyncProgress(_) => "cloud-sync-progress",
                    };
                    let data = match &evt {
                        ServerEvent::ArchiveUpdated(p) => {
                            serde_json::to_string(p).unwrap_or_default()
                        }
                        ServerEvent::SyncProgress(p) => {
                            serde_json::to_string(p).unwrap_or_default()
                        }
                        ServerEvent::CloudSyncProgress(p) => {
                            serde_json::to_string(p).unwrap_or_default()
                        }
                        ServerEvent::AiEmbeddingProgress {
                            embedded_chats,
                            total_chats,
                        } => serde_json::json!({
                            "embedded_chats": embedded_chats,
                            "total_chats": total_chats,
                        })
                        .to_string(),
                    };
                    let sse_evt = Event::default().event(event_name).data(data);
                    return Some((Ok(sse_evt), rx));
                }
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    });

    Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("keep-alive"),
    )
}
