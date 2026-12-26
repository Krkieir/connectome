use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use chrono::{TimeZone, Utc};
use connectome_core::cloud::filen::crypto;
use connectome_core::cloud::merge::{MergeOutcome, try_merge_archive_file};
use connectome_core::cloud::{
    BoxFuture, CloudStorage, CloudSyncEngine, RemoteFile, RemoteFileRef, RemoteFolder,
    RemoteListing, UploadedFile, should_sync_relative_path,
};
use connectome_core::{
    ArchiveStore, CURRENT_ANNOTATION_SCHEMA, CURRENT_CHAT_SCHEMA, ChatAnnotation, ChatDocument,
    CoreError, ManualEdge, MessageNode, Provider, Role,
};
use serde_json::json;

#[test]
fn filen_crypto_metadata_and_chunk_roundtrip() {
    let mk1 = crypto::random_string(64);
    let mk2 = crypto::random_string(64);

    let enc = crypto::encrypt_metadata(r#"{"name":"archive"}"#, &mk2).unwrap();
    assert!(enc.starts_with("002"));
    assert!(enc.len() > 15);
    assert!(enc[3..15].bytes().all(|b| b.is_ascii_alphanumeric()));

    // Wrong key fails; multi-key fallback finds mk2.
    assert_eq!(crypto::decrypt_metadata(&enc, &[mk1.clone()]), None);
    assert_eq!(
        crypto::decrypt_metadata(&enc, &[mk1, mk2]),
        Some(r#"{"name":"archive"}"#.to_string())
    );

    let file_key = crypto::generate_file_key();
    assert_eq!(file_key.len(), 32);
    let payload = b"hello filen e2ee world!".to_vec();
    let mut ct = crypto::encrypt_chunk(&payload, &file_key).unwrap();
    assert_eq!(ct.len(), 12 + payload.len() + 16);
    assert_eq!(crypto::decrypt_chunk(&ct, &file_key).unwrap(), payload);

    // Tampered ciphertext must fail GCM authentication.
    let last = ct.len() - 1;
    ct[last] ^= 0x01;
    assert!(crypto::decrypt_chunk(&ct, &file_key).is_err());

    // nameHashed v2 is case-insensitive.
    assert_eq!(
        crypto::hash_file_name_v2("MyFolder"),
        crypto::hash_file_name_v2("myfolder")
    );
    assert_eq!(crypto::hash_file_name_v2("test").len(), 40);
}

#[test]
fn filen_derive_auth_v2_and_v3_shapes() {
    let salt_v2 = "0123456789abcdef0123456789abcdef";
    let d2 = crypto::derive_auth("secret-password", salt_v2, 2).unwrap();
    assert_eq!(d2.master_key.len(), 64);
    assert_eq!(d2.password.len(), 128);
    // Deterministic for same inputs
    let d2_again = crypto::derive_auth("secret-password", salt_v2, 2).unwrap();
    assert_eq!(d2, d2_again);

    let salt_v3 = "00112233445566778899aabbccddeeff";
    let d3 = crypto::derive_auth("secret-password", salt_v3, 3).unwrap();
    assert_eq!(d3.master_key.len(), 64);
    assert_eq!(d3.password.len(), 64);
    let d3_again = crypto::derive_auth("secret-password", salt_v3, 3).unwrap();
    assert_eq!(d3, d3_again);
    assert!(crypto::derive_auth("secret-password", salt_v3, 99).is_err());
}

#[test]
fn should_sync_skips_hidden_temp_and_sqlite_files() {
    assert!(should_sync_relative_path("chats/gemini_1.json"));
    assert!(should_sync_relative_path("annotations/gemini_1.json"));
    assert!(should_sync_relative_path("assets/media/abc.png"));
    assert!(should_sync_relative_path("manifest.json"));

    assert!(!should_sync_relative_path(".conflicts/x.json"));
    assert!(!should_sync_relative_path("chats/.tmp"));
    assert!(!should_sync_relative_path("chats/foo.json.tmp"));
    assert!(!should_sync_relative_path("cache.sqlite"));
    assert!(!should_sync_relative_path("cache.sqlite-wal"));
    assert!(!should_sync_relative_path("chats/a.sync-conflict-20260101.json"));
    assert!(!should_sync_relative_path(".stfolder/marker"));
}

#[test]
fn merge_annotations_combines_tags_pins_links_and_notes() {
    let t1 = Utc.with_ymd_and_hms(2026, 1, 1, 10, 0, 0).unwrap();
    let t2 = Utc.with_ymd_and_hms(2026, 1, 1, 11, 0, 0).unwrap();

    let local = ChatAnnotation {
        schema_version: CURRENT_ANNOTATION_SCHEMA,
        chat_id: "gemini_1".into(),
        custom_title: Some("Local Title".into()),
        tags: vec!["rust".into(), "sync".into()],
        pinned: true,
        remote_pinned: false,
        pinned_node_ids: vec!["n1".into()],
        notes_md: "Local note".into(),
        manual_links: vec![ManualEdge {
            target_chat_id: "gemini_2".into(),
            label: Some("ref A".into()),
            created_at: t1,
        }],
        updated_at: t1,
    };
    let remote = ChatAnnotation {
        schema_version: CURRENT_ANNOTATION_SCHEMA,
        chat_id: "gemini_1".into(),
        custom_title: Some("Remote Title".into()),
        tags: vec!["sync".into(), "filen".into()],
        pinned: false,
        remote_pinned: true,
        pinned_node_ids: vec!["n2".into()],
        notes_md: "Remote note".into(),
        manual_links: vec![ManualEdge {
            target_chat_id: "gemini_3".into(),
            label: Some("ref B".into()),
            created_at: t2,
        }],
        updated_at: t2,
    };

    let out = try_merge_archive_file(
        "annotations/gemini_1.json",
        &serde_json::to_vec(&local).unwrap(),
        &serde_json::to_vec(&remote).unwrap(),
    );
    let MergeOutcome::Merged { bytes, .. } = out else {
        panic!("expected Merged outcome");
    };
    let merged: ChatAnnotation = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(merged.tags, vec!["rust", "sync", "filen"]);
    assert!(merged.pinned);
    assert!(merged.remote_pinned);
    assert_eq!(merged.pinned_node_ids, vec!["n1", "n2"]);
    assert_eq!(merged.custom_title.as_deref(), Some("Remote Title"));
    assert!(merged.notes_md.contains("Local note"));
    assert!(merged.notes_md.contains("Remote note"));
    assert_eq!(merged.manual_links.len(), 2);
}

#[test]
fn merge_chats_unions_distinct_nodes_and_flags_divergent_same_node() {
    let t1 = Utc.with_ymd_and_hms(2026, 2, 1, 10, 0, 0).unwrap();
    let t2 = Utc.with_ymd_and_hms(2026, 2, 1, 11, 0, 0).unwrap();
    let mk_node = |id: &str, role: Role, parent: Option<&str>, text: &str| MessageNode {
        id: id.into(),
        parent_id: parent.map(str::to_string),
        children_ids: vec![],
        role,
        timestamp: Some(t1),
        thinking: None,
        content_md: text.into(),
        attachments: vec![],
        widgets: vec![],
        metadata: serde_json::Value::Null,
    };

    let mut local_nodes = BTreeMap::new();
    let mut n1 = mk_node("n1", Role::User, None, "Hi");
    n1.children_ids = vec!["n2".into()];
    local_nodes.insert("n1".into(), n1);
    local_nodes.insert("n2".into(), mk_node("n2", Role::Assistant, Some("n1"), "Local reply"));

    let mut local = ChatDocument {
        schema_version: CURRENT_CHAT_SCHEMA,
        id: "connectome_c1".into(),
        external_id: "c1".into(),
        provider: Provider::Connectome,
        title: "Test".into(),
        model: None,
        created_at: t1,
        updated_at: t1,
        source_url: None,
        content_hash: String::new(),
        root_ids: vec!["n1".into()],
        active_leaf_id: Some("n2".into()),
        nodes: local_nodes,
        metadata: serde_json::Value::Null,
        unknown_blocks: vec![],
    };
    local.refresh_content_hash().unwrap();

    let mut remote = local.clone();
    remote.updated_at = t2;
    remote.nodes.remove("n2");
    remote.nodes.get_mut("n1").unwrap().children_ids = vec!["n3".into()];
    remote.nodes.insert("n3".into(), mk_node("n3", Role::Assistant, Some("n1"), "Remote reply"));
    remote.active_leaf_id = Some("n3".into());
    remote.refresh_content_hash().unwrap();

    let merged_out = try_merge_archive_file(
        "chats/connectome_c1.json",
        &serde_json::to_vec(&local).unwrap(),
        &serde_json::to_vec(&remote).unwrap(),
    );
    let MergeOutcome::Merged { bytes, .. } = merged_out else {
        panic!("expected Merged chat");
    };
    let merged: ChatDocument = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(merged.nodes.len(), 3);
    assert_eq!(merged.nodes["n1"].children_ids, vec!["n2", "n3"]);
    assert_eq!(merged.active_leaf_id.as_deref(), Some("n3"));
    assert_eq!(merged.content_hash, merged.compute_content_hash().unwrap());

    // Divergent text on the same node falls back to Conflict.
    let mut diverged = local.clone();
    diverged.nodes.get_mut("n2").unwrap().content_md = "Completely different answer".into();
    diverged.refresh_content_hash().unwrap();
    let conflict_out = try_merge_archive_file(
        "chats/connectome_c1.json",
        &serde_json::to_vec(&local).unwrap(),
        &serde_json::to_vec(&diverged).unwrap(),
    );
    assert!(matches!(conflict_out, MergeOutcome::Conflict { .. }));
}

#[test]
fn merge_project_and_passport_respect_manual_and_deletion_markers() {
    let lp = json!({
        "schema_version": 1,
        "project": {
            "id": "p1", "name": "Manual Name", "is_manual": true,
            "anchors": ["a"], "domains": ["rust"],
            "first_activity_at": 100, "last_activity_at": 200, "updated_at": 200
        }
    });
    let rp = json!({
        "schema_version": 1,
        "project": {
            "id": "p1", "name": "Auto Name", "is_manual": false,
            "anchors": ["b"], "domains": ["sync"],
            "first_activity_at": 50, "last_activity_at": 300, "updated_at": 300
        }
    });
    let MergeOutcome::Merged { bytes, .. } = try_merge_archive_file(
        "projects/p1.json",
        &serde_json::to_vec(&lp).unwrap(),
        &serde_json::to_vec(&rp).unwrap(),
    ) else {
        panic!("expected merged project");
    };
    let mp: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(mp["project"]["name"], "Manual Name");
    assert_eq!(mp["project"]["anchors"], json!(["a", "b"]));
    assert_eq!(mp["project"]["first_activity_at"], 50);
    assert_eq!(mp["project"]["last_activity_at"], 300);

    // Passport removal marker beats older auto link.
    let lpass = json!({
        "schema_version": 1,
        "chat_id": "c1",
        "passport": null,
        "project_links": [{ "project_id": "p1", "source": "auto", "updated_at": 100 }],
        "removed_links": []
    });
    let rpass = json!({
        "schema_version": 1,
        "chat_id": "c1",
        "passport": null,
        "project_links": [{ "project_id": "p2", "source": "manual", "updated_at": 150 }],
        "removed_links": [{ "project_id": "p1", "is_manual": true, "removed_at": 200 }]
    });
    let MergeOutcome::Merged { bytes, .. } = try_merge_archive_file(
        "passports/c1.json",
        &serde_json::to_vec(&lpass).unwrap(),
        &serde_json::to_vec(&rpass).unwrap(),
    ) else {
        panic!("expected merged passport");
    };
    let mpass: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let links = mpass["project_links"].as_array().unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0]["project_id"], "p2");
}

