use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::State;
use axum::http::{HeaderMap, Request, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use connectome_core::ArchiveStore;
use connectome_server::state::AppState;
use connectome_server::{ServerInitOptions, build_router, init_app_state};
use serde_json::{Value, json};
use tower::ServiceExt;

const TOKEN: &str = "gw-secret";

async fn state(tag: &str, no_auth: bool) -> (AppState, PathBuf) {
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test_tmp")
        .join(format!("{tag}_{}", chrono::Utc::now().timestamp_nanos_opt().unwrap_or(1)));
    fs::create_dir_all(base.join("cache")).expect("mkdir");
    ArchiveStore::new(base.join("archive")).ensure_layout().expect("layout");
    let mut state = init_app_state(ServerInitOptions {
        archive_dir: Some(base.join("archive")),
        local_cache_dir: base.join("cache"),
        env_token: (!no_auth).then(|| TOKEN.to_string()),
        no_auth,
        mcp_allow_write: false,
    })
    .await
    .expect("state");
    state.mcp_allow_stdio_config = false;
    (state, base.join("cache"))
}

async fn send(app: &Router, method: &str, uri: &str, body: Value, hop: bool) -> (StatusCode, Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
        .header(header::CONTENT_TYPE, "application/json");
    if hop {
        req = req.header(connectome_ai::GATEWAY_HEADER, "1");
    }
    let resp = app
        .clone()
        .oneshot(req.body(Body::from(body.to_string())).expect("req"))
        .await
        .expect("resp");
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), 1 << 20).await.expect("body");
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

/// External server: requires a header, issues sessions, answers calls as SSE and forgets the
/// first session after `initialize` to exercise reconnection.
async fn mock_mcp(State(inits): State<Arc<AtomicUsize>>, headers: HeaderMap, body: String) -> Response {
    if headers.get("x-api-key").and_then(|v| v.to_str().ok()) != Some("k3y") {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let req: Value = serde_json::from_str(&body).expect("json");
    let Some(id) = req.get("id") else {
        return StatusCode::ACCEPTED.into_response();
    };
    let method = req["method"].as_str().unwrap_or("");
    if method == "initialize" {
        let n = inits.fetch_add(1, Ordering::SeqCst) + 1;
        let body = json!({ "jsonrpc": "2.0", "id": id, "result": {
            "protocolVersion": "2025-03-26", "capabilities": { "tools": {} },
            "serverInfo": { "name": "mock", "version": "1" } } });
        return ([("mcp-session-id", format!("s{n}"))], axum::Json(body)).into_response();
    }
    assert_eq!(headers["mcp-protocol-version"], "2025-03-26");
    if headers["mcp-session-id"] == "s1" && method == "tools/call" {
        return StatusCode::NOT_FOUND.into_response();
    }
    let result = match method {
        "tools/list" if req["params"]["cursor"].is_null() => json!({
            "tools": [{ "name": "echo", "description": "Echo", "inputSchema": { "type": "object" },
                        "annotations": { "readOnlyHint": true } }],
            "nextCursor": "p2" }),
        "tools/list" => json!({ "tools": [{ "name": "wipe", "inputSchema": { "type": "object" } }] }),
        _ => json!({ "content": [{ "type": "text", "text": req["params"]["arguments"]["msg"] }] }),
    };
    let note = json!({ "jsonrpc": "2.0", "method": "notifications/progress", "params": {} });
    let reply = json!({ "jsonrpc": "2.0", "id": id, "result": result });
    (
        [(header::CONTENT_TYPE, "text/event-stream")],
        format!("data: {note}\n\nevent: message\ndata: {reply}\n\n"),
    )
        .into_response()
}

fn http_config(url: &str, key: &str, tools: Value) -> Value {
    json!({ "servers": [{
        "id": "mock",
        "transport": { "type": "http", "url": url, "headers": { "X-Api-Key": key } },
        "enabled_tools": tools
    }]})
}

#[tokio::test]
async fn http_server_is_configured_probed_and_proxied() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let url = format!("http://{}/mcp", listener.local_addr().expect("addr"));
    let inits = Arc::new(AtomicUsize::new(0));
    let mock = Router::new().route("/mcp", post(mock_mcp)).with_state(inits.clone());
    tokio::spawn(async move { axum::serve(listener, mock).await });

    let (state, cache) = state("gw_http", false).await;
    let app = build_router(state);

    let (st, view) =
        send(&app, "POST", "/api/v1/mcp/servers", http_config(&url, "k3y", json!([])), false).await;
    assert_eq!(st, StatusCode::OK, "{view}");
    assert!(!view.to_string().contains("k3y"));

    // Nothing is exposed until the user allows a tool.
    let list = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
    let external = |v: &Value| -> Vec<String> {
        v["result"]["tools"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| t["name"].as_str())
            .filter(|n| n.contains("__"))
            .map(str::to_string)
            .collect()
    };
    assert!(external(&send(&app, "POST", "/mcp", list.clone(), false).await.1).is_empty());

    let (st, tools) = send(&app, "POST", "/api/v1/mcp/servers/mock/probe", json!({}), false).await;
    assert_eq!(st, StatusCode::OK, "{tools}");
    assert_eq!(tools.as_array().map(Vec::len), Some(2), "both pages");
    assert_eq!(tools[0]["read_only_hint"], json!(true));

    // Sending the mask back keeps the stored key.
    let (st, _) = send(
        &app,
        "POST",
        "/api/v1/mcp/servers",
        http_config(&url, "***", json!(["echo"])),
        false,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert!(fs::read_to_string(cache.join("mcp_servers.json")).expect("cfg").contains("k3y"));

    // Make the gateway's own session the one that expires.
    inits.store(0, Ordering::SeqCst);
    assert_eq!(external(&send(&app, "POST", "/mcp", list.clone(), false).await.1), ["mock__echo"]);
    let call = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call",
                       "params": { "name": "mock__echo", "arguments": { "msg": "привет" } } });
    let (_, res) = send(&app, "POST", "/mcp", call.clone(), false).await;
    assert_eq!(res["result"]["content"][0]["text"], json!("привет"), "{res}");
    assert_eq!(inits.load(Ordering::SeqCst), 2, "reconnected once after the session expired");

    // A request that already passed through a gateway gets no external tools.
    assert!(external(&send(&app, "POST", "/mcp", list, true).await.1).is_empty());
    assert!(send(&app, "POST", "/mcp", call, true).await.1["result"]["isError"] == json!(true));
}

