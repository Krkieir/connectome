use std::collections::{BTreeMap, HashMap};
use std::fs;

use chrono::Utc;
use connectome_ai::{
    ApplySynthesisRequest, ProjectSynthesisPreview, ProposedChatAssignment, ProposedNewProject,
    ProposedProjectUpdate, apply_project_synthesis, build_compact_transcript, parse_passport_json,
    parse_synthesis_preview_json, score_chat_against_projects,
};
use connectome_core::{ArchiveStore, CURRENT_CHAT_SCHEMA, ChatDocument, MessageNode, Provider, Role};
use connectome_index::{
    AiChatMessageRow, CURRENT_PASSPORT_VERSION, ChatPassport, CreateProjectInput, FacetKind,
    IndexDb, ProjectKind, ProjectLinkRole, ProjectStatus, create_project, get_chat_passport,
    get_chat_project_context, get_project, list_project_chats, pin_chat_to_project,
    sync_from_archive, upsert_chat_passport,
};
use serde_json::Value;

fn make_doc(ext_id: &str, title: &str) -> ChatDocument {
    let ts = Utc::now();
    let mut nodes = BTreeMap::new();
    nodes.insert(
        "u1".to_string(),
        MessageNode {
            id: "u1".to_string(),
            parent_id: None,
            children_ids: Vec::new(),
            role: Role::User,
            timestamp: Some(ts),
            thinking: None,
            content_md: title.to_string(),
            attachments: Vec::new(),
            widgets: Vec::new(),
            metadata: Value::Null,
        },
    );
    let mut doc = ChatDocument {
        schema_version: CURRENT_CHAT_SCHEMA,
        id: format!("gemini_{ext_id}"),
        external_id: ext_id.to_string(),
        provider: Provider::Gemini,
        title: title.to_string(),
        model: None,
        created_at: ts,
        updated_at: ts,
        source_url: None,
        content_hash: String::new(),
        root_ids: vec!["u1".to_string()],
        active_leaf_id: Some("u1".to_string()),
        nodes,
        metadata: Value::Null,
        unknown_blocks: Vec::new(),
    };
    doc.refresh_content_hash().expect("hash");
    doc
}

