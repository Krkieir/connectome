use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use chrono::Utc;
use connectome_core::{
    ArchiveStore, CURRENT_CHAT_SCHEMA, ChatDocument, MessageNode, Provider, Role,
};
use connectome_server::{ServerInitOptions, build_router, init_app_state};
use serde_json::{Value, json};
use tower::ServiceExt;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test_tmp")
        .join(format!("{tag}_{}", Utc::now().timestamp_nanos_opt().unwrap_or(1)));
    fs::create_dir_all(&dir).expect("mkdir");
    dir
}

#[tokio::test]
async fn remote_mcp_http_requires_bearer_token_and_enforces_read_only_default() {
    let base = temp_dir("mcp_http");
    let archive_dir = base.join("archive");
    let cache_dir = base.join("cache");
    let store = ArchiveStore::new(&archive_dir);
    store.ensure_layout().expect("layout");

    let now = Utc::now();
    let mut nodes = BTreeMap::new();
    nodes.insert(
        "n1".to_string(),
        MessageNode {
            id: "n1".to_string(),
            parent_id: None,
            children_ids: vec![],
            role: Role::User,
            timestamp: Some(now),
            thinking: None,
            content_md: "Remote MCP test dialogue".to_string(),
            attachments: vec![],
            widgets: vec![],
            metadata: Value::Null,
        },
    );
    let mut doc = ChatDocument {
        schema_version: CURRENT_CHAT_SCHEMA,
        id: "gemini_http1".to_string(),
        external_id: "http1".to_string(),
        provider: Provider::Gemini,
        title: "HTTP MCP Chat".to_string(),
        model: None,
        created_at: now,
        updated_at: now,
        source_url: None,
        content_hash: String::new(),
        root_ids: vec!["n1".to_string()],
        active_leaf_id: Some("n1".to_string()),
        nodes,
        metadata: Value::Null,
        unknown_blocks: vec![],
    };
    doc.refresh_content_hash().expect("hash");
    store.write_chat(&doc).expect("write chat");

    let state = init_app_state(ServerInitOptions {
        archive_dir: Some(archive_dir),
        local_cache_dir: cache_dir,
        env_token: Some("mcp-secret".to_string()),
        no_auth: false,
        mcp_allow_write: false,
    })
    .await
    .expect("init state");
    let app = build_router(state);

    // 1. Missing Bearer token -> 401
    let init_body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {}
    })
    .to_string();
    let unauth = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/mcp")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(init_body.clone()))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    // 2. Authorized initialize -> 200 with resources & prompts capabilities
    let ok_init = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/mcp")
                .header(header::AUTHORIZATION, "Bearer mcp-secret")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(init_body))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(ok_init.status(), StatusCode::OK);
    let bytes = to_bytes(ok_init.into_body(), usize::MAX).await.expect("bytes");
    let val: Value = serde_json::from_slice(&bytes).expect("json");
    assert!(val["result"]["capabilities"]["resources"].is_object());
    assert!(val["result"]["capabilities"]["prompts"].is_object());

    // 3. Read tool works
    let wiki_body = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/call",
        "params": { "name": "get_wiki_index", "arguments": {} }
    })
    .to_string();
    let ok_wiki = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/mcp")
                .header(header::AUTHORIZATION, "Bearer mcp-secret")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(wiki_body))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(ok_wiki.status(), StatusCode::OK);
    let wbytes = to_bytes(ok_wiki.into_body(), usize::MAX).await.expect("bytes");
    let wval: Value = serde_json::from_slice(&wbytes).expect("json");
    assert_eq!(wval["result"]["isError"], false);

    // 4. Write tool blocked in default read-only mode
    let write_body = json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "tools/call",
        "params": { "name": "add_tags", "arguments": { "chat_id": "gemini_http1", "tags": ["hacked"] } }
    })
    .to_string();
    let blocked = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/mcp")
                .header(header::AUTHORIZATION, "Bearer mcp-secret")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(write_body))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(blocked.status(), StatusCode::OK);
    let bbytes = to_bytes(blocked.into_body(), usize::MAX).await.expect("bytes");
    let bval: Value = serde_json::from_slice(&bbytes).expect("json");
    assert_eq!(bval["result"]["isError"], true);

    let _ = fs::remove_dir_all(&base);
}
