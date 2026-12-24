use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use chrono::{TimeZone, Utc};
use connectome_core::{
    ArchiveStore, CURRENT_CHAT_SCHEMA, ChatDocument, MessageNode, Provider, Role,
};
use connectome_index::{
    ArchivePassportFile, ArchiveProjectFile, ChatPassport, ChatPassportFacet,
    CreateProjectInput, FacetKind, IndexDb, ProjectKind, ProjectLinkRole, ProjectStatus,
    create_project, export_all_contours_to_archive, get_chat_passport, get_chat_project_context,
    get_project, list_projects, pin_chat_to_project, sync_from_archive, upsert_chat_passport,
    delete_project, export_chat_passport_and_links_to_archive, remove_project_from_archive,
    unpin_chat_from_project,
};
use serde_json::Value;

fn temp_test_dir(tag: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test_tmp")
        .join(format!("{tag}_{}", Utc::now().timestamp_nanos_opt().unwrap_or(1)));
    fs::create_dir_all(&dir).expect("mkdir test tmp");
    dir
}

fn seed_chat(store: &ArchiveStore, id: &str, title: &str) {
    let ts = Utc.with_ymd_and_hms(2026, 5, 1, 10, 0, 0).single().expect("ts");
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
            content_md: format!("Content of {title}"),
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
        metadata: Value::Null,
        unknown_blocks: vec![],
    };
    doc.refresh_content_hash().expect("hash");
    store.write_chat(&doc).expect("write chat");
}

