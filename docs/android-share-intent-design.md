# Android Share Intent Design (Awaiting Approval)

Status: **Proposal only** — not applied yet because implementation touches `AndroidManifest.xml` and potentially `apps/desktop/capabilities/`.

## Goal

Accept `ACTION_SEND` (`text/plain`, `text/*`, `image/*`, `application/pdf`) from other Android apps so users can immediately:
1. Pre-fill the Connectome AI composer with the shared URL/text/file reference, or
2. Save the shared snippet as a note / draft chat attached to a selected project.

## Proposed Changes (Requires User Approval)

### 1. `apps/desktop/gen/android/app/src/main/AndroidManifest.xml`
Add an `intent-filter` inside `MainActivity` (alongside `android:launchMode="singleTask"`):

```xml
<intent-filter>
    <action android:name="android.intent.action.SEND" />
    <category android:name="android.intent.category.DEFAULT" />
    <data android:mimeType="text/plain" />
</intent-filter>
```

For file/image sharing later, add a second `intent-filter` with `mimeType="image/*"` and `mimeType="application/pdf"`, copying the `content://` stream safely into `<LOCAL_CACHE_DIR>/incoming/` (never directly into `<ARCHIVE_DIR>` until the user confirms).

### 2. Native Android Plugin (`MainActivity.kt` / `ShareIntentPlugin.kt`)
- Handle both cold-start (`onCreate` -> `intent`) and warm-start (`onNewIntent`).
- Extract `Intent.EXTRA_TEXT` and `Intent.EXTRA_SUBJECT` (bounded length, treat strictly as untrusted input).
- Emit a Tauri event `android-share-received` to the frontend, OR store in a one-shot pending slot read by a Tauri command `take_pending_share_intent` on startup.

### 3. Rust Desktop Bridge (`apps/desktop/src/android_share.rs`)
- Expose `#[tauri::command] pub fn take_pending_share_intent() -> Option<SharedPayload>`.
- Do **not** add any remote URL permissions to `apps/desktop/capabilities/` (remember `apps/desktop/AGENTS.md`: the Gemini child webview shares window `main`).

### 4. Frontend (`apps/ui/src/App.tsx`)
- On mount (and when listening to `android-share-received`), if a shared payload arrives:
  - Switch to Home view and pre-fill `Composer.tsx` draft text (do **not** auto-send to any LLM or cloud service!).
  - Show a compact toast offering "Send to project" / "Dismiss".

### 5. Security & Verification Checklist
- Never auto-execute shared text as commands or auto-submit to AI/Gemini.
- Validate MIME types and cap copied file sizes before writing to local cache.
- Test on an Android device/emulator: cold start share from Chrome, warm start share from Telegram/Notes, empty/oversized payload, and rotation/back gesture handling.
