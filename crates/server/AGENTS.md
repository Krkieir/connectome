# crates/server

- `src/assets.rs` embeds `apps/ui/dist` with `rust-embed`: without a UI build, `cargo build` / `test` fails or embeds stale assets.
- `POST /mcp` stays behind Bearer `require_auth` and is read-only unless `--mcp-allow-write` / `CONNECTOME_MCP_ALLOW_WRITE=1`.
- REST must not expose stdio gateway commands or CLI-agent install and login: see `crates/ai/AGENTS.md`.
- Provider login (`/api/v1/sync/provider/{provider}/login`) runs `extractors/bulk-cdp/dist/index.js --login`: build the extractor first.
