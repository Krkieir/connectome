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
