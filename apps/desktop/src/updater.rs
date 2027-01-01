//! In-app GitHub release checker and self-updater (Android APK, Windows zip, and Linux tar.gz).

use std::time::Duration;

use serde::{Deserialize, Serialize};
#[cfg(any(target_os = "android", target_os = "windows", target_os = "linux"))]
use sha2::{Digest, Sha256};
#[cfg(any(target_os = "android", target_os = "windows", target_os = "linux"))]
use tauri::{Emitter, Manager};
use tauri::{AppHandle, Runtime};

const RELEASES_API_URL: &str =
    "https://api.github.com/repos/Krkieir/connectome/releases?per_page=20";
const LATEST_RELEASE_API_URL: &str =
    "https://api.github.com/repos/Krkieir/connectome/releases/latest";
const RELEASES_URL: &str = "https://github.com/Krkieir/connectome/releases";
const ALLOWED_RELEASE_URL_PREFIX: &str = "https://github.com/Krkieir/connectome/";
#[cfg(any(target_os = "android", target_os = "windows", target_os = "linux"))]
const UPDATE_PROGRESS_EVENT: &str = "app-update-progress";

#[cfg(target_os = "android")]
const PLUGIN_NAME: &str = "app-update";

#[cfg(target_os = "android")]
struct AppUpdateState<R: Runtime>(tauri::plugin::PluginHandle<R>);

#[cfg(target_os = "android")]
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AndroidVersionInfo {
    version_name: String,
}

#[cfg(target_os = "android")]
pub fn plugin<R: Runtime>() -> tauri::plugin::TauriPlugin<R> {
    tauri::plugin::Builder::new(PLUGIN_NAME)
        .setup(|app, api| {
            let handle =
                api.register_android_plugin("app.connectome.desktop", "AppUpdatePlugin")?;
            app.manage(AppUpdateState(handle));
            Ok(())
        })
        .build()
}

#[derive(Debug, Clone, Serialize)]
pub struct AppUpdateInfo {
    pub current_version: String,
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub is_prerelease: bool,
    pub release_url: String,
    pub release_notes: String,
    pub apk_url: Option<String>,
    pub apk_name: Option<String>,
    pub apk_size_bytes: Option<u64>,
    pub apk_sha256: Option<String>,
    pub can_install: bool,
    pub install_kind: Option<String>,
    pub supported: bool,
}

#[cfg(any(target_os = "android", target_os = "windows", target_os = "linux"))]
#[derive(Debug, Clone, Serialize)]
pub struct AppUpdateProgress {
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub percent: Option<u8>,
}

#[derive(Debug, Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Debug, Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: Option<u64>,
    #[serde(default)]
    digest: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedVersion {
    core: Vec<u64>,
    prerelease: Option<Vec<u64>>,
}

/// Parses `"v0.2.1-android.10"` -> `([0, 2, 1], Some([10]))`, `"0.2.0"` -> `([0, 2, 0], None)`.
fn parse_version(raw: &str) -> ParsedVersion {
    let trimmed = raw.trim().trim_start_matches('v').trim_start_matches('V');
    let (core_str, pre_str) = match trimmed.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (trimmed, None),
    };
    let core: Vec<u64> = core_str
        .split('.')
        .filter_map(|part| part.trim().parse::<u64>().ok())
        .collect();
    let prerelease = pre_str.and_then(|p| {
        let nums: Vec<u64> = p
            .split(['.', '-', '_'])
            .filter_map(|part| part.trim().parse::<u64>().ok())
            .collect();
        if nums.is_empty() {
            None
        } else {
            Some(nums)
        }
    });
    ParsedVersion { core, prerelease }
}

fn compare_num_slices(a: &[u64], b: &[u64]) -> std::cmp::Ordering {
    let len = a.len().max(b.len());
    for i in 0..len {
        let av = a.get(i).copied().unwrap_or(0);
        let bv = b.get(i).copied().unwrap_or(0);
        let ord = av.cmp(&bv);
        if ord != std::cmp::Ordering::Equal {
            return ord;
        }
    }
    std::cmp::Ordering::Equal
}

