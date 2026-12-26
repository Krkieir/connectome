//! Rust wrapper around `app.connectome.desktop.WebViewLoginPlugin`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use tauri::plugin::{self, PluginHandle, TauriPlugin};
use tauri::{AppHandle, Manager, Runtime};

const PLUGIN_NAME: &str = "webview-login";

struct AndroidLoginState<R: Runtime>(PluginHandle<R>);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginRequest {
    pub profile_name: String,
    pub title: String,
    pub start_url: String,
    pub cookie_urls: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub js_eval_host: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub js_eval_script: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_finish_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_finish_cookie: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LoginResult {
    #[serde(default)]
    pub cookies: BTreeMap<String, String>,
    #[serde(default)]
    pub eval_result: Option<String>,
    #[serde(default)]
    pub cancelled: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ClearProfileRequest<'a> {
    profile_name: &'a str,
}

pub fn plugin<R: Runtime>() -> TauriPlugin<R> {
    plugin::Builder::new(PLUGIN_NAME)
        .setup(|app, api| {
            let handle =
                api.register_android_plugin("app.connectome.desktop", "WebViewLoginPlugin")?;
            app.manage(AndroidLoginState(handle));
            Ok(())
        })
        .build()
}

pub async fn open_login<R: Runtime>(
    app: &AppHandle<R>,
    req: LoginRequest,
) -> Result<LoginResult, String> {
    let state = app
        .try_state::<AndroidLoginState<R>>()
        .ok_or_else(|| "Плагин входа WebView не инициализирован".to_string())?;
    let res = state
        .0
        .run_mobile_plugin_async::<LoginResult>("openLogin", req)
        .await
        .map_err(|e| e.to_string())?;
    if res.cancelled {
        return Ok(LoginResult {
            cancelled: true,
            ..Default::default()
        });
    }
    Ok(res)
}

pub async fn clear_profile<R: Runtime>(app: &AppHandle<R>, profile_name: &str) {
    let Some(state) = app.try_state::<AndroidLoginState<R>>() else {
        return;
    };
    let _ = state
        .0
        .run_mobile_plugin_async::<()>("clearProfile", ClearProfileRequest { profile_name })
        .await;
}

/// Parses `"name=value; name2=value2"` cookie headers from the selected URLs into a jar.
pub fn merge_cookie_jar(
    cookies_by_url: &BTreeMap<String, String>,
    urls: &[&str],
) -> BTreeMap<String, String> {
    let mut jar = BTreeMap::new();
    for url in urls {
        let Some(raw) = cookies_by_url.get(*url) else {
            continue;
        };
        for part in raw.split(';') {
            let trimmed = part.trim();
            if let Some((name, value)) = trimmed.split_once('=') {
                let k = name.trim();
                if !k.is_empty() {
                    jar.insert(k.to_string(), value.trim().to_string());
                }
            }
        }
    }
    jar
}

pub fn format_cookie_header(jar: &BTreeMap<String, String>) -> Option<String> {
    if jar.is_empty() {
        return None;
    }
    Some(
        jar.iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; "),
    )
}
