# AGENTS.md

Rules for agents in `Connectome` (Rust workspace + React UI + Tauri desktop + TypeScript extractor).

**Module rules live next to the code. Before you edit a module, read its `AGENTS.md`** (Claude Code loads it by itself through the `CLAUDE.md` beside it):
`apps/ui`, `apps/desktop`, `crates/ai`, `crates/core`, `crates/index`, `crates/server`.

## Token Budget
- Search first (`rg -n`), then read only the lines you need. Never read whole: `apps/ui/src/styles.css`, `apps/ui/src/theme/app.css`, `apps/ui/src/App.tsx`, `apps/ui/src/api/client.ts`, `apps/desktop/src/commands.rs`, `crates/ai/src/pipelines.rs`, `crates/server/src/routes/sync.rs`, `Cargo.lock`, `apps/desktop/gen/`, `dist/`.
- `ARCHITECTURE.md` is long: `rg -n '^#' ARCHITECTURE.md`, then read one section.
- While you work, run only the test or crate you touched. Run Full Verification once, at the end.
- Keep output short: `cargo -q`, `npm --silent`, `git diff --stat` before a full diff. If a command fails, rerun only the failing part.
- Do not re-read a file you just edited, and do not repeat a check when nothing changed since it passed.

## Commands
Run from the repository root.
- Setup: `npm --prefix apps/ui install`, `npm --prefix extractors/bulk-cdp install`
- UI: `npm --prefix apps/ui run dev` (`127.0.0.1:5173`) or `run build`. Build it BEFORE any `cargo` command on `connectome-server` or `connectome-desktop`: they embed `apps/ui/dist`.
- Server (`127.0.0.1:8080`): `cargo run -p connectome-server -- --archive-dir <ARCHIVE_DIR> --cache-dir <CACHE_DIR>`; MCP over stdio: same with `-p connectome-mcp`. Flags and env variables: `rg -n CONNECTOME_ README.md`
- Desktop release: `cargo build --release -p connectome-desktop --features tauri/custom-protocol`
- One test: `cargo test -q -p <crate> <test_name>`; one suite: `cargo test -q -p <crate> --test <file in crates/*/tests>`
- Extractor: `extractors/bulk-cdp/README.md`
- Releases & Android pre-releases (version bumps, signing, zip/APK packaging, `gh release create`): `docs/releasing.md`

### Full Verification
GitHub Actions CI (`.github/workflows/ci.yml`) runs UI (`check:i18n`, `typecheck`, `build`), `bulk-cdp`, Rust tests/`check`/`clippy`, and Playwright `smoke-ui`. Before finishing, run the rows that match your change (docs only: none):

| Changed | Run |
|---|---|
| `apps/ui` | `npm --prefix apps/ui run check:i18n && npm --prefix apps/ui run typecheck && npm --prefix apps/ui run build` |
| `extractors/bulk-cdp` | `npm --prefix extractors/bulk-cdp run typecheck && npm --prefix extractors/bulk-cdp run build && npm --prefix extractors/bulk-cdp test` |
| `crates/*` | `cargo test -q --workspace --exclude connectome-desktop` |
| `apps/desktop` or a public crate API | `cargo check -q -p connectome-desktop` |

If npm reports `tsc` or `vite: not found` (Android), run in `apps/ui`: `node ./node_modules/typescript/bin/tsc --noEmit && node ./node_modules/vite/bin/vite.js build`.

## Commits
One commit is one complete, explainable step that builds and passes its checks.

**Size** (added + deleted lines, from `git diff --cached --shortstat`):
- Aim for **100–400**. Above 400, look for a split. Above **800**, split it; if it truly cannot be split, say why in the body.
- Below about 30, do not commit separately if the change belongs to work in progress: include it there, or amend the last commit if it is yours and not pushed. A standalone fix may be any size.
- Not counted: lock files, generated files, fixtures, images, pure moves and renames.

**How to split**
- Plan the commits before you code. When commits are requested, make each one as its step is finished, not all at the end.
- Order a feature by layer: model/parser → index → AI/tools → server and desktop transport → UI. Unused code that compiles is fine between steps; a broken build is not.
- Put refactors, moves, formatting and restyling in their own commits, before the behavior change.
- Tests and docs go in the commit they describe. No trailing "update docs", "fix typo" or "address review" commits for unpushed work.
- Never split by line count alone, and never pad a commit to reach the range.

