# Releasing and Pre-releases

How to bump versions, build, sign, verify, and publish **Connectome** releases (`Windows x86_64`, `Linux x86_64`, and `Android arm64-v8a`) on GitHub (`Krkieir/connectome`).

Connectome aims for cross-platform feature parity across desktop targets (Windows, Linux, macOS) and shared features on Android where platform APIs allow.

## Rules & Compatibility

- **Keep signing keys consistent** for Android upgrades: as of `0.3.1-android.3`, Android builds use **APK Signature Scheme v3/v3.1 key rotation** from the legacy local debug keystore to the dedicated RSA-4096 release keystore:
  - Release keystore: `$env:USERPROFILE\.android\connectome-release.jks` (alias `connectome`, public cert SHA-256 `9ef406cefbb5642a6f164bc65067f6813ba6c86e87d6aab5bd400d3a453309f3`, Android 13+ / API 33+ `v3.1`).
  - Rotation lineage: `$env:USERPROFILE\.android\connectome-release.lineage` (links the legacy signer to the release signer so upgrades install in place without data loss).
  - Legacy debug keystore: `$env:USERPROFILE\.android\debug.keystore` (alias `androiddebugkey`, pass `android`, public cert SHA-256 `4633c97da291db097108a070d4ca14d918e535b741e01b10eaae3da222da32b5`, used for `v2`/`v3.0` on API 24–32).
  - Passwords live only in gitignored `apps/desktop/gen/android/keystore.properties` (`storeFile`, `storePassword`, `keyAlias`, `keyPassword`, `lineageFile`). Back up all 4 files securely outside git.
  - Note: never use `--debug` when building release APKs (debug builds bundle ~297 MB of unstripped symbols instead of ~37 MB).
- **Keep `versionCode` strictly increasing** in `apps/desktop/tauri.android.conf.json` (e.g. `0.2.1-android.20` -> `20120`, `0.3.0` -> `30000`).
- **Keep `targetSdk = 28` and `REQUEST_INSTALL_PACKAGES`** in Android builds (direct Bionic `execve()` and in-app APK updates depend on them).
- **Do not replace `Latest`** with a pre-release: pass `--prerelease` for Android-only builds or unified pre-releases (e.g. `v0.3.1-rc.4`); pass `--latest` only when publishing a stable unified release containing **both** Windows zip and Android APK.
- **Prerelease numbering (`apps/desktop/src/updater.rs`):** `parse_version` compares the numeric part of the prerelease suffix, so keep it strictly increasing within the same `major.minor.patch` (e.g. `0.3.1-rc.4` > `0.3.1-android.3`).
- **Match in-app updater asset names** (`apps/desktop/src/updater.rs`):
  - Android: `connectome-v<VER>-arm64.apk` + `.sha256` (no `fdroid` in filename).
  - Windows: `connectome-v<VER>-windows-x86_64.zip` + `.sha256`, containing `connectome-desktop.exe` at archive root (or one folder deep), `connectome-server.exe`, `connectome-mcp.exe`, and `README.md`.
  - Linux: `connectome-v<VER>-linux-x86_64.tar.gz` + `.sha256`, containing `connectome-desktop` at archive root (or one folder deep), `connectome-server`, `connectome-mcp`, and `README.md`.
  - `.sha256` format: `<lowercase-hex>  <filename>` (two spaces).

## Version Files

- **Android-only pre-release**: bump only `apps/desktop/tauri.android.conf.json`:
  - `"version": "0.X.Y-android.N"`
  - `"versionCode": <strictly greater integer>`
- **Unified release (Windows + Android)**: bump all 4 files (workspace crates inherit from `Cargo.toml`):
  1. `Cargo.toml` (`[workspace.package].version`)
  2. `apps/desktop/tauri.conf.json` (`"version"`)
  3. `apps/desktop/tauri.android.conf.json` (`"version"`, `"versionCode"`)
  4. `apps/ui/package.json` (`"version"`)
  - After building Windows, commit the updated `Cargo.lock` if workspace crate versions changed.

## Environment Gotchas (Windows PowerShell 5.1)

