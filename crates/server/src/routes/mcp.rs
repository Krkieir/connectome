use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use connectome_mcp::{McpContext, handle_jsonrpc_line};

use crate::routes::api::api_err;
use crate::state::AppState;

/// Streamable HTTP MCP endpoint (`POST /mcp`).
/// Protected by `require_auth` Bearer middleware. Remote access defaults to read-only
/// unless `--mcp-allow-write` / `CONNECTOME_MCP_ALLOW_WRITE=1` is explicitly enabled.
pub async fn handle_mcp_http(
    State(state): State<AppState>,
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

    let ctx = McpContext::from_shared(store, db, state.mcp_allow_write);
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
