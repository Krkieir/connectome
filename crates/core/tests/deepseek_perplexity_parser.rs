use connectome_core::{
    Provider, Role, parse_deepseek_export, parse_perplexity_export,
};
use serde_json::json;

#[test]
fn parses_deepseek_official_mapping_and_live_history_formats() {
    let mapping_export = json!([{
        "id": "00000000-0000-0000-0000-00000000ds01",
        "title": "DeepSeek Mapping Test",
        "inserted_at": "2026-11-01T10:00:00Z",
        "updated_at": "2026-11-01T10:05:00Z",
        "mapping": {
            "root": { "id": "root", "message": null, "parent": null, "children": ["m1"] },
            "m1": {
                "id": "m1",
                "parent": "root",
                "children": ["m2"],
                "message": {
                    "role": "USER",
                    "inserted_at": "2026-11-01T10:00:00Z",
                    "fragments": [{ "type": "REQUEST", "content": "Explain ownership in Rust" }]
                }
            },
            "m2": {
                "id": "m2",
                "parent": "m1",
                "children": [],
                "message": {
                    "role": "ASSISTANT",
                    "model": "deepseek-reasoner",
                    "inserted_at": "2026-11-01T10:00:05Z",
                    "fragments": [
                        { "type": "THINK", "content": "Start with move semantics." },
                        { "type": "RESPONSE", "content": "Every value has a single owner." }
                    ]
                }
            }
        }
    }]);

    let docs = parse_deepseek_export(&mapping_export).expect("parse mapping");
    assert_eq!(docs.len(), 1);
    let doc = &docs[0];
    assert_eq!(doc.provider, Provider::DeepSeek);
    assert_eq!(doc.nodes.len(), 2);
    let m2 = doc.nodes.get("m2").expect("m2");
    assert_eq!(m2.role, Role::Assistant);
    assert_eq!(m2.thinking.as_deref(), Some("Start with move semantics."));
    assert_eq!(m2.content_md, "Every value has a single owner.");

    // Live API history_messages format verified against chat.deepseek.com
    let live_export = json!({
        "code": 0,
        "data": {
            "biz_data": {
                "chat_session": {
                    "id": "00000000-0000-0000-0000-00000000ds02",
                    "title": "Live DeepSeek Thread",
                    "model_type": "default",
                    "inserted_at": 1765000000.0,
                    "updated_at": 1765000100.0
                },
                "chat_messages": [
                    {
                        "message_id": 1,
                        "parent_id": null,
                        "role": "USER",
                        "inserted_at": 1765000000.0,
                        "fragments": [{ "id": 1, "type": "REQUEST", "content": "Hello" }]
                    },
                    {
                        "message_id": 2,
                        "parent_id": 1,
                        "role": "ASSISTANT",
                        "model": "deepseek-chat",
                        "inserted_at": 1765000010.0,
                        "fragments": [
                            { "id": 2, "type": "RESPONSE", "content": "Hi there!" },
                            { "id": 3, "type": "FILE", "files": [{ "file_name": "notes.txt" }] }
                        ]
                    }
                ]
            }
        }
    });
    let live_docs = parse_deepseek_export(&live_export).expect("parse live");
    assert_eq!(live_docs[0].nodes.len(), 2);
    assert!(live_docs[0].nodes["ds_2"].content_md.contains("notes.txt"));
}

#[test]
fn parses_perplexity_rest_thread_with_citations() {
    let thread = json!({
        "thread_metadata": {
            "created_at": "2026-12-01T12:00:00Z",
            "mode": "concise"
        },
        "entries": [
            {
                "backend_uuid": "px-entry-1",
                "query_str": "What is Rust edition 2024?",
                "display_model": "sonar",
                "sources": ["web"],
                "related_queries": ["Rust 2024 migration"],
                "text": serde_json::to_string(&json!({
                    "answer": "Rust 2024 stabilizes async closures and RPIT capture rules.",
                    "web_results": [
                        { "name": "Rust Edition Guide", "url": "https://doc.rust-lang.org/edition-guide/" }
                    ]
                })).expect("ser text")
            }
        ]
    });

    let docs = parse_perplexity_export(&thread).expect("parse perplexity");
    assert_eq!(docs.len(), 1);
    let doc = &docs[0];
    assert_eq!(doc.provider, Provider::Perplexity);
    assert_eq!(doc.model.as_deref(), Some("sonar"));
    assert_eq!(doc.nodes.len(), 2);
    let ans = doc.nodes.get("px-entry-1_a").expect("assistant");
    assert!(ans.content_md.contains("Rust 2024 stabilizes"));
    assert!(ans.content_md.contains("Rust Edition Guide"));
    assert_eq!(ans.metadata["citations"].as_array().expect("cit").len(), 1);
}

