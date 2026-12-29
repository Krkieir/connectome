use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use chrono::{TimeZone, Utc};
use connectome_ai::{
    AiConfig, AskScope, ProjectSynthesisPreview, ProposedChatAssignment, ProposedNewProject,
    ToolContext, append_wiki_log, execute_shared_tool, generate_wiki_index,
    is_zero_retention_opencode_model, shared_tool_definitions, validate_project_plan_quality,
    write_wiki_index_to_archive,
};
use connectome_core::{
    ArchiveStore, CURRENT_CHAT_SCHEMA, ChatDocument, MessageNode, Provider, Role,
};
use connectome_index::{
    ChatPassport, ChatPassportFacet, CreateProjectInput, FacetKind, IndexDb, ProjectKind,
    ProjectLinkRole, ProjectStatus, create_project, sync_from_archive, upsert_chat_passport,
};
use serde_json::{Value, json};

fn temp_dir(tag: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test_tmp")
        .join(format!("{tag}_{}", Utc::now().timestamp_nanos_opt().unwrap_or(1)));
    fs::create_dir_all(&dir).expect("mkdir");
    dir
}

fn seed_chat(store: &ArchiveStore, id: &str, title: &str, body: &str) {
    let ts = Utc.with_ymd_and_hms(2026, 6, 1, 12, 0, 0).single().expect("ts");
    let mut nodes = BTreeMap::new();
    nodes.insert(
        "n1".to_string(),
        MessageNode {
            id: "n1".to_string(),
            parent_id: None,
            children_ids: vec![],
            role: Role::User,
            timestamp: Some(ts),
            thinking: None,
            content_md: body.to_string(),
            attachments: vec![],
            widgets: vec![],
            metadata: Value::Null,
        },
    );
    let mut doc = ChatDocument {
        schema_version: CURRENT_CHAT_SCHEMA,
        id: id.to_string(),
        external_id: id.to_string(),
        provider: Provider::Gemini,
        title: title.to_string(),
        model: None,
        created_at: ts,
        updated_at: ts,
        source_url: None,
        content_hash: String::new(),
        root_ids: vec!["n1".to_string()],
        active_leaf_id: Some("n1".to_string()),
        nodes,
        metadata: json!({ "account_id": "acc_1" }),
        unknown_blocks: vec![],
    };
    doc.refresh_content_hash().expect("hash");
    store.write_chat(&doc).expect("write chat");
}

#[test]
fn ask_scope_supports_project_and_account_filters_and_ai_config_defaults_auto_process_off() {
    let cfg = AiConfig::default();
    assert!(!cfg.auto_process_after_sync);

    let scope = AskScope::Filtered {
        provider: Some("gemini".to_string()),
        account_id: Some("acc_1".to_string()),
        project_id: Some("proj_1".to_string()),
        tags: vec!["rust".to_string()],
        date_from: None,
        date_to: None,
    };
    let json = serde_json::to_string(&scope).expect("ser scope");
    assert!(json.contains("account_id"));
    assert!(json.contains("project_id"));

    assert!(is_zero_retention_opencode_model("ollama/qwen2.5"));
    assert!(is_zero_retention_opencode_model("model-zdr-free"));
    assert!(!is_zero_retention_opencode_model("gpt-4o"));
}

