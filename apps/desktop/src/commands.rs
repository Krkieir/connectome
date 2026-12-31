use std::collections::{HashMap, HashSet};
#[cfg(not(mobile))]
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Duration;

use connectome_core::{
    AccountHealthStatus, ArchiveDoctorReport, ArchiveStore, AttachmentRef, AutoSyncConfig,
    AutoSyncStatus, ChatAnnotation, ChatDocument, ChatGptSyncClient, DEFAULT_EARLY_STOP_THRESHOLD,
    DeltaEarlyStop, GeminiIndexMap, GeminiSyncClient, GoogleAccountRecord, GoogleAccountSummary,
    MarkdownExportOptions, MyActivityClient, ProvidersSnapshot, WidgetKind, WidgetRef,
    build_providers_snapshot, chat_matches_local_with_cached_media,
    check_all_accounts_health, collect_sync_accounts, detect_google_account_email,
    export_chat_to_file, is_auto_pause_error, is_default_account_label, is_sync_history_complete,
    load_auto_sync_config, load_chatgpt_session_file, load_gemini_session_file,
    load_google_accounts, myactivity_entry_to_chat_document, next_new_account_id_and_label,
    parse_chatgpt_conversations_export, parse_gemini_fixture_json, remove_chatgpt_session_file,
    run_archive_doctor, save_auto_sync_config, save_chatgpt_session_file, save_google_accounts,
    set_sync_history_complete, store_downloaded_attachment, summarize_google_accounts,
    update_account_label_if_default, update_chatgpt_session_identity,
    upsert_google_account_cookies, write_atomic,
};
#[cfg(not(mobile))]
use connectome_core::{account_profile_dir, set_account_myactivity_cookies};
#[cfg(target_os = "android")]
use connectome_core::set_account_myactivity_cookies;
use connectome_index::{
    ArchiveStats, ChatSummaryItem, GraphConfig, GraphData, IndexDb, IndexUpdateEvent, SearchHit,
    SearchQuery, StatsQuery, SyncReport, TagCount, get_archive_stats, get_graph as query_graph,
    list_media_items, rebuild_graph_edges, search_archive as query_search, sync_from_archive,
};
use connectome_widgets::VendorHarvester;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, Manager, State};
#[cfg(not(mobile))]
use tauri::{WebviewUrl, WebviewWindowBuilder};
use tracing::warn;

use crate::state::{AppConfig, AppState};

