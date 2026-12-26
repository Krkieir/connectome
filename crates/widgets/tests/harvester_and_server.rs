use std::fs;
use std::net::SocketAddr;
use std::time::Duration;

use connectome_core::{ArchiveStore, WidgetKind};
use connectome_widgets::{
    HarvesterConfig, VendorHarvester, WIDGET_CSP, WidgetError, WidgetServer,
};
use axum::Router;
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderValue, StatusCode};
use axum::response::IntoResponse;
use axum::routing::get;
use sha2::{Digest, Sha256};
use tokio::net::TcpListener;

async fn start_mock_cdn() -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let app = Router::new()
        .route(
            "/libs/chart.js",
            get(|| async {
                (
                    [(CONTENT_TYPE, HeaderValue::from_static("application/javascript"))],
                    "console.log('chart');",
                )
            }),
        )
        .route(
            "/libs/style.css",
            get(|| async {
                (
                    [(CONTENT_TYPE, HeaderValue::from_static("text/css"))],
                    "body { color: #111; }",
                )
            }),
        )
        .route(
            "/libs/huge.js",
            get(|| async {
                (
                    [(CONTENT_TYPE, HeaderValue::from_static("application/javascript"))],
                    "x".repeat(4096),
                )
            }),
        )
        .route(
            "/libs/missing.js",
            get(|| async { StatusCode::NOT_FOUND.into_response() }),
        );

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (addr, handle)
}

