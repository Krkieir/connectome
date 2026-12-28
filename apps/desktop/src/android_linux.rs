//! Rust wrapper around `app.connectome.desktop.LinuxRuntimePlugin` (native Termux Bionic).

use std::collections::BTreeMap;
use std::path::PathBuf;

use connectome_ai::BionicRuntime;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tauri::plugin::{self, PluginHandle, TauriPlugin};
use tauri::{AppHandle, Manager, Runtime};
use tracing::warn;

const PLUGIN_NAME: &str = "linux-runtime";

struct AndroidLinuxState<R: Runtime>(PluginHandle<R>);

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NativeEnv {
    prefix_dir: String,
    home_dir: String,
    tmp_dir: String,
    host_files_dir: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalRequest {
    pub title: String,
    pub command: String,
    pub cwd: String,
    pub env: BTreeMap<String, String>,
    pub bootstrap_first: bool,
    pub wait_for_host: bool,
    pub install_base: bool,
    pub extra_packages: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalResult {
    pub ok: bool,
    pub exit_code: i32,
}

pub fn plugin<R: Runtime>() -> TauriPlugin<R> {
    plugin::Builder::new(PLUGIN_NAME)
        .setup(|app, api| {
            let handle =
                api.register_android_plugin("app.connectome.desktop", "LinuxRuntimePlugin")?;
            app.manage(AndroidLinuxState(handle));
            Ok(())
        })
        .build()
}

pub async fn init_runtime<R: Runtime>(app: &AppHandle<R>) {
    let Some(state) = app.try_state::<AndroidLinuxState<R>>() else {
        return;
    };
    match state
        .0
        .run_mobile_plugin_async::<NativeEnv>("getEnv", json!({}))
        .await
    {
        Ok(env) => {
            connectome_ai::init_bionic_runtime(BionicRuntime {
                prefix_dir: PathBuf::from(env.prefix_dir),
                home_dir: PathBuf::from(env.home_dir),
                tmp_dir: PathBuf::from(env.tmp_dir),
                host_files_dir: PathBuf::from(env.host_files_dir),
            });
        }
        Err(err) => {
            warn!("Failed to initialize Android Bionic runtime env: {err}");
        }
    }
}

pub async fn open_terminal<R: Runtime>(
    app: &AppHandle<R>,
    req: TerminalRequest,
) -> Result<TerminalResult, String> {
    let state = app
        .try_state::<AndroidLinuxState<R>>()
        .ok_or_else(|| "Плагин Bionic-окружения не инициализирован".to_string())?;
    if !req.wait_for_host {
        return state
            .0
            .run_mobile_plugin_async::<TerminalResult>("openTerminal", req)
            .await
            .map_err(|e| e.to_string());
    }

    // Hosted mode: open one terminal window, extract Termux bootstrap, install base
    // `.deb` packages via our pure-Rust installer, then execute `req.command`.
    let _ = state
        .0
        .run_mobile_plugin_async::<serde_json::Value>("openTerminal", req.clone())
        .await
        .map_err(|e| e.to_string())?;

    let rt = connectome_ai::bionic_runtime()
        .ok_or_else(|| "Локальное Bionic-окружение не инициализировано".to_string())?
        .clone();

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let log_app = app.clone();
    let log_task = tauri::async_runtime::spawn(async move {
        while let Some(line) = rx.recv().await {
            if let Some(st) = log_app.try_state::<AndroidLinuxState<R>>() {
                let _ = st
                    .0
                    .run_mobile_plugin_async::<()>("emitLog", json!({ "line": line }))
                    .await;
            }
        }
    });

    let install_res = async {
        if req.install_base {
            let tx_base = tx.clone();
            connectome_ai::install_base_packages(&rt, move |line| {
                let _ = tx_base.send(line);
            })
            .await?;
        }
        if !req.extra_packages.is_empty() {
            let refs: Vec<&str> = req.extra_packages.iter().map(String::as_str).collect();
            let tx_extra = tx.clone();
            let _ = tx_extra.send(format!(
                "\nУстановка Termux-пакетов: {}...",
                refs.join(", ")
            ));
            connectome_ai::install_packages(&rt, &refs, false, move |line| {
                let _ = tx_extra.send(line);
            })
            .await?;
        }
        connectome_ai::fixup_installed_scripts();
        Ok::<(), String>(())
    }
    .await;
    drop(tx);
    let _ = log_task.await;

    if let Err(err) = install_res {
        let _ = state
            .0
            .run_mobile_plugin_async::<()>("failTerminal", json!({ "error": err }))
            .await;
        return Err(err);
    }

    state
        .0
        .run_mobile_plugin_async::<TerminalResult>(
            "execInTerminal",
            json!({
                "command": req.command,
                "cwd": req.cwd,
                "env": req.env,
            }),
        )
        .await
        .map_err(|e| e.to_string())
}

pub struct ForegroundGuard<R: Runtime> {
    app: AppHandle<R>,
}

impl<R: Runtime> ForegroundGuard<R> {
    pub async fn start(app: &AppHandle<R>, text: &str) -> Self {
        if let Some(state) = app.try_state::<AndroidLinuxState<R>>() {
            let _ = state
                .0
                .run_mobile_plugin_async::<()>(
                    "setForegroundActive",
                    json!({ "active": true, "text": text }),
                )
                .await;
        }
        Self { app: app.clone() }
    }
}

impl<R: Runtime> Drop for ForegroundGuard<R> {
    fn drop(&mut self) {
        let app = self.app.clone();
        tauri::async_runtime::spawn(async move {
            if let Some(state) = app.try_state::<AndroidLinuxState<R>>() {
                let _ = state
                    .0
                    .run_mobile_plugin_async::<()>(
                        "setForegroundActive",
                        json!({ "active": false }),
                    )
                    .await;
            }
        });
    }
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncNotificationPayload {
    pub active: bool,
    pub title: String,
    pub text: String,
    pub badge: String,
    pub stage_label: String,
    pub lines: Vec<String>,
    pub progress: usize,
    pub max: usize,
    pub indeterminate: bool,
    pub stages: Vec<String>,
    pub stage_weights: Vec<usize>,
    pub stage_index: usize,
}

pub async fn update_sync_notification<R: Runtime>(
    app: &AppHandle<R>,
    payload: SyncNotificationPayload,
) {
    let Some(state) = app.try_state::<AndroidLinuxState<R>>() else {
        return;
    };
    let _ = state
        .0
        .run_mobile_plugin_async::<()>("updateSyncNotification", payload)
        .await;
}

pub async fn show_sync_result<R: Runtime>(
    app: &AppHandle<R>,
    id: i32,
    title: &str,
    text: &str,
    is_error: bool,
) {
    let Some(state) = app.try_state::<AndroidLinuxState<R>>() else {
        return;
    };
    let _ = state
        .0
        .run_mobile_plugin_async::<()>(
            "showSyncResult",
            json!({
                "id": id,
                "title": title,
                "text": text,
                "isError": is_error,
            }),
        )
        .await;
}
