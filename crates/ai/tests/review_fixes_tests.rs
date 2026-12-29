use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;

use chrono::{TimeZone, Utc};
use connectome_ai::{
    AiConfig, AiProviderKind, AiProviderProfile, ToolContext, execute_shared_tool,
    process_synced_chats,
};
use connectome_core::{
    ArchiveStore, CURRENT_CHAT_SCHEMA, ChatDocument, MessageNode, Provider, Role,
};
use connectome_index::{
    ChatPassport, CreateProjectInput, IndexDb, ProjectKind, ProjectLinkRole, ProjectStatus,
    create_project, get_chat_passport, get_chat_project_context, pin_chat_to_project,
    sync_from_archive, upsert_chat_passport,
};
use serde_json::{Value, json};

struct Env {
    base: PathBuf,
    ctx: ToolContext,
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

fn seed_chat(store: &ArchiveStore, id: &str, account: &str, day: u32) {
    let ts = Utc.with_ymd_and_hms(2026, 6, day, 12, 0, 0).single().expect("ts");
    let node = MessageNode {
        id: "n1".to_string(),
        parent_id: None,
        children_ids: vec![],
        role: Role::User,
        timestamp: Some(ts),
        thinking: None,
        content_md: "tokio runtime question".to_string(),
        attachments: vec![],
        widgets: vec![],
        metadata: Value::Null,
    };
    let mut doc = ChatDocument {
        schema_version: CURRENT_CHAT_SCHEMA,
        id: id.to_string(),
        external_id: id.to_string(),
        provider: Provider::Gemini,
        title: id.to_string(),
        model: None,
        created_at: ts,
        updated_at: ts,
        source_url: None,
        content_hash: String::new(),
        root_ids: vec!["n1".to_string()],
        active_leaf_id: Some("n1".to_string()),
        nodes: BTreeMap::from([("n1".to_string(), node)]),
        metadata: json!({ "account_id": account }),
        unknown_blocks: vec![],
    };
    doc.refresh_content_hash().expect("hash");
    store.write_chat(&doc).expect("write chat");
}

fn setup(tag: &str, chats: &[(&str, &str, u32)]) -> Env {
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test_tmp")
        .join(format!("{tag}_{}", Utc::now().timestamp_nanos_opt().unwrap_or(1)));
    let store = ArchiveStore::new(base.join("archive"));
    store.ensure_layout().expect("layout");
    for (id, account, day) in chats {
        seed_chat(&store, id, account, *day);
    }
    let db = Arc::new(IndexDb::open(base.join("cache.sqlite")).expect("open db"));
    sync_from_archive(&db, &store).expect("sync");
    create_project(
        &db,
        &CreateProjectInput {
            id: Some("p1".to_string()),
            name: "P1".to_string(),
            kind: ProjectKind::Project,
            summary: String::new(),
            status: ProjectStatus::Active,
            anchors: vec![],
            domains: vec![],
            is_manual: true,
        },
    )
    .expect("project");
    Env {
        base,
        ctx: ToolContext {
            store,
            db,
            allow_write: true,
            scope_project_id: None,
        },
    }
}

#[test]
fn tool_assigns_chat_automatically_and_toggles_one_off() {
    let env = setup("tool_assign", &[("gemini_1", "acc_1", 1)]);
    let res = execute_shared_tool(
        &env.ctx,
        "assign_chat_to_project",
        &json!({ "project_id": "p1", "chat_id": "gemini_1" }),
    )
    .expect("assign");
    assert_eq!(res["assigned"], true);
    let links = get_chat_project_context(&env.ctx.db, "gemini_1").expect("ctx").links;
    assert_eq!(links.len(), 1);
    assert!(!links[0].is_manual);

    upsert_chat_passport(
        &env.ctx.db,
        &ChatPassport {
            chat_id: "gemini_1".to_string(),
            content_hash: "h".to_string(),
            passport_version: 2,
            intent: "x".to_string(),
            project_hint: None,
            artifacts: vec![],
            domains: vec![],
            continuations: vec![],
            facets: vec![],
            is_one_off: true,
            updated_at: 1,
        },
    )
    .expect("passport");
    let one_off = || {
        get_chat_passport(&env.ctx.db, "gemini_1").expect("get").expect("passport").is_one_off
    };
    let set = |value: bool| {
        execute_shared_tool(
            &env.ctx,
            "mark_chat_one_off",
            &json!({ "chat_id": "gemini_1", "is_one_off": value }),
        )
        .expect("mark")
    };
    set(false);
    assert!(!one_off());
    set(true);
    assert!(one_off());
}

#[test]
fn tool_filters_are_applied_before_the_limit() {
    // The only acc_2 chat is the oldest one.
    let env = setup(
        "tool_filters",
        &[("gemini_1", "acc_2", 1), ("gemini_2", "acc_1", 2), ("gemini_3", "acc_1", 3)],
    );
    pin_chat_to_project(&env.ctx.db, "p1", "gemini_1", ProjectLinkRole::Primary, None, true)
        .expect("pin");
    let ids = |tool: &str, args: Value| -> Vec<String> {
        execute_shared_tool(&env.ctx, tool, &args)
            .expect("tool")
            .as_array()
            .expect("array")
            .iter()
            .filter_map(|v| v["chat_id"].as_str().map(str::to_string))
            .collect()
    };
    assert_eq!(ids("list_recent_chats", json!({ "account_id": "acc_2", "limit": 1 })), ["gemini_1"]);
    for filter in [json!({ "project_id": "p1" }), json!({ "account_id": "acc_2" })] {
        let mut args = filter;
        args["query"] = json!("tokio");
        args["limit"] = json!(1);
        assert_eq!(ids("search_chats", args), ["gemini_1"]);
    }
}

/// Minimal OpenAI-compatible endpoint that always answers with the same passport JSON.
fn spawn_fake_llm() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut data = Vec::new();
            let mut buf = [0u8; 8192];
            while let Ok(n) = stream.read(&mut buf) {
                data.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&data).to_ascii_lowercase();
                let done = text.find("\r\n\r\n").is_some_and(|head| {
                    let len = text
                        .split("content-length:")
                        .nth(1)
                        .and_then(|s| s.split("\r\n").next())
                        .and_then(|s| s.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    data.len() >= head + 4 + len
                });
                if n == 0 || done {
                    break;
                }
            }
            let passport = json!({
                "intent": "Tune the tokio runtime", "artifacts": [], "domains": ["rust"],
                "continuations": [], "facets": [], "is_one_off": false
            });
            let body = json!({
                "model": "fake",
                "choices": [{ "message": { "role": "assistant", "content": passport.to_string() } }]
            })
            .to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    format!("http://{addr}/v1")
}

