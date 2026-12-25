//! The gateway drives a real child process: another `connectome-mcp` plays the external server.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use connectome_ai::{
    GatewayError, McpGateway, McpGatewayConfig, McpServerConfig, McpTransport, serve_agent_gateway,
};
use connectome_core::ArchiveStore;
use connectome_mcp::{McpContext, handle_jsonrpc_line};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

const BIN: &str = env!("CARGO_BIN_EXE_connectome-mcp");

fn temp_base(tag: &str) -> PathBuf {
    let nanos = chrono::Utc::now().timestamp_nanos_opt().unwrap_or(1);
    let dir = std::env::temp_dir().join(format!("{tag}_{}_{nanos}", std::process::id()));
    fs::create_dir_all(dir.join("cache")).expect("mkdir");
    ArchiveStore::new(dir.join("archive")).ensure_layout().expect("layout");
    dir
}

fn dir_args(base: &Path) -> Vec<String> {
    vec![
        "--archive-dir".into(),
        base.join("archive").to_string_lossy().into_owned(),
        "--cache-dir".into(),
        base.join("cache").to_string_lossy().into_owned(),
    ]
}

fn stdio_server(id: &str, base: &Path, tools: &[&str]) -> McpServerConfig {
    McpServerConfig {
        id: id.to_string(),
        enabled: true,
        transport: McpTransport::Stdio {
            command: BIN.to_string(),
            args: dir_args(base),
            env: Default::default(),
            cwd: None,
        },
        enabled_tools: tools.iter().map(ToString::to_string).collect(),
        expose_to_agent: false,
        timeout_sec: 30,
    }
}

fn save(base: &Path, servers: Vec<McpServerConfig>) {
    McpGatewayConfig { servers }
        .save(&base.join("cache/mcp_servers.json"))
        .expect("save config");
}

fn names(tools: &[Value]) -> Vec<&str> {
    tools.iter().filter_map(|t| t["name"].as_str()).collect()
}

#[tokio::test]
async fn only_allowed_tools_are_listed_and_callable() {
    let (hub, ext) = (temp_base("gw_hub"), temp_base("gw_ext"));
    save(&hub, vec![stdio_server("ext", &ext, &["get_archive_stats"])]);
    let gateway = Arc::new(McpGateway::new(&hub.join("cache")));
    let ctx = McpContext::open(hub.join("archive"), hub.join("cache"))
        .expect("open")
        .with_gateway(Some(gateway.clone()));

    let rpc = async |method: &str, params: Value| -> Value {
        let req = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        let resp = handle_jsonrpc_line(&req.to_string(), &ctx).await.expect("response");
        serde_json::from_str::<Value>(&resp).expect("json")["result"].clone()
    };

    let listed = rpc("tools/list", json!({})).await;
    let listed = names(listed["tools"].as_array().expect("tools"));
    assert!(listed.contains(&"search_chats"));
    assert_eq!(
        listed.iter().filter(|n| n.contains("__")).collect::<Vec<_>>(),
        vec![&"ext__get_archive_stats"]
    );

    let ok = rpc("tools/call", json!({ "name": "ext__get_archive_stats", "arguments": {} })).await;
    assert_eq!(ok["isError"], json!(false), "{ok}");
    assert!(ok["content"][0]["text"].as_str().expect("text").contains("total_chats"));

    let denied = rpc("tools/call", json!({ "name": "ext__list_tags", "arguments": {} })).await;
    assert_eq!(denied["isError"], json!(true));

    // The built-in agent needs a separate opt-in.
    assert!(gateway.list_tools(true).await.is_empty());
    assert!(matches!(
        gateway.call_tool("ext__get_archive_stats", &json!({}), true).await,
        Err(GatewayError::NotAllowed(_))
    ));

    // The journal names the call but not its arguments.
    let log = fs::read_to_string(hub.join("cache/mcp_calls.jsonl")).expect("journal");
    assert_eq!(log.lines().count(), 1);
    assert!(log.contains("get_archive_stats") && !log.contains("arguments"));

    // Disabling a server takes effect without a restart.
    let mut off = stdio_server("ext", &ext, &["get_archive_stats"]);
    off.enabled = false;
    save(&hub, vec![off]);
    assert!(gateway.list_tools(false).await.is_empty());
    assert!(gateway.call_tool("ext__get_archive_stats", &json!({}), false).await.is_err());
    assert!(!gateway.probe("ext").await.expect("probe works when disabled").is_empty());
}

