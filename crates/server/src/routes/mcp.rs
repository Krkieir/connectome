use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use connectome_ai::{GATEWAY_HEADER, GatewayError, McpGatewayConfig, McpGatewayView, McpToolInfo};
use connectome_mcp::{McpContext, handle_jsonrpc_line};

use crate::routes::api::{ApiErrorBody, ApiResult, api_err};
use crate::state::AppState;

/// Streamable HTTP MCP endpoint (`POST /mcp`).
/// Protected by `require_auth` Bearer middleware. Remote access defaults to read-only
/// unless `--mcp-allow-write` / `CONNECTOME_MCP_ALLOW_WRITE=1` is explicitly enabled.
pub async fn handle_mcp_http(
    State(state): State<AppState>,
    req_headers: HeaderMap,
    body: String,
) -> Response {
    let (store, db) = {
        let rt = state.runtime.read().await;
        let Some(store) = rt.store.clone() else {
            return api_err(
                StatusCode::PRECONDITION_FAILED,
                "Archive directory not configured",
            )
            .into_response();
        };
        (store, rt.db.clone())
    };

    // A request from another gateway gets no external tools, so two gateways cannot loop.
    let gateway = state
        .active_gateway()
        .filter(|_| !req_headers.contains_key(GATEWAY_HEADER));
    let ctx =
        McpContext::from_shared(store, db, state.mcp_allow_write).with_gateway(gateway.cloned());
    match handle_jsonrpc_line(body.trim(), &ctx).await {
        Some(resp_json) => {
            let mut headers = HeaderMap::new();
            headers.insert(
                header::CONTENT_TYPE,
                header::HeaderValue::from_static("application/json"),
            );
            (StatusCode::OK, headers, resp_json).into_response()
        }
        None => StatusCode::ACCEPTED.into_response(),
    }
}

fn gateway_err(e: GatewayError) -> (StatusCode, Json<ApiErrorBody>) {
    let status = match e {
        GatewayError::Config(_) => StatusCode::BAD_REQUEST,
        _ => StatusCode::BAD_GATEWAY,
    };
    api_err(status, e.to_string())
}

fn require_active(state: &AppState) -> Result<(), (StatusCode, Json<ApiErrorBody>)> {
    if state.active_gateway().is_some() {
        Ok(())
    } else {
        Err(api_err(
            StatusCode::FORBIDDEN,
            "MCP gateway is disabled while the server runs without authentication",
        ))
    }
}

fn gateway_view(state: &AppState) -> ApiResult<McpGatewayView> {
    state
        .mcp_gateway
        .view(state.active_gateway().is_some(), state.mcp_allow_stdio_config)
        .map(Json)
        .map_err(gateway_err)
}

pub async fn get_mcp_servers(State(state): State<AppState>) -> ApiResult<McpGatewayView> {
    gateway_view(&state)
}

pub async fn save_mcp_servers(
    State(state): State<AppState>,
    Json(config): Json<McpGatewayConfig>,
) -> ApiResult<McpGatewayView> {
    require_active(&state)?;
    state
        .mcp_gateway
        .save_from_client(config, state.mcp_allow_stdio_config)
        .await
        .map_err(gateway_err)?;
    gateway_view(&state)
}

pub async fn probe_mcp_server(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Vec<McpToolInfo>> {
    require_active(&state)?;
    state.mcp_gateway.probe(&id).await.map(Json).map_err(gateway_err)
}