#[tokio::test]
async fn post_sync_processing_is_opt_in_and_keeps_manual_pins() {
    let env = setup("auto_process", &[("gemini_1", "acc_1", 1), ("gemini_2", "acc_1", 2)]);
    let (db, store) = (&env.ctx.db, &env.ctx.store);
    pin_chat_to_project(db, "p1", "gemini_1", ProjectLinkRole::Primary, None, true).expect("pin");

    let mut cfg = AiConfig {
        profiles: vec![AiProviderProfile {
            id: "fake".to_string(),
            name: "Fake".to_string(),
            kind: AiProviderKind::OpenAiCompatible,
            base_url: spawn_fake_llm(),
            api_key: None,
            default_model: "fake".to_string(),
            models: Vec::new(),
        }],
        ..Default::default()
    };
    cfg.roles.chat_profile_id = Some("fake".to_string());
    cfg.roles.fast_profile_id = Some("fake".to_string());
    let ids = vec!["gemini_1".to_string(), "missing".to_string()];

    let off = process_synced_chats(&cfg, db, store, &ids).await.expect("disabled");
    assert_eq!((off.processed, off.errors), (0, 0));
    assert!(get_chat_passport(db, "gemini_1").expect("get").is_none());

    cfg.auto_process_after_sync = true;
    let on = process_synced_chats(&cfg, db, store, &ids).await.expect("enabled");
    assert_eq!(on.errors, 0);
    let passport = get_chat_passport(db, "gemini_1").expect("get").expect("passport");
    assert_eq!(passport.intent, "Tune the tokio runtime");
    assert!(get_chat_passport(db, "gemini_2").expect("get").is_none(), "only synced chats");
    let links = get_chat_project_context(db, "gemini_1").expect("ctx").links;
    assert!(links.len() == 1 && links[0].is_manual);
    assert!(store.root().join("passports/gemini_1.json").is_file());
}

