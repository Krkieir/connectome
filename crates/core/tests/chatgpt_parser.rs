use connectome_core::{
    Provider, Role,
    parsers::{
        extract_chatgpt_file_id, parse_chatgpt_conversation, parse_chatgpt_conversation_list,
        parse_chatgpt_conversations_export,
    },
};
use serde_json::json;

#[test]
fn parses_chatgpt_conversation_list_and_file_ids() {
    assert_eq!(
        extract_chatgpt_file_id("file-service://file-abc123").as_deref(),
        Some("file-abc123")
    );
    assert_eq!(
        extract_chatgpt_file_id("sediment://file_xyz789").as_deref(),
        Some("file_xyz789")
    );
    assert_eq!(extract_chatgpt_file_id("https://example.com/a.png"), None);

    let list_json = json!({
        "items": [
            { "id": "c1", "title": "  Hello  ", "update_time": 1730000000.0 },
            { "id": "c2", "title": null, "create_time": 1730000100.0 }
        ],
        "total": 5,
        "offset": 0
    });
    let page = parse_chatgpt_conversation_list(&list_json);
    assert_eq!(page.chats.len(), 2);
    assert!(page.has_more);
    assert_eq!(page.chats[0].title, "Hello");
    assert_eq!(page.chats[1].title, "Untitled Chat");
}

#[test]
fn parses_chatgpt_mapping_merges_thinking_and_extracts_attachments() {
    let raw = json!({
        "conversation_id": "conv-1",
        "title": "Test Chat",
        "create_time": 1730000000.0,
        "update_time": 1730000200.0,
        "current_node": "a-1",
        "default_model_slug": "auto",
        "mapping": {
            "root": {
                "id": "root",
                "parent": null,
                "children": ["u-1"],
                "message": null
            },
            "u-1": {
                "id": "u-1",
                "parent": "root",
                "children": ["t-empty"],
                "message": {
                    "id": "u-1",
                    "author": { "role": "user" },
                    "content": { "content_type": "text", "parts": ["Check this"] },
                    "metadata": {
                        "attachments": [
                            { "id": "file_vid1", "name": "user/mnt/data/clip.mp4", "mime_type": "video/mp4" }
                        ]
                    }
                }
            },
            "t-empty": {
                "id": "t-empty",
                "parent": "u-1",
                "children": ["r-1"],
                "message": {
                    "id": "t-empty",
                    "author": { "role": "assistant" },
                    "content": { "content_type": "thoughts", "thoughts": [] },
                    "metadata": { "model_slug": "gpt-5-t-mini" }
                }
            },
            "r-1": {
                "id": "r-1",
                "parent": "t-empty",
                "children": ["a-1"],
                "message": {
                    "id": "r-1",
                    "author": { "role": "assistant" },
                    "content": { "content_type": "reasoning_recap", "content": "Thought for 15s" },
                    "metadata": { "model_slug": "gpt-5-t-mini" }
                }
            },
            "a-1": {
                "id": "a-1",
                "parent": "r-1",
                "children": [],
                "message": {
                    "id": "a-1",
                    "author": { "role": "assistant" },
                    "content": { "content_type": "text", "parts": ["All good!"] },
                    "metadata": { "model_slug": "gpt-5-t-mini" }
                }
            }
        }
    });

    let parsed = parse_chatgpt_conversation(&raw, None, None).expect("parse chatgpt");
    let doc = &parsed.document;
    assert_eq!(doc.provider, Provider::ChatGpt);
    assert_eq!(doc.id, "chatgpt_conv-1");
    assert_eq!(doc.model.as_deref(), Some("gpt-5-t-mini"));
    assert_eq!(doc.root_ids, vec!["u-1"]);
    assert_eq!(doc.active_leaf_id.as_deref(), Some("a-1"));
    assert_eq!(doc.nodes.len(), 2);
    assert_eq!(doc.nodes["u-1"].role, Role::User);
    assert_eq!(doc.nodes["a-1"].thinking.as_deref(), Some("Thought for 15s"));
    assert_eq!(doc.nodes["a-1"].content_md, "All good!");
    assert_eq!(parsed.asset_refs.len(), 1);
    assert_eq!(parsed.asset_refs[0].file_id, "file_vid1");
    assert_eq!(parsed.asset_refs[0].filename.as_deref(), Some("clip.mp4"));

    let exported = parse_chatgpt_conversations_export(&json!([raw])).expect("parse export array");
    assert_eq!(exported.len(), 1);
    assert_eq!(exported[0].document.content_hash, doc.content_hash);
}