#[test]
fn parses_perplexity_live_schematized_blocks_with_plan_and_citations() {
    let thread = json!({
        "status": "success",
        "thread_metadata": {
            "created_at": "2026-12-20T10:00:00Z",
            "mode": "2",
            "thread_status": "completed"
        },
        "entries": [
            {
                "backend_uuid": "00000000-0000-0000-0000-00000000px01",
                "thread_url_slug": "anon-slug-001",
                "thread_title": "Anon Schematized Thread",
                "query_str": "Compare async runtimes",
                "display_model": "turbo",
                "entry_created_datetime": "2026-12-20T10:00:00Z",
                "entry_updated_datetime": "2026-12-20T10:02:00Z",
                "blocks": [
                    {
                        "intended_usage": "plan",
                        "plan_block": {
                            "progress": "DONE",
                            "goals": [{ "description": "Collect benchmark summaries" }],
                            "final": true
                        }
                    },
                    {
                        "intended_usage": "ask_text_0_markdown",
                        "markdown_block": {
                            "progress": "DONE",
                            "answer": "Tokio is the most widely adopted runtime.",
                            "chunks": ["Tokio is ", "the most widely adopted runtime."]
                        }
                    },
                    {
                        "intended_usage": "web_results",
                        "web_result_block": {
                            "progress": "DONE",
                            "web_results": [
                                { "name": "Tokio Docs", "url": "https://example.com/tokio", "snippet": "Async runtime" },
                                { "name": "Duplicate", "url": "https://example.com/tokio", "snippet": "Dup" }
                            ]
                        }
                    },
                    {
                        "intended_usage": "custom_future_block",
                        "payload": { "x": 1 }
                    }
                ]
            }
        ]
    });

    let docs = parse_perplexity_export(&thread).expect("parse schematized");
    assert_eq!(docs.len(), 1);
    let doc = &docs[0];
    assert_eq!(doc.external_id, "anon-slug-001");
    assert_eq!(doc.title, "Anon Schematized Thread");
    assert_eq!(doc.model.as_deref(), Some("turbo"));
    let ans = doc.nodes.get("00000000-0000-0000-0000-00000000px01_a").expect("assistant");
    assert_eq!(ans.thinking.as_deref(), Some("Collect benchmark summaries"));
    assert!(ans.content_md.contains("Tokio is the most widely adopted runtime."));
    assert!(ans.content_md.contains("Tokio Docs"));
    // Deduplicated citation URL
    assert_eq!(ans.metadata["citations"].as_array().expect("cit").len(), 1);
    // Unknown block preserved rather than dropped
    assert_eq!(doc.unknown_blocks.len(), 1);
}

#[test]
fn deepseek_export_leaf_is_the_latest_message_not_the_last_string_id() {
    let mut mapping = serde_json::Map::new();
    for i in 1..=12u32 {
        let parent = if i == 1 { "root".to_string() } else { (i - 1).to_string() };
        let children = if i == 12 { vec![] } else { vec![(i + 1).to_string()] };
        mapping.insert(
            i.to_string(),
            json!({
                "id": i.to_string(),
                "parent": parent,
                "children": children,
                "message": {
                    "role": if i % 2 == 1 { "USER" } else { "ASSISTANT" },
                    "inserted_at": format!("2026-11-01T10:{i:02}:00Z"),
                    "fragments": [{ "type": "RESPONSE", "content": format!("message {i}") }]
                }
            }),
        );
    }
    let docs = parse_deepseek_export(&json!([{ "id": "ds-leaf", "mapping": mapping }]))
        .expect("parse mapping");
    assert_eq!(docs[0].active_leaf_id.as_deref(), Some("12"));
}

