use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use connectome_core::{
    ArchiveStore, AttachmentRef, CURRENT_ANNOTATION_SCHEMA, CURRENT_CHAT_SCHEMA, ChatAnnotation,
    ChatDocument, GeminiIndexMap, MarkdownExportOptions, MessageNode, Provider, Role,
    collect_branch_nodes, export_chat_to_file, export_chat_to_markdown, parse_batchexecute_response,
    parse_gemini_chat_list, parse_gemini_fixture_json, parse_gemini_h_nv_q_hb,
};
use chrono::{TimeZone, Utc};
use serde_json::{Value, json};

#[test]
fn parses_real_gemini_fixture_completely() {
    let fixture_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../extractors/bulk-cdp/fixtures/gemini_caf1a1c29dc3ebad.fixture.json");
    if !fixture_path.exists() {
        eprintln!(
            "Skipping parses_real_gemini_fixture_completely: fixture not found at {}",
            fixture_path.display()
        );
        return;
    }

    let raw_fixture = fs::read_to_string(&fixture_path).expect("should read fixture file");
    let doc = parse_gemini_fixture_json(&raw_fixture, &GeminiIndexMap::default())
        .expect("real Gemini fixture should parse without error");

    assert_eq!(doc.id, "gemini_caf1a1c29dc3ebad");
    assert_eq!(doc.external_id, "caf1a1c29dc3ebad");
    assert_eq!(doc.provider, Provider::Gemini);
    assert_eq!(doc.model.as_deref(), Some("gemini-4-neon"));
    assert_eq!(doc.nodes.len(), 20);
    assert_eq!(doc.root_ids, vec!["r_03ff19c278322e03".to_string()]);
    assert_eq!(doc.active_leaf_id.as_deref(), Some("rc_45d9d22e658aa5ff"));
    assert!(
        doc.unknown_blocks.is_empty(),
        "unexpected unknown_blocks: {:?}",
        doc.unknown_blocks
    );

    // Verify deterministic content hash
    let recomputed = doc.compute_content_hash().expect("hash should compute");
    assert_eq!(doc.content_hash, recomputed);

    // Verify full active branch has 20 alternating User -> Assistant messages
    let branch = collect_branch_nodes(&doc, None);
    assert_eq!(branch.len(), 20);
    for (i, node) in branch.iter().enumerate() {
        let expected_role = if i % 2 == 0 {
            Role::User
        } else {
            Role::Assistant
        };
        assert_eq!(node.role, expected_role, "mismatch at branch index {i}");
        assert!(!node.content_md.trim().is_empty());
        if node.role == Role::Assistant {
            assert!(
                node.thinking.as_deref().is_some_and(|t| !t.trim().is_empty()),
                "assistant node {} should have thinking block",
                node.id
            );
        }
    }
}

#[test]
fn parses_branches_multiple_candidates_and_unknown_blocks() {
    let payload = json!([
        [
            [
                ["c_123", "r_turn2_branch_b"],
                ["c_123", "r_turn1", "rc_cand_b"],
                [["Branch B question"]],
                [
                    [["rc_leaf_b", ["Branch B answer"], null, null, null]],
                    null,
                    null,
                    "rc_leaf_b"
                ],
                [1700000200, 0]
            ],
            "unexpected_non_array_turn",
            [
                ["c_123", "r_turn1"],
                ["c_123", "r_root_missing", "rc_missing"],
                [["Initial question"]],
                [
                    [
                        ["rc_cand_a", ["Answer A"], null, null, null],
                        ["rc_cand_b", ["Answer B"], null, null, null]
                    ],
                    null,
                    null,
                    "rc_cand_a"
                ],
                [1700000100, 0]
            ]
        ]
    ]);

    let now = Utc.timestamp_opt(1700000000, 0).single().unwrap();
    let doc = parse_gemini_h_nv_q_hb("123", Some("Branch Test"), &payload, &GeminiIndexMap::default(), now)
        .expect("should parse branched payload");

    assert_eq!(doc.title, "Branch Test");
    assert_eq!(doc.unknown_blocks.len(), 1);
    assert_eq!(doc.unknown_blocks[0].context, "hNvQHb.turn[1]");

    let turn1_user = doc.nodes.get("r_turn1").expect("turn1 user");
    assert_eq!(
        turn1_user.children_ids,
        vec!["rc_cand_a".to_string(), "rc_cand_b".to_string()]
    );

    let cand_b = doc.nodes.get("rc_cand_b").expect("cand_b");
    assert_eq!(cand_b.children_ids, vec!["r_turn2_branch_b".to_string()]);

    let branch_b = collect_branch_nodes(&doc, Some("rc_leaf_b"));
    let contents: Vec<&str> = branch_b.iter().map(|n| n.content_md.as_str()).collect();
    assert_eq!(
        contents,
        vec!["Initial question", "Answer B", "Branch B question", "Branch B answer"]
    );
}

#[test]
fn supports_custom_index_mapping_and_maziqc_list() {
    let custom_map = GeminiIndexMap {
        turns_array_idx: 1,
        user_block_idx: 5,
        assistant_block_idx: 6,
        ..GeminiIndexMap::default()
    };

    let payload = json!([
        "ignored_header",
        [
            [
                ["c_abc", "r_1"],
                ["c_abc", "r_0", "rc_0"],
                null,
                null,
                [1700000000, 0],
                [["Custom user prompt"]],
                [
                    [["rc_1", ["Custom assistant reply"]]],
                    null,
                    null,
                    "rc_1"
                ]
            ]
        ]
    ]);

    let now = Utc.timestamp_opt(1700000000, 0).single().unwrap();
    let doc = parse_gemini_h_nv_q_hb("abc", None, &payload, &custom_map, now).unwrap();
    assert_eq!(doc.nodes.len(), 2);
    assert_eq!(doc.nodes["r_1"].content_md, "Custom user prompt");
    assert_eq!(doc.nodes["rc_1"].content_md, "Custom assistant reply");

    let raw_maziqc = r#")]}'

120
[["wrb.fr","MaZiqc","[[[\"c_abc\",\"My Saved Chat\",null,[1700000500,0]]]]",null,null,null,"generic"]]"#;
    let frames = parse_batchexecute_response(raw_maziqc);
    assert_eq!(frames.len(), 1);
    let (chats, unk) = parse_gemini_chat_list(&frames[0].payload);
    assert!(unk.is_empty());
    assert_eq!(chats.len(), 1);
    assert_eq!(chats[0].external_id, "abc");
    assert_eq!(chats[0].title, "My Saved Chat");
}