#[test]
fn shared_tools_wiki_and_plan_quality_validation() {
    let base = temp_dir("stage5_ai");
    let store = ArchiveStore::new(base.join("archive"));
    store.ensure_layout().expect("layout");
    seed_chat(&store, "gemini_1", "Rust Async", "tokio spawn task patterns");
    seed_chat(&store, "gemini_2", "Sleep Plan", "melatonin and circadian rhythm");

    let db = Arc::new(IndexDb::open(base.join("cache.sqlite")).expect("open db"));
    sync_from_archive(&db, &store).expect("sync");

    create_project(
        &db,
        &CreateProjectInput {
            id: Some("p_rust".to_string()),
            name: "Rust Backend".to_string(),
            kind: ProjectKind::Project,
            summary: "Async services".to_string(),
            status: ProjectStatus::Active,
            anchors: vec!["tokio".to_string()],
            domains: vec!["rust".to_string()],
            is_manual: true,
        },
    )
    .expect("proj");

    for (cid, topic) in [("gemini_1", "rust"), ("gemini_2", "sleep")] {
        upsert_chat_passport(
            &db,
            &ChatPassport {
                chat_id: cid.to_string(),
                content_hash: "h".to_string(),
                passport_version: 2,
                intent: "test".to_string(),
                project_hint: None,
                artifacts: vec![],
                domains: vec![],
                continuations: vec![],
                facets: vec![
                    ChatPassportFacet {
                        kind: FacetKind::State,
                        topic: topic.to_string(),
                        summary: "s".to_string(),
                        signals: vec![],
                        emotional_tone: Some("calm".to_string()),
                    },
                    ChatPassportFacet {
                        kind: FacetKind::Sphere,
                        topic: format!("{topic}_2"),
                        summary: "s2".to_string(),
                        signals: vec![],
                        emotional_tone: None,
                    },
                    ChatPassportFacet {
                        kind: FacetKind::Sphere,
                        topic: format!("{topic}_3"),
                        summary: "s3".to_string(),
                        signals: vec![],
                        emotional_tone: None,
                    },
                ],
                is_one_off: false,
                updated_at: 100,
            },
        )
        .expect("passport");
    }

    // Read-only registry rejects write tools cleanly
    let ro_ctx = ToolContext {
        store: store.clone(),
        db: db.clone(),
        allow_write: false,
        scope_project_id: None,
    };
    assert!(execute_shared_tool(&ro_ctx, "add_tags", &json!({ "chat_id": "gemini_1", "tags": ["x"] })).is_err());
    let ro_defs = shared_tool_definitions(false);
    let ro_names: Vec<&str> = ro_defs
        .as_array()
        .expect("arr")
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(ro_names.contains(&"get_wiki_index"));
    assert!(!ro_names.contains(&"add_tags"));

    // Write-enabled registry updates tags, assigns contour, generates wiki index & log
    let rw_ctx = ToolContext {
        store: store.clone(),
        db: db.clone(),
        allow_write: true,
        scope_project_id: None,
    };
    execute_shared_tool(
        &rw_ctx,
        "add_tags",
        &json!({ "chat_id": "gemini_1", "tags": ["async"] }),
    )
    .expect("add_tags");
    let wiki_md = write_wiki_index_to_archive(&db, &store).expect("wiki write");
    assert!(wiki_md.contains("## Projects"));
    assert!(wiki_md.contains("Rust Backend"));
    append_wiki_log(&store, "decision", "Keep tokio runtime single-threaded in tests").expect("wiki log");
    let wiki_tool = execute_shared_tool(&rw_ctx, "get_wiki_index", &json!({ "include_log": true }))
        .expect("get_wiki_index");
    assert!(wiki_tool["log_md"].as_str().unwrap_or("").contains("tokio runtime"));
    assert!(!generate_wiki_index(&db).expect("gen").is_empty());

    // Quality validation flags sphere swallowing projects & low facet coverage
    let plan = ProjectSynthesisPreview {
        new_projects: vec![ProposedNewProject {
            temp_id: "s1".to_string(),
            name: "Everything".to_string(),
            kind: ProjectKind::Sphere,
            summary: "too broad".to_string(),
            status: ProjectStatus::Ongoing,
            anchors: vec![],
            domains: vec![],
        }],
        project_updates: vec![],
        chat_assignments: vec![
            ProposedChatAssignment {
                chat_id: "gemini_1".to_string(),
                project_ref: "s1".to_string(),
                role: ProjectLinkRole::Primary,
                context_note: None,
                confidence: 0.8,
                reason: None,
            },
            ProposedChatAssignment {
                chat_id: "gemini_2".to_string(),
                project_ref: "s1".to_string(),
                role: ProjectLinkRole::Primary,
                context_note: None,
                confidence: 0.8,
                reason: None,
            },
            ProposedChatAssignment {
                chat_id: "gemini_3".to_string(),
                project_ref: "s1".to_string(),
                role: ProjectLinkRole::Primary,
                context_note: None,
                confidence: 0.8,
                reason: None,
            },
        ],
        merge_suggestions: vec![],
        one_off_chat_ids: vec![],
        model: "test".to_string(),
    };
    let warnings = validate_project_plan_quality(&db, &plan);
    assert_eq!(warnings.len(), 2, "expected both warnings, got {warnings:?}");

    let _ = fs::remove_dir_all(&base);
}
