#[cfg(any(target_os = "android", test))]
pub mod android_bionic;
#[cfg(any(target_os = "android", test))]
pub mod android_pkg;
pub mod auto_process;
pub mod cli_agents;
pub mod client;
pub mod config;
pub mod error;
pub mod gateway;
pub mod pipelines;
pub mod projects_pipeline;
pub mod tools;
pub mod wiki;

#[cfg(target_os = "android")]
pub use android_bionic::{
    BionicRuntime, bionic_runtime, fixup_installed_scripts, init_bionic_runtime, is_bionic_ready,
    is_node_ready,
};
#[cfg(target_os = "android")]
pub use android_pkg::{install_base_packages, install_packages};
pub use auto_process::{AutoProcessReport, process_synced_chats};
pub use cli_agents::{
    CliAccountStatus, CliAgent, CliAgentStatus, CliAgentsView, CliChatRequest, cli_agent_chat,
    install_cli_agent, list_cli_agents, logout_cli_agent, open_cli_agent_login,
    remove_cli_account_data,
};
pub use client::{ChatMessage, LlmClient, LlmRequest, LlmResponse};
pub use config::{
    AiConfig, AiProviderKind, AiProviderProfile, AiRoleAssignments, CliAccountProfile,
    CliAgentsConfig, EmbeddingConfig, ModelChoice, is_valid_cli_account_id,
    is_zero_retention_opencode_model,
};
pub use error::AiError;
pub use gateway::{
    GATEWAY_CHILD_ENV, GATEWAY_HEADER, GatewayError, McpGateway, McpGatewayConfig, McpGatewayView,
    McpServerConfig, McpToolInfo, McpTransport, agent_gateway_request, run_agent_gateway,
    serve_agent_gateway,
};
pub use pipelines::{
    AgentRequest, AgentResponse, AgentResultKind, AskRequest, AskResponse, AskScope,
    BatchTagApplyRequest, BatchTagCandidate, BatchTagPreviewRequest, ChatActionKind,
    ChatActionRequest, ChatActionResponse, ContinueChatRequest, ContinueChatResponse,
    SuggestedLink, SynthesizeRequest, agent_turn, apply_batch_tag, ask_archive,
    attach_chat_to_project, continue_connectome_chat, extract_and_verify_citations,
    persist_connectome_exchange, persist_connectome_exchange_auto_title, preview_batch_tag,
    rebuild_embeddings, run_chat_action, synthesize_scope,
};
pub use projects_pipeline::{
    ApplySynthesisReport, ApplySynthesisRequest, ExtractPassportsReport, ProjectCandidateScore,
    ProjectSynthesisPreview, ProposedChatAssignment, ProposedNewProject, ProposedProjectMerge,
    ProposedProjectUpdate, RouteAssignedLink, RouteChatResult, RouteDecision,
    SynthesizeProjectsRequest, apply_project_synthesis, build_compact_transcript,
    extract_chat_passports, parse_passport_json, parse_synthesis_preview_json,
    preview_project_synthesis, refresh_passport_and_project_embeddings, route_chat_to_project,
    score_chat_against_projects, validate_project_plan_quality,
};
pub use tools::{ToolContext, execute_shared_tool, shared_tool_definitions};
pub use wiki::{
    append_wiki_log, generate_wiki_index, read_wiki_log, write_wiki_index_to_archive,
};