#[test]
fn exports_markdown_with_frontmatter_and_copies_media() {
    let now = Utc.timestamp_opt(1700000000, 0).single().unwrap();
    let mut nodes = BTreeMap::new();
    nodes.insert(
        "u_0".to_string(),
        MessageNode {
            id: "u_0".to_string(),
            parent_id: None,
            children_ids: vec!["a_0".to_string()],
            role: Role::User,
            timestamp: Some(now),
            thinking: None,
            content_md: "Draw a diagram".to_string(),
            attachments: vec![AttachmentRef {
                id: "att_0".to_string(),
                sha256: "deadbeef".to_string(),
                filename: "diagram.png".to_string(),
                mime_type: "image/png".to_string(),
                size_bytes: 9,
                relative_path: "assets/media/deadbeef.png".to_string(),
            }],
            widgets: Vec::new(),
            metadata: Value::Null,
        },
    );
    nodes.insert(
        "a_0".to_string(),
        MessageNode {
            id: "a_0".to_string(),
            parent_id: Some("u_0".to_string()),
            children_ids: Vec::new(),
            role: Role::Assistant,
            timestamp: Some(now),
            thinking: Some("Planning the diagram".to_string()),
            content_md: "Here is the diagram.".to_string(),
            attachments: Vec::new(),
            widgets: Vec::new(),
            metadata: Value::Null,
        },
    );

    let mut doc = ChatDocument {
        schema_version: CURRENT_CHAT_SCHEMA,
        id: "gemini_export_test".to_string(),
        external_id: "export_test".to_string(),
        provider: Provider::Gemini,
        title: "Export Test".to_string(),
        model: Some("gemini-4-neon".to_string()),
        created_at: now,
        updated_at: now,
        source_url: Some("https://gemini.google.com/app/export_test".to_string()),
        content_hash: String::new(),
        root_ids: vec!["u_0".to_string()],
        active_leaf_id: Some("a_0".to_string()),
        nodes,
        metadata: Value::Null,
        unknown_blocks: Vec::new(),
    };
    doc.refresh_content_hash().unwrap();

    let temp_root = std::env::temp_dir().join(format!(
        "ai_archive_core_test_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&temp_root);
    let store = ArchiveStore::new(&temp_root);
    store.ensure_layout().unwrap();

    // Create a dummy media file in <ARCHIVE_DIR>/assets/media/deadbeef.png
    let media_path = store.resolve_safe("assets/media/deadbeef.png").unwrap();
    fs::write(&media_path, b"png-bytes").unwrap();

    let annotation = ChatAnnotation {
        schema_version: CURRENT_ANNOTATION_SCHEMA,
        chat_id: doc.id.clone(),
        custom_title: Some("Custom Export Title".to_string()),
        tags: vec!["rust".to_string(), "gemini".to_string()],
        pinned: false,
        remote_pinned: false,
        pinned_node_ids: Vec::new(),
        notes_md: "User annotation note.".to_string(),
        manual_links: Vec::new(),
        updated_at: Utc::now(),
    };

    let md = export_chat_to_markdown(&doc, Some(&annotation), &MarkdownExportOptions::default())
        .expect("markdown export should succeed");
    assert!(md.contains("title: \"Custom Export Title\""));
    assert!(md.contains("  - \"rust\""));
    assert!(md.contains("<summary>Thinking</summary>"));
    assert!(md.contains("## Notes\n\nUser annotation note."));

    let export_dir = temp_root.join("obsidian_export");
    let export_md = export_dir.join("chat.md");
    let export_media = export_dir.join("media");
    let copied = export_chat_to_file(
        &doc,
        Some(&annotation),
        &export_md,
        Some(&store),
        Some(&export_media),
        &MarkdownExportOptions {
            include_thinking: false,
            ..MarkdownExportOptions::default()
        },
    )
    .expect("file export should succeed");

    assert_eq!(copied.len(), 1);
    assert!(export_media.join("deadbeef.png").exists());
    let written = fs::read_to_string(&export_md).unwrap();
    assert!(!written.contains("<summary>Thinking</summary>"));
    assert!(written.contains("[diagram.png](media/deadbeef.png)"));

    let _ = fs::remove_dir_all(&temp_root);
}

#[test]
fn parses_pinned_and_unpinned_chats_from_maziqc_list() {
    let payload = serde_json::json!([
        [
            ["c_caf1a1c29dc3ebad", "Pinned Chat", true, null, null, [1796890716, 654882000]],
            ["c_1111222233334444", "Regular Chat", null, null, false]
        ]
    ]);
    let (chats, unknown) = connectome_core::parse_gemini_chat_list(&payload);
    assert!(unknown.is_empty());
    assert_eq!(chats.len(), 2);
    assert_eq!(chats[0].external_id, "caf1a1c29dc3ebad");
    assert!(chats[0].is_pinned);
    assert_eq!(chats[1].external_id, "1111222233334444");
    assert!(!chats[1].is_pinned);
}

#[test]
fn parses_user_and_assistant_documents_across_slots() {
    let payload = json!([
        [
            [
                ["c_4017bd017b9ed672", "r_turn_doc"],
                ["c_4017bd017b9ed672", null, null],
                [
                    [
                        "Сделай pdf где эти шпоры будут в карточках по типу как в прикрепленном",
                        null,
                        null,
                        null,
                        [
                            [null, 1, null, "https://contribution.usercontent.google.com/download?c=u1&filename=example_cards.pdf"]
                        ]
                    ],
                    null,
                    null,
                    null,
                    null,
                    null,
                    null,
                    null,
                    null,
                    null,
                    [
                        ["notes.docx", "https://contribution.usercontent.google.com/download?c=u2", "application/vnd.openxmlformats-officedocument.wordprocessingml.document"]
                    ]
                ],
                [
                    [
                        [
                            "rc_turn_doc",
                            ["Готово! Вот ваш PDF."],
                            null,
                            null,
                            null,
                            null,
                            null,
                            null,
                            null,
                            null,
                            null,
                            null,
                            null,
                            null,
                            [
                                ["cheatsheet_cards.pdf", "https://contribution.usercontent.google.com/download?c=a1&filename=cheatsheet_cards.pdf", "application/pdf"]
                            ]
                        ]
                    ],
                    null,
                    null,
                    "rc_turn_doc"
                ],
                [1797017858, 0]
            ]
        ]
    ]);

    let now = Utc.timestamp_opt(1797017858, 0).single().unwrap();
    let doc = parse_gemini_h_nv_q_hb(
        "4017bd017b9ed672",
        Some("Разбор заданий ЕГЭ"),
        &payload,
        &GeminiIndexMap::default(),
        now,
    )
    .expect("should parse user and assistant documents");

    let user_node = doc.nodes.get("r_turn_doc").expect("user node");
    assert_eq!(user_node.attachments.len(), 2);
    assert_eq!(user_node.attachments[0].filename, "notes.docx");
    assert_eq!(
        user_node.attachments[0].mime_type,
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
    );
    assert_eq!(user_node.attachments[1].filename, "example_cards.pdf");
    assert_eq!(user_node.attachments[1].mime_type, "application/pdf");

    let assistant_node = doc.nodes.get("rc_turn_doc").expect("assistant node");
    assert_eq!(assistant_node.attachments.len(), 1);
    assert_eq!(assistant_node.attachments[0].filename, "cheatsheet_cards.pdf");
    assert_eq!(assistant_node.attachments[0].mime_type, "application/pdf");
    assert_eq!(
        assistant_node.attachments[0].relative_path,
        "https://contribution.usercontent.google.com/download?c=a1&filename=cheatsheet_cards.pdf"
    );
}

#[test]
fn parses_immersive_entry_chip_pdf_cards_with_and_without_url() {
    let payload = json!([
        [
            [
                ["c_4017bd017b9ed672", "r_turn_chip"],
                ["c_4017bd017b9ed672", null, null],
                [["И чтобы они ещё по высоте не различались"]],
                [
                    [
                        [
                            "rc_turn_chip",
                            ["Выравниваю высоту всех карточек.\n\nhttp://googleusercontent.com/immersive_entry_chip/chip_cards_1\n\nГотово!"],
                            null,
                            null,
                            null,
                            null,
                            null,
                            null,
                            null,
                            null,
                            null,
                            null,
                            null,
                            null,
                            [
                                [
                                    "http://googleusercontent.com/immersive_entry_chip/chip_cards_1",
                                    "Карточки-шпаргалки ЕГЭ Информатика (Формулы и Python)",
                                    "application/pdf"
                                ]
                            ]
                        ]
                    ],
                    null,
                    null,
                    "rc_turn_chip"
                ],
                [1797020469, 0]
            ]
        ]
    ]);

    let now = Utc.timestamp_opt(1797020469, 0).single().unwrap();
    let doc = parse_gemini_h_nv_q_hb(
        "4017bd017b9ed672",
        Some("Разбор заданий ЕГЭ"),
        &payload,
        &GeminiIndexMap::default(),
        now,
    )
    .expect("should parse immersive_entry_chip card");

    let assistant_node = doc.nodes.get("rc_turn_chip").expect("assistant node");
    assert!(
        assistant_node
            .content_md
            .contains("http://googleusercontent.com/immersive_entry_chip/chip_cards_1")
    );
    assert_eq!(assistant_node.attachments.len(), 1);
    assert_eq!(
        assistant_node.attachments[0].filename,
        "Карточки-шпаргалки ЕГЭ Информатика (Формулы и Python).pdf"
    );
    assert_eq!(assistant_node.attachments[0].mime_type, "application/pdf");
}

#[test]
fn parses_nested_user_pdf_and_cand30_html_canvas_widget() {
    let html_doc = "<!DOCTYPE html><html lang=\"ru\"><head><title>Карточки</title></head><body><div>Шпаргалка</div></body></html>";
    let mut cand = vec![Value::Null; 31];
    cand[0] = json!("rc_turn_real");
    cand[1] = json!(["Выравниваю высоту.\n\n\nhttp://googleusercontent.com/immersive_entry_chip/0\n\nГотово!"]);
    cand[12] = json!([
        {
            "57": [
                [
                    ["http://googleusercontent.com/immersive_entry_chip/0"],
                    null,
                    null,
                    "Карточки-шпаргалки ЕГЭ Информатика (Формулы и Python)"
                ]
            ]
        }
    ]);
    let mut cand30_entry = vec![Value::Null; 33];
    cand30_entry[0] = json!("c_4017bd017b9ed672_ege_inf_cards.html");
    cand30_entry[2] = json!("Карточки-шпаргалки ЕГЭ Информатика (Формулы и Python)");
    cand30_entry[9] = json!("ege_inf_cards.html");
    cand30_entry[32] = json!([null, 1, html_doc]);
    cand[30] = json!([cand30_entry]);

    let payload = json!([
        [
            [
                ["c_4017bd017b9ed672", "r_turn_real"],
                ["c_4017bd017b9ed672", null, null],
                [
                    [
                        "Сделай pdf",
                        null,
                        null,
                        null,
                        [
                            [
                                null,
                                null,
                                null,
                                null,
                                [
                                    [
                                        null,
                                        11,
                                        "Карточки-шпаргалки 5×7 см (11 произведений).pdf",
                                        null,
                                        null,
                                        "$token",
                                        null,
                                        [
                                            "https://drive.google.com/viewer/thumb?ds=abc",
                                            "https://contribution.usercontent.google.com/download?c=real_pdf"
                                        ],
                                        1,
                                        [1797017858, 500729000],
                                        null,
                                        "application/pdf"
                                    ]
                                ]
                            ]
                        ]
                    ]
                ],
                [
                    [cand],
                    null,
                    null,
                    "rc_turn_real"
                ],
                [1797018897, 0]
            ]
        ]
    ]);

    let now = Utc.timestamp_opt(1797018897, 0).single().unwrap();
    let doc = parse_gemini_h_nv_q_hb(
        "4017bd017b9ed672",
        Some("Разбор заданий ЕГЭ"),
        &payload,
        &GeminiIndexMap::default(),
        now,
    )
    .expect("should parse real nested user PDF and cand[30] widget");

    let user_node = doc.nodes.get("r_turn_real").expect("user node");
    assert_eq!(user_node.attachments.len(), 1);
    assert_eq!(
        user_node.attachments[0].filename,
        "Карточки-шпаргалки 5×7 см (11 произведений).pdf"
    );
    assert_eq!(user_node.attachments[0].mime_type, "application/pdf");
    assert_eq!(
        user_node.attachments[0].relative_path,
        "https://contribution.usercontent.google.com/download?c=real_pdf"
    );

    let assistant_node = doc.nodes.get("rc_turn_real").expect("assistant node");
    assert_eq!(assistant_node.widgets.len(), 1);
    assert_eq!(
        assistant_node.widgets[0].title.as_deref(),
        Some("Карточки-шпаргалки ЕГЭ Информатика (Формулы и Python)")
    );
    assert!(assistant_node.widgets[0].relative_path.starts_with("widgets/"));
    assert!(assistant_node.attachments.is_empty());
}

#[test]
fn strips_https_and_agent_tag_googleusercontent_markers() {
    let payload = json!([
        [
            [
                ["c_clean", "r_1"],
                ["c_clean", null, null],
                [["Show me"]],
                [
                    [
                        [
                            "rc_1",
                            ["Intro line.\n\nhttps://googleusercontent.com/image_agent_tag_1\nhttp://googleusercontent.com/lmdx_image/2\n\nClosing line."]
                        ]
                    ],
                    null,
                    null,
                    "rc_1"
                ],
                [1797020469, 0]
            ]
        ]
    ]);
    let now = Utc.timestamp_opt(1797020469, 0).single().unwrap();
    let doc = parse_gemini_h_nv_q_hb("clean", Some("Clean"), &payload, &GeminiIndexMap::default(), now)
        .expect("parse clean");
    let md = &doc.nodes["rc_1"].content_md;
    assert!(md.contains("Intro line."));
    assert!(md.contains("Closing line."));
    assert!(!md.contains("image_agent_tag_1"));
    assert!(!md.contains("lmdx_image/2"));
}

#[test]
fn parses_gemini_audio_overview_without_token_mime_corruption() {
    let payload: serde_json::Value = serde_json::from_str(
        r#"[
        [
            [
                ["c_aud", "r_aud"],
                ["c_aud", null, null],
                [["Создать аудиопересказ"]],
                [
                    [
                        [
                            "rc_aud",
                            ["Вот ваш аудиопересказ.\n\nhttp://googleusercontent.com/action_card_content/0"],
                            null, null, null, null, null, null,
                            [2], "ru", null, null,
                            [
                                {
                                    "8": [],
                                    "35": [
                                        [
                                            [
                                                "http://googleusercontent.com/action_card_content/0",
                                                null, null, null, null, null,
                                                [null, null, null, "audio_gen"]
                                            ],
                                            {
                                                "124": [
                                                    null,
                                                    [
                                                        null, 4, "пересказ.mp3", null, null,
                                                        "$AdJ2Soy8Gn5Z/D6q7sq8Pw9ASUlKKODZrMXW/gqocY3eb7p9WJUSKIXEip7TanCSn95ZaQnFb3akyd17",
                                                        null,
                                                        [
                                                            "https://lh3.googleusercontent.com/gg/AUDIO_TOKEN=m140",
                                                            "https://contribution.usercontent.google.com/download?c=CgxiYXJkX3N0b3JhZ2U&filename=summary.mp3"
                                                        ],
                                                        2,
                                                        [1798128095, 545575602],
                                                        null,
                                                        "audio/mpeg",
                                                        null, null, null, null,
                                                        [[385, 968000000]]
                                                    ],
                                                    "Аудиопересказ от Gemini",
                                                    null,
                                                    "Локальная память и ночные вычисления ИИ"
                                                ]
                                            }
                                        ]
                                    ]
                                }
                            ]
                        ]
                    ],
                    null,
                    [[1798128095, 0]],
                    "rc_aud"
                ],
                [1798128095, 0]
            ]
        ]
    ]"#,
    )
    .expect("valid json");
    let now = Utc.timestamp_opt(1798128095, 0).single().unwrap();
    let doc = parse_gemini_h_nv_q_hb("aud", Some("Audio"), &payload, &GeminiIndexMap::default(), now)
        .expect("parse audio overview");
    let node = &doc.nodes["rc_aud"];
    assert!(!node.content_md.contains("action_card_content"));
    assert_eq!(node.attachments.len(), 1);
    assert_eq!(node.attachments[0].mime_type, "audio/mpeg");
    assert_eq!(node.attachments[0].filename, "пересказ.mp3");
    assert!(node.attachments[0].relative_path.contains("contribution.usercontent.google.com/download"));

    let overviews = node.metadata["audio_overviews"].as_array().expect("audio_overviews array");
    assert_eq!(overviews.len(), 1);
    assert_eq!(overviews[0]["title"], "Локальная память и ночные вычисления ИИ");
    assert_eq!(overviews[0]["subtitle"], "Аудиопересказ от Gemini");
    assert!((overviews[0]["duration_secs"].as_f64().unwrap() - 385.968).abs() < 0.01);
}

#[test]
fn parses_deep_research_plan_and_report_cards() {
    let report_md = format!(
        "# Отчёт о тесте\n\n{}\n\nВыводы [cite: 1].",
        "Детальный анализ технологий и архитектурных компромиссов. ".repeat(8)
    );
    let mut payload: serde_json::Value = serde_json::from_str(
        r#"[
        [
            [
                ["c_dr", "r_dr2"],
                ["c_dr", "r_dr1", "rc_dr1"],
                [["Начать исследование"]],
                [
                    [
                        [
                            "rc_dr2",
                            ["I've completed your research. Feel free to ask me follow-up questions or request changes.\n\nhttp://googleusercontent.com/immersive_entry_chip/0"],
                            null, null, null, null, null, null,
                            [2], null, null, null,
                            [
                                {
                                    "56": [
                                        [
                                            ["http://googleusercontent.com/immersive_entry_chip/0"],
                                            "im_test_dr",
                                            "agency-placeholder-task-id",
                                            "Тестовое исследование",
                                            null,
                                            [1798127579, 816027000],
                                            null,
                                            3
                                        ]
                                    ]
                                },
                                {
                                    "68": [
                                        [
                                            "diag_1.html",
                                            "<!DOCTYPE html><html><head><title>Матрица сравнения</title></head><body><p>chart</p></body></html>"
                                        ]
                                    ]
                                }
                            ],
                            null, null, null, null, null, null, null, null, null, null, null, null, null, null, null, null, null,
                            [
                                [
                                    "im_test_dr",
                                    null,
                                    "Тестовое исследование",
                                    "agency-placeholder-task-id",
                                    "__REPORT_MD__",
                                    [
                                        {
                                            "44": [
                                                [
                                                    [" [cite: 1]"],
                                                    [
                                                        [
                                                            null, null, null,
                                                            [
                                                                [
                                                                    "https://t0.gstatic.com/faviconV2?url=https%3A%2F%2Fexample.com",
                                                                    "https://example.com/article",
                                                                    "Example Article"
                                                                ],
                                                                1
                                                            ]
                                                        ]
                                                    ]
                                                ]
                                            ]
                                        }
                                    ]
                                ]
                            ]
                        ]
                    ],
                    null,
                    [[1798127580, 0]],
                    "rc_dr2"
                ],
                [1798127580, 0]
            ],
            [
                ["c_dr", "r_dr1"],
                ["c_dr", null, null],
                [["Проведи исследование"]],
                [
                    [
                        [
                            "rc_dr1",
                            ["Вот план исследования для этой темы.\nhttp://googleusercontent.com/deep_research_confirmation_content/0\n"],
                            null, null, null, null, null, null,
                            [2], "ru", null, null,
                            [
                                {
                                    "56": [
                                        "Тестовое исследование",
                                        [
                                            [1, "Исследовать сайты", "Подробное описание этапа 1."],
                                            [2, "Анализировать результаты"],
                                            [3, "Создать отчет"]
                                        ],
                                        "Результат будет готов через несколько минут",
                                        ["Начать исследование"],
                                        ["http://googleusercontent.com/deep_research_confirmation_content/0", 0],
                                        ["Изменить план", [null, null, null, "Вы можете изменить план исследования"]]
                                    ],
                                    "70": 2
                                }
                            ]
                        ]
                    ],
                    null,
                    [[1798127500, 0]],
                    "rc_dr1"
                ],
                [1798127500, 0]
            ]
        ]
    ]"#,
    )
    .expect("valid json");
    payload[0][0][3][0][0][30][0][4] = json!(report_md);
    let now = Utc.timestamp_opt(1798127580, 0).single().unwrap();
    let doc = parse_gemini_h_nv_q_hb("dr", Some("DR"), &payload, &GeminiIndexMap::default(), now)
        .expect("parse deep research");

    let plan_node = &doc.nodes["rc_dr1"];
    assert!(!plan_node.content_md.contains("deep_research_confirmation_content"));
    let plan = &plan_node.metadata["deep_research_plan"];
    assert_eq!(plan["title"], "Тестовое исследование");
    assert_eq!(plan["status"], "finished");
    assert_eq!(plan["steps"].as_array().unwrap().len(), 3);
    assert_eq!(plan["steps"][0]["icon"], "research");
    assert_eq!(plan["steps"][1]["icon"], "analyze");
    assert_eq!(plan["steps"][2]["icon"], "report");
    assert_eq!(plan["confirm_label"], "Начать исследование");
    assert_eq!(plan["edit_label"], "Изменить план");

    let rep_node = &doc.nodes["rc_dr2"];
    let rep = &rep_node.metadata["deep_research_report"];
    assert_eq!(rep["id"], "im_test_dr");
    assert_eq!(rep["title"], "Тестовое исследование");
    assert!(rep["content_md"].as_str().unwrap().contains("# Отчёт о тесте"));
    assert_eq!(rep["sources"].as_array().unwrap().len(), 1);
    assert_eq!(rep["sources"][0]["url"], "https://example.com/article");
    assert_eq!(rep["widget_ids"].as_array().unwrap().len(), 1);
    assert_eq!(rep_node.widgets[0].title.as_deref(), Some("Матрица сравнения"));
    assert!(rep_node.attachments.is_empty());
}