#[tokio::test]
async fn harvester_downloads_deduplicates_rewrites_and_serves_securely() {
    let (cdn_addr, cdn_handle) = start_mock_cdn().await;

    let temp_root = std::env::temp_dir().join(format!(
        "ai_archive_widgets_test_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&temp_root);
    let store = ArchiveStore::new(&temp_root);
    store.ensure_layout().unwrap();

    let html = format!(
        r#"<!doctype html>
<html>
<head>
  <link rel="stylesheet" href="http://{cdn_addr}/libs/style.css">
  <link rel="modulepreload" href="http://{cdn_addr}/libs/chart.js">
  <script src="http://{cdn_addr}/libs/chart.js"></script>
  <script src="data:text/javascript,void(0)"></script>
  <script src="local.js"></script>
</head>
<body><div id="app">ok</div></body>
</html>"#
    );

    let harvester = VendorHarvester::with_defaults().unwrap();
    let widget_ref = harvester
        .harvest_and_save(
            &store,
            &html,
            "w_chart_1",
            Some("Chart".to_string()),
            WidgetKind::Html,
        )
        .await
        .expect("harvest should succeed");

    assert_eq!(widget_ref.vendor_hashes.len(), 2);

    let js_hash = hex::encode(Sha256::digest(b"console.log('chart');"));
    let css_hash = hex::encode(Sha256::digest(b"body { color: #111; }"));
    assert!(widget_ref.vendor_hashes.contains(&js_hash));
    assert!(widget_ref.vendor_hashes.contains(&css_hash));

    let vendor_dir = temp_root.join("assets/vendor");
    let vendor_count = fs::read_dir(&vendor_dir).unwrap().count();
    assert_eq!(vendor_count, 2);

    // Rewritten HTML uses relative ../vendor/ paths and leaves data: and local.js untouched
    let saved_html = fs::read_to_string(store.resolve_safe(&widget_ref.relative_path).unwrap()).unwrap();
    assert!(saved_html.contains(&format!("../vendor/{js_hash}.js")));
    assert!(saved_html.contains(&format!("../vendor/{css_hash}.css")));
    assert!(saved_html.contains("data:text/javascript,void(0)"));
    assert!(saved_html.contains("src=\"local.js\""));

    // Second widget reusing chart.js deduplicates in assets/vendor/
    let html2 = format!(r#"<html><script src="http://{cdn_addr}/libs/chart.js"></script></html>"#);
    let _widget_ref2 = harvester
        .harvest_and_save(&store, &html2, "w_chart_2", None, WidgetKind::Html)
        .await
        .unwrap();
    assert_eq!(fs::read_dir(&vendor_dir).unwrap().count(), 2);

    // Start isolated WidgetServer
    let server = WidgetServer::start(store.clone()).await.unwrap();
    let client = reqwest::Client::new();

    // 1. Valid widget URL -> 200 + strict headers
    let resp = client.get(server.widget_url(&widget_ref.sha256)).send().await.unwrap();
    assert_eq!(resp.status(), 200);
    assert_eq!(
        resp.headers().get("content-type").unwrap().to_str().unwrap(),
        "text/html; charset=utf-8"
    );
    assert_eq!(
        resp.headers()
            .get("x-content-type-options")
            .unwrap()
            .to_str()
            .unwrap(),
        "nosniff"
    );
    assert_eq!(
        resp.headers()
            .get("content-security-policy")
            .unwrap()
            .to_str()
            .unwrap(),
        WIDGET_CSP
    );

    // 2. Valid vendor JS & CSS URLs -> 200 + correct Content-Type
    let js_resp = client.get(server.vendor_url(&js_hash, "js")).send().await.unwrap();
    assert_eq!(js_resp.status(), 200);
    assert_eq!(
        js_resp.headers().get("content-type").unwrap().to_str().unwrap(),
        "application/javascript; charset=utf-8"
    );
    assert_eq!(js_resp.text().await.unwrap(), "console.log('chart');");

    let css_resp = client.get(server.vendor_url(&css_hash, "css")).send().await.unwrap();
    assert_eq!(css_resp.status(), 200);
    assert_eq!(
        css_resp.headers().get("content-type").unwrap().to_str().unwrap(),
        "text/css; charset=utf-8"
    );

    // 3. Wrong token -> 403 Forbidden
    let bad_token_url = format!("{}/wrongtoken/w/{}.html", server.base_url(), widget_ref.sha256);
    let bad_resp = client.get(&bad_token_url).send().await.unwrap();
    assert_eq!(bad_resp.status(), 403);

    // 4. Path traversal & invalid hash/extension -> 404 Not Found
    let traversal_url = format!("{}/{}/w/../../manifest.json", server.base_url(), server.token());
    assert_eq!(client.get(&traversal_url).send().await.unwrap().status(), 404);

    let bad_hash_url = format!("{}/{}/vendor/not_a_sha256.js", server.base_url(), server.token());
    assert_eq!(client.get(&bad_hash_url).send().await.unwrap().status(), 404);

    let bad_ext_url = format!("{}/{}/vendor/{js_hash}.exe", server.base_url(), server.token());
    assert_eq!(client.get(&bad_ext_url).send().await.unwrap().status(), 404);

    server.shutdown().await;
    cdn_handle.abort();
    let _ = fs::remove_dir_all(&temp_root);
}

#[tokio::test]
async fn harvester_rejects_oversized_and_404_assets() {
    let (cdn_addr, cdn_handle) = start_mock_cdn().await;

    let temp_root = std::env::temp_dir().join(format!(
        "ai_archive_widgets_err_test_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&temp_root);
    let store = ArchiveStore::new(&temp_root);
    store.ensure_layout().unwrap();

    let harvester = VendorHarvester::new(HarvesterConfig {
        timeout: Duration::from_secs(5),
        max_asset_bytes: 1024,
    })
    .unwrap();

    let huge_html = format!(r#"<script src="http://{cdn_addr}/libs/huge.js"></script>"#);
    let err = harvester
        .harvest_and_save(&store, &huge_html, "w_huge", None, WidgetKind::Html)
        .await
        .unwrap_err();
    assert!(matches!(err, WidgetError::AssetTooLarge { .. }));

    let missing_html = format!(r#"<script src="http://{cdn_addr}/libs/missing.js"></script>"#);
    let err = harvester
        .harvest_and_save(&store, &missing_html, "w_missing", None, WidgetKind::Html)
        .await
        .unwrap_err();
    assert!(matches!(err, WidgetError::HttpStatus { status: 404, .. }));

    cdn_handle.abort();
    let _ = fs::remove_dir_all(&temp_root);
}

#[tokio::test]
async fn harvest_chat_widgets_follows_redirects_and_preserves_widget_id() {
    use axum::response::Redirect;
    use connectome_core::{ChatDocument, write_atomic};

    let app = Router::new()
        .route(
            "/tw",
            get(|| async { Redirect::temporary("/tw/3.4.17") }),
        )
        .route(
            "/tw/3.4.17",
            get(|| async {
                (
                    [(CONTENT_TYPE, HeaderValue::from_static("text/javascript"))],
                    "window.tailwind = { config: {} };",
                )
            }),
        )
        .route(
            "/fonts.css",
            get(|| async {
                (
                    [(CONTENT_TYPE, HeaderValue::from_static("text/css"))],
                    "body { font-family: Inter, sans-serif; }",
                )
            }),
        )
        .route(
            "/dead.js",
            get(|| async { StatusCode::NOT_FOUND.into_response() }),
        );

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let cdn_addr = listener.local_addr().unwrap();
    let cdn_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let temp_root = std::env::temp_dir().join(format!(
        "ai_archive_widgets_chat_test_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&temp_root);
    let store = ArchiveStore::new(&temp_root);
    store.ensure_layout().unwrap();

    let raw_html = format!(
        r#"<!DOCTYPE html>
<html><head>
  <script src="http://{cdn_addr}/tw"></script>
  <link href="http://{cdn_addr}/fonts.css" rel="stylesheet" />
  <script src="http://{cdn_addr}/dead.js"></script>
</head><body><main class="grid">ok</main></body></html>"#
    );
    let raw_sha = hex::encode(Sha256::digest(raw_html.as_bytes()));
    let raw_rel = format!("widgets/{raw_sha}.html");
    write_atomic(&store.resolve_safe(&raw_rel).unwrap(), raw_html.as_bytes()).unwrap();

    let mut doc: ChatDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "id": "gemini_demo",
        "external_id": "demo",
        "provider": "gemini",
        "title": "Demo",
        "model": null,
        "created_at": "2026-12-26T00:00:00Z",
        "updated_at": "2026-12-26T00:00:00Z",
        "source_url": null,
        "content_hash": "",
        "root_ids": ["n1"],
        "active_leaf_id": "n1",
        "nodes": {
            "n1": {
                "id": "n1",
                "parent_id": null,
                "children_ids": [],
                "role": "assistant",
                "timestamp": "2026-12-26T00:00:00Z",
                "thinking": null,
                "content_md": "Rocket simulator",
                "attachments": [],
                "widgets": [{
                    "id": "c_demo_rocket_simulator.html",
                    "sha256": raw_sha,
                    "title": "Симулятор запуска и посадки ракеты",
                    "kind": "canvas",
                    "relative_path": raw_rel,
                    "vendor_hashes": []
                }],
                "metadata": null
            }
        }
    }))
    .unwrap();

    let harvester = VendorHarvester::with_defaults().unwrap();
    let updated = harvester.harvest_chat_widgets(&store, &mut doc).await;
    assert_eq!(updated, 1);

    let w = &doc.nodes["n1"].widgets[0];
    assert_eq!(w.id, "c_demo_rocket_simulator.html");
    assert_ne!(w.sha256, raw_sha);
    assert_eq!(w.vendor_hashes.len(), 2);

    let tw_hash = hex::encode(Sha256::digest(b"window.tailwind = { config: {} };"));
    let css_hash = hex::encode(Sha256::digest(b"body { font-family: Inter, sans-serif; }"));
    assert!(w.vendor_hashes.contains(&tw_hash));
    assert!(w.vendor_hashes.contains(&css_hash));

    let rewritten = fs::read_to_string(store.resolve_safe(&w.relative_path).unwrap()).unwrap();
    assert!(rewritten.contains(&format!("../vendor/{tw_hash}.js")));
    assert!(rewritten.contains(&format!("../vendor/{css_hash}.css")));
    assert!(!rewritten.contains(&format!("http://{cdn_addr}/tw\"")));
    assert!(!rewritten.contains(&format!("http://{cdn_addr}/fonts.css\"")));

    cdn_handle.abort();
    let _ = fs::remove_dir_all(&temp_root);
}
