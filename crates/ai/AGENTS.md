# crates/ai

- **Shared tools:** `agent_turn` and `connectome-mcp` both use `ToolContext`, `execute_shared_tool` and `shared_tool_definitions`. Add a tool there, not in one consumer.
- **Providers:** `ai_config.json` holds only user-added providers and their `models`; there are no built-in ones. A request may override the main model with `ModelChoice`.
- **MCP gateway (`gateway/`):**
  - External servers live in `<LOCAL_CACHE_DIR>/mcp_servers.json`. It holds secrets: never in `<ARCHIVE_DIR>`, always masked for clients.
  - Tools appear as `<server>__<tool>`, only if listed in `enabled_tools`. `agent_turn` also needs `expose_to_agent`, because it reads untrusted chats.
  - REST must not add or change stdio commands (remote code execution) unless `CONNECTOME_MCP_ALLOW_STDIO_CONFIG=1`. The gateway is off under `--no-auth`.
  - Keep the `GATEWAY_CHILD_ENV` / `GATEWAY_HEADER` loop guards.
- **CLI agents (`cli_agents.rs`: `agy`, `codex`, `claude`, `opencode`):**
  - Prompts contain untrusted chats: no command or write tools, and only the empty `<LOCAL_CACHE_DIR>/cli_workspace` as working directory.
  - Archive access (`use_archive`, `allow_write`) works universally across all CLI agents and versions via the `connectome-tool` stdin/stdout loop backed by `execute_shared_tool` (never loosening CLI `deny`/sandbox flags).
  - External MCP is off unless the request sets `use_mcp` (Claude Code only). Then the host program serves itself as `mcp-agent-gateway` with `for_agent = true`: only `expose_to_agent` tools, no archive. A program that calls `cli_agent_chat` must check `agent_gateway_request()` first in `main`.
  - Install ids are fixed in code. Install and login exist only in Tauri IPC, never REST; REST chat is off under `--no-auth`.
  - Never read the agents' own credentials.
