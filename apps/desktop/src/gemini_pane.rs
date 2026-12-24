//! The Gemini pane: the real gemini.google.com page, restyled to look like Connectome and shown as
//! a child webview inside the main window. The opened chat is saved to the archive.
//!
//! The page is untrusted. It has no Tauri permissions (capabilities have no `remote` URLs, so IPC
//! from it is denied) and sends nothing to Rust: the header buttons live in the React UI, and the
//! chat ID and cookies are read from the webview itself.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use connectome_core::{
    ArchiveStore, ChatDocument, GeminiIndexMap, GeminiSyncClient, account_profile_dir,
    chat_matches_local_with_cached_media, is_default_account_label, load_google_accounts,
    upsert_google_account_cookies,
};
use connectome_index::{GraphConfig, IndexUpdateEvent, rebuild_graph_edges, sync_from_archive};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tauri::webview::{Color, PageLoadEvent, WebviewBuilder};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, State, Url, Webview, WebviewUrl};
use tracing::warn;

use crate::commands::{
    SyncFlagReset, collect_gemini_cookies_from_webview, spawn_resolve_account_email,
};
use crate::state::AppState;

const GEMINI_HOST: &str = "gemini.google.com";
const MAIN_WINDOW: &str = "main";
const LABEL_PREFIX: &str = "gemini-pane-";
const URL_POLL: Duration = Duration::from_secs(1);
/// Show the page even if it never reports that it finished loading.
const SHOW_FALLBACK: Duration = Duration::from_secs(8);
/// How long a requested chat may take to show up in the address before it counts as missing.
const CHAT_OPEN_TIMEOUT: Duration = Duration::from_secs(10);
const EXIT_IMPORT_TIMEOUT: Duration = Duration::from_secs(20);
/// Quiet debounced auto-save interval while the user stays inside an open Gemini chat.
const AUTO_SAVE_INTERVAL: Duration = Duration::from_secs(45);

/// The single Gemini pane; managed separately from `AppState`.
#[derive(Default)]
pub struct GeminiPane {
    next_id: AtomicU64,
    open: Mutex<Option<OpenPane>>,
    /// The UI wants the page on screen (its tab is active and nothing covers it).
    wanted: AtomicBool,
    /// The UI is on the Gemini tab, possibly with a dialog over it.
    active: AtomicBool,
    /// The page the user asked for has loaded; until then the UI shows its own start screen.
    ready: AtomicBool,
    loading_since: Mutex<Option<Instant>>,
    /// A chat the user asked to continue, until Gemini has opened or rejected it.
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
    /// Its address was on screen, so losing it means Gemini redirected away.
    seen: bool,
    awaiting_sign_in: bool,
}

impl PendingChat {
    fn new(external_id: String) -> Self {
        Self { external_id, since: Instant::now(), seen: false, awaiting_sign_in: false }
    }

    /// Whether Gemini dropped the request: it answers an unknown chat by going to the start page.
    fn is_rejected(&self, page: &PaneState, waited: Duration) -> bool {
        page.host.as_deref() == Some(GEMINI_HOST)
            && page.chat_id.is_none()
            && (self.seen || waited > CHAT_OPEN_TIMEOUT)
    }
}

