//! Built-in Model Context Protocol (MCP) server over stdio (JSON-RPC 2.0).

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use connectome_core::{
    ArchiveStore, CURRENT_ANNOTATION_SCHEMA, ChatAnnotation, ChatDocument, MarkdownExportOptions,
    export_chat_to_markdown, write_atomic,
};
use connectome_index::{
    IndexDb, SearchQuery, get_related_chats, search_archive, sync_from_archive,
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
    ];
    if allow_write {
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
