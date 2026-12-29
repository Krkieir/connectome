//! Built-in Model Context Protocol (MCP) server over stdio and Streamable HTTP (JSON-RPC 2.0).
//! Uses the shared tool registry and executor from `connectome_ai`.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use connectome_ai::{
    McpGateway, ToolContext, execute_shared_tool, generate_wiki_index, read_wiki_log, shared_tool_definitions,
};
use connectome_core::ArchiveStore;
use connectome_index::{
    IndexDb, list_all_chat_passports, list_inbox_chats, list_projects, sync_from_archive,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Stdout};
use tokio::sync::Mutex;
use tokio::task::JoinSet;

const TOOL_TIMEOUT: Duration = Duration::from_secs(30);
const DRAIN_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Clone)]
pub struct McpContext {
    pub store: ArchiveStore,
    pub db: Arc<IndexDb>,
    pub allow_write: bool,
    /// External MCP servers re-exposed by this one. `allow_write` does not apply to them: each
    /// external tool is allowed individually in the gateway config.
    pub gateway: Option<Arc<McpGateway>>,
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
            gateway: None,
        })
    }

    pub fn from_shared(store: ArchiveStore, db: Arc<IndexDb>, allow_write: bool) -> Self {
        Self {
            store,
            db,
            allow_write,
            gateway: None,
        }
    }

    pub fn with_allow_write(mut self, allow: bool) -> Self {
        self.allow_write = allow;
        self
    }

    pub fn with_gateway(mut self, gateway: Option<Arc<McpGateway>>) -> Self {
        self.gateway = gateway;
        self
    }

    fn as_tool_ctx(&self) -> ToolContext {
        ToolContext {
            store: self.store.clone(),
            db: self.db.clone(),
            allow_write: self.allow_write,
            scope_project_id: None,
        }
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
    let stdout = Arc::new(Mutex::new(tokio::io::stdout()));
    let mut reader = BufReader::new(stdin).lines();
    let mut external = JoinSet::new();

    while let Some(line) = reader.next_line().await? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        while external.try_join_next().is_some() {}
        if ctx.gateway.is_some() && waits_for_gateway(trimmed) {
            // External servers can take minutes; keep answering other requests meanwhile.
            let (line, ctx, stdout) = (trimmed.to_string(), ctx.clone(), stdout.clone());
            external.spawn(async move {
                if let Some(resp) = handle_jsonrpc_line(&line, &ctx).await
                    && let Err(e) = write_response(&stdout, &resp).await
                {
                    tracing::warn!("Cannot write MCP response: {e}");
                }
            });
        } else if let Some(resp) = handle_jsonrpc_line(trimmed, &ctx).await {
            write_response(&stdout, &resp).await?;
        }
    }

    // Input is closed: give requests that are already running a chance to answer.
    let drain = async { while external.join_next().await.is_some() {} };
    let _ = tokio::time::timeout(DRAIN_TIMEOUT, drain).await;
    Ok(())
}

async fn write_response(stdout: &Mutex<Stdout>, resp: &str) -> Result<(), std::io::Error> {
    let mut out = stdout.lock().await;
    out.write_all(resp.as_bytes()).await?;
    out.write_all(b"\n").await?;
    out.flush().await
}

