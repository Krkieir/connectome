use std::fs;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use connectome_core::{AutoSyncConfig, AutoSyncStatus, save_auto_sync_config};
use connectome_server::routes::sync::spawn_auto_sync_scheduler;
use connectome_server::state::AppState;
use connectome_server::{ServerInitOptions, build_router, init_app_state};
use tower::ServiceExt;

/// Every source is off, so that a cycle finishes without touching the network or home folder.
async fn server(tag: &str, enabled: bool) -> (AppState, std::path::PathBuf) {
    let base = std::env::temp_dir().join(format!("ct_auto_sync_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let (archive, cache) = (base.join("archive"), base.join("cache"));
    fs::create_dir_all(&archive).expect("mkdir archive");
    let cfg = AutoSyncConfig {
        enabled,
        interval_minutes: 60,
        sync_gemini: false,
        sync_chatgpt: false,
        sync_antigravity: false,
        sync_deepseek: false,
        sync_perplexity: false,
        sync_grok: false,
    };
    save_auto_sync_config(&cache, &cfg).expect("save config");
    let state = init_app_state(ServerInitOptions {
        archive_dir: Some(archive),
        local_cache_dir: cache,
        env_token: None,
        no_auth: true,
        mcp_allow_write: false,
    })
    .await
    .expect("init state");
    (state, base)
}

async fn run_now(state: &AppState, uri: &str) {
    let resp = build_router(state.clone())
        .oneshot(Request::builder().method("POST").uri(uri).body(Body::empty()).expect("req"))
        .await
        .expect("resp");
    assert_eq!(resp.status(), StatusCode::OK);
}

async fn wait_for(state: &AppState, what: &str, ok: impl Fn(&AutoSyncStatus) -> bool) {
    for _ in 0..100 {
        if ok(&*state.auto_sync_status.read().await) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out waiting for: {what}");
}

const RUN_NOW: &str = "/api/v1/sync/auto/run-now";

#[tokio::test]
async fn run_now_works_while_scheduled_sync_is_disabled() {
    let (state, base) = server("disabled", false).await;
    run_now(&state, RUN_NOW).await;
    wait_for(&state, "manual run", |s| s.last_result.is_some() && !s.running).await;
    let _ = fs::remove_dir_all(&base);
}

#[tokio::test]
async fn run_now_resumes_a_paused_scheduler() {
    let (state, base) = server("paused", true).await;
    {
        let mut s = state.auto_sync_status.write().await;
        s.enabled = true;
        s.paused_reason = Some("captcha".to_string());
        s.next_run_at = None;
    }
    spawn_auto_sync_scheduler(state.clone());
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(state.auto_sync_status.read().await.next_run_at.is_none());
    run_now(&state, RUN_NOW).await;
    wait_for(&state, "next scheduled run", |s| {
        s.next_run_at.is_some() && s.paused_reason.is_none()
    })
    .await;
    let _ = fs::remove_dir_all(&base);
}