#[test]
fn file_first_contours_round_trip_after_sqlite_wipe_and_conflict_guards() {
    let base = temp_test_dir("contours_roundtrip");
    let archive_dir = base.join("archive");
    let db_path = base.join("cache.sqlite");
    let store = ArchiveStore::new(&archive_dir);
    store.ensure_layout().expect("layout");

    seed_chat(&store, "gemini_c1", "Connectome Architecture");
    seed_chat(&store, "gemini_c2", "Evening Reflection");

    let db = IndexDb::open(&db_path).expect("open db");
    sync_from_archive(&db, &store).expect("initial sync");

    let proj = create_project(
        &db,
        &CreateProjectInput {
            id: Some("connectome_core".to_string()),
            name: "Connectome Core".to_string(),
            kind: ProjectKind::Project,
            summary: "Main desktop/server architecture".to_string(),
            status: ProjectStatus::Active,
            anchors: vec!["cache.sqlite".to_string(), "write_atomic".to_string()],
            domains: vec!["rust".to_string(), "architecture".to_string()],
            is_manual: true,
        },
    )
    .expect("create project");

    let sphere = create_project(
        &db,
        &CreateProjectInput {
            id: Some("wellbeing_sphere".to_string()),
            name: "Wellbeing".to_string(),
            kind: ProjectKind::Sphere,
            summary: "Long-term personal reflection".to_string(),
            status: ProjectStatus::Ongoing,
            anchors: vec!["sleep".to_string()],
            domains: vec!["life".to_string()],
            is_manual: false,
        },
    )
    .expect("create sphere");

    upsert_chat_passport(
        &db,
        &ChatPassport {
            chat_id: "gemini_c1".to_string(),
            content_hash: "abc123".to_string(),
            passport_version: 2,
            intent: "Design File-First contour sync".to_string(),
            project_hint: Some("Connectome Core".to_string()),
            artifacts: vec!["archive_sync.rs".to_string()],
            domains: vec!["rust".to_string()],
            continuations: vec![],
            facets: vec![ChatPassportFacet {
                kind: FacetKind::State,
                topic: "focus".to_string(),
                summary: "Deep engineering flow".to_string(),
                signals: vec!["calm".to_string()],
                emotional_tone: Some("energized".to_string()),
            }],
            is_one_off: false,
            updated_at: 1000,
        },
    )
    .expect("upsert passport");

    pin_chat_to_project(
        &db,
        &proj.id,
        "gemini_c1",
        ProjectLinkRole::Primary,
        Some("Main architecture thread"),
        true,
    )
    .expect("pin primary");
    pin_chat_to_project(
        &db,
        &sphere.id,
        "gemini_c1",
        ProjectLinkRole::Facet,
        Some("Secondary wellbeing facet"),
        false,
    )
    .expect("pin facet");

    let exported = export_all_contours_to_archive(&db, &store).expect("export contours");
    assert_eq!(exported.upserted_projects, 2);
    assert_eq!(exported.upserted_passports, 1);
    assert!(archive_dir.join("projects/connectome_core.json").is_file());
    assert!(archive_dir.join("passports/gemini_c1.json").is_file());
    drop(db);

    // Ensure ZERO sqlite files exist inside <ARCHIVE_DIR>
    assert!(!archive_dir.join("cache.sqlite").exists());

    // Wipe SQLite completely and rebuild solely from <ARCHIVE_DIR>
    let _ = fs::remove_file(&db_path);
    let _ = fs::remove_file(base.join("cache.sqlite-wal"));
    let _ = fs::remove_file(base.join("cache.sqlite-shm"));
    let db2 = IndexDb::open(&db_path).expect("reopen wiped db");
    sync_from_archive(&db2, &store).expect("rebuild from archive");

    let projects = list_projects(&db2).expect("list rebuilt projects");
    assert_eq!(projects.len(), 2);
    let rebuilt_proj = get_project(&db2, "connectome_core")
        .expect("get rebuilt")
        .expect("exists");
    assert_eq!(rebuilt_proj.name, "Connectome Core");
    assert_eq!(rebuilt_proj.kind, ProjectKind::Project);
    assert!(rebuilt_proj.is_manual);
    assert_eq!(
        rebuilt_proj.anchors,
        vec!["cache.sqlite", "write_atomic", "archive_sync.rs"]
    );

    let rebuilt_pass = get_chat_passport(&db2, "gemini_c1")
        .expect("get pass")
        .expect("pass exists");
    assert_eq!(rebuilt_pass.facets.len(), 1);
    assert_eq!(
        rebuilt_pass.facets[0].emotional_tone.as_deref(),
        Some("energized")
    );

    let ctx = get_chat_project_context(&db2, "gemini_c1").expect("ctx");
    assert_eq!(ctx.links.len(), 2);
    assert!(ctx.links.iter().all(|l| l.is_manual));
    assert!(
        ctx.links
            .iter()
            .any(|l| l.context_note.as_deref() == Some("Main architecture thread"))
    );

    // Conflict guard: overwrite disk project with a stale non-manual snapshot and verify manual DB wins!
    let mut bad_proj_file: ArchiveProjectFile = serde_json::from_slice(
        &fs::read(archive_dir.join("projects/connectome_core.json")).expect("read proj"),
    )
    .expect("parse proj");
    bad_proj_file.project.is_manual = false;
    bad_proj_file.project.name = "OVERWRITTEN BY AUTO".to_string();
    bad_proj_file.project.updated_at += 9999;
    connectome_core::write_atomic(
        &archive_dir.join("projects/connectome_core.json"),
        &serde_json::to_vec_pretty(&bad_proj_file).expect("ser"),
    )
    .expect("write bad proj");

    let mut bad_pass_file: ArchivePassportFile = serde_json::from_slice(
        &fs::read(archive_dir.join("passports/gemini_c1.json")).expect("read pass"),
    )
    .expect("parse pass");
    bad_pass_file.project_links[0].is_manual = false;
    bad_pass_file.project_links[0].context_note = Some("OVERWRITTEN".to_string());
    bad_pass_file.project_links[0].updated_at += 9999;
    connectome_core::write_atomic(
        &archive_dir.join("passports/gemini_c1.json"),
        &serde_json::to_vec_pretty(&bad_pass_file).expect("ser"),
    )
    .expect("write bad pass");

    sync_from_archive(&db2, &store).expect("resync with conflicts");
    assert_eq!(
        get_project(&db2, "connectome_core")
            .expect("get")
            .expect("exists")
            .name,
        "Connectome Core"
    );
    let ctx_after = get_chat_project_context(&db2, "gemini_c1").expect("ctx after");
    assert!(
        ctx_after
            .links
            .iter()
            .all(|l| l.is_manual && l.context_note.as_deref() != Some("OVERWRITTEN"))
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn deleted_projects_and_links_propagate_to_other_devices() {
    let base = temp_test_dir("contours_deletion");
    let store = ArchiveStore::new(base.join("archive"));
    store.ensure_layout().expect("layout");
    seed_chat(&store, "gemini_c1", "Shared chat");

    // Two devices with their own SQLite over one synced archive.
    let a = IndexDb::open(base.join("a.sqlite")).expect("open a");
    let b = IndexDb::open(base.join("b.sqlite")).expect("open b");
    sync_from_archive(&a, &store).expect("sync a");
    for id in ["keep", "gone"] {
        create_project(
            &a,
            &CreateProjectInput {
                id: Some(id.to_string()),
                name: id.to_string(),
                kind: ProjectKind::Project,
                summary: String::new(),
                status: ProjectStatus::Active,
                anchors: vec![],
                domains: vec![],
                is_manual: true,
            },
        )
        .expect("create");
        pin_chat_to_project(&a, id, "gemini_c1", ProjectLinkRole::Facet, None, false).expect("pin");
    }
    export_all_contours_to_archive(&a, &store).expect("export a");
    sync_from_archive(&b, &store).expect("sync b");
    assert_eq!(list_projects(&b).expect("list").len(), 2);
    assert_eq!(get_chat_project_context(&b, "gemini_c1").expect("ctx").links.len(), 2);

    // Device A unpins the chat from one project and deletes the other.
    assert!(unpin_chat_from_project(&a, "keep", "gemini_c1").expect("unpin"));
    export_chat_passport_and_links_to_archive(&a, &store, "gemini_c1").expect("export chat");
    assert!(delete_project(&a, "gone").expect("delete"));
    remove_project_from_archive(&store, "gone").expect("mark deleted");

    sync_from_archive(&b, &store).expect("sync b again");
    assert!(get_project(&b, "gone").expect("get").is_none());
    assert!(get_project(&b, "keep").expect("get").is_some());
    assert!(get_chat_project_context(&b, "gemini_c1").expect("ctx").links.is_empty());

    // Neither device brings them back.
    export_all_contours_to_archive(&b, &store).expect("export b");
    sync_from_archive(&a, &store).expect("sync a again");
    assert!(get_project(&a, "gone").expect("get").is_none());
    assert!(get_chat_project_context(&a, "gemini_c1").expect("ctx").links.is_empty());

    // Pinning again wins over the older marker.
    pin_chat_to_project(&b, "keep", "gemini_c1", ProjectLinkRole::Primary, None, true).expect("pin");
    export_chat_passport_and_links_to_archive(&b, &store, "gemini_c1").expect("export");
    sync_from_archive(&a, &store).expect("sync a");
    assert_eq!(get_chat_project_context(&a, "gemini_c1").expect("ctx").links.len(), 1);

    let _ = fs::remove_dir_all(&base);
}
