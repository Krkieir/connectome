pub mod client;
pub mod config;
pub mod error;
pub mod pipelines;

pub use client::{ChatMessage, LlmClient, LlmRequest, LlmResponse};
pub use config::{
    AiConfig, AiProviderKind, AiProviderProfile, AiRoleAssignments, EmbeddingConfig,
};
pub use error::AiError;
pub use pipelines::{
    AgentRequest, AgentResponse, AgentResultKind, AskRequest, AskResponse, AskScope,
    BatchTagApplyRequest, BatchTagCandidate, BatchTagPreviewRequest, ChatActionKind,
    ChatActionRequest, ChatActionResponse, ContinueChatRequest, ContinueChatResponse,
    SuggestedLink, SynthesizeRequest, agent_turn, apply_batch_tag, ask_archive,
    continue_connectome_chat, extract_and_verify_citations, persist_connectome_exchange,
    persist_connectome_exchange_auto_title, preview_batch_tag, rebuild_embeddings, run_chat_action,
    synthesize_scope,
};
