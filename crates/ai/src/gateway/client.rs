//! Minimal MCP client: stdio and Streamable HTTP transports.

use std::collections::BTreeMap;
#[cfg(not(target_os = "android"))]
use std::collections::{HashMap, VecDeque};
#[cfg(not(target_os = "android"))]
use std::path::{Path, PathBuf};
#[cfg(not(target_os = "android"))]
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
#[cfg(not(target_os = "android"))]
use std::sync::Arc;
use std::time::Duration;

use reqwest::header::{ACCEPT, CONTENT_TYPE};
use serde_json::{Value, json};
#[cfg(not(target_os = "android"))]
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
#[cfg(not(target_os = "android"))]
use tokio::process::{Child, ChildStdin, Command};
#[cfg(not(target_os = "android"))]
use tokio::sync::oneshot;
#[cfg(not(target_os = "android"))]
use tokio::task::JoinHandle;

#[cfg(not(target_os = "android"))]
use super::GATEWAY_CHILD_ENV;
use super::{GATEWAY_HEADER, GatewayError, McpTransport};

const PROTOCOL_VERSION: &str = "2025-06-18";
/// Generous because `npx`/`uvx` may download the server on first start.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(90);
const MAX_TOOL_PAGES: usize = 50;
#[cfg(not(target_os = "android"))]
const STDERR_TAIL_LINES: usize = 8;

#[cfg(not(target_os = "android"))]
type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Value>>>>;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) struct McpClient {
    next_id: AtomicU64,
    kind: Kind,
}

enum Kind {
    #[cfg(not(target_os = "android"))]
    Stdio(StdioConn),
    Http(HttpConn),
}

impl McpClient {
    pub(super) async fn connect(transport: &McpTransport) -> Result<Self, GatewayError> {
        let kind = match transport {
            #[cfg(not(target_os = "android"))]
            McpTransport::Stdio { command, args, env, cwd } => {
                Kind::Stdio(StdioConn::spawn(command, args, env, cwd.as_deref())?)
            }
            #[cfg(target_os = "android")]
            McpTransport::Stdio { .. } => {
                return Err(GatewayError::Spawn(
                    "stdio MCP transports are not available on Android".to_string(),
                ));
            }
            McpTransport::Http { url, headers } => Kind::Http(HttpConn::new(url, headers)?),
        };
        let client = Self { next_id: AtomicU64::new(1), kind };
        let init = client
            .request(
                "initialize",
                json!({
                    "protocolVersion": PROTOCOL_VERSION,
                    "capabilities": {},
                    "clientInfo": { "name": "connectome-gateway", "version": env!("CARGO_PKG_VERSION") }
                }),
                CONNECT_TIMEOUT,
            )
            .await?;
        #[cfg_attr(target_os = "android", allow(irrefutable_let_patterns))]
        if let Kind::Http(h) = &client.kind {
            let version = init["protocolVersion"].as_str().unwrap_or(PROTOCOL_VERSION);
            lock(&h.session).protocol = Some(version.to_string());
        }
        client.notify("notifications/initialized", json!({})).await?;
        Ok(client)
    }

    pub(super) fn is_closed(&self) -> bool {
        match &self.kind {
            #[cfg(not(target_os = "android"))]
            Kind::Stdio(s) => s.closed.load(Ordering::Acquire),
            Kind::Http(h) => h.expired.load(Ordering::Acquire),
        }
    }

    pub(super) async fn list_tools(&self, timeout: Duration) -> Result<Vec<Value>, GatewayError> {
        let mut tools = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..MAX_TOOL_PAGES {
            let params = cursor.as_ref().map_or_else(|| json!({}), |c| json!({ "cursor": c }));
            let mut page = self.request("tools/list", params, timeout).await?;
            if let Some(Value::Array(items)) = page.get_mut("tools").map(Value::take) {
                tools.extend(items);
            }
            cursor = page["nextCursor"].as_str().map(str::to_string);
            if cursor.is_none() {
                break;
            }
        }
        Ok(tools)
    }

    pub(super) async fn call_tool(
        &self,
        name: &str,
        args: &Value,
        timeout: Duration,
    ) -> Result<Value, GatewayError> {
        self.request("tools/call", json!({ "name": name, "arguments": args }), timeout)
            .await
    }