impl GeminiPane {
    /// Keeps the page hidden until it reports that it has loaded.
    fn start_loading(&self) {
        if let Ok(mut since) = self.loading_since.lock() {
            *since = Some(Instant::now());
        }
        self.ready.store(false, Ordering::Release);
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

/// Pane rectangle in physical pixels, relative to the main window's client area.
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct PaneBounds {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl PaneBounds {
    fn position(self) -> PhysicalPosition<i32> {
        PhysicalPosition::new(self.x.round() as i32, self.y.round() as i32)
    }

    fn size(self) -> PhysicalSize<u32> {
        PhysicalSize::new(self.width.round().max(1.0) as u32, self.height.round().max(1.0) as u32)
    }

    fn apply(self, view: &Webview) -> Result<(), String> {
        view.set_position(self.position()).map_err(|e| e.to_string())?;
        view.set_size(self.size()).map_err(|e| e.to_string())
    }
}

/// Artwork of the Connectome start screen as `data:image/...` URIs, drawn by the UI.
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
    Error { message: String },
    /// The requested chat is not in this Gemini account.
    ChatMissing { external_id: String },
    /// The requested chat opens once the user has signed in.
    SignInNeeded,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImportedChat {
    chat_id: String,
    changed: bool,
}

fn is_gemini_url(url: &Url) -> bool {
    url.scheme() == "https" && url.host_str() == Some(GEMINI_HOST)
}

fn is_chat_id(id: &str) -> bool {
    (8..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Extracts the chat ID from `/app/<id>` or `/gem/<gem>/<id>`, optionally under `/u/<n>/`.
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

/// Keeps local-only fields that a single-chat fetch does not return.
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

fn current_view(app: &AppHandle) -> Option<(Webview, OpenPane)> {
    let pane = app.state::<GeminiPane>().current()?;
    Some((app.get_webview(&pane.label)?, pane))
}

fn open_chat_id(view: &Webview) -> Option<String> {
    view.url().ok().as_ref().and_then(chat_id_from_url)
}

fn update_visibility(app: &AppHandle) {
    let Some((view, _)) = current_view(app) else {
        return;
    };
    let state = app.state::<GeminiPane>();
    let show = state.wanted.load(Ordering::Acquire) && state.ready.load(Ordering::Acquire);
    let result = if show { view.show() } else { view.hide() };
    if let Err(err) = result {
        warn!("Failed to change Gemini pane visibility: {err}");
    }
    // The page takes the keyboard when it appears, so that typing can start at once.
    let focused = if show { Some(view) } else { app.get_webview(MAIN_WINDOW) };
    if let Some(focused) = focused {
        let _ = focused.set_focus();
    }
}

fn apply_view_options(view: &Webview, state: &GeminiPane) {
    let original = state.original_view.load(Ordering::Relaxed);
    let nav = state.show_nav.load(Ordering::Relaxed);
    let _ = view.eval(format!(
        "document.documentElement.toggleAttribute('data-connectome-original', {original});\
         document.documentElement.toggleAttribute('data-connectome-nav', {nav});"
    ));
}

/// Shows Gemini in `bounds`: at a chat, at a new chat, or wherever it was left.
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
    let local_cache_dir = state.runtime.read().await.local_cache_dir.clone();
    let accounts = load_google_accounts(&local_cache_dir);
    let known = |id: &String| accounts.accounts.iter().any(|a| &a.id == id);
    let open = current_view(&app);
    let account_id = account_id
        .filter(known)
        // Without a chat to open there is no reason to leave the account already on screen.
        .or_else(|| open.as_ref().map(|(_, p)| p.account_id.clone()).filter(known))
        .or(accounts.active_account_id.clone())
        .unwrap_or_else(|| "acc_1".to_string());

    if external_id.is_some() || new_chat {
        pane.set_pending(chat_id_from_url(&url).map(PendingChat::new));
    }
    pane.active.store(true, Ordering::Release);
    pane.wanted.store(true, Ordering::Release);

    if let Some((view, open)) = open {
        if open.account_id == account_id {
            let go = match &external_id {
                Some(_) => open_chat_id(&view) != chat_id_from_url(&url),
                None => new_chat && view.url().ok().as_ref() != Some(&url),
            };
            bounds.apply(&view)?;
            if go {
                pane.start_loading();
                update_visibility(&app);
                if let Err(err) = view.navigate(url) {
                    pane.ready.store(true, Ordering::Release);
                    update_visibility(&app);
                    return Err(err.to_string());
                }
                // `watch_page` reports the new address; the current one is still the old page.
            } else {
                update_visibility(&app);
                emit_state(&app, &view);
            }
            return Ok(());
        }
        // Another account needs another browser profile, so it needs another webview.
        close_pane(&app);
    }

    let profile_dir = account_profile_dir(&local_cache_dir, &account_id);
    std::fs::create_dir_all(&profile_dir).map_err(|e| e.to_string())?;
    let window = app
        .get_window(MAIN_WINDOW)
        .ok_or_else(|| "Главное окно не найдено".to_string())?;

    let label = format!("{LABEL_PREFIX}{}", pane.next_id.fetch_add(1, Ordering::Relaxed));
    let background = if light { Color(250, 250, 250, 255) } else { Color(15, 16, 17, 255) };
    let builder = WebviewBuilder::new(&label, WebviewUrl::External(url))
        .data_directory(profile_dir)
        .background_color(background)
        .initialization_script(skin_script(&decor))
        // Let Gemini receive dropped files itself.
        .disable_drag_drop_handler()
        .on_page_load(|view, payload| {
            let app = view.app_handle();
            let state = app.state::<GeminiPane>();
            if payload.event() != PageLoadEvent::Finished || !state.is_current(view.label()) {
                return;
            }
            apply_view_options(&view, &state);
            if !state.ready.swap(true, Ordering::AcqRel) {
                update_visibility(app);
            }
        });

    pane.start_loading();
    pane.set(Some(OpenPane { label: label.clone(), account_id: account_id.clone() }));
    let view = match window.add_child(builder, bounds.position(), bounds.size()) {
        Ok(view) => view,
        Err(err) => {
            pane.set(None);
            return Err(err.to_string());
        }
    };
    update_visibility(&app);
    tauri::async_runtime::spawn(watch_page(app.clone(), view, account_id));
    Ok(())
}

#[tauri::command]
pub async fn gemini_set_bounds(bounds: PaneBounds, app: AppHandle) -> Result<(), String> {
    match current_view(&app) {
        Some((view, _)) => bounds.apply(&view),
        None => Ok(()),
    }
}

/// Hides the page while a dialog of the main UI is open: a child webview is always on top.
#[tauri::command]
pub async fn gemini_set_covered(
    covered: bool,
    app: AppHandle,
    pane: State<'_, GeminiPane>,
) -> Result<(), String> {
    let active = pane.active.load(Ordering::Acquire);
    pane.wanted.store(active && !covered, Ordering::Release);
    update_visibility(&app);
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
    if let Some((view, _)) = current_view(&app) {
        apply_view_options(&view, &pane);
    }
    Ok(())
}

/// Makes the title bar and `prefers-color-scheme` in the Gemini page follow the app theme.
#[tauri::command]
pub async fn set_window_theme(light: bool, app: AppHandle) -> Result<(), String> {
    let theme = if light { tauri::Theme::Light } else { tauri::Theme::Dark };
    match app.get_window(MAIN_WINDOW) {
        Some(window) => window.set_theme(Some(theme)).map_err(|e| e.to_string()),
        None => Ok(()),
    }
}

/// The user left the Gemini tab: hide the page, keep it alive, save its chat in the background.
#[tauri::command]
pub async fn gemini_leave(app: AppHandle, pane: State<'_, GeminiPane>) -> Result<(), String> {
    pane.active.store(false, Ordering::Release);
    pane.wanted.store(false, Ordering::Release);
    update_visibility(&app);
    if let Some((view, open)) = current_view(&app)
        && let Some(external_id) = open_chat_id(&view)
    {
        tauri::async_runtime::spawn(async move {
            import_or_report(&app, &view, &open.account_id, &external_id).await;
        });
    }
    Ok(())
}

/// Saves the chat that is open in the pane.
#[tauri::command]
pub async fn gemini_save(app: AppHandle) -> Result<ImportedChat, String> {
    let (view, open) = current_view(&app).ok_or_else(|| "Окно Gemini закрыто".to_string())?;
    let external_id = open_chat_id(&view)
        .ok_or_else(|| "Сначала откройте чат или отправьте сообщение".to_string())?;
    import_chat(&app, &view, &open.account_id, &external_id)
        .await
        .map_err(|err| format!("Не сохранено: {err}"))
}

/// Closes the page, e.g. because its account was removed. Its chat is not saved.
pub fn close_pane(app: &AppHandle) {
    let state = app.state::<GeminiPane>();
    if let Some(pane) = state.set(None)
        && let Some(view) = app.get_webview(&pane.label)
        && let Err(err) = view.close()
    {
        warn!("Failed to close Gemini pane: {err}");
    }
}

pub fn close_pane_of_account(app: &AppHandle, account_id: &str) {
    let open = app.state::<GeminiPane>().current();
    if open.is_some_and(|p| p.account_id == account_id) {
        close_pane(app);
    }
}

/// Saves the chat on screen before the app exits. Chats left earlier are already saved.
pub fn save_on_exit(app: &AppHandle) {
    let Some(window) = app.get_window(MAIN_WINDOW) else {
        return;
    };
    let app = app.clone();
    let main = window.clone();
    window.on_window_event(move |event| {
        let tauri::WindowEvent::CloseRequested { api, .. } = event else {
            return;
        };
        // Clearing `active` lets a second close request through.
        if !app.state::<GeminiPane>().active.swap(false, Ordering::AcqRel) {
            return;
        }
        let Some((view, open)) = current_view(&app) else {
            return;
        };
        api.prevent_close();
        let _ = main.hide();
        let app = app.clone();
        let main = main.clone();
        tauri::async_runtime::spawn(async move {
            if let Some(external_id) = open_chat_id(&view) {
                let import = import_chat(&app, &view, &open.account_id, &external_id);
                match tokio::time::timeout(EXIT_IMPORT_TIMEOUT, import).await {
                    Ok(Ok(_)) => {}
                    Ok(Err(err)) => warn!("Gemini chat import on exit failed: {err}"),
                    Err(_) => warn!("Gemini chat import on exit timed out"),
                }
            }
            let _ = main.destroy();
        });
    });
}

fn page_state(view: &Webview) -> PaneState {
    let url = view.url().ok();
    PaneState {
        host: url.as_ref().and_then(Url::host_str).map(str::to_string),
        chat_id: url.as_ref().and_then(chat_id_from_url),
    }
}

fn emit_state(app: &AppHandle, view: &Webview) {
    emit(app, PaneEvent::State(page_state(view)));
}

/// Reports page changes to the UI, saves a chat when the user moves on, and performs quiet debounced
/// auto-save while staying on an open chat (writes only when `content_hash` changes).
async fn watch_page(app: AppHandle, view: Webview, account_id: String) {
    let mut last = PaneState::default();
    let mut last_auto_save_check = Instant::now();
    loop {
        tokio::time::sleep(URL_POLL).await;
        let state = app.state::<GeminiPane>();
        if !state.is_current(view.label()) {
            return;
        }
        if state.loads_too_long() && !state.ready.swap(true, Ordering::AcqRel) {
            update_visibility(&app);
        }
        let current = page_state(&view);
        let rejected = check_pending(&app, &view, &current);
        if current == last {
            if let Some(ref open_id) = current.chat_id
                && last_auto_save_check.elapsed() >= AUTO_SAVE_INTERVAL
                && !app
                    .state::<AppState>()
                    .sync_in_progress
                    .load(Ordering::Acquire)
            {
                last_auto_save_check = Instant::now();
                // Quiet save: skip noisy error banners during background polling.
                if let Err(err) = import_chat(&app, &view, &account_id, open_id).await {
                    tracing::debug!("Gemini quiet auto-save skipped: {err}");
                }
            }
            continue;
        }
        last_auto_save_check = Instant::now();
        emit(&app, PaneEvent::State(current.clone()));
        let left = std::mem::replace(&mut last, current);
        if let Some(left_id) = left.chat_id
            && last.chat_id.as_ref() != Some(&left_id)
            && rejected.as_ref() != Some(&left_id)
        {
            import_or_report(&app, &view, &account_id, &left_id).await;
        }
    }
}

/// Follows a chat the user asked to continue. Returns its ID if Gemini did not open it.
fn check_pending(app: &AppHandle, view: &Webview, page: &PaneState) -> Option<String> {
    let state = app.state::<GeminiPane>();
    let mut chat = state.pending()?;

    if chat.awaiting_sign_in {
        if page.host.as_deref() == Some(GEMINI_HOST)
            && collect_gemini_cookies_from_webview(view).is_some()
            && let Ok(url) = chat_url(Some(&chat.external_id))
        {
            state.set_pending(Some(PendingChat::new(chat.external_id)));
            let _ = view.navigate(url);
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
        // The user has already moved on to another chat.
        state.set_pending(None);
        return None;
    }
    if !chat.is_rejected(page, chat.since.elapsed()) {
        return None;
    }

    let external_id = chat.external_id.clone();
    if collect_gemini_cookies_from_webview(view).is_some() {
        state.set_pending(None);
        emit(app, PaneEvent::ChatMissing { external_id: external_id.clone() });
    } else {
        chat.awaiting_sign_in = true;
        state.set_pending(Some(chat));
        emit(app, PaneEvent::SignInNeeded);
    }
    Some(external_id)
}

async fn import_or_report(app: &AppHandle, view: &Webview, account_id: &str, external_id: &str) {
    if let Err(err) = import_chat(app, view, account_id, external_id).await {
        warn!("Gemini chat auto-import failed: {err}");
        emit(app, PaneEvent::Error { message: format!("Чат Gemini не сохранён: {err}") });
    }
}

/// Stores the page's current cookies for the account, so sync also benefits from the sign-in.
/// Returns the cookie header, or `None` when signed out.
async fn remember_session(app: &AppHandle, view: &Webview, account_id: &str) -> Option<String> {
    let cookies = collect_gemini_cookies_from_webview(view)?;
    let local_cache_dir = app
        .state::<AppState>()
        .runtime
        .read()
        .await
        .local_cache_dir
        .clone();
    if let Err(err) =
        upsert_google_account_cookies(&local_cache_dir, account_id, None, &cookies, "webview", false)
    {
        warn!("Failed to store Gemini session: {err}");
        return Some(cookies);
    }
    let needs_label = load_google_accounts(&local_cache_dir)
        .accounts
        .iter()
        .any(|a| a.id == account_id && is_default_account_label(&a.label));
    if needs_label {
        spawn_resolve_account_email(
            local_cache_dir,
            account_id.to_string(),
            cookies.clone(),
            app.clone(),
        );
    }
    Some(cookies)
}

/// Waits for a running sync to finish: both write `chats/<id>.json`.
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

async fn import_chat(
    app: &AppHandle,
    view: &Webview,
    account_id: &str,
    external_id: &str,
) -> Result<ImportedChat, String> {
    let cookies = remember_session(app, view, account_id)
        .await
        .ok_or_else(|| "войдите в аккаунт Google".to_string())?;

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

    let import = fetch_and_store(&store, &cookies, account_id, &account_label, external_id).await?;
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
    // The chat payload has no title. A chat that was just used is on the first list page.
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
        // Never replace a good local copy with an unparsed response.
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

#[cfg(test)]
mod tests {
    use super::*;

    fn url(s: &str) -> Url {
        s.parse().expect("valid test URL")
    }

    #[test]
    fn extracts_chat_id_from_gemini_urls_only() {
        let id = Some("0123456789abcdef".to_string());
        for ok in [
            "https://gemini.google.com/app/0123456789abcdef",
            "https://gemini.google.com/app/0123456789abcdef?hl=ru",
            "https://gemini.google.com/u/1/app/0123456789abcdef",
            "https://gemini.google.com/gem/my-gem/0123456789abcdef",
        ] {
            assert_eq!(chat_id_from_url(&url(ok)), id, "{ok}");
        }
        for bad in [
            "https://gemini.google.com/app",
            "https://gemini.google.com/gem/0123456789abcdef",
            "https://gemini.google.com/app/..%2f..%2fetc",
            "https://gemini.google.com.evil.test/app/0123456789abcdef",
            "http://gemini.google.com/app/0123456789abcdef",
        ] {
            assert_eq!(chat_id_from_url(&url(bad)), None, "{bad}");
        }
    }

    #[test]
    fn builds_chat_urls_and_rejects_bad_ids() {
        assert_eq!(
            chat_url(Some("c_0123456789abcdef")).map(|u| u.to_string()),
            Ok("https://gemini.google.com/app/0123456789abcdef".to_string())
        );
        assert_eq!(
            chat_url(None).map(|u| u.to_string()),
            Ok("https://gemini.google.com/app".to_string())
        );
        assert!(chat_url(Some("../settings")).is_err());
    }

    #[test]
    fn skin_script_is_filled_in_and_skips_unsafe_decor() {
        let decor = PaneDecor {
            brain_dark: "data:image/svg+xml,AAAA".into(),
            brain_light: "data:image/svg+xml,\");}body{display:none}".into(),
        };
        assert_eq!(decor.to_css(), "html{--ct-brain-dark:url(\"data:image/svg+xml,AAAA\");}");
        assert!(!skin_script(&decor).contains("__CONNECTOME_"));
    }

    #[test]
    fn requested_chat_is_rejected_only_after_a_redirect_or_timeout() {
        let page = |host: &str, id: Option<&str>| PaneState {
            host: Some(host.into()),
            chat_id: id.map(Into::into),
        };
        let mut chat = PendingChat::new("0123456789abcdef".into());
        let start_page = page(GEMINI_HOST, None);
        // Right after the request the old start page may still be on screen.
        assert!(!chat.is_rejected(&start_page, Duration::ZERO));
        assert!(chat.is_rejected(&start_page, CHAT_OPEN_TIMEOUT * 2));
        chat.seen = true;
        assert!(chat.is_rejected(&start_page, Duration::ZERO));
        assert!(!chat.is_rejected(&page("accounts.google.com", None), CHAT_OPEN_TIMEOUT * 2));
        assert!(!chat.is_rejected(&page(GEMINI_HOST, Some("0123456789abcdef")), Duration::ZERO));
    }

    #[test]
    fn page_stays_hidden_while_it_loads() {
        let state = GeminiPane::default();
        assert!(!state.loads_too_long());
        state.ready.store(true, Ordering::Release);
        state.start_loading();
        assert!(!state.ready.load(Ordering::Acquire));
        assert!(!state.loads_too_long());
    }

    #[test]
    fn replaced_pane_is_no_longer_current() {
        let state = GeminiPane::default();
        let pane = |label: &str| OpenPane { label: label.into(), account_id: "acc_1".into() };
        state.set(Some(pane("gemini-pane-0")));
        assert!(state.is_current("gemini-pane-0"));
        state.set(Some(pane("gemini-pane-1")));
        assert!(!state.is_current("gemini-pane-0"));
    }
}