#[test]
fn parses_deep_research_report_with_dense_slot12_array() {
    let report_md = format!(
        "# Отчёт (dense)\n\n{}\n\nСсылка [cite: 15].",
        "Проверка плотного массива cand[12][56] из реального ответа Gemini. ".repeat(8)
    );
    let mut slot12 = vec![serde_json::Value::Null; 69];
    slot12[56] = json!([
        [
            ["http://googleusercontent.com/immersive_entry_chip/0"],
            "im_dense_1",
            "agency-placeholder-task-id",
            "Альтернативы Connectome",
            null,
            [1798127579, 816027000],
            null,
            3
        ]
    ]);
    slot12[68] = json!([
        [
            "matrix.html",
            "<!DOCTYPE html><html><head><title>Матрица</title></head><body><div>ok</div></body></html>"
        ]
    ]);
    let mut payload: serde_json::Value = serde_json::from_str(
        r#"[
        [
            [
                ["c_d", "r_d"],
                ["c_d", null, null],
                [["Начать исследование"]],
                [
                    [
                        [
                            "rc_d",
                            ["I've completed your research. Feel free to ask me follow-up questions or request changes.\n\nhttp://googleusercontent.com/immersive_entry_chip/0"],
                            null, null, null, null, null, null,
                            [2], null, null, null,
                            null,
                            null, null, null, null, null, null, null, null, null, null, null, null, null, null, null, null, null,
                            [
                                [
                                    "im_dense_1",
                                    null,
                                    "Альтернативы Connectome",
                                    "agency-placeholder-task-id",
                                    "__REPORT_MD__",
                                    [
                                        {
                                            "44": [
                                                [
                                                    [" [cite: 15]"],
                                                    [
                                                        [
                                                            null, null, null,
                                                            [
                                                                [
                                                                    "https://t0.gstatic.com/faviconV2?url=https%3A%2F%2Fascentcore.com",
                                                                    "https://ascentcore.com/2026/04/07/the-memory-that-stays-part-1/",
                                                                    "The Memory That Stays"
                                                                ],
                                                                15
                                                            ]
                                                        ]
                                                    ]
                                                ]
                                            ]
                                        }
                                    ]
                                ]
                            ]
                        ]
                    ],
                    null,
                    [[1798127580, 0]],
                    "rc_d"
                ],
                [1798127580, 0]
            ]
        ]
    ]"#,
    )
    .expect("valid json");
    payload[0][0][3][0][0][12] = serde_json::Value::Array(slot12);
    payload[0][0][3][0][0][30][0][4] = json!(report_md);
    let now = Utc.timestamp_opt(1798127580, 0).single().unwrap();
    let doc = parse_gemini_h_nv_q_hb("d", Some("Dense"), &payload, &GeminiIndexMap::default(), now)
        .expect("parse dense DR");
    let rep = &doc.nodes["rc_d"].metadata["deep_research_report"];
    assert_eq!(rep["id"], "im_dense_1");
    assert_eq!(rep["title"], "Альтернативы Connectome");
    assert_eq!(rep["timestamp"], "2026-12-24T15:52:59.816027+00:00");
    assert_eq!(rep["sources"].as_array().unwrap().len(), 1);
    assert_eq!(rep["sources"][0]["index"], 15);
    assert_eq!(rep["widget_ids"].as_array().unwrap().len(), 1);
    assert!(doc.nodes["rc_d"].attachments.is_empty());
}

