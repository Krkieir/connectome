# AGENTS.md

Single source of truth for agents in `Connectome` (`aichatparse`). If a nested `AGENTS.md` exists inside a module, the closer file takes precedence. Any tool-specific instruction file (e.g. `CLAUDE.md`) must import `@AGENTS.md` instead of duplicating rules.

## Commands & Definition of Done

### Setup
- `npm --prefix apps/ui install`
- `npm --prefix extractors/bulk-cdp install` (Rust workspace deps resolve via root `Cargo.toml`)

### Build & Run
- UI (must run BEFORE `connectome-server` or `connectome-desktop`): `npm --prefix apps/ui run build`
- UI dev server (`127.0.0.1:5173`): `npm --prefix apps/ui run dev`
- Headless binaries: `cargo build -p connectome-server -p connectome-mcp`
- Run headless server (`127.0.0.1:8080`, `CONNECTOME_TOKEN` / `--no-auth`, `CONNECTOME_ARCHIVE_DIR`): `cargo run -p connectome-server -- --archive-dir <ARCHIVE_DIR> --cache-dir <CACHE_DIR>`
- Run MCP stdio server (`--archive-dir` or `CONNECTOME_ARCHIVE_DIR` required): `cargo run -p connectome-mcp -- --archive-dir <ARCHIVE_DIR> --cache-dir <CACHE_DIR>`
- CDP extractor: `npm --prefix extractors/bulk-cdp run build` (`node extractors/bulk-cdp/dist/index.js --cdp-url http://127.0.0.1:9222 --provider gemini --out <ARCHIVE_DIR> --cache <CACHE_DIR>`); server CDP login helper: `node extractors/bulk-cdp/dist/index.js --login --provider <gemini|chatgpt|deepseek|perplexity>` (respects `CONNECTOME_CDP_URL`, `CONNECTOME_CHROME_PATH`, `CONNECTOME_CDP_PROFILE_DIR`)
- Desktop (Tauri v2): `cargo check -p connectome-desktop`; release binary with embedded UI: `cargo build --release -p connectome-desktop --features tauri/custom-protocol` (see `Known Landmines` for `tauri.conf.json` CWD quirk)

### Fast Loop (Single Test)
- Rust unit/integration test: `cargo test -p <crate> <test_name>` (e.g. `cargo test -p connectome-core parses_real_gemini_fixture_completely`)
- Rust integration suites:
  - `cargo test -p connectome-core --test gemini_parser_and_export` (also `gemini_sync_client`, `myactivity_parser`)
  - `cargo test -p connectome-index --test index_integration`
  - `cargo test -p connectome-widgets --test harvester_and_server`
  - `cargo test -p connectome-mcp --test mcp_stdio_tests` (also `gateway_stdio_tests`)
  - `cargo test -p connectome-server --test server_integration` (also `mcp_gateway_tests`)
- CDP extractor: `npm --prefix extractors/bulk-cdp run build && node --test extractors/bulk-cdp/dist/test/batchexecute.test.js`

### Full Verification (Before Finishing a Task)
Run every check relevant to your changes (no CI workflow, ESLint, or UI test runner exists in the repo):
1. `apps/ui`: `npm --prefix apps/ui run typecheck && npm --prefix apps/ui run build`
2. `extractors/bulk-cdp`: `npm --prefix extractors/bulk-cdp run typecheck && npm --prefix extractors/bulk-cdp run build && npm --prefix extractors/bulk-cdp test`
3. Rust workspace (headless): `cargo test --workspace --exclude connectome-desktop`
4. Desktop crate (when `apps/desktop` or shared crate APIs change): `cargo check -p connectome-desktop`
- **Android / missing `/usr/bin/env` fallback:** if `npm --prefix apps/ui run typecheck|build` fails with `tsc: not found` or `vite: not found`, run inside `apps/ui`: `node ./node_modules/typescript/bin/tsc --noEmit && node ./node_modules/vite/bin/vite.js build`.