    async fn notify(&self, method: &str, params: Value) -> Result<(), GatewayError> {
        let msg = json!({ "jsonrpc": "2.0", "method": method, "params": params });
        match &self.kind {
            #[cfg(not(target_os = "android"))]
            Kind::Stdio(s) => write_line(&s.stdin, &msg).await,
            Kind::Http(h) => match tokio::time::timeout(CONNECT_TIMEOUT, h.post(&msg)).await {
                Ok(res) => res.map(|_| ()),
                Err(_) => Err(GatewayError::Timeout(CONNECT_TIMEOUT.as_secs())),
            },
        }
    }

    async fn request(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, GatewayError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let msg = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        let fut = async {
            match &self.kind {
                #[cfg(not(target_os = "android"))]
                Kind::Stdio(s) => s.exchange(id, &msg).await,
                Kind::Http(h) => h.exchange(id, &msg).await,
            }
        };
        let mut resp = match tokio::time::timeout(timeout, fut).await {
            Ok(res) => res?,
            Err(_) => {
                // The spec forbids cancelling `initialize`.
                #[cfg(not(target_os = "android"))]
                if method != "initialize" && matches!(self.kind, Kind::Stdio(_)) {
                    let params = json!({ "requestId": id, "reason": "timeout" });
                    let cancel = self.notify("notifications/cancelled", params);
                    let _ = tokio::time::timeout(Duration::from_secs(1), cancel).await;
                }
                let _ = method;
                return Err(GatewayError::Timeout(timeout.as_secs()));
            }
        };
        if let Some(err) = resp.get("error") {
            return Err(GatewayError::Rpc {
                code: err["code"].as_i64().unwrap_or(0),
                message: err["message"].as_str().unwrap_or("unknown error").to_string(),
            });
        }
        Ok(resp["result"].take())
    }
}

fn is_response_to(msg: &Value, id: u64) -> bool {
    msg.get("method").is_none() && msg["id"].as_u64() == Some(id)
}

// ---------------------------------------------------------------- stdio

#[cfg(not(target_os = "android"))]
type SharedStdin = Arc<tokio::sync::Mutex<ChildStdin>>;

#[cfg(not(target_os = "android"))]
struct StdioConn {
    stdin: SharedStdin,
    pending: Pending,
    closed: Arc<AtomicBool>,
    stderr_tail: Arc<Mutex<VecDeque<String>>>,
    tasks: [JoinHandle<()>; 2],
    /// Killed on drop.
    _child: Child,
}

#[cfg(not(target_os = "android"))]
impl Drop for StdioConn {
    fn drop(&mut self) {
        // The reader holds a clone of stdin; aborting it lets the pipe close, so a server started
        // through a `.cmd` shim sees EOF even though only the shim is killed.
        for t in &self.tasks {
            t.abort();
        }
    }
}

/// Removes the waiter if the request future is dropped (timeout, disconnected HTTP client).
#[cfg(not(target_os = "android"))]
struct PendingGuard<'a>(&'a Pending, u64);

#[cfg(not(target_os = "android"))]
impl Drop for PendingGuard<'_> {
    fn drop(&mut self) {
        lock(self.0).remove(&self.1);
    }
}

#[cfg(not(target_os = "android"))]
impl StdioConn {
    fn spawn(
        command: &str,
        args: &[String],
        env: &BTreeMap<String, String>,
        cwd: Option<&str>,
    ) -> Result<Self, GatewayError> {
        let path_var = env
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("PATH"))
            .map(|(_, v)| v.into())
            .or_else(|| std::env::var_os("PATH"));
        let mut cmd = Command::new(resolve_command(command.trim(), path_var.as_deref()));
        // Our own settings include the Bearer token: do not hand them to third-party servers.
        for (key, _) in std::env::vars_os() {
            if key.to_string_lossy().starts_with("CONNECTOME_") {
                cmd.env_remove(key);
            }
        }
        cmd.args(args)
            .envs(env)
            .env(GATEWAY_CHILD_ENV, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        if let Some(dir) = cwd.map(str::trim).filter(|d| !d.is_empty()) {
            cmd.current_dir(dir);
        }
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW

        let mut child = cmd
            .spawn()
            .map_err(|e| GatewayError::Spawn(format!("cannot start '{command}': {e}")))?;
        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err(GatewayError::Spawn("child pipes are unavailable".to_string()));
        };

        let stdin: SharedStdin = Arc::new(tokio::sync::Mutex::new(stdin));
        let pending = Pending::default();
        let closed = Arc::new(AtomicBool::new(false));
        let stderr_tail = Arc::new(Mutex::new(VecDeque::new()));

