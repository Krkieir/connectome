use chrono::{TimeZone, Utc};
use connectome_core::{
    AntigravityArtifactRef, AntigravitySummaryMeta, ArchiveStore, Provider, Role,
    parse_antigravity_legacy_summary, parse_antigravity_transcript, sync_antigravity_archive,
};
use std::collections::HashMap;
use std::fs;

const ANONYMIZED_TRANSCRIPT: &str = r#"{"type":"USER_INPUT","step_index":0,"source":"user","status":"done","created_at":"2026-12-01T10:00:00Z","content":"Help me refactor the parser module safely."}
{"type":"PLANNER_RESPONSE","step_index":1,"source":"model","status":"done","created_at":"2026-12-01T10:00:05Z","model":"gemini-3-pro","thinking":"First inspect the module layout.","input_tokens":120,"output_tokens":45,"cache_read_tokens":30,"tool_calls":[{"name":"read_file","args":{"Path":"src/parser.rs"}}]}
{"type":"GENERIC","step_index":2,"source":"tool","status":"done","created_at":"2026-12-01T10:00:06Z","content":"pub fn parse() {}","exit_code":0}
{"type":"PLANNER_RESPONSE","step_index":3,"source":"model","status":"done","created_at":"2026-12-01T10:00:10Z","model":"gemini-3-pro","thinking":"Everything is minimal and clean.","content":"I inspected `src/parser.rs`. We can split tokenization cleanly."}
{"type":"ERROR_MESSAGE","step_index":4,"source":"system","status":"error","created_at":"2026-12-01T10:00:12Z","error":"transient timeout"}
{"type":"FUTURE_UNKNOWN_STEP","step_index":5,"created_at":"2026-12-01T10:00:15Z","extra":"kept_in_unknown_blocks"}
"#;

#[test]
fn parses_antigravity_transcript_with_thinking_tools_artifacts_and_unknown_blocks() {
    let summary = AntigravitySummaryMeta {
        conversation_id: "00000000-0000-0000-0000-000000000001".to_string(),
        title: "Parser Refactor Session".to_string(),
        preview: "Help me refactor".to_string(),
        step_count: 6,
        last_modified_time: Utc.with_ymd_and_hms(2026, 12, 1, 10, 0, 15).single(),
        workspace_uris: vec!["file:///d:/example/repo".to_string()],
        project_id: Some("proj-1".to_string()),
        parent_conversation_id: None,
        agent_name: Some("coder".to_string()),
        fts_user_body: None,
        fts_agent_body: None,
    };
    let artifacts = vec![AntigravityArtifactRef {
        name: "implementation_plan.md".to_string(),
        relative_path: "brain/00000000-0000-0000-0000-000000000001/implementation_plan.md"
            .to_string(),
        size_bytes: 512,
    }];

    let doc = parse_antigravity_transcript(
        &summary.conversation_id,
        ANONYMIZED_TRANSCRIPT,
        Some(&summary),
        &artifacts,
    )
    .expect("parse transcript");

    assert_eq!(doc.provider, Provider::Antigravity);
    assert_eq!(doc.id, "antigravity_00000000-0000-0000-0000-000000000001");
    assert_eq!(doc.title, "Parser Refactor Session");
    assert_eq!(doc.model.as_deref(), Some("gemini-3-pro"));
    assert_eq!(doc.nodes.len(), 5);
    assert_eq!(doc.unknown_blocks.len(), 1);
    assert_eq!(doc.metadata["tool_calls_count"], 1);
    assert_eq!(doc.metadata["artifacts"][0]["name"], "implementation_plan.md");

    let n1 = doc.nodes.get("ag_1_1").expect("tool call planner node");
    assert_eq!(n1.role, Role::Assistant);
    assert_eq!(n1.thinking.as_deref(), Some("First inspect the module layout."));
    assert_eq!(n1.metadata["tool_calls"][0]["name"], "read_file");

    let n3 = doc.nodes.get("ag_3_3").expect("reply planner node");
    assert!(n3.content_md.contains("src/parser.rs"));

    // Hash must be deterministic across repeated parses.
    let doc2 = parse_antigravity_transcript(
        &summary.conversation_id,
        ANONYMIZED_TRANSCRIPT,
        Some(&summary),
        &artifacts,
    )
    .expect("parse transcript 2");
    assert_eq!(doc.content_hash, doc2.content_hash);
}