## Code Map
- `crates/core/src/` — `model/` (`ChatDocument`, `ChatAnnotation`, `Manifest`), `storage/` (`ArchiveStore`, `write_atomic`), `parsers/` (`GeminiIndexMap`, Gemini/ChatGPT/MyActivity/Antigravity/DeepSeek/Perplexity parsers), `sync/` (`GeminiSyncClient`, `ChatGptSyncClient`, `DeepSeekSyncClient`, `PerplexitySyncClient`, `MyActivityClient`, `antigravity_client`, `auto_sync`, email/label identity helpers), `export/markdown.rs`.
- `crates/widgets/src/` — `VendorHarvester`, HTML URL rewriter (`lol_html`), isolated Axum `WidgetServer` (`127.0.0.1:0` + per-session token).
- `crates/index/src/` — `IndexDb` (`cache.sqlite` v7), FTS5 `search.rs`, incremental `sync.rs`, File-First contour sync (`archive_sync.rs`), read-only Antigravity summaries (`antigravity_reader.rs`), `ArchiveWatcher` (500ms debounce), `rayon` `graph.rs` (weighted communities & bridges), vector/hybrid search (`embeddings.rs`).
- `crates/ai/src/` — `LlmClient` (OpenAI-compatible/Anthropic/Gemini + SSE), `AiConfig` (`ai_config.json`: user-added providers with their `models`, no built-in ones; a request may override the main model with `ModelChoice`), shared tool registry (`tools.rs`), gateway to external MCP servers (`gateway/`), chat through local CLIs `agy`/`codex`/`claude` (`cli_agents.rs`), LLM Wiki (`wiki.rs`), RAG, batch-tagging funnel, Scoped Map-Reduce, `continue_connectome_chat`, contour quality validation (`projects_pipeline.rs`), optional post-sync processing (`auto_process.rs`).
- `crates/mcp/src/` — JSON-RPC 2.0 MCP server over `stdio` and shared handler for HTTP `POST /mcp` (uses `connectome_ai::tools`, resources, prompts, `--allow-write`).
- `crates/server/src/` — headless Axum REST/SSE server (`routes/{ai,api,mcp,projects,sync,sync_ext}.rs`), `AutoSyncScheduler`, Bearer/`?token=` auth (`auth.rs`), server CDP browser login (`/api/v1/sync/provider/{provider}/login`), `POST /mcp` (read-only by default unless `--mcp-allow-write` / `CONNECTOME_MCP_ALLOW_WRITE=1`), `rust-embed` UI (`assets.rs`).
- `apps/ui/src/` — React 19 + Vite + Sigma.js WebGL UI; dual `ApiClient` (`TauriApiClient` / `HttpApiClient`) in `api/client.ts`; two sections (home, archive) in `components/Sidebar.tsx`; Gemini is a backend, chosen by the switch in the input's bottom row (`Composer.tsx`), and its page opens over the home page. One place per job, do not add a second: archive filters in `FilterBar.tsx`, chat notes/links/details in `ChatPanel.tsx`, AI input in `Composer.tsx`, who answers (models from `ai_config.json`, CLI agents) in `agents.tsx`, dropdowns in `Select.tsx` (no native `<select>`), search in `SearchModal.tsx`, accounts and sync in `SourcesModal.tsx`.
- `apps/desktop/src/` — Tauri v2 desktop shell (`commands.rs`, `commands_ext.rs`, `projects_commands.rs`, `state.rs`, `archive-media://` custom protocol in `main.rs`, embedded Gemini page with quiet auto-save in `gemini_pane.{rs,js,css}`, `gemini_frame.js`).
- `extractors/bulk-cdp/src/` — TypeScript + Playwright CDP scraper (`adapters/{gemini,chatgpt,deepseek,perplexity}.ts`, `login.ts` for server CDP auth, `utils/batchexecute.ts`, CLI `index.ts`).

## Documentation Index (Progressive Disclosure)
Read only what matches your task:
- Architecture, storage layout, module specs, phase status -> `ARCHITECTURE.md`
- SQLite tables, FTS5 triggers, graph/vector schema -> `crates/index/schema.sql`
- CDP extractor CLI flags and fixture capture -> `extractors/bulk-cdp/README.md`

