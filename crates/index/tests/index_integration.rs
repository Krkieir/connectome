use std::collections::BTreeMap;
use std::fs;
use std::time::Duration;

use connectome_core::{
    ArchiveStore, AttachmentRef, CURRENT_ANNOTATION_SCHEMA, CURRENT_CHAT_SCHEMA, ChatAnnotation,
    ChatDocument, ManualEdge, MessageNode, Provider, Role,
};
use connectome_index::{
    ArchiveWatcher, EdgeType, EmbeddingEngine, GraphConfig, IndexDb, NoopEmbeddingEngine,
    SearchQuery, get_graph, get_related_chats, list_media_items, rebuild_graph_edges,
    reciprocal_rank_fusion, search_archive, sync_from_archive,
};
use chrono::{TimeZone, Utc};
use serde_json::Value;

type NodeSpec<'a> = (&'a str, Option<&'a str>, Role, &'a str, Option<&'a str>);

fn make_chat(
    ext_id: &str,
    provider: Provider,
    title: &str,
    nodes_spec: Vec<NodeSpec<'_>>,
    active_leaf: &str,
) -> ChatDocument {
    let ts = Utc.timestamp_opt(1700000000, 0).single().unwrap();
    let mut nodes = BTreeMap::new();
    let mut root_ids = Vec::new();

    for (id, parent, role, content, thinking) in &nodes_spec {
        if parent.is_none() {
            root_ids.push((*id).to_string());
        }
        nodes.insert(
            (*id).to_string(),
            MessageNode {
                id: (*id).to_string(),
                parent_id: parent.map(ToString::to_string),
                children_ids: Vec::new(),
                role: *role,
                timestamp: Some(ts),
                thinking: thinking.map(ToString::to_string),
                content_md: (*content).to_string(),
                attachments: Vec::new(),
                widgets: Vec::new(),
                metadata: Value::Null,
            },
        );
    }

    for (id, parent, _, _, _) in &nodes_spec {
        if let Some(pid) = parent
            && let Some(pnode) = nodes.get_mut(*pid)
        {
            pnode.children_ids.push((*id).to_string());
        }
    }

    let mut doc = ChatDocument {
        schema_version: CURRENT_CHAT_SCHEMA,
        id: format!("{}_{ext_id}", provider.as_str()),
        external_id: ext_id.to_string(),
        provider,
        title: title.to_string(),
        model: Some("gemini-4-neon".to_string()),
        created_at: ts,
        updated_at: ts,
        source_url: None,
        content_hash: String::new(),
        root_ids,
        active_leaf_id: Some(active_leaf.to_string()),
        nodes,
        metadata: Value::Null,
        unknown_blocks: Vec::new(),
    };
    doc.refresh_content_hash().unwrap();
    doc
}