// -------- In-memory mock CloudStorage for CloudSyncEngine tests --------

#[derive(Default)]
struct MockState {
    next_id: u64,
    folders: HashMap<String, Vec<(String, String)>>, // parent_id -> [(folder_id, name)]
    files: HashMap<String, Vec<(RemoteFile, Vec<u8>)>>, // parent_id -> [(RemoteFile, bytes)]
}

#[derive(Clone, Default)]
struct MockCloud {
    inner: Arc<Mutex<MockState>>,
}

impl MockCloud {
    fn new() -> Self {
        let mut s = MockState::default();
        s.folders.insert("root".into(), vec![]);
        s.files.insert("root".into(), vec![]);
        Self {
            inner: Arc::new(Mutex::new(s)),
        }
    }

    fn put_remote_file(&self, folder_path: &[&str], name: &str, bytes: Vec<u8>, mtime_ms: i64) -> String {
        let mut s = self.inner.lock().unwrap();
        let mut parent = "root".to_string();
        for seg in folder_path {
            let existing = s
                .folders
                .get(&parent)
                .and_then(|list| list.iter().find(|(_, n)| n.eq_ignore_ascii_case(seg)).map(|(id, _)| id.clone()));
            parent = match existing {
                Some(id) => id,
                None => {
                    s.next_id += 1;
                    let id = format!("f_{}", s.next_id);
                    s.folders.entry(parent.clone()).or_default().push((id.clone(), (*seg).to_string()));
                    s.folders.entry(id.clone()).or_default();
                    s.files.entry(id.clone()).or_default();
                    id
                }
            };
        }
        s.next_id += 1;
        let id = format!("file_{}", s.next_id);
        let hash = crypto::sha512_hex(&bytes);
        let size = bytes.len() as u64;
        let entry = RemoteFile {
            id: id.clone(),
            name: name.to_string(),
            size,
            last_modified_ms: mtime_ms,
            hash: Some(hash),
            file_ref: RemoteFileRef::Opaque { id: id.clone() },
        };
        let list = s.files.entry(parent).or_default();
        list.retain(|(f, _)| f.name != name);
        list.push((entry, bytes));
        id
    }

