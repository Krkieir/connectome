use axum::extract::{Request, State};
use axum::http::header::AUTHORIZATION;
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::state::AppState;

pub async fn require_auth(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    let Some(expected) = state.auth_token.as_deref() else {
        return next.run(req).await;
    };

    // Check Authorization: Bearer <token>
    if let Some(auth_hdr) = req.headers().get(AUTHORIZATION).and_then(|v| v.to_str().ok())
        && let Some(token) = auth_hdr.strip_prefix("Bearer ")
        && constant_time_eq(token.trim().as_bytes(), expected.as_bytes())
    {
        return next.run(req).await;
    }

    // Fallback: ?token=<token> for EventSource / <img> / <iframe>
    if let Some(query) = req.uri().query() {
        for pair in query.split('&') {
            if let Some(val) = pair.strip_prefix("token=")
                && constant_time_eq(val.as_bytes(), expected.as_bytes())
            {
                return next.run(req).await;
            }
        }
    }

    (
        StatusCode::UNAUTHORIZED,
        axum::Json(serde_json::json!({ "error": "Unauthorized: invalid or missing Bearer token" })),
    )
        .into_response()
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}
