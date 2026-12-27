# Android Build (Tauri v2 Mobile)

Connectome ships an Android app built with Tauri v2 Mobile: the existing Rust core (`connectome-core`, `connectome-index`, `connectome-ai`, `connectome-widgets`) and React UI running inside Android WebView.

## Environment Setup (Windows PowerShell 5.1)

Set these variables in each build session:

```powershell
$env:ANDROID_HOME = "D:\AndroidSdk"
$env:ANDROID_SDK_ROOT = "D:\AndroidSdk"
$env:NDK_HOME = "D:\AndroidSdk\ndk\27.0.12077973"
$env:JAVA_HOME = "C:\Program Files\Android\Android Studio\jbr"
$env:PATH = "$env:JAVA_HOME\bin;$env:PATH"
$env:CARGO_BUILD_JOBS = "2"        # avoids Windows virtual memory exhaustion
$env:GRADLE_USER_HOME = "D:\.gradle" # optional: keeps Gradle cache off C:
```

Install the Rust target and Tauri CLI v2 once:

```powershell
rustup target add aarch64-linux-android
npm install -g @tauri-apps/cli@^2.12
```

Installed SDK target configured in `apps/desktop/gen/android/app/build.gradle.kts`: `compileSdk = 36`, `targetSdk = 28`, `minSdk = 24`. (`targetSdk = 28` is intentional so Android permits direct `execve()` of Termux Bionic binaries inside app `files/usr` without `proot`.)

## Building the APK

Always build the UI first (from repository root):

```powershell
npm --prefix apps/ui run typecheck
npm --prefix apps/ui run build
```

Then build the `aarch64` debug APK from `apps/desktop` (skipping `beforeBuildCommand`, which assumes `apps/` as cwd):

```powershell
$override = "$env:TEMP\tauri-android-override.json"
Set-Content -Path $override -Value '{"build":{"beforeBuildCommand":""}}' -Encoding UTF8
Push-Location apps\desktop
tauri android build --debug --target aarch64 --apk --ci --config $override
Pop-Location
```

Output:

`apps/desktop/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk`

Note: debug APKs include unstripped `arm64-v8a` debug symbols (~270–280 MB). Release builds (`--release` / stripped symbols) are much smaller.

## Release Signing

1. Generate a keystore with JDK 21's `keytool` (keep it out of git):
   ```powershell
   keytool -genkeypair -v -keystore connectome-release.jks -alias connectome -keyalg RSA -keysize 2048 -validity 10000
   ```
2. Configure `apps/desktop/gen/android/keystore.properties` (already ignored by `.gitignore`) with `storePassword`, `keyPassword`, `keyAlias`, and `storeFile`.
3. Run `tauri android build --target aarch64 --apk --ci --config $override` (without `--debug`).

## Installing and Debugging

```powershell
& "$env:ANDROID_HOME\platform-tools\adb.exe" devices
& "$env:ANDROID_HOME\platform-tools\adb.exe" install -r apps\desktop\gen\android\app\build\outputs\apk\universal\debug\app-universal-debug.apk
& "$env:ANDROID_HOME\platform-tools\adb.exe" logcat -s RustStdoutStderr:* chromium:* AndroidRuntime:E
```

## Storage & Sync (Filen E2EE)

- App cache, `cache.sqlite`, WAL files and credentials live in Android's internal `app_local_data_dir()` (private app storage, never inside the archive).
- On first launch, `app_local_data_dir()/archive` is auto-initialized so no `MANAGE_EXTERNAL_STORAGE` permission is needed.
- Open Settings → Cloud / Filen, sign in with your Filen credentials (and 2FA if enabled), choose your synced archive folder, and run sync.
- Incremental `sync_from_archive` runs automatically when the app returns to the foreground (`RunEvent::Resumed`).

## Network Security

`AndroidManifest.xml` disables global cleartext traffic (`android:usesCleartextTraffic="false"`) and uses `res/xml/network_security_config.xml` to permit cleartext **only** for `127.0.0.1`, `localhost`, and `archive-media.localhost` (required by the local sandboxed `WidgetServer` iframe and Tauri's `archive-media` custom protocol).

## What Works vs. What Is Disabled

**Works on Android:**
- Local SQLite/FTS5 index, search, graph view, chat viewer, annotations, tags, projects, stats.
- Media playback/images via `http://archive-media.localhost/...` (with byte-range 206 support).
- Sandboxed interactive widgets served from `127.0.0.1:0`.
- Filen E2EE cloud sync.
- Native WebView login windows for Gemini, MyActivity, ChatGPT, DeepSeek, and Perplexity (`WebViewLoginPlugin` + `LoginWebViewActivity` with isolated `androidx.webkit` `ProfileStore` profiles when supported by System WebView).
- Embedded Gemini pane (`GeminiPanePlugin` + `ClippedPaneLayout`) sharing the same `google_<account_id>` `ProfileStore` profile, with `gemini_pane.css`/`gemini_frame.js` document-start injection, clipped start-screen shape + touch pass-through, menu holes, and auto-saving opened chats (no JS bridge).
- **Local CLI agents (`antigravity`, `codex`, `claude_code`, `opencode`) and standalone `stdio` MCP servers** via clean-room native Termux Bionic runtime (`targetSdk = 28`, zero `proot`/`dpkg`/`apt-get`): official `bootstrap-aarch64.zip` (SHA-256 verified, ~35 MB) extracted into `files/usr`, plus our pure-Rust `.deb` package installer (`crates/ai/src/android_pkg.rs`) for base tools (`ca-certificates`, `openssl`, `curl`, `nodejs-lts`, `npm`, `git`, `python`) and native Termux `opencode`/`codex`, and Google's official `android_arm64` Bionic build for `antigravity` (`agy`). Native `LinuxTerminalActivity` (clickable OAuth URLs) + `LinuxRuntimeService` (Foreground Service + WakeLock).
- LLM API providers, HTTP MCP gateway, manual JSON import, and manual cookie/token sync.

**Intentionally limited / desktop-only on Android:**
- `use_mcp` bridge inside Claude Code CLI (external MCP for built-in agent & standalone `stdio`/HTTP MCP servers work).
- `hostname` subprocess in `antigravity_client` (falls back to `HOSTNAME` env or `"android"`).
- Note: Android 12+ Phantom Process Killer may terminate heavy child process trees (>32 processes) unless disabled via `adb shell device_config put activity_manager max_phantom_processes 2147483647`.
