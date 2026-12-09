use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Duration;

use connectome_core::{
    ArchiveStore, CHROME_USER_AGENT, ChatAnnotation, ChatDocument, GeminiIndexMap,
    GeminiSyncClient, MarkdownExportOptions, MyActivityClient, WidgetKind, WidgetRef,
    export_chat_to_file, myactivity_entry_to_chat_document, parse_gemini_fixture_json,
    write_atomic,
};
use connectome_index::{
    ChatSummaryItem, GraphConfig, GraphData, IndexUpdateEvent, SearchHit, SearchQuery, SyncReport,
    TagCount, get_graph as query_graph, rebuild_graph_edges, search_archive as query_search,
    sync_from_archive,
};
use connectome_widgets::VendorHarvester;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};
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
    let rt = state.runtime.read().await;
    let store = rt
        .store
        .as_ref()
        .ok_or_else(|| "Папка архива не выбрана".to_string())?;

    let chat_path = store
        .resolve_safe(&format!("chats/{chat_id}.json"))
        .map_err(|e| e.to_string())?;
    let chat_bytes = fs::read(&chat_path).map_err(|e| e.to_string())?;
    let chat: ChatDocument = serde_json::from_slice(&chat_bytes).map_err(|e| e.to_string())?;

    let ann_path = store
        .resolve_safe(&format!("annotations/{chat_id}.json"))
        .map_err(|e| e.to_string())?;
    let annotation = if ann_path.exists() {
        let ann_bytes = fs::read(&ann_path).map_err(|e| e.to_string())?;
        Some(serde_json::from_slice::<ChatAnnotation>(&ann_bytes).map_err(|e| e.to_string())?)
    } else {
        None
    };

    let mut widget_urls = HashMap::new();
    if let Some(server) = &rt.widget_server {
        for node in chat.nodes.values() {
            for w in &node.widgets {
                widget_urls.insert(w.sha256.clone(), server.widget_url(&w.sha256));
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeminiSessionFile {
    pub cookie_header: String,
    pub source: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct GeminiAuthStatus {
    pub authenticated: bool,
    pub source: Option<String>,
    pub has_webview_cookies: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct GeminiSyncProgress {
    pub phase: String,
    pub current: usize,
    pub total: usize,
    pub chat_title: Option<String>,
    pub imported: usize,
    pub skipped: usize,
    pub errors: usize,
    pub last_error: Option<String>,
}

#[tauri::command]
pub async fn open_gemini_login(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("gemini-login") {
        let _ = win.show();
        let _ = win.set_focus();
        return Ok(());
    }

    let profile_dir = state
        .runtime
        .read()
        .await
        .local_cache_dir
        .join("profiles/gemini");
    fs::create_dir_all(&profile_dir).map_err(|e| e.to_string())?;

    let url = "https://gemini.google.com/app"
        .parse::<tauri::Url>()
        .map_err(|e| e.to_string())?;

    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let app_for_close = app.clone();

    let win = WebviewWindowBuilder::new(&app, "gemini-login", WebviewUrl::External(url))
        .title("Вход в Google Gemini")
        .data_directory(profile_dir)
        .user_agent(CHROME_USER_AGENT)
        .inner_size(1024.0, 760.0)
        .build()
        .map_err(|e| e.to_string())?;

    let win_clone = win.clone();
    win.on_window_event(move |event| {
        if let tauri::WindowEvent::CloseRequested { .. } = event {
            let mut jar: BTreeMap<String, String> = BTreeMap::new();
            for domain_url in ["https://gemini.google.com", "https://google.com"] {
                if let Ok(parsed) = domain_url.parse::<tauri::Url>()
                    && let Ok(cookies) = win_clone.cookies_for_url(parsed)
                {
                    for c in cookies {
                        jar.insert(c.name().to_string(), c.value().to_string());
                    }
                }
            }
            if jar.contains_key("__Secure-1PSID") {
                let header = jar
                    .into_iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join("; ");
                let _ = save_gemini_session_file(&local_cache_dir, &header, "webview");
                let _ = app_for_close.emit("gemini-auth-updated", true);
            }
        }
    });

    Ok(())
}

fn extract_cookies_from_webview(app: &AppHandle) -> Option<String> {
    let win = app.get_webview_window("gemini-login")?;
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

fn load_gemini_session_file(local_cache_dir: &std::path::Path) -> Option<GeminiSessionFile> {
    let path = local_cache_dir.join("gemini_session.json");
    let bytes = fs::read(&path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn save_gemini_session_file(
    local_cache_dir: &std::path::Path,
    cookie_header: &str,
    source: &str,
) -> Result<(), String> {
    let path = local_cache_dir.join("gemini_session.json");
    let data = GeminiSessionFile {
        cookie_header: cookie_header.to_string(),
        source: source.to_string(),
        updated_at: Utc::now().to_rfc3339(),
    };
    let bytes = serde_json::to_vec_pretty(&data).map_err(|e| e.to_string())?;
    write_atomic(&path, &bytes).map_err(|e| e.to_string())
}

fn load_myactivity_session_file(local_cache_dir: &std::path::Path) -> Option<GeminiSessionFile> {
    let path = local_cache_dir.join("myactivity_session.json");
    let bytes = fs::read(&path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn save_myactivity_session_file(
    local_cache_dir: &std::path::Path,
    cookie_header: &str,
    source: &str,
) -> Result<(), String> {
    let path = local_cache_dir.join("myactivity_session.json");
    let data = GeminiSessionFile {
        cookie_header: cookie_header.to_string(),
        source: source.to_string(),
        updated_at: Utc::now().to_rfc3339(),
    };
    let bytes = serde_json::to_vec_pretty(&data).map_err(|e| e.to_string())?;
    write_atomic(&path, &bytes).map_err(|e| e.to_string())
}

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

async fn ensure_myactivity_cookies(
    app: &AppHandle,
    local_cache_dir: &std::path::Path,
) -> Result<String, String> {
    if let Some(saved) = load_myactivity_session_file(local_cache_dir)
        && saved.cookie_header.contains("OSID=")
    {
        return Ok(saved.cookie_header);
    }

    if let Some(win) = app.get_webview_window("gemini-login")
        && let Some(header) = collect_myactivity_cookies_from_window(&win)
    {
        let _ = save_myactivity_session_file(local_cache_dir, &header, "webview");
        return Ok(header);
    }

    let profile_dir = local_cache_dir.join("profiles/gemini");
    fs::create_dir_all(&profile_dir).map_err(|e| e.to_string())?;
    let url = "https://myactivity.google.com/product/gemini?hl=ru"
        .parse::<tauri::Url>()
        .map_err(|e| e.to_string())?;

    let win = if let Some(existing) = app.get_webview_window("myactivity-auth") {
        existing
    } else {
        WebviewWindowBuilder::new(app, "myactivity-auth", WebviewUrl::External(url))
            .title("Вход в Google MyActivity (для истории Gemini)")
            .data_directory(profile_dir)
            .user_agent(CHROME_USER_AGENT)
            .inner_size(1024.0, 760.0)
            .visible(false)
            .build()
            .map_err(|e| e.to_string())?
    };

    let mut shown = false;
    for step in 0..300 {
        if app.get_webview_window("myactivity-auth").is_none() {
            return Err("Окно входа в MyActivity закрыто".to_string());
        }
        if let Some(header) = collect_myactivity_cookies_from_window(&win) {
            let _ = save_myactivity_session_file(local_cache_dir, &header, "webview");
            let _ = win.close();
            return Ok(header);
        }
        if !shown && step >= 10 {
            let _ = win.show();
            let _ = win.set_focus();
            shown = true;
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
    }

    let _ = win.close();
    Err("Таймаут ожидания авторизации на myactivity.google.com".to_string())
}

#[tauri::command]
pub async fn check_gemini_auth(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<GeminiAuthStatus, String> {
    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();

    if let Some(webview_cookies) = extract_cookies_from_webview(&app) {
        let _ = save_gemini_session_file(&local_cache_dir, &webview_cookies, "webview");
        return Ok(GeminiAuthStatus {
            authenticated: true,
            source: Some("webview".to_string()),
            has_webview_cookies: true,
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
    state: State<'_, AppState>,
) -> Result<GeminiAuthStatus, String> {
    let trimmed = cookie_header.trim();
    if trimmed.is_empty() || !trimmed.contains("__Secure-1PSID") {
        return Err("В строке Cookie отсутствует обязательный __Secure-1PSID".to_string());
    }
    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
    save_gemini_session_file(&local_cache_dir, trimmed, "manual")?;
    Ok(GeminiAuthStatus {
        authenticated: true,
        source: Some("manual".to_string()),
        has_webview_cookies: false,
    })
}

#[tauri::command]
pub async fn logout_gemini(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("gemini-login") {
        let _ = win.clear_all_browsing_data();
        let _ = win.close();
    }
    if let Some(win) = app.get_webview_window("myactivity-auth") {
        let _ = win.clear_all_browsing_data();
        let _ = win.close();
    }
    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
    for name in ["gemini_session.json", "myactivity_session.json"] {
        let session_path = local_cache_dir.join(name);
        if session_path.exists() {
            let _ = fs::remove_file(session_path);
        }
    }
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
    let db = state.runtime.read().await.db.clone();
    let cid = chat_id.clone();
    tokio::task::spawn_blocking(move || db.set_chat_pinned(&cid, pinned).map_err(|e| e.to_string()))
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

struct SyncFlagReset(std::sync::Arc<std::sync::atomic::AtomicBool>);
impl Drop for SyncFlagReset {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[tauri::command]
pub async fn start_gemini_sync(
    full_resync: bool,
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

    let cookie_header = if let Some(wv) = extract_cookies_from_webview(&app) {
        let _ = save_gemini_session_file(&local_cache_dir, &wv, "webview");
        wv
    } else if let Some(saved) = load_gemini_session_file(&local_cache_dir) {
        saved.cookie_header
    } else {
        return Err("Не выполнена авторизация в Gemini".to_string());
    };

    let client = GeminiSyncClient::new(&cookie_header).map_err(|e| e.to_string())?;
    let emit_progress = |p: &GeminiSyncProgress| {
        let _ = app.emit("gemini-sync-progress", p);
    };

    emit_progress(&GeminiSyncProgress {
        phase: "auth".to_string(),
        current: 0,
        total: 0,
        chat_title: None,
        imported: 0,
        skipped: 0,
        errors: 0,
        last_error: None,
    });

    let tokens = client.fetch_session_tokens().await.map_err(|e| e.to_string())?;

    emit_progress(&GeminiSyncProgress {
        phase: "listing".to_string(),
        current: 0,
        total: 0,
        chat_title: None,
        imported: 0,
        skipped: 0,
        errors: 0,
        last_error: None,
    });

    let summaries = client
        .list_chats_with_progress(&tokens, |found| {
            emit_progress(&GeminiSyncProgress {
                phase: "listing".to_string(),
                current: found,
                total: 0,
                chat_title: None,
                imported: 0,
                skipped: 0,
                errors: 0,
                last_error: None,
            });
        })
        .await
        .map_err(|e| e.to_string())?;
    let total = summaries.len();
    let index_map = GeminiIndexMap::default();
    let existing_markers = if full_resync {
        HashMap::new()
    } else {
        db.get_chat_sync_markers().unwrap_or_default()
    };
    let mut imported = 0usize;
    let mut skipped = 0usize;
    let mut errors = 0usize;
    let mut consecutive_errors = 0usize;
    let mut last_error: Option<String> = None;
    let mut updated_ids = Vec::new();

    for (idx, summary) in summaries.iter().enumerate() {
        if state.sync_cancel.load(Ordering::Relaxed) {
            let cancelled = GeminiSyncProgress {
                phase: "cancelled".to_string(),
                current: idx,
                total,
                chat_title: Some(summary.title.clone()),
                imported,
                skipped,
                errors,
                last_error: last_error.clone(),
            };
            emit_progress(&cancelled);
            return Ok(cancelled);
        }

        let chat_id = format!("gemini_{}", summary.external_id);
        if !full_resync
            && let Some((existing_updated_str, existing_pinned)) = existing_markers.get(&chat_id)
            && let Some(remote_updated) = summary.updated_at
            && let Ok(existing_updated) = chrono::DateTime::parse_from_rfc3339(existing_updated_str)
            && existing_updated.with_timezone(&Utc) >= remote_updated
        {
            if summary.is_pinned && !*existing_pinned {
                let _ = db.set_chat_pinned(&chat_id, true);
                updated_ids.push(chat_id.clone());
            }
            skipped += 1;
            if skipped.is_multiple_of(25) || idx + 1 == total {
                emit_progress(&GeminiSyncProgress {
                    phase: "syncing".to_string(),
                    current: idx + 1,
                    total,
                    chat_title: Some(summary.title.clone()),
                    imported,
                    skipped,
                    errors,
                    last_error: last_error.clone(),
                });
            }
            continue;
        }

        match client
            .fetch_chat(&tokens, &summary.external_id, Some(&summary.title), &index_map)
            .await
        {
            Ok(mut doc) => {
                // Download any remote HTTP(S) attachments into assets/media/
                for node in doc.nodes.values_mut() {
                    for att in &mut node.attachments {
                        if att.relative_path.starts_with("http://")
                            || att.relative_path.starts_with("https://")
                        {
                            let remote_url = att.relative_path.clone();
                            if let Ok((bytes, mime)) = client.download_attachment(&remote_url).await
                            {
                                let sha = hex::encode(Sha256::digest(&bytes));
                                let ext = mime.split('/').nth(1).unwrap_or("bin");
                                let rel = format!("assets/media/{sha}.{ext}");
                                if let Ok(dest) = store.resolve_safe(&rel) {
                                    if !dest.exists() {
                                        let _ = write_atomic(&dest, &bytes);
                                    }
                                    att.sha256 = sha;
                                    att.mime_type = mime;
                                    att.size_bytes = bytes.len() as u64;
                                    att.relative_path = rel;
                                }
                            }
                        }
                    }
                }

                if summary.is_pinned {
                    let mut meta = doc.metadata.as_object().cloned().unwrap_or_default();
                    meta.insert("gemini_pinned".to_string(), serde_json::Value::Bool(true));
                    doc.metadata = serde_json::Value::Object(meta);
                }

                if let Err(err) = doc.refresh_content_hash() {
                    warn!(chat_id, "Failed to hash chat: {err}");
                }
                if let Err(err) = store.write_chat(&doc) {
                    warn!(chat_id, "Failed to write chat: {err}");
                    errors += 1;
                    last_error = Some(err.to_string());
                } else {
                    imported += 1;
                    consecutive_errors = 0;
                    updated_ids.push(chat_id);
                }
            }
            Err(err) => {
                warn!(external_id = %summary.external_id, "Failed to fetch chat: {err}");
                errors += 1;
                consecutive_errors += 1;
                last_error = Some(err.to_string());
                if matches!(err, connectome_core::CoreError::Auth(_)) {
                    break;
                }
            }
        }

        emit_progress(&GeminiSyncProgress {
            phase: "syncing".to_string(),
            current: idx + 1,
            total,
            chat_title: Some(summary.title.clone()),
            imported,
            skipped,
            errors,
            last_error: last_error.clone(),
        });

        let delay_ms = if consecutive_errors > 0 { 2000 } else { 650 };
        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
    }

    tokio::task::spawn_blocking(move || -> Result<(), String> {
        sync_from_archive(&db, &store).map_err(|e| e.to_string())?;
        rebuild_graph_edges(&db, &store, &GraphConfig::default()).map_err(|e| e.to_string())?;
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())??;

    if !updated_ids.is_empty() {
        let _ = app.emit(
            "archive-updated",
            IndexUpdateEvent {
                updated_chat_ids: updated_ids,
                removed_chat_ids: Vec::new(),
                updated_annotation_chat_ids: Vec::new(),
            },
        );
    }

    let done = GeminiSyncProgress {
        phase: "done".to_string(),
        current: total,
        total,
        chat_title: None,
        imported,
        skipped,
        errors,
        last_error,
    };
    emit_progress(&done);
    Ok(done)
}

#[tauri::command]
pub async fn start_myactivity_sync(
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

    let emit_progress = |p: &GeminiSyncProgress| {
        let _ = app.emit("gemini-sync-progress", p);
    };

    emit_progress(&GeminiSyncProgress {
        phase: "myactivity".to_string(),
        current: 0,
        total: 0,
        chat_title: Some("Авторизация на myactivity.google.com...".to_string()),
        imported: 0,
        skipped: 0,
        errors: 0,
        last_error: None,
    });

    let cookie_header = ensure_myactivity_cookies(&app, &local_cache_dir).await?;

    emit_progress(&GeminiSyncProgress {
        phase: "myactivity".to_string(),
        current: 0,
        total: 0,
        chat_title: Some("Загрузка с myactivity.google.com/product/gemini...".to_string()),
        imported: 0,
        skipped: 0,
        errors: 0,
        last_error: None,
    });

    let mut client = MyActivityClient::new(&cookie_header).map_err(|e| e.to_string())?;
    let gemini_cookie_opt = extract_cookies_from_webview(&app)
        .or_else(|| load_gemini_session_file(&local_cache_dir).map(|s| s.cookie_header));
    let gemini_ctx = match gemini_cookie_opt
        .as_deref()
        .and_then(|c| GeminiSyncClient::new(c).ok())
    {
        Some(g_client) => match g_client.fetch_session_tokens().await {
            Ok(g_tokens) => Some((g_client, g_tokens)),
            Err(err) => {
                warn!("Gemini session tokens unavailable for hybrid MyActivity sync: {err}");
                None
            }
        },
        None => None,
    };

    let mut cursor: Option<String> = None;
    let mut seen_cursors = std::collections::HashSet::new();
    let mut attempted_gemini_ids = std::collections::HashSet::new();
    let mut failed_gemini_ids = std::collections::HashSet::new();
    let existing_markers = db.get_chat_sync_markers().unwrap_or_default();

    let mut imported = 0usize;
    let mut skipped = 0usize;
    let mut errors = 0usize;
    let mut updated_ids = Vec::new();
    let mut total_seen = 0usize;

    for _page in 0..200 {
        if state.sync_cancel.load(Ordering::Relaxed) {
            break;
        }
        let (entries, next_cursor) = match client.fetch_page(cursor.as_deref()).await {
            Ok(res) => res,
            Err(connectome_core::CoreError::Auth(msg)) => {
                let _ = fs::remove_file(local_cache_dir.join("myactivity_session.json"));
                return Err(msg);
            }
            Err(e) => return Err(e.to_string()),
        };
        if entries.is_empty() {
            break;
        }

        total_seen += entries.len();

        for entry in entries {
            if state.sync_cancel.load(Ordering::Relaxed) {
                break;
            }

            if let Some(ref cid) = entry.gemini_chat_id {
                let full_doc_id = format!("gemini_{cid}");
                if existing_markers.contains_key(&full_doc_id) {
                    skipped += 1;
                    continue;
                }
                if !attempted_gemini_ids.insert(cid.clone()) {
                    if !failed_gemini_ids.contains(cid) {
                        skipped += 1;
                        continue;
                    }
                } else if let Some((ref g_client, ref g_tokens)) = gemini_ctx {
                    match g_client
                        .fetch_chat(
                            g_tokens,
                            cid,
                            Some(&entry.title),
                            &GeminiIndexMap::default(),
                        )
                        .await
                    {
                        Ok(mut full_doc) => {
                            for node in full_doc.nodes.values_mut() {
                                for att in &mut node.attachments {
                                    if att.relative_path.starts_with("http://")
                                        || att.relative_path.starts_with("https://")
                                    {
                                        let url = att.relative_path.clone();
                                        if let Ok((bytes, mime)) =
                                            g_client.download_attachment(&url).await
                                        {
                                            let sha = hex::encode(Sha256::digest(&bytes));
                                            let ext = mime
                                                .split('/')
                                                .nth(1)
                                                .and_then(|s| s.split('+').next())
                                                .unwrap_or("bin");
                                            let rel = format!("assets/media/{sha}.{ext}");
                                            if let Ok(dest) = store.resolve_safe(&rel) {
                                                if !dest.exists() {
                                                    let _ = write_atomic(&dest, &bytes);
                                                }
                                                att.sha256 = sha;
                                                att.mime_type = mime;
                                                att.size_bytes = bytes.len() as u64;
                                                att.relative_path = rel;
                                            }
                                        }
                                    }
                                }
                            }
                            let _ = full_doc.refresh_content_hash();
                            if let Err(err) = store.write_chat(&full_doc) {
                                errors += 1;
                                warn!(chat_id = %full_doc.id, "Failed writing Gemini chat from MyActivity: {err}");
                            } else {
                                imported += 1;
                                updated_ids.push(full_doc.id);
                            }
                            tokio::time::sleep(Duration::from_millis(450)).await;
                            continue;
                        }
                        Err(err) => {
                            warn!(
                                chat_id = %cid,
                                "Gemini hNvQHb unavailable, falling back to MyActivity card: {err}"
                            );
                            failed_gemini_ids.insert(cid.clone());
                        }
                    }
                }
            }

            let mut doc = match myactivity_entry_to_chat_document(&entry) {
                Ok(d) => d,
                Err(err) => {
                    errors += 1;
                    warn!("Failed converting MyActivity entry: {err}");
                    continue;
                }
            };
            if existing_markers.contains_key(&doc.id) {
                skipped += 1;
                continue;
            }

            for node in doc.nodes.values_mut() {
                for att in &mut node.attachments {
                    if att.relative_path.starts_with("http://")
                        || att.relative_path.starts_with("https://")
                    {
                        let url = att.relative_path.clone();
                        if let Ok((bytes, mime)) = client.download_media(&url).await {
                            let sha = hex::encode(Sha256::digest(&bytes));
                            let ext = mime
                                .split('/')
                                .nth(1)
                                .and_then(|s| s.split('+').next())
                                .unwrap_or("bin");
                            let rel = format!("assets/media/{sha}.{ext}");
                            if let Ok(dest) = store.resolve_safe(&rel) {
                                if !dest.exists() {
                                    let _ = write_atomic(&dest, &bytes);
                                }
                                att.sha256 = sha;
                                att.mime_type = mime;
                                att.size_bytes = bytes.len() as u64;
                                att.relative_path = rel;
                            }
                        }
                    }
                }
            }
            let _ = doc.refresh_content_hash();

            if let Err(err) = store.write_chat(&doc) {
                errors += 1;
                warn!(chat_id = %doc.id, "Failed writing MyActivity chat: {err}");
            } else {
                imported += 1;
                updated_ids.push(doc.id);
            }
        }

        emit_progress(&GeminiSyncProgress {
            phase: "myactivity".to_string(),
            current: imported + skipped,
            total: total_seen,
            chat_title: Some("Импорт из myactivity.google.com".to_string()),
            imported,
            skipped,
            errors,
            last_error: None,
        });

        match next_cursor {
            Some(c) if seen_cursors.insert(c.clone()) => cursor = Some(c),
            _ => break,
        }
        tokio::time::sleep(Duration::from_millis(600)).await;
    }

    if !updated_ids.is_empty() {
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

        let _ = app.emit(
            "archive-updated",
            IndexUpdateEvent {
                updated_chat_ids: updated_ids,
                removed_chat_ids: Vec::new(),
                updated_annotation_chat_ids: Vec::new(),
            },
        );
    }

    let done = GeminiSyncProgress {
        phase: "done".to_string(),
        current: total_seen,
        total: total_seen,
        chat_title: None,
        imported,
        skipped,
        errors,
        last_error: None,
    };
    emit_progress(&done);
    Ok(done)
}
