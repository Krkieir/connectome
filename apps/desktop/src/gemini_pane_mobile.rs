//! Android embedded Gemini pane backed by `app.connectome.desktop.GeminiPanePlugin`.
//!
//! Security model matches desktop `gemini_pane.rs`: the Gemini page is untrusted, runs in an
//! isolated `androidx.webkit` `ProfileStore` profile (`google_<account_id>`) with no JS bridge,
//! and communicates pane shape strictly through `document.title`.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use connectome_core::{
    ArchiveStore, ChatDocument, GeminiIndexMap, GeminiSyncClient,
    chat_matches_local_with_cached_media, is_default_account_label, load_google_accounts,
    upsert_google_account_cookies,
};
use connectome_index::{GraphConfig, IndexUpdateEvent, rebuild_graph_edges, sync_from_archive};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tauri::plugin::{self, PluginHandle, TauriPlugin};
use tauri::{AppHandle, Emitter, Manager, Runtime, State, Url};
use tracing::warn;

use crate::android_login::{format_cookie_header, merge_cookie_jar};
use crate::commands::{SyncFlagReset, spawn_resolve_account_email};
use crate::state::AppState;

const PLUGIN_NAME: &str = "gemini-pane";
const GEMINI_HOST: &str = "gemini.google.com";
const MAIN_WINDOW: &str = "main";
const LABEL_PREFIX: &str = "gemini-pane-";
const URL_POLL: Duration = Duration::from_secs(1);
const SHOW_FALLBACK: Duration = Duration::from_secs(8);
const CHAT_OPEN_TIMEOUT: Duration = Duration::from_secs(10);
const AUTO_SAVE_INTERVAL: Duration = Duration::from_secs(45);

struct AndroidGeminiPluginState<R: Runtime>(PluginHandle<R>);

pub fn plugin<R: Runtime>() -> TauriPlugin<R> {
    plugin::Builder::new(PLUGIN_NAME)
        .setup(|app, api| {
            let handle =
                api.register_android_plugin("app.connectome.desktop", "GeminiPanePlugin")?;
            app.manage(AndroidGeminiPluginState(handle));
            Ok(())
        })
        .build()
}

fn plugin_handle(app: &AppHandle) -> Option<PluginHandle<tauri::Wry>> {
    app.try_state::<AndroidGeminiPluginState<tauri::Wry>>()
        .map(|s| s.0.clone())
}

#[derive(Default)]
pub struct GeminiPane {
    next_id: AtomicU64,
    open: Mutex<Option<OpenPane>>,
    wanted: AtomicBool,
    active: AtomicBool,
    ready: AtomicBool,
    loading_since: Mutex<Option<Instant>>,
    leaving: AtomicBool,
    shape: Mutex<PaneShape>,
    holes: Mutex<Vec<ShapeBox>>,
    pending: Mutex<Option<PendingChat>>,
    original_view: AtomicBool,
    show_nav: AtomicBool,
}

#[derive(Clone)]
struct OpenPane {
    label: String,
    account_id: String,
}

#[derive(Clone)]
struct PendingChat {
    external_id: String,
    since: Instant,
    seen: bool,
    awaiting_sign_in: bool,
}

impl PendingChat {
    fn new(external_id: String) -> Self {
        Self {
            external_id,
            since: Instant::now(),
            seen: false,
            awaiting_sign_in: false,
        }
    }

    fn is_rejected(&self, page: &PaneState, waited: Duration) -> bool {
        page.host.as_deref() == Some(GEMINI_HOST)
            && page.chat_id.is_none()
            && (self.seen || waited > CHAT_OPEN_TIMEOUT)
    }
}

impl GeminiPane {
    fn start_loading(&self) {
        if let Ok(mut since) = self.loading_since.lock() {
            *since = Some(Instant::now());
        }
        self.set_shape(PaneShape::Full);
        self.ready.store(false, Ordering::Release);
    }

    fn set_shape(&self, shape: PaneShape) {
        if let Ok(mut current) = self.shape.lock() {
            *current = shape;
        }
    }

    fn set_holes(&self, holes: Vec<ShapeBox>) {
        if let Ok(mut current) = self.holes.lock() {
            *current = holes;
        }
    }

    fn shape(&self) -> PaneShape {
        self.shape.lock().map(|s| s.clone()).unwrap_or_default()
    }

    fn holes(&self) -> Vec<ShapeBox> {
        self.holes.lock().map(|h| h.clone()).unwrap_or_default()
    }

