use std::fs;
use std::path::PathBuf;

use connectome_core::export::html::build_stored_zip;
use connectome_core::{ArchiveStore, Provider, Role, import_grok_zip_file};
use serde_json::json;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("connectome-{tag}-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

const TINY_PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];

#[test]
fn imports_grok_zip_with_double_slash_assets_and_bson_dates() {
    let root = temp_dir("grok-zip");
    let store = ArchiveStore::new(root.join("archive"));
    store.ensure_layout().expect("ensure layout");

    let backend = json!({
        "conversations": [
            {
                "conversation": {
                    "id": "conv-grok-1",
                    "title": "Grok test chat",
                    "create_time": "2026-12-11T23:53:31.447174Z",
                    "modify_time": "2026-12-26T10:19:53.631Z",
                    "leaf_response_id": "r2"
                },
                "responses": [
                    {
                        "response": {
                            "_id": "r1",
                            "conversation_id": "conv-grok-1",
                            "sender": "human",
                            "message": "Analyze this image",
                            "create_time": { "$date": { "$numberLong": "1797033223175" } },
                            "file_attachments": ["9c9e0d9a-b37b-4684-b50a-412f132acb7d"]
                        }
                    },
                    {
                        "response": {
                            "_id": "r2",
                            "conversation_id": "conv-grok-1",
                            "parent_response_id": "r1",
                            "sender": "ASSISTANT",
                            "model": "grok-3",
                            "message": "Here is my analysis.",
                            "create_time": { "$date": { "$numberLong": "1797033230000" } },
                            "steps": [
                                { "tagged_text": "Checking visual details." }
                            ],
                            "web_search_results": [
                                {
                                    "url": "https://example.com/ref",
                                    "title": "Reference",
                                    "preview": "Helpful snippet",
                                    "site_name": "Example"
                                }
                            ]
                        }
                    }
                ]
            }
        ],
        "projects": [],
        "tasks": [],
        "media_posts": []
    });

    let backend_bytes = serde_json::to_vec(&backend).expect("ser backend");
    let zip_bytes = build_stored_zip(&[
        (
            "ttl/30d/export_data/u1/prod-grok-backend.json",
            &backend_bytes,
        ),
        (
            "ttl/30d/export_data/u1/prod-mc-asset-server//9c9e0d9a-b37b-4684-b50a-412f132acb7d/content",
            TINY_PNG,
        ),
    ]);
    let zip_path = root.join("grok-export.zip");
    fs::write(&zip_path, &zip_bytes).expect("write zip");

    let report = import_grok_zip_file(&zip_path, &store).expect("import grok zip");
    assert_eq!(report.conversations_found, 1);
    assert_eq!(report.imported, 1);
    assert_eq!(report.skipped, 0);
    assert_eq!(report.media_imported, 1);

    let chat = store
        .read_chat("grok_conv-grok-1")
        .expect("read chat")
        .expect("chat exists");
    assert_eq!(chat.provider, Provider::Grok);
    assert_eq!(chat.title, "Grok test chat");
    assert_eq!(chat.model.as_deref(), Some("grok-3"));
    assert_eq!(chat.active_leaf_id.as_deref(), Some("r2"));
    assert_eq!(chat.root_ids, vec!["r1".to_string()]);

    let r1 = chat.nodes.get("r1").expect("r1");
    assert_eq!(r1.role, Role::User);
    assert_eq!(r1.attachments.len(), 1);
    assert_eq!(r1.attachments[0].mime_type, "image/png");
    assert!(r1.attachments[0].relative_path.ends_with(".png"));

    let r2 = chat.nodes.get("r2").expect("r2");
    assert_eq!(r2.role, Role::Assistant);
    assert_eq!(r2.thinking.as_deref(), Some("Checking visual details."));
    let cites = r2.metadata.get("citations").and_then(|v| v.as_array()).expect("citations");
    assert_eq!(cites.len(), 1);
    assert_eq!(cites[0]["url"], "https://example.com/ref");

    let report2 = import_grok_zip_file(&zip_path, &store).expect("second import");
    assert_eq!(report2.imported, 0);
    assert_eq!(report2.skipped, 1);

    let _ = fs::remove_dir_all(root);
}

#[test]
fn rejects_grok_zip_without_backend_json() {
    let root = temp_dir("grok-zip-empty");
    let store = ArchiveStore::new(root.join("archive"));
    store.ensure_layout().expect("ensure layout");

    let zip_bytes = build_stored_zip(&[("prod-mc-billing.json", b"{}")]);
    let zip_path = root.join("empty.zip");
    fs::write(&zip_path, &zip_bytes).expect("write zip");

    let err = import_grok_zip_file(&zip_path, &store).expect_err("should fail");
    assert!(err.to_string().contains("prod-grok-backend.json"));

    let _ = fs::remove_dir_all(root);
}
