//! Built-in Model Context Protocol (MCP) server over stdio (JSON-RPC 2.0).

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use connectome_ai::{ApplySynthesisRequest, apply_project_synthesis, build_compact_transcript};
use connectome_core::{
    ArchiveStore, CURRENT_ANNOTATION_SCHEMA, ChatAnnotation, ChatDocument, MarkdownExportOptions,
    export_chat_to_markdown, write_atomic,
};
use connectome_index::{
    CURRENT_PASSPORT_VERSION, ChatPassport, GraphConfig, IndexDb, ProjectLinkRole,
    ProjectLinkSource, SearchQuery, assign_chat_to_project, get_chat_project_context, get_project,
    get_related_chats, list_all_chat_passports, list_chats_needing_passport, list_inbox_chats,
    list_project_chats, list_projects, load_active_messages_for_ai, now_unix_secs,
    pin_chat_to_project, rebuild_graph_edges, search_archive, sync_from_archive,
    upsert_chat_passport,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

const TOOL_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone)]
pub struct McpContext {
    pub store: ArchiveStore,
    pub db: Arc<IndexDb>,
    pub allow_write: bool,
}

impl McpContext {
    pub fn open(archive_dir: PathBuf, cache_dir: PathBuf) -> Result<Self, String> {
        fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;
        let store = ArchiveStore::new(&archive_dir);
        let db = Arc::new(IndexDb::open(cache_dir.join("cache.sqlite")).map_err(|e| e.to_string())?);
        sync_from_archive(&db, &store).map_err(|e| e.to_string())?;
        Ok(Self {
            store,
            db,
            allow_write: false,
        })
    }

    pub fn with_allow_write(mut self, allow: bool) -> Self {
        self.allow_write = allow;
        self
    }
}

#[derive(Debug, Deserialize)]
struct JsonRpcRequest {
    #[allow(dead_code)]
    jsonrpc: Option<String>,
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

#[derive(Debug, Serialize)]
struct JsonRpcResponse {
    jsonrpc: &'static str,
    id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<JsonRpcError>,
}

#[derive(Debug, Serialize)]
struct JsonRpcError {
    code: i64,
    message: String,
}

impl JsonRpcResponse {
    fn ok(id: Value, result: Value) -> Self {
        Self {
            jsonrpc: "2.0",
            id,
            result: Some(result),
            error: None,
        }
    }

    fn err(id: Value, code: i64, message: impl Into<String>) -> Self {
        Self {
            jsonrpc: "2.0",
            id,
            result: None,
            error: Some(JsonRpcError {
                code,
                message: message.into(),
            }),
        }
    }
}

pub async fn run_stdio_loop(ctx: McpContext) -> Result<(), std::io::Error> {
    let stdin = tokio::io::stdin();
    let mut stdout = tokio::io::stdout();
    let mut reader = BufReader::new(stdin).lines();

    while let Some(line) = reader.next_line().await? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(resp_line) = handle_jsonrpc_line(trimmed, &ctx).await {
            stdout.write_all(resp_line.as_bytes()).await?;
            stdout.write_all(b"\n").await?;
            stdout.flush().await?;
        }
    }

    Ok(())
}

pub async fn handle_jsonrpc_line(line: &str, ctx: &McpContext) -> Option<String> {
    let req: JsonRpcRequest = match serde_json::from_str(line) {
        Ok(r) => r,
        Err(e) => {
            let resp = JsonRpcResponse::err(Value::Null, -32700, format!("Parse error: {e}"));
            return serde_json::to_string(&resp).ok();
        }
    };

    // Notifications have no `id` and expect no response.
    let Some(id) = req.id else {
        tracing::debug!("Received notification: {}", req.method);
        return None;
    };

    let resp = match req.method.as_str() {
        "initialize" => JsonRpcResponse::ok(
            id,
            json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {
                    "tools": {}
                },
                "serverInfo": {
                    "name": "connectome-mcp",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }),
        ),
        "ping" => JsonRpcResponse::ok(id, json!({})),
        "tools/list" => JsonRpcResponse::ok(id, json!({ "tools": tool_definitions(ctx.allow_write) })),
        "tools/call" => handle_tool_call(id, req.params, ctx).await,
        other => JsonRpcResponse::err(id, -32601, format!("Method not found: {other}")),
    };

    serde_json::to_string(&resp).ok()
}