#[test]
fn parses_map_passport_and_reduce_synthesis_json() {
    let raw_map = r#"```json
    {
      "intent": "Configure SQLite FTS5 tokenizer",
      "project_hint": "Connectome",
      "artifacts": ["rusqlite", "schema.sql"],
      "domains": ["rust", "sqlite"],
      "continuations": ["crates/index/schema.sql"],
      "facets": [
        {
          "kind": "project",
          "topic": "Connectome FTS5",
          "summary": "Настройка токенизатора SQLite FTS5",
          "signals": ["rusqlite", "schema.sql"],
          "emotional_tone": null
        },
        {
          "kind": "state",
          "topic": "Усталость и выгорание",
          "summary": "В середине чата упомянута усталость после бессонной ночи",
          "signals": ["усталость", "сон"],
          "emotional_tone": "истощение"
        }
      ],
      "is_one_off": true
    }
    ```"#;
    let passport = parse_passport_json("gemini_1", "hash1", raw_map).unwrap();
    assert_eq!(passport.passport_version, CURRENT_PASSPORT_VERSION);
    assert_eq!(passport.intent, "Configure SQLite FTS5 tokenizer");
    assert_eq!(passport.project_hint.as_deref(), Some("Connectome"));
    assert_eq!(passport.artifacts, vec!["rusqlite", "schema.sql"]);
    assert_eq!(passport.facets.len(), 2);
    assert_eq!(passport.facets[1].kind, FacetKind::State);
    // Safeguard overrides is_one_off when meaningful facets exist
    assert!(!passport.is_one_off);

    let raw_reduce = r#"{
      "new_projects": [
        {
          "temp_id": "new_1",
          "name": "Connectome",
          "kind": "project",
          "summary": "Local AI chat archive.",
          "status": "active",
          "anchors": ["rusqlite"],
          "domains": ["rust"]
        },
        {
          "temp_id": "new_state",
          "name": "Режим сна и энергия",
          "kind": "state",
          "summary": "Паттерны усталости при переработках.",
          "status": "ongoing",
          "anchors": ["сон"],
          "domains": ["health"]
        }
      ],
      "project_updates": [],
      "chat_assignments": [
        {"chat_id": "gemini_1", "project_ref": "new_1", "role": "primary", "context_note": "Настройка FTS5", "confidence": 0.92, "reason": "exact match"},
        {"chat_id": "gemini_1", "project_ref": "new_state", "role": "facet", "context_note": "Усталость после бессонной ночи", "confidence": 0.85}
      ],
      "merge_suggestions": [],
      "one_off_chat_ids": ["gemini_2"]
    }"#;
    let preview = parse_synthesis_preview_json(raw_reduce, "gemini-4").unwrap();
    assert_eq!(preview.new_projects.len(), 2);
    assert_eq!(preview.new_projects[1].kind, ProjectKind::State);
    assert_eq!(preview.new_projects[1].status, ProjectStatus::Ongoing);
    assert_eq!(preview.chat_assignments.len(), 2);
    assert_eq!(preview.chat_assignments[1].role, ProjectLinkRole::Facet);
    assert_eq!(preview.one_off_chat_ids, vec!["gemini_2"]);
}

#[test]
fn build_compact_transcript_preserves_middle_user_messages() {
    let mut messages = Vec::new();
    for i in 0..20 {
        messages.push(AiChatMessageRow {
            node_id: format!("u{i}"),
            role: "user".to_string(),
            timestamp: None,
            content_md: format!("USER_MARKER_{i}: обсуждаем важный фрагмент номер {i}"),
        });
        messages.push(AiChatMessageRow {
            node_id: format!("a{i}"),
            role: "assistant".to_string(),
            timestamp: None,
            content_md: format!("Ответ ассистента {i}\n```rust\nlet x = 42;\n```\nИтог {i}"),
        });
    }
    let transcript = build_compact_transcript("Длинный чат", &messages);
    assert!(transcript.contains("USER_MARKER_0:"));
    assert!(transcript.contains("USER_MARKER_10:"));
    assert!(transcript.contains("USER_MARKER_19:"));
    assert!(!transcript.contains("let x = 42;"));
}

#[test]
fn apply_synthesis_protects_manual_pins_and_manual_projects() {
    let temp_root = std::env::temp_dir().join(format!(
        "connectome_ai_apply_test_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&temp_root);
    let store = ArchiveStore::new(temp_root.join("archive"));
    store.ensure_layout().unwrap();

    let c_manual = make_doc("manual1", "Pinned chat");
    let c_auto = make_doc("auto1", "Auto chat");
    let c_oneoff = make_doc("oneoff1", "One-off chat");
    for c in [&c_manual, &c_auto, &c_oneoff] {
        store.write_chat(c).unwrap();
    }

    let db = IndexDb::open_in_memory().unwrap();
    sync_from_archive(&db, &store).unwrap();
    upsert_chat_passport(
        &db,
        &ChatPassport {
            chat_id: c_oneoff.id.clone(),
            content_hash: c_oneoff.content_hash.clone(),
            passport_version: CURRENT_PASSPORT_VERSION,
            intent: "Quick syntax question".to_string(),
            project_hint: None,
            artifacts: Vec::new(),
            domains: Vec::new(),
            continuations: Vec::new(),
            facets: Vec::new(),
            is_one_off: false,
            updated_at: 1,
        },
    )
    .unwrap();

    let manual_proj = create_project(
        &db,
        &CreateProjectInput {
            name: "User Curated Project".to_string(),
            summary: "Do not overwrite me".to_string(),
            status: ProjectStatus::Active,
            anchors: vec!["Anchor1".to_string()],
            domains: Vec::new(),
            is_manual: true,
            ..Default::default()
        },
    )
    .unwrap();
    pin_chat_to_project(
        &db,
        &manual_proj.id,
        &c_manual.id,
        ProjectLinkRole::Primary,
        Some("Pinned by user"),
        true,
    )
    .unwrap();

    let plan = ProjectSynthesisPreview {
        new_projects: vec![
            ProposedNewProject {
                temp_id: "new_x".to_string(),
                name: "AI Project".to_string(),
                kind: ProjectKind::Project,
                summary: "Synthesized project".to_string(),
                status: ProjectStatus::Active,
                anchors: vec!["AnchorX".to_string()],
                domains: vec!["rust".to_string()],
            },
            ProposedNewProject {
                temp_id: "new_state".to_string(),
                name: "Energy & Mood".to_string(),
                kind: ProjectKind::State,
                summary: "Patterns of fatigue".to_string(),
                status: ProjectStatus::Ongoing,
                anchors: vec!["fatigue".to_string()],
                domains: vec!["health".to_string()],
            },
        ],
        project_updates: vec![ProposedProjectUpdate {
            project_id: manual_proj.id.clone(),
            name: Some("AI Overwrite Attempt".to_string()),
            kind: Some(ProjectKind::Sphere),
            summary: Some("AI Summary Attempt".to_string()),
            add_anchors: vec!["Anchor2".to_string()],
            add_domains: Vec::new(),
        }],
        chat_assignments: vec![
            // Attempt to move manually pinned chat primary to new_x -> must be skipped
            ProposedChatAssignment {
                chat_id: c_manual.id.clone(),
                project_ref: "new_x".to_string(),
                role: ProjectLinkRole::Primary,
                context_note: None,
                confidence: 0.99,
                reason: None,
            },
            // Auto chat -> must be assigned to new_x (primary) and new_state (facet)
            ProposedChatAssignment {
                chat_id: c_auto.id.clone(),
                project_ref: "new_x".to_string(),
                role: ProjectLinkRole::Primary,
                context_note: Some("Основная разработка".to_string()),
                confidence: 0.88,
                reason: None,
            },
            ProposedChatAssignment {
                chat_id: c_auto.id.clone(),
                project_ref: "new_state".to_string(),
                role: ProjectLinkRole::Facet,
                context_note: Some("Лёгкое выгорание".to_string()),
                confidence: 0.8,
                reason: None,
            },
        ],
        merge_suggestions: Vec::new(),
        // Attempt to mark manual chat as one_off -> must be skipped
        one_off_chat_ids: vec![c_manual.id.clone(), c_oneoff.id.clone()],
        model: "test".to_string(),
    };

    let report = apply_project_synthesis(
        &db,
        &ApplySynthesisRequest {
            plan,
            apply_merges: false,
            replace_auto_assignments: true,
        },
    )
    .unwrap();

    assert_eq!(report.created_projects.len(), 2);
    assert_eq!(report.assigned_chats, 2);
    assert_eq!(report.skipped_manual_projects, 1);
    assert!(report.skipped_manual_chats >= 1);
    assert_eq!(report.marked_one_off, 1);

    let ctx_auto = get_chat_project_context(&db, &c_auto.id).unwrap();
    assert_eq!(ctx_auto.links.len(), 2);

    // Manual project kept its name & summary, while gaining Anchor2
    let reloaded_manual = get_project(&db, &manual_proj.id).unwrap().unwrap();
    assert_eq!(reloaded_manual.name, "User Curated Project");
    assert_eq!(reloaded_manual.summary, "Do not overwrite me");
    assert!(reloaded_manual.anchors.contains(&"Anchor2".to_string()));

    // Manual chat stayed in manual_proj
    let manual_chats = list_project_chats(&db, &manual_proj.id).unwrap();
    assert_eq!(manual_chats.len(), 1);
    assert_eq!(manual_chats[0].chat_id, c_manual.id);

    // Auto chat landed in new project
    let new_proj_id = &report.created_projects[0].id;
    let new_chats = list_project_chats(&db, new_proj_id).unwrap();
    assert_eq!(new_chats.len(), 1);
    assert_eq!(new_chats[0].chat_id, c_auto.id);

    // c_oneoff is marked is_one_off
    assert!(get_chat_passport(&db, &c_oneoff.id).unwrap().unwrap().is_one_off);

    let _ = fs::remove_dir_all(&temp_root);
}

#[test]
fn incremental_scoring_ranks_matching_project_highest() {
    let db = IndexDb::open_in_memory().unwrap();
    let p1 = create_project(
        &db,
        &CreateProjectInput {
            name: "Connectome".to_string(),
            summary: "Rust SQLite FTS5 archive".to_string(),
            anchors: vec!["connectome-index".to_string(), "schema.sql".to_string()],
            domains: vec!["rust".to_string()],
            ..Default::default()
        },
    )
    .unwrap();
    let p2 = create_project(
        &db,
        &CreateProjectInput {
            name: "Garden".to_string(),
            summary: "Tomatoes and greenhouse".to_string(),
            anchors: vec!["soil".to_string()],
            domains: vec!["gardening".to_string()],
            ..Default::default()
        },
    )
    .unwrap();

    let projects = connectome_index::list_projects(&db).unwrap();
    let passport = ChatPassport {
        chat_id: "c_new".to_string(),
        content_hash: "h".to_string(),
        passport_version: CURRENT_PASSPORT_VERSION,
        intent: "Add projects table to connectome-index".to_string(),
        project_hint: Some("Connectome".to_string()),
        artifacts: vec!["connectome-index".to_string(), "schema.sql".to_string()],
        domains: vec!["rust".to_string()],
        continuations: Vec::new(),
        facets: Vec::new(),
        is_one_off: false,
        updated_at: 1,
    };

    let mut proj_embs = HashMap::new();
    proj_embs.insert(p1.id.clone(), vec![1.0_f32, 0.0]);
    proj_embs.insert(p2.id.clone(), vec![0.0_f32, 1.0]);

    let scores = score_chat_against_projects(
        &passport,
        Some(1_700_000_000),
        Some(&[0.95_f32, 0.05]),
        &projects,
        &proj_embs,
    );
    assert_eq!(scores[0].project_id, p1.id);
    assert!(scores[0].score > 0.72);
    assert!(scores[0].score > scores[1].score + 0.4);
}
