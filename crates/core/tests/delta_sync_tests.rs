use std::collections::BTreeMap;

use chrono::{TimeZone, Utc};
use connectome_core::{
    ArchiveStore, CURRENT_ANNOTATION_SCHEMA, CURRENT_CHAT_SCHEMA, ChatAnnotation, ChatDocument,
    DeltaEarlyStop, ManualEdge, MessageNode, Provider, Role, is_auto_pause_error,
    load_auto_sync_config, save_auto_sync_config, AutoSyncConfig,
};
use serde_json::Value;

#[test]
fn delta_early_stop_stops_pagination_on_unchanged_window_and_resets_on_new_chat() {
    let mut stop = DeltaEarlyStop::new(3);
    // Page 0: 1 new chat, 1 updated chat, 2 unchanged chats -> should not stop yet
    assert!(!stop.observe(false, true));
    assert!(!stop.observe(true, true));
    assert!(!stop.observe(true, false));
    assert!(!stop.observe(true, false));
    // Page 1: 1st chat unchanged -> 3 consecutive unchanged -> stop!
    assert!(stop.observe(true, false));
    assert!(stop.triggered());
}

#[test]
fn updating_chat_document_in_archive_preserves_user_annotation() {
    let root = std::env::temp_dir().join(format!(
        "connectome_delta_ann_{}",
        Utc::now().timestamp_nanos_opt().unwrap_or(42)
    ));
    let store = ArchiveStore::new(&root);
    store.ensure_layout().expect("layout");

    let t0 = Utc.with_ymd_and_hms(2026, 1, 1, 12, 0, 0).single().expect("t0");
    let mut nodes = BTreeMap::new();
    nodes.insert(
        "n1".to_string(),
        MessageNode {
            id: "n1".to_string(),
            parent_id: None,
            children_ids: vec![],
            role: Role::User,
            timestamp: Some(t0),
            thinking: None,
            content_md: "Initial message".to_string(),
            attachments: vec![],
            widgets: vec![],
            metadata: Value::Null,
        },
    );
    let mut doc = ChatDocument {
        schema_version: CURRENT_CHAT_SCHEMA,
        id: "gemini_delta1".to_string(),
        external_id: "delta1".to_string(),
        provider: Provider::Gemini,
        title: "Delta Test".to_string(),
        model: None,
        created_at: t0,
        updated_at: t0,
        source_url: None,
        content_hash: String::new(),
        root_ids: vec!["n1".to_string()],
        active_leaf_id: Some("n1".to_string()),
        nodes,
        metadata: Value::Null,
        unknown_blocks: vec![],
    };
    doc.refresh_content_hash().expect("hash");
    store.write_chat(&doc).expect("write chat v1");

    let ann = ChatAnnotation {
        schema_version: CURRENT_ANNOTATION_SCHEMA,
        chat_id: doc.id.clone(),
        custom_title: Some("Мой заголовок".to_string()),
        tags: vec!["important".to_string()],
        pinned: true,
        remote_pinned: false,
        pinned_node_ids: vec!["n1".to_string()],
        notes_md: "User note must survive delta sync".to_string(),
        manual_links: vec![ManualEdge {
            target_chat_id: "gemini_other".to_string(),
            label: Some("related".to_string()),
            created_at: t0,
        }],
        updated_at: t0,
    };
    store.write_annotation(&ann).expect("write annotation");

    // Simulate delta sync rewriting chat document with new message
    doc.append_message(Some("n1"), Role::Assistant, "New reply".to_string(), None, Value::Null)
        .expect("append");
    store.write_chat(&doc).expect("write chat v2");

    // Annotation must remain completely intact
    let reloaded = store
        .read_annotation(&doc.id)
        .expect("read ann")
        .expect("ann exists");
    assert_eq!(reloaded.custom_title.as_deref(), Some("Мой заголовок"));
    assert_eq!(reloaded.tags, vec!["important".to_string()]);
    assert!(reloaded.pinned);
    assert_eq!(reloaded.notes_md, "User note must survive delta sync");
    assert_eq!(reloaded.manual_links.len(), 1);

    let cfg = AutoSyncConfig {
        enabled: true,
        interval_minutes: 15,
        sync_gemini: true,
        sync_chatgpt: true,
        sync_antigravity: true,
        sync_deepseek: true,
        sync_perplexity: true,
    };
    let saved = save_auto_sync_config(&root, &cfg).expect("save cfg");
    assert_eq!(load_auto_sync_config(&root), saved);
    assert!(is_auto_pause_error("HTTP 429 captcha required"));

    let _ = std::fs::remove_dir_all(&root);
}