fn tool_definitions(allow_write: bool) -> Value {
    let mut tools = vec![
        json!({
            "name": "search_chats",
            "description": "Full-text search (FTS5) across the Connectome chat archive.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Search query text" },
                    "limit": { "type": "integer", "description": "Max hits to return (default 20)", "default": 20 }
                },
                "required": ["query"]
            }
        }),
        json!({
            "name": "read_chat",
            "description": "Export a chat dialogue to Markdown by chat_id.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "chat_id": { "type": "string", "description": "Chat ID (e.g. gemini_c_123)" }
                },
                "required": ["chat_id"]
            }
        }),
        json!({
            "name": "list_tags",
            "description": "List all tags in the archive with usage counts.",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        }),
        json!({
            "name": "get_related_chats",
            "description": "Find related chats from the semantic/manual/tag knowledge graph.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "chat_id": { "type": "string", "description": "Source chat ID" }
                },
                "required": ["chat_id"]
            }
        }),
        json!({
            "name": "list_projects",
            "description": "List all synthesized/manual projects with summaries, anchors, and chat counts.",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        }),
        json!({
            "name": "get_project",
            "description": "Get project details and its chronological list of chats.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "project_id": { "type": "string", "description": "Project ID" }
                },
                "required": ["project_id"]
            }
        }),
        json!({
            "name": "list_inbox_chats",
            "description": "List chats not assigned to any project and not marked as one-off.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "limit": { "type": "integer", "default": 100 }
                }
            }
        }),
        json!({
            "name": "list_all_passports",
            "description": "List all extracted chat passports for global project synthesis.",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        }),
        json!({
            "name": "list_chats_needing_passport",
            "description": "List chats missing a passport, with changed content_hash, outdated passport_version, or all chats if force=true, including full-coverage transcript snippets.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "limit": { "type": "integer", "default": 20 },
                    "force": { "type": "boolean", "default": false }
                }
            }
        }),
        json!({
            "name": "get_chat_project_context",
            "description": "Return a chat's multi-layer passport (with facets) and all linked project/sphere/state contours (primary + facet) with context_note.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "chat_id": { "type": "string" }
                },
                "required": ["chat_id"]
            }
        }),
    ];
    if allow_write {
        tools.push(json!({
            "name": "upsert_chat_passports",
            "description": "Batch-save extracted multi-layer ChatPassport records (with facets, passport_version=2) into SQLite.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "passports": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "chat_id": { "type": "string" },
                                "content_hash": { "type": "string" },
                                "passport_version": { "type": "integer", "default": 2 },
                                "intent": { "type": "string" },
                                "project_hint": { "type": ["string", "null"] },
                                "artifacts": { "type": "array", "items": { "type": "string" } },
                                "domains": { "type": "array", "items": { "type": "string" } },
                                "continuations": { "type": "array", "items": { "type": "string" } },
                                "facets": {
                                    "type": "array",
                                    "items": {
                                        "type": "object",
                                        "properties": {
                                            "kind": { "type": "string", "enum": ["project", "sphere", "state", "one_off"] },
                                            "topic": { "type": "string" },
                                            "summary": { "type": "string" },
                                            "signals": { "type": "array", "items": { "type": "string" } },
                                            "emotional_tone": { "type": ["string", "null"] }
                                        },
                                        "required": ["kind", "topic"]
                                    }
                                },
                                "is_one_off": { "type": "boolean" }
                            },
                            "required": ["chat_id", "content_hash", "intent"]
                        }
                    }
                },
                "required": ["passports"]
            }
        }));
        tools.push(json!({
            "name": "apply_project_plan",
            "description": "Apply a ProjectSynthesisPreview plan (create project/sphere/state contours, update summaries, assign primary+facet links with context_note, mark one_off) while protecting is_manual=1 pins.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "plan": { "type": "object" },
                    "apply_merges": { "type": "boolean", "default": false },
                    "replace_auto_assignments": { "type": "boolean", "default": true }
                },
                "required": ["plan"]
            }
        }));
        tools.push(json!({
            "name": "assign_chat_to_project",
            "description": "Assign or manually pin a chat to a project/sphere/state contour with role ('primary' | 'facet') and optional context_note.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "project_id": { "type": "string" },
                    "chat_id": { "type": "string" },
                    "pin": { "type": "boolean", "default": true },
                    "role": { "type": "string", "enum": ["primary", "facet"], "default": "primary" },
                    "context_note": { "type": ["string", "null"] },
                    "replace_primary": { "type": "boolean", "default": true }
                },
                "required": ["project_id", "chat_id"]
            }
        }));
        tools.push(json!({
            "name": "rebuild_graph",
            "description": "Recompute graph_edges from passports, projects, tags, and manual links.",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        }));
        tools.push(json!({
            "name": "add_tags",
            "description": "Add tags to a chat's annotation (annotations/<chat_id>.json).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "chat_id": { "type": "string" },
                    "tags": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["chat_id", "tags"]
            }
        }));
        tools.push(json!({
            "name": "append_note",
            "description": "Append Markdown text to a chat's annotation notes_md.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "chat_id": { "type": "string" },
                    "note_md": { "type": "string" }
                },
                "required": ["chat_id", "note_md"]
            }
        }));
    }
    Value::Array(tools)
}

