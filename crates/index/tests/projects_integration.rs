use std::collections::{BTreeMap, HashSet};
use std::fs;

use chrono::{TimeZone, Utc};
use connectome_core::{ArchiveStore, CURRENT_CHAT_SCHEMA, ChatDocument, MessageNode, Provider, Role};
use connectome_index::{
    CURRENT_PASSPORT_VERSION, ChatPassport, CreateProjectInput, EdgeType, GraphConfig, IndexDb,
    ProjectKind, ProjectLinkRole, ProjectLinkSource, ProjectStatus, UpdateProjectInput,
    assign_chat_to_project, clear_auto_project_assignments, compute_entity_idf,
    compute_project_passport_hash, create_project, get_chat_project_context, get_graph,
    get_project, list_chats_needing_passport, list_inbox_chats, list_project_chats, merge_projects,
    pin_chat_to_project, rebuild_graph_edges, sync_from_archive, temporal_burst, update_project,
    upsert_chat_passport, upsert_chat_passport_embedding, upsert_project_embedding,
};
use rusqlite::Connection;
use serde_json::Value;

fn make_chat_at(ext_id: &str, title: &str, body: &str, ts_secs: i64) -> ChatDocument {
    let ts = Utc.timestamp_opt(ts_secs, 0).single().expect("valid ts");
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
            content_md: body.to_string(),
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
        model: Some("gemini-4".to_string()),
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
fn idempotent_migration_from_v5_preserves_existing_chats() {
    let temp_root = std::env::temp_dir().join(format!(
        "connectome_v5_migration_test_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&temp_root);
    fs::create_dir_all(&temp_root).unwrap();
    let db_path = temp_root.join("cache.sqlite");

    // Simulate an existing v5 database
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO meta (key, value) VALUES ('schema_version', '5');
             CREATE TABLE chats (
                 chat_id TEXT PRIMARY KEY,
                 external_id TEXT NOT NULL,
                 provider TEXT NOT NULL,
                 account_id TEXT,
                 account_label TEXT,
                 title TEXT NOT NULL,
                 title_norm TEXT NOT NULL,
                 custom_title TEXT,
                 custom_title_norm TEXT NOT NULL DEFAULT '',
                 model TEXT,
                 created_at TEXT NOT NULL,
                 updated_at TEXT NOT NULL,
                 source_url TEXT,
                 content_hash TEXT NOT NULL,
                 is_pinned INTEGER NOT NULL DEFAULT 0,
                 message_count INTEGER NOT NULL DEFAULT 0,
                 attachment_count INTEGER NOT NULL DEFAULT 0,
                 widget_count INTEGER NOT NULL DEFAULT 0,
                 chat_mtime_ns INTEGER NOT NULL,
                 chat_size_bytes INTEGER NOT NULL,
                 ann_mtime_ns INTEGER,
                 ann_size_bytes INTEGER,
                 notes_md TEXT NOT NULL DEFAULT '',
                 notes_md_norm TEXT NOT NULL DEFAULT ''
             );
             INSERT INTO chats (
                 chat_id, external_id, provider, title, title_norm,
                 created_at, updated_at, content_hash, chat_mtime_ns, chat_size_bytes
             ) VALUES (
                 'gemini_legacy', 'legacy', 'gemini', 'Legacy Chat', 'Legacy Chat',
                 '2025-01-01T00:00:00Z', '2025-01-01T00:00:00Z', 'h1', 1, 10
             );",
        )
        .unwrap();
    }

    // Open with v6 IndexDb: must migrate idempotently without wiping `chats`
    let db = IndexDb::open(&db_path).unwrap();
    assert_eq!(db.get_stats().unwrap().total_chats, 1);

    let proj = create_project(
        &db,
        &CreateProjectInput {
            name: "Migrated Project".to_string(),
            summary: "Works on v5->v6".to_string(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(proj.name, "Migrated Project");

    // Reopen again to ensure second open is also idempotent
    drop(db);
    let db2 = IndexDb::open(&db_path).unwrap();
    assert_eq!(db2.get_stats().unwrap().total_chats, 1);
    assert!(get_project(&db2, &proj.id).unwrap().is_some());

    let _ = fs::remove_dir_all(&temp_root);
}

#[test]
fn projects_crud_pin_inbox_and_merge_preserve_manual_and_anchors() {
    let temp_root = std::env::temp_dir().join(format!(
        "connectome_projects_crud_test_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&temp_root);
    let store = ArchiveStore::new(temp_root.join("archive"));
    store.ensure_layout().unwrap();

    let c1 = make_chat_at("p1", "ESP32 Firmware", "ESP32-S3 SPI bus", 1_700_000_000);
    let c2 = make_chat_at("p2", "ESP32 Display", "ST7789 driver", 1_700_100_000);
    let c3 = make_chat_at("p3", "Inbox Idea", "New CLI tool", 1_700_200_000);
    let c4 = make_chat_at("p4", "Quick Question", "What is chmod 755?", 1_700_300_000);
    for c in [&c1, &c2, &c3, &c4] {
        store.write_chat(c).unwrap();
    }

    let db = IndexDb::open_in_memory().unwrap();
    sync_from_archive(&db, &store).unwrap();

    upsert_chat_passport(
        &db,
        &ChatPassport {
            chat_id: c1.id.clone(),
            content_hash: c1.content_hash.clone(),
            passport_version: CURRENT_PASSPORT_VERSION,
            intent: "Configure ESP32-S3 SPI".to_string(),
            project_hint: Some("Hardware".to_string()),
            artifacts: vec!["ESP32-S3".to_string(), "spi_master.c".to_string()],
            domains: vec!["embedded".to_string()],
            continuations: Vec::new(),
            facets: Vec::new(),
            is_one_off: false,
            updated_at: 1,
        },
    )
    .unwrap();
    upsert_chat_passport(
        &db,
        &ChatPassport {
            chat_id: c2.id.clone(),
            content_hash: c2.content_hash.clone(),
            passport_version: CURRENT_PASSPORT_VERSION,
            intent: "Drive ST7789 display".to_string(),
            project_hint: None,
            artifacts: vec!["ST7789".to_string(), "ESP32-S3".to_string()],
            domains: vec!["embedded".to_string()],
            continuations: Vec::new(),
            facets: Vec::new(),
            is_one_off: false,
            updated_at: 1,
        },
    )
    .unwrap();
    upsert_chat_passport(
        &db,
        &ChatPassport {
            chat_id: c4.id.clone(),
            content_hash: c4.content_hash.clone(),
            passport_version: CURRENT_PASSPORT_VERSION,
            intent: "Explain chmod".to_string(),
            project_hint: None,
            artifacts: Vec::new(),
            domains: vec!["linux".to_string()],
            continuations: Vec::new(),
            facets: Vec::new(),
            is_one_off: true,
            updated_at: 1,
        },
    )
    .unwrap();

    let proj_a = create_project(
        &db,
        &CreateProjectInput {
            name: "Project A".to_string(),
            summary: "Hardware".to_string(),
            status: ProjectStatus::Active,
            anchors: vec!["PCB-v1".to_string()],
            domains: vec!["hardware".to_string()],
            is_manual: false,
            ..Default::default()
        },
    )
    .unwrap();
    let hash_a =
        compute_project_passport_hash(&proj_a.name, proj_a.kind, &proj_a.summary, &proj_a.anchors);
    upsert_project_embedding(&db, &proj_a.id, "test-emb", &hash_a, &[1.0, 0.0]).unwrap();

    // Update project invalidates embedding
    let updated_a = update_project(
        &db,
        &proj_a.id,
        &UpdateProjectInput {
            summary: Some("Updated hardware summary".to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(updated_a.summary, "Updated hardware summary");

    // Pin c1 to proj_a -> pulls unique artifacts into anchors
    let link = pin_chat_to_project(
        &db,
        &proj_a.id,
        &c1.id,
        ProjectLinkRole::Primary,
        Some("Основной проект по SPI"),
        true,
    )
    .unwrap();
    assert!(link.is_manual);
    let summary_a = get_project(&db, &proj_a.id).unwrap().unwrap();
    assert!(summary_a.anchors.contains(&"ESP32-S3".to_string()));
    assert!(summary_a.anchors.contains(&"spi_master.c".to_string()));

    // Inbox should contain c2 and c3, NOT c1 (pinned) and NOT c4 (is_one_off=1)
    let inbox = list_inbox_chats(&db, 100, 0).unwrap();
    let inbox_ids: Vec<&str> = inbox.iter().map(|i| i.chat_id.as_str()).collect();
    assert!(inbox_ids.contains(&c2.id.as_str()));
    assert!(inbox_ids.contains(&c3.id.as_str()));
    assert!(!inbox_ids.contains(&c1.id.as_str()));
    assert!(!inbox_ids.contains(&c4.id.as_str()));

    // Create proj_b, pin c2, then merge proj_a into proj_b
    let proj_b = create_project(
        &db,
        &CreateProjectInput {
            name: "Project B".to_string(),
            summary: "Target".to_string(),
            anchors: vec!["KiCad".to_string()],
            domains: vec!["pcb".to_string()],
            is_manual: false,
            ..Default::default()
        },
    )
    .unwrap();
    pin_chat_to_project(
        &db,
        &proj_b.id,
        &c2.id,
        ProjectLinkRole::Primary,
        None,
        true,
    )
    .unwrap();

    let merged = merge_projects(&db, &proj_a.id, &proj_b.id).unwrap();
    assert!(get_project(&db, &proj_a.id).unwrap().is_none());
    assert_eq!(merged.chat_count, 2);
    assert_eq!(merged.manual_chat_count, 2);
    assert!(merged.anchors.contains(&"PCB-v1".to_string()));
    assert!(merged.anchors.contains(&"KiCad".to_string()));
    assert!(merged.anchors.contains(&"spi_master.c".to_string()));

    let chats_in_b = list_project_chats(&db, &proj_b.id).unwrap();
    assert_eq!(chats_in_b.len(), 2);
    // Chronological order: c1 then c2
    assert_eq!(chats_in_b[0].chat_id, c1.id);
    assert_eq!(chats_in_b[1].chat_id, c2.id);

    let _ = fs::remove_dir_all(&temp_root);
}

#[test]
fn multifactor_graph_idf_temporal_burst_and_edge_types() {
    // Unit check for IDF and temporal burst
    let sets = vec![
        HashSet::from(["rare_crate".to_string(), "rust".to_string()]),
        HashSet::from(["rare_crate".to_string(), "rust".to_string()]),
        HashSet::from(["other".to_string(), "rust".to_string()]),
        HashSet::from(["another".to_string(), "rust".to_string()]),
    ];
    let idf = compute_entity_idf(&sets);
    assert!(idf["rare_crate"] > idf["rust"]);
    assert!(temporal_burst(Some(1_700_000_000), Some(1_700_086_400), 3.0) > 0.7);

    let temp_root = std::env::temp_dir().join(format!(
        "connectome_multifactor_graph_test_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&temp_root);
    let store = ArchiveStore::new(temp_root.join("archive"));
    store.ensure_layout().unwrap();

    // c1 and c2 share a rare artifact; c3 is same timestamp as c1 but completely unrelated (only domain "rust")
    // c4 shares a continuation marker with c2
    let c1 = make_chat_at("m1", "Alpha", "alpha", 1_700_000_000);
    let c2 = make_chat_at("m2", "Beta", "beta", 1_700_086_400);
    let c3 = make_chat_at("m3", "Unrelated Rust", "cooking", 1_700_000_000);
    let c4 = make_chat_at("m4", "Followup", "followup", 1_705_000_000);
    for c in [&c1, &c2, &c3, &c4] {
        store.write_chat(c).unwrap();
    }

    let db = IndexDb::open_in_memory().unwrap();
    sync_from_archive(&db, &store).unwrap();

    upsert_chat_passport(
        &db,
        &ChatPassport {
            chat_id: c1.id.clone(),
            content_hash: c1.content_hash.clone(),
            passport_version: CURRENT_PASSPORT_VERSION,
            intent: "Design custom parser".to_string(),
            project_hint: None,
            artifacts: vec!["connectome-core".to_string(), "MaZiqc".to_string()],
            domains: vec!["rust".to_string()],
            continuations: Vec::new(),
            facets: Vec::new(),
            is_one_off: false,
            updated_at: 1,
        },
    )
    .unwrap();
    upsert_chat_passport(
        &db,
        &ChatPassport {
            chat_id: c2.id.clone(),
            content_hash: c2.content_hash.clone(),
            passport_version: CURRENT_PASSPORT_VERSION,
            intent: "Fix parser bug".to_string(),
            project_hint: None,
            artifacts: vec!["connectome-core".to_string(), "MaZiqc".to_string()],
            domains: vec!["rust".to_string()],
            continuations: vec!["crates/core/src/parsers/gemini.rs".to_string()],
            facets: Vec::new(),
            is_one_off: false,
            updated_at: 1,
        },
    )
    .unwrap();
    upsert_chat_passport(
        &db,
        &ChatPassport {
            chat_id: c3.id.clone(),
            content_hash: c3.content_hash.clone(),
            passport_version: CURRENT_PASSPORT_VERSION,
            intent: "Write a web server".to_string(),
            project_hint: None,
            artifacts: vec!["actix-web".to_string()],
            domains: vec!["rust".to_string()],
            continuations: Vec::new(),
            facets: Vec::new(),
            is_one_off: false,
            updated_at: 1,
        },
    )
    .unwrap();
    upsert_chat_passport(
        &db,
        &ChatPassport {
            chat_id: c4.id.clone(),
            content_hash: c4.content_hash.clone(),
            passport_version: CURRENT_PASSPORT_VERSION,
            intent: "Refactor gemini parser".to_string(),
            project_hint: None,
            artifacts: Vec::new(),
            domains: vec!["rust".to_string()],
            continuations: vec!["crates/core/src/parsers/gemini.rs".to_string()],
            facets: Vec::new(),
            is_one_off: false,
            updated_at: 1,
        },
    )
    .unwrap();

    // Orthogonal embeddings for c1/c2 vs c3
    upsert_chat_passport_embedding(&db, &c1.id, "test", &c1.content_hash, &[1.0, 0.0]).unwrap();
    upsert_chat_passport_embedding(&db, &c2.id, "test", &c2.content_hash, &[0.9, 0.1]).unwrap();
    upsert_chat_passport_embedding(&db, &c3.id, "test", &c3.content_hash, &[0.0, 1.0]).unwrap();
    upsert_chat_passport_embedding(&db, &c4.id, "test", &c4.content_hash, &[0.8, 0.2]).unwrap();

    rebuild_graph_edges(&db, &store, &GraphConfig::default()).unwrap();
    let graph = get_graph(&db, None).unwrap();

    // c1-c2 should have SharedEntity
    assert!(graph.edges.iter().any(|e| {
        e.source_chat_id == c1.id
            && e.target_chat_id == c2.id
            && e.edge_type == EdgeType::SharedEntity
    }));

    // c2-c4 should have Continuation
    assert!(graph.edges.iter().any(|e| {
        e.source_chat_id == c2.id
            && e.target_chat_id == c4.id
            && e.edge_type == EdgeType::Continuation
    }));

    // c1-c3 must NOT be linked just because of same timestamp or shared domain "rust"
    assert!(!graph.edges.iter().any(|e| {
        (e.source_chat_id == c1.id && e.target_chat_id == c3.id)
            || (e.source_chat_id == c3.id && e.target_chat_id == c1.id)
    }));

    let _ = fs::remove_dir_all(&temp_root);
}

#[test]
fn migration_v6_to_v7_preserves_manual_and_supports_multilayer_facets_and_graph() {
    let temp_root = std::env::temp_dir().join(format!(
        "connectome_v6_to_v7_test_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&temp_root);
    let archive_dir = temp_root.join("archive");
    let store = ArchiveStore::new(&archive_dir);
    store.ensure_layout().unwrap();
    let db_path = temp_root.join("cache.sqlite");

    // Simulate a v6 SQLite database with a manual project, a manual pin, and a v1 passport
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO meta (key, value) VALUES ('schema_version', '6');
             CREATE TABLE chats (
                 chat_id TEXT PRIMARY KEY, external_id TEXT NOT NULL, provider TEXT NOT NULL,
                 account_id TEXT, account_label TEXT, title TEXT NOT NULL, title_norm TEXT NOT NULL,
                 custom_title TEXT, custom_title_norm TEXT NOT NULL DEFAULT '', model TEXT,
                 created_at TEXT NOT NULL, updated_at TEXT NOT NULL, source_url TEXT,
                 content_hash TEXT NOT NULL, is_pinned INTEGER NOT NULL DEFAULT 0,
                 message_count INTEGER NOT NULL DEFAULT 0, attachment_count INTEGER NOT NULL DEFAULT 0,
                 widget_count INTEGER NOT NULL DEFAULT 0, chat_mtime_ns INTEGER NOT NULL,
                 chat_size_bytes INTEGER NOT NULL, ann_mtime_ns INTEGER, ann_size_bytes INTEGER,
                 notes_md TEXT NOT NULL DEFAULT '', notes_md_norm TEXT NOT NULL DEFAULT ''
             );
             CREATE TABLE projects (
                 id TEXT PRIMARY KEY, name TEXT NOT NULL, summary TEXT NOT NULL DEFAULT '',
                 status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'paused', 'done')),
                 anchors_json TEXT NOT NULL DEFAULT '[]', domains_json TEXT NOT NULL DEFAULT '[]',
                 is_manual INTEGER NOT NULL DEFAULT 0, first_activity_at INTEGER, last_activity_at INTEGER,
                 created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
             );
             CREATE TABLE chat_passports (
                 chat_id TEXT PRIMARY KEY, content_hash TEXT NOT NULL, intent TEXT NOT NULL,
                 project_hint TEXT, artifacts_json TEXT NOT NULL DEFAULT '[]',
                 domains_json TEXT NOT NULL DEFAULT '[]', continuations_json TEXT NOT NULL DEFAULT '[]',
                 is_one_off INTEGER NOT NULL DEFAULT 0, updated_at INTEGER NOT NULL
             );
             CREATE TABLE chat_projects (
                 chat_id TEXT NOT NULL, project_id TEXT NOT NULL, confidence REAL NOT NULL DEFAULT 1.0,
                 is_manual INTEGER NOT NULL DEFAULT 0,
                 source TEXT NOT NULL CHECK (source IN ('reduce', 'incremental', 'manual')),
                 updated_at INTEGER NOT NULL, PRIMARY KEY (chat_id, project_id)
             );
             INSERT INTO chats (chat_id, external_id, provider, title, title_norm, created_at, updated_at, content_hash, chat_mtime_ns, chat_size_bytes)
             VALUES ('c1', '1', 'gemini', 'Rocket PCB', 'Rocket PCB', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', 'h1', 1, 10),
                    ('c2', '2', 'gemini', 'Exam Prep', 'Exam Prep', '2026-01-02T00:00:00Z', '2026-01-02T00:00:00Z', 'h2', 1, 10);
             INSERT INTO projects (id, name, summary, status, is_manual, created_at, updated_at)
             VALUES ('p_manual', 'Manual Rocket', 'Keep me', 'active', 1, 1, 1),
                    ('p_auto_old', 'Old Auto', 'Drop on clear', 'active', 0, 1, 1);
             INSERT INTO chat_projects (chat_id, project_id, confidence, is_manual, source, updated_at)
             VALUES ('c1', 'p_manual', 1.0, 1, 'manual', 1),
                    ('c2', 'p_auto_old', 0.8, 0, 'reduce', 1);
             INSERT INTO chat_passports (chat_id, content_hash, intent, updated_at)
             VALUES ('c1', 'h1', 'Old v1 intent', 1);",
        )
        .unwrap();
    }

    let db = IndexDb::open(&db_path).unwrap();
    assert_eq!(db.get_stats().unwrap().total_chats, 2);
    // v1 passport must show up in list_chats_needing_passport(force=false)
    let pending = list_chats_needing_passport(&db, 10, false).unwrap();
    assert_eq!(pending.len(), 2);

    // clear_auto_project_assignments must drop p_auto_old and keep p_manual + manual pin on c1
    let cleared = clear_auto_project_assignments(&db).unwrap();
    assert_eq!(cleared.deleted_links, 1);
    assert_eq!(cleared.deleted_projects, 1);
    assert!(get_project(&db, "p_manual").unwrap().is_some());
    assert!(get_project(&db, "p_auto_old").unwrap().is_none());

    // Create a sphere and a state contour (with status = 'ongoing')
    let sphere_study = create_project(
        &db,
        &CreateProjectInput {
            name: "Study Sphere".to_string(),
            kind: ProjectKind::Sphere,
            status: ProjectStatus::Ongoing,
            is_manual: false,
            ..Default::default()
        },
    )
    .unwrap();
    let state_burnout = create_project(
        &db,
        &CreateProjectInput {
            name: "Fatigue & Burnout".to_string(),
            kind: ProjectKind::State,
            status: ProjectStatus::Ongoing,
            is_manual: false,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(state_burnout.kind, ProjectKind::State);
    assert_eq!(state_burnout.status, ProjectStatus::Ongoing);

    // Attach facet link to c1 (manual primary must stay intact!)
    assert!(
        assign_chat_to_project(
            &db,
            "c1",
            &state_burnout.id,
            0.88,
            ProjectLinkSource::Reduce,
            ProjectLinkRole::Facet,
            Some("Упомянута сильная усталость при разводке платы"),
        )
        .unwrap()
    );
    // Attach c2 to sphere_study (primary) AND state_burnout (facet)
    assert!(
        assign_chat_to_project(
            &db,
            "c2",
            &sphere_study.id,
            0.9,
            ProjectLinkSource::Reduce,
            ProjectLinkRole::Primary,
            Some("Подготовка к экзамену"),
        )
        .unwrap()
    );
    assert!(
        assign_chat_to_project(
            &db,
            "c2",
            &state_burnout.id,
            0.82,
            ProjectLinkSource::Reduce,
            ProjectLinkRole::Facet,
            Some("Тревога из-за дедлайнов"),
        )
        .unwrap()
    );

    let ctx = get_chat_project_context(&db, "c1").unwrap();
    assert_eq!(ctx.links.len(), 2);
    assert_eq!(ctx.links[0].project_id, "p_manual");
    assert_eq!(ctx.links[0].role, ProjectLinkRole::Primary);
    assert_eq!(ctx.links[1].project_id, state_burnout.id);
    assert_eq!(ctx.links[1].role, ProjectLinkRole::Facet);

    // Graph: c1 and c2 share ONLY a facet (state_burnout), NOT a primary project!
    rebuild_graph_edges(&db, &store, &GraphConfig::default()).unwrap();
    let graph = get_graph(&db, None).unwrap();
    assert!(!graph.edges.iter().any(|e| e.edge_type == EdgeType::SameProject));
    assert!(graph.edges.iter().any(|e| e.edge_type == EdgeType::SharedFacet));
    assert!(graph.project_edges.iter().any(|pe| pe.shared_chat_count == 1));
    assert!(graph.projects.iter().any(|p| p.kind == ProjectKind::State));

    let _ = fs::remove_dir_all(&temp_root);
}

#[test]
fn regression_same_week_unrelated_chats_with_2char_units_do_not_link() {
    let temp_root = std::env::temp_dir().join(format!(
        "connectome_same_week_regression_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&temp_root);
    let store = ArchiveStore::new(temp_root.join("archive"));
    store.ensure_layout().unwrap();

    // Two thematically different chats from the same week sharing 2-char unit "ГБ" and numbers
    let c1 = make_chat_at(
        "sw1",
        "Апгрейд ОЗУ Switch OLED",
        "Замена чипов памяти LPDDR4X 16 ГБ 32 ГБ на Nintendo Switch OLED консоль пайка",
        1_733_200_000,
    );
    let c2 = make_chat_at(
        "sw2",
        "Mac mini для локального ИИ",
        "Mac mini M4 Pro 64 ГБ unified memory для запуска локальных LLM нейросетей",
        1_733_330_000, // ~1.5 days later
    );
    store.write_chat(&c1).unwrap();
    store.write_chat(&c2).unwrap();

    let db = IndexDb::open_in_memory().unwrap();
    sync_from_archive(&db, &store).unwrap();
    rebuild_graph_edges(&db, &store, &GraphConfig::default()).unwrap();

    let graph = get_graph(&db, None).unwrap();
    assert!(
        graph.edges.is_empty(),
        "Unrelated same-week chats should not be linked by 2-char units or temporal burst, got: {:?}",
        graph.edges
    );

    let _ = fs::remove_dir_all(&temp_root);
}

#[test]
fn archive_stats_can_be_limited_to_one_project() {
    let temp_root = std::env::temp_dir().join(format!(
        "connectome_project_stats_test_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&temp_root);
    let store = ArchiveStore::new(temp_root.join("archive"));
    store.ensure_layout().unwrap();

    let inside = make_chat_at("s1", "Inside", "In the project", 1_700_000_000);
    let outside = make_chat_at("s2", "Outside", "Not in the project", 1_700_100_000);
    for c in [&inside, &outside] {
        store.write_chat(c).unwrap();
    }
    let db = IndexDb::open_in_memory().unwrap();
    sync_from_archive(&db, &store).unwrap();

    let project = create_project(
        &db,
        &CreateProjectInput {
            name: "Project".to_string(),
            ..Default::default()
        },
    )
    .unwrap();
    pin_chat_to_project(
        &db,
        &project.id,
        &inside.id,
        ProjectLinkRole::Primary,
        None,
        true,
    )
    .unwrap();

    let chats_for = |project_id: Option<&str>| {
        connectome_index::get_archive_stats(
            &db,
            &connectome_index::StatsQuery {
                project_id: project_id.map(str::to_string),
                ..Default::default()
            },
        )
        .unwrap()
        .overview
        .total_chats
    };
    assert_eq!(chats_for(Some(&project.id)), 1);
    assert_eq!(chats_for(Some("missing")), 0);
    assert_eq!(chats_for(None), 2);
    // An empty filter value from the UI means no filter.
    assert_eq!(chats_for(Some("")), 2);

    let _ = fs::remove_dir_all(&temp_root);
}
