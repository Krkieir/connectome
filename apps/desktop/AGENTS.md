# apps/desktop

Tauri v2 shell: IPC in `*commands*.rs`, `archive-media://` in `main.rs`, embedded Gemini page in `gemini_pane.{rs,js,css}` and `gemini_frame.js`.

- **The Gemini page is untrusted.** It is a child webview of window `main`, so a `capabilities/` entry for `main` with `remote` URLs would cover it: never add one.
- The skin only styles. `gemini_frame.js` loads our fonts and reports through `document.title` which parts of the page to show. Neither may type into or submit the conversation.
- On the start screen the webview is clipped (`region` in `gemini_pane.rs`, Windows) to Google's input and menus; `HomePage.tsx` shows around them.
- Layout shared with the UI (`.ct-tray`, `covered`, `trackMenu`, chat look): see `apps/ui/AGENTS.md`.
- While the Gemini page is open, `get_webview_window("main")` returns `None`: use `get_window` / `get_webview`.
- `tauri.conf.json`: `beforeDevCommand` / `beforeBuildCommand` run `npm --prefix ui ...` and assume `apps/` as the working directory, while `../ui/dist` is relative to `apps/desktop/`.
- **Cross-platform parity:** Every desktop feature must behave identically across Windows, Linux, and macOS (and share parity with Android where platform APIs allow). When adding or changing platform backends (audio capture, self-updater, webview clipping, notifications), implement all target desktop OSes or explicitly document the remaining gap.
