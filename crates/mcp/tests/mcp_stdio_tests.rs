use std::collections::BTreeMap;
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::Utc;
use connectome_core::{
    ArchiveStore, CURRENT_ANNOTATION_SCHEMA, CURRENT_CHAT_SCHEMA, ChatAnnotation, ChatDocument,
    ManualEdge, MessageNode, Provider, Role,
};
use connectome_index::{GraphConfig, rebuild_graph_edges};
use connectome_mcp::{McpContext, handle_jsonrpc_line};
use serde_json::{Value, json};

fn temp_dir(prefix: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("{prefix}_{}_{}", std::process::id(), nanos));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn sample_chat(id_suffix: &str, title: &str, body: &str) -> ChatDocument {
    let now = Utc::now();
    let mut nodes = BTreeMap::new();
    nodes.insert(
        "n1".to_string(),
        MessageNode {
            id: "n1".to_string(),
            parent_id: None,
            children_ids: vec![],
            role: Role::User,
            timestamp: Some(now),
            thinking: None,
            content_md: body.to_string(),
            attachments: vec![],
            widgets: vec![],
            metadata: Value::Null,
        },
    );
    let mut doc = ChatDocument {
        schema_version: CURRENT_CHAT_SCHEMA,
        id: format!("gemini_{id_suffix}"),
        external_id: id_suffix.to_string(),
        provider: Provider::Gemini,
        title: title.to_string(),
        model: None,
        created_at: now,
        updated_at: now,
        source_url: None,
        content_hash: String::new(),
        root_ids: vec!["n1".to_string()],
        active_leaf_id: Some("n1".to_string()),
        nodes,
        metadata: Value::Null,
        unknown_blocks: vec![],
    };
    doc.refresh_content_hash().expect("hash");
    doc
}

