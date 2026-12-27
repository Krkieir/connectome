//! In-app GitHub release checker and Android APK self-updater.

use std::time::Duration;

use serde::{Deserialize, Serialize};
#[cfg(target_os = "android")]
use sha2::{Digest, Sha256};
#[cfg(target_os = "android")]
use tauri::{Emitter, Manager};
use tauri::{AppHandle, Runtime};

const RELEASES_API_URL: &str =
    "https://api.github.com/repos/Krkieir/connectome/releases?per_page=20";
const LATEST_RELEASE_API_URL: &str =
    "https://api.github.com/repos/Krkieir/connectome/releases/latest";
const RELEASES_URL: &str = "https://github.com/Krkieir/connectome/releases";
const ALLOWED_RELEASE_URL_PREFIX: &str = "https://github.com/Krkieir/connectome/";
#[cfg(target_os = "android")]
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
    pub can_install_apk: bool,
    pub supported: bool,
}

#[cfg(target_os = "android")]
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
            can_install_apk: is_android,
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
    let apk_asset = select_apk_asset(&rel.assets);
    let mut apk_sha256 = apk_asset.and_then(extract_sha256_digest);
    if apk_sha256.is_none()
        && let Some(apk) = apk_asset
    {
        let sidecar_name = format!("{}.sha256", apk.name);
        if let Some(sidecar) = rel.assets.iter().find(|a| a.name == sidecar_name)
            && is_allowed_apk_url(&sidecar.browser_download_url)
            && let Ok(r) = client.get(&sidecar.browser_download_url).send().await
            && r.status().is_success()
            && let Ok(txt) = r.text().await
        {
            apk_sha256 = parse_sha256_text(&txt);
        }
    }

    Ok(AppUpdateInfo {
        current_version: current,
        latest_version: Some(latest),
        update_available: available,
        is_prerelease: rel.prerelease,
        release_url,
        release_notes: rel.body.unwrap_or_default().trim().to_string(),
        apk_url: apk_asset.map(|a| a.browser_download_url.clone()),
        apk_name: apk_asset.map(|a| a.name.clone()),
        apk_size_bytes: apk_asset.and_then(|a| a.size),
        apk_sha256,
        can_install_apk: is_android,
        supported: true,
    })
}

#[tauri::command]
pub async fn download_and_install_update(
    app: AppHandle,
    apk_url: String,
    apk_sha256: Option<String>,
) -> Result<(), String> {
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, apk_url, apk_sha256);
        return Err("Установка APK напрямую доступна только на Android".to_string());
    }

    #[cfg(target_os = "android")]
    {
        use tokio::io::AsyncWriteExt;

        let trimmed_url = apk_url.trim();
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

        let part_path = update_dir.join("connectome-update.apk.part");
        let apk_path = update_dir.join("connectome-update.apk");

        let client = http_client(300)?;
        let mut resp = client
            .get(trimmed_url)
            .send()
            .await
            .map_err(|e| format!("Не удалось скачать обновление: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!(
                "Ошибка загрузки APK: HTTP {}",
                resp.status().as_u16()
            ));
        }

        let total = resp.content_length();
        let mut file = tokio::fs::File::create(&part_path)
            .await
            .map_err(|e| format!("Не удалось создать файл APK: {e}"))?;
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
                .map_err(|e| format!("Обрыв загрузки APK: {e}"))?
            {
                file.write_all(&chunk)
                    .await
                    .map_err(|e| format!("Ошибка записи APK: {e}"))?;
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
                .map_err(|e| format!("Ошибка сброса буфера APK: {e}"))?;
            Ok(())
        }
        .await;

        drop(file);
        if let Err(err) = write_result {
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(err);
        }

        let actual_hex = hex::encode(hasher.finalize());
        if let Some(expected_raw) = apk_sha256 {
            let expected = expected_raw.trim().to_ascii_lowercase();
            if expected.len() == 64 && actual_hex != expected {
                let _ = tokio::fs::remove_file(&part_path).await;
                return Err(format!(
                    "Контрольная сумма APK не совпала (ожидалось {expected}, получено {actual_hex})"
                ));
            }
        }

        tokio::fs::rename(&part_path, &apk_path)
            .await
            .map_err(|e| format!("Не удалось сохранить APK: {e}"))?;

        let _ = app.emit(
            UPDATE_PROGRESS_EVENT,
            AppUpdateProgress {
                downloaded_bytes: downloaded,
                total_bytes: total.or(Some(downloaded)),
                percent: Some(100),
            },
        );

        let state = app
            .try_state::<AppUpdateState<tauri::Wry>>()
            .ok_or_else(|| "Плагин обновлений не инициализирован".to_string())?;
        state
            .0
            .run_mobile_plugin_async::<()>(
                "installApk",
                serde_json::json!({ "path": apk_path.to_string_lossy() }),
            )
            .await
            .map_err(|e| e.to_string())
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