#[test]
fn scoped_tool_context_restricts_reads_to_project_and_attach_exports_link() {
    let env = setup(
        "scoped_project_tools",
        &[("gemini_in", "acc_1", 1), ("gemini_out", "acc_1", 2)],
    );
    let (db, store) = (&env.ctx.db, &env.ctx.store);
    connectome_index::create_project(
        db,
        &CreateProjectInput {
            id: Some("p2".to_string()),
            name: "Other Project".to_string(),
            kind: ProjectKind::Project,
            summary: String::new(),
            status: ProjectStatus::Active,
            anchors: vec![],
            domains: vec![],
            is_manual: true,
        },
    )
    .expect("p2");

    connectome_ai::attach_chat_to_project(store, db, "gemini_in", "p1").expect("attach in");
    connectome_ai::attach_chat_to_project(store, db, "gemini_out", "p2").expect("attach out");
    assert!(store.root().join("projects/p1.json").is_file());
    assert!(store.root().join("passports/gemini_in.json").is_file());

    let scoped = ToolContext {
        store: store.clone(),
        db: db.clone(),
        allow_write: false,
        scope_project_id: Some("p1".to_string()),
    };

    // search_chats overrides any requested project_id and returns only chats in p1
    let hits = execute_shared_tool(
        &scoped,
        "search_chats",
        &json!({ "query": "tokio", "project_id": "p2" }),
    )
    .expect("search")
    .as_array()
    .cloned()
    .expect("array");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0]["chat_id"], "gemini_in");

    // read_chat allows p1 chat and rejects p2 chat
    assert!(execute_shared_tool(&scoped, "read_chat", &json!({ "chat_id": "gemini_in" })).is_ok());
    assert!(execute_shared_tool(&scoped, "read_chat", &json!({ "chat_id": "gemini_out" })).is_err());

    // list_projects / get_project / list_project_chats only expose p1
    let projects = execute_shared_tool(&scoped, "list_projects", &json!({}))
        .expect("list_projects")
        .as_array()
        .cloned()
        .expect("array");
    assert_eq!(projects.len(), 1);
    assert_eq!(projects[0]["id"], "p1");
    assert!(execute_shared_tool(&scoped, "get_project", &json!({ "project_id": "p2" })).is_err());
    assert!(execute_shared_tool(&scoped, "list_project_chats", &json!({ "project_id": "p2" })).is_err());

    let proj_chats = execute_shared_tool(&scoped, "list_project_chats", &json!({}))
        .expect("list_project_chats")
        .as_array()
        .cloned()
        .expect("array");
    assert_eq!(proj_chats.len(), 1);
    assert_eq!(proj_chats[0]["chat_id"], "gemini_in");

    // list_recent_chats, list_inbox_chats, and get_archive_stats stay inside p1
    let recent = execute_shared_tool(&scoped, "list_recent_chats", &json!({}))
        .expect("recent")
        .as_array()
        .cloned()
        .expect("array");
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0]["chat_id"], "gemini_in");

    let inbox = execute_shared_tool(&scoped, "list_inbox_chats", &json!({}))
        .expect("inbox")
        .as_array()
        .cloned()
        .expect("array");
    assert!(inbox.is_empty());

    let stats = execute_shared_tool(&scoped, "get_archive_stats", &json!({})).expect("stats");
    assert_eq!(stats["total_chats"], 1);
    assert_eq!(stats["total_projects"], 1);
    assert_eq!(stats["inbox_count"], 0);
}