        let reader = tokio::spawn(read_stdout(
            BufReader::new(stdout),
            stdin.clone(),
            pending.clone(),
            closed.clone(),
        ));
        let tail = stderr_tail.clone();
        let logger = tokio::spawn(async move {
            let mut reader = BufReader::new(stderr);
            let mut buf = Vec::new();
            while matches!(reader.read_until(b'\n', &mut buf).await, Ok(n) if n > 0) {
                let line = String::from_utf8_lossy(&buf).trim().to_string();
                buf.clear();
                tracing::debug!(target: "mcp_gateway", "server stderr: {line}");
                let mut tail = lock(&tail);
                if tail.len() == STDERR_TAIL_LINES {
                    tail.pop_front();
                }
                tail.push_back(line);
            }
        });

        Ok(Self {
            stdin,
            pending,
            closed,
            stderr_tail,
            tasks: [reader, logger],
            _child: child,
        })
    }

    async fn exchange(&self, id: u64, msg: &Value) -> Result<Value, GatewayError> {
        let (tx, rx) = oneshot::channel();
        lock(&self.pending).insert(id, tx);
        let _guard = PendingGuard(&self.pending, id);
        // Checked after the insert: the reader sets the flag first and then drops all waiters.
        if self.closed.load(Ordering::Acquire) {
            return Err(self.closed_error().await);
        }
        if write_line(&self.stdin, msg).await.is_err() {
            return Err(self.closed_error().await);
        }
        match rx.await {
            Ok(resp) => Ok(resp),
            Err(_) => Err(self.closed_error().await),
        }
    }

    async fn closed_error(&self) -> GatewayError {
        // Let the stderr task catch up with a process that has just exited.
        tokio::time::sleep(Duration::from_millis(100)).await;
        let tail: Vec<String> = lock(&self.stderr_tail).iter().cloned().collect();
        GatewayError::Closed(tail.join("\n"))
    }
}

#[cfg(not(target_os = "android"))]
async fn write_line(stdin: &SharedStdin, msg: &Value) -> Result<(), GatewayError> {
    let mut line = msg.to_string();
    line.push('\n');
    let mut stdin = stdin.lock().await;
    let res = async {
        stdin.write_all(line.as_bytes()).await?;
        stdin.flush().await
    };
    res.await.map_err(|e| GatewayError::Closed(e.to_string()))
}

#[cfg(not(target_os = "android"))]
async fn read_stdout(
    mut reader: BufReader<tokio::process::ChildStdout>,
    stdin: SharedStdin,
    pending: Pending,
    closed: Arc<AtomicBool>,
) {
    let mut buf = Vec::new();
    while matches!(reader.read_until(b'\n', &mut buf).await, Ok(n) if n > 0) {
        let parsed = serde_json::from_slice::<Value>(&buf);
        buf.clear();
        let Ok(msg) = parsed else {
            tracing::debug!(target: "mcp_gateway", "ignoring non-JSON stdout line");
            continue;
        };
        if let Some(method) = msg["method"].as_str() {
            // Server-to-client request; we advertise no capabilities, so only `ping` is valid.
            if let Some(id) = msg.get("id") {
                let reply = if method == "ping" {
                    json!({ "jsonrpc": "2.0", "id": id, "result": {} })
                } else {
                    json!({ "jsonrpc": "2.0", "id": id,
                            "error": { "code": -32601, "message": "Method not found" } })
                };
                let _ = write_line(&stdin, &reply).await;
            }
        } else if let Some(id) = msg["id"].as_u64() {
            let waiter = lock(&pending).remove(&id);
            if let Some(tx) = waiter {
                let _ = tx.send(msg);
            }
        }
    }
    closed.store(true, Ordering::Release);
    lock(&pending).clear();
}

/// `CreateProcess` only finds `.exe` files, while `npx`, `uvx` wrappers etc. are `.cmd` shims.
/// Rust escapes arguments for `.cmd`/`.bat` safely once the full path is known.
#[cfg(not(target_os = "android"))]
pub(crate) fn resolve_command(command: &str, path_var: Option<&std::ffi::OsStr>) -> PathBuf {
    let direct = PathBuf::from(command);
    if !cfg!(windows) || direct.extension().is_some() {
        return direct;
    }
    let with_ext = |base: &Path| {
        ["exe", "cmd", "bat"]
            .iter()
            .map(|ext| base.with_extension(ext))
            .find(|p| p.is_file())
    };
    if direct.components().count() > 1 {
        return with_ext(&direct).unwrap_or(direct);
    }
    path_var
        .into_iter()
        .flat_map(std::env::split_paths)
        .find_map(|dir| with_ext(&dir.join(command)))
        .unwrap_or(direct)
}

