use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Duration;

use connectome_core::{
    ArchiveStore, ChatAnnotation, ChatDocument, GeminiIndexMap,
    GeminiSyncClient, MarkdownExportOptions, MyActivityClient, WidgetKind, WidgetRef,
    export_chat_to_file, myactivity_entry_to_chat_document, parse_gemini_fixture_json,
    write_atomic,
};
use connectome_index::{
    ArchiveStats, ChatSummaryItem, GraphConfig, GraphData, IndexUpdateEvent, SearchHit, SearchQuery,
    StatsQuery, SyncReport, TagCount, get_archive_stats, get_graph as query_graph,
    list_media_items, rebuild_graph_edges, search_archive as query_search, sync_from_archive,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeminiSessionFile {
    pub cookie_header: String,
    pub source: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoogleAccountRecord {
    pub id: String,
    pub label: String,
    pub source: String,
    pub cookie_header: String,
    #[serde(default)]
    pub myactivity_cookie_header: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GoogleAccountsStore {
    pub active_account_id: Option<String>,
    pub accounts: Vec<GoogleAccountRecord>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GoogleAccountSummary {
    pub id: String,
    pub label: String,
    pub source: String,
    pub has_myactivity: bool,
    pub is_active: bool,
    pub updated_at: String,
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

#[tauri::command]
pub async fn open_gemini_login(
    account_id: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let store = load_google_accounts(&local_cache_dir);

    let (target_id, target_label) = match account_id.as_deref() {
        Some("new") => {
            let mut next_num = store.accounts.len() + 1;
            let mut candidate = format!("acc_{next_num}");
            while store.accounts.iter().any(|a| a.id == candidate) {
                next_num += 1;
                candidate = format!("acc_{next_num}");
            }
            (candidate, format!("Аккаунт {next_num}"))
        }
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

    if let Some(win) = app.get_webview_window("gemini-login") {
        let _ = win.close();
    }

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
                let _ = upsert_google_account_cookies(
                    &local_cache_dir,
                    &target_id,
                    Some(&target_label),
                    &header,
                    "webview",
                    true,
                );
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

fn account_profile_dir(local_cache_dir: &std::path::Path, account_id: &str) -> PathBuf {
    if account_id == "acc_1" && local_cache_dir.join("profiles/gemini").exists() {
        return local_cache_dir.join("profiles/gemini");
    }
    local_cache_dir.join(format!("profiles/google_{account_id}"))
}

fn load_google_accounts(local_cache_dir: &std::path::Path) -> GoogleAccountsStore {
    let path = local_cache_dir.join("google_accounts.json");
    if let Ok(bytes) = fs::read(&path)
        && let Ok(store) = serde_json::from_slice::<GoogleAccountsStore>(&bytes)
    {
        return store;
    }

    // Migrate legacy single-session files if present
    let mut store = GoogleAccountsStore::default();
    if let Some(legacy) = load_gemini_session_file(local_cache_dir) {
        let myact = load_myactivity_session_file(local_cache_dir).map(|m| m.cookie_header);
        store.accounts.push(GoogleAccountRecord {
            id: "acc_1".to_string(),
            label: "Аккаунт 1".to_string(),
            source: legacy.source,
            cookie_header: legacy.cookie_header,
            myactivity_cookie_header: myact,
            updated_at: legacy.updated_at,
        });
        store.active_account_id = Some("acc_1".to_string());
        let _ = save_google_accounts(local_cache_dir, &store);
    }
    store
}

fn save_google_accounts(
    local_cache_dir: &std::path::Path,
    store: &GoogleAccountsStore,
) -> Result<(), String> {
    let path = local_cache_dir.join("google_accounts.json");
    let bytes = serde_json::to_vec_pretty(store).map_err(|e| e.to_string())?;
    write_atomic(&path, &bytes).map_err(|e| e.to_string())?;

    if let Some(active) = store
        .active_account_id
        .as_ref()
        .and_then(|id| store.accounts.iter().find(|a| &a.id == id))
    {
        let _ = save_gemini_session_file(local_cache_dir, &active.cookie_header, &active.source);
        if let Some(ref myact) = active.myactivity_cookie_header {
            let _ = save_myactivity_session_file(local_cache_dir, myact, &active.source);
        } else {
            let _ = fs::remove_file(local_cache_dir.join("myactivity_session.json"));
        }
    } else {
        let _ = fs::remove_file(local_cache_dir.join("gemini_session.json"));
        let _ = fs::remove_file(local_cache_dir.join("myactivity_session.json"));
    }
    Ok(())
}

fn summarize_google_accounts(store: &GoogleAccountsStore) -> Vec<GoogleAccountSummary> {
    store
        .accounts
        .iter()
        .map(|a| GoogleAccountSummary {
            id: a.id.clone(),
            label: a.label.clone(),
            source: a.source.clone(),
            has_myactivity: a
                .myactivity_cookie_header
                .as_deref()
                .is_some_and(|s| s.contains("OSID=")),
            is_active: store.active_account_id.as_deref() == Some(a.id.as_str()),
            updated_at: a.updated_at.clone(),
        })
        .collect()
}

fn upsert_google_account_cookies(
    local_cache_dir: &std::path::Path,
    account_id: &str,
    label_opt: Option<&str>,
    cookie_header: &str,
    source: &str,
    set_active: bool,
) -> Result<(), String> {
    let mut store = load_google_accounts(local_cache_dir);
    let now = Utc::now().to_rfc3339();
    if let Some(acc) = store.accounts.iter_mut().find(|a| a.id == account_id) {
        acc.cookie_header = cookie_header.to_string();
        acc.source = source.to_string();
        acc.updated_at = now;
        if let Some(lbl) = label_opt
            && !lbl.trim().is_empty()
        {
            acc.label = lbl.trim().to_string();
        }
    } else {
        let idx = store.accounts.len() + 1;
        store.accounts.push(GoogleAccountRecord {
            id: account_id.to_string(),
            label: label_opt
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .unwrap_or_else(|| format!("Аккаунт {idx}")),
            source: source.to_string(),
            cookie_header: cookie_header.to_string(),
            myactivity_cookie_header: None,
            updated_at: now,
        });
    }
    if set_active || store.active_account_id.is_none() {
        store.active_account_id = Some(account_id.to_string());
    }
    save_google_accounts(local_cache_dir, &store)
}

fn set_active_account_myactivity_cookies(
    local_cache_dir: &std::path::Path,
    myactivity_header: &str,
) -> Result<(), String> {
    let mut store = load_google_accounts(local_cache_dir);
    if let Some(active_id) = store.active_account_id.clone()
        && let Some(acc) = store.accounts.iter_mut().find(|a| a.id == active_id)
    {
        acc.myactivity_cookie_header = Some(myactivity_header.to_string());
        acc.updated_at = Utc::now().to_rfc3339();
        return save_google_accounts(local_cache_dir, &store);
    }
    save_myactivity_session_file(local_cache_dir, myactivity_header, "webview")
}

async fn ensure_myactivity_cookies(
    app: &AppHandle,
    local_cache_dir: &std::path::Path,
) -> Result<String, String> {
    let store = load_google_accounts(local_cache_dir);
    let active_id = store
        .active_account_id
        .clone()
        .unwrap_or_else(|| "acc_1".to_string());

    if let Some(active) = store.accounts.iter().find(|a| a.id == active_id)
        && let Some(ref saved_myact) = active.myactivity_cookie_header
        && saved_myact.contains("OSID=")
    {
        return Ok(saved_myact.clone());
    }
    if let Some(saved) = load_myactivity_session_file(local_cache_dir)
        && saved.cookie_header.contains("OSID=")
    {
        return Ok(saved.cookie_header);
    }

    if let Some(win) = app.get_webview_window("gemini-login")
        && let Some(header) = collect_myactivity_cookies_from_window(&win)
    {
        let _ = set_active_account_myactivity_cookies(local_cache_dir, &header);
        return Ok(header);
    }

    let profile_dir = account_profile_dir(local_cache_dir, &active_id);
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
            let _ = set_active_account_myactivity_cookies(local_cache_dir, &header);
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
    label: Option<String>,
    new_account: Option<bool>,
    state: State<'_, AppState>,
) -> Result<GeminiAuthStatus, String> {
    let trimmed = cookie_header.trim();
    if trimmed.is_empty() || !trimmed.contains("__Secure-1PSID") {
        return Err("В строке Cookie отсутствует обязательный __Secure-1PSID".to_string());
    }
    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let store = load_google_accounts(&local_cache_dir);
    let target_id = if new_account.unwrap_or(false) || store.active_account_id.is_none() {
        let mut next_num = store.accounts.len() + 1;
        let mut candidate = format!("acc_{next_num}");
        while store.accounts.iter().any(|a| a.id == candidate) {
            next_num += 1;
            candidate = format!("acc_{next_num}");
        }
        candidate
    } else {
        store
            .active_account_id
            .clone()
            .unwrap_or_else(|| "acc_1".to_string())
    };
    upsert_google_account_cookies(
        &local_cache_dir,
        &target_id,
        label.as_deref(),
        trimmed,
        "manual",
        true,
    )?;
    Ok(GeminiAuthStatus {
        authenticated: true,
        source: Some("manual".to_string()),
        has_webview_cookies: false,
    })
}

#[tauri::command]
pub async fn list_google_accounts(
    state: State<'_, AppState>,
) -> Result<Vec<GoogleAccountSummary>, String> {
    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let store = load_google_accounts(&local_cache_dir);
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
    Ok(summarize_google_accounts(&store))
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
    let mut store = load_google_accounts(&local_cache_dir);
    if let Some(active_id) = store.active_account_id.take() {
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

    let client = std::sync::Arc::new(
        GeminiSyncClient::new(&cookie_header).map_err(|e| e.to_string())?,
    );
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
        media_downloaded: 0,
        last_error: None,
        ..Default::default()
    });

    let tokens = std::sync::Arc::new(client.fetch_session_tokens().await.map_err(|e| e.to_string())?);

    emit_progress(&GeminiSyncProgress {
        phase: "listing".to_string(),
        current: 0,
        total: 0,
        chat_title: None,
        imported: 0,
        skipped: 0,
        errors: 0,
        media_downloaded: 0,
        last_error: None,
        ..Default::default()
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
                media_downloaded: 0,
                last_error: None,
        ..Default::default()
            });
        })
        .await
        .map_err(|e| e.to_string())?;
    let total = summaries.len();
    let index_map = std::sync::Arc::new(GeminiIndexMap::default());
    let existing_markers = if full_resync {
        HashMap::new()
    } else {
        db.get_chat_sync_markers().unwrap_or_default()
    };
    let mut imported = 0usize;
    let mut skipped = 0usize;
    let mut errors = 0usize;
    let mut media_downloaded = 0usize;
    let mut last_error: Option<String> = None;
    let mut updated_ids = Vec::new();
    let mut known_chat_ids: std::collections::HashSet<String> =
        existing_markers.keys().cloned().collect();

    let mut to_fetch = Vec::new();
    for (idx, summary) in summaries.iter().enumerate() {
        let chat_id = format!("gemini_{}", summary.external_id);
        let existing_ann = store.read_annotation(&chat_id).ok().flatten();
        if existing_ann.is_some() || summary.is_pinned {
            let mut ann = existing_ann.unwrap_or_else(|| connectome_core::ChatAnnotation {
                schema_version: connectome_core::CURRENT_ANNOTATION_SCHEMA,
                chat_id: chat_id.clone(),
                custom_title: None,
                tags: Vec::new(),
                pinned: false,
                remote_pinned: false,
                pinned_node_ids: Vec::new(),
                notes_md: String::new(),
                manual_links: Vec::new(),
                updated_at: Utc::now(),
            });
            if ann.remote_pinned != summary.is_pinned {
                ann.remote_pinned = summary.is_pinned;
                ann.updated_at = Utc::now();
                if store.write_annotation(&ann).is_ok() {
                    let _ = db.set_chat_pinned(&chat_id, ann.is_pinned());
                    updated_ids.push(chat_id.clone());
                }
            }
        }
        if !full_resync
            && let Some(marker) = existing_markers.get(&chat_id)
            && !(!summary.title.is_empty() && summary.title != marker.title)
            && let Some(remote_updated) = summary.updated_at
            && let Ok(existing_updated) = chrono::DateTime::parse_from_rfc3339(&marker.updated_at)
            && existing_updated.with_timezone(&Utc) >= remote_updated
        {
            skipped += 1;
            continue;
        }
        to_fetch.push((idx, summary.clone()));
    }

    if skipped > 0 {
        emit_progress(&GeminiSyncProgress {
            phase: "syncing".to_string(),
            current: skipped,
            total,
            chat_title: Some("Пропуск актуальных чатов...".to_string()),
            imported,
            skipped,
            errors,
            media_downloaded,
            last_error: None,
        ..Default::default()
        });
    }

    const CONCURRENCY: usize = 12;
    const MEDIA_CONCURRENCY: usize = 6;
    let mut auth_aborted = false;
    let mut fetch_iter = to_fetch.into_iter();
    let mut join_set = tokio::task::JoinSet::new();

    let spawn_chat = |join_set: &mut tokio::task::JoinSet<_>, summary: connectome_core::GeminiChatSummary| {
        let client_c = client.clone();
        let tokens_c = tokens.clone();
        let index_map_c = index_map.clone();
        let store_c = store.clone();
        join_set.spawn(async move {
            let chat_id = format!("gemini_{}", summary.external_id);
            let mut doc = client_c
                .fetch_chat(
                    &tokens_c,
                    &summary.external_id,
                    Some(&summary.title),
                    &index_map_c,
                )
                .await
                .map_err(|e| (summary.title.clone(), e))?;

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

            if summary.is_pinned {
                let mut meta = doc.metadata.as_object().cloned().unwrap_or_default();
                meta.insert("gemini_pinned".to_string(), serde_json::Value::Bool(true));
                doc.metadata = serde_json::Value::Object(meta);
            }

            if let Err(err) = doc.refresh_content_hash() {
                warn!(chat_id, "Failed to hash chat: {err}");
            }
            store_c
                .write_chat(&doc)
                .map_err(|e| (summary.title.clone(), e))?;
            Ok::<(String, String, usize), (String, connectome_core::CoreError)>((
                chat_id,
                summary.title,
                chat_media_count,
            ))
        });
    };

    for _ in 0..CONCURRENCY {
        if state.sync_cancel.load(Ordering::Relaxed) {
            break;
        }
        let Some((_, summary)) = fetch_iter.next() else {
            break;
        };
        spawn_chat(&mut join_set, summary);
    }

    let mut completed_since_emit = 0usize;
    while let Some(res) = join_set.join_next().await {
        let mut last_title: Option<String> = None;
        match res {
            Ok(Ok((chat_id, title, chat_media))) => {
                imported += 1;
                media_downloaded += chat_media;
                known_chat_ids.insert(chat_id.clone());
                updated_ids.push(chat_id);
                last_title = Some(title);
            }
            Ok(Err((title, err))) => {
                errors += 1;
                last_title = Some(title);
                last_error = Some(err.to_string());
                if matches!(err, connectome_core::CoreError::Auth(_)) {
                    auth_aborted = true;
                }
            }
            Err(join_err) => {
                errors += 1;
                last_error = Some(join_err.to_string());
            }
        }

        if state.sync_cancel.load(Ordering::Relaxed) {
            join_set.abort_all();
            let cancelled = GeminiSyncProgress {
                phase: "cancelled".to_string(),
                current: skipped + imported + errors,
                total,
                chat_title: None,
                imported,
                skipped,
                errors,
                media_downloaded,
                last_error: last_error.clone(),
                ..Default::default()
            };
            emit_progress(&cancelled);
            return Ok(cancelled);
        }

        if !auth_aborted {
            if let Some((_, summary)) = fetch_iter.next() {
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
                current: (skipped + imported + errors).min(total),
                total,
                chat_title: last_title,
                imported,
                skipped,
                errors,
                media_downloaded,
                last_error: last_error.clone(),
                ..Default::default()
            });
        }

        if auth_aborted {
            break;
        }
    }

    // Phase 2 (integrated): deep history via MyActivity (for >900 chats and media)
    if !state.sync_cancel.load(Ordering::Relaxed) && !auth_aborted {
        emit_progress(&GeminiSyncProgress {
            phase: "myactivity".to_string(),
            current: imported + skipped,
            total,
            chat_title: Some("Проверка глубокой истории (MyActivity)...".to_string()),
            imported,
            skipped,
            errors,
            media_downloaded,
            last_error: last_error.clone(),
        ..Default::default()
        });

        match ensure_myactivity_cookies(&app, &local_cache_dir).await {
            Ok(myact_cookie) => {
                if let Ok(mut myact_client) = MyActivityClient::new(&myact_cookie) {
                    let mut cursor: Option<String> = None;
                    let mut seen_cursors = std::collections::HashSet::new();
                    let mut attempted_gemini_ids = std::collections::HashSet::new();
                    let mut failed_gemini_ids = std::collections::HashSet::new();

                    for _page in 0..200 {
                        if state.sync_cancel.load(Ordering::Relaxed) {
                            break;
                        }
                        let (entries, next_cursor) =
                            match myact_client.fetch_page(cursor.as_deref()).await {
                                Ok(res) => res,
                                Err(connectome_core::CoreError::Auth(msg)) => {
                                    warn!("MyActivity auth expired during unified sync: {msg}");
                                    let _ = fs::remove_file(
                                        local_cache_dir.join("myactivity_session.json"),
                                    );
                                    break;
                                }
                                Err(err) => {
                                    warn!("MyActivity page error during unified sync: {err}");
                                    break;
                                }
                            };
                        if entries.is_empty() {
                            break;
                        }

                        // Parallelize missing Gemini full-chat fetches in batches of 5
                        let mut missing_gemini: Vec<(String, String)> = Vec::new();
                        let mut fallback_entries = Vec::new();

                        for entry in entries {
                            if let Some(ref cid) = entry.gemini_chat_id {
                                let full_doc_id = format!("gemini_{cid}");
                                if !full_resync && known_chat_ids.contains(&full_doc_id) {
                                    skipped += 1;
                                    continue;
                                }
                                if attempted_gemini_ids.insert(cid.clone()) {
                                    missing_gemini.push((cid.clone(), entry.title.clone()));
                                } else if !failed_gemini_ids.contains(cid) {
                                    skipped += 1;
                                    continue;
                                }
                                fallback_entries.push(entry);
                            } else {
                                fallback_entries.push(entry);
                            }
                        }

                        if !missing_gemini.is_empty() {
                            let mut iter = missing_gemini.into_iter();
                            let mut join_set = tokio::task::JoinSet::new();

                            let spawn_missing = |join_set: &mut tokio::task::JoinSet<_>, cid: String, title: String| {
                                let client_c = client.clone();
                                let tokens_c = tokens.clone();
                                let index_map_c = index_map.clone();
                                let store_c = store.clone();
                                join_set.spawn(async move {
                                    let mut full_doc = client_c
                                        .fetch_chat(
                                            &tokens_c,
                                            &cid,
                                            Some(&title),
                                            &index_map_c,
                                        )
                                        .await
                                        .map_err(|e| (cid.clone(), e.to_string()))?;

                                    let chat_media_count = connectome_core::sync::download_doc_attachments(
                                        &store_c,
                                        &mut full_doc,
                                        MEDIA_CONCURRENCY,
                                        |url| {
                                            let c = client_c.clone();
                                            async move { c.download_attachment(&url).await }
                                        },
                                    )
                                    .await;

                                    let _ = full_doc.refresh_content_hash();
                                    store_c
                                        .write_chat(&full_doc)
                                        .map_err(|e| (cid.clone(), e.to_string()))?;
                                    Ok::<(String, String, usize), (String, String)>((
                                        cid,
                                        full_doc.id,
                                        chat_media_count,
                                    ))
                                });
                            };

                            for _ in 0..CONCURRENCY {
                                if state.sync_cancel.load(Ordering::Relaxed) {
                                    break;
                                }
                                let Some((cid, title)) = iter.next() else {
                                    break;
                                };
                                spawn_missing(&mut join_set, cid, title);
                            }

                            while let Some(res) = join_set.join_next().await {
                                match res {
                                    Ok(Ok((_cid, full_id, chat_media))) => {
                                        imported += 1;
                                        media_downloaded += chat_media;
                                        known_chat_ids.insert(full_id.clone());
                                        updated_ids.push(full_id);
                                    }
                                    Ok(Err((cid, _err))) => {
                                        failed_gemini_ids.insert(cid);
                                    }
                                    Err(_) => {}
                                }
                                if !state.sync_cancel.load(Ordering::Relaxed) {
                                    if let Some((cid, title)) = iter.next() {
                                        spawn_missing(&mut join_set, cid, title);
                                    }
                                } else {
                                    join_set.abort_all();
                                    break;
                                }
                            }
                        }

                        // Fallback to MyActivity card only for entries whose gemini_chat_id was absent or failed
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
                                errors += 1;
                                continue;
                            };
                            if !full_resync && known_chat_ids.contains(&doc.id) {
                                skipped += 1;
                                continue;
                            }
                            for node in doc.nodes.values_mut() {
                                for att in &mut node.attachments {
                                    if att.relative_path.starts_with("http://")
                                        || att.relative_path.starts_with("https://")
                                    {
                                        let url = att.relative_path.clone();
                                        if let Ok((bytes, mime)) =
                                            myact_client.download_media(&url).await
                                            && connectome_core::store_downloaded_attachment(
                                                &store,
                                                att,
                                                &bytes,
                                                mime,
                                            )
                                            .is_ok()
                                        {
                                            media_downloaded += 1;
                                        }
                                    }
                                }
                                connectome_core::cleanup_node_attachments(&mut node.attachments);
                            }
                            let _ = doc.refresh_content_hash();
                            if store.write_chat(&doc).is_ok() {
                                imported += 1;
                                known_chat_ids.insert(doc.id.clone());
                                updated_ids.push(doc.id);
                            } else {
                                errors += 1;
                            }
                        }

                        emit_progress(&GeminiSyncProgress {
                            phase: "myactivity".to_string(),
                            current: imported + skipped,
                            total: imported + skipped + errors,
                            chat_title: Some("Глубокая история (MyActivity)".to_string()),
                            imported,
                            skipped,
                            errors,
                            media_downloaded,
                            last_error: last_error.clone(),
        ..Default::default()
                        });

                        match next_cursor {
                            Some(c) if seen_cursors.insert(c.clone()) => cursor = Some(c),
                            _ => break,
                        }
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                }
            }
            Err(err) => {
                warn!("Skipping MyActivity phase (auth unavailable): {err}");
            }
        }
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
        media_downloaded,
        last_error,
        ..Default::default()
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
        media_downloaded: 0,
        last_error: None,
        ..Default::default()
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
        media_downloaded: 0,
        last_error: None,
        ..Default::default()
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
    let mut media_downloaded = 0usize;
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
                                            && connectome_core::store_downloaded_attachment(
                                                &store,
                                                att,
                                                &bytes,
                                                mime,
                                            )
                                            .is_ok()
                                        {
                                            media_downloaded += 1;
                                        }
                                    }
                                }
                                connectome_core::cleanup_node_attachments(&mut node.attachments);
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
                        if let Ok((bytes, mime)) = client.download_media(&url).await
                            && connectome_core::store_downloaded_attachment(
                                &store,
                                att,
                                &bytes,
                                mime,
                            )
                            .is_ok()
                        {
                            media_downloaded += 1;
                        }
                    }
                }
                connectome_core::cleanup_node_attachments(&mut node.attachments);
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
            media_downloaded,
            last_error: None,
        ..Default::default()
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
        media_downloaded,
        last_error: None,
        ..Default::default()
    };
    emit_progress(&done);
    Ok(done)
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
pub async fn ai_agent(
    state: State<'_, AppState>,
    app: AppHandle,
    req: connectome_ai::AgentRequest,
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
    let cfg = connectome_ai::AiConfig::load_or_default(&cfg_path).map_err(|e| e.to_string())?;
    connectome_ai::agent_turn(
        &cfg,
        &store,
        &db,
        &req,
        |delta| {
            let _ = app.emit("ai-stream-delta", delta);
        },
        |status| {
            let _ = app.emit("ai-agent-status", status);
        },
    )
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn ai_ask(
    state: State<'_, AppState>,
    app: AppHandle,
    req: connectome_ai::AskRequest,
) -> Result<connectome_ai::AskResponse, String> {
    let (cfg_path, store_opt, db) = {
        let rt = state.runtime.read().await;
        (
            desktop_ai_config_path(&rt.local_cache_dir),
            rt.store.clone(),
            rt.db.clone(),
        )
    };
    let cfg = connectome_ai::AiConfig::load_or_default(&cfg_path).map_err(|e| e.to_string())?;
    let mut resp = connectome_ai::ask_archive(&cfg, &db, &req, |delta| {
        let _ = app.emit("ai-stream-delta", delta);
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
                }),
            )
            .await {
                resp.saved_chat_id = Some(saved_id);
            }
        }
    }
    Ok(resp)
}

#[tauri::command]
pub async fn ai_synthesize(
    state: State<'_, AppState>,
    app: AppHandle,
    req: connectome_ai::SynthesizeRequest,
) -> Result<connectome_ai::AskResponse, String> {
    let (cfg_path, store_opt, db) = {
        let rt = state.runtime.read().await;
        (
            desktop_ai_config_path(&rt.local_cache_dir),
            rt.store.clone(),
            rt.db.clone(),
        )
    };
    let cfg = connectome_ai::AiConfig::load_or_default(&cfg_path).map_err(|e| e.to_string())?;
    let mut resp = connectome_ai::synthesize_scope(&cfg, &db, &req, |delta| {
        let _ = app.emit("ai-stream-delta", delta);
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
                }),
            )
            .await {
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
    let cfg = connectome_ai::AiConfig::load_or_default(&cfg_path).map_err(|e| e.to_string())?;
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
    app: AppHandle,
    req: connectome_ai::ContinueChatRequest,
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
    let cfg = connectome_ai::AiConfig::load_or_default(&cfg_path).map_err(|e| e.to_string())?;
    connectome_ai::continue_connectome_chat(&cfg, &store, &db, &req, |delta| {
        let _ = app.emit("ai-stream-delta", delta);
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
