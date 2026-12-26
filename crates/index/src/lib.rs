//! Local SQLite FTS5 index, File Watcher, graph builder, and EmbeddingEngine trait.
//!
//! Full-text indexing uses external-content FTS5 tables (`messages_fts`, `chats_fts`)
//! with `tokenize = 'unicode61 remove_diacritics 0'` and Rust-side `ё -> е` normalization.

pub const SCHEMA_SQL: &str = include_str!("../schema.sql");

pub mod antigravity_reader;
pub mod archive_sync;
pub mod db;
pub mod embeddings;
pub mod error;
pub mod graph;
pub mod media;
pub mod pricing;
pub mod projects;
pub mod search;
pub mod stats;
pub mod stats_extra;
pub mod stats_text;
pub mod sync;
pub mod watcher;

pub use antigravity_reader::read_antigravity_summaries_readonly;
pub use archive_sync::{
    ArchivePassportFile, ArchiveProjectFile, CURRENT_PASSPORT_FILE_SCHEMA,
    CURRENT_PROJECT_FILE_SCHEMA, ContoursSyncReport, ensure_contours_layout,
    export_all_contours_to_archive, export_contours_after_removals, export_chat_passport_and_links_to_archive,
    export_project_to_archive, list_chat_project_links, remove_project_from_archive,
    sync_contours_from_archive_tx,
};
pub use db::{
    AccountFilterOption, ChatSummaryItem, ChatSyncMarker, INDEX_SCHEMA_VERSION, IndexDb,
    IndexStats, TagCount, normalize_yo,
};
pub use embeddings::{
    AiChatMessageRow, EmbeddingEngine, EmbeddingPendingItem, EmbeddingRecord, EmbeddingStatus,
    NoopEmbeddingEngine, VerifiedCitation, chunk_text, compute_project_passport_hash,
    cosine_similarity, decode_f32_vec, encode_f32_vec, format_chat_passport_embedding_text,
    format_project_passport_embedding_text, get_cached_ai_summary, get_embedding_status,
    hybrid_search, list_pending_embedding_chats, list_pending_passport_embedding_chats,
    list_pending_project_embeddings, load_active_messages_for_ai,
    load_all_chat_passport_embeddings, load_all_project_embeddings,
    load_chat_chunks_for_embedding, reciprocal_rank_fusion, replace_chat_embeddings,
    upsert_ai_summary, upsert_chat_passport_embedding, upsert_project_embedding, vector_search,
    verify_citation,
};
pub use error::IndexError;
pub use graph::{
    EdgeType, GraphClusterSummary, GraphConfig, GraphData, GraphEdge, GraphNode, ProjectEdge,
    ProjectNode, RelatedChat, compute_entity_idf, detect_communities_and_bridges, get_graph,
    get_related_chats, rebuild_graph_edges, temporal_burst,
};
pub use media::{MediaItem, list_media_items};
pub use projects::{
    CURRENT_PASSPORT_VERSION, ChatPassport, ChatPassportFacet, ChatProjectContext,
    ChatProjectContextLink, ChatProjectLink, ClearAutoAssignmentsReport, CreateProjectInput,
    FacetKind, InboxChatItem, Project, ProjectChatItem, ProjectKind, ProjectLinkRole,
    ProjectLinkSource, ProjectStatus, ProjectSummary, UpdateProjectInput, assign_chat_to_project,
    clear_auto_project_assignments, clear_chat_one_off, create_project, dedup_strings_preserve_order, delete_project,
    find_manual_project_for_chat, get_chat_header_for_passport, get_chat_passport,
    get_chat_project_context, get_project, list_all_chat_passports, list_chats_needing_passport,
    list_inbox_chats, list_project_chats, list_projects, load_chat_dates_map, mark_chat_one_off,
    merge_projects, now_unix_secs, parse_rfc3339_unix_secs, pin_chat_to_project,
    refresh_project_activity_tx, slugify_project_id, unpin_chat_from_project, update_project,
    upsert_chat_passport,
};
pub use search::{SearchHit, SearchQuery, sanitize_fts5_query, search_archive};
pub use pricing::{ModelPricing, TokenCostEstimate, WhatIfCostItem, compute_what_if_costs, resolve_model_pricing};
pub use stats_extra::{
    BurstWeekStat, ExactUsageStats, GraphInsights, KeywordStat, ModelBattleStat, MonthDeltaStats,
    PaceStats, ProviderPairStat, ReentryChatItem, RhythmSummary, ScatterPoint, StyleMarkerStats,
    WrappedSummary,
};
pub use stats::{
    AccountStat, ArchiveHealthStats, ArchiveStats, CodeLanguageStat, DailyActivityPoint,
    DailyCostPoint, DurationStats, GraphHubItem, GraphOverviewStats, HourWeekdayCell,
    LabelCountStat, LengthBucket, ModelStat, MonthlyCostPoint, MonthlyModelPoint,
    MonthlyProviderPoint, OverviewStats, PassportOverviewStats, ProjectStat, PromptStats,
    ProviderStat, StatsQuery, TagStat, TopChatItem, get_archive_stats,
};
pub use sync::{SyncReport, sync_from_archive};
pub use watcher::{ArchiveWatcher, DEFAULT_WATCHER_DEBOUNCE_MS, IndexUpdateEvent};