// ---------------------------------------------------------------- Streamable HTTP

#[derive(Default)]
struct HttpSession {
    id: Option<String>,
    protocol: Option<String>,
}

struct HttpConn {
    http: reqwest::Client,
    url: String,
    headers: BTreeMap<String, String>,
    session: Mutex<HttpSession>,
    expired: AtomicBool,
}

impl HttpConn {
    fn new(url: &str, headers: &BTreeMap<String, String>) -> Result<Self, GatewayError> {
        // Custom headers hold tokens and reqwest would forward them across a redirect.
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(15))
            .build()
            .map_err(http_err)?;
        Ok(Self {
            http,
            url: url.to_string(),
            headers: headers.clone(),
            session: Mutex::default(),
            expired: AtomicBool::new(false),
        })
    }

    async fn post(&self, msg: &Value) -> Result<reqwest::Response, GatewayError> {
        let mut req = self.http.post(&self.url);
        for (k, v) in &self.headers {
            req = req.header(k, v);
        }
        req = req
            .header(CONTENT_TYPE, "application/json")
            .header(ACCEPT, "application/json, text/event-stream")
            .header(GATEWAY_HEADER, "1");
        let had_session = {
            let s = lock(&self.session);
            if let Some(id) = &s.id {
                req = req.header("Mcp-Session-Id", id);
            }
            if let Some(v) = &s.protocol {
                req = req.header("MCP-Protocol-Version", v);
            }
            s.id.is_some()
        };
        let resp = req.body(msg.to_string()).send().await.map_err(http_err)?;
        let status = resp.status();
        if status == reqwest::StatusCode::NOT_FOUND && had_session {
            self.expired.store(true, Ordering::Release);
            return Err(GatewayError::SessionExpired);
        }
        if !status.is_success() {
            return Err(GatewayError::Http(format!("server returned HTTP {status}")));
        }
        if let Some(id) = resp.headers().get("Mcp-Session-Id").and_then(|v| v.to_str().ok()) {
            lock(&self.session).id = Some(id.to_string());
        }
        Ok(resp)
    }

    async fn exchange(&self, id: u64, msg: &Value) -> Result<Value, GatewayError> {
        let mut resp = self.post(msg).await?;
        let is_sse = resp
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.to_ascii_lowercase().starts_with("text/event-stream"));
        if !is_sse {
            let body = resp.bytes().await.map_err(http_err)?;
            return serde_json::from_slice::<Value>(&body)
                .ok()
                .filter(|v| is_response_to(v, id))
                .ok_or_else(|| GatewayError::Http("unexpected response body".to_string()));
        }
        let mut parser = SseParser::default();
        while let Some(chunk) = resp.chunk().await.map_err(http_err)? {
            for data in parser.push(&chunk) {
                if let Ok(v) = serde_json::from_str::<Value>(&data)
                    && is_response_to(&v, id)
                {
                    return Ok(v);
                }
            }
        }
        Err(GatewayError::Http("stream ended without a response".to_string()))
    }
}

/// The URL may carry a key in its query string, so it is stripped from messages.
fn http_err(e: reqwest::Error) -> GatewayError {
    GatewayError::Http(e.without_url().to_string())
}

#[derive(Default)]
struct SseParser {
    buf: Vec<u8>,
    data: Vec<String>,
}

impl SseParser {
    /// Feeds raw bytes and returns the `data` of every completed event.
    fn push(&mut self, chunk: &[u8]) -> Vec<String> {
        let mut events = Vec::new();
        self.buf.extend_from_slice(chunk);
        while let Some(pos) = self.buf.iter().position(|b| *b == b'\n') {
            let raw: Vec<u8> = self.buf.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&raw);
            let line = line.trim_end_matches(['\r', '\n']);
            if line.is_empty() {
                if !self.data.is_empty() {
                    events.push(std::mem::take(&mut self.data).join("\n"));
                }
            } else if let Some(rest) = line.strip_prefix("data:") {
                self.data.push(rest.strip_prefix(' ').unwrap_or(rest).to_string());
            }
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sse_parser_handles_split_chunks_and_crlf() {
        let mut p = SseParser::default();
        let text = ": hi\r\nevent: message\r\ndata: {\"a\":\"ё\"}\r\n\r\ndata: 1\ndata: 2\n\n";
        let mut got = Vec::new();
        for b in text.as_bytes() {
            got.extend(p.push(&[*b]));
        }
        assert_eq!(got, vec!["{\"a\":\"ё\"}".to_string(), "1\n2".to_string()]);
    }
}