#[test]
fn deepseek_user_token_formats() {
    use connectome_core::parse_deepseek_user_token as parse;
    assert_eq!(parse(r#"{"value":"tok","__version":"0"}"#).as_deref(), Some("tok"));
    assert_eq!(parse(r#""tok""#).as_deref(), Some("tok"));
    assert_eq!(parse("tok").as_deref(), Some("tok"));
    assert_eq!(parse(r#"{"value":null}"#), None);
    assert_eq!(parse("null"), None);
    assert_eq!(parse(""), None);
}

#[test]
fn deepseek_live_extracts_search_citations_elapsed_tip_file_and_picks_real_leaf() {
    let live = json!({
        "code": 0,
        "data": {
            "biz_data": {
                "chat_session": {
                    "id": "00000000-0000-0000-0000-00000000ds09",
                    "title": "DeepSeek Full Live Test",
                    "model_type": "default",
                    "inserted_at": 1765000000.0,
                    "updated_at": 1765000500.0
                },
                "chat_messages": [
                    {
                        "message_id": 1,
                        "parent_id": null,
                        "role": "USER",
                        "inserted_at": 1765000000.0,
                        "fragments": [
                            {
                                "id": 1,
                                "type": "FILE",
                                "files": [{
                                    "id": "file-abc-123",
                                    "file_name": "diagram.png",
                                    "file_size": 12345,
                                    "is_image": true,
                                    "status": "SUCCESS"
                                }]
                            },
                            { "id": 2, "type": "REQUEST", "content": "Explain [this]" }
                        ]
                    },
                    {
                        "message_id": 3,
                        "parent_id": 1,
                        "role": "ASSISTANT",
                        "inserted_at": 1765000020.0,
                        "fragments": [
                            { "id": 3, "type": "THINK", "content": "Checking sources.", "elapsed_secs": 12.5 },
                            {
                                "id": 4,
                                "type": "SEARCH",
                                "content": "internal search placeholder",
                                "queries": ["rust ownership"],
                                "results": [{
                                    "url": "https://doc.rust-lang.org/book/",
                                    "title": "The Rust Book",
                                    "snippet": "Ownership rules",
                                    "cite_index": 1
                                }]
                            },
                            { "id": 5, "type": "TIP", "content": "Web search note" },
                            { "id": 6, "type": "RESPONSE", "content": "See [citation:1] for details." }
                        ]
                    },
                    {
                        "message_id": 2,
                        "parent_id": 1,
                        "role": "ASSISTANT",
                        "inserted_at": 1765000010.0,
                        "fragments": [
                            { "id": 7, "type": "RESPONSE", "content": "Older branch reply." }
                        ]
                    }
                ]
            }
        }
    });

    let docs = parse_deepseek_export(&live).expect("parse live full");
    let doc = &docs[0];
    // Real latest leaf is ds_3 (newer timestamp and id), NOT array's last element ds_2.
    assert_eq!(doc.active_leaf_id.as_deref(), Some("ds_3"));
    assert!(doc.unknown_blocks.is_empty());

    let u = doc.nodes.get("ds_1").expect("user");
    assert_eq!(u.attachments.len(), 1);
    assert_eq!(u.attachments[0].id, "file-abc-123");
    assert_eq!(u.attachments[0].filename, "diagram.png");
    assert_eq!(u.attachments[0].mime_type, "image/png");
    assert_eq!(u.attachments[0].size_bytes, 12345);

    let a = doc.nodes.get("ds_3").expect("assistant");
    assert_eq!(a.content_md, "See [citation:1] for details.");
    assert!(!a.content_md.contains("internal search placeholder"));
    assert!(!a.content_md.contains("Web search note"));
    assert_eq!(a.metadata["thinking_elapsed_secs"], 12.5);
    assert_eq!(a.metadata["citations"][0]["cite_index"], 1);
    assert_eq!(a.metadata["citations"][0]["url"], "https://doc.rust-lang.org/book/");
    assert_eq!(a.metadata["search_queries"][0], "rust ownership");
    assert_eq!(a.metadata["tips"][0], "Web search note");
}

#[test]
fn perplexity_deduplicates_ask_text_and_extracts_attachments_and_search_queries() {
    let thread = json!({
        "status": "success",
        "thread_metadata": { "created_at": "2026-12-20T10:00:00Z" },
        "entries": [
            {
                "backend_uuid": "px-dedup-1",
                "thread_url_slug": "dedup-slug",
                "query_str": "Check attached report",
                "attachments": [
                    "https://ppl-ai-file-upload.s3.amazonaws.com/web/direct-files/report.docx?X-Amz-Expires=600"
                ],
                "blocks": [
                    {
                        "intended_usage": "plan",
                        "plan_block": { "goals": [{ "description": "Analyze report" }] }
                    },
                    {
                        "intended_usage": "pro_search_steps",
                        "plan_block": {
                            "steps": [{ "web_search_queries": ["rust 2026 benchmarks"] }]
                        }
                    },
                    {
                        "intended_usage": "ask_text_0_markdown",
                        "markdown_block": { "answer": "Unique answer paragraph." }
                    },
                    {
                        "intended_usage": "ask_text",
                        "markdown_block": { "answer": "Unique answer paragraph." }
                    }
                ]
            }
        ]
    });

    let docs = parse_perplexity_export(&thread).expect("parse dedup");
    let doc = &docs[0];
    let u = doc.nodes.get("px-dedup-1_u").expect("user");
    assert_eq!(u.attachments.len(), 1);
    assert_eq!(u.attachments[0].filename, "report.docx");
    assert_eq!(
        u.attachments[0].mime_type,
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
    );

    let a = doc.nodes.get("px-dedup-1_a").expect("assistant");
    assert_eq!(a.content_md.matches("Unique answer paragraph.").count(), 1);
    let thinking = a.thinking.as_deref().unwrap_or("");
    assert!(thinking.contains("Analyze report"));
    assert!(thinking.contains("rust 2026 benchmarks"));
}

#[test]
fn deepseek_handles_numeric_id_file_id_and_direct_url() {
    let live = json!({
        "code": 0,
        "data": {
            "biz_data": {
                "chat_session": { "id": "ds-file-variants", "inserted_at": 1765000000.0 },
                "chat_messages": [
                    {
                        "message_id": 1,
                        "parent_id": null,
                        "role": "USER",
                        "inserted_at": 1765000000.0,
                        "fragments": [
                            {
                                "type": "FILE",
                                "files": [
                                    { "id": 98765, "file_name": "num.png", "is_image": true },
                                    {
                                        "file_id": "fid-direct",
                                        "file_name": "chart.webp",
                                        "download_url": "https://cdn.example.com/chart.webp"
                                    },
                                    { "file_name": "orphan.pdf" }
                                ]
                            }
                        ]
                    }
                ]
            }
        }
    });

    let docs = parse_deepseek_export(&live).expect("parse deepseek file variants");
    let atts = &docs[0].nodes["ds_1"].attachments;
    assert_eq!(atts.len(), 3);
    assert_eq!(atts[0].id, "98765");
    assert_eq!(atts[0].mime_type, "image/png");
    assert_eq!(atts[1].id, "fid-direct");
    assert_eq!(atts[1].relative_path, "https://cdn.example.com/chart.webp");
    assert_eq!(atts[2].id, "ds_1_file_2");
    assert_eq!(atts[2].mime_type, "application/pdf");
}

#[test]
fn perplexity_extracts_media_items_featured_images_and_media_blocks_without_webpage_urls() {
    let thread = json!({
        "status": "success",
        "thread_metadata": { "created_at": "2026-12-20T10:00:00Z" },
        "entries": [
            {
                "backend_uuid": "px-media-1",
                "thread_url_slug": "media-slug",
                "query_str": "Show diagrams",
                "media_items": [
                    {
                        "medium": "image",
                        "image": "https://images.example.com/diagram.png",
                        "url": "https://blog.example.com/article",
                        "name": "Blog Article Title"
                    },
                    {
                        "medium": "video",
                        "video": "https://videos.example.com/clip.mp4",
                        "thumbnail": "https://images.example.com/thumb.jpg",
                        "url": "https://videos.example.com/watch?v=123"
                    },
                    {
                        "medium": "image",
                        "url": "https://blog.example.com/not-an-image-page"
                    }
                ],
                "featured_images": [
                    { "image": "https://images.example.com/diagram.png" },
                    { "image": "https://images.example.com/hero" }
                ],
                "blocks": [
                    {
                        "intended_usage": "media",
                        "image_block": {
                            "images": [
                                { "image": "https://images.example.com/block-pic.webp" }
                            ]
                        }
                    },
                    {
                        "intended_usage": "ask_text_0_markdown",
                        "markdown_block": { "answer": "Here are the diagrams." }
                    }
                ]
            },
            {
                "backend_uuid": "px-media-only",
                "query_str": "Only image",
                "media_items": [
                    { "image": "https://images.example.com/solo.jpg" }
                ]
            }
        ]
    });

    let docs = parse_perplexity_export(&thread).expect("parse perplexity media");
    let doc = &docs[0];
    let a1 = doc.nodes.get("px-media-1_a").expect("assistant 1");
    let urls: Vec<&str> = a1.attachments.iter().map(|a| a.relative_path.as_str()).collect();
    assert_eq!(
        urls,
        vec![
            "https://images.example.com/block-pic.webp",
            "https://images.example.com/diagram.png",
            "https://videos.example.com/clip.mp4",
            "https://images.example.com/hero",
        ]
    );
    assert_eq!(a1.attachments[0].mime_type, "image/webp");
    assert_eq!(a1.attachments[1].mime_type, "image/png");
    assert_eq!(a1.attachments[2].mime_type, "video/mp4");
    assert_eq!(a1.attachments[3].filename, "featured_1");
    assert_eq!(a1.attachments[3].mime_type, "image/jpeg");

    // Entry with empty answer_md still produces assistant node for its media
    let a2 = doc.nodes.get("px-media-only_a").expect("assistant media-only");
    assert_eq!(a2.attachments.len(), 1);
    assert_eq!(a2.attachments[0].relative_path, "https://images.example.com/solo.jpg");
}