    fn read_remote_file(&self, folder_path: &[&str], name: &str) -> Option<Vec<u8>> {
        let s = self.inner.lock().unwrap();
        let mut parent = "root".to_string();
        for seg in folder_path {
            parent = s
                .folders
                .get(&parent)?
                .iter()
                .find(|(_, n)| n.eq_ignore_ascii_case(seg))?
                .0
                .clone();
        }
        s.files
            .get(&parent)?
            .iter()
            .find(|(f, _)| f.name == name)
            .map(|(_, b)| b.clone())
    }
}

impl CloudStorage for MockCloud {
    fn list<'a>(&'a self, folder_id: &'a str) -> BoxFuture<'a, Result<RemoteListing, CoreError>> {
        let inner = self.inner.clone();
        let fid = folder_id.to_string();
        Box::pin(async move {
            let s = inner.lock().unwrap();
            let folders = s
                .folders
                .get(&fid)
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(|(id, name)| RemoteFolder { id, name })
                .collect();
            let files = s
                .files
                .get(&fid)
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(|(f, _)| f)
                .collect();
            Ok(RemoteListing { folders, files })
        })
    }

    fn create_folder<'a>(&'a self, parent_id: &'a str, name: &'a str) -> BoxFuture<'a, Result<String, CoreError>> {
        let inner = self.inner.clone();
        let pid = parent_id.to_string();
        let name = name.to_string();
        Box::pin(async move {
            let mut s = inner.lock().unwrap();
            s.next_id += 1;
            let id = format!("f_{}", s.next_id);
            s.folders.entry(pid).or_default().push((id.clone(), name));
            s.folders.entry(id.clone()).or_default();
            s.files.entry(id.clone()).or_default();
            Ok(id)
        })
    }

    fn ensure_folder_path<'a>(&'a self, parent_id: &'a str, segments: &'a [String]) -> BoxFuture<'a, Result<String, CoreError>> {
        let inner = self.inner.clone();
        let mut parent = parent_id.to_string();
        let segs = segments.to_vec();
        Box::pin(async move {
            let mut s = inner.lock().unwrap();
            for seg in segs {
                let existing = s
                    .folders
                    .get(&parent)
                    .and_then(|list| list.iter().find(|(_, n)| n.eq_ignore_ascii_case(&seg)).map(|(id, _)| id.clone()));
                parent = match existing {
                    Some(id) => id,
                    None => {
                        s.next_id += 1;
                        let id = format!("f_{}", s.next_id);
                        s.folders.entry(parent.clone()).or_default().push((id.clone(), seg));
                        s.folders.entry(id.clone()).or_default();
                        s.files.entry(id.clone()).or_default();
                        id
                    }
                };
            }
            Ok(parent)
        })
    }

    fn upload_file<'a>(&'a self, parent_id: &'a str, name: &'a str, local_path: &'a Path, last_modified_ms: i64) -> BoxFuture<'a, Result<UploadedFile, CoreError>> {
        let inner = self.inner.clone();
        let pid = parent_id.to_string();
        let name = name.to_string();
        let path = local_path.to_path_buf();
        Box::pin(async move {
            let bytes = fs::read(&path)?;
            let hash = crypto::sha512_hex(&bytes);
            let size = bytes.len() as u64;
            let mut s = inner.lock().unwrap();
            s.next_id += 1;
            let id = format!("file_{}", s.next_id);
            let entry = RemoteFile {
                id: id.clone(),
                name,
                size,
                last_modified_ms,
                hash: Some(hash),
                file_ref: RemoteFileRef::Opaque { id: id.clone() },
            };
            s.files.entry(pid).or_default().push((entry, bytes));
            Ok(UploadedFile {
                id,
                last_modified_ms,
            })
        })
    }

    fn download_file<'a>(&'a self, file: &'a RemoteFile, dest_path: &'a Path) -> BoxFuture<'a, Result<(), CoreError>> {
        let inner = self.inner.clone();
        let target_id = file.id.clone();
        let dest = dest_path.to_path_buf();
        Box::pin(async move {
            let bytes = {
                let s = inner.lock().unwrap();
                s.files
                    .values()
                    .flat_map(|list| list.iter())
                    .find(|(f, _)| f.id == target_id)
                    .map(|(_, b)| b.clone())
                    .ok_or_else(|| CoreError::Sync("remote file not found".into()))?
            };
            if let Some(p) = dest.parent() {
                fs::create_dir_all(p)?;
            }
            fs::write(&dest, bytes)?;
            Ok(())
        })
    }

    fn trash_file<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<(), CoreError>> {
        let inner = self.inner.clone();
        let target = id.to_string();
        Box::pin(async move {
            let mut s = inner.lock().unwrap();
            for list in s.files.values_mut() {
                list.retain(|(f, _)| f.id != target);
            }
            Ok(())
        })
    }

    fn trash_folder<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<(), CoreError>> {
        let inner = self.inner.clone();
        let target = id.to_string();
        Box::pin(async move {
            let mut s = inner.lock().unwrap();
            for list in s.folders.values_mut() {
                list.retain(|(fid, _)| fid != &target);
            }
            s.folders.remove(&target);
            s.files.remove(&target);
            Ok(())
        })
    }

    fn hash_file(&self, path: &Path) -> Result<String, CoreError> {
        crypto::sha512_hex_file(path)
    }
}