#[test]
fn parses_demo_canvas_fenced_html_generated_image_youtube_maps_and_drive_files() {
    let mut payload: serde_json::Value = serde_json::from_str(
        r#"[
        [
            [
                ["c_demo", "r_drive"],
                ["c_demo", "r_ym", "rc_ym"],
                [["дальше"]],
                [
                    [
                        [
                            "rc_drive",
                            ["[Демо] Трекер\n[file-tag: drive-uploaded-file-sheet123]\n[Демо] Записка\n[file-tag: drive-uploaded-file-doc456]"],
                            null, null, null, null, null, null,
                            [2], "ru", null, null,
                            [
                                {
                                    "8": [],
                                    "59": [
                                        [
                                            [
                                                "[file-tag: drive-uploaded-file-sheet123]",
                                                null,
                                                [null, 6, "[Демо] Трекер испытаний", "https://docs.google.com/spreadsheets/d/sheet123/edit", null, null, null, null, 4, null, null, "application/vnd.google-apps.spreadsheet"]
                                            ],
                                            [
                                                "[file-tag: drive-uploaded-file-doc456]",
                                                null,
                                                [null, 8, "[Демо] Инженерная записка", "https://docs.google.com/document/d/doc456/edit", null, null, null, null, 4, null, null, "application/vnd.google-apps.document"]
                                            ]
                                        ]
                                    ]
                                }
                            ]
                        ]
                    ],
                    null, [[1798245943, 0]], "rc_drive"
                ],
                [1798245943, 0]
            ],
            [
                ["c_demo", "r_ym"],
                ["c_demo", "r_canvas", "rc_canvas"],
                [["youtube и карты"]],
                [
                    [
                        [
                            "rc_ym",
                            ["Видео и карта\nhttp://googleusercontent.com/map_content/0"],
                            null, null, null, null, null, null,
                            [2], "ru", null, null,
                            [
                                null, null, null,
                                [
                                    [
                                        null,
                                        [
                                            [[["пр-т Мира"]]],
                                            "https://www.google.com/maps/dir/Red+Square/Cosmonautics+Museum"
                                        ],
                                        ["http://googleusercontent.com/map_content/3", null, "Маршрут до Музея космонавтики"]
                                    ],
                                    [
                                        [
                                            [
                                                [null, null, null, [
                                                    "places/ChIJ123", "ChIJ123", null, null, null, null,
                                                    "+7 499 750-23-00", null, "пр-т Мира, 111, Москва", null, null,
                                                    [55.8229932, 37.6398367], null, 4.8,
                                                    "https://www.google.com/maps/place/123", "http://www.kosmo-museum.ru/",
                                                    null, null, null, null,
                                                    [false, null, ["Tue-Sun: 10AM - 7PM"]],
                                                    null, null, null, null, null, null, 17161, null, null,
                                                    ["Музей космонавтики"], ["Музей истории космонавтики"]
                                                ]]
                                            ]
                                        ]
                                    ]
                                ],
                                [
                                    [
                                        ["http://googleusercontent.com/youtube_content/1", null, "Raptor 3"],
                                        null, null, null,
                                        [
                                            [
                                                [
                                                    "Куда делись трубки у Raptor 3?",
                                                    "TtkxKh2k288",
                                                    "http://www.youtube.com/watch?v=TtkxKh2k288",
                                                    "TechGum",
                                                    "//yt3.googleusercontent.com/avatar=s88",
                                                    ["У <b>Raptor</b> 3 трубки внутри."],
                                                    "chan1", 50221, 601, "PT2M29S", "2026-12-22", null,
                                                    "https://i.ytimg.com/vi/TtkxKh2k288/maxresdefault.jpg"
                                                ]
                                            ]
                                        ]
                                    ]
                                ]
                            ]
                        ]
                    ],
                    null, [[1798245200, 0]], "rc_ym"
                ],
                [1798245200, 0]
            ],
            [
                ["c_demo", "r_canvas"],
                ["c_demo", null, null],
                [["сделай симулятор"]],
                [
                    [
                        [
                            "rc_canvas",
                            ["Вот симулятор\n\nhttp://googleusercontent.com/immersive_entry_chip/0\n\n<Image alt=\"Ракета\" src=\"image_generation_content/999\"/>"],
                            null, null, null, null, null, null,
                            [2], "ru", null, null,
                            [
                                null, null,
                                {
                                    "57": [
                                        [
                                            ["http://googleusercontent.com/immersive_entry_chip/0"],
                                            "c_demo_rocket.html", null, "Симулятор ракеты", null, [1798244598, 0], null, 2
                                        ]
                                    ],
                                    "dup": [
                                        [null, 1, "watermarked_img_999.jpg", "https://lh3.googleusercontent.com/gg/GEN_IMG_999_ALT_SIG", null, null, null, null, null, null, null, "image/jpeg"]
                                    ]
                                },
                                null, null, null, null,
                                [
                                    [
                                        [
                                            [[null, 1, "watermarked_img_999.jpg", "https://lh3.googleusercontent.com/gg/GEN_IMG_999", null, null, null, null, null, null, null, "image/jpeg"]],
                                            ["http://googleusercontent.com/image_generation_content/999"]
                                        ]
                                    ]
                                ]
                            ],
                            null, null, null, null, null, null, null, null, null, null, null, null, null, null, null, null, null,
                            [
                                [
                                    "c_demo_rocket.html", null, "Симулятор ракеты", null,
                                    "```html\n<!DOCTYPE html><html><head><title>Rocket</title></head><body><canvas id='c'></canvas><script>console.log(1)</script></body></html>\n```",
                                    [["https://encrypted-tbn0.gstatic.com/images?q=tbn:leaked_from_cand30"]]
                                ]
                            ]
                        ]
                    ],
                    null, [[1798244600, 0]], "rc_canvas"
                ],
                [1798244600, 0]
            ]
        ]
    ]"#,
    )
    .expect("valid json");
    let _ = &mut payload;
    let now = Utc.timestamp_opt(1798246000, 0).single().unwrap();
    let doc = parse_gemini_h_nv_q_hb("demo", Some("Demo"), &payload, &GeminiIndexMap::default(), now)
        .expect("parse demo features");

    let c_node = &doc.nodes["rc_canvas"];
    assert_eq!(c_node.widgets.len(), 1);
    assert_eq!(c_node.widgets[0].title.as_deref(), Some("Симулятор ракеты"));
    assert!(
        c_node.metadata.get("deep_research_report").is_none(),
        "fenced HTML Canvas app must not be misclassified as deep_research_report"
    );
    let cards = c_node.metadata["immersive_cards"].as_array().expect("immersive_cards");
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0]["kind"], "code");
    assert_eq!(cards[0]["widget_id"], "c_demo_rocket.html");
    assert!(c_node.attachments.iter().any(|a| a.id == "image_generation_content/999"));
    assert_eq!(
        c_node
            .attachments
            .iter()
            .filter(|a| a.filename == "watermarked_img_999.jpg")
            .count(),
        1,
        "duplicate watermarked_img_* must be deduplicated across cand[12][2] and cand[12][7]"
    );
    assert!(
        !c_node
            .attachments
            .iter()
            .any(|a| a.relative_path.contains("leaked_from_cand30")),
        "cached history thumbnails inside cand[30] must not leak as attachments"
    );

    let ym_node = &doc.nodes["rc_ym"];
    assert_eq!(ym_node.metadata["youtube_videos"].as_array().unwrap().len(), 1);
    assert_eq!(ym_node.metadata["youtube_videos"][0]["video_id"], "TtkxKh2k288");
    assert_eq!(ym_node.metadata["youtube_videos"][0]["snippet"], "У Raptor 3 трубки внутри.");
    assert_eq!(ym_node.metadata["maps_places"].as_array().unwrap().len(), 1);
    assert_eq!(ym_node.metadata["maps_places"][0]["name"], "Музей космонавтики");
    assert_eq!(ym_node.metadata["maps_places"][0]["rating"], 4.8);
    assert_eq!(ym_node.metadata["maps_route"]["title"], "Маршрут до Музея космонавтики");

    let d_node = &doc.nodes["rc_drive"];
    assert!(!d_node.content_md.contains("[file-tag:"));
    let files = d_node.metadata["drive_files"].as_array().expect("drive_files");
    assert_eq!(files.len(), 2);
    assert_eq!(files[0]["kind"], "spreadsheet");
    assert_eq!(files[1]["kind"], "document");
}