#[derive(Debug, Serialize)]
pub struct GetChatResponse {
    pub chat: ChatDocument,
    pub annotation: Option<ChatAnnotation>,
    pub widget_urls: HashMap<String, String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawFixtureDomSnippet {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    html: Option<String>,
    #[serde(default)]
    relative_path: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawFixtureWithDom {
    #[serde(default)]
    dom_fallback_snapshot: Option<RawDomFallback>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawDomFallback {
    #[serde(default)]
    canvas_blocks: Vec<RawFixtureDomSnippet>,
    #[serde(default)]
    svg_blocks: Vec<RawFixtureDomSnippet>,
}

#[tauri::command]
pub async fn get_app_config(state: State<'_, AppState>) -> Result<AppConfig, String> {
    state.get_config().await
}

#[tauri::command]
pub async fn set_archive_dir(
    path: String,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<AppConfig, String> {
    let dir = PathBuf::from(path);
    state.activate_archive(dir, &app).await
}

#[tauri::command]
pub async fn rebuild_index(state: State<'_, AppState>) -> Result<SyncReport, String> {
    let (db, store) = {
        let rt = state.runtime.read().await;
        let store = rt
            .store
            .clone()
            .ok_or_else(|| "Папка архива не выбрана".to_string())?;
        (rt.db.clone(), store)
    };

    tokio::task::spawn_blocking(move || -> Result<SyncReport, String> {
        let report = db.rebuild_from_archive(&store).map_err(|e| e.to_string())?;
        rebuild_graph_edges(&db, &store, &GraphConfig::default()).map_err(|e| e.to_string())?;
        Ok(report)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn run_archive_doctor_cmd(
    state: State<'_, AppState>,
) -> Result<ArchiveDoctorReport, String> {
    let store = {
        let rt = state.runtime.read().await;
        rt.store
            .clone()
            .ok_or_else(|| "Папка архива не выбрана".to_string())?
    };

    tokio::task::spawn_blocking(move || run_archive_doctor(&store).map_err(|e| e.to_string()))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn import_gemini_fixture(
    path: String,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<ChatDocument, String> {
    let (db, store) = {
        let rt = state.runtime.read().await;
        let store = rt
            .store
            .clone()
            .ok_or_else(|| "Папка архива не выбрана".to_string())?;
        (rt.db.clone(), store)
    };

    let raw_json = fs::read_to_string(&path).map_err(|e| format!("Не удалось прочитать файл: {e}"))?;
    let mut doc = parse_gemini_fixture_json(&raw_json, &GeminiIndexMap::default())
        .map_err(|e| e.to_string())?;

    // Harvest inline HTML widgets from domFallbackSnapshot if present without relativePath
    if let Ok(raw_dom) = serde_json::from_str::<RawFixtureWithDom>(&raw_json)
        && let Some(dom) = raw_dom.dom_fallback_snapshot
        && let Some(leaf_id) = doc.active_leaf_id.clone()
        && let Some(leaf_node) = doc.nodes.get_mut(&leaf_id)
    {
        let harvester = VendorHarvester::with_defaults().map_err(|e| e.to_string())?;
        for (idx, block) in dom.canvas_blocks.iter().enumerate() {
            if block.relative_path.is_none()
                && let Some(html) = &block.html
            {
                let wid = block.id.clone().unwrap_or_else(|| format!("canvas_{idx}"));
                let wref = harvest_or_fallback_widget(
                    &harvester,
                    &store,
                    html,
                    &wid,
                    block.title.clone(),
                    WidgetKind::Canvas,
                )
                .await?;
                leaf_node.widgets.push(wref);
            }
        }
        for (idx, block) in dom.svg_blocks.iter().enumerate() {
            if block.relative_path.is_none()
                && let Some(html) = &block.html
            {
                let wid = block.id.clone().unwrap_or_else(|| format!("svg_{idx}"));
                let wref = harvest_or_fallback_widget(
                    &harvester,
                    &store,
                    html,
                    &wid,
                    block.title.clone(),
                    WidgetKind::Svg,
                )
                .await?;
                leaf_node.widgets.push(wref);
            }
        }
        doc.refresh_content_hash().map_err(|e| e.to_string())?;
    }

    store.write_chat(&doc).map_err(|e| e.to_string())?;

    let chat_id = doc.id.clone();
    tokio::task::spawn_blocking(move || -> Result<(), String> {
        sync_from_archive(&db, &store).map_err(|e| e.to_string())?;
        rebuild_graph_edges(&db, &store, &GraphConfig::default()).map_err(|e| e.to_string())?;
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())??;

    let _ = app.emit(
        "archive-updated",
        IndexUpdateEvent {
            updated_chat_ids: vec![chat_id],
            removed_chat_ids: Vec::new(),
            updated_annotation_chat_ids: Vec::new(),
        },
    );

    Ok(doc)
}

async fn harvest_or_fallback_widget(
    harvester: &VendorHarvester,
    store: &ArchiveStore,
    html: &str,
    id: &str,
    title: Option<String>,
    kind: WidgetKind,
) -> Result<WidgetRef, String> {
    match harvester
        .harvest_and_save(store, html, id, title.clone(), kind)
        .await
    {
        Ok(wref) => Ok(wref),
        Err(err) => {
            warn!(widget_id = id, "VendorHarvester failed ({err}); saving raw widget HTML offline");
            let sha256 = hex::encode(Sha256::digest(html.as_bytes()));
            let rel = format!("widgets/{sha256}.html");
            let dest = store.resolve_safe(&rel).map_err(|e| e.to_string())?;
            if !dest.exists() {
                write_atomic(&dest, html.as_bytes()).map_err(|e| e.to_string())?;
            }
            Ok(WidgetRef {
                id: id.to_string(),
                sha256,
                title,
                kind,
                relative_path: rel,
                vendor_hashes: Vec::new(),
            })
        }
    }
}

#[tauri::command]
pub async fn list_chats(
    limit: usize,
    offset: usize,
    state: State<'_, AppState>,
) -> Result<Vec<ChatSummaryItem>, String> {
    let db = state.runtime.read().await.db.clone();
    tokio::task::spawn_blocking(move || db.list_chats(limit, offset).map_err(|e| e.to_string()))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn search_archive(
    query: SearchQuery,
    state: State<'_, AppState>,
) -> Result<Vec<SearchHit>, String> {
    let db = state.runtime.read().await.db.clone();
    tokio::task::spawn_blocking(move || query_search(&db, &query).map_err(|e| e.to_string()))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn get_chat(
    chat_id: String,
    state: State<'_, AppState>,
) -> Result<GetChatResponse, String> {
    let store = {
        let rt = state.runtime.read().await;
        rt.store
            .clone()
            .ok_or_else(|| "Папка архива не выбрана".to_string())?
    };

    let (chat, annotation) = tokio::task::spawn_blocking(move || -> Result<_, String> {
        let chat_path = store
            .resolve_safe(&format!("chats/{chat_id}.json"))
            .map_err(|e| e.to_string())?;
        let chat_bytes = fs::read(&chat_path).map_err(|e| e.to_string())?;
        let chat: ChatDocument = serde_json::from_slice(&chat_bytes).map_err(|e| e.to_string())?;

        let ann_path = store
            .resolve_safe(&format!("annotations/{chat_id}.json"))
            .map_err(|e| e.to_string())?;
        let annotation = match fs::read(&ann_path) {
            Ok(ann_bytes) => {
                Some(serde_json::from_slice::<ChatAnnotation>(&ann_bytes).map_err(|e| e.to_string())?)
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            Err(err) => return Err(err.to_string()),
        };

        Ok((chat, annotation))
    })
    .await
    .map_err(|e| e.to_string())??;

    let mut widget_urls = HashMap::new();
    let has_widgets = chat.nodes.values().any(|n| !n.widgets.is_empty());
    if has_widgets {
        let rt = state.runtime.read().await;
        if let Some(server) = &rt.widget_server {
            for node in chat.nodes.values() {
                for w in &node.widgets {
                    widget_urls.insert(w.sha256.clone(), server.widget_url(&w.sha256));
                }
            }
        }
    }

    Ok(GetChatResponse {
        chat,
        annotation,
        widget_urls,
    })
}

#[tauri::command]
pub async fn save_annotation(
    annotation: ChatAnnotation,
    state: State<'_, AppState>,
) -> Result<ChatAnnotation, String> {
    let (db, store) = {
        let rt = state.runtime.read().await;
        let store = rt
            .store
            .clone()
            .ok_or_else(|| "Папка архива не выбрана".to_string())?;
        (rt.db.clone(), store)
    };

    store.write_annotation(&annotation).map_err(|e| e.to_string())?;

    tokio::task::spawn_blocking(move || -> Result<(), String> {
        sync_from_archive(&db, &store).map_err(|e| e.to_string())?;
        rebuild_graph_edges(&db, &store, &GraphConfig::default()).map_err(|e| e.to_string())?;
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())??;

    Ok(annotation)
}

#[tauri::command]
pub async fn list_tags(state: State<'_, AppState>) -> Result<Vec<TagCount>, String> {
    let db = state.runtime.read().await.db.clone();
    tokio::task::spawn_blocking(move || db.list_tags().map_err(|e| e.to_string()))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn export_chat_markdown(
    chat_id: String,
    target_path: String,
    branch_leaf_id: Option<String>,
    include_thinking: bool,
    state: State<'_, AppState>,
) -> Result<Vec<String>, String> {
    let store = {
        let rt = state.runtime.read().await;
        rt.store
            .clone()
            .ok_or_else(|| "Папка архива не выбрана".to_string())?
    };

    let chat_path = store
        .resolve_safe(&format!("chats/{chat_id}.json"))
        .map_err(|e| e.to_string())?;
    let chat: ChatDocument =
        serde_json::from_slice(&fs::read(&chat_path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;

    let ann_path = store
        .resolve_safe(&format!("annotations/{chat_id}.json"))
        .map_err(|e| e.to_string())?;
    let annotation = if ann_path.exists() {
        Some(
            serde_json::from_slice::<ChatAnnotation>(
                &fs::read(&ann_path).map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?,
        )
    } else {
        None
    };

    let target = PathBuf::from(&target_path);
    let media_dir = target.parent().map(|p| p.join("media"));
    let copied = export_chat_to_file(
        &chat,
        annotation.as_ref(),
        &target,
        Some(&store),
        media_dir.as_deref(),
        &MarkdownExportOptions {
            branch_leaf_id,
            include_thinking,
            ..MarkdownExportOptions::default()
        },
    )
    .map_err(|e| e.to_string())?;

    Ok(copied
        .into_iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect())
}

#[tauri::command]
pub async fn get_widget_source(
    sha256: String,
    state: State<'_, AppState>,
) -> Result<String, String> {
    if sha256.len() != 64 || !sha256.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Err("Некорректный SHA-256 виджета".to_string());
    }
    let rt = state.runtime.read().await;
    let store = rt
        .store
        .as_ref()
        .ok_or_else(|| "Папка архива не выбрана".to_string())?;
    let path = store
        .resolve_safe(&format!("widgets/{sha256}.html"))
        .map_err(|e| e.to_string())?;
    fs::read_to_string(&path).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_graph(
    min_weight: Option<f64>,
    state: State<'_, AppState>,
) -> Result<GraphData, String> {
    let db = state.runtime.read().await.db.clone();
    tokio::task::spawn_blocking(move || query_graph(&db, min_weight).map_err(|e| e.to_string()))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn get_archive_stats_cmd(
    query: StatsQuery,
    state: State<'_, AppState>,
) -> Result<ArchiveStats, String> {
    let db = state.runtime.read().await.db.clone();
    tokio::task::spawn_blocking(move || get_archive_stats(&db, &query).map_err(|e| e.to_string()))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn rebuild_graph(state: State<'_, AppState>) -> Result<usize, String> {
    let (db, store) = {
        let rt = state.runtime.read().await;
        let store = rt
            .store
            .clone()
            .ok_or_else(|| "Папка архива не выбрана".to_string())?;
        (rt.db.clone(), store)
    };
    tokio::task::spawn_blocking(move || {
        rebuild_graph_edges(&db, &store, &GraphConfig::default()).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn list_media(
    state: State<'_, AppState>,
) -> Result<Vec<connectome_index::MediaItem>, String> {
    let (db, store) = {
        let rt = state.runtime.read().await;
        let Some(store) = rt.store.clone() else {
            return Ok(Vec::new());
        };
        (rt.db.clone(), store)
    };
    tokio::task::spawn_blocking(move || list_media_items(&db, &store).map_err(|e| e.to_string()))
        .await
        .map_err(|e| e.to_string())?
}

#[derive(Debug, Clone, Serialize)]
pub struct GeminiAuthStatus {
    pub authenticated: bool,
    pub source: Option<String>,
    pub has_webview_cookies: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct GeminiSyncProgress {
    pub phase: String,
    pub current: usize,
    pub total: usize,
    pub chat_title: Option<String>,
    pub imported: usize,
    pub skipped: usize,
    pub errors: usize,
    #[serde(default)]
    pub media_downloaded: usize,
    #[serde(default)]
    pub updated: usize,
    #[serde(default)]
    pub unchanged: usize,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub account_label: Option<String>,
    #[serde(default)]
    pub account_index: Option<usize>,
    #[serde(default)]
    pub accounts_total: Option<usize>,
    pub last_error: Option<String>,
}

#[cfg(any(not(mobile), target_os = "android"))]
pub(crate) fn spawn_resolve_account_email(
    local_cache_dir: PathBuf,
    account_id: String,
    cookie_header: String,
    app: AppHandle,
) {
    tauri::async_runtime::spawn(async move {
        if let Some(email) = detect_google_account_email(&cookie_header).await
            && update_account_label_if_default(&local_cache_dir, &account_id, &email)
        {
            let _ = app.emit("gemini-auth-updated", true);
        }
    });
}

#[cfg(not(mobile))]
pub(crate) fn collect_gemini_cookies_from_webview(win: &tauri::Webview) -> Option<String> {
    let mut jar: BTreeMap<String, String> = BTreeMap::new();
    for domain_url in ["https://gemini.google.com", "https://google.com"] {
        if let Ok(parsed) = domain_url.parse::<tauri::Url>()
            && let Ok(cookies) = win.cookies_for_url(parsed)
        {
            for c in cookies {
                jar.insert(c.name().to_string(), c.value().to_string());
            }
        }
    }
    if !jar.contains_key("__Secure-1PSID") {
        return None;
    }
    let header = jar
        .into_iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("; ");
    Some(header)
}

#[cfg(mobile)]
async fn flush_open_login_window(
    _app: &AppHandle,
    _state: &AppState,
    _local_cache_dir: &std::path::Path,
) -> Option<String> {
    None
}

#[cfg(not(mobile))]
async fn flush_open_login_window(
    app: &AppHandle,
    state: &AppState,
    local_cache_dir: &std::path::Path,
) -> Option<String> {
    let win = app.get_webview_window("gemini-login")?;
    let header = collect_gemini_cookies_from_webview(win.as_ref())?;
    let target = state.login_window_target.read().await.clone();
    let (target_id, target_label) = match target {
        Some((id, lbl)) => (id, Some(lbl)),
        None => {
            let store = load_google_accounts(local_cache_dir);
            let id = store
                .active_account_id
                .clone()
                .unwrap_or_else(|| "acc_1".to_string());
            (id, None)
        }
    };
    let _ = upsert_google_account_cookies(
        local_cache_dir,
        &target_id,
        target_label.as_deref(),
        &header,
        "webview",
        true,
    );
    if let Some(myact) = collect_myactivity_cookies_from_window(&win) {
        let _ = set_account_myactivity_cookies(local_cache_dir, &target_id, &myact);
    }
    let store = load_google_accounts(local_cache_dir);
    if store
        .accounts
        .iter()
        .find(|a| a.id == target_id)
        .is_some_and(|a| is_default_account_label(&a.label))
    {
        spawn_resolve_account_email(
            local_cache_dir.to_path_buf(),
            target_id,
            header.clone(),
            app.clone(),
        );
    }
    Some(header)
}

#[tauri::command]
pub async fn open_gemini_login(
    account_id: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let store = load_google_accounts(&local_cache_dir);

    let (target_id, target_label) = match account_id.as_deref() {
        Some("new") => next_new_account_id_and_label(&store),
        Some(existing) if !existing.trim().is_empty() => {
            let lbl = store
                .accounts
                .iter()
                .find(|a| a.id == existing)
                .map(|a| a.label.clone())
                .unwrap_or_else(|| "Аккаунт Google".to_string());
            (existing.to_string(), lbl)
        }
        _ => {
            if let Some(active) = store.active_account_id.as_ref() {
                let lbl = store
                    .accounts
                    .iter()
                    .find(|a| &a.id == active)
                    .map(|a| a.label.clone())
                    .unwrap_or_else(|| "Аккаунт 1".to_string());
                (active.clone(), lbl)
            } else {
                ("acc_1".to_string(), "Аккаунт 1".to_string())
            }
        }
    };

    #[cfg(target_os = "android")]
    {
        *state.login_window_target.write().await = Some((target_id.clone(), target_label.clone()));
        let res = crate::android_login::open_login(
            &app,
            crate::android_login::LoginRequest {
                profile_name: format!("google_{target_id}"),
                title: format!("Вход в Google Gemini — {target_label}"),
                start_url: "https://gemini.google.com/app".to_string(),
                cookie_urls: vec![
                    "https://gemini.google.com".to_string(),
                    "https://google.com".to_string(),
                    "https://myactivity.google.com".to_string(),
                ],
                js_eval_host: None,
                js_eval_script: None,
                auto_finish_url: None,
                auto_finish_cookie: None,
            },
        )
        .await?;
        let jar = crate::android_login::merge_cookie_jar(
            &res.cookies,
            &["https://gemini.google.com", "https://google.com"],
        );
        if jar.contains_key("__Secure-1PSID")
            && let Some(header) = crate::android_login::format_cookie_header(&jar)
        {
            let _ = upsert_google_account_cookies(
                &local_cache_dir,
                &target_id,
                Some(&target_label),
                &header,
                "webview",
                true,
            );
            let myact_jar = crate::android_login::merge_cookie_jar(
                &res.cookies,
                &["https://myactivity.google.com"],
            );
            if myact_jar.contains_key("OSID") {
                let full_myact = crate::android_login::merge_cookie_jar(
                    &res.cookies,
                    &["https://google.com", "https://myactivity.google.com"],
                );
                if let Some(myact_header) = crate::android_login::format_cookie_header(&full_myact) {
                    let _ = set_account_myactivity_cookies(
                        &local_cache_dir,
                        &target_id,
                        &myact_header,
                    );
                }
            }
            let _ = app.emit("gemini-auth-updated", true);
            spawn_resolve_account_email(local_cache_dir, target_id, header, app);
        }
        return Ok(());
    }
    #[cfg(all(mobile, not(target_os = "android")))]
    {
        let _ = (target_id, target_label, app, state);
        return Err("Вход через всплывающее окно недоступен на этой платформе — используйте ручной ввод cookie/токена или синхронизацию".to_string());
    }
    #[cfg(not(mobile))]
    {
    let _ = (target_id, target_label);
    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();

    if let Some(existing_win) = app.get_webview_window("gemini-login") {
        let _ = flush_open_login_window(&app, &state, &local_cache_dir).await;
        let _ = existing_win.close();
        for _ in 0..20 {
            if app.get_webview_window("gemini-login").is_none() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    }

    let store = load_google_accounts(&local_cache_dir);

    let (target_id, target_label) = match account_id.as_deref() {
        Some("new") => next_new_account_id_and_label(&store),
        Some(existing) if !existing.trim().is_empty() => {
            let lbl = store
                .accounts
                .iter()
                .find(|a| a.id == existing)
                .map(|a| a.label.clone())
                .unwrap_or_else(|| "Аккаунт Google".to_string());
            (existing.to_string(), lbl)
        }
        _ => {
            if let Some(active) = store.active_account_id.as_ref() {
                let lbl = store
                    .accounts
                    .iter()
                    .find(|a| &a.id == active)
                    .map(|a| a.label.clone())
                    .unwrap_or_else(|| "Аккаунт 1".to_string());
                (active.clone(), lbl)
            } else {
                ("acc_1".to_string(), "Аккаунт 1".to_string())
            }
        }
    };

    *state.login_window_target.write().await = Some((target_id.clone(), target_label.clone()));

    let profile_dir = account_profile_dir(&local_cache_dir, &target_id);
    fs::create_dir_all(&profile_dir).map_err(|e| e.to_string())?;

    let url = "https://gemini.google.com/app"
        .parse::<tauri::Url>()
        .map_err(|e| e.to_string())?;

    let app_for_close = app.clone();
    let win_title = format!("Вход в Google Gemini — {target_label}");

    let win = WebviewWindowBuilder::new(&app, "gemini-login", WebviewUrl::External(url))
        .title(&win_title)
        .data_directory(profile_dir)
        .inner_size(1024.0, 760.0)
        .build()
        .map_err(|e| e.to_string())?;

    let win_clone = win.clone();
    let target_id_close = target_id.clone();
    let target_label_close = target_label.clone();
    let cache_for_close = local_cache_dir.clone();
    win.on_window_event(move |event| {
        if let tauri::WindowEvent::CloseRequested { .. } = event
            && let Some(header) = collect_gemini_cookies_from_webview(win_clone.as_ref())
        {
            let _ = upsert_google_account_cookies(
                &cache_for_close,
                &target_id_close,
                Some(&target_label_close),
                &header,
                "webview",
                true,
            );
            if let Some(myact) = collect_myactivity_cookies_from_window(&win_clone) {
                let _ = set_account_myactivity_cookies(&cache_for_close, &target_id_close, &myact);
            }
            let _ = app_for_close.emit("gemini-auth-updated", true);
            spawn_resolve_account_email(
                cache_for_close.clone(),
                target_id_close.clone(),
                header,
                app_for_close.clone(),
            );
        }
    });

    Ok(())
    }
}

#[cfg(not(mobile))]
fn collect_myactivity_cookies_from_window(win: &tauri::WebviewWindow) -> Option<String> {
    let myactivity_url = "https://myactivity.google.com".parse::<tauri::Url>().ok()?;
    let myact_cookies = win.cookies_for_url(myactivity_url).ok()?;
    if !myact_cookies.iter().any(|c| c.name() == "OSID") {
        return None;
    }

    let mut jar: BTreeMap<String, String> = BTreeMap::new();
    for domain_url in ["https://google.com", "https://myactivity.google.com"] {
        if let Ok(parsed) = domain_url.parse::<tauri::Url>()
            && let Ok(cookies) = win.cookies_for_url(parsed)
        {
            for c in cookies {
                jar.insert(c.name().to_string(), c.value().to_string());
            }
        }
    }

    let header = jar
        .into_iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("; ");
    Some(header)
}

async fn ensure_myactivity_cookies_for_account(
    app: &AppHandle,
    local_cache_dir: &std::path::Path,
    account_id: &str,
    account_label: &str,
) -> Result<String, String> {
    let store = load_google_accounts(local_cache_dir);
    if let Some(acc) = store.accounts.iter().find(|a| a.id == account_id)
        && let Some(ref saved_myact) = acc.myactivity_cookie_header
        && saved_myact.contains("OSID=")
    {
        return Ok(saved_myact.clone());
    }

    #[cfg(target_os = "android")]
    {
        let res = crate::android_login::open_login(
            app,
            crate::android_login::LoginRequest {
                profile_name: format!("google_{account_id}"),
                title: format!("Вход в Google MyActivity — {account_label}"),
                start_url: "https://myactivity.google.com/product/gemini?hl=ru".to_string(),
                cookie_urls: vec![
                    "https://google.com".to_string(),
                    "https://myactivity.google.com".to_string(),
                ],
                js_eval_host: None,
                js_eval_script: None,
                auto_finish_url: Some("https://myactivity.google.com".to_string()),
                auto_finish_cookie: Some("OSID".to_string()),
            },
        )
        .await?;
        let myact_jar = crate::android_login::merge_cookie_jar(
            &res.cookies,
            &["https://myactivity.google.com"],
        );
        if !myact_jar.contains_key("OSID") {
            return Err("Окно входа в MyActivity закрыто без cookie OSID".to_string());
        }
        let full_jar = crate::android_login::merge_cookie_jar(
            &res.cookies,
            &["https://google.com", "https://myactivity.google.com"],
        );
        let header = crate::android_login::format_cookie_header(&full_jar)
            .ok_or_else(|| "Cookie MyActivity пусты".to_string())?;
        let _ = set_account_myactivity_cookies(local_cache_dir, account_id, &header);
        return Ok(header);
    }
    #[cfg(all(mobile, not(target_os = "android")))]
    {
        let _ = (app, account_label);
        return Err("Окно входа в MyActivity недоступно на этой платформе — используйте ручной ввод MyActivity cookie".to_string());
    }
    #[cfg(not(mobile))]
    {
    if let Some(existing_win) = app.get_webview_window("myactivity-auth") {
        let _ = existing_win.close();
        for _ in 0..15 {
            if app.get_webview_window("myactivity-auth").is_none() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    }

    let profile_dir = account_profile_dir(local_cache_dir, account_id);
    fs::create_dir_all(&profile_dir).map_err(|e| e.to_string())?;
    let url = "https://myactivity.google.com/product/gemini?hl=ru"
        .parse::<tauri::Url>()
        .map_err(|e| e.to_string())?;

    let win = WebviewWindowBuilder::new(app, "myactivity-auth", WebviewUrl::External(url))
        .title(format!("Вход в Google MyActivity — {account_label}"))
        .data_directory(profile_dir)
        .inner_size(1024.0, 760.0)
        .visible(false)
        .build()
        .map_err(|e| e.to_string())?;

    let mut shown = false;
    for step in 0..300 {
        if app.get_webview_window("myactivity-auth").is_none() {
            return Err("Окно входа в MyActivity закрыто".to_string());
        }
        if let Some(header) = collect_myactivity_cookies_from_window(&win) {
            let _ = set_account_myactivity_cookies(local_cache_dir, account_id, &header);
            let _ = win.close();
            return Ok(header);
        }
        if !shown && step >= 6 {
            let _ = win.show();
            let _ = win.set_focus();
            shown = true;
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
    }

    let _ = win.close();
    Err("Таймаут ожидания авторизации на myactivity.google.com".to_string())
    }
}

#[tauri::command]
pub async fn check_gemini_auth(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<GeminiAuthStatus, String> {
    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();

    if flush_open_login_window(&app, &state, &local_cache_dir)
        .await
        .is_some()
    {
        return Ok(GeminiAuthStatus {
            authenticated: true,
            source: Some("webview".to_string()),
            has_webview_cookies: true,
        });
    }

    let store = load_google_accounts(&local_cache_dir);
    if let Some(active) = store
        .active_account_id
        .as_ref()
        .and_then(|id| store.accounts.iter().find(|a| &a.id == id))
        .or_else(|| store.accounts.first())
        && active.cookie_header.contains("__Secure-1PSID")
    {
        return Ok(GeminiAuthStatus {
            authenticated: true,
            source: Some(active.source.clone()),
            has_webview_cookies: false,
        });
    }

    if let Some(saved) = load_gemini_session_file(&local_cache_dir)
        && saved.cookie_header.contains("__Secure-1PSID")
    {
        return Ok(GeminiAuthStatus {
            authenticated: true,
            source: Some(saved.source),
            has_webview_cookies: false,
        });
    }

    Ok(GeminiAuthStatus {
        authenticated: false,
        source: None,
        has_webview_cookies: false,
    })
}

#[tauri::command]
pub async fn set_gemini_manual_cookies(
    cookie_header: String,
    label: Option<String>,
    new_account: Option<bool>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<GeminiAuthStatus, String> {
    let trimmed = cookie_header.trim();
    if trimmed.is_empty() || !trimmed.contains("__Secure-1PSID") {
        return Err("В строке Cookie отсутствует обязательный __Secure-1PSID".to_string());
    }
    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let store = load_google_accounts(&local_cache_dir);
    let target_id = if new_account.unwrap_or(false) || store.active_account_id.is_none() {
        next_new_account_id_and_label(&store).0
    } else {
        store
            .active_account_id
            .clone()
            .unwrap_or_else(|| "acc_1".to_string())
    };
    let explicit_label = label
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let resolved_label = match explicit_label {
        Some(lbl) => Some(lbl),
        None => detect_google_account_email(trimmed).await,
    };
    upsert_google_account_cookies(
        &local_cache_dir,
        &target_id,
        resolved_label.as_deref(),
        trimmed,
        "manual",
        true,
    )?;
    let _ = app.emit("gemini-auth-updated", true);
    Ok(GeminiAuthStatus {
        authenticated: true,
        source: Some("manual".to_string()),
        has_webview_cookies: false,
    })
}

#[tauri::command]
pub async fn list_google_accounts(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<GoogleAccountSummary>, String> {
    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let store = load_google_accounts(&local_cache_dir);
    let has_default_labels = store
        .accounts
        .iter()
        .any(|a| is_default_account_label(&a.label));
    if has_default_labels
        && state
            .resolving_account_emails
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
    {
        let cache_bg = local_cache_dir.clone();
        let accounts_bg = store.accounts.clone();
        let flag_bg = state.resolving_account_emails.clone();
        let app_bg = app.clone();
        tauri::async_runtime::spawn(async move {
            let mut changed = false;
            for acc in accounts_bg {
                if is_default_account_label(&acc.label)
                    && let Some(email) = detect_google_account_email(&acc.cookie_header).await
                    && update_account_label_if_default(&cache_bg, &acc.id, &email)
                {
                    changed = true;
                }
            }
            flag_bg.store(false, Ordering::Release);
            if changed {
                let _ = app_bg.emit("gemini-auth-updated", true);
            }
        });
    }
    Ok(summarize_google_accounts(&store))
}

#[tauri::command]
pub async fn switch_google_account(
    account_id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<GoogleAccountSummary>, String> {
    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let mut store = load_google_accounts(&local_cache_dir);
    if !store.accounts.iter().any(|a| a.id == account_id) {
        return Err(format!("Аккаунт {account_id} не найден"));
    }
    store.active_account_id = Some(account_id);
    save_google_accounts(&local_cache_dir, &store)?;
    let _ = app.emit("gemini-auth-updated", true);
    Ok(summarize_google_accounts(&store))
}

#[tauri::command]
pub async fn remove_google_account(
    account_id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<GoogleAccountSummary>, String> {
    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let mut store = load_google_accounts(&local_cache_dir);
    store.accounts.retain(|a| a.id != account_id);
    if store.active_account_id.as_deref() == Some(account_id.as_str()) {
        store.active_account_id = store.accounts.first().map(|a| a.id.clone());
    }
    save_google_accounts(&local_cache_dir, &store)?;
    crate::gemini_pane::close_pane_of_account(&app, &account_id);
    #[cfg(target_os = "android")]
    crate::android_login::clear_profile(&app, &format!("google_{account_id}")).await;
    let prof = local_cache_dir.join(format!("profiles/google_{account_id}"));
    if prof.exists() {
        let _ = fs::remove_dir_all(prof);
    }
    let _ = app.emit("gemini-auth-updated", true);
    Ok(summarize_google_accounts(&store))
}

#[tauri::command]
pub async fn rename_google_account(
    account_id: String,
    label: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<GoogleAccountSummary>, String> {
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return Err("Название аккаунта не может быть пустым".to_string());
    }
    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let mut store = load_google_accounts(&local_cache_dir);
    let Some(acc) = store.accounts.iter_mut().find(|a| a.id == account_id) else {
        return Err(format!("Аккаунт {account_id} не найден"));
    };
    acc.label = trimmed.to_string();
    save_google_accounts(&local_cache_dir, &store)?;
    let _ = app.emit("gemini-auth-updated", true);
    Ok(summarize_google_accounts(&store))
}

#[tauri::command]
pub async fn logout_gemini(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    #[cfg(not(mobile))]
    {
        if let Some(win) = app.get_webview_window("gemini-login") {
            let _ = win.clear_all_browsing_data();
            let _ = win.close();
        }
        if let Some(win) = app.get_webview_window("myactivity-auth") {
            let _ = win.clear_all_browsing_data();
            let _ = win.close();
        }
    }
    *state.login_window_target.write().await = None;
    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let mut store = load_google_accounts(&local_cache_dir);
    if let Some(active_id) = store.active_account_id.take() {
        crate::gemini_pane::close_pane_of_account(&app, &active_id);
        #[cfg(target_os = "android")]
        crate::android_login::clear_profile(&app, &format!("google_{active_id}")).await;
        store.accounts.retain(|a| a.id != active_id);
        store.active_account_id = store.accounts.first().map(|a| a.id.clone());
        let _ = save_google_accounts(&local_cache_dir, &store);
    }
    for name in ["gemini_session.json", "myactivity_session.json"] {
        let session_path = local_cache_dir.join(name);
        if session_path.exists() {
            let _ = fs::remove_file(session_path);
        }
    }
    let _ = app.emit("gemini-auth-updated", true);
    Ok(())
}

#[tauri::command]
pub async fn cancel_gemini_sync(state: State<'_, AppState>) -> Result<(), String> {
    state.sync_cancel.store(true, Ordering::Relaxed);
    Ok(())
}

#[tauri::command]
pub async fn toggle_pin_chat(
    chat_id: String,
    pinned: bool,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<(), String> {
    let (db, store) = {
        let rt = state.runtime.read().await;
        let Some(store) = rt.store.clone() else {
            return Err("Archive directory not configured".to_string());
        };
        (rt.db.clone(), store)
    };
    let cid = chat_id.clone();
    tokio::task::spawn_blocking(move || {
        let mut ann = store.read_annotation(&cid).ok().flatten().unwrap_or_else(|| {
            connectome_core::ChatAnnotation {
                schema_version: connectome_core::CURRENT_ANNOTATION_SCHEMA,
                chat_id: cid.clone(),
                custom_title: None,
                tags: Vec::new(),
                pinned: false,
                remote_pinned: false,
                pinned_node_ids: Vec::new(),
                notes_md: String::new(),
                manual_links: Vec::new(),
                updated_at: Utc::now(),
            }
        });
        ann.pinned = pinned;
        if !pinned {
            ann.remote_pinned = false;
        }
        ann.updated_at = Utc::now();
        store.write_annotation(&ann).map_err(|e| e.to_string())?;
        db.set_chat_pinned(&cid, ann.is_pinned())
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;

    let _ = app.emit(
        "archive-updated",
        IndexUpdateEvent {
            updated_chat_ids: vec![chat_id],
            removed_chat_ids: Vec::new(),
            updated_annotation_chat_ids: Vec::new(),
        },
    );
    Ok(())
}

pub(crate) struct SyncFlagReset(pub(crate) std::sync::Arc<std::sync::atomic::AtomicBool>);
impl Drop for SyncFlagReset {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SyncMode {
    Smart,
    CheckUpdates,
    Full,
}

impl SyncMode {
    fn from_params(full_resync: Option<bool>, mode: Option<&str>) -> Self {
        if full_resync.unwrap_or(false) {
            return Self::Full;
        }
        match mode {
            Some("full") => Self::Full,
            Some("check_updates") => Self::CheckUpdates,
            _ => Self::Smart,
        }
    }
}

#[derive(Default)]
struct DesktopSyncCounters {
    imported: usize,
    updated: usize,
    unchanged: usize,
    skipped: usize,
    errors: usize,
    media_downloaded: usize,
    total_chats: usize,
    last_error: Option<String>,
    updated_ids: Vec<String>,
    updated_ann_ids: Vec<String>,
}

/// Runs the optional AI processing of freshly synced chats in the background.
pub(crate) fn spawn_auto_process(
    app: &AppHandle,
    db: &IndexDb,
    store: &ArchiveStore,
    chat_ids: Vec<String>,
) {
    if chat_ids.is_empty() {
        return;
    }
    let (app, db, store) = (app.clone(), db.clone(), store.clone());
    tauri::async_runtime::spawn(async move {
        let cfg_path = {
            let state = app.state::<AppState>();
            let rt = state.runtime.read().await;
            desktop_ai_config_path(&rt.local_cache_dir)
        };
        let result = match connectome_ai::AiConfig::load_or_default(&cfg_path) {
            Ok(cfg) => connectome_ai::process_synced_chats(&cfg, &db, &store, &chat_ids).await,
            Err(err) => Err(err),
        };
        match result {
            Ok(report) if report.processed > 0 => {
                let _ = app.emit(
                    "archive-updated",
                    IndexUpdateEvent {
                        updated_chat_ids: chat_ids,
                        removed_chat_ids: Vec::new(),
                        updated_annotation_chat_ids: Vec::new(),
                    },
                );
            }
            Ok(_) => {}
            Err(err) => warn!("Post-sync processing failed: {err}"),
        }
    });
}

fn sync_remote_pin(
    store: &ArchiveStore,
    db: &connectome_index::IndexDb,
    chat_id: &str,
    remote_pinned: bool,
) -> bool {
    let existing = store.read_annotation(chat_id).ok().flatten();
    if existing.is_none() && !remote_pinned {
        return false;
    }
    let mut ann = existing.unwrap_or_else(|| ChatAnnotation {
        schema_version: connectome_core::CURRENT_ANNOTATION_SCHEMA,
        chat_id: chat_id.to_string(),
        custom_title: None,
        tags: Vec::new(),
        pinned: false,
        remote_pinned: false,
        pinned_node_ids: Vec::new(),
        notes_md: String::new(),
        manual_links: Vec::new(),
        updated_at: Utc::now(),
    });
    if ann.remote_pinned == remote_pinned {
        return false;
    }
    ann.remote_pinned = remote_pinned;
    ann.updated_at = Utc::now();
    if store.write_annotation(&ann).is_ok() {
        let _ = db.set_chat_pinned(chat_id, ann.is_pinned());
        return true;
    }
    false
}

#[tauri::command]
pub async fn start_gemini_sync(
    full_resync: Option<bool>,
    mode: Option<String>,
    sources: Option<Vec<String>>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<GeminiSyncProgress, String> {
    let sync_mode = SyncMode::from_params(full_resync, mode.as_deref());
    let sync_sources = sources.unwrap_or_else(|| vec!["all".to_string()]);
    run_desktop_unified_sync(sync_mode, sync_sources, app, state).await
}

#[tauri::command]
pub async fn start_myactivity_sync(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<GeminiSyncProgress, String> {
    run_desktop_unified_sync(SyncMode::Smart, vec!["myactivity".to_string()], app, state).await
}

async fn run_desktop_unified_sync(
    mode: SyncMode,
    sources: Vec<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<GeminiSyncProgress, String> {
    if state
        .sync_in_progress
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        return Err("Синхронизация уже выполняется".to_string());
    }
    let _reset_guard = SyncFlagReset(state.sync_in_progress.clone());
    let mut _sync_notify = crate::sync_notify::SyncNotifyGuard::start(
        &app,
        crate::sync_notify::SyncSlot::Chats,
        "Синхронизация Gemini",
        "Подготовка…",
    );
    state.sync_cancel.store(false, Ordering::Release);

    let (local_cache_dir, db, store) = {
        let rt = state.runtime.read().await;
        if let Some(w) = &rt.watcher {
            w.set_paused(true);
        }
        let store = rt
            .store
            .clone()
            .ok_or_else(|| "Папка архива не выбрана".to_string())?;
        (rt.local_cache_dir.clone(), rt.db.clone(), store)
    };

    // Ensure watcher is always unpaused when sync exits
    struct WatcherUnpause<'a>(&'a AppState);
    impl Drop for WatcherUnpause<'_> {
        fn drop(&mut self) {
            if let Ok(rt) = self.0.runtime.try_read()
                && let Some(w) = &rt.watcher
            {
                w.set_paused(false);
            }
        }
    }
    let _watcher_unpause = WatcherUnpause(&state);

    // Flush cookies from an open login window if the user started sync before closing it
    let _ = flush_open_login_window(&app, &state, &local_cache_dir).await;

    let mut accounts = collect_sync_accounts(&local_cache_dir);
    if accounts.is_empty() {
        return Err("Не выполнена авторизация в Gemini".to_string());
    }

    let sync_all = sources.is_empty() || sources.iter().any(|s| s == "all");
    let run_gemini = sync_all || sources.iter().any(|s| s == "gemini");
    let run_myactivity = sync_all || sources.iter().any(|s| s == "myactivity");
    let accounts_total = accounts.len();

    let emit_progress = |p: &GeminiSyncProgress| {
        crate::sync_notify::report_chat_progress(&app, p);
        let _ = app.emit("gemini-sync-progress", p);
    };

    emit_progress(&GeminiSyncProgress {
        phase: "auth".to_string(),
        accounts_total: Some(accounts_total),
        ..Default::default()
    });

    let mut counters = DesktopSyncCounters::default();
    let mut known_chat_ids: HashSet<String> = db
        .get_chat_sync_markers()
        .unwrap_or_default()
        .into_keys()
        .collect();

    // Local and fast, so it runs before the network sources. Indexes its own changes.
    if sync_all && let Some(ag_dir) = connectome_core::default_antigravity_dir() {
        let ag =
            run_desktop_antigravity_sync(&app, &db, &store, ag_dir, mode == SyncMode::Full).await;
        counters.imported += ag.imported;
        counters.updated += ag.updated;
        counters.skipped += ag.skipped;
        counters.errors += ag.errors;
        counters.total_chats += ag.total;
        if let Some(err) = ag.last_error {
            counters.last_error = Some(format!("Antigravity: {err}"));
        }
    }

    if run_gemini {
        for (idx, account) in accounts.iter_mut().enumerate() {
            if state.sync_cancel.load(Ordering::Relaxed) {
                break;
            }
            if let Err(err_msg) = sync_single_desktop_gemini_account(
                &app,
                &state,
                &local_cache_dir,
                &db,
                &store,
                account,
                idx + 1,
                accounts_total,
                mode,
                &mut known_chat_ids,
                &mut counters,
            )
            .await
            {
                counters.errors += 1;
                let msg = format!("{}: {err_msg}", account.label);
                warn!("Gemini sync error for account {}: {err_msg}", account.label);
                counters.last_error = Some(msg);
            }
        }
    }

    if run_myactivity && !state.sync_cancel.load(Ordering::Relaxed) {
        let gemini_synced_this_run: HashSet<String> =
            counters.updated_ids.iter().cloned().collect();
        for (idx, account) in accounts.iter().enumerate() {
            if state.sync_cancel.load(Ordering::Relaxed) {
                break;
            }
            sync_desktop_myactivity_for_account(
                &app,
                &state,
                &local_cache_dir,
                &store,
                account,
                idx + 1,
                accounts_total,
                mode == SyncMode::Full,
                &gemini_synced_this_run,
                &mut known_chat_ids,
                &mut counters,
            )
            .await;
        }
    }

    if !counters.updated_ids.is_empty() || !counters.updated_ann_ids.is_empty() {
        emit_progress(&GeminiSyncProgress {
            phase: "indexing".to_string(),
            current: counters.total_chats,
            total: counters.total_chats,
            chat_title: Some("Обновление индекса и графа...".to_string()),
            imported: counters.imported,
            skipped: counters.skipped,
            errors: counters.errors,
            media_downloaded: counters.media_downloaded,
            updated: counters.updated,
            unchanged: counters.unchanged,
            accounts_total: Some(accounts_total),
            last_error: counters.last_error.clone(),
            ..Default::default()
        });

        let db_sync = db.clone();
        let store_sync = store.clone();
        tokio::task::spawn_blocking(move || -> Result<(), String> {
            sync_from_archive(&db_sync, &store_sync).map_err(|e| e.to_string())?;
            rebuild_graph_edges(&db_sync, &store_sync, &GraphConfig::default())
                .map_err(|e| e.to_string())?;
            Ok(())
        })
        .await
        .map_err(|e| e.to_string())??;

        spawn_auto_process(&app, &db, &store, counters.updated_ids.clone());
        let _ = app.emit(
            "archive-updated",
            IndexUpdateEvent {
                updated_chat_ids: counters.updated_ids,
                removed_chat_ids: Vec::new(),
                updated_annotation_chat_ids: counters.updated_ann_ids,
            },
        );
    }

    let final_phase = if state.sync_cancel.load(Ordering::Relaxed) {
        "cancelled"
    } else {
        "done"
    };
    let done = GeminiSyncProgress {
        phase: final_phase.to_string(),
        current: counters.total_chats,
        total: counters.total_chats,
        chat_title: None,
        imported: counters.imported,
        skipped: counters.skipped,
        errors: counters.errors,
        media_downloaded: counters.media_downloaded,
        updated: counters.updated,
        unchanged: counters.unchanged,
        accounts_total: Some(accounts_total),
        last_error: counters.last_error,
        ..Default::default()
    };
    let (res_title, res_text, res_err) = crate::sync_notify::format_chat_result(&done);
    _sync_notify.set_result(res_title, res_text, res_err);
    emit_progress(&done);
    Ok(done)
}

#[allow(clippy::too_many_arguments)]
async fn sync_single_desktop_gemini_account(
    app: &AppHandle,
    state: &AppState,
    local_cache_dir: &std::path::Path,
    db: &connectome_index::IndexDb,
    store: &ArchiveStore,
    account: &mut GoogleAccountRecord,
    account_index: usize,
    accounts_total: usize,
    mode: SyncMode,
    known_chat_ids: &mut HashSet<String>,
    counters: &mut DesktopSyncCounters,
) -> Result<(), String> {
    let existing_markers = if mode == SyncMode::Full {
        HashMap::new()
    } else {
        db.get_chat_sync_markers().unwrap_or_default()
    };

    let client = std::sync::Arc::new(
        GeminiSyncClient::new(&account.cookie_header).map_err(|e| e.to_string())?,
    );
    let (tokens, detected_email) = client
        .fetch_session_with_email()
        .await
        .map_err(|e| e.to_string())?;
    let tokens = std::sync::Arc::new(tokens);

    if let Some(email) = detected_email
        && is_default_account_label(&account.label)
        && update_account_label_if_default(local_cache_dir, &account.id, &email)
    {
        account.label = email;
        let _ = app.emit("gemini-auth-updated", true);
    }

    let emit_progress = |p: &GeminiSyncProgress| {
        crate::sync_notify::report_chat_progress(app, p);
        let _ = app.emit("gemini-sync-progress", p);
    };

    emit_progress(&GeminiSyncProgress {
        phase: "listing".to_string(),
        current: 0,
        total: 0,
        chat_title: Some(format!("{} — список чатов...", account.label)),
        imported: counters.imported,
        skipped: counters.skipped,
        errors: counters.errors,
        media_downloaded: counters.media_downloaded,
        updated: counters.updated,
        unchanged: counters.unchanged,
        provider: Some("gemini".to_string()),
        account_label: Some(account.label.clone()),
        account_index: Some(account_index),
        accounts_total: Some(accounts_total),
        last_error: counters.last_error.clone(),
    });

    // Stopping early is only safe once the whole history has been saved: after an interrupted
    // sync, unchanged recent chats may be followed by older ones that were never fetched.
    let history_source = format!("gemini:{}", account.id);
    let history_complete =
        is_sync_history_complete(local_cache_dir, store.root(), &history_source);
    let mut early_stop = (mode == SyncMode::Smart && history_complete)
        .then(|| DeltaEarlyStop::new(DEFAULT_EARLY_STOP_THRESHOLD));
    let listing = client
        .list_chats_with_early_stop(
            &tokens,
            None,
            |_, _, _| {},
            |found| {
                emit_progress(&GeminiSyncProgress {
                    phase: "listing".to_string(),
                    current: found,
                    total: 0,
                    chat_title: Some(format!("{} — найдено {found}...", account.label)),
                    provider: Some("gemini".to_string()),
                    account_label: Some(account.label.clone()),
                    account_index: Some(account_index),
                    accounts_total: Some(accounts_total),
                    ..Default::default()
                });
            },
            |page_items| {
                let Some(es) = early_stop.as_mut() else {
                    return false;
                };
                for summary in page_items {
                    let chat_id = format!("gemini_{}", summary.external_id);
                    if let Some(marker) = existing_markers.get(&chat_id) {
                        let title_changed =
                            !summary.title.is_empty() && summary.title != marker.title;
                        let time_newer = match (
                            summary.updated_at,
                            chrono::DateTime::parse_from_rfc3339(&marker.updated_at).ok(),
                        ) {
                            (Some(remote_ts), Some(local_ts)) => {
                                remote_ts > local_ts.with_timezone(&Utc)
                            }
                            _ => false,
                        };
                        if es.observe(true, title_changed || time_newer) {
                            return true;
                        }
                    } else {
                        es.observe(false, true);
                    }
                }
                false
            },
        )
        .await
        .map_err(|e| e.to_string())?;

    let summaries = listing.chats;
    let errors_before = counters.errors;
    set_sync_history_complete(local_cache_dir, store.root(), &history_source, false);

    counters.total_chats += summaries.len();
    let index_map = std::sync::Arc::new(GeminiIndexMap::default());

    let mut to_fetch = Vec::new();
    for summary in &summaries {
        let chat_id = format!("gemini_{}", summary.external_id);
        let marker_opt = existing_markers.get(&chat_id);
        // Fast path: if neither remote nor index says pinned, skip reading annotation JSON from disk.
        let needs_pin_check = summary.is_pinned || marker_opt.is_some_and(|m| m.is_pinned);
        if needs_pin_check && sync_remote_pin(store, db, &chat_id, summary.is_pinned) {
            counters.updated_ann_ids.push(chat_id.clone());
        }

        if mode == SyncMode::Smart
            && let Some(marker) = marker_opt
        {
            let title_changed = !summary.title.is_empty() && summary.title != marker.title;
            let time_newer = match (
                summary.updated_at,
                chrono::DateTime::parse_from_rfc3339(&marker.updated_at).ok(),
            ) {
                (Some(remote_ts), Some(local_ts)) => remote_ts > local_ts.with_timezone(&Utc),
                _ => false,
            };
            if !title_changed && !time_newer {
                counters.skipped += 1;
                known_chat_ids.insert(chat_id);
                continue;
            }
        }
        to_fetch.push(summary.clone());
    }

    const CONCURRENCY: usize = 4;
    const MEDIA_CONCURRENCY: usize = 4;
    let mut auth_aborted = false;
    let mut fetch_iter = to_fetch.into_iter();
    let mut join_set = tokio::task::JoinSet::new();

    let spawn_chat = |join_set: &mut tokio::task::JoinSet<_>,
                      summary: connectome_core::GeminiChatSummary| {
        let client_c = client.clone();
        let tokens_c = tokens.clone();
        let index_map_c = index_map.clone();
        let store_c = store.clone();
        let account_id_c = account.id.clone();
        let account_label_c = account.label.clone();
        let existing_marker = existing_markers
            .get(&format!("gemini_{}", summary.external_id))
            .cloned();

        join_set.spawn(async move {
            let mut doc = client_c
                .fetch_chat(
                    &tokens_c,
                    &summary.external_id,
                    Some(&summary.title),
                    &index_map_c,
                )
                .await
                .map_err(|e| (summary.title.clone(), e))?;

            let has_remote_media = doc.nodes.values().any(|n| {
                n.attachments.iter().any(|a| {
                    a.relative_path.starts_with("http://")
                        || a.relative_path.starts_with("https://")
                })
            });

            if has_remote_media
                && mode != SyncMode::Full
                && existing_marker.is_some()
                && let Ok(Some(local_doc)) = store_c.read_chat(&doc.id)
                && chat_matches_local_with_cached_media(&local_doc, &doc, &store_c)
            {
                return Ok::<(String, String, usize, bool), (String, connectome_core::CoreError)>((
                    doc.id,
                    summary.title,
                    0,
                    false,
                ));
            }

            let chat_media_count = connectome_core::sync::download_doc_attachments(
                &store_c,
                &mut doc,
                MEDIA_CONCURRENCY,
                |url| {
                    let c = client_c.clone();
                    async move { c.download_attachment(&url).await }
                },
            )
            .await;

            if let Ok(harvester) = VendorHarvester::with_defaults() {
                let _ = harvester.harvest_chat_widgets(&store_c, &mut doc).await;
            }

            let mut meta = doc.metadata.as_object().cloned().unwrap_or_default();
            if summary.is_pinned {
                meta.insert("gemini_pinned".to_string(), serde_json::Value::Bool(true));
            }
            meta.insert(
                "account_id".to_string(),
                serde_json::Value::String(account_id_c),
            );
            meta.insert(
                "account_label".to_string(),
                serde_json::Value::String(account_label_c),
            );
            doc.metadata = serde_json::Value::Object(meta);

            if let Err(err) = doc.refresh_content_hash() {
                warn!(chat_id = %doc.id, "Failed to hash chat: {err}");
            }

            if let Some(marker) = existing_marker
                && mode != SyncMode::Full
                && doc.content_hash == marker.content_hash
                && doc.title == marker.title
            {
                return Ok((doc.id, summary.title, chat_media_count, false));
            }

            store_c
                .write_chat(&doc)
                .map_err(|e| (summary.title.clone(), e))?;
            Ok((doc.id, summary.title, chat_media_count, true))
        });
    };

    for _ in 0..CONCURRENCY {
        if state.sync_cancel.load(Ordering::Relaxed) {
            break;
        }
        let Some(summary) = fetch_iter.next() else {
            break;
        };
        spawn_chat(&mut join_set, summary);
    }

    let mut completed_since_emit = 0usize;
    while let Some(res) = join_set.join_next().await {
        let mut last_title: Option<String> = None;
        match res {
            Ok(Ok((doc_id, title, chat_media, wrote))) => {
                counters.media_downloaded += chat_media;
                last_title = Some(title);
                known_chat_ids.insert(doc_id.clone());
                if wrote {
                    if existing_markers.contains_key(&doc_id) {
                        counters.updated += 1;
                    } else {
                        counters.imported += 1;
                    }
                    counters.updated_ids.push(doc_id);
                } else {
                    counters.unchanged += 1;
                }
            }
            Ok(Err((title, err))) => {
                counters.errors += 1;
                last_title = Some(title);
                counters.last_error = Some(format!("{}: {err}", account.label));
                if matches!(err, connectome_core::CoreError::Auth(_)) {
                    auth_aborted = true;
                }
            }
            Err(join_err) => {
                counters.errors += 1;
                counters.last_error = Some(format!("{}: {join_err}", account.label));
            }
        }

        if !auth_aborted && !state.sync_cancel.load(Ordering::Relaxed) {
            if let Some(summary) = fetch_iter.next() {
                spawn_chat(&mut join_set, summary);
            }
        } else {
            join_set.abort_all();
        }

        completed_since_emit += 1;
        if completed_since_emit >= 4 || join_set.is_empty() {
            completed_since_emit = 0;
            emit_progress(&GeminiSyncProgress {
                phase: "syncing".to_string(),
                current: (counters.skipped
                    + counters.imported
                    + counters.updated
                    + counters.unchanged
                    + counters.errors)
                    .min(counters.total_chats),
                total: counters.total_chats,
                chat_title: last_title,
                imported: counters.imported,
                skipped: counters.skipped,
                errors: counters.errors,
                media_downloaded: counters.media_downloaded,
                updated: counters.updated,
                unchanged: counters.unchanged,
                provider: Some("gemini".to_string()),
                account_label: Some(account.label.clone()),
                account_index: Some(account_index),
                accounts_total: Some(accounts_total),
                last_error: counters.last_error.clone(),
            });
        }

        if auth_aborted || state.sync_cancel.load(Ordering::Relaxed) {
            break;
        }
    }

    if listing.complete
        && counters.errors == errors_before
        && !state.sync_cancel.load(Ordering::Relaxed)
    {
        set_sync_history_complete(local_cache_dir, store.root(), &history_source, true);
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn sync_desktop_myactivity_for_account(
    app: &AppHandle,
    state: &AppState,
    local_cache_dir: &std::path::Path,
    store: &ArchiveStore,
    account: &GoogleAccountRecord,
    account_index: usize,
    accounts_total: usize,
    full_resync: bool,
    gemini_synced_this_run: &HashSet<String>,
    known_chat_ids: &mut HashSet<String>,
    counters: &mut DesktopSyncCounters,
) {
    let emit_progress = |p: &GeminiSyncProgress| {
        crate::sync_notify::report_chat_progress(app, p);
        let _ = app.emit("gemini-sync-progress", p);
    };

    emit_progress(&GeminiSyncProgress {
        phase: "myactivity".to_string(),
        current: counters.imported + counters.skipped,
        total: counters.total_chats,
        chat_title: Some(format!("{} — MyActivity...", account.label)),
        imported: counters.imported,
        skipped: counters.skipped,
        errors: counters.errors,
        media_downloaded: counters.media_downloaded,
        updated: counters.updated,
        unchanged: counters.unchanged,
        provider: Some("myactivity".to_string()),
        account_label: Some(account.label.clone()),
        account_index: Some(account_index),
        accounts_total: Some(accounts_total),
        last_error: counters.last_error.clone(),
    });

    let initial_cookie = account
        .myactivity_cookie_header
        .as_deref()
        .filter(|s| s.contains("OSID="))
        .unwrap_or(account.cookie_header.as_str())
        .to_string();

    let Ok(mut myact_client) = MyActivityClient::new(&initial_cookie) else {
        return;
    };

    let gemini_ctx = match GeminiSyncClient::new(&account.cookie_header) {
        Ok(g_client) => match g_client.fetch_session_tokens().await {
            Ok(g_tokens) => Some((std::sync::Arc::new(g_client), std::sync::Arc::new(g_tokens))),
            Err(_) => None,
        },
        Err(_) => None,
    };
    let index_map = std::sync::Arc::new(GeminiIndexMap::default());
    let mut cursor: Option<String> = None;
    let mut seen_cursors = HashSet::new();
    let mut attempted_gemini_ids = HashSet::new();
    let mut failed_gemini_ids = HashSet::new();
    let mut retried_webview_osid = account
        .myactivity_cookie_header
        .as_deref()
        .is_some_and(|s| s.contains("OSID="));

    for _page in 0..200 {
        if state.sync_cancel.load(Ordering::Relaxed) {
            break;
        }
        let (entries, next_cursor) = match myact_client.fetch_page(cursor.as_deref()).await {
            Ok(res) => res,
            Err(connectome_core::CoreError::Auth(msg)) => {
                if !retried_webview_osid && account.source == "webview" {
                    retried_webview_osid = true;
                    match ensure_myactivity_cookies_for_account(
                        app,
                        local_cache_dir,
                        &account.id,
                        &account.label,
                    )
                    .await
                    {
                        Ok(osid_cookie) => {
                            if let Ok(new_client) = MyActivityClient::new(&osid_cookie) {
                                myact_client = new_client;
                                if let Ok(res) = myact_client.fetch_page(cursor.as_deref()).await {
                                    res
                                } else {
                                    break;
                                }
                            } else {
                                break;
                            }
                        }
                        Err(err) => {
                            warn!(
                                account = %account.label,
                                "Skipping MyActivity for account: {err}"
                            );
                            break;
                        }
                    }
                } else {
                    warn!(account = %account.label, "MyActivity auth unavailable: {msg}");
                    break;
                }
            }
            Err(err) => {
                warn!(account = %account.label, "MyActivity page error: {err}");
                break;
            }
        };
        if entries.is_empty() {
            break;
        }

        let mut missing_gemini: Vec<String> = Vec::new();
        let mut fallback_entries = Vec::new();

        for entry in entries {
            if let Some(ref cid) = entry.gemini_chat_id {
                let full_doc_id = format!("gemini_{cid}");
                if gemini_synced_this_run.contains(&full_doc_id)
                    || (!full_resync && known_chat_ids.contains(&full_doc_id))
                {
                    counters.skipped += 1;
                    continue;
                }
                if attempted_gemini_ids.insert(cid.clone()) {
                    if gemini_ctx.is_some() {
                        missing_gemini.push(cid.clone());
                    } else {
                        failed_gemini_ids.insert(cid.clone());
                    }
                } else if !failed_gemini_ids.contains(cid) {
                    counters.skipped += 1;
                    continue;
                }
                fallback_entries.push(entry);
            } else {
                fallback_entries.push(entry);
            }
        }

        if let Some((ref g_client, ref g_tokens)) = gemini_ctx
            && !missing_gemini.is_empty()
        {
            const CONCURRENCY: usize = 4;
            const MEDIA_CONCURRENCY: usize = 4;
            let mut iter = missing_gemini.into_iter();
            let mut join_set = tokio::task::JoinSet::new();

            let spawn_missing = |join_set: &mut tokio::task::JoinSet<_>, cid: String| {
                let g_client_c = g_client.clone();
                let g_tokens_c = g_tokens.clone();
                let index_map_c = index_map.clone();
                let store_c = store.clone();
                let acc_id_c = account.id.clone();
                let acc_label_c = account.label.clone();
                join_set.spawn(async move {
                    // MyActivity's `entry.title` is the latest user prompt, not the chat title.
                    // Preserve any real local title; otherwise let the parser infer from the first prompt.
                    let existing_title = store_c
                        .read_chat(&format!("gemini_{cid}"))
                        .ok()
                        .flatten()
                        .map(|d| d.title)
                        .filter(|t| {
                            let trimmed = t.trim();
                            !trimmed.is_empty()
                                && !trimmed.starts_with("Gemini Chat ")
                                && !trimmed.starts_with("Gemini MyActivity")
                        });
                    let mut full_doc = g_client_c
                        .fetch_chat(
                            &g_tokens_c,
                            &cid,
                            existing_title.as_deref(),
                            &index_map_c,
                        )
                        .await
                        .map_err(|e| (cid.clone(), e.to_string(), true))?;

                    let chat_media_count = connectome_core::sync::download_doc_attachments(
                        &store_c,
                        &mut full_doc,
                        MEDIA_CONCURRENCY,
                        |url| {
                            let c = g_client_c.clone();
                            async move { c.download_attachment(&url).await }
                        },
                    )
                    .await;

                    if let Ok(harvester) = VendorHarvester::with_defaults() {
                        let _ = harvester.harvest_chat_widgets(&store_c, &mut full_doc).await;
                    }

                    let mut meta = full_doc.metadata.as_object().cloned().unwrap_or_default();
                    meta.insert(
                        "account_id".to_string(),
                        serde_json::Value::String(acc_id_c),
                    );
                    meta.insert(
                        "account_label".to_string(),
                        serde_json::Value::String(acc_label_c),
                    );
                    full_doc.metadata = serde_json::Value::Object(meta);

                    let _ = full_doc.refresh_content_hash();
                    store_c
                        .write_chat(&full_doc)
                        .map_err(|e| (cid.clone(), e.to_string(), false))?;
                    Ok::<(String, usize), (String, String, bool)>((
                        full_doc.id,
                        chat_media_count,
                    ))
                });
            };

            for _ in 0..CONCURRENCY {
                if state.sync_cancel.load(Ordering::Relaxed) {
                    break;
                }
                let Some(cid) = iter.next() else {
                    break;
                };
                spawn_missing(&mut join_set, cid);
            }

            while let Some(res) = join_set.join_next().await {
                match res {
                    Ok(Ok((full_id, chat_media))) => {
                        counters.imported += 1;
                        counters.media_downloaded += chat_media;
                        known_chat_ids.insert(full_id.clone());
                        counters.updated_ids.push(full_id);
                    }
                    Ok(Err((cid, _err, is_fetch_err))) => {
                        if is_fetch_err {
                            failed_gemini_ids.insert(cid);
                        } else {
                            counters.errors += 1;
                        }
                    }
                    Err(_) => {
                        counters.errors += 1;
                    }
                }
                if !state.sync_cancel.load(Ordering::Relaxed) {
                    if let Some(cid) = iter.next() {
                        spawn_missing(&mut join_set, cid);
                    }
                } else {
                    join_set.abort_all();
                    break;
                }
            }
        }

        for entry in fallback_entries {
            if state.sync_cancel.load(Ordering::Relaxed) {
                break;
            }
            if let Some(ref cid) = entry.gemini_chat_id
                && !failed_gemini_ids.contains(cid)
            {
                continue;
            }
            let Ok(mut doc) = myactivity_entry_to_chat_document(&entry) else {
                counters.errors += 1;
                continue;
            };
            if !full_resync && known_chat_ids.contains(&doc.id) {
                counters.skipped += 1;
                continue;
            }
            for node in doc.nodes.values_mut() {
                for att in &mut node.attachments {
                    if att.relative_path.starts_with("http://")
                        || att.relative_path.starts_with("https://")
                    {
                        let url = att.relative_path.clone();
                        if let Ok((bytes, mime)) = myact_client.download_media(&url).await
                            && connectome_core::store_downloaded_attachment(
                                store,
                                att,
                                &bytes,
                                mime,
                            )
                            .is_ok()
                        {
                            counters.media_downloaded += 1;
                        }
                    }
                }
                connectome_core::cleanup_node_attachments(&mut node.attachments);
            }
            let mut meta = doc.metadata.as_object().cloned().unwrap_or_default();
            meta.insert(
                "account_id".to_string(),
                serde_json::Value::String(account.id.clone()),
            );
            meta.insert(
                "account_label".to_string(),
                serde_json::Value::String(account.label.clone()),
            );
            doc.metadata = serde_json::Value::Object(meta);

            let _ = doc.refresh_content_hash();
            if store.write_chat(&doc).is_ok() {
                counters.imported += 1;
                known_chat_ids.insert(doc.id.clone());
                counters.updated_ids.push(doc.id);
            } else {
                counters.errors += 1;
            }
        }

        emit_progress(&GeminiSyncProgress {
            phase: "myactivity".to_string(),
            current: counters.imported + counters.skipped,
            total: counters.imported + counters.skipped + counters.errors,
            chat_title: Some(format!("{} — MyActivity", account.label)),
            imported: counters.imported,
            skipped: counters.skipped,
            errors: counters.errors,
            media_downloaded: counters.media_downloaded,
            updated: counters.updated,
            unchanged: counters.unchanged,
            provider: Some("myactivity".to_string()),
            account_label: Some(account.label.clone()),
            account_index: Some(account_index),
            accounts_total: Some(accounts_total),
            last_error: counters.last_error.clone(),
        });

        match next_cursor {
            Some(c) if seen_cursors.insert(c.clone()) => cursor = Some(c),
            _ => break,
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn desktop_ai_config_path(cache_dir: &std::path::Path) -> PathBuf {
    cache_dir.join("ai_config.json")
}

#[tauri::command]
pub async fn get_ai_config(state: State<'_, AppState>) -> Result<connectome_ai::AiConfig, String> {
    let path = {
        let rt = state.runtime.read().await;
        desktop_ai_config_path(&rt.local_cache_dir)
    };
    let cfg = connectome_ai::AiConfig::load_or_default(&path).map_err(|e| e.to_string())?;
    Ok(cfg.masked())
}

#[tauri::command]
pub async fn save_ai_config(
    state: State<'_, AppState>,
    config: connectome_ai::AiConfig,
) -> Result<connectome_ai::AiConfig, String> {
    let path = {
        let rt = state.runtime.read().await;
        desktop_ai_config_path(&rt.local_cache_dir)
    };
    let existing = connectome_ai::AiConfig::load_or_default(&path).map_err(|e| e.to_string())?;
    let merged = connectome_ai::AiConfig::merge_from_client(&existing, config);
    merged.save(&path).map_err(|e| e.to_string())?;
    Ok(merged.masked())
}

#[tauri::command]
pub async fn list_ai_models(
    state: State<'_, AppState>,
    mut profile: connectome_ai::AiProviderProfile,
) -> Result<Vec<String>, String> {
    if profile
        .api_key
        .as_deref()
        .map(|k| k.contains("***"))
        .unwrap_or(false)
    {
        let path = {
            let rt = state.runtime.read().await;
            desktop_ai_config_path(&rt.local_cache_dir)
        };
        let existing =
            connectome_ai::AiConfig::load_or_default(&path).map_err(|e| e.to_string())?;
        profile.api_key = existing
            .profiles
            .into_iter()
            .find(|p| p.id == profile.id)
            .and_then(|p| p.api_key);
    }
    let client = connectome_ai::LlmClient::new(profile).map_err(|e| e.to_string())?;
    client.list_models().await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_mcp_servers(
    state: State<'_, AppState>,
) -> Result<connectome_ai::McpGatewayView, String> {
    state.mcp_gateway.view(true, true).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn save_mcp_servers(
    state: State<'_, AppState>,
    config: connectome_ai::McpGatewayConfig,
) -> Result<connectome_ai::McpGatewayView, String> {
    state
        .mcp_gateway
        .save_from_client(config, true)
        .await
        .map_err(|e| e.to_string())?;
    state.mcp_gateway.view(true, true).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn probe_mcp_server(
    state: State<'_, AppState>,
    id: String,
) -> Result<Vec<connectome_ai::McpToolInfo>, String> {
    state.mcp_gateway.probe(&id).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_cli_agents(
    state: State<'_, AppState>,
) -> Result<connectome_ai::CliAgentsView, String> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    Ok(connectome_ai::list_cli_agents(&cache_dir, true).await)
}

#[tauri::command]
pub async fn install_cli_agent(
    app: AppHandle,
    state: State<'_, AppState>,
    agent: connectome_ai::CliAgent,
) -> Result<connectome_ai::CliAgentStatus, String> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    #[cfg(target_os = "android")]
    {
        let termux_pkg = agent.android_termux_package().map(str::to_string);
        let install_cmd = if let Some(pkg) = &termux_pkg {
            format!("{pkg} --version")
        } else {
            agent
                .android_install_command()
                .ok_or_else(|| {
                    format!(
                        "Установите {} вручную внутри Bionic-терминала: {}",
                        agent.label(),
                        agent.install_command()
                    )
                })?
                .to_string()
        };
        let need_bootstrap = !connectome_ai::is_bionic_ready();
        let need_base = !connectome_ai::is_node_ready();
        let extra_packages = termux_pkg.into_iter().collect::<Vec<_>>();
        let wait_for_host = need_base || !extra_packages.is_empty();
        let res = crate::android_linux::open_terminal(
            &app,
            crate::android_linux::TerminalRequest {
                title: format!("Установка {}", agent.label()),
                command: install_cmd,
                cwd: String::new(),
                env: std::collections::BTreeMap::new(),
                bootstrap_first: need_bootstrap,
                wait_for_host,
                install_base: need_base,
                extra_packages,
            },
        )
        .await?;
        connectome_ai::fixup_installed_scripts();
        let view = connectome_ai::list_cli_agents(&cache_dir, true).await;
        let status = view
            .agents
            .into_iter()
            .find(|a| a.id == agent)
            .ok_or_else(|| "Агент не найден после установки".to_string())?;
        if !status.installed && !res.ok {
            return Err(format!(
                "Установка {} завершилась с кодом {}",
                agent.label(),
                res.exit_code
            ));
        }
        return Ok(status);
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = &app;
        connectome_ai::install_cli_agent(&cache_dir, agent)
            .await
            .map_err(|e| e.to_string())
    }
}

#[tauri::command]
pub async fn login_cli_agent(
    app: AppHandle,
    state: State<'_, AppState>,
    agent: connectome_ai::CliAgent,
    account_id: Option<String>,
) -> Result<(), String> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    #[cfg(target_os = "android")]
    {
        let (cmd, env_pairs) = agent
            .android_login_spec(&cache_dir, account_id.as_deref())
            .map_err(|e| e.to_string())?;
        let env: std::collections::BTreeMap<String, String> = env_pairs.into_iter().collect();
        let need_bootstrap = !connectome_ai::is_bionic_ready();
        let need_base = !connectome_ai::is_node_ready();
        connectome_ai::fixup_installed_scripts();
        let _ = crate::android_linux::open_terminal(
            &app,
            crate::android_linux::TerminalRequest {
                title: format!("Вход в {}", agent.label()),
                command: cmd,
                cwd: String::new(),
                env,
                bootstrap_first: need_bootstrap,
                wait_for_host: need_base,
                install_base: need_base,
                extra_packages: Vec::new(),
            },
        )
        .await?;
        return Ok(());
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = &app;
        connectome_ai::open_cli_agent_login(&cache_dir, agent, account_id.as_deref())
            .map_err(|e| e.to_string())
    }
}

#[tauri::command]
pub async fn logout_cli_agent(
    state: State<'_, AppState>,
    agent: connectome_ai::CliAgent,
    account_id: Option<String>,
) -> Result<(), String> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    connectome_ai::logout_cli_agent(&cache_dir, agent, account_id.as_deref())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn remove_cli_account_data(
    state: State<'_, AppState>,
    agent: connectome_ai::CliAgent,
    account_id: String,
) -> Result<(), String> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    connectome_ai::remove_cli_account_data(&cache_dir, agent, &account_id)
        .map_err(|e| e.to_string())
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", content = "text", rename_all = "snake_case")]
pub enum AiStreamEvent {
    Delta(String),
    Status(String),
}

#[tauri::command]
pub async fn cli_agent_chat(
    app: AppHandle,
    state: State<'_, AppState>,
    req: connectome_ai::CliChatRequest,
    on_event: tauri::ipc::Channel<AiStreamEvent>,
) -> Result<connectome_ai::ContinueChatResponse, String> {
    #[cfg(target_os = "android")]
    let _fg_guard = crate::android_linux::ForegroundGuard::start(
        &app,
        &format!("Выполняется запрос {}", req.agent.label()),
    )
    .await;
    #[cfg(not(target_os = "android"))]
    let _ = &app;
    let (cache_dir, store, db) = {
        let rt = state.runtime.read().await;
        let store = rt
            .store
            .clone()
            .ok_or_else(|| "Archive directory is not configured".to_string())?;
        (rt.local_cache_dir.clone(), store, rt.db.clone())
    };
    connectome_ai::cli_agent_chat(
        &store,
        &db,
        &cache_dir,
        &req,
        |delta| {
            let _ = on_event.send(AiStreamEvent::Delta(delta.to_string()));
        },
        |status| {
            let _ = on_event.send(AiStreamEvent::Status(status.to_string()));
        },
    )
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn ai_agent(
    state: State<'_, AppState>,
    req: connectome_ai::AgentRequest,
    on_event: tauri::ipc::Channel<AiStreamEvent>,
) -> Result<connectome_ai::AgentResponse, String> {
    let (cfg_path, store, db) = {
        let rt = state.runtime.read().await;
        let store = rt
            .store
            .clone()
            .ok_or_else(|| "Archive directory is not configured".to_string())?;
        (
            desktop_ai_config_path(&rt.local_cache_dir),
            store,
            rt.db.clone(),
        )
    };
    let cfg = connectome_ai::AiConfig::load_or_default(&cfg_path)
        .map_err(|e| e.to_string())?
        .with_model(req.model.as_ref());
    connectome_ai::agent_turn(
        &cfg,
        &store,
        &db,
        Some(&state.mcp_gateway),
        &req,
        |delta| {
            let _ = on_event.send(AiStreamEvent::Delta(delta.to_string()));
        },
        |status| {
            let _ = on_event.send(AiStreamEvent::Status(status.to_string()));
        },
    )
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn ai_ask(
    state: State<'_, AppState>,
    req: connectome_ai::AskRequest,
    on_event: tauri::ipc::Channel<AiStreamEvent>,
) -> Result<connectome_ai::AskResponse, String> {
    let (cfg_path, store_opt, db) = {
        let rt = state.runtime.read().await;
        (
            desktop_ai_config_path(&rt.local_cache_dir),
            rt.store.clone(),
            rt.db.clone(),
        )
    };
    let cfg = connectome_ai::AiConfig::load_or_default(&cfg_path)
        .map_err(|e| e.to_string())?
        .with_model(req.model.as_ref());
    let mut resp = connectome_ai::ask_archive(&cfg, &db, &req, |delta| {
        let _ = on_event.send(AiStreamEvent::Delta(delta.to_string()));
    })
    .await
    .map_err(|e| e.to_string())?;

    if req.persist {
        if let Some(store) = &store_opt {
            if let Ok(saved_id) = connectome_ai::persist_connectome_exchange_auto_title(
                &cfg,
                store,
                &db,
                req.chat_id.as_deref(),
                &req.question,
                &resp.answer,
                &resp.model,
                serde_json::json!({
                    "model": resp.model,
                    "citations": resp.citations,
                    "project_id": req.scope.project_id(),
                }),
            )
            .await {
                if let Some(pid) = req.scope.project_id() {
                    if let Err(err) = connectome_ai::attach_chat_to_project(store, &db, &saved_id, pid) {
                        tracing::warn!("Failed to attach chat {saved_id} to project {pid}: {err}");
                    }
                }
                resp.saved_chat_id = Some(saved_id);
            }
        }
    }
    Ok(resp)
}

#[tauri::command]
pub async fn ai_synthesize(
    state: State<'_, AppState>,
    req: connectome_ai::SynthesizeRequest,
    on_event: tauri::ipc::Channel<AiStreamEvent>,
) -> Result<connectome_ai::AskResponse, String> {
    let (cfg_path, store_opt, db) = {
        let rt = state.runtime.read().await;
        (
            desktop_ai_config_path(&rt.local_cache_dir),
            rt.store.clone(),
            rt.db.clone(),
        )
    };
    let cfg = connectome_ai::AiConfig::load_or_default(&cfg_path)
        .map_err(|e| e.to_string())?
        .with_model(req.model.as_ref());
    let mut resp = connectome_ai::synthesize_scope(&cfg, &db, &req, |delta| {
        let _ = on_event.send(AiStreamEvent::Delta(delta.to_string()));
    })
    .await
    .map_err(|e| e.to_string())?;

    if req.persist {
        if let Some(store) = &store_opt {
            if let Ok(saved_id) = connectome_ai::persist_connectome_exchange_auto_title(
                &cfg,
                store,
                &db,
                req.chat_id.as_deref(),
                &req.prompt,
                &resp.answer,
                &resp.model,
                serde_json::json!({
                    "model": resp.model,
                    "citations": resp.citations,
                    "project_id": req.scope.project_id(),
                }),
            )
            .await {
                if let Some(pid) = req.scope.project_id() {
                    if let Err(err) = connectome_ai::attach_chat_to_project(store, &db, &saved_id, pid) {
                        tracing::warn!("Failed to attach chat {saved_id} to project {pid}: {err}");
                    }
                }
                resp.saved_chat_id = Some(saved_id);
            }
        }
    }
    Ok(resp)
}

#[tauri::command]
pub async fn ai_batch_tag_preview(
    state: State<'_, AppState>,
    req: connectome_ai::BatchTagPreviewRequest,
) -> Result<Vec<connectome_ai::BatchTagCandidate>, String> {
    let (cfg_path, db) = {
        let rt = state.runtime.read().await;
        (desktop_ai_config_path(&rt.local_cache_dir), rt.db.clone())
    };
    let cfg = connectome_ai::AiConfig::load_or_default(&cfg_path)
        .map_err(|e| e.to_string())?
        .with_model(req.model.as_ref());
    connectome_ai::preview_batch_tag(&cfg, &db, &req)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn ai_batch_tag_apply(
    state: State<'_, AppState>,
    req: connectome_ai::BatchTagApplyRequest,
) -> Result<usize, String> {
    let (store, db) = {
        let rt = state.runtime.read().await;
        let store = rt
            .store
            .clone()
            .ok_or_else(|| "Archive directory is not configured".to_string())?;
        (store, rt.db.clone())
    };
    tokio::task::spawn_blocking(move || connectome_ai::apply_batch_tag(&store, &db, &req))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn ai_chat_action(
    state: State<'_, AppState>,
    req: connectome_ai::ChatActionRequest,
) -> Result<connectome_ai::ChatActionResponse, String> {
    let (cfg_path, store, db) = {
        let rt = state.runtime.read().await;
        let store = rt
            .store
            .clone()
            .ok_or_else(|| "Archive directory is not configured".to_string())?;
        (
            desktop_ai_config_path(&rt.local_cache_dir),
            store,
            rt.db.clone(),
        )
    };
    let cfg = connectome_ai::AiConfig::load_or_default(&cfg_path).map_err(|e| e.to_string())?;
    connectome_ai::run_chat_action(&cfg, &store, &db, &req)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn fork_chat_cmd(
    state: State<'_, AppState>,
    chat_id: String,
    target_node_id: Option<String>,
    new_title: Option<String>,
) -> Result<String, String> {
    let (store, db) = {
        let rt = state.runtime.read().await;
        let store = rt
            .store
            .clone()
            .ok_or_else(|| "Archive directory is not configured".to_string())?;
        (store, rt.db.clone())
    };
    tokio::task::spawn_blocking(move || -> Result<String, String> {
        let src_path = store
            .resolve_safe(&format!("chats/{chat_id}.json"))
            .map_err(|e| e.to_string())?;
        let src_doc: ChatDocument = serde_json::from_slice(
            &fs::read(&src_path).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        let (forked, edge) = connectome_core::fork_chat(
            &src_doc,
            target_node_id.as_deref(),
            new_title,
        )
        .map_err(|e| e.to_string())?;
        let out_chat = store
            .resolve_safe(&format!("chats/{}.json", forked.id))
            .map_err(|e| e.to_string())?;
        write_atomic(
            &out_chat,
            &serde_json::to_vec_pretty(&forked).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;

        let ann = ChatAnnotation {
            schema_version: connectome_core::CURRENT_ANNOTATION_SCHEMA,
            chat_id: forked.id.clone(),
            custom_title: None,
            tags: Vec::new(),
            pinned: false,
            remote_pinned: false,
            pinned_node_ids: Vec::new(),
            notes_md: String::new(),
            manual_links: vec![edge],
            updated_at: chrono::Utc::now(),
        };
        let out_ann = store
            .resolve_safe(&format!("annotations/{}.json", forked.id))
            .map_err(|e| e.to_string())?;
        write_atomic(
            &out_ann,
            &serde_json::to_vec_pretty(&ann).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        sync_from_archive(&db, &store).map_err(|e| e.to_string())?;
        Ok(forked.id)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn ai_continue_chat(
    state: State<'_, AppState>,
    req: connectome_ai::ContinueChatRequest,
    on_event: tauri::ipc::Channel<AiStreamEvent>,
) -> Result<connectome_ai::ContinueChatResponse, String> {
    let (cfg_path, store, db) = {
        let rt = state.runtime.read().await;
        let store = rt
            .store
            .clone()
            .ok_or_else(|| "Archive directory is not configured".to_string())?;
        (
            desktop_ai_config_path(&rt.local_cache_dir),
            store,
            rt.db.clone(),
        )
    };
    let cfg = connectome_ai::AiConfig::load_or_default(&cfg_path)
        .map_err(|e| e.to_string())?
        .with_model(req.model.as_ref());
    connectome_ai::continue_connectome_chat(&cfg, &store, &db, &req, |delta| {
        let _ = on_event.send(AiStreamEvent::Delta(delta.to_string()));
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn ai_embedding_status(
    state: State<'_, AppState>,
) -> Result<connectome_index::EmbeddingStatus, String> {
    let (cfg_path, db) = {
        let rt = state.runtime.read().await;
        (desktop_ai_config_path(&rt.local_cache_dir), rt.db.clone())
    };
    let cfg = connectome_ai::AiConfig::load_or_default(&cfg_path).map_err(|e| e.to_string())?;
    let model_name = match cfg.roles.embeddings {
        connectome_ai::EmbeddingConfig::Http { model, .. } => model,
        connectome_ai::EmbeddingConfig::Off => "off".to_string(),
    };
    connectome_index::get_embedding_status(&db, &model_name).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn ai_rebuild_embeddings(
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<connectome_index::EmbeddingStatus, String> {
    let (cfg_path, db) = {
        let rt = state.runtime.read().await;
        (desktop_ai_config_path(&rt.local_cache_dir), rt.db.clone())
    };
    let cfg = connectome_ai::AiConfig::load_or_default(&cfg_path).map_err(|e| e.to_string())?;
    connectome_ai::rebuild_embeddings(&cfg, &db, |embedded_chats, total_chats| {
        let _ = app.emit(
            "ai-embedding-progress",
            serde_json::json!({ "embedded_chats": embedded_chats, "total_chats": total_chats }),
        );
    })
    .await
    .map_err(|e| e.to_string())
}

#[derive(Debug, Clone, Serialize)]
pub struct ChatGptAuthStatus {
    pub authenticated: bool,
    pub has_access_token: bool,
    pub email: Option<String>,
    pub label: Option<String>,
    pub source: Option<String>,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImportChatGptJsonResult {
    pub imported: usize,
    pub skipped: usize,
    #[serde(default)]
    pub media_imported: usize,
}

#[cfg(not(mobile))]
fn collect_chatgpt_cookies_from_window(win: &tauri::WebviewWindow) -> Option<String> {
    let url = "https://chatgpt.com/".parse::<tauri::Url>().ok()?;
    let cookies = win.cookies_for_url(url).ok()?;
    let parts: Vec<String> = cookies
        .into_iter()
        .map(|c| format!("{}={}", c.name(), c.value()))
        .collect();
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("; "))
    }
}

#[tauri::command]
pub async fn open_chatgpt_login(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
        let res = crate::android_login::open_login(
            &app,
            crate::android_login::LoginRequest {
                profile_name: "chatgpt".to_string(),
                title: "Вход в ChatGPT".to_string(),
                start_url: "https://chatgpt.com/".to_string(),
                cookie_urls: vec!["https://chatgpt.com/".to_string()],
                js_eval_host: None,
                js_eval_script: None,
                auto_finish_url: None,
                auto_finish_cookie: None,
            },
        )
        .await?;
        let jar = crate::android_login::merge_cookie_jar(&res.cookies, &["https://chatgpt.com/"]);
        if let Some(header) = crate::android_login::format_cookie_header(&jar) {
            let _ = save_chatgpt_session_file(&local_cache_dir, &header, None, None, "webview");
            let _ = app.emit("chatgpt-auth-updated", ());
        }
        return Ok(());
    }
    #[cfg(all(mobile, not(target_os = "android")))]
    {
        let _ = (app, state);
        return Err("Вход через всплывающее окно недоступен на этой платформе — используйте ручной ввод cookie/токена или синхронизацию".to_string());
    }
    #[cfg(not(mobile))]
    {
    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();

    if let Some(existing) = app.get_webview_window("chatgpt-login") {
        let _ = existing.set_focus();
        return Ok(());
    }

    let profile_dir = local_cache_dir.join("profiles/chatgpt");
    fs::create_dir_all(&profile_dir).map_err(|e| e.to_string())?;

    let url = "https://chatgpt.com/"
        .parse::<tauri::Url>()
        .map_err(|e| e.to_string())?;

    let app_for_close = app.clone();
    let cache_for_close = local_cache_dir.clone();

    let win = WebviewWindowBuilder::new(&app, "chatgpt-login", WebviewUrl::External(url))
        .title("Вход в ChatGPT")
        .data_directory(profile_dir)
        .inner_size(1024.0, 760.0)
        .build()
        .map_err(|e| e.to_string())?;

    let win_clone = win.clone();
    win.on_window_event(move |event| {
        if let tauri::WindowEvent::CloseRequested { .. } = event
            && let Some(header) = collect_chatgpt_cookies_from_window(&win_clone)
        {
            let _ = save_chatgpt_session_file(&cache_for_close, &header, None, None, "webview");
            let _ = app_for_close.emit("chatgpt-auth-updated", ());
        }
    });

    Ok(())
    }
}

#[tauri::command]
pub async fn check_chatgpt_auth(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ChatGptAuthStatus, String> {
    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();

    #[cfg(not(mobile))]
    if let Some(win) = app.get_webview_window("chatgpt-login")
        && let Some(header) = collect_chatgpt_cookies_from_window(&win)
    {
        let _ = save_chatgpt_session_file(&local_cache_dir, &header, None, None, "webview");
    }
    #[cfg(mobile)]
    let _ = &app;

    Ok(match load_chatgpt_session_file(&local_cache_dir) {
        Some(s) => ChatGptAuthStatus {
            authenticated: !s.cookie_header.is_empty() || s.access_token.is_some(),
            has_access_token: s.access_token.as_deref().is_some_and(|t| !t.is_empty()),
            email: s.email.clone(),
            label: Some(s.effective_label()),
            source: Some(s.source),
            updated_at: Some(s.updated_at),
        },
        None => ChatGptAuthStatus {
            authenticated: false,
            has_access_token: false,
            email: None,
            label: None,
            source: None,
            updated_at: None,
        },
    })
}

#[tauri::command]
pub async fn set_chatgpt_manual_auth(
    cookie_header: String,
    access_token: Option<String>,
    user_agent: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ChatGptAuthStatus, String> {
    let cookie = cookie_header.trim();
    let token = access_token
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if cookie.is_empty() && token.is_none() {
        return Err("Укажите Cookie или accessToken от ChatGPT".to_string());
    }

    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
    save_chatgpt_session_file(
        &local_cache_dir,
        cookie,
        token,
        user_agent.as_deref(),
        "manual",
    )?;

    if let Ok(client) = ChatGptSyncClient::new(cookie, token, user_agent.as_deref())
        && let Ok(info) = client.fetch_session_info().await
    {
        let _ = update_chatgpt_session_identity(
            &local_cache_dir,
            info.email.as_deref(),
            info.email.as_deref().or(info.name.as_deref()),
        );
    }

    check_chatgpt_auth(app, state).await
}

#[tauri::command]
pub async fn logout_chatgpt(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
    #[cfg(not(mobile))]
    if let Some(win) = app.get_webview_window("chatgpt-login") {
        let _ = win.close();
    }
    #[cfg(target_os = "android")]
    crate::android_login::clear_profile(&app, "chatgpt").await;
    #[cfg(all(mobile, not(target_os = "android")))]
    let _ = &app;
    remove_chatgpt_session_file(&local_cache_dir)
}

#[tauri::command]
pub async fn cancel_chatgpt_sync(state: State<'_, AppState>) -> Result<(), String> {
    state.sync_cancel.store(true, Ordering::Release);
    Ok(())
}

#[tauri::command]
pub async fn start_chatgpt_sync(
    full_resync: Option<bool>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let full = full_resync.unwrap_or(false);
    if state.sync_in_progress.swap(true, Ordering::AcqRel) {
        return Err("Синхронизация уже выполняется".to_string());
    }
    state.sync_cancel.store(false, Ordering::Release);

    let (local_cache_dir, store) = {
        let rt = state.runtime.read().await;
        if let Some(w) = &rt.watcher {
            w.set_paused(true);
        }
        let store = match rt.store.clone() {
            Some(s) => s,
            None => {
                if let Some(w) = &rt.watcher {
                    w.set_paused(false);
                }
                state.sync_in_progress.store(false, Ordering::Release);
                return Err("Папка архива не настроена".to_string());
            }
        };
        (rt.local_cache_dir.clone(), store)
    };

    #[cfg(not(mobile))]
    if let Some(win) = app.get_webview_window("chatgpt-login")
        && let Some(header) = collect_chatgpt_cookies_from_window(&win)
    {
        let _ = save_chatgpt_session_file(&local_cache_dir, &header, None, None, "webview");
    }

    let Some(session) = load_chatgpt_session_file(&local_cache_dir) else {
        if let Ok(rt) = state.runtime.try_read()
            && let Some(w) = &rt.watcher
        {
            w.set_paused(false);
        }
        state.sync_in_progress.store(false, Ordering::Release);
        return Err("Сессия ChatGPT не настроена".to_string());
    };

    let mut _sync_notify = crate::sync_notify::SyncNotifyGuard::start(
        &app,
        crate::sync_notify::SyncSlot::Chats,
        "Синхронизация ChatGPT",
        "Подготовка…",
    );

    let res = run_desktop_chatgpt_sync(
        &app,
        &state,
        &local_cache_dir,
        &store,
        &session.cookie_header,
        session.access_token.as_deref(),
        session.user_agent.as_deref(),
        full,
    )
    .await;

    if let Ok(rt) = state.runtime.try_read()
        && let Some(w) = &rt.watcher
    {
        w.set_paused(false);
    }
    state.sync_in_progress.store(false, Ordering::Release);

    if let Err(ref err_msg) = res {
        let err_prog = GeminiSyncProgress {
            phase: "error".to_string(),
            errors: 1,
            last_error: Some(err_msg.clone()),
            provider: Some("chatgpt".to_string()),
            ..Default::default()
        };
        _sync_notify.set_result("Синхронизация ChatGPT", err_msg.clone(), true);
        let _ = app.emit("gemini-sync-progress", &err_prog);
    } else if let Ok(Some(ref last_err)) = res {
        _sync_notify.set_result("Синхронизация ChatGPT", last_err.clone(), false);
    } else {
        _sync_notify.set_result("Синхронизация ChatGPT", "Готово", false);
    }

    res.map(|_| ())
}

/// Returns the last per-chat error, so that auto-sync can pause on auth/CAPTCHA failures.
#[allow(clippy::too_many_arguments)]
async fn run_desktop_chatgpt_sync(
    app: &AppHandle,
    state: &AppState,
    local_cache_dir: &Path,
    store: &ArchiveStore,
    cookie_header: &str,
    access_token: Option<&str>,
    user_agent: Option<&str>,
    full_resync: bool,
) -> Result<Option<String>, String> {
    let prog = GeminiSyncProgress {
        phase: "listing".to_string(),
        chat_title: Some("Загрузка списка чатов ChatGPT...".to_string()),
        provider: Some("chatgpt".to_string()),
        ..Default::default()
    };
    crate::sync_notify::report_chat_progress(app, &prog);
    let _ = app.emit("gemini-sync-progress", prog);

    let client = ChatGptSyncClient::new(cookie_header, access_token, user_agent)
        .map_err(|e| e.to_string())?;
    let token = client
        .resolve_access_token()
        .await
        .map_err(|e| e.to_string())?;
    let existing_markers = if full_resync {
        HashMap::new()
    } else {
        state
            .runtime
            .read()
            .await
            .db
            .get_chat_sync_markers()
            .unwrap_or_default()
    };
    let history_source = format!(
        "chatgpt:{}",
        load_chatgpt_session_file(local_cache_dir)
            .map(|s| s.effective_label())
            .unwrap_or_default()
    );
    let early_stop_allowed =
        !full_resync && is_sync_history_complete(local_cache_dir, store.root(), &history_source);
    let mut active_early_stop =
        early_stop_allowed.then(|| DeltaEarlyStop::new(DEFAULT_EARLY_STOP_THRESHOLD));
    let mut archived_early_stop =
        early_stop_allowed.then(|| DeltaEarlyStop::new(DEFAULT_EARLY_STOP_THRESHOLD));
    let chats = client
        .list_conversations_with_early_stop(&token, |is_archived, page_items| {
            let es = if is_archived {
                archived_early_stop.as_mut()
            } else {
                active_early_stop.as_mut()
            };
            let Some(es) = es else {
                return false;
            };
            for summary in page_items {
                let chat_id = format!("chatgpt_{}", summary.external_id);
                if let Some(marker) = existing_markers.get(&chat_id) {
                    let title_changed =
                        !summary.title.is_empty() && summary.title != marker.title;
                    let time_newer = chrono::DateTime::parse_from_rfc3339(&marker.updated_at)
                        .ok()
                        .is_none_or(|local_ts| summary.updated_at > local_ts.with_timezone(&Utc));
                    if es.observe(true, title_changed || time_newer) {
                        return true;
                    }
                } else {
                    es.observe(false, true);
                }
            }
            false
        })
        .await
        .map_err(|e| e.to_string())?;

    set_sync_history_complete(local_cache_dir, store.root(), &history_source, false);

    let total = chats.len();
    let mut synced = 0usize;
    let mut changed_ids = Vec::new();
    let mut skipped = 0usize;
    let mut errors = 0usize;
    let mut last_error: Option<String> = None;

    // Fast O(1) filter against SQLite sync markers (avoids reading unchanged chat JSONs from disk).
    let mut to_fetch = Vec::new();
    for summary in &chats {
        let chat_id = format!("chatgpt_{}", summary.external_id);
        if !full_resync
            && let Some(marker) = existing_markers.get(&chat_id)
            && chrono::DateTime::parse_from_rfc3339(&marker.updated_at)
                .ok()
                .is_some_and(|local_ts| local_ts.with_timezone(&Utc) >= summary.updated_at)
        {
            skipped += 1;
            continue;
        }
        to_fetch.push(summary.clone());
    }

    const CHATGPT_CONCURRENCY: usize = 2;
    const CHATGPT_MEDIA_CONCURRENCY: usize = 2;
    let mut abort_remaining = false;
    let mut fetch_iter = to_fetch.into_iter();
    let mut join_set = tokio::task::JoinSet::new();
    let mut processed = skipped;

    let spawn_chatgpt = |join_set: &mut tokio::task::JoinSet<_>,
                         summary: connectome_core::ChatGptChatSummary| {
        let client_c = client.clone();
        let token_c = token.clone();
        let store_c = store.clone();
        join_set.spawn(async move {
            let chat_id = format!("chatgpt_{}", summary.external_id);
            let existing = store_c.read_chat(&chat_id).ok().flatten();
            if !full_resync
                && let Some(ref ex) = existing
                && ex.updated_at == summary.updated_at
            {
                return Ok::<(String, String, bool), (String, connectome_core::CoreError)>((
                    chat_id,
                    summary.title,
                    false,
                ));
            }
            let mut parsed = client_c
                .fetch_conversation(&token_c, &summary.external_id, Some(&summary.title))
                .await
                .map_err(|e| (summary.title.clone(), e))?;

            let mut to_download = Vec::new();
            for asset_ref in &parsed.asset_refs {
                if let Some(cached) = connectome_core::find_cached_local_attachment(
                    &store_c,
                    existing.as_ref(),
                    &asset_ref.node_id,
                    &asset_ref.file_id,
                ) && let Some(node) = parsed.document.nodes.get_mut(&asset_ref.node_id)
                {
                    node.attachments.push(cached);
                    continue;
                }
                to_download.push(asset_ref.clone());
            }

            if !to_download.is_empty() {
                let mut dl_iter = to_download.into_iter();
                let mut dl_set = tokio::task::JoinSet::new();
                let spawn_dl = |set: &mut tokio::task::JoinSet<_>,
                                aref: connectome_core::ChatGptAssetRef| {
                    let c = client_c.clone();
                    let tok = token_c.clone();
                    let st = store_c.clone();
                    set.spawn(async move {
                        let (bytes, mime, fname) = match c.download_asset(&tok, &aref.file_id).await {
                            Ok(v) => v,
                            Err(e) if ChatGptSyncClient::is_rate_limit_error(&e) => return Err(e),
                            Err(_) => return Ok(None),
                        };
                        let fallback_name = aref
                            .filename
                            .as_deref()
                            .or(fname.as_deref())
                            .unwrap_or(&aref.file_id);
                        let mut att = AttachmentRef {
                            id: aref.file_id.clone(),
                            sha256: String::new(),
                            filename: fallback_name.to_string(),
                            mime_type: mime.clone(),
                            size_bytes: 0,
                            relative_path: fallback_name.to_string(),
                        };
                        if store_downloaded_attachment(&st, &mut att, &bytes, mime).is_err() {
                            return Ok(None);
                        }
                        Ok(Some((aref.node_id, att)))
                    });
                };
                for _ in 0..CHATGPT_MEDIA_CONCURRENCY {
                    let Some(aref) = dl_iter.next() else { break };
                    spawn_dl(&mut dl_set, aref);
                }
                while let Some(res) = dl_set.join_next().await {
                    match res {
                        Ok(Ok(Some((node_id, att)))) => {
                            if let Some(node) = parsed.document.nodes.get_mut(&node_id) {
                                node.attachments.push(att);
                            }
                        }
                        Ok(Err(e)) => {
                            dl_set.abort_all();
                            return Err((summary.title.clone(), e));
                        }
                        _ => {}
                    }
                    if let Some(aref) = dl_iter.next() {
                        spawn_dl(&mut dl_set, aref);
                    }
                }
            }

            if !parsed.asset_refs.is_empty() {
                let _ = parsed.document.refresh_content_hash();
            }

            if let Some(ref ex) = existing
                && chat_matches_local_with_cached_media(ex, &parsed.document, &store_c)
            {
                return Ok((chat_id, summary.title, false));
            }

            store_c
                .write_chat(&parsed.document)
                .map_err(|e| (summary.title.clone(), e))?;
            Ok((chat_id, summary.title, true))
        });
    };

    for _ in 0..CHATGPT_CONCURRENCY {
        if state.sync_cancel.load(Ordering::Acquire) {
            break;
        }
        let Some(summary) = fetch_iter.next() else {
            break;
        };
        spawn_chatgpt(&mut join_set, summary);
    }

    let mut tick = tokio::time::interval(Duration::from_secs(1));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        if join_set.is_empty() {
            break;
        }
        let res = tokio::select! {
            maybe_res = join_set.join_next() => match maybe_res {
                Some(r) => r,
                None => break,
            },
            _ = tick.tick() => {
                if state.sync_cancel.load(Ordering::Acquire) {
                    join_set.abort_all();
                    break;
                }
                if let Some(wait_secs) = client.cooldown_remaining_secs() {
                    let prog = GeminiSyncProgress {
                        phase: "syncing".to_string(),
                        current: processed.min(total),
                        total,
                        imported: synced,
                        skipped,
                        errors,
                        chat_title: Some(format!(
                            "Ожидание лимита ChatGPT (~{wait_secs} с, интервал {} мс)...",
                            client.current_request_interval_ms()
                        )),
                        last_error: last_error.clone(),
                        provider: Some("chatgpt".to_string()),
                        ..Default::default()
                    };
                    crate::sync_notify::report_chat_progress(app, &prog);
                    let _ = app.emit("gemini-sync-progress", prog);
                }
                continue;
            }
        };

        processed += 1;
        let mut last_title = None;
        match res {
            Ok(Ok((chat_id, title, wrote))) => {
                last_title = Some(title);
                if wrote {
                    synced += 1;
                    changed_ids.push(chat_id);
                } else {
                    skipped += 1;
                }
            }
            Ok(Err((title, err))) => {
                errors += 1;
                last_title = Some(title);
                if matches!(err, connectome_core::CoreError::Auth(_))
                    || ChatGptSyncClient::is_rate_limit_error(&err)
                {
                    abort_remaining = true;
                }
                last_error = Some(err.to_string());
            }
            Err(join_err) => {
                errors += 1;
                last_error = Some(join_err.to_string());
            }
        }

        let prog = GeminiSyncProgress {
            phase: "syncing".to_string(),
            current: processed.min(total),
            total,
            imported: synced,
            skipped,
            errors,
            chat_title: last_title,
            last_error: last_error.clone(),
            provider: Some("chatgpt".to_string()),
            ..Default::default()
        };
        crate::sync_notify::report_chat_progress(app, &prog);
        let _ = app.emit("gemini-sync-progress", prog);

        if abort_remaining || state.sync_cancel.load(Ordering::Acquire) {
            join_set.abort_all();
            break;
        }
        if let Some(summary) = fetch_iter.next() {
            spawn_chatgpt(&mut join_set, summary);
        }
    }

    if errors == 0 && !state.sync_cancel.load(Ordering::Acquire) {
        set_sync_history_complete(local_cache_dir, store.root(), &history_source, true);
    }

    if synced > 0 {
        let store_clone = store.clone();
        let db_path = local_cache_dir.join("cache.sqlite");
        let _ = tokio::task::spawn_blocking(move || {
            if let Ok(db) = IndexDb::open(db_path) {
                let _ = sync_from_archive(&db, &store_clone);
            }
        })
        .await;
        let db = state.runtime.read().await.db.clone();
        spawn_auto_process(app, &db, store, changed_ids);
    }

    let done_phase = if state.sync_cancel.load(Ordering::Acquire) {
        "cancelled"
    } else {
        "done"
    };
    let prog = GeminiSyncProgress {
        phase: done_phase.to_string(),
        current: total,
        total,
        imported: synced,
        skipped,
        errors,
        chat_title: None,
        last_error: last_error.clone(),
        provider: Some("chatgpt".to_string()),
        ..Default::default()
    };
    crate::sync_notify::report_chat_progress(app, &prog);
    let _ = app.emit("gemini-sync-progress", prog);

    Ok(last_error)
}

#[tauri::command]
pub async fn import_chatgpt_json(
    json_text: String,
    state: State<'_, AppState>,
) -> Result<ImportChatGptJsonResult, String> {
    let raw: serde_json::Value = serde_json::from_str(&json_text)
        .map_err(|e| format!("Некорректный JSON: {e}"))?;
    let parsed_list = parse_chatgpt_conversations_export(&raw).map_err(|e| e.to_string())?;

    let (local_cache_dir, store) = {
        let rt = state.runtime.read().await;
        if let Some(w) = &rt.watcher {
            w.set_paused(true);
        }
        let store = match rt.store.clone() {
            Some(s) => s,
            None => {
                if let Some(w) = &rt.watcher {
                    w.set_paused(false);
                }
                return Err("Папка архива не настроена".to_string());
            }
        };
        (rt.local_cache_dir.clone(), store)
    };

    let mut imported = 0usize;
    let mut skipped = 0usize;
    // A failed write must still index the saved chats and resume the watcher below.
    let mut write_error: Option<String> = None;
    for parsed in parsed_list {
        if let Ok(Some(ex)) = store.read_chat(&parsed.document.id)
            && chat_matches_local_with_cached_media(&ex, &parsed.document, &store)
        {
            skipped += 1;
            continue;
        }
        if let Err(e) = store.write_chat(&parsed.document) {
            write_error = Some(e.to_string());
            break;
        }
        imported += 1;
    }

    if imported > 0 {
        let store_clone = store.clone();
        let db_path = local_cache_dir.join("cache.sqlite");
        let _ = tokio::task::spawn_blocking(move || {
            if let Ok(db) = IndexDb::open(db_path) {
                let _ = sync_from_archive(&db, &store_clone);
            }
        })
        .await;
    }

    if let Some(w) = &state.runtime.read().await.watcher {
        w.set_paused(false);
    }
    if let Some(e) = write_error {
        return Err(e);
    }

    Ok(ImportChatGptJsonResult {
        imported,
        skipped,
        media_imported: 0,
    })
}

#[tauri::command]
pub async fn import_chatgpt_zip(
    file_path: String,
    state: State<'_, AppState>,
) -> Result<ImportChatGptJsonResult, String> {
    let path = std::path::PathBuf::from(file_path.trim());
    if !path.is_file() {
        return Err("Выбранный файл не найден".to_string());
    }

    let (local_cache_dir, store) = {
        let rt = state.runtime.read().await;
        if let Some(w) = &rt.watcher {
            w.set_paused(true);
        }
        let store = match rt.store.clone() {
            Some(s) => s,
            None => {
                if let Some(w) = &rt.watcher {
                    w.set_paused(false);
                }
                return Err("Папка архива не настроена".to_string());
            }
        };
        (rt.local_cache_dir.clone(), store)
    };

    let store_for_import = store.clone();
    let report_res = tokio::task::spawn_blocking(move || {
        connectome_core::import_chatgpt_zip_file(&path, &store_for_import)
    })
    .await;

    let report = match report_res {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => {
            if let Some(w) = &state.runtime.read().await.watcher {
                w.set_paused(false);
            }
            return Err(e.to_string());
        }
        Err(e) => {
            if let Some(w) = &state.runtime.read().await.watcher {
                w.set_paused(false);
            }
            return Err(format!("Ошибка потока импорта ZIP: {e}"));
        }
    };

    if report.imported > 0 {
        let store_clone = store.clone();
        let db_path = local_cache_dir.join("cache.sqlite");
        let _ = tokio::task::spawn_blocking(move || {
            if let Ok(db) = IndexDb::open(db_path) {
                let _ = sync_from_archive(&db, &store_clone);
            }
        })
        .await;
    }

    if let Some(w) = &state.runtime.read().await.watcher {
        w.set_paused(false);
    }

    Ok(ImportChatGptJsonResult {
        imported: report.imported,
        skipped: report.skipped,
        media_imported: report.media_imported,
    })
}

#[tauri::command]
pub async fn import_chatgpt_file(
    file_path: String,
    state: State<'_, AppState>,
) -> Result<ImportChatGptJsonResult, String> {
    let trimmed = file_path.trim();
    if trimmed.to_ascii_lowercase().ends_with(".zip") {
        return import_chatgpt_zip(trimmed.to_string(), state).await;
    }
    let json_text = tokio::fs::read_to_string(trimmed)
        .await
        .map_err(|e| format!("Не удалось прочитать файл: {e}"))?;
    import_chatgpt_json(json_text, state).await
}

#[tauri::command]
pub async fn import_deepseek_json(
    json_text: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ImportChatGptJsonResult, String> {
    let raw: serde_json::Value =
        serde_json::from_str(&json_text).map_err(|e| format!("Некорректный JSON: {e}"))?;
    let docs = connectome_core::parse_deepseek_export(&raw).map_err(|e| e.to_string())?;
    import_desktop_generic_docs(docs, app, state).await
}

#[tauri::command]
pub async fn import_perplexity_json(
    json_text: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ImportChatGptJsonResult, String> {
    let raw: serde_json::Value =
        serde_json::from_str(&json_text).map_err(|e| format!("Некорректный JSON: {e}"))?;
    let docs = connectome_core::parse_perplexity_export(&raw).map_err(|e| e.to_string())?;
    import_desktop_generic_docs(docs, app, state).await
}

#[tauri::command]
pub async fn import_grok_json(
    json_text: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ImportChatGptJsonResult, String> {
    let raw: serde_json::Value =
        serde_json::from_str(&json_text).map_err(|e| format!("Некорректный JSON: {e}"))?;
    let docs = connectome_core::parse_grok_export(&raw)
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|p| p.document)
        .collect();
    import_desktop_generic_docs(docs, app, state).await
}

#[tauri::command]
pub async fn import_grok_zip(
    file_path: String,
    state: State<'_, AppState>,
) -> Result<ImportChatGptJsonResult, String> {
    let path = std::path::PathBuf::from(file_path.trim());
    if !path.is_file() {
        return Err("Выбранный файл не найден".to_string());
    }

    let (local_cache_dir, store) = {
        let rt = state.runtime.read().await;
        if let Some(w) = &rt.watcher {
            w.set_paused(true);
        }
        let store = match rt.store.clone() {
            Some(s) => s,
            None => {
                if let Some(w) = &rt.watcher {
                    w.set_paused(false);
                }
                return Err("Папка архива не настроена".to_string());
            }
        };
        (rt.local_cache_dir.clone(), store)
    };

    let store_for_import = store.clone();
    let report_res = tokio::task::spawn_blocking(move || {
        connectome_core::import_grok_zip_file(&path, &store_for_import)
    })
    .await;

    let report = match report_res {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => {
            if let Some(w) = &state.runtime.read().await.watcher {
                w.set_paused(false);
            }
            return Err(e.to_string());
        }
        Err(e) => {
            if let Some(w) = &state.runtime.read().await.watcher {
                w.set_paused(false);
            }
            return Err(format!("Ошибка потока импорта ZIP: {e}"));
        }
    };

    if report.imported > 0 {
        let store_clone = store.clone();
        let db_path = local_cache_dir.join("cache.sqlite");
        let _ = tokio::task::spawn_blocking(move || {
            if let Ok(db) = IndexDb::open(db_path) {
                let _ = sync_from_archive(&db, &store_clone);
            }
        })
        .await;
    }

    if let Some(w) = &state.runtime.read().await.watcher {
        w.set_paused(false);
    }

    Ok(ImportChatGptJsonResult {
        imported: report.imported,
        skipped: report.skipped,
        media_imported: report.media_imported,
    })
}

#[tauri::command]
pub async fn import_grok_file(
    file_path: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ImportChatGptJsonResult, String> {
    let trimmed = file_path.trim();
    if trimmed.to_ascii_lowercase().ends_with(".zip") {
        return import_grok_zip(trimmed.to_string(), state).await;
    }
    let json_text = tokio::fs::read_to_string(trimmed)
        .await
        .map_err(|e| format!("Не удалось прочитать файл: {e}"))?;
    import_grok_json(json_text, app, state).await
}

async fn import_desktop_generic_docs(
    docs: Vec<ChatDocument>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ImportChatGptJsonResult, String> {
    let (db, store) = {
        let rt = state.runtime.read().await;
        if let Some(w) = &rt.watcher {
            w.set_paused(true);
        }
        let store = match rt.store.clone() {
            Some(s) => s,
            None => {
                if let Some(w) = &rt.watcher {
                    w.set_paused(false);
                }
                return Err("Папка архива не настроена".to_string());
            }
        };
        (rt.db.clone(), store)
    };

    let mut imported = 0usize;
    let mut skipped = 0usize;
    let mut updated_ids = Vec::new();
    // A failed write must still index the saved chats and resume the watcher below.
    let mut write_error: Option<String> = None;
    for doc in docs {
        if let Ok(Some(ex)) = store.read_chat(&doc.id)
            && ex.content_hash == doc.content_hash
        {
            skipped += 1;
            continue;
        }
        if let Err(e) = store.write_chat(&doc) {
            write_error = Some(e.to_string());
            break;
        }
        updated_ids.push(doc.id);
        imported += 1;
    }

    if imported > 0 {
        let db_c = db.clone();
        let store_c = store.clone();
        let _ = tokio::task::spawn_blocking(move || sync_from_archive(&db_c, &store_c)).await;
        let _ = app.emit(
            "archive-updated",
            IndexUpdateEvent {
                updated_chat_ids: updated_ids,
                removed_chat_ids: Vec::new(),
                updated_annotation_chat_ids: Vec::new(),
            },
        );
    }

    if let Some(w) = &state.runtime.read().await.watcher {
        w.set_paused(false);
    }
    if let Some(e) = write_error {
        return Err(e);
    }

    Ok(ImportChatGptJsonResult {
        imported,
        skipped,
        media_imported: 0,
    })
}

#[tauri::command]
pub async fn list_providers(state: State<'_, AppState>) -> Result<ProvidersSnapshot, String> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    Ok(build_providers_snapshot(&cache_dir))
}

#[tauri::command]
pub async fn check_providers_health(
    state: State<'_, AppState>,
) -> Result<Vec<AccountHealthStatus>, String> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    Ok(check_all_accounts_health(&cache_dir).await)
}

#[tauri::command]
pub async fn open_provider_login(
    provider: String,
    account_id: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    match provider.to_ascii_lowercase().as_str() {
        "gemini" => open_gemini_login(account_id.or_else(|| Some("new".to_string())), app, state).await,
        "chatgpt" => open_chatgpt_login(app, state).await,
        "deepseek" => crate::commands_ext::open_deepseek_login(app, state).await,
        "perplexity" => crate::commands_ext::open_perplexity_login(app, state).await,
        "grok" => crate::commands_ext::open_grok_login(app, state).await,
        other => Err(format!(
            "Вход для провайдера '{other}' пока не поддерживается"
        )),
    }
}

#[tauri::command]
pub async fn start_provider_sync(
    provider: String,
    full_resync: Option<bool>,
    mode: Option<String>,
    sources: Option<Vec<String>>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    match provider.to_ascii_lowercase().as_str() {
        "gemini" | "myactivity" => {
            start_gemini_sync(full_resync, mode, sources, app, state)
                .await
                .map(|_| ())
        }
        "chatgpt" => start_chatgpt_sync(full_resync, app, state).await,
        "antigravity" => start_antigravity_sync(full_resync, app, state).await.map(|_| ()),
        "deepseek" => crate::commands_ext::start_deepseek_sync(full_resync, app, state).await,
        "perplexity" => crate::commands_ext::start_perplexity_sync(full_resync, app, state).await,
        "grok" => crate::commands_ext::start_grok_sync(full_resync, app, state).await,
        other => Err(format!(
            "Провайдер '{other}' пока не поддерживается онлайн-синхронизацией"
        )),
    }
}

#[tauri::command]
pub async fn start_antigravity_sync(
    full_resync: Option<bool>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<GeminiSyncProgress, String> {
    let full = full_resync.unwrap_or(false);
    if state.sync_in_progress.swap(true, Ordering::AcqRel) {
        return Err("Синхронизация уже выполняется".to_string());
    }
    let _reset_guard = SyncFlagReset(state.sync_in_progress.clone());
    let mut _sync_notify = crate::sync_notify::SyncNotifyGuard::start(
        &app,
        crate::sync_notify::SyncSlot::Chats,
        "Синхронизация Gemini",
        "Подготовка…",
    );
    state.sync_cancel.store(false, Ordering::Release);

    let (db, store) = {
        let rt = state.runtime.read().await;
        if let Some(w) = &rt.watcher {
            w.set_paused(true);
        }
        let store = rt
            .store
            .clone()
            .ok_or_else(|| "Папка архива не выбрана".to_string())?;
        (rt.db.clone(), store)
    };
    struct WatcherUnpause<'a>(&'a AppState);
    impl Drop for WatcherUnpause<'_> {
        fn drop(&mut self) {
            if let Ok(rt) = self.0.runtime.try_read()
                && let Some(w) = &rt.watcher
            {
                w.set_paused(false);
            }
        }
    }
    let _unpause = WatcherUnpause(&state);

    let ag_dir = connectome_core::default_antigravity_dir()
        .ok_or_else(|| "Папка Antigravity (~/.gemini/antigravity) не найдена".to_string())?;
    let mut _sync_notify = crate::sync_notify::SyncNotifyGuard::start(
        &app,
        crate::sync_notify::SyncSlot::Chats,
        "Синхронизация Antigravity",
        "Сканирование…",
    );
    let prog = run_desktop_antigravity_sync(&app, &db, &store, ag_dir, full).await;
    let (res_title, res_text, res_err) = crate::sync_notify::format_chat_result(&prog);
    _sync_notify.set_result(res_title, res_text, res_err);
    let _ = app.emit("gemini-sync-progress", &prog);
    Ok(prog)
}

async fn run_desktop_antigravity_sync(
    app: &AppHandle,
    db: &IndexDb,
    store: &ArchiveStore,
    ag_dir: PathBuf,
    full_resync: bool,
) -> GeminiSyncProgress {
    let db_c = db.clone();
    let store_c = store.clone();
    let res = tokio::task::spawn_blocking(move || {
        let summaries = connectome_index::read_antigravity_summaries_readonly(&ag_dir)
            .unwrap_or_else(|err| {
                warn!("Antigravity summaries DB read skipped: {err}");
                HashMap::new()
            });
        let report =
            connectome_core::sync_antigravity_archive(&ag_dir, &store_c, &summaries, full_resync)?;
        if !report.updated_chat_ids.is_empty() {
            let _ = sync_from_archive(&db_c, &store_c);
            let _ = rebuild_graph_edges(&db_c, &store_c, &GraphConfig::default());
        }
        Ok::<_, connectome_core::CoreError>(report)
    })
    .await;

    match res {
        Ok(Ok(report)) => {
            if !report.updated_chat_ids.is_empty() {
                spawn_auto_process(app, db, store, report.updated_chat_ids.clone());
                let _ = app.emit(
                    "archive-updated",
                    IndexUpdateEvent {
                        updated_chat_ids: report.updated_chat_ids.clone(),
                        removed_chat_ids: Vec::new(),
                        updated_annotation_chat_ids: Vec::new(),
                    },
                );
            }
            GeminiSyncProgress {
                phase: "done".to_string(),
                current: report.total_found,
                total: report.total_found,
                imported: report.imported,
                updated: report.updated,
                skipped: report.skipped,
                errors: report.errors,
                provider: Some("antigravity".to_string()),
                last_error: report.last_error,
                ..Default::default()
            }
        }
        Ok(Err(e)) => GeminiSyncProgress {
            phase: "error".to_string(),
            errors: 1,
            provider: Some("antigravity".to_string()),
            last_error: Some(e.to_string()),
            ..Default::default()
        },
        Err(e) => GeminiSyncProgress {
            phase: "error".to_string(),
            errors: 1,
            provider: Some("antigravity".to_string()),
            last_error: Some(e.to_string()),
            ..Default::default()
        },
    }
}

#[tauri::command]
pub async fn cancel_provider_sync(state: State<'_, AppState>) -> Result<(), String> {
    state.sync_cancel.store(true, Ordering::Release);
    Ok(())
}

#[tauri::command]
pub async fn get_auto_sync_status(state: State<'_, AppState>) -> Result<AutoSyncStatus, String> {
    Ok(state.auto_sync_status.read().await.clone())
}

#[tauri::command]
pub async fn save_auto_sync_config_cmd(
    config: AutoSyncConfig,
    state: State<'_, AppState>,
) -> Result<AutoSyncStatus, String> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let saved = save_auto_sync_config(&cache_dir, &config)?;
    let mut status = state.auto_sync_status.write().await;
    status.enabled = saved.enabled;
    status.interval_minutes = saved.interval_minutes;
    status.sync_gemini = saved.sync_gemini;
    status.sync_chatgpt = saved.sync_chatgpt;
    status.sync_antigravity = saved.sync_antigravity;
    status.sync_deepseek = saved.sync_deepseek;
    status.sync_perplexity = saved.sync_perplexity;
    status.sync_grok = saved.sync_grok;
    if saved.enabled {
        status.paused_reason = None;
        status.consecutive_errors = 0;
        status.next_run_at = Some(
            (Utc::now() + chrono::Duration::minutes(saved.interval_minutes as i64)).to_rfc3339(),
        );
    } else {
        status.next_run_at = None;
    }
    let snapshot = status.clone();
    drop(status);
    state.auto_sync_notify.notify_waiters();
    Ok(snapshot)
}

#[tauri::command]
pub async fn trigger_auto_sync_now(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<AutoSyncStatus, String> {
    {
        let mut status = state.auto_sync_status.write().await;
        status.paused_reason = None;
        status.consecutive_errors = 0;
    }
    // Wake the scheduler: it sleeps indefinitely while auto-sync is paused.
    state.auto_sync_notify.notify_waiters();
    let app_bg = app.clone();
    tauri::async_runtime::spawn(async move {
        let _ = run_desktop_auto_sync_cycle(&app_bg, true).await;
    });
    Ok(state.auto_sync_status.read().await.clone())
}

pub fn spawn_auto_sync_scheduler(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            let state = app.state::<AppState>();
            // Created before reading the status so that a change made in between is not missed.
            let notified = state.auto_sync_notify.notified();
            let (enabled, interval_minutes, paused) = {
                let s = state.auto_sync_status.read().await;
                (
                    s.enabled,
                    s.interval_minutes.clamp(1, 1440),
                    s.paused_reason.is_some(),
                )
            };

            if !enabled || paused {
                if !enabled {
                    state.auto_sync_status.write().await.next_run_at = None;
                }
                notified.await;
                continue;
            }

            let wait = Duration::from_secs(interval_minutes * 60);
            state.auto_sync_status.write().await.next_run_at = Some(
                (Utc::now() + chrono::Duration::minutes(interval_minutes as i64)).to_rfc3339(),
            );

            tokio::select! {
                _ = tokio::time::sleep(wait) => {
                    let _ = run_desktop_auto_sync_cycle(&app, false).await;
                }
                _ = notified => {}
            }
        }
    });
}

/// `manual` runs ("check now") are allowed while scheduled auto-sync is disabled.
async fn run_desktop_auto_sync_cycle(app: &AppHandle, manual: bool) -> Result<(), String> {
    let state = app.state::<AppState>();
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let cfg = load_auto_sync_config(&cache_dir);
    if !manual && !cfg.enabled {
        return Ok(());
    }
    if state
        .sync_in_progress
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        return Ok(());
    }
    let _reset_guard = SyncFlagReset(state.sync_in_progress.clone());
    let mut _sync_notify = crate::sync_notify::SyncNotifyGuard::start(
        &app,
        crate::sync_notify::SyncSlot::Chats,
        "Синхронизация Gemini",
        "Подготовка…",
    );
    state.sync_cancel.store(false, Ordering::Release);

    let (db, store) = {
        let rt = state.runtime.read().await;
        if let Some(w) = &rt.watcher {
            w.set_paused(true);
        }
        let Some(store) = rt.store.clone() else {
            if let Some(w) = &rt.watcher {
                w.set_paused(false);
            }
            return Ok(());
        };
        (rt.db.clone(), store)
    };

    struct WatcherUnpause<'a>(&'a AppHandle);
    impl Drop for WatcherUnpause<'_> {
        fn drop(&mut self) {
            let state = self.0.state::<AppState>();
            if let Ok(rt) = state.runtime.try_read()
                && let Some(w) = &rt.watcher
            {
                w.set_paused(false);
            }
        }
    }
    let _unpause = WatcherUnpause(app);
    let mut _sync_notify = crate::sync_notify::SyncNotifyGuard::start(
        app,
        crate::sync_notify::SyncSlot::Chats,
        "Синхронизация чатов",
        "Авто-синхронизация…",
    );

    {
        let mut s = state.auto_sync_status.write().await;
        s.running = true;
        s.last_run_at = Some(Utc::now().to_rfc3339());
    }

    let mut summary_parts = Vec::new();
    let mut pause_err: Option<String> = None;
    let mut any_err: Option<String> = None;

    if cfg.sync_gemini {
        let mut accounts = collect_sync_accounts(&cache_dir);
        if !accounts.is_empty() {
            let mut counters = DesktopSyncCounters::default();
            let mut known_ids: HashSet<String> = db
                .get_chat_sync_markers()
                .unwrap_or_default()
                .into_keys()
                .collect();
            let accounts_total = accounts.len();
            for (idx, account) in accounts.iter_mut().enumerate() {
                if state.sync_cancel.load(Ordering::Relaxed) {
                    break;
                }
                if let Err(err) = sync_single_desktop_gemini_account(
                    app,
                    &state,
                    &cache_dir,
                    &db,
                    &store,
                    account,
                    idx + 1,
                    accounts_total,
                    SyncMode::Smart,
                    &mut known_ids,
                    &mut counters,
                )
                .await
                {
                    if is_auto_pause_error(&err) {
                        pause_err = Some(format!("{}: {err}", account.label));
                        break;
                    }
                    any_err = Some(err);
                }
            }
            if !counters.updated_ids.is_empty() || !counters.updated_ann_ids.is_empty() {
                let db_sync = db.clone();
                let store_sync = store.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = sync_from_archive(&db_sync, &store_sync);
                    let _ = rebuild_graph_edges(&db_sync, &store_sync, &GraphConfig::default());
                })
                .await;
                spawn_auto_process(app, &db, &store, counters.updated_ids.clone());
                let _ = app.emit(
                    "archive-updated",
                    IndexUpdateEvent {
                        updated_chat_ids: counters.updated_ids,
                        removed_chat_ids: Vec::new(),
                        updated_annotation_chat_ids: counters.updated_ann_ids,
                    },
                );
            }
            if let Some(ref last) = counters.last_error
                && is_auto_pause_error(last)
            {
                pause_err = Some(last.clone());
            }
            summary_parts.push(format!("Gemini: +{} / ↻{}", counters.imported, counters.updated));
        }
    }

    if cfg.sync_chatgpt
        && pause_err.is_none()
        && !state.sync_cancel.load(Ordering::Relaxed)
    {
        for session in connectome_core::collect_provider_sync_accounts(&cache_dir, "chatgpt") {
            if pause_err.is_some() || state.sync_cancel.load(Ordering::Relaxed) {
                break;
            }
            match run_desktop_chatgpt_sync(
                app,
                &state,
                &cache_dir,
                &store,
                &session.cookie_header,
                session.token.as_deref(),
                session.user_agent.as_deref(),
                false,
            )
            .await
            {
                Ok(last_error) => {
                    pause_err = last_error.filter(|e| is_auto_pause_error(e));
                    summary_parts.push(format!("ChatGPT ({}): ok", session.label));
                }
                Err(e) => {
                    if is_auto_pause_error(&e) {
                        pause_err = Some(e.clone());
                    }
                    any_err = Some(e);
                }
            }
        }
    }

    if cfg.sync_antigravity
        && pause_err.is_none()
        && !state.sync_cancel.load(Ordering::Relaxed)
        && let Some(ag_dir) = connectome_core::default_antigravity_dir()
    {
        let prog = run_desktop_antigravity_sync(app, &db, &store, ag_dir, false).await;
        summary_parts.push(format!("Antigravity: +{} / ↻{}", prog.imported, prog.updated));
        if let Some(err) = prog.last_error {
            any_err = Some(err);
        }
    }

    if cfg.sync_deepseek
        && pause_err.is_none()
        && !state.sync_cancel.load(Ordering::Relaxed)
    {
        for ds in connectome_core::collect_provider_sync_accounts(&cache_dir, "deepseek") {
            if pause_err.is_some() || state.sync_cancel.load(Ordering::Relaxed) {
                break;
            }
            match crate::commands_ext::run_desktop_deepseek_sync(
                app,
                &state,
                &cache_dir,
                &db,
                &store,
                &ds.cookie_header,
                ds.token.as_deref(),
                ds.user_agent.as_deref(),
                false,
            )
            .await
            {
                Ok(last_error) => {
                    pause_err = last_error.filter(|e| is_auto_pause_error(e));
                    summary_parts.push(format!("DeepSeek ({}): ok", ds.label));
                }
                Err(e) => {
                    if is_auto_pause_error(&e) {
                        pause_err = Some(e.clone());
                    }
                    any_err = Some(e);
                }
            }
        }
    }

    if cfg.sync_perplexity
        && pause_err.is_none()
        && !state.sync_cancel.load(Ordering::Relaxed)
    {
        for px in connectome_core::collect_provider_sync_accounts(&cache_dir, "perplexity") {
            if pause_err.is_some() || state.sync_cancel.load(Ordering::Relaxed) {
                break;
            }
            match crate::commands_ext::run_desktop_perplexity_sync(
                app,
                &state,
                &cache_dir,
                &db,
                &store,
                &px.cookie_header,
                px.user_agent.as_deref(),
                false,
            )
            .await
            {
                Ok(last_error) => {
                    pause_err = last_error.filter(|e| is_auto_pause_error(e));
                    summary_parts.push(format!("Perplexity ({}): ok", px.label));
                }
                Err(e) => {
                    if is_auto_pause_error(&e) {
                        pause_err = Some(e.clone());
                    }
                    any_err = Some(e);
                }
            }
        }
    }

    if cfg.sync_grok
        && pause_err.is_none()
        && !state.sync_cancel.load(Ordering::Relaxed)
    {
        for gk in connectome_core::collect_provider_sync_accounts(&cache_dir, "grok") {
            if pause_err.is_some() || state.sync_cancel.load(Ordering::Relaxed) {
                break;
            }
            match crate::commands_ext::run_desktop_grok_sync(
                app,
                &state,
                &cache_dir,
                &db,
                &store,
                &gk.cookie_header,
                gk.user_agent.as_deref(),
                false,
            )
            .await
            {
                Ok(last_error) => {
                    pause_err = last_error.filter(|e| is_auto_pause_error(e));
                    summary_parts.push(format!("Grok ({}): ok", gk.label));
                }
                Err(e) => {
                    if is_auto_pause_error(&e) {
                        pause_err = Some(e.clone());
                    }
                    any_err = Some(e);
                }
            }
        }
    }

    let mut s = state.auto_sync_status.write().await;
    s.running = false;
    if let Some(err) = pause_err {
        _sync_notify.set_result("Синхронизация чатов", format!("Авто-пауза: {err}"), true);
        s.paused_reason = Some(err.clone());
        s.last_result = Some(format!("Авто-пауза: {err}"));
        s.consecutive_errors = s.consecutive_errors.saturating_add(1);
        s.next_run_at = None;
        // After a manual run the scheduler may be waiting for its next tick; make it re-check.
        state.auto_sync_notify.notify_waiters();
    } else if let Some(err) = any_err {
        _sync_notify.set_result("Синхронизация чатов", format!("Ошибка: {err}"), true);
        s.last_result = Some(format!("Ошибка: {err}"));
        s.consecutive_errors = s.consecutive_errors.saturating_add(1);
    } else {
        s.consecutive_errors = 0;
        let result_text = if summary_parts.is_empty() {
            "Нет подключённых источников для авто-синка".to_string()
        } else {
            summary_parts.join(" · ")
        };
        if manual || !summary_parts.is_empty() {
            _sync_notify.set_result("Синхронизация чатов", result_text.clone(), false);
        }
        s.last_result = Some(result_text);
    }

    Ok(())
}

#[derive(Debug, Serialize)]
pub struct ReharvestWidgetsResult {
    pub harvested: usize,
}

#[tauri::command]
pub async fn reharvest_chat_widgets(
    state: State<'_, AppState>,
    chat_id: String,
) -> Result<ReharvestWidgetsResult, String> {
    let (store, db) = {
        let rt = state.runtime.read().await;
        let s = rt
            .store
            .clone()
            .ok_or_else(|| "Archive directory not configured".to_string())?;
        (s, rt.db.clone())
    };

    let mut doc = store
        .read_chat(&chat_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "Chat not found".to_string())?;
    let harvester = VendorHarvester::with_defaults().map_err(|e| e.to_string())?;
    let harvested = harvester.harvest_chat_widgets(&store, &mut doc).await;

    if harvested > 0 {
        let _ = doc.refresh_content_hash();
        store.write_chat(&doc).map_err(|e| e.to_string())?;
        let store_c = store.clone();
        let _ = tokio::task::spawn_blocking(move || sync_from_archive(&db, &store_c)).await;
    }

    Ok(ReharvestWidgetsResult { harvested })
}

#[tauri::command]
pub async fn refetch_chat_video(
    app: AppHandle,
    state: State<'_, AppState>,
    chat_id: String,
    node_id: String,
    attachment_id: Option<String>,
) -> Result<ChatDocument, String> {
    let (store, db, local_cache_dir) = {
        let rt = state.runtime.read().await;
        (
            rt.store
                .clone()
                .ok_or_else(|| "Archive directory is not configured".to_string())?,
            rt.db.clone(),
            rt.local_cache_dir.clone(),
        )
    };
    let updated = connectome_core::refetch_gemini_video_for_chat(
        &store,
        &local_cache_dir,
        &chat_id,
        &node_id,
        attachment_id.as_deref(),
    )
    .await
    .map_err(|e| e.to_string())?;
    let store_c = store.clone();
    let _ = tokio::task::spawn_blocking(move || sync_from_archive(&db, &store_c)).await;
    let _ = app.emit(
        "archive-updated",
        IndexUpdateEvent {
            updated_chat_ids: vec![chat_id],
            removed_chat_ids: Vec::new(),
            updated_annotation_chat_ids: Vec::new(),
        },
    );
    Ok(updated)
}

#[tauri::command]
pub async fn get_map_route(
    from: String,
    to: String,
) -> Result<Option<connectome_widgets::MapRouteGeometry>, String> {
    let from_pt = connectome_widgets::parse_lat_lng_pair(&from)
        .ok_or_else(|| "Invalid 'from' coordinate".to_string())?;
    let to_pt = connectome_widgets::parse_lat_lng_pair(&to)
        .ok_or_else(|| "Invalid 'to' coordinate".to_string())?;
    Ok(connectome_widgets::fetch_osrm_route(from_pt, to_pt)
        .await
        .unwrap_or(None))
}

#[tauri::command]
pub async fn get_map_tile_data_url(
    state: State<'_, AppState>,
    z: u32,
    x: u32,
    y: u32,
) -> Result<String, String> {
    let cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let bytes = connectome_widgets::fetch_and_cache_osm_tile(&cache_dir, z, x, y).await?;
    Ok(format!("data:image/png;base64,{}", encode_base64(&bytes)))
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let mut chunks = input.chunks_exact(3);
    for chunk in &mut chunks {
        let n = ((chunk[0] as u32) << 16) | ((chunk[1] as u32) << 8) | (chunk[2] as u32);
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(TABLE[((n >> 6) & 63) as usize] as char);
        out.push(TABLE[(n & 63) as usize] as char);
    }
    let rem = chunks.remainder();
    match rem.len() {
        1 => {
            let n = (rem[0] as u32) << 16;
            out.push(TABLE[((n >> 18) & 63) as usize] as char);
            out.push(TABLE[((n >> 12) & 63) as usize] as char);
            out.push('=');
            out.push('=');
        }
        2 => {
            let n = ((rem[0] as u32) << 16) | ((rem[1] as u32) << 8);
            out.push(TABLE[((n >> 18) & 63) as usize] as char);
            out.push(TABLE[((n >> 12) & 63) as usize] as char);
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
            out.push('=');
        }
        _ => {}
    }
    out
}
