use std::net::SocketAddr;
use std::sync::Arc;

use connectome_core::ArchiveStore;
use axum::Router;
use axum::extract::{Path, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tracing::debug;

use crate::WidgetError;
use crate::harvester::is_allowed_vendor_ext;

pub const WIDGET_CSP: &str = "default-src 'self' 'unsafe-inline' 'unsafe-eval' data: blob:; connect-src 'none'; frame-ancestors 'self' http://localhost:* http://127.0.0.1:* http://tauri.localhost tauri://localhost https://tauri.localhost;";

static X_CONTENT_TYPE_OPTIONS: HeaderName = HeaderName::from_static("x-content-type-options");

#[derive(Clone)]
struct ServerState {
    store: ArchiveStore,
    token: Arc<str>,
}

pub struct WidgetServerHandle {
    addr: SocketAddr,
    token: String,
    shutdown_tx: Option<oneshot::Sender<()>>,
    join_handle: Option<JoinHandle<()>>,
}

impl WidgetServerHandle {
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn widget_url(&self, sha256: &str) -> String {
        format!("http://{}/{}/w/{sha256}.html", self.addr, self.token)
    }

    pub fn vendor_url(&self, sha256: &str, ext: &str) -> String {
        format!("http://{}/{}/vendor/{sha256}.{ext}", self.addr, self.token)
    }

    pub async fn shutdown(mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.join_handle.take() {
            let _ = handle.await;
        }
    }
}

impl Drop for WidgetServerHandle {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
    }
}

pub struct WidgetServer;

impl WidgetServer {
    /// Starts an isolated Axum widget server on `127.0.0.1:0` with a random session token.
    pub async fn start(store: ArchiveStore) -> Result<WidgetServerHandle, WidgetError> {
        let token = generate_session_token()?;
        let state = ServerState {
            store,
            token: Arc::from(token.as_str()),
        };

        let app = Router::new()
            .route("/{token}/w/{file}", get(serve_widget))
            .route("/{token}/vendor/{file}", get(serve_vendor))
            .with_state(state);

        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();

        let join_handle = tokio::spawn(async move {
            let server = axum::serve(listener, app).with_graceful_shutdown(async move {
                let _ = shutdown_rx.await;
            });
            if let Err(err) = server.await {
                debug!("WidgetServer stopped with error: {err}");
            }
        });

        Ok(WidgetServerHandle {
            addr,
            token,
            shutdown_tx: Some(shutdown_tx),
            join_handle: Some(join_handle),
        })
    }
}

async fn serve_widget(
    State(state): State<ServerState>,
    Path((token, file)): Path<(String, String)>,
) -> Response {
    if !constant_time_eq(&token, &state.token) {
        return StatusCode::FORBIDDEN.into_response();
    }

    let Some(sha256) = file.strip_suffix(".html") else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !is_valid_sha256_hex(sha256) {
        return StatusCode::NOT_FOUND.into_response();
    }

    let rel = format!("widgets/{sha256}.html");
    let Ok(path) = state.store.resolve_safe(&rel) else {
        return StatusCode::NOT_FOUND.into_response();
    };

    let Ok(bytes) = tokio::fs::read(&path).await else {
        return StatusCode::NOT_FOUND.into_response();
    };

    build_asset_response(bytes, "text/html; charset=utf-8")
}

async fn serve_vendor(
    State(state): State<ServerState>,
    Path((token, file)): Path<(String, String)>,
) -> Response {
    if !constant_time_eq(&token, &state.token) {
        return StatusCode::FORBIDDEN.into_response();
    }

    let Some((sha256, ext)) = file.rsplit_once('.') else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !is_valid_sha256_hex(sha256) || !is_allowed_vendor_ext(ext) {
        return StatusCode::NOT_FOUND.into_response();
    }

    let rel = format!("assets/vendor/{sha256}.{ext}");
    let Ok(path) = state.store.resolve_safe(&rel) else {
        return StatusCode::NOT_FOUND.into_response();
    };

    let Ok(bytes) = tokio::fs::read(&path).await else {
        return StatusCode::NOT_FOUND.into_response();
    };

    build_asset_response(bytes, content_type_for_ext(ext))
}

fn build_asset_response(bytes: Vec<u8>, content_type: &'static str) -> Response {
    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static(content_type));
    headers.insert(
        X_CONTENT_TYPE_OPTIONS.clone(),
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(WIDGET_CSP),
    );
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    (StatusCode::OK, headers, bytes).into_response()
}

fn content_type_for_ext(ext: &str) -> &'static str {
    match ext {
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "json" | "map" => "application/json; charset=utf-8",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.bytes().zip(b.bytes()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn generate_session_token() -> Result<String, WidgetError> {
    let mut buf = [0u8; 32];
    getrandom::getrandom(&mut buf).map_err(|e| WidgetError::RandomToken(e.to_string()))?;
    Ok(hex::encode(buf))
}