#[test]
fn parses_generated_music_and_video_media() {
    let payload: serde_json::Value = serde_json::from_str(
        r#"[
        [
            [
                ["c_media", "r_mv"],
                ["c_media", ""],
                [["Сгенерируй музыку и видео"]],
                [
                    [
                        [
                            "rc_mv",
                            ["Вот ваш трек и ролик:\nhttp://googleusercontent.com/generated_music_content/1\nhttp://googleusercontent.com/generated_video_content/2"],
                            null, null, null, null, null, null,
                            [2], "ru", null, null,
                            [
                                null,
                                null,
                                [
                                    [null, 1, "ambient_orbit_track.mp3", "https://lh3.googleusercontent.com/gg/FAKE_MUSIC_STREAM=m140", null, null, null, null, 2, null, null, "audio/mpeg"],
                                    [null, 1, "rocket_launch_clip.mp4", "https://lh3.googleusercontent.com/gg/FAKE_VIDEO_STREAM=m22", null, null, null, null, 2, null, null, "video/mp4"]
                                ]
                            ]
                        ]
                    ],
                    null, [[1798250000, 0]], "rc_mv"
                ],
                [1798250000, 0]
            ]
        ]
    ]"#,
    )
    .expect("valid json");
    let now = Utc.timestamp_opt(1798250100, 0).single().unwrap();
    let doc = parse_gemini_h_nv_q_hb("media", Some("Media"), &payload, &GeminiIndexMap::default(), now)
        .expect("parse music and video");
    let node = &doc.nodes["rc_mv"];
    assert!(!node.content_md.contains("generated_music_content/"));
    assert!(!node.content_md.contains("generated_video_content/"));
    let music = node.metadata["generated_music"].as_array().expect("generated_music");
    let videos = node.metadata["generated_videos"].as_array().expect("generated_videos");
    assert_eq!(music.len(), 1);
    assert_eq!(music[0]["filename"], "ambient_orbit_track.mp3");
    assert_eq!(videos.len(), 1);
    assert_eq!(videos[0]["filename"], "rocket_launch_clip.mp4");
}

