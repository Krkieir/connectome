use std::fs;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use connectome_server::{ServerInitOptions, build_router, init_app_state};
use serde_json::json;
use tower::ServiceExt;

#[tokio::test]
async fn server_cdp_login_and_deepseek_perplexity_auth_routes() {
    let base = std::env::temp_dir().join(format!("ct_cdp_srv_test_{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let archive_dir = base.join("archive");
    let cache_dir = base.join("cache");
    fs::create_dir_all(&archive_dir).expect("mkdir archive");
    fs::create_dir_all(&cache_dir).expect("mkdir cache");

    let state = init_app_state(ServerInitOptions {
        archive_dir: Some(archive_dir),
        local_cache_dir: cache_dir,
        env_token: Some("secret-test-token".to_string()),
        no_auth: false,
        mcp_allow_write: false,
    })
    .await
    .expect("init state");
    let app = build_router(state);

    // 1. Login endpoint requires Bearer auth
    let unauth = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/sync/provider/deepseek/login")
                .header("Content-Type", "application/json")
                .body(Body::from("{}"))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    // 2. Invalid provider returns 400
    let bad = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/sync/provider/invalid_prov/login")
                .header("Authorization", "Bearer secret-test-token")
                .header("Content-Type", "application/json")
                .body(Body::from("{}"))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(bad.status(), StatusCode::BAD_REQUEST);

    // 3. Login status returns idle
    let status_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/v1/sync/provider/deepseek/login/status")
                .header("Authorization", "Bearer secret-test-token")
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(status_resp.status(), StatusCode::OK);
    let body_bytes = axum::body::to_bytes(status_resp.into_body(), 1024 * 64)
        .await
        .expect("bytes");
    let v: serde_json::Value = serde_json::from_slice(&body_bytes).expect("json");
    assert_eq!(v["state"], "idle");

    // 4. DeepSeek manual auth save / get / logout
    let ds_save = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/sync/deepseek/auth")
                .header("Authorization", "Bearer secret-test-token")
                .header("Content-Type", "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "cookie_header": "ds_session_id=fake", "bearer_token": "tok_fake" }))
                        .expect("ser"),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(ds_save.status(), StatusCode::OK);

    let px_save = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/sync/perplexity/auth")
                .header("Authorization", "Bearer secret-test-token")
                .header("Content-Type", "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "cookie_header": "__Secure-next-auth.session-token=fake" }))
                        .expect("ser"),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(px_save.status(), StatusCode::OK);

    // 5. Providers snapshot reflects full sync/login support for all 4 providers
    let provs = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/v1/providers")
                .header("Authorization", "Bearer secret-test-token")
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(provs.status(), StatusCode::OK);
    let prov_bytes = axum::body::to_bytes(provs.into_body(), 1024 * 64)
        .await
        .expect("bytes");
    let pv: serde_json::Value = serde_json::from_slice(&prov_bytes).expect("json");
    for id in ["gemini", "chatgpt", "deepseek", "perplexity"] {
        let p = pv["providers"]
            .as_array()
            .expect("arr")
            .iter()
            .find(|x| x["id"] == id)
            .expect("prov");
        assert_eq!(p["supports_sync"], true);
        assert_eq!(p["supports_webview_login"], true);
        assert_eq!(p["supports_manual_auth"], true);
    }

    // 6. Logout cleans up sessions
    let _ = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/sync/deepseek/logout")
                .header("Authorization", "Bearer secret-test-token")
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    let _ = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/sync/perplexity/logout")
                .header("Authorization", "Bearer secret-test-token")
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");

    let _ = fs::remove_dir_all(&base);
}