#[test]
fn sync_search_update_delete_and_fts_integrity() {
    let temp_root = std::env::temp_dir().join(format!(
        "ai_archive_index_sync_test_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&temp_root);
    let store = ArchiveStore::new(temp_root.join("archive"));
    store.ensure_layout().unwrap();

    let chat1 = make_chat(
        "c1",
        Provider::Gemini,
        "Ёжик в тумане",
        vec![
            ("u1", None, Role::User, "Расскажи про самолёт и C++", None),
            (
                "a1_active",
                Some("u1"),
                Role::Assistant,
                "Самолёт летит быстро, а foo-bar и a:b работают.",
                Some("Секретное размышление про дирижабль"),
            ),
            (
                "a1_branch",
                Some("u1"),
                Role::Assistant,
                "Альтернативная ветка про паровоз",
                None,
            ),
        ],
        "a1_active",
    );
    store.write_chat(&chat1).unwrap();

    let ann1 = ChatAnnotation {
        schema_version: CURRENT_ANNOTATION_SCHEMA,
        chat_id: chat1.id.clone(),
        custom_title: Some("Замётка о полётах".to_string()),
        tags: vec!["aviation".to_string(), "cpp".to_string()],
        pinned: false,
        remote_pinned: false,
        pinned_node_ids: Vec::new(),
        notes_md: "Пчёлы тоже летают".to_string(),
        manual_links: Vec::new(),
        updated_at: Utc::now(),
    };
    store.write_annotation(&ann1).unwrap();

    let db = IndexDb::open(temp_root.join("local/cache.sqlite")).unwrap();
    let report = sync_from_archive(&db, &store).unwrap();
    assert_eq!(report.added_or_updated_chats, vec!["gemini_c1"]);
    assert_eq!(report.updated_annotations, vec!["gemini_c1"]);
    db.verify_fts_integrity().unwrap();

    // 1. ё -> е normalization across content, title, notes
    let hits = search_archive(
        &db,
        &SearchQuery {
            query: "самолет".to_string(),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!hits.is_empty());
    assert_eq!(hits[0].chat_id, "gemini_c1");

    let note_hits = search_archive(
        &db,
        &SearchQuery {
            query: "пчелы".to_string(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(note_hits.len(), 1);

    // 2. Special characters must not trigger FTS5 syntax errors
    for tricky in ["C++", "foo-bar", "a:b", "\"незакрытая кавычка", "+++"] {
        let res = search_archive(
            &db,
            &SearchQuery {
                query: tricky.to_string(),
                ..Default::default()
            },
        );
        assert!(res.is_ok(), "query `{tricky}` failed: {res:?}");
    }

    // 3. Active branch & thinking filters
    let inactive_hits = search_archive(
        &db,
        &SearchQuery {
            query: "паровоз".to_string(),
            only_active_branch: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(inactive_hits.is_empty());

    let no_think_hits = search_archive(
        &db,
        &SearchQuery {
            query: "дирижабль".to_string(),
            include_thinking: false,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(no_think_hits.is_empty());

    // 4. Update chat + delete annotation, verify FTS5 integrity stays intact
    let chat1_updated = make_chat(
        "c1",
        Provider::Gemini,
        "Ёжик в тумане 2",
        vec![("u1", None, Role::User, "Новый текст с буквой ёлка", None)],
        "u1",
    );
    store.write_chat(&chat1_updated).unwrap();
    fs::remove_file(store.root().join("annotations/gemini_c1.json")).unwrap();

    let report2 = sync_from_archive(&db, &store).unwrap();
    assert_eq!(report2.added_or_updated_chats, vec!["gemini_c1"]);
    assert_eq!(report2.updated_annotations, vec!["gemini_c1"]);
    db.verify_fts_integrity().unwrap();

    let old_note_hits = search_archive(
        &db,
        &SearchQuery {
            query: "пчелы".to_string(),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(old_note_hits.is_empty());

    // 5. Full rebuild_from_archive
    let rebuild_report = db.rebuild_from_archive(&store).unwrap();
    assert_eq!(rebuild_report.added_or_updated_chats, vec!["gemini_c1"]);
    db.verify_fts_integrity().unwrap();

    let _ = fs::remove_dir_all(&temp_root);
}

#[test]
fn graph_builder_semantic_tag_manual_and_dangling_fk() {
    let temp_root = std::env::temp_dir().join(format!(
        "ai_archive_index_graph_test_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&temp_root);
    let store = ArchiveStore::new(temp_root.join("archive"));
    store.ensure_layout().unwrap();

    let c1 = make_chat(
        "g1",
        Provider::Gemini,
        "Rust SQLite FTS5",
        vec![(
            "u1",
            None,
            Role::User,
            "Rust rusqlite sqlite fts5 tokenizer unicode61",
            None,
        )],
        "u1",
    );
    let c2 = make_chat(
        "g2",
        Provider::Gemini,
        "SQLite FTS5 Triggers",
        vec![(
            "u1",
            None,
            Role::User,
            "sqlite fts5 external content triggers rusqlite",
            None,
        )],
        "u1",
    );
    let c3 = make_chat(
        "g3",
        Provider::Claude,
        "Gardening Tomatoes",
        vec![(
            "u1",
            None,
            Role::User,
            "Watering tomatoes in greenhouse soil",
            None,
        )],
        "u1",
    );
    store.write_chat(&c1).unwrap();
    store.write_chat(&c2).unwrap();
    store.write_chat(&c3).unwrap();

    let a1 = ChatAnnotation {
        schema_version: CURRENT_ANNOTATION_SCHEMA,
        chat_id: c1.id.clone(),
        custom_title: None,
        tags: vec!["rust".to_string()],
        pinned: false,
        remote_pinned: false,
        pinned_node_ids: Vec::new(),
        notes_md: String::new(),
        manual_links: vec![
            ManualEdge {
                target_chat_id: c3.id.clone(),
                label: Some("break time".to_string()),
                created_at: Utc::now(),
            },
            ManualEdge {
                target_chat_id: "gemini_nonexistent".to_string(),
                label: Some("dangling".to_string()),
                created_at: Utc::now(),
            },
        ],
        updated_at: Utc::now(),
    };
    let a2 = ChatAnnotation {
        schema_version: CURRENT_ANNOTATION_SCHEMA,
        chat_id: c2.id.clone(),
        custom_title: None,
        tags: vec!["rust".to_string()],
        pinned: false,
        remote_pinned: false,
        pinned_node_ids: Vec::new(),
        notes_md: String::new(),
        manual_links: Vec::new(),
        updated_at: Utc::now(),
    };
    store.write_annotation(&a1).unwrap();
    store.write_annotation(&a2).unwrap();

    let db = IndexDb::open_in_memory().unwrap();
    sync_from_archive(&db, &store).unwrap();

    let edge_count = rebuild_graph_edges(
        &db,
        &store,
        &GraphConfig {
            min_similarity: 0.05,
            top_k: 5,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(edge_count >= 3);

    let graph = get_graph(&db, None).unwrap();
    assert_eq!(graph.nodes.len(), 3);
    assert!(graph.edges.iter().any(|e| e.edge_type == EdgeType::Semantic));
    assert!(graph.edges.iter().any(|e| e.edge_type == EdgeType::Tag));
    assert!(
        graph
            .edges
            .iter()
            .any(|e| e.edge_type == EdgeType::Manual && e.target_chat_id == "claude_g3")
    );

    let related = get_related_chats(&db, &c1.id, 10).unwrap();
    assert!(related.iter().any(|r| r.chat_id == c2.id));
    assert!(related.iter().any(|r| r.chat_id == c3.id));

    let _ = fs::remove_dir_all(&temp_root);
}

#[tokio::test]
async fn watcher_detects_atomic_chat_write_and_triggers_search() {
    let temp_root = std::env::temp_dir().join(format!(
        "ai_archive_index_watch_test_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&temp_root);
    let store = ArchiveStore::new(temp_root.join("archive"));
    store.ensure_layout().unwrap();

    let db = IndexDb::open(temp_root.join("local/cache.sqlite")).unwrap();
    let watcher =
        ArchiveWatcher::start_with_debounce(db.clone(), store.clone(), Duration::from_millis(150))
            .unwrap();
    let mut rx = watcher.subscribe();

    let new_chat = make_chat(
        "watch1",
        Provider::Gemini,
        "Watcher Test Chat",
        vec![("u1", None, Role::User, "Уникальное словосинхрофазотрон", None)],
        "u1",
    );
    store.write_chat(&new_chat).unwrap();

    let event = tokio::time::timeout(Duration::from_secs(5), rx.recv())
        .await
        .expect("watcher should emit event within 5s")
        .expect("broadcast channel should not close");

    assert!(event.updated_chat_ids.contains(&new_chat.id));

    let hits = search_archive(
        &db,
        &SearchQuery {
            query: "словосинхрофазотрон".to_string(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].chat_id, new_chat.id);

    watcher.shutdown().await;
    let _ = fs::remove_dir_all(&temp_root);
}

#[test]
fn embeddings_noop_and_rrf() {
    let engine = NoopEmbeddingEngine;
    assert_eq!(engine.model_name(), "noop");
    assert_eq!(engine.dim(), 0);
    let res = engine.embed_batch(&["hello", "world"]).unwrap();
    assert_eq!(res.len(), 2);

    let fts = ["chat_a", "chat_b", "chat_c"];
    let vec = ["chat_b", "chat_d", "chat_a"];
    let fused = reciprocal_rank_fusion(&[&fts, &vec], 60.0);
    assert_eq!(fused[0].0, "chat_b");
    assert_eq!(fused[1].0, "chat_a");
}

#[test]
fn list_media_items_filters_and_sorts() {
    let temp_root = std::env::temp_dir().join(format!("connectome_media_{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp_root);
    let archive_dir = temp_root.join("archive");
    let store = ArchiveStore::new(&archive_dir);
    store.ensure_layout().unwrap();

    let mut chat1 = make_chat(
        "media_chat_1",
        Provider::Gemini,
        "Chat with images",
        vec![("u1", None, Role::User, "Look at this", None)],
        "u1",
    );
    chat1.nodes.get_mut("u1").unwrap().attachments = vec![
        AttachmentRef {
            id: "a1".to_string(),
            sha256: "abc123".to_string(),
            filename: "photo.png".to_string(),
            mime_type: "image/png".to_string(),
            size_bytes: 2048,
            relative_path: "assets/media/abc123.png".to_string(),
        },
        // Duplicate sha256 in same chat should be deduplicated
        AttachmentRef {
            id: "a2".to_string(),
            sha256: "abc123".to_string(),
            filename: "photo.png".to_string(),
            mime_type: "image/png".to_string(),
            size_bytes: 2048,
            relative_path: "assets/media/abc123.png".to_string(),
        },
        // Remote synthetic placeholder should be excluded
        AttachmentRef {
            id: "a3".to_string(),
            sha256: String::new(),
            filename: "image_1.jpg".to_string(),
            mime_type: "image/jpeg".to_string(),
            size_bytes: 0,
            relative_path: "https://example.com/image_1.jpg".to_string(),
        },
    ];
    chat1.content_hash = chat1.compute_content_hash().unwrap();
    store.write_chat(&chat1).unwrap();

    let db = IndexDb::open_in_memory().unwrap();
    sync_from_archive(&db, &store).unwrap();

    let items = list_media_items(&db, &store).unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].chat_id, chat1.id);
    assert_eq!(items[0].filename, "photo.png");
    assert_eq!(items[0].provider, "gemini");

    let _ = fs::remove_dir_all(&temp_root);
}

#[test]
fn indexes_and_filters_chats_by_account() {
    let temp_root = std::env::temp_dir().join(format!(
        "connectome_index_account_filter_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&temp_root);
    let archive_dir = temp_root.join("archive");
    let db_path = temp_root.join("cache.sqlite");

    let store = ArchiveStore::new(&archive_dir);
    store.ensure_layout().unwrap();

    let mut c1 = make_chat(
        "acc_chat_1",
        Provider::Gemini,
        "Work Gemini Chat",
        vec![("u1", None, Role::User, "Hello from work account", None)],
        "u1",
    );
    c1.metadata = serde_json::json!({
        "account_id": "acc_1",
        "account_label": "work@gmail.com"
    });
    c1.refresh_content_hash().unwrap();
    store.write_chat(&c1).unwrap();

    let mut c2 = make_chat(
        "acc_chat_2",
        Provider::Gemini,
        "Personal Gemini Chat",
        vec![("u1", None, Role::User, "Hello from personal account", None)],
        "u1",
    );
    c2.metadata = serde_json::json!({
        "account_id": "acc_2",
        "account_label": "personal@gmail.com"
    });
    c2.refresh_content_hash().unwrap();
    store.write_chat(&c2).unwrap();

    let db = IndexDb::open(&db_path).unwrap();
    sync_from_archive(&db, &store).unwrap();

    let list = db.list_chats(50, 0).unwrap();
    assert_eq!(list.len(), 2);
    let item1 = list.iter().find(|c| c.chat_id == "gemini_acc_chat_1").unwrap();
    assert_eq!(item1.account_id.as_deref(), Some("acc_1"));
    assert_eq!(item1.account_label.as_deref(), Some("work@gmail.com"));

    let hits = search_archive(
        &db,
        &SearchQuery {
            query: "Hello".to_string(),
            provider: Some("gemini".to_string()),
            account_id: Some("acc_2".to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].chat_id, "gemini_acc_chat_2");
    assert_eq!(hits[0].account_label.as_deref(), Some("personal@gmail.com"));

    let stats = connectome_index::get_archive_stats(
        &db,
        &connectome_index::StatsQuery {
            provider: Some("gemini".to_string()),
            account_id: Some("acc_1".to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(stats.overview.total_chats, 1);
    assert_eq!(stats.available_accounts.len(), 2);

    let _ = fs::remove_dir_all(&temp_root);
}

#[test]
fn fuzzy_and_prefix_search_handles_typos_and_respects_filters() {
    let temp_root = std::env::temp_dir().join(format!(
        "connectome_index_fuzzy_test_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&temp_root);
    let store = ArchiveStore::new(temp_root.join("archive"));
    store.ensure_layout().unwrap();

    let c1 = make_chat(
        "f1",
        Provider::Gemini,
        "Программирование на Rust",
        vec![
            ("u1", None, Role::User, "Расскажи про самолёт и быструю разработку", None),
            (
                "a1",
                Some("u1"),
                Role::Assistant,
                "Асинхронный рантайм tokio работает отлично.",
                Some("Внутреннее размышление про дирижабль"),
            ),
            (
                "a1_alt",
                Some("u1"),
                Role::Assistant,
                "Альтернативный ответ про вертолёт",
                None,
            ),
        ],
        "a1",
    );
    let c2 = make_chat(
        "f2",
        Provider::ChatGpt,
        "Кулинария и рецепты",
        vec![("u1", None, Role::User, "Как испечь шоколадный торт", None)],
        "u1",
    );
    store.write_chat(&c1).unwrap();
    store.write_chat(&c2).unwrap();

    let db = IndexDb::open_in_memory().unwrap();
    sync_from_archive(&db, &store).unwrap();

    // Typo in title (missing double 'м')
    let title_typo = search_archive(
        &db,
        &SearchQuery {
            query: "програмирование".to_string(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(title_typo.first().map(|h| h.chat_id.as_str()), Some("gemini_f1"));

    // Prefix in title
    let prefix = search_archive(
        &db,
        &SearchQuery {
            query: "програм".to_string(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(prefix.first().map(|h| h.chat_id.as_str()), Some("gemini_f1"));

    // Substitution & transposition typos in message body
    for typo in ["самалет", "саомлет", "самолт", "асинхроный", "tokoi"] {
        let hits = search_archive(
            &db,
            &SearchQuery {
                query: typo.to_string(),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            hits.first().map(|h| h.chat_id.as_str()),
            Some("gemini_f1"),
            "expected typo `{typo}` to match gemini_f1, got {hits:?}"
        );
    }

    // Typo in multi-word query
    let multi = search_archive(
        &db,
        &SearchQuery {
            query: "шаколадный торте".to_string(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(multi.first().map(|h| h.chat_id.as_str()), Some("chatgpt_f2"));

    // Respects include_thinking=false even with typo
    let no_think = search_archive(
        &db,
        &SearchQuery {
            query: "дирежабль".to_string(),
            include_thinking: false,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(no_think.is_empty(), "expected empty without thinking, got {no_think:?}");

    // Finds typo in thinking when include_thinking=true
    let with_think = search_archive(
        &db,
        &SearchQuery {
            query: "дирежабль".to_string(),
            include_thinking: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(with_think.first().map(|h| h.chat_id.as_str()), Some("gemini_f1"));

    // Respects only_active_branch=true even with typo
    let active_only = search_archive(
        &db,
        &SearchQuery {
            query: "верталет".to_string(),
            only_active_branch: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(active_only.is_empty(), "expected empty on inactive branch, got {active_only:?}");

    // Respects provider filter even with typo
    let wrong_provider = search_archive(
        &db,
        &SearchQuery {
            query: "самалет".to_string(),
            provider: Some("chatgpt".to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(wrong_provider.is_empty());

    // Exact match ranks strictly above fuzzy match
    let c3 = make_chat(
        "f3",
        Provider::Gemini,
        "Чат с опечаткой",
        vec![("u1", None, Role::User, "Точный текст про самалет", None)],
        "u1",
    );
    store.write_chat(&c3).unwrap();
    sync_from_archive(&db, &store).unwrap();
    let ranked = search_archive(
        &db,
        &SearchQuery {
            query: "самалет".to_string(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(ranked.first().map(|h| h.chat_id.as_str()), Some("gemini_f3"));
    assert!(ranked.iter().any(|h| h.chat_id == "gemini_f1"));

    let _ = fs::remove_dir_all(&temp_root);
}