#[tokio::test]
async fn mcp_jsonrpc_handles_initialize_tools_and_errors() {
    let archive_dir = temp_dir("connectome_mcp_arch");
    let cache_dir = temp_dir("connectome_mcp_cache");

    let store = ArchiveStore::new(&archive_dir);
    store.ensure_layout().expect("layout");
    store
        .write_chat(&sample_chat(
            "m1",
            "Knowledge Graph Design",
            "Connectome graph edges and FTS5 search",
        ))
        .expect("write m1");
    store
        .write_chat(&sample_chat(
            "m2",
            "MCP Protocol Notes",
            "JSON-RPC over stdio",
        ))
        .expect("write m2");
    store
        .write_annotation(&ChatAnnotation {
            schema_version: CURRENT_ANNOTATION_SCHEMA,
            chat_id: "gemini_m1".to_string(),
            custom_title: None,
            tags: vec!["mcp".to_string(), "graph".to_string()],
            pinned: false,
            remote_pinned: false,
            pinned_node_ids: vec![],
            notes_md: String::new(),
            manual_links: vec![ManualEdge {
                target_chat_id: "gemini_m2".to_string(),
                label: Some("related".to_string()),
                created_at: Utc::now(),
            }],
            updated_at: Utc::now(),
        })
        .expect("write ann");

    let ctx = McpContext::open(archive_dir.clone(), cache_dir.clone()).expect("open mcp");
    rebuild_graph_edges(&ctx.db, &ctx.store, &GraphConfig::default()).expect("rebuild graph");

    // 1. initialize
    let init_resp = handle_jsonrpc_line(
        &json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }).to_string(),
        &ctx,
    )
    .await
    .expect("initialize response");
    let init_val: Value = serde_json::from_str(&init_resp).unwrap();
    assert_eq!(init_val["result"]["serverInfo"]["name"], "connectome-mcp");

    // 2. notification returns None
    let notif = handle_jsonrpc_line(
        &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }).to_string(),
        &ctx,
    )
    .await;
    assert!(notif.is_none());

    // 3. tools/list
    let list_resp = handle_jsonrpc_line(
        &json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }).to_string(),
        &ctx,
    )
    .await
    .unwrap();
    let list_val: Value = serde_json::from_str(&list_resp).unwrap();
    let tools = list_val["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    assert!(tools.len() >= 16, "expected >=16 read tools, got {}", tools.len());
    for expected in [
        "search_chats",
        "read_chat",
        "sketch_chat",
        "scan_chat",
        "list_tags",
        "list_recent_chats",
        "get_archive_stats",
        "get_related_chats",
        "get_graph_overview",
        "get_wiki_index",
        "sync_index",
    ] {
        assert!(names.contains(&expected), "missing tool {expected}");
    }
    // Read-only mode must not expose write tools
    assert!(!names.contains(&"set_custom_title"));
    assert!(!names.contains(&"remove_tags"));

    // resources/list & resources/read
    let res_list = handle_jsonrpc_line(
        &json!({ "jsonrpc": "2.0", "id": 20, "method": "resources/list" }).to_string(),
        &ctx,
    )
    .await
    .unwrap();
    assert!(res_list.contains("connectome://wiki/index"));
    assert!(res_list.contains("connectome://projects"));

    let res_read = handle_jsonrpc_line(
        &json!({
            "jsonrpc": "2.0",
            "id": 21,
            "method": "resources/read",
            "params": { "uri": "connectome://wiki/index" }
        })
        .to_string(),
        &ctx,
    )
    .await
    .unwrap();
    assert!(res_read.contains("Connectome Wiki Index"));

    // prompts/list
    let prompts_resp = handle_jsonrpc_line(
        &json!({ "jsonrpc": "2.0", "id": 22, "method": "prompts/list" }).to_string(),
        &ctx,
    )
    .await
    .unwrap();
    assert!(prompts_resp.contains("inbox_triage"));

    // 4. tools/call search_chats
    let search_resp = handle_jsonrpc_line(
        &json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": { "name": "search_chats", "arguments": { "query": "Connectome", "limit": 5 } }
        })
        .to_string(),
        &ctx,
    )
    .await
    .unwrap();
    let search_val: Value = serde_json::from_str(&search_resp).unwrap();
    assert_eq!(search_val["result"]["isError"], false);
    assert!(
        search_val["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("gemini_m1")
    );

    // 5. tools/call read_chat
    let read_resp = handle_jsonrpc_line(
        &json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": { "name": "read_chat", "arguments": { "chat_id": "gemini_m1" } }
        })
        .to_string(),
        &ctx,
    )
    .await
    .unwrap();
    let read_val: Value = serde_json::from_str(&read_resp).unwrap();
    assert!(
        read_val["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Knowledge Graph Design")
    );

    // 6. tools/call list_tags & get_related_chats
    let tags_resp = handle_jsonrpc_line(
        &json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": { "name": "list_tags", "arguments": {} }
        })
        .to_string(),
        &ctx,
    )
    .await
    .unwrap();
    assert!(tags_resp.contains("mcp"));

    let rel_resp = handle_jsonrpc_line(
        &json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "tools/call",
            "params": { "name": "get_related_chats", "arguments": { "chat_id": "gemini_m1" } }
        })
        .to_string(),
        &ctx,
    )
    .await
    .unwrap();
    assert!(rel_resp.contains("gemini_m2"));

    // 7. Invalid JSON returns -32700
    let err_resp = handle_jsonrpc_line("{not valid json", &ctx).await.unwrap();
    let err_val: Value = serde_json::from_str(&err_resp).unwrap();
    assert_eq!(err_val["error"]["code"], -32700);

    let _ = fs::remove_dir_all(&archive_dir);
    let _ = fs::remove_dir_all(&cache_dir);
}
#[tokio::test]
async fn mcp_projects_passports_and_rebuild_graph_flow() {
    let archive_dir = temp_dir("connectome_mcp_proj_arch");
    let cache_dir = temp_dir("connectome_mcp_proj_cache");

    let store = ArchiveStore::new(&archive_dir);
    store.ensure_layout().expect("layout");
    let c1 = sample_chat("p1", "Connectome Graph", "Build 4-layer graph");
    let c2 = sample_chat("p2", "Connectome MCP", "Add project MCP tools");
    store.write_chat(&c1).expect("write c1");
    store.write_chat(&c2).expect("write c2");

    let ctx = McpContext::open(archive_dir.clone(), cache_dir.clone())
        .expect("open mcp")
        .with_allow_write(true);

    // 1. list_chats_needing_passport
    let pending_resp = handle_jsonrpc_line(
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": "list_chats_needing_passport", "arguments": { "limit": 10 } }
        })
        .to_string(),
        &ctx,
    )
    .await
    .unwrap();
    let pending_val: Value = serde_json::from_str(&pending_resp).unwrap();
    assert_eq!(pending_val["result"]["isError"], false);
    assert!(
        pending_val["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("gemini_p1")
    );

    // 2. upsert_chat_passports
    let upsert_resp = handle_jsonrpc_line(
        &json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "upsert_chat_passports",
                "arguments": {
                    "passports": [
                        {
                            "chat_id": c1.id,
                            "content_hash": c1.content_hash,
                            "intent": "Build Connectome graph",
                            "project_hint": "Connectome",
                            "artifacts": ["connectome-index"],
                            "domains": ["rust"],
                            "continuations": [],
                            "is_one_off": false
                        },
                        {
                            "chat_id": c2.id,
                            "content_hash": c2.content_hash,
                            "intent": "Extend Connectome MCP",
                            "project_hint": "Connectome",
                            "artifacts": ["connectome-mcp"],
                            "domains": ["rust"],
                            "continuations": [],
                            "is_one_off": false
                        }
                    ]
                }
            }
        })
        .to_string(),
        &ctx,
    )
    .await
    .unwrap();
    let upsert_val: Value = serde_json::from_str(&upsert_resp).unwrap();
    assert_eq!(upsert_val["result"]["isError"], false);

    // 3. apply_project_plan
    let apply_resp = handle_jsonrpc_line(
        &json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "apply_project_plan",
                "arguments": {
                    "plan": {
                        "new_projects": [{
                            "temp_id": "new_1",
                            "name": "Connectome",
                            "summary": "Local AI chat archive and knowledge graph.",
                            "status": "active",
                            "anchors": ["connectome-index", "connectome-mcp"],
                            "domains": ["rust"]
                        }],
                        "project_updates": [],
                        "chat_assignments": [
                            { "chat_id": c1.id, "project_ref": "new_1", "confidence": 0.95 },
                            { "chat_id": c2.id, "project_ref": "new_1", "confidence": 0.95 }
                        ],
                        "merge_suggestions": [],
                        "one_off_chat_ids": [],
                        "model": "mcp-agent"
                    },
                    "apply_merges": false
                }
            }
        })
        .to_string(),
        &ctx,
    )
    .await
    .unwrap();
    let apply_val: Value = serde_json::from_str(&apply_resp).unwrap();
    assert_eq!(apply_val["result"]["isError"], false);

    // 4. list_projects + rebuild_graph
    let projs_resp = handle_jsonrpc_line(
        &json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": { "name": "list_projects", "arguments": {} }
        })
        .to_string(),
        &ctx,
    )
    .await
    .unwrap();
    assert!(projs_resp.contains("Connectome"));

    let rebuild_resp = handle_jsonrpc_line(
        &json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": { "name": "rebuild_graph", "arguments": {} }
        })
        .to_string(),
        &ctx,
    )
    .await
    .unwrap();
    let rebuild_val: Value = serde_json::from_str(&rebuild_resp).unwrap();
    assert_eq!(rebuild_val["result"]["isError"], false);

    let _ = fs::remove_dir_all(&archive_dir);
    let _ = fs::remove_dir_all(&cache_dir);
}