fn is_newer_version(latest: &str, current: &str) -> bool {
    let a = parse_version(latest);
    let b = parse_version(current);
    match compare_num_slices(&a.core, &b.core) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => match (&a.prerelease, &b.prerelease) {
            // Stable release beats pre-release of the same core version.
            (None, Some(_)) => true,
            (Some(_), None) => false,
            (None, None) => false,
            (Some(ap), Some(bp)) => compare_num_slices(ap, bp) == std::cmp::Ordering::Greater,
        },
    }
}

fn is_allowed_apk_url(url: &str) -> bool {
    url.starts_with("https://github.com/Krkieir/connectome/releases/download/")
        || url.starts_with("https://objects.githubusercontent.com/")
        || url.starts_with("https://release-assets.githubusercontent.com/")
}

fn extract_sha256_digest(asset: &GhAsset) -> Option<String> {
    let raw = asset.digest.as_deref()?.trim();
    let hex = raw.strip_prefix("sha256:").unwrap_or(raw).trim();
    if hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(hex.to_ascii_lowercase())
    } else {
        None
    }
}

fn select_apk_asset(assets: &[GhAsset]) -> Option<&GhAsset> {
    let mut best: Option<&GhAsset> = None;
    for asset in assets {
        let lower = asset.name.to_ascii_lowercase();
        if !lower.ends_with(".apk") || lower.contains("fdroid") {
            continue;
        }
        if lower.contains("arm64") || lower.contains("aarch64") {
            return Some(asset);
        }
        if best.is_none() {
            best = Some(asset);
        }
    }
    best
}

fn select_windows_asset(assets: &[GhAsset]) -> Option<&GhAsset> {
    let mut best: Option<&GhAsset> = None;
    for asset in assets {
        let lower = asset.name.to_ascii_lowercase();
        if !lower.ends_with(".zip") {
            continue;
        }
        let is_win = lower.contains("windows") || lower.contains("win64");
        if !is_win {
            continue;
        }
        if lower.contains("x86_64") || lower.contains("amd64") || lower.contains("x64") {
            return Some(asset);
        }
        if best.is_none() {
            best = Some(asset);
        }
    }
    best
}

fn select_linux_asset(assets: &[GhAsset]) -> Option<&GhAsset> {
    let want_arm64 = cfg!(target_arch = "aarch64");
    for asset in assets {
        let lower = asset.name.to_ascii_lowercase();
        if !(lower.ends_with(".tar.gz") || lower.ends_with(".tgz")) || !lower.contains("linux") {
            continue;
        }
        let is_arm64 = lower.contains("aarch64") || lower.contains("arm64");
        let is_x64 = lower.contains("x86_64") || lower.contains("amd64") || lower.contains("x64");
        if (want_arm64 && is_arm64) || (!want_arm64 && is_x64) {
            return Some(asset);
        }
    }
    None
}

#[cfg(any(target_os = "linux", test))]
fn find_linux_bundle_dir(extracted_dir: &std::path::Path) -> Option<std::path::PathBuf> {
    if extracted_dir.join("connectome-desktop").is_file() {
        return Some(extracted_dir.to_path_buf());
    }
    let entries = std::fs::read_dir(extracted_dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() && path.join("connectome-desktop").is_file() {
            return Some(path);
        }
    }
    None
}

#[cfg(any(target_os = "windows", test))]
fn find_windows_bundle_dir(extracted_dir: &std::path::Path) -> Option<std::path::PathBuf> {
    if extracted_dir.join("connectome-desktop.exe").is_file() {
        return Some(extracted_dir.to_path_buf());
    }
    let entries = std::fs::read_dir(extracted_dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() && path.join("connectome-desktop.exe").is_file() {
            return Some(path);
        }
    }
    None
}

fn parse_sha256_text(text: &str) -> Option<String> {
    let token = text.split_whitespace().next()?.trim();
    if token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(token.to_ascii_lowercase())
    } else {
        None
    }
}

fn http_client(timeout_secs: u64) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .user_agent("Connectome-App")
        .build()
        .map_err(|e| format!("Не удалось создать HTTP-клиент: {e}"))
}

async fn resolve_current_version<R: Runtime>(app: &AppHandle<R>) -> String {
    #[cfg(target_os = "android")]
    {
        if let Some(state) = app.try_state::<AppUpdateState<R>>()
            && let Ok(info) = state
                .0
                .run_mobile_plugin_async::<AndroidVersionInfo>(
                    "getVersionInfo",
                    serde_json::json!({}),
                )
                .await
            && !info.version_name.trim().is_empty()
        {
            return info.version_name.trim().to_string();
        }
    }
    let _ = app;
    env!("CARGO_PKG_VERSION").to_string()
}