async fn handle_tool_call(id: Value, params: Value, ctx: &McpContext) -> JsonRpcResponse {
    let Some(name) = params.get("name").and_then(|v| v.as_str()) else {
        return JsonRpcResponse::err(id, -32602, "Missing tool 'name'");
    };
    let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));

    let ctx_cloned = ctx.clone();
    let name_owned = name.to_string();

    let fut = tokio::task::spawn_blocking(move || execute_tool(&name_owned, &args, &ctx_cloned));

    match tokio::time::timeout(TOOL_TIMEOUT, fut).await {
        Ok(Ok(Ok(text))) => JsonRpcResponse::ok(
            id,
            json!({
                "content": [{ "type": "text", "text": text }],
                "isError": false
            }),
        ),
        Ok(Ok(Err(tool_err))) => JsonRpcResponse::ok(
            id,
            json!({
                "content": [{ "type": "text", "text": tool_err }],
                "isError": true
            }),
        ),
        Ok(Err(join_err)) => JsonRpcResponse::err(id, -32603, format!("Task panic: {join_err}")),
        Err(_) => JsonRpcResponse::err(id, -32603, "Tool execution timed out"),
    }
}

fn execute_tool(name: &str, args: &Value, ctx: &McpContext) -> Result<String, String> {
    match name {
        "search_chats" => {
            let query = args
                .get("query")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "Missing required argument 'query'".to_string())?;
            let limit = args
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(20)
                .min(200) as usize;

            let sq = SearchQuery {
                query: query.to_string(),
                provider: None,
                account_id: None,
                tags: Vec::new(),
                date_from: None,
                date_to: None,
                only_active_branch: true,
                include_thinking: true,
                limit,
                offset: 0,
            };
            let hits = search_archive(&ctx.db, &sq).map_err(|e| e.to_string())?;
            serde_json::to_string_pretty(&hits).map_err(|e| e.to_string())
        }
        "read_chat" => {
            let chat_id = args
                .get("chat_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "Missing required argument 'chat_id'".to_string())?;

            let chat_path = ctx
                .store
                .resolve_safe(&format!("chats/{chat_id}.json"))
                .map_err(|e| e.to_string())?;
            let chat_bytes = fs::read(&chat_path)
                .map_err(|e| format!("Failed to read chat '{chat_id}': {e}"))?;
            let chat: ChatDocument =
                serde_json::from_slice(&chat_bytes).map_err(|e| e.to_string())?;

            let ann_path = ctx
                .store
                .resolve_safe(&format!("annotations/{chat_id}.json"))
                .map_err(|e| e.to_string())?;
            let annotation = if ann_path.exists() {
                fs::read(&ann_path)
                    .ok()
                    .and_then(|b| serde_json::from_slice::<ChatAnnotation>(&b).ok())
            } else {
                None
            };

            export_chat_to_markdown(
                &chat,
                annotation.as_ref(),
                &MarkdownExportOptions::default(),
            )
            .map_err(|e| e.to_string())
        }
        "list_tags" => {
            let tags = ctx.db.list_tags().map_err(|e| e.to_string())?;
            serde_json::to_string_pretty(&tags).map_err(|e| e.to_string())
        }
        "get_related_chats" => {
            let chat_id = args
                .get("chat_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "Missing required argument 'chat_id'".to_string())?;
            let related = get_related_chats(&ctx.db, chat_id, 20).map_err(|e| e.to_string())?;
            serde_json::to_string_pretty(&related).map_err(|e| e.to_string())
        }
        "list_projects" => {
            let projects = list_projects(&ctx.db).map_err(|e| e.to_string())?;
            serde_json::to_string_pretty(&projects).map_err(|e| e.to_string())
        }
        "get_project" => {
            let project_id = args
                .get("project_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "Missing required argument 'project_id'".to_string())?;
            let project = get_project(&ctx.db, project_id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("Project '{project_id}' not found"))?;
            let chats = list_project_chats(&ctx.db, project_id).map_err(|e| e.to_string())?;
            serde_json::to_string_pretty(&json!({ "project": project, "chats": chats }))
                .map_err(|e| e.to_string())
        }
        "list_inbox_chats" => {
            let limit = args
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(100)
                .min(1000) as usize;
            let items = list_inbox_chats(&ctx.db, limit, 0).map_err(|e| e.to_string())?;
            serde_json::to_string_pretty(&items).map_err(|e| e.to_string())
        }
        "list_all_passports" => {
            let passports = list_all_chat_passports(&ctx.db).map_err(|e| e.to_string())?;
            serde_json::to_string_pretty(&passports).map_err(|e| e.to_string())
        }
        "get_chat_project_context" => {
            let chat_id = args
                .get("chat_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "Missing required argument 'chat_id'".to_string())?;
            let pctx = get_chat_project_context(&ctx.db, chat_id).map_err(|e| e.to_string())?;
            serde_json::to_string_pretty(&pctx).map_err(|e| e.to_string())
        }
        "list_chats_needing_passport" => {
            let limit = args
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(20)
                .min(100) as usize;
            let force = args.get("force").and_then(|v| v.as_bool()).unwrap_or(false);
            let pending =
                list_chats_needing_passport(&ctx.db, limit, force).map_err(|e| e.to_string())?;
            let mut out = Vec::with_capacity(pending.len());
            for (chat_id, content_hash, title, updated_at) in pending {
                let msgs = load_active_messages_for_ai(&ctx.db, &chat_id).unwrap_or_default();
                let snippet = build_compact_transcript(&title, &msgs);
                out.push(json!({
                    "chat_id": chat_id,
                    "content_hash": content_hash,
                    "title": title,
                    "updated_at": updated_at,
                    "snippet": snippet,
                }));
            }
            serde_json::to_string_pretty(&out).map_err(|e| e.to_string())
        }
        "upsert_chat_passports" => {
            if !ctx.allow_write {
                return Err("Write tools are disabled (start connectome-mcp with --allow-write)".into());
            }
            let arr = args
                .get("passports")
                .and_then(|v| v.as_array())
                .ok_or_else(|| "Missing required argument 'passports'".to_string())?;
            let mut saved = 0usize;
            for item in arr {
                let mut p: ChatPassport =
                    serde_json::from_value(item.clone()).map_err(|e| e.to_string())?;
                if p.passport_version < 1 {
                    p.passport_version = CURRENT_PASSPORT_VERSION;
                }
                if p.updated_at == 0 {
                    p.updated_at = now_unix_secs();
                }
                upsert_chat_passport(&ctx.db, &p).map_err(|e| e.to_string())?;
                saved += 1;
            }
            serde_json::to_string_pretty(&json!({ "saved": saved })).map_err(|e| e.to_string())
        }
        "apply_project_plan" => {
            if !ctx.allow_write {
                return Err("Write tools are disabled (start connectome-mcp with --allow-write)".into());
            }
            let req: ApplySynthesisRequest =
                serde_json::from_value(args.clone()).map_err(|e| e.to_string())?;
            let report = apply_project_synthesis(&ctx.db, &req).map_err(|e| e.to_string())?;
            serde_json::to_string_pretty(&report).map_err(|e| e.to_string())
        }
        "assign_chat_to_project" => {
            if !ctx.allow_write {
                return Err("Write tools are disabled (start connectome-mcp with --allow-write)".into());
            }
            let project_id = args
                .get("project_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "Missing required argument 'project_id'".to_string())?;
            let chat_id = args
                .get("chat_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "Missing required argument 'chat_id'".to_string())?;
            let pin = args.get("pin").and_then(|v| v.as_bool()).unwrap_or(true);
            let role = args
                .get("role")
                .and_then(|v| v.as_str())
                .map(ProjectLinkRole::from_db)
                .unwrap_or(ProjectLinkRole::Primary);
            let context_note = args.get("context_note").and_then(|v| v.as_str());
            let replace_primary = args
                .get("replace_primary")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            if pin {
                let link = pin_chat_to_project(
                    &ctx.db,
                    project_id,
                    chat_id,
                    role,
                    context_note,
                    replace_primary,
                )
                .map_err(|e| e.to_string())?;
                serde_json::to_string_pretty(&link).map_err(|e| e.to_string())
            } else {
                let assigned = assign_chat_to_project(
                    &ctx.db,
                    chat_id,
                    project_id,
                    0.85,
                    ProjectLinkSource::Incremental,
                    role,
                    context_note,
                )
                .map_err(|e| e.to_string())?;
                serde_json::to_string_pretty(&json!({ "assigned": assigned }))
                    .map_err(|e| e.to_string())
            }
        }
        "rebuild_graph" => {
            if !ctx.allow_write {
                return Err("Write tools are disabled (start connectome-mcp with --allow-write)".into());
            }
            let count = rebuild_graph_edges(&ctx.db, &ctx.store, &GraphConfig::default())
                .map_err(|e| e.to_string())?;
            serde_json::to_string_pretty(&json!({ "edges": count })).map_err(|e| e.to_string())
        }
        "add_tags" => {
            if !ctx.allow_write {
                return Err("Write tools are disabled (start connectome-mcp with --allow-write)".into());
            }
            let chat_id = args
                .get("chat_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "Missing required argument 'chat_id'".to_string())?;
            let tags: Vec<String> = args
                .get("tags")
                .and_then(|v| v.as_array())
                .ok_or_else(|| "Missing required argument 'tags'".to_string())?
                .iter()
                .filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
                .filter(|s| !s.is_empty())
                .collect();

            let ann_path = ctx
                .store
                .resolve_safe(&format!("annotations/{chat_id}.json"))
                .map_err(|e| e.to_string())?;
            let mut ann = if ann_path.exists() {
                let b = fs::read(&ann_path).map_err(|e| e.to_string())?;
                serde_json::from_slice::<ChatAnnotation>(&b).map_err(|e| e.to_string())?
            } else {
                ChatAnnotation {
                    schema_version: CURRENT_ANNOTATION_SCHEMA,
                    chat_id: chat_id.to_string(),
                    custom_title: None,
                    tags: Vec::new(),
                    pinned: false,
                    remote_pinned: false,
                    pinned_node_ids: Vec::new(),
                    notes_md: String::new(),
                    manual_links: Vec::new(),
                    updated_at: chrono::Utc::now(),
                }
            };
            for t in tags {
                if !ann.tags.contains(&t) {
                    ann.tags.push(t);
                }
            }
            ann.updated_at = chrono::Utc::now();
            let json = serde_json::to_vec_pretty(&ann).map_err(|e| e.to_string())?;
            write_atomic(&ann_path, &json).map_err(|e| e.to_string())?;
            sync_from_archive(&ctx.db, &ctx.store).map_err(|e| e.to_string())?;
            serde_json::to_string_pretty(&ann.tags).map_err(|e| e.to_string())
        }
        "append_note" => {
            if !ctx.allow_write {
                return Err("Write tools are disabled (start connectome-mcp with --allow-write)".into());
            }
            let chat_id = args
                .get("chat_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "Missing required argument 'chat_id'".to_string())?;
            let note_md = args
                .get("note_md")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "Missing required argument 'note_md'".to_string())?;

            let ann_path = ctx
                .store
                .resolve_safe(&format!("annotations/{chat_id}.json"))
                .map_err(|e| e.to_string())?;
            let mut ann = if ann_path.exists() {
                let b = fs::read(&ann_path).map_err(|e| e.to_string())?;
                serde_json::from_slice::<ChatAnnotation>(&b).map_err(|e| e.to_string())?
            } else {
                ChatAnnotation {
                    schema_version: CURRENT_ANNOTATION_SCHEMA,
                    chat_id: chat_id.to_string(),
                    custom_title: None,
                    tags: Vec::new(),
                    pinned: false,
                    remote_pinned: false,
                    pinned_node_ids: Vec::new(),
                    notes_md: String::new(),
                    manual_links: Vec::new(),
                    updated_at: chrono::Utc::now(),
                }
            };
            if ann.notes_md.trim().is_empty() {
                ann.notes_md = note_md.to_string();
            } else {
                ann.notes_md = format!("{}\n\n{}", ann.notes_md.trim_end(), note_md);
            }
            ann.updated_at = chrono::Utc::now();
            let json = serde_json::to_vec_pretty(&ann).map_err(|e| e.to_string())?;
            write_atomic(&ann_path, &json).map_err(|e| e.to_string())?;
            sync_from_archive(&ctx.db, &ctx.store).map_err(|e| e.to_string())?;
            Ok("Note appended.".to_string())
        }
        other => Err(format!("Unknown tool: {other}")),
    }
}