#[tokio::test]
async fn cloud_sync_engine_uploads_downloads_and_merges_annotations() {
    let tmp = std::env::temp_dir().join(format!("connectome_cloud_test_{}", uuid::Uuid::new_v4()));
    let archive_dir = tmp.join("archive");
    let cache_dir = tmp.join("cache");
    let store = ArchiveStore::new(&archive_dir);
    store.ensure_layout().unwrap();
    fs::create_dir_all(&cache_dir).unwrap();

    let t1 = Utc.with_ymd_and_hms(2026, 3, 1, 10, 0, 0).unwrap();
    let t2 = Utc.with_ymd_and_hms(2026, 3, 1, 12, 0, 0).unwrap();
    let ann = ChatAnnotation {
        schema_version: CURRENT_ANNOTATION_SCHEMA,
        chat_id: "gemini_a".into(),
        custom_title: None,
        tags: vec!["base".into()],
        pinned: false,
        remote_pinned: false,
        pinned_node_ids: vec![],
        notes_md: "Base note".into(),
        manual_links: vec![],
        updated_at: t1,
    };
    store.write_annotation(&ann).unwrap();
    // Write a hidden/temp file that must NOT be synced.
    fs::write(archive_dir.join("cache.sqlite"), b"secret").unwrap();

    let mock = MockCloud::new();
    let cancel = AtomicBool::new(false);

    // 1. Initial upload
    let r1 = CloudSyncEngine::new(
        "filen",
        store.clone(),
        cache_dir.clone(),
        Arc::new(mock.clone()),
        "root",
        true,
        true,
    )
    .run(&cancel, |_| {})
    .await
    .unwrap();
    assert_eq!(r1.summary.uploaded, 1);
    assert_eq!(r1.summary.errors.len(), 0);
    assert!(mock.read_remote_file(&[], "cache.sqlite").is_none());
    assert!(mock.read_remote_file(&["annotations"], "gemini_a.json").is_some());

    // 2. No changes -> idempotent
    let r2 = CloudSyncEngine::new(
        "filen",
        store.clone(),
        cache_dir.clone(),
        Arc::new(mock.clone()),
        "root",
        true,
        true,
    )
    .run(&cancel, |_| {})
    .await
    .unwrap();
    assert_eq!(r2.summary.uploaded, 0);
    assert_eq!(r2.summary.downloaded, 0);
    assert_eq!(r2.summary.merged, 0);

    // 3. Edit BOTH sides -> engine merges into ONE annotation with both tags and both notes!
    std::thread::sleep(std::time::Duration::from_millis(20));
    let mut local_ann = ann.clone();
    local_ann.tags.push("local".into());
    local_ann.notes_md = "Local addition".into();
    local_ann.pinned = true;
    local_ann.updated_at = t2;
    store.write_annotation(&local_ann).unwrap();

    let mut remote_ann = ann.clone();
    remote_ann.tags.push("remote".into());
    remote_ann.notes_md = "Remote addition".into();
    remote_ann.updated_at = t2;
    mock.put_remote_file(
        &["annotations"],
        "gemini_a.json",
        serde_json::to_vec_pretty(&remote_ann).unwrap(),
        t2.timestamp_millis() + 5000,
    );

    let r3 = CloudSyncEngine::new(
        "filen",
        store.clone(),
        cache_dir.clone(),
        Arc::new(mock.clone()),
        "root",
        true,
        true,
    )
    .run(&cancel, |_| {})
    .await
    .unwrap();
    assert_eq!(r3.summary.merged, 1);
    assert_eq!(r3.summary.conflicts, 0);
    assert!(r3.had_local_changes);

    let merged_local = store.read_annotation("gemini_a").unwrap().unwrap();
    assert!(merged_local.pinned);
    assert_eq!(merged_local.tags, vec!["base", "local", "remote"]);
    assert!(merged_local.notes_md.contains("Local addition"));
    assert!(merged_local.notes_md.contains("Remote addition"));

    let merged_remote: ChatAnnotation =
        serde_json::from_slice(&mock.read_remote_file(&["annotations"], "gemini_a.json").unwrap())
            .unwrap();
    assert_eq!(merged_remote.tags, merged_local.tags);

    let _ = fs::remove_dir_all(&tmp);
}