#[test]
fn folds_tool_and_code_steps_with_attachments_into_final_assistant_node() {
    let raw = json!({
        "conversation_id": "conv-fold",
        "title": "Tool Folding",
        "create_time": 1730000000.0,
        "update_time": 1730000200.0,
        "current_node": "a-final",
        "mapping": {
            "u-1": {
                "id": "u-1",
                "parent": null,
                "children": ["a-code"],
                "message": {
                    "id": "u-1",
                    "author": { "role": "user" },
                    "content": { "content_type": "text", "parts": ["Plot this"] }
                }
            },
            "a-code": {
                "id": "a-code",
                "parent": "u-1",
                "children": ["t-out"],
                "message": {
                    "id": "a-code",
                    "author": { "role": "assistant" },
                    "content": { "content_type": "code", "language": "python", "text": "plot()" }
                }
            },
            "t-out": {
                "id": "t-out",
                "parent": "a-code",
                "children": ["a-final"],
                "message": {
                    "id": "t-out",
                    "author": { "role": "tool", "name": "python" },
                    "content": { "content_type": "execution_output", "text": "ok" },
                    "metadata": {
                        "attachments": [
                            { "id": "file_chart1", "name": "chart.png", "mime_type": "image/png" }
                        ]
                    }
                }
            },
            "a-final": {
                "id": "a-final",
                "parent": "t-out",
                "children": [],
                "message": {
                    "id": "a-final",
                    "author": { "role": "assistant" },
                    "content": { "content_type": "text", "parts": ["Here is your chart."] }
                }
            }
        }
    });

    let parsed = parse_chatgpt_conversation(&raw, None, None).expect("parse fold");
    assert_eq!(parsed.document.nodes.len(), 2);
    assert_eq!(parsed.document.nodes["u-1"].children_ids, vec!["a-final"]);
    let thinking = parsed.document.nodes["a-final"]
        .thinking
        .as_deref()
        .unwrap_or("");
    assert!(thinking.contains("```python\nplot()\n```"));
    assert!(thinking.contains("**Tool (python):**\n```text\nok\n```"));
    assert_eq!(parsed.asset_refs.len(), 1);
    assert_eq!(parsed.asset_refs[0].node_id, "a-final");
}

#[test]
fn chatgpt_handles_realtime_audio_empty_transcription_dynamic_fences_and_citations() {
    let raw = json!({
        "conversation_id": "conv-rich",
        "title": "Rich Media & Citations",
        "create_time": 1730000000.0,
        "update_time": 1730000200.0,
        "current_node": "a-1",
        "mapping": {
            "u-1": {
                "id": "u-1",
                "parent": null,
                "children": ["c-1"],
                "message": {
                    "id": "u-1",
                    "author": { "role": "user" },
                    "content": {
                        "content_type": "multimodal_text",
                        "parts": [
                            {
                                "content_type": "real_time_user_audio_video_asset_pointer",
                                "audio_asset_pointer": {
                                    "asset_pointer": "sediment://file_audio001",
                                    "format": "wav"
                                },
                                "frames_asset_pointers": []
                            },
                            {
                                "content_type": "audio_transcription",
                                "text": ""
                            },
                            {
                                "content_type": "audio_transcription",
                                "text": "Hello voice"
                            }
                        ]
                    }
                }
            },
            "c-1": {
                "id": "c-1",
                "parent": "u-1",
                "children": ["a-1"],
                "message": {
                    "id": "c-1",
                    "author": { "role": "assistant" },
                    "content": {
                        "content_type": "code",
                        "language": "markdown",
                        "text": "Example:\n```js\nconsole.log(1)\n```"
                    }
                }
            },
            "a-1": {
                "id": "a-1",
                "parent": "c-1",
                "children": [],
                "message": {
                    "id": "a-1",
                    "author": { "role": "assistant" },
                    "content": { "content_type": "text", "parts": ["Done."] },
                    "metadata": {
                        "content_references": [{
                            "items": [{ "url": "https://example.com/doc", "title": "Ref Doc", "snippet": "S" }]
                        }]
                    }
                }
            }
        }
    });

    let parsed = parse_chatgpt_conversation(&raw, None, None).expect("parse rich");
    assert!(parsed.document.unknown_blocks.is_empty());
    assert_eq!(parsed.asset_refs.len(), 1);
    assert_eq!(parsed.asset_refs[0].file_id, "file_audio001");
    assert_eq!(parsed.asset_refs[0].mime_type.as_deref(), Some("audio/wav"));
    assert_eq!(parsed.document.nodes["u-1"].content_md, "Hello voice");
    let thinking = parsed.document.nodes["a-1"].thinking.as_deref().unwrap_or("");
    assert!(thinking.contains("````markdown\n"));
    assert_eq!(parsed.document.nodes["a-1"].metadata["citations"][0]["url"], "https://example.com/doc");
}
