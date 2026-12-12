pub mod error;
pub mod export;
pub mod model;
pub mod parsers;
pub mod storage;
pub mod sync;

pub use error::CoreError;
pub use export::{
    MarkdownExportOptions, collect_branch_nodes, export_chat_to_file, export_chat_to_html,
    export_chat_to_markdown, export_chat_to_markdown_with_images, export_chat_to_obsidian_zip,
};
pub use model::{
    AttachmentRef, ChatAnnotation, ChatDocument, ChatId, CURRENT_ANNOTATION_SCHEMA,
    CURRENT_CHAT_SCHEMA, CURRENT_MANIFEST_SCHEMA, Manifest, ManualEdge, MessageNode, NodeId,
    Provider, Role, Sha256Hex, UnknownBlock, WidgetKind, WidgetRef, fork_chat,
};
pub use parsers::{
    BatchExecuteFrame, GeminiChatSummary, GeminiDomFallback, GeminiFixture, GeminiIndexMap,
    GeminiRawCapture, MyActivityEntry, myactivity_entries_to_chat_documents,
    myactivity_entry_to_chat_document, parse_batchexecute_response, parse_gemini_chat_list,
    parse_gemini_fixture_json, parse_gemini_h_nv_q_hb, parse_myactivity_ds4_value,
    parse_myactivity_html, parse_myactivity_json,
};
pub use storage::{ArchiveStore, validate_relative_path, write_atomic};
pub use sync::{
    CHROME_USER_AGENT, GeminiSessionTokens, GeminiSyncClient, MyActivityClient,
    build_batchexecute_form_body, build_batchexecute_url, cleanup_node_attachments,
    extract_wiz_global_data, store_downloaded_attachment,
};
