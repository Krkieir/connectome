---
name: connectome-mcp
description: >-
  Use this skill whenever working with the Connectome chat archive via the
  `connectome` MCP server: searching chats, reading dialogues, extracting chat
  passports, synthesizing projects (Map-Reduce), managing Inbox/pins, or
  rebuilding the knowledge graph.
---

# Connectome MCP Workflow Guide

This skill defines the standard workflows for interacting with the user's
Connectome archive via the `connectome` MCP server.

## Available MCP Tools

### Read-Only Tools
- `search_chats(query, limit?, compact?)`: Full-text FTS5 search across chat titles, notes, and messages (`compact: true` returns one-line summaries).
- `read_chat(chat_id, from?, to?, tail?, offset?, limit?, include_thinking?, max_chars?)`: Read a chat dialogue in Markdown with atomic message range selection (`from`/`to`/`tail`) so long chats never lose their latest messages to truncation.
- `sketch_chat(chat_id, from?, limit?, preview_chars?)`: Return a lightweight structural outline (index, role, timestamp, size, flags, preview) of a chat without LLM calls.
- `scan_chat(chat_id, query, case_sensitive?, include_thinking?, context_chars?, limit?)`: Exact literal substring search inside a single chat (`ё -> е` normalized by default).
- `list_tags()`: List all user tags with usage counts.
- `get_related_chats(chat_id)`: Get related chats from the knowledge graph.
- `list_projects()`: List all projects (`id`, `name`, `summary`, `status`, `anchors`, `domains`, `chat_count`).
- `get_project(project_id)`: Get project metadata and its chronological chat list.
- `list_inbox_chats(limit?)`: List chats not assigned to any project and with `is_one_off = false`.
- `list_all_passports()`: List all cached `ChatPassport` records for global synthesis.
- `list_chats_needing_passport(limit?)`: List chats missing a passport or whose `content_hash` changed, including `title` and a compact `snippet`.

### Write Tools (requires `--allow-write`)
- `upsert_chat_passports(passports[])`: Batch-save extracted `ChatPassport` objects.
- `apply_project_plan(plan, apply_merges?)`: Apply a `ProjectSynthesisPreview` plan while strictly preserving `is_manual = 1` pins and manual project summaries.
- `assign_chat_to_project(project_id, chat_id, pin?)`: Assign or manually pin (`pin: true`) a chat to a project.
- `rebuild_graph()`: Recompute `graph_edges` from passports, projects, tags, and manual links.
- `add_tags(chat_id, tags[])`: Add tags to `annotations/<chat_id>.json`.
- `append_note(chat_id, note_md)`: Append Markdown notes to `annotations/<chat_id>.json`.

---

## Workflow 1: Full AI Project Synthesis (Map-Reduce)

When the user asks to organize chats, extract passports, or run AI synthesis via MCP:

### Pass 1 — Map (Extract Chat Passports)
1. Call `list_chats_needing_passport(limit: 40)` in a loop until it returns `[]`.
2. For each chat in the batch, inspect `title` and `snippet`, then construct a compact passport:
   - `chat_id` and `content_hash`: copy **verbatim** from `list_chats_needing_passport`.
   - `intent`: 1 concise sentence describing the **primary** task solved (ignore brief 1–2 message detours if the chat has a clear main topic).
   - `project_hint`: inferred project/initiative name or `null`.
   - `artifacts`: concrete repo names, crates, hardware boards/models, file paths, or unique domain terms.
   - `domains`: broad areas (e.g. `rust`, `linux`, `llm`, `embedded`, `study`).
   - `continuations`: unique IDs, URLs, or file paths referencing prior work.
   - `is_one_off`: `true` for standalone reference/quick questions; `false` for project/ongoing work.
3. Save each batch with `upsert_chat_passports(passports)`.

### Pass 2 — Reduce (Synthesize Projects)
1. Call `list_projects()` and `list_all_passports()`.
2. Group related chats into global projects (even 2–3 chats if they form a distinct initiative), reuse existing `projects.id` where appropriate, attach cross-disciplinary chats by intent/anchors/dates, and list one-off chats in `one_off_chat_ids`.
3. Build the `plan` object matching `ProjectSynthesisPreview`:
   ```json
   {
     "new_projects": [
       {
         "temp_id": "new_1",
         "name": "Project Name",
         "summary": "3-5 sentence summary covering goal, stack, and key terms.",
         "status": "active",
         "anchors": ["key-crate", "board-name"],
         "domains": ["rust"]
       }
     ],
     "project_updates": [],
     "chat_assignments": [
       { "chat_id": "gemini_...", "project_ref": "new_1", "confidence": 0.92, "reason": "..." }
     ],
     "merge_suggestions": [],
     "one_off_chat_ids": ["gemini_..."],
     "model": "mcp-agent"
   }
   ```
4. Call `apply_project_plan({ plan, apply_merges: false })`. Manual pins (`is_manual = 1`) are never overwritten.

### Pass 3 — Rebuild Graph & Report
1. Call `rebuild_graph()` so `graph_edges` reflects the new passports and projects.
2. Summarize: passports created/updated, projects created/updated, chats assigned, and remaining `Inbox` / `one_off` counts.

---

## Workflow 2: Searching & Answering from the Archive
1. Start with `search_chats(query)` or `list_projects()` + `get_project(project_id)` to locate relevant `chat_id`s.
2. Call `read_chat(chat_id)` for the top matches and `get_related_chats(chat_id)` if deeper context is needed.
3. Cite exact `chat_id`s and titles in your response.
