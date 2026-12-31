pub mod error;
pub mod export;
pub mod model;
pub mod parsers;
pub mod storage;
pub mod sync;

pub use error::CoreError;
pub use export::{
    MarkdownExportOptions, ProjectExportMeta, ProjectExportStats, collect_branch_nodes,
    export_chat_to_file, export_chat_to_html, export_chat_to_markdown,
    export_chat_to_markdown_with_images, export_chat_to_obsidian_zip,
    export_project_to_obsidian_zip,
};
pub use model::{
    AttachmentRef, ChatAnnotation, ChatDocument, ChatId, CURRENT_ANNOTATION_SCHEMA,
    CURRENT_CHAT_SCHEMA, CURRENT_MANIFEST_SCHEMA, Manifest, ManualEdge, MessageNode, NodeId,
    Provider, Role, Sha256Hex, UnknownBlock, WidgetKind, WidgetRef, fork_chat,
};
pub use parsers::{
    AntigravityArtifactRef, AntigravitySummaryMeta, BatchExecuteFrame, ChatGptAssetRef,
    ChatGptChatSummary, ChatGptListPage, ChatGptZipImportReport, GeminiChatSummary,
    GeminiDomFallback, GeminiFixture,
    GeminiIndexMap, GeminiRawCapture, GrokAssetRef, GrokZipImportReport, MyActivityEntry,
    ParsedChatGptConversation, ParsedGrokConversation,
    extract_chatgpt_file_id, import_chatgpt_zip_file, import_grok_zip_file,
    myactivity_entries_to_chat_documents,
    myactivity_entry_to_chat_document, parse_antigravity_legacy_summary,
    parse_antigravity_timestamp, parse_antigravity_transcript, parse_batchexecute_response,
    parse_chatgpt_conversation, parse_chatgpt_conversation_list,
    parse_chatgpt_conversations_export, parse_claude_code_jsonl, parse_claude_conversation,
    parse_claude_export, parse_codex_jsonl, parse_deepseek_conversation, parse_deepseek_export,
    parse_gemini_chat_list, parse_gemini_fixture_json, parse_gemini_h_nv_q_hb,
    parse_grok_conversation, parse_grok_export,
    parse_myactivity_ds4_value, parse_myactivity_html, parse_myactivity_json,
    parse_opencode_json, parse_perplexity_export, parse_perplexity_thread,
};
pub use storage::{
    ArchiveDoctorCounts, ArchiveDoctorReport, ArchiveStore, DoctorIssue, DoctorIssueKind,
    UnknownBlockSummary, run_archive_doctor, validate_relative_path, write_atomic,
};
pub use sync::{
    AccountHealthStatus, AntigravitySyncReport, AutoSyncConfig, AutoSyncStatus, CHROME_USER_AGENT,
    ChatGptSessionFile, ChatGptSessionInfo, ChatGptSyncClient, DEFAULT_EARLY_STOP_THRESHOLD,
    DeepSeekChatSummary, DeepSeekSessionFile, DeepSeekSyncClient, DeepSeekUserInfo,
    DeltaEarlyStop, GeminiChatListing, GeminiSessionFile, GeminiSessionTokens, GeminiSyncClient,
    GrokConversationSummary, GrokSessionFile, GrokSessionInfo, GrokSyncClient,
    cloud, GoogleAccountRecord,
    GoogleAccountSummary, GoogleAccountsStore, MyActivityClient, PerplexitySessionFile,
    PerplexitySessionInfo, PerplexitySyncClient, PerplexityThreadSummary, ProviderAccountRecord,
    ProviderAccountSummary, ProviderAccountsStore, ProviderDescriptor,
    ProviderSyncSource, ProvidersSnapshot, ServiceAccountSummary, account_profile_dir,
    all_provider_descriptors, antigravity_device_account_id, build_batchexecute_form_body,
    build_batchexecute_url,
    build_providers_snapshot, chat_matches_local_with_cached_media, check_all_accounts_health,
    cleanup_node_attachments, collect_all_service_accounts, collect_provider_sync_accounts,
    collect_sync_accounts,
    current_device_name, default_antigravity_dir, detect_google_account_email,
    download_deepseek_doc_attachments,
    download_perplexity_doc_attachments, extract_account_email_from_html,
    extract_wiz_global_data, find_cached_local_attachment, is_auto_pause_error,
    is_default_account_label, is_plausible_email, is_supported_multi_account_provider,
    is_sync_history_complete,
    load_auto_sync_config, load_chatgpt_session_file, load_deepseek_session_file,
    load_gemini_session_file, load_google_accounts, load_grok_session_file,
    load_myactivity_session_file,
    load_perplexity_session_file, load_provider_accounts, list_provider_accounts,
    next_new_account_id_and_label, next_provider_account_id_and_label, parse_deepseek_user_token,
    parse_list_accounts_email,
    refetch_gemini_video_for_chat,
    remove_chatgpt_session_file, remove_deepseek_session_file, remove_grok_session_file,
    remove_perplexity_session_file,
    remove_provider_account, rename_provider_account,
    sanitize_device_id, save_auto_sync_config, save_chatgpt_session_file,
    save_deepseek_session_file,
    save_gemini_session_file, save_google_accounts, save_grok_session_file,
    save_myactivity_session_file,
    save_perplexity_session_file, save_provider_accounts, set_account_myactivity_cookies,
    set_active_provider_account, set_sync_history_complete, store_downloaded_attachment,
    summarize_google_accounts, summarize_provider_accounts, sync_antigravity_archive,
    update_account_label_if_default,
    update_chatgpt_session_identity, update_deepseek_session_identity,
    update_grok_session_identity, update_perplexity_session_identity, update_provider_account_identity,
    upsert_google_account_cookies, upsert_provider_account,
};