#[test]
fn fixes_dr_visual_element_titles_null_source_titles_unused_sources_and_rejects_quiz() {
    let html_doc = "<!DOCTYPE html><html lang=\"ru\"><head><meta charset=\"UTF-8\"><title>Юнит-экономика 3D-печати</title></head><body><div>".to_string()
        + &"x".repeat(250)
        + "</div></body></html>";
    let report_md = "Введение в рынок 3D-печати [cite: 1, 2].\n\nhttp://googleusercontent.com/visual_element_0\n\n".to_string()
        + &"Подробный аналитический абзац о юнит-экономике и маркетплейсах. ".repeat(6);
    let mut slot12 = vec![serde_json::Value::Null; 69];
    slot12[56] = json!([
        [
            ["http://googleusercontent.com/immersive_entry_chip/0"],
            "im_dr_ve",
            "task-1",
            "Идеи 3D-печати\n",
            null,
            [1798234396, 0],
            null,
            3
        ]
    ]);
    slot12[57] = json!([
        null,
        [null, null, null, null, [
            null, null, [
                ["https://t0.gstatic.com/faviconV2?url=https://example.org/&client=BARD", "https://example.org/used", "Used Page"],
                ["https://t0.gstatic.com/faviconV2?url=https://unused.example/&client=BARD", "https://unused.example/guide", "Unused Guide"]
            ]
        ]]
    ]);
    slot12[68] = json!([
        [
            ["http://googleusercontent.com/visual_element_0", null, "Краткий заголовок", "Описание с <b>жирным</b> текстом", "CODE"],
            html_doc,
            html_doc
        ]
    ]);

    let quiz_md = "```quiz\n{\n  \"questions\": [{\"questionNumber\": 1, \"question\": \"Какой процесс деления клетки?\", \"answerOptions\": [\"Митоз\", \"Мейоз\"]}]\n}\n```".to_string()
        + &" ".repeat(180);
    let mut quiz_slot12 = vec![serde_json::Value::Null; 57];
    quiz_slot12[56] = json!([
        [["http://googleusercontent.com/immersive_entry_chip/0"], "im_quiz_1", "task-q", "Тест по биологии", null, [1798234396, 0], null, 2]
    ]);

    let mut payload: serde_json::Value = serde_json::from_str(
        r#"[
        [
            [
                ["c_dr_ve", "r_1"],
                ["c_dr_ve", ""],
                [["Исследуй"]],
                [
                    [
                        [
                            "rc_dr_ve",
                            ["Вот отчёт.\nhttp://googleusercontent.com/immersive_entry_chip/0\n"],
                            null, null, null, null, null, null,
                            [2], "ru", null, null,
                            [],
                            null, null, null, null, null, null, null, null, null, null, null, null, null, null, null, null, null,
                            [
                                [
                                    "im_dr_ve", null, "Идеи 3D-печати", "task-1", "",
                                    [{
                                        "44": [
                                            [[" [cite: 1, 2]"], [
                                                [null, null, null, [["https://t0.gstatic.com/faviconV2?x=1", "https://example.org/used", "Used Page", null, null, "https://example.org/used"], 1]],
                                                [null, null, null, [["https://t0.gstatic.com/faviconV2?x=2", "https://notitle.example/post", null, null, null, "https://notitle.example/post"], 2]]
                                            ]]
                                        ],
                                        "69": []
                                    }],
                                    null, null, null, "im_dr_ve", 3
                                ]
                            ]
                        ]
                    ],
                    null, [[1798234396, 0]], "rc_dr_ve"
                ],
                [1798234396, 0]
            ],
            [
                ["c_dr_ve", "r_2"],
                ["c_dr_ve", "rc_dr_ve"],
                [["Тест"]],
                [
                    [
                        [
                            "rc_quiz",
                            ["http://googleusercontent.com/immersive_entry_chip/0"],
                            null, null, null, null, null, null,
                            [2], "ru", null, null,
                            [],
                            null, null, null, null, null, null, null, null, null, null, null, null, null, null, null, null, null,
                            [["im_quiz_1", null, "Тест по биологии", "task-q", "", null, null, null, null, "im_quiz_1", 2]]
                        ]
                    ],
                    null, [[1798234500, 0]], "rc_quiz"
                ],
                [1798234500, 0]
            ]
        ]
    ]"#,
    )
    .expect("valid json");
    payload[0][0][3][0][0][30][0][4] = json!(report_md);
    payload[0][0][3][0][0][30][0][5][0]["69"] = json!([
        [
            ["http://googleusercontent.com/visual_element_0", null, "Краткий заголовок", "Описание с <b>жирным</b> текстом", "CODE"],
            html_doc,
            html_doc
        ]
    ]);
    payload[0][1][3][0][0][30][0][4] = json!(quiz_md);
    payload[0][0][3][0][0][12] = serde_json::Value::Array(slot12);
    payload[0][1][3][0][0][12] = serde_json::Value::Array(quiz_slot12);

    let now = Utc.timestamp_opt(1798234600, 0).single().unwrap();
    let doc = parse_gemini_h_nv_q_hb("dr_ve", Some("DR VE"), &payload, &GeminiIndexMap::default(), now)
        .expect("parse dr_ve");

    let node = &doc.nodes["rc_dr_ve"];
    assert_eq!(node.widgets.len(), 1);
    assert_eq!(node.widgets[0].id, "visual_element_0");
    assert_eq!(node.widgets[0].title.as_deref(), Some("Юнит-экономика 3D-печати"));

    let rep = &node.metadata["deep_research_report"];
    assert_eq!(rep["title"], "Идеи 3D-печати");
    let srcs = rep["sources"].as_array().expect("sources");
    assert_eq!(srcs.len(), 2);
    assert_eq!(srcs[1]["index"], 2);
    assert_eq!(srcs[1]["title"], "notitle.example");

    let unused = rep["unused_sources"].as_array().expect("unused_sources");
    assert_eq!(unused.len(), 1);
    assert_eq!(unused[0]["url"], "https://unused.example/guide");

    let ves = rep["visual_elements"].as_array().expect("visual_elements");
    assert_eq!(ves.len(), 1);
    assert_eq!(ves[0]["marker"], "visual_element_0");
    assert_eq!(ves[0]["widget_id"], "visual_element_0");
    assert_eq!(ves[0]["title"], "Краткий заголовок");
    assert_eq!(ves[0]["description"], "Описание с жирным текстом");

    assert!(
        doc.nodes["rc_quiz"].metadata.get("deep_research_report").is_none(),
        "fenced quiz must not be misclassified as deep_research_report"
    );
}