#[tauri::command]
pub async fn get_app_version(app: AppHandle) -> Result<String, String> {
    Ok(resolve_current_version(&app).await)
}

#[tauri::command]
pub async fn check_app_update(app: AppHandle) -> Result<AppUpdateInfo, String> {
    let current = resolve_current_version(&app).await;
    let client = http_client(15)?;
    let is_android = cfg!(target_os = "android");

    let release: Option<GhRelease> = if is_android {
        let resp = client
            .get(RELEASES_API_URL)
            .header("Accept", "application/vnd.github+json")
            .send()
            .await
            .map_err(|e| format!("Не удалось проверить обновления: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("GitHub вернул HTTP {}", resp.status().as_u16()));
        }
        let releases: Vec<GhRelease> = resp
            .json()
            .await
            .map_err(|e| format!("Не удалось прочитать ответ GitHub: {e}"))?;
        // Pick the newest non-draft release (including Android pre-releases) that ships an APK.
        releases
            .into_iter()
            .filter(|r| !r.draft && select_apk_asset(&r.assets).is_some())
            .max_by(|a, b| {
                if is_newer_version(&a.tag_name, &b.tag_name) {
                    std::cmp::Ordering::Greater
                } else if is_newer_version(&b.tag_name, &a.tag_name) {
                    std::cmp::Ordering::Less
                } else {
                    std::cmp::Ordering::Equal
                }
            })
    } else {
        let resp = client
            .get(LATEST_RELEASE_API_URL)
            .header("Accept", "application/vnd.github+json")
            .send()
            .await
            .map_err(|e| format!("Не удалось проверить обновления: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("GitHub вернул HTTP {}", resp.status().as_u16()));
        }
        let rel: GhRelease = resp
            .json()
            .await
            .map_err(|e| format!("Не удалось прочитать ответ GitHub: {e}"))?;
        if rel.draft { None } else { Some(rel) }
    };

    let Some(rel) = release else {
        return Ok(AppUpdateInfo {
            current_version: current,
            latest_version: None,
            update_available: false,
            is_prerelease: false,
            release_url: RELEASES_URL.to_string(),
            release_notes: String::new(),
            apk_url: None,
            apk_name: None,
            apk_size_bytes: None,
            apk_sha256: None,
            can_install: false,
            install_kind: None,
            supported: true,
        });
    };

    let latest = rel.tag_name.trim().trim_start_matches('v').to_string();
    let available = is_newer_version(&latest, &current);
    let release_url = if rel.html_url.trim().is_empty() {
        RELEASES_URL.to_string()
    } else {
        rel.html_url.trim().to_string()
    };
    let (target_asset, install_kind) = if is_android {
        (select_apk_asset(&rel.assets), Some("apk"))
    } else if cfg!(target_os = "windows") {
        (select_windows_asset(&rel.assets), Some("windows_zip"))
    } else if cfg!(target_os = "linux") {
        (select_linux_asset(&rel.assets), Some("linux_tar"))
    } else {
        (None, None)
    };
    let can_install = target_asset.is_some() && install_kind.is_some();
    let mut asset_sha256 = target_asset.and_then(extract_sha256_digest);
    if asset_sha256.is_none()
        && let Some(asset) = target_asset
    {
        let sidecar_name = format!("{}.sha256", asset.name);
        if let Some(sidecar) = rel.assets.iter().find(|a| a.name == sidecar_name)
            && is_allowed_apk_url(&sidecar.browser_download_url)
            && let Ok(r) = client.get(&sidecar.browser_download_url).send().await
            && r.status().is_success()
            && let Ok(txt) = r.text().await
        {
            asset_sha256 = parse_sha256_text(&txt);
        }
    }

    Ok(AppUpdateInfo {
        current_version: current,
        latest_version: Some(latest),
        update_available: available,
        is_prerelease: rel.prerelease,
        release_url,
        release_notes: rel.body.unwrap_or_default().trim().to_string(),
        apk_url: target_asset.map(|a| a.browser_download_url.clone()),
        apk_name: target_asset.map(|a| a.name.clone()),
        apk_size_bytes: target_asset.and_then(|a| a.size),
        apk_sha256: asset_sha256,
        can_install,
        install_kind: if can_install {
            install_kind.map(str::to_string)
        } else {
            None
        },
        supported: true,
    })
}

#[cfg(any(target_os = "android", target_os = "windows", target_os = "linux"))]
async fn download_verified_asset(
    app: &AppHandle,
    url: &str,
    expected_sha256: Option<String>,
    dest_filename: &str,
) -> Result<(std::path::PathBuf, std::path::PathBuf), String> {
    use tokio::io::AsyncWriteExt;

    let trimmed_url = url.trim();
    if !is_allowed_apk_url(trimmed_url) {
        return Err("Недопустимый URL загрузки обновления".to_string());
    }

    let cache_dir = app
        .path()
        .app_cache_dir()
        .map_err(|e| format!("Не удалось получить папку кэша: {e}"))?;
    let update_dir = cache_dir.join("update");
    let _ = tokio::fs::remove_dir_all(&update_dir).await;
    tokio::fs::create_dir_all(&update_dir)
        .await
        .map_err(|e| format!("Не удалось создать папку обновления: {e}"))?;

    let part_path = update_dir.join(format!("{dest_filename}.part"));
    let final_path = update_dir.join(dest_filename);

    let client = http_client(300)?;
    let mut resp = client
        .get(trimmed_url)
        .send()
        .await
        .map_err(|e| format!("Не удалось скачать обновление: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "Ошибка загрузки обновления: HTTP {}",
            resp.status().as_u16()
        ));
    }

    let total = resp.content_length();
    let mut file = tokio::fs::File::create(&part_path)
        .await
        .map_err(|e| format!("Не удалось создать файл обновления: {e}"))?;
    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;
    let mut last_percent: Option<u8> = None;
    let mut last_emit_bytes: u64 = 0;

    let _ = app.emit(
        UPDATE_PROGRESS_EVENT,
        AppUpdateProgress {
            downloaded_bytes: 0,
            total_bytes: total,
            percent: total.map(|_| 0),
        },
    );

    let write_result: Result<(), String> = async {
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| format!("Обрыв загрузки обновления: {e}"))?
        {
            file.write_all(&chunk)
                .await
                .map_err(|e| format!("Ошибка записи файла обновления: {e}"))?;
            hasher.update(&chunk);
            downloaded += chunk.len() as u64;

            let percent = total
                .filter(|t| *t > 0)
                .map(|t| ((downloaded.saturating_mul(100)) / t).min(100) as u8);
            let should_emit = match (percent, last_percent) {
                (Some(p), Some(lp)) => p != lp,
                (Some(_), None) => true,
                (None, _) => downloaded.saturating_sub(last_emit_bytes) >= 256 * 1024,
            };
            if should_emit {
                last_percent = percent;
                last_emit_bytes = downloaded;
                let _ = app.emit(
                    UPDATE_PROGRESS_EVENT,
                    AppUpdateProgress {
                        downloaded_bytes: downloaded,
                        total_bytes: total,
                        percent,
                    },
                );
            }
        }
        file.flush()
            .await
            .map_err(|e| format!("Ошибка сброса буфера файла обновления: {e}"))?;
        Ok(())
    }
    .await;

    drop(file);
    if let Err(err) = write_result {
        let _ = tokio::fs::remove_file(&part_path).await;
        return Err(err);
    }

    let actual_hex = hex::encode(hasher.finalize());
    if let Some(expected_raw) = expected_sha256 {
        let expected = expected_raw.trim().to_ascii_lowercase();
        if expected.len() == 64 && actual_hex != expected {
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(format!(
                "Контрольная сумма файла не совпала (ожидалось {expected}, получено {actual_hex})"
            ));
        }
    }

    tokio::fs::rename(&part_path, &final_path)
        .await
        .map_err(|e| format!("Не удалось сохранить файл обновления: {e}"))?;

    let _ = app.emit(
        UPDATE_PROGRESS_EVENT,
        AppUpdateProgress {
            downloaded_bytes: downloaded,
            total_bytes: total.or(Some(downloaded)),
            percent: Some(100),
        },
    );

    Ok((update_dir, final_path))
}

