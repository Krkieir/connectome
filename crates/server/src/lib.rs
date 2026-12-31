pub mod assets;
pub mod auth;
pub mod config;
pub mod routes;
pub mod state;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::Arc;

use axum::middleware;
use axum::routing::{get, post, put};
use axum::Router;
use connectome_ai::McpGateway;
use connectome_core::{ArchiveStore, AutoSyncStatus, load_auto_sync_config};
use connectome_index::{
    ArchiveWatcher, GraphConfig, IndexDb, IndexError, rebuild_graph_edges, sync_from_archive,
};
use connectome_widgets::WidgetServer;
use tokio::sync::{broadcast, Notify, RwLock};
use tower_http::cors::CorsLayer;
use tower_http::trace::TraceLayer;

use crate::assets::serve_spa;
use crate::auth::require_auth;
use crate::config::load_or_init_config;
use crate::routes::{ai, api, cloud_sync, mcp, projects, sync, sync_ext};
use crate::state::{AppState, ServerEvent, ServerRuntime};

#[derive(Debug, Clone)]
pub struct ServerInitOptions {
    pub archive_dir: Option<PathBuf>,
    pub local_cache_dir: PathBuf,
    pub env_token: Option<String>,
    pub no_auth: bool,
    pub mcp_allow_write: bool,
}