    fn loads_too_long(&self) -> bool {
        self.loading_since
            .lock()
            .is_ok_and(|since| since.is_some_and(|s| s.elapsed() > SHOW_FALLBACK))
    }

    fn pending(&self) -> Option<PendingChat> {
        self.pending.lock().ok().and_then(|p| p.clone())
    }

    fn set_pending(&self, chat: Option<PendingChat>) {
        if let Ok(mut pending) = self.pending.lock() {
            *pending = chat;
        }
    }

    fn current(&self) -> Option<OpenPane> {
        self.open.lock().ok().and_then(|p| p.clone())
    }

    fn set(&self, pane: Option<OpenPane>) -> Option<OpenPane> {
        self.open
            .lock()
            .ok()
            .and_then(|mut open| std::mem::replace(&mut *open, pane))
    }

    fn is_current(&self, label: &str) -> bool {
        self.current().is_some_and(|p| p.label == label)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShapeBox {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    radius: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
enum PaneShape {
    #[default]
    Full,
    Boxes(Vec<ShapeBox>),
}

impl PaneShape {
    fn parse(title: &str) -> Option<Self> {
        const MAX_BOXES: usize = 32;
        let report = title.strip_prefix("ct-shape ")?;
        if report == "full" {
            return Some(Self::Full);
        }
        let boxes = report
            .split(';')
            .take(MAX_BOXES)
            .map(|part| {
                let numbers: Vec<i32> = part
                    .split(',')
                    .map(|n| n.trim().parse().ok())
                    .collect::<Option<_>>()?;
                let [left, top, right, bottom, radius] = numbers[..] else {
                    return None;
                };
                Some(ShapeBox { left, top, right, bottom, radius })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self::Boxes(boxes))
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct PaneBounds {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl PaneBounds {
    fn to_payload(self) -> Value {
        json!({
            "x": self.x.round() as i32,
            "y": self.y.round() as i32,
            "width": self.width.round().max(1.0) as i32,
            "height": self.height.round().max(1.0) as i32,
        })
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct PaneDecor {
    brain_dark: String,
    brain_light: String,
}

impl PaneDecor {
    fn to_css(&self) -> String {
        let vars: String = [
            ("brain-dark", &self.brain_dark),
            ("brain-light", &self.brain_light),
        ]
        .into_iter()
        .filter(|(_, uri)| {
            uri.starts_with("data:image/") && !uri.contains(['"', '\\', '\n', '<', '>'])
        })
        .map(|(name, uri)| format!("--ct-{name}:url(\"{uri}\");"))
        .collect();
        format!("html{{{vars}}}")
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
struct PaneState {
    host: Option<String>,
    chat_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum PaneEvent {
    State(PaneState),
    Layout { whole: bool },
    Error { message: String },
    ChatMissing { external_id: String },
    SignInNeeded,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImportedChat {
    chat_id: String,
    changed: bool,
}

#[derive(Debug, Deserialize, Default)]
struct NativeState {
    #[serde(default)]
    url: String,
    #[serde(default)]
    cookies: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize, Default)]
struct NativeEvent {
    #[serde(default)]
    kind: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    url: String,
}

fn is_gemini_url(url: &Url) -> bool {
    url.scheme() == "https" && url.host_str() == Some(GEMINI_HOST)
}

fn is_chat_id(id: &str) -> bool {
    (8..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn chat_id_from_url(url: &Url) -> Option<String> {
    if !is_gemini_url(url) {
        return None;
    }
    let mut parts: Vec<&str> = url.path_segments()?.filter(|s| !s.is_empty()).collect();
    if parts.len() > 2 && parts[0] == "u" {
        parts.drain(..2);
    }
    let id = match parts.as_slice() {
        ["app", id] | ["gem", _, id] => *id,
        _ => return None,
    };
    let id = id.strip_prefix("c_").unwrap_or(id);
    is_chat_id(id).then(|| id.to_string())
}

fn chat_url(external_id: Option<&str>) -> Result<Url, String> {
    let url = match external_id {
        Some(raw) => {
            let id = raw.strip_prefix("c_").unwrap_or(raw);
            if !is_chat_id(id) {
                return Err(format!("Некорректный ID чата Gemini: {raw}"));
            }
            format!("https://{GEMINI_HOST}/app/{id}")
        }
        None => format!("https://{GEMINI_HOST}/app"),
    };
    url.parse().map_err(|e| format!("{e}"))
}

fn skin_script(decor: &PaneDecor) -> String {
    let css = format!("{}\n{}", decor.to_css(), include_str!("gemini_pane.css"));
    include_str!("gemini_pane.js")
        .replace("__CONNECTOME_PAGE_CSS__", &Value::String(css).to_string())
}

fn frame_script() -> String {
    macro_rules! font {
        ($family:literal, $weight:literal, $file:literal) => {
            json!([
                $family,
                $weight,
                hex::encode(include_bytes!(concat!("../../ui/src/assets/fonts/", $file)))
            ])
        };
    }
    let fonts = json!([
        font!("Connectome Display", 400, "google_sans_regular.woff2"),
        font!("Connectome Display", 500, "google_sans_medium.woff2"),
        font!("Connectome Display", 600, "google_sans_semibold.woff2"),
        font!("Connectome Display", 700, "google_sans_bold.woff2"),
        font!("Connectome Text", 400, "google_sans_text_regular.woff2"),
        font!("Connectome Text", 500, "google_sans_text_medium.woff2"),
        font!("Connectome Text", 700, "google_sans_text_bold.woff2"),
    ]);
    include_str!("gemini_frame.js").replace("__CONNECTOME_FONTS__", &fonts.to_string())
}

fn merge_metadata(
    fetched: &Value,
    local: Option<&ChatDocument>,
    account_id: &str,
    account_label: &str,
) -> Value {
    let mut meta: Map<String, Value> = fetched.as_object().cloned().unwrap_or_default();
    if let Some(pinned) = local.and_then(|d| d.metadata.get("gemini_pinned")) {
        meta.insert("gemini_pinned".to_string(), pinned.clone());
    }
    meta.insert("account_id".to_string(), json!(account_id));
    meta.insert("account_label".to_string(), json!(account_label));
    Value::Object(meta)
}

fn emit(app: &AppHandle, event: PaneEvent) {
    if let Err(err) = app.emit_to(MAIN_WINDOW, "gemini-pane", event) {
        warn!("Failed to emit gemini-pane event: {err}");
    }
}

fn parse_page_state(url_str: &str) -> PaneState {
    let url = Url::parse(url_str).ok();
    PaneState {
        host: url.as_ref().and_then(Url::host_str).map(str::to_string),
        chat_id: url.as_ref().and_then(chat_id_from_url),
    }
}

fn extract_gemini_cookies(cookies: &BTreeMap<String, String>) -> Option<String> {
    let jar = merge_cookie_jar(cookies, &["https://gemini.google.com", "https://google.com"]);
    if !jar.contains_key("__Secure-1PSID") {
        return None;
    }
    format_cookie_header(&jar)
}

async fn get_native_state(
    app: &AppHandle,
    include_cookies: bool,
    flush_cookies: bool,
) -> Option<NativeState> {
    let handle = plugin_handle(app)?;
    handle
        .run_mobile_plugin_async::<NativeState>(
            "getState",
            json!({ "includeCookies": include_cookies, "flushCookies": flush_cookies }),
        )
        .await
        .ok()
}

async fn push_clip(app: &AppHandle, pane: &GeminiPane) {
    let Some(handle) = plugin_handle(app) else {
        return;
    };
    let (full, boxes) = match pane.shape() {
        PaneShape::Full => (true, Vec::new()),
        PaneShape::Boxes(b) => (false, b),
    };
    let holes = pane.holes();
    let _ = handle
        .run_mobile_plugin_async::<()>(
            "setClip",
            json!({ "full": full, "boxes": boxes, "holes": holes }),
        )
        .await;
}

async fn push_visibility(app: &AppHandle) {
    let Some(handle) = plugin_handle(app) else {
        return;
    };
    let pane = app.state::<GeminiPane>();
    let show = pane.wanted.load(Ordering::Acquire) && pane.ready.load(Ordering::Acquire);
    if show {
        push_clip(app, &pane).await;
    }
    let _ = handle
        .run_mobile_plugin_async::<()>("setVisible", json!({ "visible": show }))
        .await;
}

async fn push_view_options(app: &AppHandle, pane: &GeminiPane) {
    let Some(handle) = plugin_handle(app) else {
        return;
    };
    let original = pane.original_view.load(Ordering::Relaxed);
    let nav = pane.show_nav.load(Ordering::Relaxed);
    let _ = handle
        .run_mobile_plugin_async::<()>(
            "setViewOptions",
            json!({ "original": original, "showNav": nav }),
        )
        .await;
}

async fn spawn_event_and_watch_loops(app: AppHandle, label: String, account_id: String) {
    let app_evt = app.clone();
    let label_evt = label.clone();
    tauri::async_runtime::spawn(async move {
        let Some(handle) = plugin_handle(&app_evt) else {
            return;
        };
        loop {
            if !app_evt.state::<GeminiPane>().is_current(&label_evt) {
                return;
            }
            let Ok(evt) = handle
                .run_mobile_plugin_async::<NativeEvent>("nextEvent", json!({}))
                .await
            else {
                return;
            };
            if evt.kind == "closed" {
                return;
            }
            if evt.kind == "cancelled" || evt.label != label_evt {
                continue;
            }
            let state = app_evt.state::<GeminiPane>();
            match evt.kind.as_str() {
                "page_started" => {
                    state.leaving.store(false, Ordering::Release);
                    state.start_loading();
                    push_visibility(&app_evt).await;
                    push_view_options(&app_evt, &state).await;
                }
                "page_finished" => {
                    push_view_options(&app_evt, &state).await;
                    let ours = Url::parse(&evt.url).is_ok_and(|u| is_gemini_url(&u));
                    if !ours && !state.ready.swap(true, Ordering::AcqRel) {
                        push_visibility(&app_evt).await;
                    }
                }
                "title" => {
                    if let Some(shape) = PaneShape::parse(&evt.title)
                        && !state.leaving.load(Ordering::Acquire)
                    {
                        let whole = shape == PaneShape::Full;
                        state.set_shape(shape);
                        emit(&app_evt, PaneEvent::Layout { whole });
                        if state.ready.swap(true, Ordering::AcqRel) {
                            push_clip(&app_evt, &state).await;
                        } else {
                            push_visibility(&app_evt).await;
                        }
                    }
                }
                "url_changed" => {
                    emit(&app_evt, PaneEvent::State(parse_page_state(&evt.url)));
                }
                _ => {}
            }
        }
    });

    tauri::async_runtime::spawn(async move {
        let mut last = PaneState::default();
        let mut last_auto_save = Instant::now();
        loop {
            tokio::time::sleep(URL_POLL).await;
            let state = app.state::<GeminiPane>();
            if !state.is_current(&label) {
                return;
            }
            if state.loads_too_long() && !state.ready.swap(true, Ordering::AcqRel) {
                push_visibility(&app).await;
            }
            let needs_auto_save = last.chat_id.is_some()
                && last_auto_save.elapsed() >= AUTO_SAVE_INTERVAL
                && !app
                    .state::<AppState>()
                    .sync_in_progress
                    .load(Ordering::Acquire);
            let has_pending = state.pending().is_some();
            // Avoid reading/flushing CookieManager on every 1s UI-thread poll unless needed.
            let need_cookies = needs_auto_save || has_pending;
            let Some(mut native) = get_native_state(&app, need_cookies, false).await else {
                continue;
            };
            let current = parse_page_state(&native.url);
            if current != last && !need_cookies {
                if let Some(with_cookies) = get_native_state(&app, true, false).await {
                    native = with_cookies;
                }
            }
            let cookies = extract_gemini_cookies(&native.cookies);
            let rejected = check_pending(&app, &current, cookies.is_some()).await;
            if current == last {
                if let Some(ref open_id) = current.chat_id
                    && needs_auto_save
                    && let Some(ref cookie_hdr) = cookies
                {
                    last_auto_save = Instant::now();
                    if let Err(err) = import_with_cookies(&app, &account_id, open_id, cookie_hdr).await
                    {
                        tracing::debug!("Gemini quiet auto-save skipped: {err}");
                    }
                }
                continue;
            }
            last_auto_save = Instant::now();
            emit(&app, PaneEvent::State(current.clone()));
            let left = std::mem::replace(&mut last, current);
            if let Some(left_id) = left.chat_id
                && last.chat_id.as_ref() != Some(&left_id)
                && rejected.as_ref() != Some(&left_id)
                && let Some(ref cookie_hdr) = cookies
            {
                import_or_report(&app, &account_id, &left_id, cookie_hdr).await;
            }
        }
    });
}

async fn check_pending(app: &AppHandle, page: &PaneState, has_cookies: bool) -> Option<String> {
    let state = app.state::<GeminiPane>();
    let mut chat = state.pending()?;

    if chat.awaiting_sign_in {
        if page.host.as_deref() == Some(GEMINI_HOST)
            && has_cookies
            && let Ok(url) = chat_url(Some(&chat.external_id))
            && let Some(handle) = plugin_handle(app)
        {
            state.set_pending(Some(PendingChat::new(chat.external_id)));
            let _ = handle
                .run_mobile_plugin_async::<()>("navigate", json!({ "url": url.to_string() }))
                .await;
        }
        return None;
    }
    if page.chat_id.as_ref() == Some(&chat.external_id) {
        if chat.since.elapsed() > CHAT_OPEN_TIMEOUT {
            state.set_pending(None);
        } else if !chat.seen {
            chat.seen = true;
            state.set_pending(Some(chat));
        }
        return None;
    }
    if page.chat_id.is_some() {
        state.set_pending(None);
        return None;
    }
    if !chat.is_rejected(page, chat.since.elapsed()) {
        return None;
    }

    let external_id = chat.external_id.clone();
    if has_cookies {
        state.set_pending(None);
        emit(app, PaneEvent::ChatMissing { external_id: external_id.clone() });
    } else {
        chat.awaiting_sign_in = true;
        state.set_pending(Some(chat));
        emit(app, PaneEvent::SignInNeeded);
    }
    Some(external_id)
}

async fn import_or_report(app: &AppHandle, account_id: &str, external_id: &str, cookies: &str) {
    if let Err(err) = import_with_cookies(app, account_id, external_id, cookies).await {
        warn!("Gemini chat auto-import failed: {err}");
        emit(app, PaneEvent::Error { message: format!("Чат Gemini не сохранён: {err}") });
    }
}

async fn remember_session(app: &AppHandle, account_id: &str, cookies: &str) {
    let local_cache_dir = app
        .state::<AppState>()
        .runtime
        .read()
        .await
        .local_cache_dir
        .clone();
    if let Err(err) =
        upsert_google_account_cookies(&local_cache_dir, account_id, None, cookies, "webview", false)
    {
        warn!("Failed to store Gemini session: {err}");
        return;
    }
    let needs_label = load_google_accounts(&local_cache_dir)
        .accounts
        .iter()
        .any(|a| a.id == account_id && is_default_account_label(&a.label));
    if needs_label {
        spawn_resolve_account_email(
            local_cache_dir,
            account_id.to_string(),
            cookies.to_string(),
            app.clone(),
        );
    }
}

async fn acquire_sync_slot(state: &AppState) -> Result<SyncFlagReset, String> {
    for _ in 0..120 {
        if state
            .sync_in_progress
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
        {
            return Ok(SyncFlagReset(state.sync_in_progress.clone()));
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    Err("идёт синхронизация, попробуйте позже".to_string())
}

async fn import_with_cookies(
    app: &AppHandle,
    account_id: &str,
    external_id: &str,
    cookies: &str,
) -> Result<ImportedChat, String> {
    remember_session(app, account_id, cookies).await;

    let state = app.state::<AppState>();
    let _slot = acquire_sync_slot(&state).await?;
    let (local_cache_dir, db, store) = {
        let rt = state.runtime.read().await;
        let store = rt
            .store
            .clone()
            .ok_or_else(|| "папка архива не выбрана".to_string())?;
        (rt.local_cache_dir.clone(), rt.db.clone(), store)
    };
    let account_label = load_google_accounts(&local_cache_dir)
        .accounts
        .into_iter()
        .find(|a| a.id == account_id)
        .map(|a| a.label)
        .unwrap_or_else(|| "Аккаунт Google".to_string());

    let import = fetch_and_store(&store, cookies, account_id, &account_label, external_id).await?;
    if !import.changed {
        return Ok(import);
    }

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
            updated_chat_ids: vec![import.chat_id.clone()],
            removed_chat_ids: Vec::new(),
            updated_annotation_chat_ids: Vec::new(),
        },
    );
    Ok(import)
}

async fn fetch_and_store(
    store: &ArchiveStore,
    cookies: &str,
    account_id: &str,
    account_label: &str,
    external_id: &str,
) -> Result<ImportedChat, String> {
    let client = std::sync::Arc::new(GeminiSyncClient::new(cookies).map_err(|e| e.to_string())?);
    let tokens = client.fetch_session_tokens().await.map_err(|e| e.to_string())?;

    let chat_id = format!("gemini_{external_id}");
    let local = store.read_chat(&chat_id).map_err(|e| e.to_string())?;
    let title = client
        .list_recent_chats(&tokens, 20)
        .await
        .unwrap_or_default()
        .into_iter()
        .find(|c| c.external_id == external_id)
        .map(|c| c.title)
        .or_else(|| local.as_ref().map(|d| d.title.clone()));

    let mut doc = client
        .fetch_chat(&tokens, external_id, title.as_deref(), &GeminiIndexMap::default())
        .await
        .map_err(|e| e.to_string())?;
    if doc.nodes.is_empty() {
        return Err("Gemini вернул чат без сообщений".to_string());
    }

    if let Some(local) = &local
        && chat_matches_local_with_cached_media(local, &doc, store)
    {
        return Ok(ImportedChat { chat_id: doc.id, changed: false });
    }

    connectome_core::sync::download_doc_attachments(store, &mut doc, 4, |url| {
        let client = client.clone();
        async move { client.download_attachment(&url).await }
    })
    .await;
    doc.metadata = merge_metadata(&doc.metadata, local.as_ref(), account_id, account_label);
    doc.refresh_content_hash().map_err(|e| e.to_string())?;

    let changed = local.is_none_or(|l| l.content_hash != doc.content_hash);
    if changed {
        store.write_chat(&doc).map_err(|e| e.to_string())?;
    }
    Ok(ImportedChat { chat_id: doc.id, changed })
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn gemini_open(
    external_id: Option<String>,
    new_chat: bool,
    account_id: Option<String>,
    light: bool,
    bounds: PaneBounds,
    decor: PaneDecor,
    app: AppHandle,
    state: State<'_, AppState>,
    pane: State<'_, GeminiPane>,
) -> Result<(), String> {
    let url = chat_url(external_id.as_deref())?;
    let handle = plugin_handle(&app)
        .ok_or_else(|| "Плагин панели Gemini не инициализирован".to_string())?;

    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let accounts = load_google_accounts(&local_cache_dir);
    let known = |id: &String| accounts.accounts.iter().any(|a| &a.id == id);
    let open = pane.current();
    let account_id = account_id
        .filter(known)
        .or_else(|| open.as_ref().map(|p| p.account_id.clone()).filter(known))
        .or(accounts.active_account_id.clone())
        .unwrap_or_else(|| "acc_1".to_string());

    if external_id.is_some() || new_chat {
        pane.set_pending(chat_id_from_url(&url).map(PendingChat::new));
    }
    pane.active.store(true, Ordering::Release);
    pane.wanted.store(true, Ordering::Release);

    if let Some(open) = open
        && open.account_id == account_id
    {
        let native = get_native_state(&app, false, false).await.unwrap_or_default();
        let current_url = Url::parse(&native.url).ok();
        let current_chat = current_url.as_ref().and_then(chat_id_from_url);
        let go = match &external_id {
            Some(_) => current_chat != chat_id_from_url(&url),
            None => new_chat && current_url.as_ref() != Some(&url),
        };
        let _ = handle
            .run_mobile_plugin_async::<()>("setBounds", bounds.to_payload())
            .await;
        if go {
            pane.start_loading();
            pane.leaving.store(true, Ordering::Release);
            push_visibility(&app).await;
            if let Err(err) = handle
                .run_mobile_plugin_async::<()>("navigate", json!({ "url": url.to_string() }))
                .await
            {
                pane.leaving.store(false, Ordering::Release);
                pane.ready.store(true, Ordering::Release);
                push_visibility(&app).await;
                return Err(err.to_string());
            }
        } else {
            push_visibility(&app).await;
            emit(&app, PaneEvent::State(parse_page_state(&native.url)));
            emit(&app, PaneEvent::Layout { whole: pane.shape() == PaneShape::Full });
        }
        return Ok(());
    }

    let label = format!("{LABEL_PREFIX}{}", pane.next_id.fetch_add(1, Ordering::Relaxed));
    let mut payload = bounds.to_payload();
    if let Some(obj) = payload.as_object_mut() {
        obj.insert("label".into(), json!(label));
        obj.insert("profileName".into(), json!(format!("google_{account_id}")));
        obj.insert("url".into(), json!(url.to_string()));
        obj.insert("light".into(), json!(light));
        obj.insert("skinScript".into(), json!(skin_script(&decor)));
        obj.insert("frameScript".into(), json!(frame_script()));
    }

    pane.start_loading();
    pane.set(Some(OpenPane { label: label.clone(), account_id: account_id.clone() }));
    if let Err(err) = handle.run_mobile_plugin_async::<()>("open", payload).await {
        pane.set(None);
        return Err(err.to_string());
    }
    push_visibility(&app).await;
    spawn_event_and_watch_loops(app.clone(), label, account_id).await;
    Ok(())
}

#[tauri::command]
pub async fn gemini_set_bounds(bounds: PaneBounds, app: AppHandle) -> Result<(), String> {
    if let Some(handle) = plugin_handle(&app) {
        let _ = handle
            .run_mobile_plugin_async::<()>("setBounds", bounds.to_payload())
            .await;
    }
    Ok(())
}

#[tauri::command]
pub async fn gemini_set_covered(
    covered: bool,
    app: AppHandle,
    pane: State<'_, GeminiPane>,
) -> Result<(), String> {
    let active = pane.active.load(Ordering::Acquire);
    pane.wanted.store(active && !covered, Ordering::Release);
    push_visibility(&app).await;
    Ok(())
}

#[tauri::command]
pub async fn gemini_set_holes(
    holes: Vec<ShapeBox>,
    app: AppHandle,
    pane: State<'_, GeminiPane>,
) -> Result<(), String> {
    pane.set_holes(holes);
    push_clip(&app, &pane).await;
    Ok(())
}

#[tauri::command]
pub async fn gemini_set_view(
    original: bool,
    show_nav: bool,
    app: AppHandle,
    pane: State<'_, GeminiPane>,
) -> Result<(), String> {
    pane.original_view.store(original, Ordering::Relaxed);
    pane.show_nav.store(show_nav, Ordering::Relaxed);
    push_view_options(&app, &pane).await;
    Ok(())
}

#[tauri::command]
pub async fn set_window_theme(light: bool, app: AppHandle) -> Result<(), String> {
    if let Some(handle) = plugin_handle(&app) {
        let _ = handle
            .run_mobile_plugin_async::<()>("setTheme", json!({ "light": light }))
            .await;
    }
    Ok(())
}

#[tauri::command]
pub async fn gemini_leave(app: AppHandle, pane: State<'_, GeminiPane>) -> Result<(), String> {
    pane.active.store(false, Ordering::Release);
    pane.wanted.store(false, Ordering::Release);
    push_visibility(&app).await;
    if let Some(open) = pane.current()
        && let Some(native) = get_native_state(&app, true, true).await
        && let Some(external_id) = Url::parse(&native.url).ok().as_ref().and_then(chat_id_from_url)
        && let Some(cookies) = extract_gemini_cookies(&native.cookies)
    {
        tauri::async_runtime::spawn(async move {
            import_or_report(&app, &open.account_id, &external_id, &cookies).await;
        });
    }
    Ok(())
}

#[tauri::command]
pub async fn gemini_save(app: AppHandle) -> Result<ImportedChat, String> {
    let open = app
        .state::<GeminiPane>()
        .current()
        .ok_or_else(|| "Окно Gemini закрыто".to_string())?;
    let native = get_native_state(&app, true, true)
        .await
        .ok_or_else(|| "Окно Gemini закрыто".to_string())?;
    let external_id = Url::parse(&native.url)
        .ok()
        .as_ref()
        .and_then(chat_id_from_url)
        .ok_or_else(|| "Сначала откройте чат или отправьте сообщение".to_string())?;
    let cookies = extract_gemini_cookies(&native.cookies)
        .ok_or_else(|| "войдите в аккаунт Google".to_string())?;
    import_with_cookies(&app, &open.account_id, &external_id, &cookies)
        .await
        .map_err(|err| format!("Не сохранено: {err}"))
}

pub fn close_pane(app: &AppHandle) {
    let state = app.state::<GeminiPane>();
    if state.set(None).is_some()
        && let Some(handle) = plugin_handle(app)
    {
        tauri::async_runtime::spawn(async move {
            let _ = handle.run_mobile_plugin_async::<()>("close", json!({})).await;
        });
    }
}

pub fn close_pane_of_account(app: &AppHandle, account_id: &str) {
    let open = app.state::<GeminiPane>().current();
    if open.is_some_and(|p| p.account_id == account_id) {
        close_pane(app);
    }
}

pub fn save_on_exit(_app: &AppHandle) {}