- Use `;` and check `$LASTEXITCODE` (no `&&` / `||`).
- `rg` may not be installed; use PowerShell `Get-ChildItem` / `Select-String`.
- Set `$env:CARGO_BUILD_JOBS = "1"` for release builds to prevent Windows `rustc` / Gradle JVM OOM crashes (`0xc0000409` or daemon crash).
- **Never run `vite build` or another heavy process in parallel with Gradle/Tauri Android builds.**
- Stop stale Gradle daemons before switching from Android to Windows release builds: `apps\desktop\gen\android\gradlew.bat --stop`.
- Run `git` commands and `gh` commands separately (never chain them on the same line).

## Step 1 — Build UI First

Always build `apps/ui` **before** any `cargo` or `tauri android build` command (server and desktop embed `apps/ui/dist`):

```powershell
npm --prefix apps/ui run typecheck
npm --prefix apps/ui run build
```

Commit and push to `origin/main` before building release artifacts.

## Step 2 — Android APK (`arm64-v8a`)

```powershell
$ver = "0.3.0" # or "0.2.1-android.N"
$outDir = "<scratch>\release-v$ver"
New-Item -ItemType Directory -Force -Path $outDir | Out-Null

$override = Join-Path $env:TEMP "tauri-android-override.json"
Set-Content -Path $override -Value '{"build":{"beforeBuildCommand":""}}' -Encoding ASCII

$env:ANDROID_HOME = "D:\AndroidSdk"
$env:ANDROID_SDK_ROOT = "D:\AndroidSdk"
$env:NDK_HOME = "D:\AndroidSdk\ndk\27.0.12077973"
$env:JAVA_HOME = "C:\Program Files\Android\Android Studio\jbr"
$env:PATH = "$env:JAVA_HOME\bin;$env:PATH"
$env:CARGO_BUILD_JOBS = "1"
$env:GRADLE_USER_HOME = "D:\.gradle"

Push-Location apps\desktop
tauri android build --target aarch64 --apk --ci --config $override
$buildExit = $LASTEXITCODE
Pop-Location
if ($buildExit -ne 0) { exit $buildExit }

$bt = Get-ChildItem "$env:ANDROID_HOME\build-tools" -Directory | Sort-Object Name -Descending | Select-Object -First 1 -ExpandProperty FullName
$unsigned = "apps\desktop\gen\android\app\build\outputs\apk\universal\release\app-universal-release-unsigned.apk"
$aligned = Join-Path $outDir "aligned.apk"
$signed = Join-Path $outDir "connectome-v$ver-arm64.apk"

# Read signing settings from gitignored apps/desktop/gen/android/keystore.properties
$props = @{}
Get-Content "apps\desktop\gen\android\keystore.properties" | ForEach-Object {
  if ($_ -match '^([^=]+)=(.*)$') { $props[$matches[1].Trim()] = $matches[2].Trim() }
}
$debugKs = Join-Path $env:USERPROFILE ".android\debug.keystore"
$relKs = $props["storeFile"]
$lineage = $props["lineageFile"]
$alias = $props["keyAlias"]
$env:CONNECTOME_REL_PW = $props["storePassword"]

try {
  & "$bt\zipalign.exe" -p -f 4 $unsigned $aligned
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
  & "$bt\apksigner.bat" sign `
    --v1-signing-enabled false `
    --v2-signing-enabled true `
    --v3-signing-enabled true `
    --lineage $lineage `
    --ks $debugKs --ks-key-alias androiddebugkey --ks-pass pass:android --key-pass pass:android `
    --next-signer --ks $relKs --ks-key-alias $alias --ks-pass env:CONNECTOME_REL_PW --key-pass env:CONNECTOME_REL_PW `
    --out $signed $aligned
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} finally {
  Remove-Item Env:CONNECTOME_REL_PW -ErrorAction SilentlyContinue
}

& "$bt\apksigner.bat" verify --verbose --print-certs $signed | Select-String "Verifies|Verified using|Signer|SHA-256"
& "$bt\aapt2.exe" dump badging $signed | Select-String "package:|sdkVersion:|targetSdkVersion:|REQUEST_INSTALL_PACKAGES"