fn waits_for_gateway(line: &str) -> bool {
    serde_json::from_str::<Value>(line).is_ok_and(|req| match req["method"].as_str() {
        Some("tools/list") => true,
        Some("tools/call") => req["params"]["name"]
            .as_str()
            .is_some_and(McpGateway::is_gateway_tool_name),
        _ => false,
    })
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
                    "tools": {},
                    "resources": {},
                    "prompts": {}
                },
                "serverInfo": {
                    "name": "connectome-mcp",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }),
        ),
        "ping" => JsonRpcResponse::ok(id, json!({})),
        "tools/list" => {
            let mut tools = shared_tool_definitions(ctx.allow_write);
            if let (Some(gw), Value::Array(list)) = (&ctx.gateway, &mut tools) {
                list.extend(gw.list_tools(false).await);
            }
            JsonRpcResponse::ok(id, json!({ "tools": tools }))
        }
        "tools/call" => handle_tool_call(id, req.params, ctx).await,
        "resources/list" => JsonRpcResponse::ok(id, json!({ "resources": resources_list() })),
        "resources/read" => handle_resource_read(id, req.params, ctx).await,
        "prompts/list" => JsonRpcResponse::ok(id, json!({ "prompts": prompts_list() })),
        "prompts/get" => handle_prompt_get(id, req.params),
        other => JsonRpcResponse::err(id, -32601, format!("Method not found: {other}")),
    };

    serde_json::to_string(&resp).ok()
}

fn resources_list() -> Value {
    json!([
        {
            "uri": "connectome://stats",
            "name": "Archive Statistics",
            "description": "Counts of chats, messages, contours, and Inbox items.",
            "mimeType": "application/json"
        },
        {
            "uri": "connectome://projects",
            "name": "Contours (Projects / Spheres / States)",
            "description": "All v7 contours with anchors, domains, status, and chat counts.",
            "mimeType": "application/json"
        },
        {
            "uri": "connectome://passports",
            "name": "Chat Passports",
            "description": "Extracted structured passports and facets for archived chats.",
            "mimeType": "application/json"
        },
        {
            "uri": "connectome://wiki/index",
            "name": "LLM Wiki Index",
            "description": "Compact Markdown map of contours, communities, and bridge chats.",
            "mimeType": "text/markdown"
        },
        {
            "uri": "connectome://wiki/log",
            "name": "LLM Wiki Log",
            "description": "Timestamped journal of decisions and corrections.",
            "mimeType": "text/markdown"
        }
    ])
}

async fn handle_resource_read(id: Value, params: Value, ctx: &McpContext) -> JsonRpcResponse {
    let Some(uri) = params.get("uri").and_then(Value::as_str) else {
        return JsonRpcResponse::err(id, -32602, "Missing 'uri' parameter");
    };
    let uri = uri.to_string();
    let ctx_c = ctx.clone();
    let res = tokio::task::spawn_blocking(move || -> Result<(String, String), String> {
        let _ = sync_from_archive(&ctx_c.db, &ctx_c.store);
        match uri.as_str() {
            "connectome://stats" => {
                let stats = ctx_c.db.get_stats().map_err(|e| e.to_string())?;
                let projects = list_projects(&ctx_c.db).map_err(|e| e.to_string())?;
                let inbox = list_inbox_chats(&ctx_c.db, 5000, 0).map_err(|e| e.to_string())?;
                let text = serde_json::to_string_pretty(&json!({
                    "total_chats": stats.total_chats,
                    "total_messages": stats.total_messages,
                    "total_projects": projects.len(),
                    "inbox_count": inbox.len(),
                }))
                .map_err(|e| e.to_string())?;
                Ok(("application/json".to_string(), text))
            }
            "connectome://projects" => {
                let projects = list_projects(&ctx_c.db).map_err(|e| e.to_string())?;
                let text = serde_json::to_string_pretty(&projects).map_err(|e| e.to_string())?;
                Ok(("application/json".to_string(), text))
            }
            "connectome://passports" => {
                let passports = list_all_chat_passports(&ctx_c.db).map_err(|e| e.to_string())?;
                let text = serde_json::to_string_pretty(&passports).map_err(|e| e.to_string())?;
                Ok(("application/json".to_string(), text))
            }
            "connectome://wiki/index" => {
                let md = generate_wiki_index(&ctx_c.db).map_err(|e| e.to_string())?;
                Ok(("text/markdown".to_string(), md))
            }
            "connectome://wiki/log" => Ok(("text/markdown".to_string(), read_wiki_log(&ctx_c.store))),
            other => Err(format!("Resource not found: {other}")),
        }
    })
    .await;

    match res {
        Ok(Ok((mime, text))) => JsonRpcResponse::ok(
            id,
            json!({
                "contents": [{
                    "uri": params.get("uri").and_then(Value::as_str).unwrap_or(""),
                    "mimeType": mime,
                    "text": text
                }]
            }),
        ),
        Ok(Err(msg)) => JsonRpcResponse::err(id, -32002, msg),
        Err(e) => JsonRpcResponse::err(id, -32603, e.to_string()),
    }
}

