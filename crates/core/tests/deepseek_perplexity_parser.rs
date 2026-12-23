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