$hash = (Get-FileHash -Path $signed -Algorithm SHA256).Hash.ToLower()
Set-Content -Path "$signed.sha256" -Value "$hash  connectome-v$ver-arm64.apk" -Encoding ASCII -NoNewline
Remove-Item -Force $aligned -ErrorAction SilentlyContinue
```

If Gradle's JVM daemon crashes after Rust finishes compiling, delete `apps\desktop\hs_err_pid*.log` / `replay_pid*.log`, run `gradlew.bat --stop`, and re-run the same command (Rust `.so` stays cached and finishes in ~2 s).

## Step 3 — Windows Portable Bundle (`windows-x86_64`)

Skip for Android-only pre-releases.

```powershell
& apps\desktop\gen\android\gradlew.bat --stop 2>$null
$env:CARGO_BUILD_JOBS = "1"
cargo build --release -p connectome-desktop --features tauri/custom-protocol
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo build --release -p connectome-server -p connectome-mcp
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$ver = "0.3.0"
$outDir = "<scratch>\release-v$ver"
$stage = Join-Path $outDir "win-stage"
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force -Path $stage | Out-Null

Copy-Item target\release\connectome-desktop.exe $stage
Copy-Item target\release\connectome-server.exe $stage
Copy-Item target\release\connectome-mcp.exe $stage
Copy-Item README.md $stage

$zip = Join-Path $outDir "connectome-v$ver-windows-x86_64.zip"
if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path "$stage\*" -DestinationPath $zip -CompressionLevel Optimal
Remove-Item -Recurse -Force $stage

$hash = (Get-FileHash -Path $zip -Algorithm SHA256).Hash.ToLower()
Set-Content -Path "$zip.sha256" -Value "$hash  connectome-v$ver-windows-x86_64.zip" -Encoding ASCII
```

## Step 4 — Publish on GitHub

Use the GitHub plugin CLI (`gh.cmd` on Windows) after pushing `main`.

- **Android-only pre-release**:
  ```powershell
  & $gh release create "v$ver" "$dir\connectome-v$ver-arm64.apk" "$dir\connectome-v$ver-arm64.apk.sha256" -R Krkieir/connectome --target main --title "v$ver (...)" --notes-file "$dir\notes.md" --prerelease
  ```
- **Unified pre-release (Windows + Android)**:
  ```powershell
  & $gh release create "v$ver" "$dir\connectome-v$ver-windows-x86_64.zip" "$dir\connectome-v$ver-windows-x86_64.zip.sha256" "$dir\connectome-v$ver-arm64.apk" "$dir\connectome-v$ver-arm64.apk.sha256" -R Krkieir/connectome --target main --title "v$ver (Windows + Android pre-release)" --notes-file "$dir\notes.md" --prerelease
  ```
- **Unified Latest release**:
  ```powershell
  & $gh release create "v$ver" "$dir\connectome-v$ver-windows-x86_64.zip" "$dir\connectome-v$ver-windows-x86_64.zip.sha256" "$dir\connectome-v$ver-arm64.apk" "$dir\connectome-v$ver-arm64.apk.sha256" -R Krkieir/connectome --target main --title "v$ver" --notes-file "$dir\notes.md" --latest
  ```

> **Note:** `.github/workflows/release.yml` also triggers automatically on pushes of `v*` tags (building Windows desktop bundle, Linux desktop + server bundle, and macOS server/MCP tarball). If you already published the release manually with `gh release create`, its final `publish-draft` step will report that the release already exists — this does not affect the published release.

## Step 5 — Post-Build Cleanup

- Restore CRLF-touched generated files before committing:
  `git checkout -- apps/desktop/gen/android/gradlew apps/desktop/gen/schemas/android-schema.json apps/desktop/gen/schemas/mobile-schema.json`
- Delete any `apps/desktop/hs_err_pid*.log` or `replay_pid*.log`.
- Never commit `.state.json`, `apps/desktop/gen/android/.kotlin/`, keystores, or local caches.