fn prompts_list() -> Value {
    json!([
        {
            "name": "inbox_triage",
            "description": "Triage unassigned Inbox chats across project, sphere, and state contours (or mark one-off)."
        },
        {
            "name": "project_synthesis",
            "description": "Synthesize multi-layer contours (project / sphere / state) from chat passports without swallowing concrete projects into broad spheres."
        },
        {
            "name": "weekly_digest",
            "description": "Build a concise digest of recent chats, active contours, communities, and bridge chats."
        }
    ])
}

fn handle_prompt_get(id: Value, params: Value) -> JsonRpcResponse {
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    let text = match name {
        "inbox_triage" => {
            "Call `list_projects` and `list_inbox_chats`. For each Inbox chat, inspect `get_chat_project_context` and suggest either a primary contour (`project`/`sphere`/`state`), secondary facet links, or `mark_chat_one_off`."
        }
        "project_synthesis" => {
            "Call `get_wiki_index` and `list_all_passports`. Propose concrete `project` contours first, keep `sphere` and `state` as secondary `facet` links where appropriate, and validate with `apply_project_plan` warnings before confirming."
        }
        "weekly_digest" => {
            "Call `list_recent_chats`, `get_graph_overview`, and `get_wiki_index`. Summarize the week's main threads, cross-contour bridge chats, and open next steps."
        }
        other => return JsonRpcResponse::err(id, -32602, format!("Unknown prompt: {other}")),
    };
    JsonRpcResponse::ok(
        id,
        json!({
            "messages": [{
                "role": "user",
                "content": { "type": "text", "text": text }
            }]
        }),
    )
}

async fn handle_tool_call(id: Value, params: Value, ctx: &McpContext) -> JsonRpcResponse {
    let Some(name) = params.get("name").and_then(Value::as_str) else {
        return JsonRpcResponse::err(id, -32602, "Missing tool name");
    };
    let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
    if let Some(gw) = ctx.gateway.as_ref().filter(|_| McpGateway::is_gateway_tool_name(name)) {
        return match gw.call_tool(name, &args, false).await {
            Ok(result) => JsonRpcResponse::ok(id, result),
            Err(e) => JsonRpcResponse::ok(
                id,
                json!({
                    "content": [{ "type": "text", "text": e.to_string() }],
                    "isError": true
                }),
            ),
        };
    }
    let tool_name = name.to_string();
    let tool_ctx = ctx.as_tool_ctx();

    let fut = tokio::task::spawn_blocking(move || {
        // Lightweight delta check so external agents always see fresh disk changes.
        if tool_name != "sync_index" {
            let _ = sync_from_archive(&tool_ctx.db, &tool_ctx.store);
        }
        execute_shared_tool(&tool_ctx, &tool_name, &args)
    });

    match tokio::time::timeout(TOOL_TIMEOUT, fut).await {
        Ok(Ok(Ok(value))) => {
            let text = serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string());
            JsonRpcResponse::ok(
                id,
                json!({
                    "content": [{ "type": "text", "text": text }],
                    "isError": false
                }),
            )
        }
        Ok(Ok(Err(err_msg))) => JsonRpcResponse::ok(
            id,
            json!({
                "content": [{ "type": "text", "text": err_msg }],
                "isError": true
            }),
        ),
        Ok(Err(join_err)) => JsonRpcResponse::err(id, -32603, format!("Task failed: {join_err}")),
        Err(_) => JsonRpcResponse::err(id, -32000, "Tool execution timed out"),
    }
}