#[test]
fn parses_legacy_pb_summary_and_syncs_incrementally() {
    let base = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test_tmp")
        .join(format!(
            "ag_sync_{}",
            Utc::now().timestamp_nanos_opt().unwrap_or(9)
        ));
    let ag_root = base.join("antigravity");
    let archive_root = base.join("archive");
    let conv_id = "00000000-0000-0000-0000-000000000002";
    let logs = ag_root.join("brain").join(conv_id).join(".system_generated/logs");
    fs::create_dir_all(&logs).expect("mkdir logs");
    fs::write(logs.join("transcript_full.jsonl"), ANONYMIZED_TRANSCRIPT).expect("write transcript");
    fs::write(ag_root.join("brain").join(conv_id).join("task.md"), "# Tasks\n").expect("write task");

    let legacy_id = "00000000-0000-0000-0000-000000000003";
    let mut summaries = HashMap::new();
    summaries.insert(
        legacy_id.to_string(),
        AntigravitySummaryMeta {
            conversation_id: legacy_id.to_string(),
            title: "Legacy PB Conversation".to_string(),
            preview: "Old preview".to_string(),
            step_count: 10,
            last_modified_time: Utc.with_ymd_and_hms(2026, 10, 1, 8, 0, 0).single(),
            workspace_uris: vec![],
            project_id: None,
            parent_conversation_id: None,
            agent_name: None,
            fts_user_body: Some("Legacy user prompt".to_string()),
            fts_agent_body: Some("Legacy agent reply".to_string()),
        },
    );

    let legacy_doc = parse_antigravity_legacy_summary(&summaries[legacy_id], &[]).expect("legacy");
    assert_eq!(legacy_doc.provider, Provider::Antigravity);
    assert_eq!(legacy_doc.nodes.len(), 2);
    assert_eq!(legacy_doc.metadata["legacy_pb"], true);

    let store = ArchiveStore::new(&archive_root);
    store.ensure_layout().expect("layout");

    let r1 = sync_antigravity_archive(&ag_root, &store, &summaries, false).expect("sync 1");
    assert_eq!(r1.total_found, 2);
    assert_eq!(r1.imported, 2);
    assert_eq!(r1.skipped, 0);

    // Second run without changes must skip both incrementally.
    let r2 = sync_antigravity_archive(&ag_root, &store, &summaries, false).expect("sync 2");
    assert_eq!(r2.imported, 0);
    assert_eq!(r2.updated, 0);
    assert_eq!(r2.skipped, 2);

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn syncs_antigravity_user_media_and_jpg_artifacts_safely() {
    let base = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test_tmp")
        .join(format!(
            "ag_media_{}",
            Utc::now().timestamp_nanos_opt().unwrap_or(11)
        ));
    let ag_root = base.join("antigravity");
    let archive_root = base.join("archive");
    let conv_id = "00000000-0000-0000-0000-000000000009";
    let conv_dir = ag_root.join("brain").join(conv_id);
    let logs = conv_dir.join(".system_generated/logs");
    let uploads = conv_dir.join(".user_uploaded");
    fs::create_dir_all(&logs).expect("mkdir logs");
    fs::create_dir_all(&uploads).expect("mkdir uploads");

    // Valid user upload inside conversation brain dir (PNG magic bytes)
    let png_path = uploads.join("shot.png");
    let png_bytes = b"\x89PNG\r\n\x1a\nfake";
    fs::write(&png_path, png_bytes).expect("write png");

    // Outside file that MUST NOT be read (path traversal / sandbox escape protection)
    let secret_path = base.join("outside.png");
    fs::write(&secret_path, b"\x89PNG\r\n\x1a\nsecret").expect("write outside");

    // JPG brain artifact (JPEG magic bytes)
    fs::write(conv_dir.join("render.jpg"), b"\xFF\xD8\xFF\xE0fakejpg").expect("write jpg");

    let transcript = format!(
        "{{\"type\":\"USER_INPUT\",\"step_index\":0,\"created_at\":\"2026-12-01T10:00:00Z\",\"content\":\"Check images\",\"media\":[{{\"mime_type\":\"image/png\",\"uri\":\"{}\"}},{{\"mime_type\":\"image/png\",\"uri\":\"{}\"}}]}}\n{{\"type\":\"PLANNER_RESPONSE\",\"step_index\":1,\"created_at\":\"2026-12-01T10:00:05Z\",\"content\":\"Done.\"}}\n",
        png_path.to_string_lossy().replace('\\', "/"),
        secret_path.to_string_lossy().replace('\\', "/"),
    );
    fs::write(logs.join("transcript_full.jsonl"), transcript).expect("write transcript");

    let store = ArchiveStore::new(&archive_root);
    store.ensure_layout().expect("layout");
    let r = sync_antigravity_archive(&ag_root, &store, &HashMap::new(), false).expect("sync");
    assert_eq!(r.imported, 1);

    let doc = store
        .read_chat(&format!("antigravity_{conv_id}"))
        .expect("read chat")
        .expect("chat exists");
    let u = &doc.nodes["ag_0_0"];
    // Only the safe in-brain upload is attached; the outside file is rejected.
    assert_eq!(u.attachments.len(), 1);
    assert_eq!(u.attachments[0].filename, "shot.png");
    assert!(u.attachments[0].relative_path.starts_with("assets/media/"));
    assert!(store.resolve_safe(&u.attachments[0].relative_path).expect("safe").exists());

    let a = &doc.nodes["ag_1_1"];
    assert_eq!(a.attachments.len(), 1);
    assert_eq!(a.attachments[0].filename, "render.jpg");
    assert_eq!(a.attachments[0].mime_type, "image/jpeg");
    assert!(store.resolve_safe(&a.attachments[0].relative_path).expect("safe").exists());

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn unwraps_antigravity_user_system_and_generic_wrappers() {
    let transcript = concat!(
        r#"{"type":"USER_INPUT","step_index":0,"created_at":"2026-12-24T10:00:00Z","content":"<USER_REQUEST>\nRefactor parser cleanly\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nThe current local time is: 2026-12-24T13:00:00+03:00.\n</ADDITIONAL_METADATA>\n<USER_SETTINGS_CHANGE>\nModel changed to Gemini.\n</USER_SETTINGS_CHANGE>"}"#,
        "\n",
        r#"{"type":"GENERIC","step_index":1,"status":"DONE","exit_code":0,"created_at":"2026-12-24T10:00:02Z","content":"Created At: 2026-12-24T13:00:02+03:00\nCompleted At: 2026-12-24T13:00:03+03:00\nCommand exited with code 0.\nok"}"#,
        "\n",
        r#"{"type":"SYSTEM_MESSAGE","step_index":2,"created_at":"2026-12-24T10:00:04Z","content":"The following is a <SYSTEM_MESSAGE> not actually sent by the user.\n\n<SYSTEM_MESSAGE>\n[Message] timestamp=2026-12-24T10:00:04Z sender=conv/task-1 priority=HIGH content=Task finished cleanly.\n</SYSTEM_MESSAGE>"}"#,
        "\n"
    );

    let doc = parse_antigravity_transcript("00000000-0000-0000-0000-0000000000ab", transcript, None, &[])
        .expect("parse wrapped transcript");

    assert_eq!(doc.title, "Refactor parser cleanly");
    let u = &doc.nodes["ag_0_0"];
    assert_eq!(u.content_md, "Refactor parser cleanly");
    assert!(u.metadata["additional_metadata"].as_str().unwrap_or("").contains("local time"));
    assert!(u.metadata["settings_change"].as_str().unwrap_or("").contains("Model changed"));

    let g = &doc.nodes["ag_1_1"];
    assert!(g.content_md.starts_with("Command exited with code 0."));
    assert!(!g.content_md.contains("Created At:"));
    assert_eq!(g.metadata["started_at"], "2026-12-24T13:00:02+03:00");
    assert_eq!(g.metadata["completed_at"], "2026-12-24T13:00:03+03:00");

    let s = &doc.nodes["ag_2_2"];
    assert_eq!(s.content_md, "Task finished cleanly.");
    assert_eq!(s.metadata["system_sender"], "conv/task-1");
    assert_eq!(s.metadata["system_priority"], "HIGH");
}