## Invariants & Non-Obvious Design Decisions
- **File-First cloud-sync separation:** `<ARCHIVE_DIR>` stores ONLY independent JSONs (`manifest.json`, `chats/<id>.json`, `annotations/<id>.json`, `projects/<id>.json`, `passports/<chat_id>.json`), LLM Wiki Markdown (`wiki/{INDEX,LOG}.md`), and immutable SHA-256 blobs (`assets/media/`, `assets/vendor/`, `widgets/`). NEVER place `cache.sqlite` or WAL files inside `<ARCHIVE_DIR>` (breaks Filen/Syncthing). `sync_from_archive` enforces `is_manual=1` priority for projects and chat-project links on conflicts. Deletions travel as markers (`deleted_at` in `projects/<id>.json`, `removed_links` in `passports/<chat_id>.json`): remove contours via `remove_project_from_archive` / `export_contours_after_removals`, never by deleting the file, or other devices export them back.
- **Shared AI/MCP tool layer & Remote `/mcp`:** `agent_turn` and `connectome-mcp` share `connectome_ai::{ToolContext, execute_shared_tool, shared_tool_definitions}`. `POST /mcp` in `connectome-server` sits behind Bearer `require_auth` and defaults to read-only unless `--mcp-allow-write` / `CONNECTOME_MCP_ALLOW_WRITE=1` is set.
- **MCP gateway (`crates/ai/src/gateway/`):** external servers live in `<LOCAL_CACHE_DIR>/mcp_servers.json` (secrets: never in `<ARCHIVE_DIR>`, always masked for clients). Tools are exposed as `<server>__<tool>`, only if listed in `enabled_tools`; `agent_turn` additionally needs `expose_to_agent`, because it reads untrusted chats. REST must not add or change stdio commands (remote code execution) unless `CONNECTOME_MCP_ALLOW_STDIO_CONFIG=1`, and the gateway is off under `--no-auth`. Keep the `GATEWAY_CHILD_ENV` / `GATEWAY_HEADER` loop guards.
- **CLI agents (`crates/ai/src/cli_agents.rs`):** prompts contain untrusted chats, so keep the agents without command/write tools and in the empty `<LOCAL_CACHE_DIR>/cli_workspace`. Install ids are fixed in code; install and login exist only in Tauri IPC, never REST, and REST chat is off under `--no-auth`. Never read the agents' own credentials.
- **`chats/` vs `annotations/`:** importers own `chats/<id>.json`; UI/user edits (tags, notes, pins, manual graph edges) go strictly to `annotations/<id>.json` so re-sync never overwrites user data.
- **Delta sync early stop:** a lister may stop at unchanged chats only when `is_sync_history_complete` (`sync_history.json` in the cache dir) is true. Every sync clears the marker before writing chats and sets it after a complete, error-free, uncancelled run.
- **Deterministic `content_hash`:** `ChatDocument.nodes` uses `BTreeMap` (never `HashMap`), and `compute_content_hash()` hashes `CanonicalChatView` excluding `content_hash` and `updated_at`. Keep TS (`extractors/bulk-cdp`) and Rust hashing identical.
- **FTS5 `ё -> е` normalization:** `schema.sql` sets `unicode61 remove_diacritics 0` (to avoid conflating `й`/`и`) and indexes `*_norm` columns normalized via `normalize_yo()`. Keep triggers, `*_norm` columns, and search query normalization in sync.
- **Undirected graph edge ordering:** `graph_edges` enforces `CHECK (edge_type NOT IN ('semantic', 'tag') OR source_chat_id < target_chat_id)`. Always canonicalize undirected pairs before insert.
- **Widget sandbox (`allow-same-origin` is intentional):** `WidgetFrame` (`apps/ui/src/components/WidgetFrame.tsx`) uses `<iframe sandbox="allow-scripts allow-same-origin">` paired with `connect-src 'none'` CSP and a dedicated HTTP origin (`127.0.0.1:0` + token). Do NOT remove `allow-same-origin`; `'self'` must resolve to the widget server origin so `/<token>/vendor/*` loads.
- **Parallel transport layers:** `crates/server/src/routes/` (REST/SSE) and `apps/desktop/src/commands.rs` (Tauri IPC) mirror each other and `apps/ui/src/api/{client.ts,types.ts}`. Update all three when changing API shapes or sync behavior.