#[tauri::command]
pub async fn download_and_install_update(
    app: AppHandle,
    apk_url: String,
    apk_sha256: Option<String>,
) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        let (_update_dir, apk_path) =
            download_verified_asset(&app, &apk_url, apk_sha256, "connectome-update.apk").await?;
        let state = app
            .try_state::<AppUpdateState<tauri::Wry>>()
            .ok_or_else(|| "Плагин обновлений не инициализирован".to_string())?;
        return state
            .0
            .run_mobile_plugin_async::<()>(
                "installApk",
                serde_json::json!({ "path": apk_path.to_string_lossy() }),
            )
            .await
            .map_err(|e| e.to_string());
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let current_exe = std::env::current_exe()
            .map_err(|e| format!("Не удалось определить путь к программе: {e}"))?;
        let install_dir = current_exe
            .parent()
            .ok_or_else(|| "Не удалось определить папку установки".to_string())?
            .to_path_buf();

        // Fail fast before downloading if the install directory is read-only (e.g. Program Files).
        let probe_path = install_dir.join(format!(".connectome-write-probe-{}", std::process::id()));
        if let Err(err) = std::fs::write(&probe_path, b"ok") {
            return Err(format!(
                "Нет прав на запись в папку программы ({}): {err}. Откройте страницу релиза и обновите вручную.",
                install_dir.display()
            ));
        }
        let _ = std::fs::remove_file(&probe_path);

        let (update_dir, zip_path) =
            download_verified_asset(&app, &apk_url, apk_sha256, "connectome-windows-update.zip")
                .await?;

        let extracted_dir = update_dir.join("extracted");
        let extract_script = update_dir.join("extract-update.ps1");
        tokio::fs::write(
            &extract_script,
            "param([string]$ZipPath,[string]$DestDir)\n$ErrorActionPreference='Stop'\nExpand-Archive -LiteralPath $ZipPath -DestinationPath $DestDir -Force\n",
        )
        .await
        .map_err(|e| format!("Не удалось подготовить скрипт распаковки: {e}"))?;

        let zip_arg = zip_path.clone();
        let ext_arg = extracted_dir.clone();
        let extract_script_arg = extract_script.clone();
        let bundle_dir = tokio::task::spawn_blocking(move || -> Result<std::path::PathBuf, String> {
            let _ = std::fs::remove_dir_all(&ext_arg);
            std::fs::create_dir_all(&ext_arg)
                .map_err(|e| format!("Не удалось создать папку распаковки: {e}"))?;
            let status = std::process::Command::new("powershell.exe")
                .creation_flags(CREATE_NO_WINDOW)
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-ExecutionPolicy",
                    "Bypass",
                    "-File",
                ])
                .arg(&extract_script_arg)
                .arg("-ZipPath")
                .arg(&zip_arg)
                .arg("-DestDir")
                .arg(&ext_arg)
                .status()
                .map_err(|e| format!("Не удалось запустить PowerShell для распаковки: {e}"))?;
            if !status.success() {
                return Err("Не удалось распаковать архив обновления".to_string());
            }
            find_windows_bundle_dir(&ext_arg)
                .ok_or_else(|| "В архиве обновления не найден connectome-desktop.exe".to_string())
        })
        .await
        .map_err(|e| e.to_string())??;

        let script_path = update_dir.join("apply-update.ps1");
        let script = r#"param(
  [int]$OldPid,
  [string]$SourceDir,
  [string]$InstallDir,
  [string]$TargetExe,
  [string]$CleanupDir
)
$ErrorActionPreference = "Stop"
try {
  $proc = Get-Process -Id $OldPid -ErrorAction SilentlyContinue
  if ($proc) {
    $null = $proc.WaitForExit(30000)
  }
} catch {}
Start-Sleep -Milliseconds 300
$items = Get-ChildItem -LiteralPath $SourceDir -Force
foreach ($item in $items) {
  $dest = Join-Path $InstallDir $item.Name
  for ($attempt = 1; $attempt -le 12; $attempt++) {
    try {
      Copy-Item -LiteralPath $item.FullName -Destination $dest -Recurse -Force
      break
    } catch {
      if ($attempt -eq 12) { throw }
      Start-Sleep -Milliseconds 400
    }
  }
}
if (Test-Path -LiteralPath $TargetExe) {
  Start-Process -FilePath $TargetExe -WorkingDirectory $InstallDir
}
try {
  Remove-Item -LiteralPath $CleanupDir -Recurse -Force -ErrorAction SilentlyContinue
} catch {}
"#;
        tokio::fs::write(&script_path, script)
            .await
            .map_err(|e| format!("Не удалось подготовить скрипт обновления: {e}"))?;

        let target_exe = install_dir.join("connectome-desktop.exe");
        let pid_str = std::process::id().to_string();
        std::process::Command::new("powershell.exe")
            .creation_flags(CREATE_NO_WINDOW)
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-WindowStyle",
                "Hidden",
                "-File",
            ])
            .arg(&script_path)
            .args(["-OldPid", &pid_str, "-SourceDir"])
            .arg(&bundle_dir)
            .arg("-InstallDir")
            .arg(&install_dir)
            .arg("-TargetExe")
            .arg(&target_exe)
            .arg("-CleanupDir")
            .arg(&update_dir)
            .spawn()
            .map_err(|e| format!("Не удалось запустить установщик обновления: {e}"))?;

        let exit_app = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(200)).await;
            exit_app.exit(0);
        });

        Ok(())
    }

    #[cfg(target_os = "linux")]
    {
        use std::process::Stdio;

        let current_exe = std::env::current_exe()
            .map_err(|e| format!("Не удалось определить путь к программе: {e}"))?;
        let install_dir = current_exe
            .parent()
            .ok_or_else(|| "Не удалось определить папку установки".to_string())?
            .to_path_buf();

        let probe_path = install_dir.join(format!(".connectome-write-probe-{}", std::process::id()));
        if let Err(err) = std::fs::write(&probe_path, b"ok") {
            return Err(format!(
                "Нет прав на запись в папку программы ({}): {err}. Откройте страницу релиза и обновите вручную.",
                install_dir.display()
            ));
        }
        let _ = std::fs::remove_file(&probe_path);

        let (update_dir, tar_path) =
            download_verified_asset(&app, &apk_url, apk_sha256, "connectome-linux-update.tar.gz")
                .await?;

        let extracted_dir = update_dir.join("extracted");
        let tar_arg = tar_path.clone();
        let ext_arg = extracted_dir.clone();
        let bundle_dir = tokio::task::spawn_blocking(move || -> Result<std::path::PathBuf, String> {
            let _ = std::fs::remove_dir_all(&ext_arg);
            std::fs::create_dir_all(&ext_arg)
                .map_err(|e| format!("Не удалось создать папку распаковки: {e}"))?;
            let status = std::process::Command::new("tar")
                .args(["-xzf"])
                .arg(&tar_arg)
                .arg("-C")
                .arg(&ext_arg)
                .status()
                .map_err(|e| format!("Не удалось запустить tar для распаковки: {e}"))?;
            if !status.success() {
                return Err("Не удалось распаковать архив обновления".to_string());
            }
            find_linux_bundle_dir(&ext_arg)
                .ok_or_else(|| "В архиве обновления не найден connectome-desktop".to_string())
        })
        .await
        .map_err(|e| e.to_string())??;

        let script_path = update_dir.join("apply-update.sh");
        let script = r#"#!/bin/sh
set -eu
OLD_PID="$1"
SOURCE_DIR="$2"
INSTALL_DIR="$3"
TARGET_EXE="$4"
CLEANUP_DIR="$5"

i=0
while kill -0 "$OLD_PID" 2>/dev/null && [ "$i" -lt 150 ]; do
  sleep 0.2
  i=$((i + 1))
done
sleep 0.2

for item in "$SOURCE_DIR"/*; do
  [ -e "$item" ] || continue
  name="$(basename "$item")"
  dest="$INSTALL_DIR/$name"
  tmp="$INSTALL_DIR/.${name}.update-tmp"
  cp -rf "$item" "$tmp"
  mv -f "$tmp" "$dest"
done

for bin in connectome-desktop connectome-server connectome-mcp; do
  if [ -f "$INSTALL_DIR/$bin" ]; then
    chmod +x "$INSTALL_DIR/$bin" || true
  fi
done

if [ -x "$TARGET_EXE" ]; then
  (cd "$INSTALL_DIR" && nohup "$TARGET_EXE" >/dev/null 2>&1 &)
fi
rm -rf "$CLEANUP_DIR" || true
"#;
        tokio::fs::write(&script_path, script)
            .await
            .map_err(|e| format!("Не удалось подготовить скрипт обновления: {e}"))?;

        let target_exe = install_dir.join("connectome-desktop");
        let pid_str = std::process::id().to_string();
        std::process::Command::new("/bin/sh")
            .arg(&script_path)
            .arg(&pid_str)
            .arg(&bundle_dir)
            .arg(&install_dir)
            .arg(&target_exe)
            .arg(&update_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Не удалось запустить установщик обновления: {e}"))?;

        let exit_app = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(200)).await;
            exit_app.exit(0);
        });

        Ok(())
    }

    #[cfg(not(any(target_os = "android", target_os = "windows", target_os = "linux")))]
    {
        let _ = (app, apk_url, apk_sha256);
        return Err(
            "Автоустановка обновлений поддерживается на Android, Windows и Linux".to_string(),
        );
    }
}

#[tauri::command]
pub async fn open_release_url(app: AppHandle, url: String) -> Result<(), String> {
    let trimmed = url.trim();
    if !trimmed.starts_with(ALLOWED_RELEASE_URL_PREFIX) {
        return Err("Недопустимый URL релиза".to_string());
    }

    #[cfg(target_os = "android")]
    {
        let state = app
            .try_state::<AppUpdateState<tauri::Wry>>()
            .ok_or_else(|| "Плагин обновлений не инициализирован".to_string())?;
        return state
            .0
            .run_mobile_plugin_async::<()>("openUrl", serde_json::json!({ "url": trimmed }))
            .await
            .map_err(|e| e.to_string());
    }

    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        #[cfg(target_os = "windows")]
        let res = std::process::Command::new("cmd")
            .args(["/C", "start", "", trimmed])
            .spawn();
        #[cfg(target_os = "macos")]
        let res = std::process::Command::new("open").arg(trimmed).spawn();
        #[cfg(all(unix, not(target_os = "macos")))]
        let res = std::process::Command::new("xdg-open").arg(trimmed).spawn();
        res.map(|_| ())
            .map_err(|e| format!("Не удалось открыть ссылку: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_and_android_prereleases() {
        assert!(is_newer_version("0.2.1-android.9", "0.2.0"));
        assert!(is_newer_version("0.2.1-android.10", "0.2.1-android.9"));
        assert!(is_newer_version("v0.2.1-android.10", "0.2.1-android.9"));
        assert!(is_newer_version("0.2.1", "0.2.1-android.10"));
        assert!(is_newer_version("0.2.2-android.1", "0.2.1"));
        assert!(!is_newer_version("0.2.1-android.9", "0.2.1-android.9"));
        assert!(!is_newer_version("0.2.1-android.9", "0.2.1-android.10"));
        assert!(!is_newer_version("0.2.1-android.9", "0.2.1"));
        assert!(!is_newer_version("0.2.0", "0.2.1-android.1"));
    }

    #[test]
    fn picks_arm64_apk_and_skips_fdroid() {
        let assets = vec![
            GhAsset {
                name: "connectome-fdroid.apk".into(),
                browser_download_url: "https://github.com/Krkieir/connectome/releases/download/v1/fdroid.apk".into(),
                size: Some(1),
                digest: None,
            },
            GhAsset {
                name: "connectome-v0.2.1-android.9-arm64-v8a.apk.sha256".into(),
                browser_download_url: "https://github.com/Krkieir/connectome/releases/download/v1/app.sha256".into(),
                size: Some(107),
                digest: None,
            },
            GhAsset {
                name: "connectome-v0.2.1-android.9-arm64-v8a.apk".into(),
                browser_download_url: "https://github.com/Krkieir/connectome/releases/download/v1/app.apk".into(),
                size: Some(38_451_525),
                digest: Some("sha256:3df5ee78b07e0343bbe8e40681126e82b8f7fc6958d51974fa7a62c913f443c3".into()),
            },
        ];
        let picked = select_apk_asset(&assets).expect("should pick arm64 apk");
        assert_eq!(picked.name, "connectome-v0.2.1-android.9-arm64-v8a.apk");
        assert_eq!(
            extract_sha256_digest(picked).as_deref(),
            Some("3df5ee78b07e0343bbe8e40681126e82b8f7fc6958d51974fa7a62c913f443c3")
        );
    }

    #[test]
    fn picks_windows_x86_64_zip_asset() {
        let assets = vec![
            GhAsset {
                name: "connectome-v0.2.0-windows-x86_64.zip.sha256".into(),
                browser_download_url: "https://github.com/Krkieir/connectome/releases/download/v0.2.0/app.zip.sha256".into(),
                size: Some(104),
                digest: None,
            },
            GhAsset {
                name: "connectome-v0.2.0-windows-x86_64.zip".into(),
                browser_download_url: "https://github.com/Krkieir/connectome/releases/download/v0.2.0/app.zip".into(),
                size: Some(25_368_472),
                digest: Some("sha256:b5e9a3fb44760fe16cd956f16b5762e805f11b5b18c40469829c292386b84981".into()),
            },
        ];
        let picked = select_windows_asset(&assets).expect("should pick windows zip");
        assert_eq!(picked.name, "connectome-v0.2.0-windows-x86_64.zip");
        assert_eq!(
            extract_sha256_digest(picked).as_deref(),
            Some("b5e9a3fb44760fe16cd956f16b5762e805f11b5b18c40469829c292386b84981")
        );
    }

    #[test]
    fn finds_windows_bundle_dir_flat_and_nested() {
        let root = std::env::temp_dir().join(format!("connectome-upd-test-{}", std::process::id()));
        let nested = root.join("connectome-v0.2.1-windows-x86_64");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&nested).expect("mkdir nested");
        assert!(find_windows_bundle_dir(&root).is_none());
        std::fs::write(nested.join("connectome-desktop.exe"), b"stub").expect("write stub");
        assert_eq!(find_windows_bundle_dir(&root), Some(nested));
        std::fs::write(root.join("connectome-desktop.exe"), b"stub").expect("write flat");
        assert_eq!(find_windows_bundle_dir(&root), Some(root.clone()));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn picks_linux_tar_asset() {
        let assets = vec![
            GhAsset {
                name: "connectome-v0.3.1-linux-x86_64.tar.gz.sha256".into(),
                browser_download_url: "https://github.com/Krkieir/connectome/releases/download/v0.3.1/app.tar.gz.sha256".into(),
                size: Some(108),
                digest: None,
            },
            GhAsset {
                name: "connectome-v0.3.1-linux-x86_64.tar.gz".into(),
                browser_download_url: "https://github.com/Krkieir/connectome/releases/download/v0.3.1/app.tar.gz".into(),
                size: Some(26_000_000),
                digest: None,
            },
            GhAsset {
                name: "connectome-v0.3.1-macos-arm64.tar.gz".into(),
                browser_download_url: "https://github.com/Krkieir/connectome/releases/download/v0.3.1/mac.tar.gz".into(),
                size: Some(24_000_000),
                digest: None,
            },
        ];
        if cfg!(target_arch = "aarch64") {
            assert!(select_linux_asset(&assets).is_none());
        } else {
            let picked = select_linux_asset(&assets).expect("should pick linux x86_64 tar.gz");
            assert_eq!(picked.name, "connectome-v0.3.1-linux-x86_64.tar.gz");
        }
    }

    #[test]
    fn finds_linux_bundle_dir_flat_and_nested() {
        let root = std::env::temp_dir().join(format!("connectome-upd-lin-test-{}", std::process::id()));
        let nested = root.join("connectome-v0.3.1-linux-x86_64");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&nested).expect("mkdir nested");
        assert!(find_linux_bundle_dir(&root).is_none());
        std::fs::write(nested.join("connectome-desktop"), b"stub").expect("write stub");
        assert_eq!(find_linux_bundle_dir(&root), Some(nested));
        std::fs::write(root.join("connectome-desktop"), b"stub").expect("write flat");
        assert_eq!(find_linux_bundle_dir(&root), Some(root.clone()));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn validates_allowed_urls() {
        assert!(is_allowed_apk_url(
            "https://github.com/Krkieir/connectome/releases/download/v0.2.1-android.9/app.apk"
        ));
        assert!(is_allowed_apk_url(
            "https://objects.githubusercontent.com/github-production-release-asset/123"
        ));
        assert!(!is_allowed_apk_url("https://evil.example/app.apk"));
        assert!(!is_allowed_apk_url("http://github.com/Krkieir/connectome/releases/download/x/a.apk"));
    }
}