#[tokio::test]
async fn rest_clients_cannot_introduce_commands() {
    let (mut state, cache) = state("gw_stdio", false).await;
    let app = build_router(state.clone());
    let cfg = |cmd: &str, enabled: bool| {
        json!({ "servers": [{ "id": "x", "enabled": enabled,
                              "transport": { "type": "stdio", "command": cmd } }] })
    };
    let (st, _) = send(&app, "POST", "/api/v1/mcp/servers", cfg("calc", true), false).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert!(!cache.join("mcp_servers.json").exists());

    state.mcp_allow_stdio_config = true;
    let trusted = build_router(state);
    let (st, _) = send(&trusted, "POST", "/api/v1/mcp/servers", cfg("calc", true), false).await;
    assert_eq!(st, StatusCode::OK);

    // An existing command may be switched off, but not replaced.
    let (st, _) = send(&app, "POST", "/api/v1/mcp/servers", cfg("calc", false), false).await;
    assert_eq!(st, StatusCode::OK);
    let (st, _) = send(&app, "POST", "/api/v1/mcp/servers", cfg("evil", false), false).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn gateway_is_off_without_authentication() {
    let (state, _) = state("gw_noauth", true).await;
    let app = build_router(state);
    let (st, view) = send(&app, "GET", "/api/v1/mcp/servers", Value::Null, false).await;
    assert_eq!((st, &view["active"]), (StatusCode::OK, &json!(false)));
    let cfg = http_config("http://127.0.0.1:1/mcp", "k", json!(["echo"]));
    let (st, _) = send(&app, "POST", "/api/v1/mcp/servers", cfg, false).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    let (st, _) = send(&app, "POST", "/api/v1/mcp/servers/mock/probe", json!({}), false).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn cli_agents_need_authentication_and_reject_unknown_ids() {
    let chat = json!({ "agent": "codex", "message": "hi" });
    let (open, _) = state("cli_noauth", true).await;
    let app = build_router(open);
    let (st, _) = send(&app, "GET", "/api/v1/ai/cli", Value::Null, false).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    let (st, _) = send(&app, "POST", "/api/v1/ai/cli/chat", chat, false).await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    let (closed, _) = state("cli_auth", false).await;
    let app = build_router(closed);
    let bad = json!({ "agent": "calc.exe", "message": "hi" });
    let (st, _) = send(&app, "POST", "/api/v1/ai/cli/chat", bad, false).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    let (st, _) = send(&app, "POST", "/api/v1/ai/cli/install", json!({}), false).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}