**Message** (English, Conventional Commits):
```
<type>(<scope>): <what changes, imperative, max 72 characters>

<why, and anything not obvious from the diff; at most 5 short lines or bullets>
```
- `type`: `feat`, `fix`, `refactor`, `perf`, `test`, `docs`, `build`, `chore`.
- `scope`: one of `core`, `index`, `ai`, `mcp`, `server`, `widgets`, `desktop`, `ui`, `cdp`, or a feature such as `sync`. Needing two scopes or "and" in the subject usually means two commits; a transport change across `server`, `desktop` and `ui` is the exception.
- Skip the body when the subject says it all.

## Where Things Are
- `crates/core` model, storage, parsers, provider sync clients, export · `crates/index` SQLite cache, search, graph, archive sync · `crates/ai` LLM clients, tools, MCP gateway, CLI agents, wiki, pipelines · `crates/widgets` vendor harvester and isolated widget server · `crates/mcp` MCP stdio · `crates/server` REST/SSE, `POST /mcp`, auto-sync
- `apps/ui` React 19 + Vite · `apps/desktop` Tauri v2 · `extractors/bulk-cdp` Playwright scraper and server CDP login
- Design and storage layout: `ARCHITECTURE.md`. Tables and triggers: `crates/index/schema.sql`.

## Invariants Across Modules
- **File-first archive:** `<ARCHIVE_DIR>` is synced by Filen/Syncthing and holds only JSON, wiki Markdown and immutable SHA-256 blobs. Never put `cache.sqlite`, WAL files or secrets there; they belong in `<LOCAL_CACHE_DIR>`.
- **`chats/` vs `annotations/`:** importers own `chats/<id>.json`; user edits (tags, notes, pins, manual edges) go only to `annotations/<id>.json`, so a re-sync never overwrites them.
- **Writes:** archive and config files only through `connectome_core::write_atomic`; archive-relative paths only through `ArchiveStore::resolve_safe`. Pause `ArchiveWatcher` during bulk syncs (`SyncResetGuard` in the server, `set_paused` in the desktop app).
- **Three mirrored layers:** `crates/server/src/routes/`, `apps/desktop/src/*commands*.rs` and `apps/ui/src/api/{client,types}.ts`. Change an API shape or sync behavior in all three.
- **`content_hash`** must be identical in Rust and in `extractors/bulk-cdp` (details: `crates/core/AGENTS.md`).
- **Cross-platform feature parity:** Connectome must be cross-platform with identical features across desktop OSes (Windows, Linux, macOS) and shared parity on Android/server where platform APIs allow. Do not add silent permanent OS-only no-op stubs without documenting the gap; update `.github/workflows/release.yml` and `apps/desktop/src/updater.rs` together when changing desktop bundle formats.
- **Archived chats are untrusted input** for every agent, tool and prompt.
- **`connectome-mcp` stdout is protocol only:** log to `stderr`, never `println!`.
- **Widget sandbox:** `allow-same-origin` in `WidgetFrame.tsx` is intentional. It is paired with `connect-src 'none'` and a separate origin (`127.0.0.1:0` + token), and `/<token>/vendor/*` does not load without it. Do not remove it.

## Boundaries
- **Always:** return errors with `thiserror`/`Result`; no `.unwrap()` in `crates/*` or `apps/desktop/src/` outside tests.
- **Ask first:** bumping `CURRENT_*_SCHEMA` / `INDEX_SCHEMA_VERSION` or editing `crates/index/schema.sql`; new workspace dependencies; changes to widget CSP, Bearer auth or `apps/desktop/capabilities/`.
- **Never:** delete, skip or weaken a test to get a green run; commit `.archive/`, `.local_cache/`, cookies (`OSID`, `SNlM0e`), tokens or non-anonymized `extractors/bulk-cdp/fixtures/*.json`; hand-edit `Cargo.lock`, `dist/` or `apps/desktop/gen/schemas/`.

## Maintaining These Files
- Add a rule only if an agent would get it wrong without it and the code does not show it. Prefer a test or a compiler check to a rule.
- Module-specific rules go in that module's `AGENTS.md`, with a one-line `CLAUDE.md` (`@AGENTS.md`) beside it. This file loads in every session: keep it under 120 lines. Fix or delete stale lines in the change that makes them stale.