pub async fn init_app_state(opts: ServerInitOptions) -> Result<AppState, IndexError> {
    let persisted = load_or_init_config(
        &opts.local_cache_dir,
        opts.archive_dir.as_deref(),
        opts.env_token.as_deref(),
        opts.no_auth,
    )?;

    let db_path = opts.local_cache_dir.join("cache.sqlite");
    let db = Arc::new(IndexDb::open(&db_path)?);
    let (events_tx, _) = broadcast::channel::<ServerEvent>(128);

    let mut store_opt = None;
    let mut widget_opt = None;
    let mut watcher_opt = None;
    let mut initial_change_rx = None;

    if let Some(ref archive_dir) = persisted.archive_dir {
        let store = ArchiveStore::new(archive_dir);
        store.ensure_layout()?;

        let db_sync = db.clone();
        let store_sync = store.clone();
        tokio::task::spawn_blocking(move || {
            sync_from_archive(&db_sync, &store_sync)?;
            rebuild_graph_edges(&db_sync, &store_sync, &GraphConfig::default())?;
            Ok::<(), IndexError>(())
        })
        .await
        .map_err(|e| IndexError::Io(std::io::Error::other(e.to_string())))??;

        widget_opt = WidgetServer::start(store.clone()).await.ok();

        if let Ok(watcher_db) = IndexDb::open(&db_path)
            && let Ok(w) = ArchiveWatcher::start(watcher_db, store.clone())
        {
            let mut rx = w.subscribe();
            initial_change_rx = Some(w.subscribe_changes());
            let tx = events_tx.clone();
            tokio::spawn(async move {
                while let Ok(evt) = rx.recv().await {
                    let _ = tx.send(ServerEvent::ArchiveUpdated(evt));
                }
            });
            watcher_opt = Some(w);
        }

        store_opt = Some(store);
    }

    let auth_token = if persisted.auth_enabled && !opts.no_auth {
        persisted.bearer_token
    } else {
        None
    };

    let mcp_gateway = Arc::new(McpGateway::new(&opts.local_cache_dir));
    let initial_auto_sync_cfg = load_auto_sync_config(&opts.local_cache_dir);
    let runtime = ServerRuntime {
        local_cache_dir: opts.local_cache_dir,
        archive_dir: persisted.archive_dir,
        store: store_opt,
        db,
        widget_server: widget_opt,
        watcher: watcher_opt,
    };

    let state = AppState {
        runtime: Arc::new(RwLock::new(runtime)),
        events_tx,
        sync_in_progress: Arc::new(AtomicBool::new(false)),
        sync_cancel: Arc::new(AtomicBool::new(false)),
        last_sync_progress: Arc::new(RwLock::new(None)),
        auto_sync_status: Arc::new(RwLock::new(AutoSyncStatus::from_config(
            &initial_auto_sync_cfg,
        ))),
        auto_sync_notify: Arc::new(Notify::new()),
        cloud_sync_in_progress: Arc::new(AtomicBool::new(false)),
        cloud_sync_cancel: Arc::new(AtomicBool::new(false)),
        cloud_sync_change_pending: Arc::new(AtomicBool::new(false)),
        cloud_sync_last_finished_ms: Arc::new(AtomicU64::new(0)),
        last_cloud_sync_progress: Arc::new(RwLock::new(None)),
        cloud_sync_notify: Arc::new(Notify::new()),
        auth_token,
        mcp_allow_write: opts.mcp_allow_write
            || env_flag("CONNECTOME_MCP_ALLOW_WRITE"),
        mcp_gateway,
        mcp_allow_stdio_config: env_flag("CONNECTOME_MCP_ALLOW_STDIO_CONFIG"),
        http_client: reqwest::Client::new(),
    };
    if let Some(mut change_rx) = initial_change_rx {
        let state_for_changes = state.clone();
        tokio::spawn(async move {
            loop {
                match change_rx.recv().await {
                    Ok(()) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        cloud_sync::request_cloud_sync_on_change(&state_for_changes);
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });
    }
    sync::spawn_auto_sync_scheduler(state.clone());
    cloud_sync::spawn_cloud_sync_scheduler(state.clone());
    Ok(state)
}

fn env_flag(name: &str) -> bool {
    std::env::var(name)
        .ok()
        .is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes"))
}

pub fn build_router(state: AppState) -> Router {
    let protected_api = Router::new()
        .route("/config", get(api::get_config).post(api::set_config))
        .route("/config/archive-dir", post(api::set_config))
        .route("/index/rebuild", post(api::rebuild_index))
        .route("/archive/doctor", get(api::run_archive_doctor_route))
        .route("/chats", get(api::list_chats))
        .route("/search", post(api::search_chats_post))
        .route("/chats/{id}", get(api::get_chat))
        .route("/chats/{id}/export", get(api::export_chat))
        .route("/chats/{id}/annotation", post(api::save_annotation))
        .route("/chats/{id}/pin", post(api::toggle_pin_chat))
        .route("/chats/{id}/reharvest-widgets", post(api::reharvest_chat_widgets))
        .route("/chats/{id}/refetch-video", post(api::refetch_chat_video))
        .route("/maps/tile/{z}/{x}/{y}", get(api::serve_map_tile))
        .route("/maps/route", get(api::get_map_route_route))
        .route("/annotations/{id}", put(api::save_annotation))
        .route("/tags", get(api::list_tags))
        .route("/graph", get(api::get_graph_route))
        .route("/graph/rebuild", post(api::rebuild_graph_route))
        .route("/stats", get(api::get_stats_route))
        .route("/media", get(api::list_media_route))
        .route("/media/{*path}", get(api::serve_media))
        .route("/widgets/{sha256}", get(api::proxy_widget))
        .route("/widgets/{sha256}/source", get(api::get_widget_source))
        .route("/vendor/{file}", get(api::proxy_vendor))
        .route("/sync", post(sync::start_gemini_sync))
        .route("/sync/gemini", post(sync::start_gemini_sync))
        .route("/sync/gemini/cancel", post(sync::cancel_gemini_sync))
        .route("/sync/gemini/auth", get(sync::get_gemini_auth))
        .route("/sync/gemini/cookies", post(sync::set_gemini_cookies))
        .route("/sync/gemini/accounts", get(sync::list_google_accounts))
        .route("/sync/gemini/accounts/switch", post(sync::switch_google_account))
        .route("/sync/gemini/accounts/remove", post(sync::remove_google_account))
        .route("/sync/gemini/accounts/rename", post(sync::rename_google_account))
        .route("/sync/gemini/logout", post(sync::logout_gemini))
        .route("/sync/chatgpt", post(sync::start_chatgpt_sync))
        .route("/sync/chatgpt/cancel", post(sync::cancel_chatgpt_sync))
        .route(
            "/sync/chatgpt/auth",
            get(sync::get_chatgpt_auth).post(sync::set_chatgpt_auth),
        )
        .route("/sync/chatgpt/logout", post(sync::logout_chatgpt))
        .route("/sync/deepseek", post(sync_ext::start_deepseek_sync))
        .route("/sync/deepseek/cancel", post(sync_ext::cancel_deepseek_sync))
        .route(
            "/sync/deepseek/auth",
            get(sync_ext::get_deepseek_auth).post(sync_ext::set_deepseek_auth),
        )
        .route("/sync/deepseek/logout", post(sync_ext::logout_deepseek))
        .route("/sync/deepseek/login", post(sync_ext::start_deepseek_cdp_login))
        .route("/sync/perplexity", post(sync_ext::start_perplexity_sync))
        .route("/sync/perplexity/cancel", post(sync_ext::cancel_perplexity_sync))
        .route(
            "/sync/perplexity/auth",
            get(sync_ext::get_perplexity_auth).post(sync_ext::set_perplexity_auth),
        )
        .route("/sync/perplexity/logout", post(sync_ext::logout_perplexity))
        .route("/sync/perplexity/login", post(sync_ext::start_perplexity_cdp_login))
        .route("/sync/grok", post(sync_ext::start_grok_sync))
        .route("/sync/grok/cancel", post(sync_ext::cancel_grok_sync))
        .route(
            "/sync/grok/auth",
            get(sync_ext::get_grok_auth).post(sync_ext::set_grok_auth),
        )
        .route("/sync/grok/logout", post(sync_ext::logout_grok))
        .route("/sync/grok/login", post(sync_ext::start_grok_cdp_login))
        .route("/sync/gemini/login", post(sync_ext::start_gemini_cdp_login))
        .route("/sync/chatgpt/login", post(sync_ext::start_chatgpt_cdp_login))
        .route("/sync/antigravity", post(sync::start_antigravity_sync))
        .route("/providers", get(sync::get_providers))
        .route("/providers/health", get(sync::get_providers_health))
        .route(
            "/sync/providers/{provider}/accounts",
            get(sync_ext::list_provider_accounts_route)
                .post(sync_ext::upsert_provider_account_route),
        )
        .route(
            "/sync/providers/{provider}/accounts/{account_id}/activate",
            post(sync_ext::activate_provider_account_route),
        )
        .route(
            "/sync/providers/{provider}/accounts/{account_id}",
            axum::routing::patch(sync_ext::rename_provider_account_route)
                .delete(sync_ext::remove_provider_account_route),
        )
        .route("/sync/provider/{provider}", post(sync::start_provider_sync))
        .route(
            "/sync/provider/{provider}/cancel",
            post(sync::cancel_provider_sync),
        )
        .route(
            "/sync/provider/{provider}/login",
            post(sync_ext::start_provider_cdp_login),
        )
        .route(
            "/sync/provider/{provider}/login/status",
            get(sync_ext::get_provider_cdp_login_status),
        )
        .route("/import/chatgpt", post(sync::import_chatgpt_json))
        .route(
            "/import/chatgpt/zip",
            post(sync::import_chatgpt_zip).layer(axum::extract::DefaultBodyLimit::disable()),
        )
        .route("/import/deepseek", post(sync::import_deepseek_json))
        .route("/import/perplexity", post(sync::import_perplexity_json))
        .route("/import/grok", post(sync::import_grok_json))
        .route(
            "/import/grok/zip",
            post(sync::import_grok_zip).layer(axum::extract::DefaultBodyLimit::disable()),
        )
        .route("/sync/myactivity", post(sync::start_myactivity_sync))
        .route("/sync/status", get(sync::get_sync_status))
        .route(
            "/sync/auto",
            get(sync::get_auto_sync_status).post(sync::save_auto_sync_config_route),
        )
        .route("/sync/auto/run-now", post(sync::trigger_auto_sync_now))
        .route("/cloud/status", get(cloud_sync::get_cloud_status))
        .route("/cloud/config", put(cloud_sync::save_cloud_config))
        .route("/cloud/filen/login", post(cloud_sync::filen_login))
        .route("/cloud/webdav/login", post(cloud_sync::webdav_login))
        .route("/cloud/seafile/login", post(cloud_sync::seafile_login))
        .route("/cloud/oauth/start", post(cloud_sync::cloud_oauth_start))
        .route("/cloud/oauth/complete", post(cloud_sync::cloud_oauth_complete))
        .route("/cloud/{provider}/logout", post(cloud_sync::cloud_logout))
        .route(
            "/cloud/{provider}/folders/list",
            post(cloud_sync::cloud_list_folders),
        )
        .route(
            "/cloud/{provider}/folders/create",
            post(cloud_sync::cloud_create_folder),
        )
        .route("/cloud/sync", post(cloud_sync::cloud_sync_now))
        .route("/cloud/cancel", post(cloud_sync::cloud_cancel_sync))
        .route("/ai/config", get(ai::get_ai_config).post(ai::save_ai_config))
        .route("/ai/models", post(ai::list_ai_models))
        .route("/ai/agent", post(ai::ai_agent_sse))
        .route("/ai/cli", get(ai::get_cli_agents))
        .route("/ai/cli/chat", post(ai::cli_agent_chat_sse))
        .route("/ai/ask", post(ai::ai_ask_sse))
        .route("/ai/synthesize", post(ai::ai_synthesize_sse))
        .route("/ai/batch-tag/preview", post(ai::ai_batch_tag_preview))
        .route("/ai/batch-tag/apply", post(ai::ai_batch_tag_apply))
        .route("/ai/chat/{id}/action", post(ai::ai_chat_action))
        .route("/ai/chat/{id}/fork", post(ai::fork_chat_route))
        .route("/ai/chat/{id}/continue", post(ai::ai_continue_chat_sse))
        .route("/ai/embeddings/status", get(ai::ai_embedding_status))
        .route("/ai/embeddings/rebuild", post(ai::ai_rebuild_embeddings))
        .route(
            "/projects",
            get(projects::list_projects_route).post(projects::create_project_route),
        )
        .route("/projects/inbox", get(projects::list_inbox_route))
        .route("/projects/merge", post(projects::merge_projects_route))
        .route(
            "/projects/{id}",
            get(projects::get_project_route)
                .patch(projects::update_project_route)
                .delete(projects::delete_project_route),
        )
        .route("/projects/{id}/chats", get(projects::list_project_chats_route))
        .route(
            "/projects/{id}/export",
            get(projects::export_project_obsidian_zip_route),
        )
        .route(
            "/projects/{id}/chats/{chat_id}",
            post(projects::pin_chat_to_project_route).delete(projects::unpin_chat_from_project_route),
        )
        .route(
            "/chats/{chat_id}/project-context",
            get(projects::get_chat_project_context_route),
        )
        .route(
            "/ai/projects/extract-passports",
            post(projects::ai_extract_passports_sse),
        )
        .route(
            "/ai/projects/synthesize/preview",
            post(projects::ai_synthesize_projects_preview),
        )
        .route(
            "/ai/projects/synthesize/apply",
            post(projects::ai_synthesize_projects_apply),
        )
        .route(
            "/ai/projects/route/{chat_id}",
            post(projects::ai_route_chat_to_project),
        )
        .route(
            "/mcp/servers",
            get(mcp::get_mcp_servers).post(mcp::save_mcp_servers),
        )
        .route("/mcp/servers/{id}/probe", post(mcp::probe_mcp_server))
        .route("/events", get(api::sse_events))
        .route_layer(middleware::from_fn_with_state(state.clone(), require_auth));

    let api_router = Router::new()
        .route("/status", get(api::get_status))
        .merge(protected_api);

    let mcp_router = Router::new()
        .route("/mcp", post(mcp::handle_mcp_http))
        .route_layer(middleware::from_fn_with_state(state.clone(), require_auth));

    Router::new()
        .nest("/api/v1", api_router)
        .merge(mcp_router)
        .fallback(serve_spa)
        .layer(CorsLayer::permissive())
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}