#[tokio::test]
async fn broken_server_is_skipped_and_reports_its_stderr() {
    let hub = temp_base("gw_broken");
    let mut bad = stdio_server("bad", &hub, &["x"]);
    bad.transport = McpTransport::Stdio {
        command: BIN.to_string(),
        args: vec!["--no-such-flag".to_string()],
        env: Default::default(),
        cwd: None,
    };
    let mut missing = stdio_server("missing", &hub, &["x"]);
    missing.transport = McpTransport::Stdio {
        command: "connectome-no-such-program".to_string(),
        args: vec![],
        env: Default::default(),
        cwd: None,
    };
    save(&hub, vec![bad, missing, stdio_server("good", &temp_base("gw_good"), &["list_tags"])]);
    let gateway = McpGateway::new(&hub.join("cache"));

    assert_eq!(names(&gateway.list_tools(false).await), vec!["good__list_tags"]);
    let err = gateway.probe("bad").await.expect_err("must fail").to_string();
    assert!(err.contains("--no-such-flag"), "{err}");
    assert!(matches!(gateway.probe("missing").await, Err(GatewayError::Spawn(_))));
}

/// A config that lists Connectome itself must not spawn processes recursively.
#[tokio::test]
async fn self_reference_does_not_recurse_over_real_stdio() {
    let hub = temp_base("gw_self");
    save(&hub, vec![stdio_server("me", &hub, &["list_tags", "me__list_tags"])]);
    let mut child = tokio::process::Command::new(BIN)
        .args(dir_args(&hub))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .expect("spawn");
    let mut stdin = child.stdin.take().expect("stdin");
    let mut lines = BufReader::new(child.stdout.take().expect("stdout")).lines();

    stdin
        .write_all(
            b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\"}\n\
              {\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}\n",
        )
        .await
        .expect("write");
    // Requests already accepted are answered even after the client closes its end.
    drop(stdin);

    let mut by_id = std::collections::HashMap::new();
    let read = async {
        while let Some(line) = lines.next_line().await.expect("read") {
            let v: Value = serde_json::from_str(&line).expect("stdout is protocol-only");
            by_id.insert(v["id"].as_u64().expect("id"), v);
        }
    };
    tokio::time::timeout(Duration::from_secs(40), read).await.expect("exits on EOF");

    assert!(by_id.contains_key(&2));
    let tools = by_id[&1]["result"]["tools"].as_array().expect("tools");
    let external: Vec<_> = names(tools).into_iter().filter(|n| n.contains("__")).collect();
    assert_eq!(external, vec!["me__list_tags"]);
}

#[tokio::test]
async fn agent_server_offers_only_servers_exposed_to_agents() {
    let (hub, ext) = (temp_base("gw_agent_hub"), temp_base("gw_agent_ext"));
    let mut open = stdio_server("open", &ext, &["get_archive_stats"]);
    open.expose_to_agent = true;
    save(&hub, vec![open, stdio_server("closed", &ext, &["get_archive_stats"])]);

    let requests: String = [
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
        json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call",
            "params": { "name": "open__get_archive_stats", "arguments": {} } }),
        json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call",
            "params": { "name": "closed__get_archive_stats", "arguments": {} } }),
        json!({ "jsonrpc": "2.0", "id": 5, "method": "tools/call",
            "params": { "name": "search_chats", "arguments": {} } }),
    ]
    .iter()
    .map(|r| format!("{r}\n"))
    .collect();

    let gateway = Arc::new(McpGateway::new(&hub.join("cache")));
    let (client, server) = tokio::io::duplex(1024 * 1024);
    let (input, output) = tokio::io::split(server);
    let serve = tokio::spawn(serve_agent_gateway(gateway, input, output));
    let (reader, mut writer) = tokio::io::split(client);
    writer.write_all(requests.as_bytes()).await.expect("write");

    let mut lines = BufReader::new(reader).lines();
    let mut answers = std::collections::HashMap::new();
    while answers.len() < 5 {
        let line = tokio::time::timeout(Duration::from_secs(30), lines.next_line())
            .await
            .expect("answer in time")
            .expect("read")
            .expect("open stream");
        let answer: Value = serde_json::from_str(&line).expect("json");
        answers.insert(answer["id"].as_i64().expect("id"), answer["result"].clone());
    }
    serve.abort();

    assert_eq!(answers[&1]["serverInfo"]["name"], "connectome");
    let tools = answers[&2]["tools"].as_array().expect("tools");
    assert_eq!(names(tools), vec!["open__get_archive_stats"]);
    assert_eq!(answers[&3]["isError"], json!(false));
    assert_eq!(answers[&4]["isError"], json!(true));
    assert_eq!(answers[&5]["isError"], json!(true), "the archive is not reachable");
    let _ = fs::remove_dir_all(&hub);
    let _ = fs::remove_dir_all(&ext);
}
