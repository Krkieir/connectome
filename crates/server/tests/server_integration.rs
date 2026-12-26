use std::collections::BTreeMap;
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::Body;
use axum::http::header::{
    ACCEPT_RANGES, ACCESS_CONTROL_ALLOW_ORIGIN, AUTHORIZATION, CONTENT_LENGTH, CONTENT_RANGE,
    CONTENT_TYPE, ORIGIN, RANGE, X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{Method, Request, StatusCode};
use chrono::Utc;
use connectome_core::{
    ArchiveStore, CURRENT_CHAT_SCHEMA, ChatDocument, MessageNode, Provider, Role,
};
use connectome_server::{ServerInitOptions, build_router, init_app_state};
use serde_json::Value;
use tower::ServiceExt;

fn temp_dir(prefix: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("{prefix}_{}_{}", std::process::id(), nanos));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn sample_chat(id_suffix: &str, title: &str, text: &str) -> ChatDocument {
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
            content_md: text.to_string(),
            attachments: vec![],
            widgets: vec![],
            metadata: Value::Null,
        },
    );
    let mut doc = ChatDocument {
        schema_version: CURRENT_CHAT_SCHEMA,
        id: format!("gemini_{id_suffix}"),
        external_id: id_suffix.to_string(),
        provider: Provider::Gemini,
        title: title.to_string(),
        model: Some("gemini-2.5-pro".to_string()),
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
    doc
}

#[tokio::test]
async fn server_rest_auth_cors_media_sse_and_spa() {
    let archive_dir = temp_dir("connectome_srv_arch");
    let cache_dir = temp_dir("connectome_srv_cache");

    let store = ArchiveStore::new(&archive_dir);
    store.ensure_layout().expect("layout");
    store
        .write_chat(&sample_chat("c1", "Rust Async Architecture", "Axum and Tokio server"))
        .expect("write chat");
    fs::write(archive_dir.join("assets/media/sample.png"), b"\x89PNG\r\n\x1a\n")
        .expect("write media");
    let fake_mp3 = b"ID3\x04\x00\x00\x00\x00\x00\x00ABCDEF";
    fs::write(archive_dir.join("assets/media/sample.mp3"), fake_mp3)
        .expect("write mp3 media");

    let state = init_app_state(ServerInitOptions {
        archive_dir: Some(archive_dir.clone()),
        local_cache_dir: cache_dir.clone(),
        env_token: Some("test-secret-token".to_string()),
        no_auth: false,
        mcp_allow_write: false,
    })
    .await
    .expect("init state");

    let app = build_router(state);

    // 1. Public /api/v1/status
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/status")
                .header(ORIGIN, "http://localhost:5173")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(resp.headers().contains_key(ACCESS_CONTROL_ALLOW_ORIGIN));

    // 2. Unauthorized without Bearer token
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/chats")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    // 3. Authorized GET /api/v1/chats?q=Axum
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/chats?q=Axum")
                .header(AUTHORIZATION, "Bearer test-secret-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let hits: Vec<Value> = serde_json::from_slice(&body).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0]["chat_id"], "gemini_c1");

    // 4. POST /api/v1/chats/:id/annotation + GET /api/v1/tags
    let ann_json = serde_json::json!({
        "schema_version": 1,
        "chat_id": "gemini_c1",
        "custom_title": null,
        "tags": ["rust", "server"],
        "pinned_node_ids": [],
        "notes_md": "Verified",
        "manual_links": [],
        "updated_at": Utc::now().to_rfc3339()
    });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/chats/gemini_c1/annotation")
                .header(AUTHORIZATION, "Bearer test-secret-token")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(ann_json.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/tags")
                .header(AUTHORIZATION, "Bearer test-secret-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let tags_bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let tags: Vec<Value> = serde_json::from_slice(&tags_bytes).unwrap();
    assert!(tags.iter().any(|t| t["tag"] == "rust"));

    // 5. Media streaming with Content-Type
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/media/sample.png?token=test-secret-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers().get(CONTENT_TYPE).unwrap(), "image/png");

    // 5b. Audio streaming with audio/mpeg MIME and HTTP Range / 206 support
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/media/sample.mp3?token=test-secret-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers().get(CONTENT_TYPE).unwrap(), "audio/mpeg");
    assert_eq!(resp.headers().get(ACCEPT_RANGES).unwrap(), "bytes");
    assert_eq!(
        resp.headers().get(CONTENT_LENGTH).unwrap(),
        &fake_mp3.len().to_string()
    );
    assert_eq!(
        resp.headers().get(X_CONTENT_TYPE_OPTIONS).unwrap(),
        "nosniff"
    );

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/media/sample.mp3?token=test-secret-token")
                .header(RANGE, "bytes=2-5")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(resp.headers().get(CONTENT_TYPE).unwrap(), "audio/mpeg");
    assert_eq!(resp.headers().get(ACCEPT_RANGES).unwrap(), "bytes");
    assert_eq!(resp.headers().get(CONTENT_RANGE).unwrap(), "bytes 2-5/16");
    assert_eq!(resp.headers().get(CONTENT_LENGTH).unwrap(), "4");
    let body = axum::body::to_bytes(resp.into_body(), 1024).await.unwrap();
    assert_eq!(&body[..], &fake_mp3[2..=5]);

    // 6. SSE /api/v1/events
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/events?token=test-secret-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(
        resp.headers()
            .get(CONTENT_TYPE)
            .unwrap()
            .to_str()
            .unwrap()
            .contains("text/event-stream")
    );

    // 6b. GET /api/v1/media
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/media")
                .header(AUTHORIZATION, "Bearer test-secret-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // 7. Embedded SPA static fallback
    let resp = app
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(
        resp.headers()
            .get(CONTENT_TYPE)
            .unwrap()
            .to_str()
            .unwrap()
            .contains("text/html")
    );

    let _ = fs::remove_dir_all(&archive_dir);
    let _ = fs::remove_dir_all(&cache_dir);
}
