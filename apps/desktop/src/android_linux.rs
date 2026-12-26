//! Rust wrapper around `app.connectome.desktop.LinuxRuntimePlugin`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use connectome_ai::ProotRuntime;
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
    proot_bin: String,
    loader_bin: String,
    loader32_bin: String,
    lib_dir: String,
    tmp_dir: String,
    rootfs_dir: String,
    host_cache_dir: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalRequest {
    pub title: String,
    pub command: String,
    pub cwd: String,
    pub env: BTreeMap<String, String>,
    pub bootstrap_first: bool,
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
            connectome_ai::init_proot_runtime(ProotRuntime {
                proot_bin: PathBuf::from(env.proot_bin),
                loader_bin: PathBuf::from(env.loader_bin),
                loader32_bin: PathBuf::from(env.loader32_bin),
                lib_dir: PathBuf::from(env.lib_dir),
                tmp_dir: PathBuf::from(env.tmp_dir),
                rootfs_dir: PathBuf::from(env.rootfs_dir),
                host_cache_dir: PathBuf::from(env.host_cache_dir),
            });
        }
        Err(err) => {
            warn!("Failed to initialize Android proot runtime env: {err}");
        }
    }
}

pub async fn open_terminal<R: Runtime>(
    app: &AppHandle<R>,
    req: TerminalRequest,
) -> Result<TerminalResult, String> {
    let state = app
        .try_state::<AndroidLinuxState<R>>()
        .ok_or_else(|| "Плагин Linux-окружения не инициализирован".to_string())?;
    state
        .0
        .run_mobile_plugin_async::<TerminalResult>("openTerminal", req)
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
