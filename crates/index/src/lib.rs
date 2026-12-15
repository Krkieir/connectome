//! Local SQLite FTS5 index, File Watcher, graph builder, and EmbeddingEngine trait.
//!
//! Full-text indexing uses external-content FTS5 tables (`messages_fts`, `chats_fts`)
//! with `tokenize = 'unicode61 remove_diacritics 0'` and Rust-side `ё -> е` normalization.

pub const SCHEMA_SQL: &str = include_str!("../schema.sql");

pub mod db;
pub mod embeddings;
pub mod error;
pub mod graph;
pub mod media;
pub mod search;
pub mod stats;
pub mod sync;
pub mod watcher;

pub use db::{
    AccountFilterOption, ChatSummaryItem, ChatSyncMarker, INDEX_SCHEMA_VERSION, IndexDb,
    IndexStats, TagCount, normalize_yo,
};
pub use embeddings::{
    AiChatMessageRow, EmbeddingEngine, EmbeddingPendingItem, EmbeddingRecord, EmbeddingStatus,
    NoopEmbeddingEngine, VerifiedCitation, chunk_text, cosine_similarity, decode_f32_vec,
    encode_f32_vec, get_cached_ai_summary, get_embedding_status, hybrid_search,
    list_pending_embedding_chats, load_active_messages_for_ai, load_chat_chunks_for_embedding,
    reciprocal_rank_fusion, replace_chat_embeddings, upsert_ai_summary, vector_search,
    verify_citation,
};
pub use error::IndexError;
pub use graph::{
    EdgeType, GraphConfig, GraphData, GraphEdge, GraphNode, RelatedChat, get_graph,
    get_related_chats, rebuild_graph_edges,
};
pub use media::{MediaItem, list_media_items};
pub use search::{SearchHit, SearchQuery, sanitize_fts5_query, search_archive};
pub use stats::{
    ArchiveStats, DailyActivityPoint, GraphHubItem, GraphOverviewStats, HourWeekdayCell,
    LengthBucket, ModelStat, MonthlyModelPoint, MonthlyProviderPoint, OverviewStats, ProviderStat,
    StatsQuery, TagStat, TopChatItem, get_archive_stats,
};
pub use sync::{SyncReport, sync_from_archive};
pub use watcher::{ArchiveWatcher, DEFAULT_WATCHER_DEBOUNCE_MS, IndexUpdateEvent};