## Known Landmines
- **`connectome-server` embeds `apps/ui/dist`:** `crates/server/src/assets.rs` uses `#[folder = "../../apps/ui/dist"]`. Build `apps/ui` first or `cargo build`/`test` embeds stale assets or fails if `dist/` is absent.
- **Atomic writes & watcher pause:** write archive/config files only via `connectome_core::write_atomic` (`sync_all()` + `rename()` from `.<name>.tmp`); pause `ArchiveWatcher` during bulk syncs (`SyncResetGuard` in `crates/server`, `set_paused` in `apps/desktop`).
- **`connectome-mcp` stdout is protocol-only:** log strictly to `stderr` (`tracing_subscriber` writer), never `println!` to `stdout`.
- **`apps/desktop/tauri.conf.json` CWD:** `beforeDevCommand`/`beforeBuildCommand` run `npm --prefix ui ...`, which assumes `apps/` as working directory (`../ui/dist` is relative to `apps/desktop/`).
- **Resilient Gemini/MyActivity parsing:** update positional indices in `GeminiIndexMap` rather than hardcoding offsets; never panic or drop data on unexpected payloads—log and store fragments in `ChatDocument.unknown_blocks`.
- **Embedded Gemini page is untrusted:** it is a child webview of window `main`, so `capabilities/` entries for `main` would cover it if they had `remote` URLs: never add them. The skin only styles; `gemini_frame.js` loads our fonts and reports through `document.title` which parts of the page to show; neither may type into or submit the conversation. On the start screen the webview is clipped (`region` in `gemini_pane.rs`, Windows) to Google's input and menus, and `HomePage.tsx` shows around them. The skin repeats the chat (`ChatView.tsx`, `styles.css`): change both together. Its input stands on `.ct-tray`, the row with the backend switch below the webview: `.ct-gemini-pane` and `--ct-below` must match that row's height. The webview is above all HTML, so any new dialog over the workspace must be added to `covered` in `App.tsx`, and a menu needs `trackMenu` as `Menu`'s `onOpenChange` (it is cut out of the webview). With it open, `get_webview_window("main")` returns `None`: use `get_window`/`get_webview`.
- **Generated / locked paths:** do NOT hand-edit `apps/desktop/gen/schemas/`, `Cargo.lock` (except via Cargo), `apps/ui/dist/`, or `extractors/bulk-cdp/dist/`.

## Boundaries (`Always` / `Ask first` / `Never`)
- **Always:** propagate errors with `thiserror`/`Result` (no `.unwrap()` in `crates/*` or `apps/desktop/src/`); validate archive-relative paths via `ArchiveStore::resolve_safe`; run the Full Verification suite after edits.
- **Ask first:** bumping `CURRENT_*_SCHEMA` / `INDEX_SCHEMA_VERSION` or editing `crates/index/schema.sql`; adding workspace dependencies; changing widget CSP, Bearer auth, or `apps/desktop/capabilities/`.
- **Never:** delete, skip, or weaken existing tests to turn a build green; commit `.archive/`, `.local_cache/`, cookies (`OSID`, `SNlM0e`), Bearer tokens, or non-anonymized `extractors/bulk-cdp/fixtures/*.json`.

## Keeping `AGENTS.md` Current
- Update `Commands` or `Code Map` in the same change if you alter scripts, crate boundaries, entry points, or invariants.
- When a hidden gotcha causes a bug, first enforce it via a test or compiler/lint check; only if impossible, add one concise line to `Known Landmines`.
- Edit or delete stale bullets instead of appending indefinitely; keep this file <= 150 lines (hard cap 200). Move deep module rules to `<module>/AGENTS.md` or `docs/` and link them above.
