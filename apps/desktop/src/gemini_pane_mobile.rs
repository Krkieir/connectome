//! Mobile stub for the embedded desktop Gemini pane (`Window::add_child` is desktop-only).

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

const UNAVAILABLE_MSG: &str = "Встроенная панель Gemini пока недоступна на Android";

#[derive(Default)]
pub struct GeminiPane;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[allow(dead_code)]
pub struct ShapeBox {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    radius: i32,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[allow(dead_code)]
pub struct PaneBounds {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[derive(Debug, Default, Deserialize)]
#[allow(dead_code)]
pub struct PaneDecor {
    brain_dark: String,
    brain_light: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImportedChat {
    chat_id: String,
    changed: bool,
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn gemini_open(
    _external_id: Option<String>,
    _new_chat: bool,
    _account_id: Option<String>,
    _light: bool,
    _bounds: PaneBounds,
    _decor: PaneDecor,
    _app: AppHandle,
    _pane: State<'_, GeminiPane>,
) -> Result<(), String> {
    Err(UNAVAILABLE_MSG.to_string())
}

#[tauri::command]
pub async fn gemini_set_bounds(_bounds: PaneBounds, _app: AppHandle) -> Result<(), String> {
    Ok(())
}

#[tauri::command]
pub async fn gemini_set_covered(
    _covered: bool,
    _app: AppHandle,
    _pane: State<'_, GeminiPane>,
) -> Result<(), String> {
    Ok(())
}

#[tauri::command]
pub async fn gemini_set_holes(
    _holes: Vec<ShapeBox>,
    _app: AppHandle,
    _pane: State<'_, GeminiPane>,
) -> Result<(), String> {
    Ok(())
}

#[tauri::command]
pub async fn gemini_set_view(
    _original: bool,
    _show_nav: bool,
    _app: AppHandle,
    _pane: State<'_, GeminiPane>,
) -> Result<(), String> {
    Ok(())
}

#[tauri::command]
pub async fn set_window_theme(_light: bool, _app: AppHandle) -> Result<(), String> {
    Ok(())
}

#[tauri::command]
pub async fn gemini_leave(_app: AppHandle, _pane: State<'_, GeminiPane>) -> Result<(), String> {
    Ok(())
}

#[tauri::command]
pub async fn gemini_save(_app: AppHandle) -> Result<ImportedChat, String> {
    Err(UNAVAILABLE_MSG.to_string())
}

pub fn close_pane_of_account(_app: &AppHandle, _account_id: &str) {}

pub fn save_on_exit(_app: &AppHandle) {}
