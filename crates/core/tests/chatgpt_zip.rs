use std::fs;
use std::path::PathBuf;

use connectome_core::export::html::build_stored_zip;
use connectome_core::{ArchiveStore, import_chatgpt_zip_file};
use serde_json::json;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("connectome-{tag}-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

// Minimal valid 1x1 PNG bytes.
const TINY_PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];

#[test]
fn imports_chunked_chatgpt_zip_with_media_and_skips_unchanged() {
    let root = temp_dir("chatgpt-zip");
    let archive_dir = root.join("archive");
    let store = ArchiveStore::new(&archive_dir);
    store.ensure_layout().expect("ensure layout");

    let conv0 = json!([
        {
            "conversation_id": "zip-conv-1",
            "title": "First ZIP chat",
            "create_time": 1730000000.0,
            "update_time": 1730000100.0,
            "current_node": "a1",
            "mapping": {
                "u1": {
                    "id": "u1",
                    "parent": null,
                    "children": ["a1"],
                    "message": {
                        "id": "u1",
                        "author": { "role": "user" },
                        "content": {
                            "content_type": "multimodal_text",
                            "parts": [
                                {
                                    "content_type": "image_asset_pointer",
                                    "asset_pointer": "file-service://file-abc123",
                                    "mime_type": "image/png"
                                },
                                "Describe this image"
                            ]
                        }
                    }
                },
                "a1": {
                    "id": "a1",
                    "parent": "u1",
                    "children": [],
                    "message": {
                        "id": "a1",
                        "author": { "role": "assistant" },
                        "content": { "content_type": "text", "parts": ["It is a tiny PNG."] }
                    }
                }
            }
        }
    ]);

    let conv1 = json!([
        {
            "conversation_id": "zip-conv-2",
            "title": "Second ZIP chat",
            "create_time": 1730000200.0,
            "update_time": 1730000300.0,
            "current_node": "u2",
            "mapping": {
                "u2": {
                    "id": "u2",
                    "parent": null,
                    "children": [],
                    "message": {
                        "id": "u2",
                        "author": { "role": "user" },
                        "content": {
                            "content_type": "text",
                            "parts": ["Hello from chunk 1"]
                        },
                        "metadata": {
                            "attachments": [
                                { "id": "sediment://file_xyz789", "name": "diagram.png", "mime_type": "image/png" }
                            ]
                        }
                    }
                }
            }
        }
    ]);

    let c0_bytes = serde_json::to_vec(&conv0).expect("ser conv0");
    let c1_bytes = serde_json::to_vec(&conv1).expect("ser conv1");
    let junk = b"[]".to_vec();

    let zip_bytes = build_stored_zip(&[
        ("export/conversations-000.json", &c0_bytes),
        ("export/conversations-001.json", &c1_bytes),
        ("__MACOSX/export/conversations.json", &junk),
        ("export/file-abc123-sanitized.png", TINY_PNG),
        ("export/dalle-generations/file_xyz789-00112233.png", TINY_PNG),
    ]);
    let zip_path = root.join("chatgpt-export.zip");
    fs::write(&zip_path, &zip_bytes).expect("write zip");

    let report1 = import_chatgpt_zip_file(&zip_path, &store).expect("first import");
    assert_eq!(report1.conversations_found, 2);
    assert_eq!(report1.imported, 2);
    assert_eq!(report1.skipped, 0);
    assert_eq!(report1.media_imported, 2);

    let chat1 = store
        .read_chat("chatgpt_zip-conv-1")
        .expect("read chat1")
        .expect("chat1 exists");
    let u1 = chat1.nodes.get("u1").expect("u1 exists");
    assert_eq!(u1.attachments.len(), 1);
    assert_eq!(u1.attachments[0].id, "file-abc123");
    assert!(u1.attachments[0].relative_path.starts_with("assets/media/"));
    assert!(store.resolve_safe(&u1.attachments[0].relative_path).unwrap().exists());

    let chat2 = store
        .read_chat("chatgpt_zip-conv-2")
        .expect("read chat2")
        .expect("chat2 exists");
    let u2 = chat2.nodes.get("u2").expect("u2 exists");
    assert_eq!(u2.attachments.len(), 1);
    assert_eq!(u2.attachments[0].id, "file_xyz789");
    assert_eq!(u2.attachments[0].filename, "diagram.png");

    // Second import should skip unchanged chats cleanly.
    let report2 = import_chatgpt_zip_file(&zip_path, &store).expect("second import");
    assert_eq!(report2.imported, 0);
    assert_eq!(report2.skipped, 2);

    let _ = fs::remove_dir_all(root);
}

#[test]
fn rejects_zip_without_conversations_json() {
    let root = temp_dir("chatgpt-zip-empty");
    let store = ArchiveStore::new(root.join("archive"));
    store.ensure_layout().expect("ensure layout");

    let zip_bytes = build_stored_zip(&[("user.json", b"{}")]);
    let zip_path = root.join("empty.zip");
    fs::write(&zip_path, &zip_bytes).expect("write zip");

    let err = import_chatgpt_zip_file(&zip_path, &store).expect_err("should fail");
    assert!(err.to_string().contains("conversations.json"));

    let _ = fs::remove_dir_all(root);
}

#[test]
fn resolves_dat_filenames_from_asset_name_map_and_magic_bytes() {
    let root = temp_dir("chatgpt-zip-dat");
    let store = ArchiveStore::new(root.join("archive"));
    store.ensure_layout().expect("ensure layout");

    let conv = json!([
        {
            "conversation_id": "dat-conv",
            "title": "DAT names",
            "create_time": 1730000000.0,
            "current_node": "u1",
            "mapping": {
                "u1": {
                    "id": "u1",
                    "parent": null,
                    "children": [],
                    "message": {
                        "id": "u1",
                        "author": { "role": "user" },
                        "content": {
                            "content_type": "multimodal_text",
                            "parts": [
                                {
                                    "content_type": "image_asset_pointer",
                                    "asset_pointer": "file-service://file-mapped1"
                                },
                                {
                                    "content_type": "image_asset_pointer",
                                    "asset_pointer": "file-service://file-bare2"
                                }
                            ]
                        }
                    }
                }
            }
        }
    ]);
    let map = json!({
        "file-mapped1.dat": "my_photo",
    });

    let zip_bytes = build_stored_zip(&[
        ("conversations-000.json", &serde_json::to_vec(&conv).expect("ser conv")),
        ("conversation_asset_file_names.json", &serde_json::to_vec(&map).expect("ser map")),
        ("file-mapped1.dat", TINY_PNG),
        ("file-bare2.dat", TINY_PNG),
    ]);
    let zip_path = root.join("dat.zip");
    fs::write(&zip_path, &zip_bytes).expect("write zip");

    let report = import_chatgpt_zip_file(&zip_path, &store).expect("import dat zip");
    assert_eq!(report.imported, 1);
    assert_eq!(report.media_imported, 2);

    let chat = store.read_chat("chatgpt_dat-conv").unwrap().unwrap();
    let names: Vec<&str> = chat.nodes["u1"].attachments.iter().map(|a| a.filename.as_str()).collect();
    assert!(names.contains(&"my_photo.png"), "got {names:?}");
    assert!(names.contains(&"file-bare2.png"), "got {names:?}");

    let _ = fs::remove_dir_all(root);
}