#[tokio::test]
async fn mcp_progressive_search_read_sketch_and_scan() {
    let archive_dir = temp_dir("connectome_mcp_prog_arch");
    let cache_dir = temp_dir("connectome_mcp_prog_cache");

    let store = ArchiveStore::new(&archive_dir);
    store.ensure_layout().expect("layout");

    let now = Utc::now();
    let msgs = [
        ("n0", Role::User, None, "First question about Connectome setup"),
        (
            "n1",
            Role::Assistant,
            Some("Thinking about error ERR_4242"),
            &format!("Long answer {}", "alpha ".repeat(120)),
        ),
        ("n2", Role::User, None, "Что насчёт ёжика и ERR_4242?"),
        ("n3", Role::Assistant, None, "Final conclusion: ship tail and scan."),
    ];
    let mut nodes = BTreeMap::new();
    for (idx, (id, role, thinking, body)) in msgs.iter().enumerate() {
        let parent_id = if idx == 0 {
            None
        } else {
            Some(msgs[idx - 1].0.to_string())
        };
        let children_ids = if idx + 1 < msgs.len() {
            vec![msgs[idx + 1].0.to_string()]
        } else {
            vec![]
        };
        nodes.insert(
            (*id).to_string(),
            MessageNode {
                id: (*id).to_string(),
                parent_id,
                children_ids,
                role: role.clone(),
                timestamp: Some(now),
                thinking: thinking.map(str::to_string),
                content_md: (*body).to_string(),
                attachments: vec![],
                widgets: vec![],
                metadata: Value::Null,
            },
        );
    }
    let mut doc = ChatDocument {
        schema_version: CURRENT_CHAT_SCHEMA,
        id: "gemini_prog1".to_string(),
        external_id: "prog1".to_string(),
        provider: Provider::Gemini,
        title: "Progressive Tools Test".to_string(),
        model: None,
        created_at: now,
        updated_at: now,
        source_url: None,
        content_hash: String::new(),
        root_ids: vec!["n0".to_string()],
        active_leaf_id: Some("n3".to_string()),
        nodes,
        metadata: Value::Null,
        unknown_blocks: vec![],
    };
    doc.refresh_content_hash().expect("hash");
    store.write_chat(&doc).expect("write prog1");

    let ctx = McpContext::open(archive_dir.clone(), cache_dir.clone()).expect("open mcp");

    // Helper closure via async fn-style calls
    let call_tool = |id: u64, name: &str, args: Value| {
        let line = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": { "name": name, "arguments": args }
        })
        .to_string();
        let name = name.to_string();
        let ctx_ref = &ctx;
        async move {
            let resp = handle_jsonrpc_line(&line, ctx_ref).await.expect("resp");
            let val: Value = serde_json::from_str(&resp).expect("json resp");
            assert_eq!(val["result"]["isError"], false, "tool {name} failed: {val}");
            let text = val["result"]["content"][0]["text"].as_str().expect("text");
            serde_json::from_str::<Value>(text).expect("tool json")
        }
    };

    // 1. search_chats compact mode
    let compact = call_tool(
        1,
        "search_chats",
        json!({ "query": "Connectome", "compact": true }),
    )
    .await;
    assert_eq!(compact["compact"], true);
    assert_eq!(compact["total"], 1);
    let text = compact["text"].as_str().unwrap();
    assert!(text.contains("gemini_prog1"));
    assert!(text.contains("read_chat/scan_chat"));

    // 2. read_chat with from/to + include_thinking
    let ranged = call_tool(
        2,
        "read_chat",
        json!({ "chat_id": "gemini_prog1", "from": 1, "to": 2, "include_thinking": true }),
    )
    .await;
    assert_eq!(ranged["total_messages"], 4);
    assert_eq!(ranged["from"], 1);
    assert_eq!(ranged["to"], 2);
    assert_eq!(ranged["returned"], 2);
    assert_eq!(ranged["has_more_before"], true);
    assert_eq!(ranged["has_more_after"], true);
    assert_eq!(ranged["next_from"], 3);
    let md = ranged["markdown"].as_str().unwrap();
    assert!(md.contains("[1] ASSISTANT"));
    assert!(md.contains("Thinking about error ERR_4242"));
    assert!(md.contains("[2] USER"));
    assert!(!md.contains("First question"));
    assert!(!md.contains("Final conclusion"));

    // 3. read_chat tail with tight max_chars keeps newest message intact (atomic)
    let tail = call_tool(
        3,
        "read_chat",
        json!({ "chat_id": "gemini_prog1", "tail": 4, "max_chars": 500 }),
    )
    .await;
    assert_eq!(tail["truncated"], true);
    assert_eq!(tail["to"], 3);
    assert_eq!(tail["from"], 2);
    assert_eq!(tail["has_more_before"], true);
    assert_eq!(tail["has_more_after"], false);
    let tail_md = tail["markdown"].as_str().unwrap();
    assert!(tail_md.contains("Final conclusion: ship tail and scan."));
    assert!(!tail_md.contains("Long answer alpha"));

    // 4. read_chat default mode now reports total_messages
    let default_read = call_tool(4, "read_chat", json!({ "chat_id": "gemini_prog1" })).await;
    assert_eq!(default_read["total_messages"], 4);

    // 5. sketch_chat outline + pagination
    let sketch = call_tool(
        5,
        "sketch_chat",
        json!({ "chat_id": "gemini_prog1", "from": 1, "limit": 2, "preview_chars": 40 }),
    )
    .await;
    assert_eq!(sketch["total_messages"], 4);
    assert_eq!(sketch["returned"], 2);
    assert_eq!(sketch["has_more"], true);
    assert_eq!(sketch["entries"][0]["index"], 1);
    assert_eq!(sketch["entries"][0]["has_thinking"], true);
    assert!(sketch["text"].as_str().unwrap().contains("[think]"));

    // 6. scan_chat literal + yo->e normalization + case sensitivity + thinking
    let scan_yo = call_tool(
        6,
        "scan_chat",
        json!({ "chat_id": "gemini_prog1", "query": "ежика" }),
    )
    .await;
    assert_eq!(scan_yo["match_count"], 1);
    assert_eq!(scan_yo["matches"][0]["index"], 2);
    assert_eq!(scan_yo["matches"][0]["field"], "content");

    let scan_err_case = call_tool(
        7,
        "scan_chat",
        json!({ "chat_id": "gemini_prog1", "query": "err_4242", "case_sensitive": true }),
    )
    .await;
    assert_eq!(scan_err_case["match_count"], 0);

    let scan_think = call_tool(
        8,
        "scan_chat",
        json!({ "chat_id": "gemini_prog1", "query": "ERR_4242", "include_thinking": true }),
    )
    .await;
    assert_eq!(scan_think["match_count"], 2);
    assert_eq!(scan_think["matches"][0]["field"], "thinking");
    assert_eq!(scan_think["matches"][1]["field"], "content");

    let _ = fs::remove_dir_all(&archive_dir);
    let _ = fs::remove_dir_all(&cache_dir);
}
