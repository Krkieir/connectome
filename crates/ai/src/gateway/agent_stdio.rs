//! Stdio MCP server for CLI agents started by Connectome. It offers only the external tools the
//! user exposed to agents and has no access to the archive. The host program serves it itself when
//! started with [`AGENT_GATEWAY_ARG`], so no second executable has to be installed.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::Mutex;
use tokio::task::JoinSet;

use super::{GATEWAY_CHILD_ENV, McpGateway};

/// First argument of the host program, followed by the cache directory.
pub const AGENT_GATEWAY_ARG: &str = "mcp-agent-gateway";
const DRAIN_TIMEOUT: Duration = Duration::from_secs(5);

/// The cache directory when this process was started as the agents' MCP server. Programs that start
/// CLI agents must check this first in `main`, before anything can write to stdout.
pub fn agent_gateway_request() -> Option<PathBuf> {
    let mut args = std::env::args_os().skip(1);
    if args.next()? != AGENT_GATEWAY_ARG {
        return None;
    }
    args.next().map(PathBuf::from)
}

pub async fn run_agent_gateway(cache_dir: PathBuf) -> std::io::Result<()> {
    // Started by another gateway: re-exposing external servers again could recurse forever.
    if std::env::var_os(GATEWAY_CHILD_ENV).is_some() {
        return Err(std::io::Error::other("the agent gateway cannot run inside another gateway"));
    }
    let gateway = Arc::new(McpGateway::new(&cache_dir));
    serve_agent_gateway(gateway, tokio::io::stdin(), tokio::io::stdout()).await
}

pub async fn serve_agent_gateway<R, W>(
    gateway: Arc<McpGateway>,
    input: R,
    output: W,
) -> std::io::Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let output = Arc::new(Mutex::new(output));
    let mut lines = BufReader::new(input).lines();
    let mut running = JoinSet::new();
    while let Some(line) = lines.next_line().await? {
        while running.try_join_next().is_some() {}
        if line.trim().is_empty() {
            continue;
        }
        // External servers can take minutes; keep answering other requests meanwhile.
        let (gateway, output) = (gateway.clone(), output.clone());
        running.spawn(async move {
            let Some(response) = answer(&gateway, &line).await else {
                return;
            };
            let mut out = output.lock().await;
            let written = async {
                out.write_all(format!("{response}\n").as_bytes()).await?;
                out.flush().await
            };
            if let Err(e) = written.await {
                tracing::warn!("Cannot write MCP response: {e}");
            }
        });
    }
    let drain = async { while running.join_next().await.is_some() {} };
    let _ = tokio::time::timeout(DRAIN_TIMEOUT, drain).await;
    Ok(())
}

async fn answer(gateway: &McpGateway, line: &str) -> Option<Value> {
    let error = |id: Value, code: i64, message: String| {
        json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
    };
    let req: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => return Some(error(Value::Null, -32700, format!("Parse error: {e}"))),
    };
    // Notifications have no `id` and expect no response.
    let id = req.get("id")?.clone();
    let result = match req["method"].as_str().unwrap_or_default() {
        "initialize" => json!({
            "protocolVersion": "2024-11-05",
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "connectome", "version": env!("CARGO_PKG_VERSION") }
        }),
        "ping" => json!({}),
        "tools/list" => json!({ "tools": gateway.list_tools(true).await }),
        "tools/call" => {
            let Some(name) = req["params"]["name"].as_str() else {
                return Some(error(id, -32602, "Missing tool name".to_string()));
            };
            let args = match &req["params"]["arguments"] {
                Value::Null => json!({}),
                args => args.clone(),
            };
            match gateway.call_tool(name, &args, true).await {
                Ok(result) => result,
                Err(e) => json!({
                    "content": [{ "type": "text", "text": e.to_string() }],
                    "isError": true
                }),
            }
        }
        other => return Some(error(id, -32601, format!("Method not found: {other}"))),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}
