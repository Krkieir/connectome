export type Provider = "gemini" | "chatgpt" | "claude" | "deepseek" | "perplexity" | "grok" | "antigravity" | "connectome" | "other";
export type Role = "user" | "assistant" | "system" | "tool";
export type WidgetKind = "html" | "svg" | "canvas" | "other";

export interface AttachmentRef {
  id: string;
  sha256: string;
  filename: string;
  mime_type: string;
  size_bytes: number;
  relative_path: string;
}

export interface WidgetRef {
  id: string;
  sha256: string;
  title: string | null;
  kind: WidgetKind;
  relative_path: string;
  vendor_hashes: string[];
}

export interface AudioOverviewMeta {
  title: string;
  subtitle?: string | null;
  filename?: string | null;
  mime_type?: string | null;
  duration_secs?: number | null;
  attachment_id?: string | null;
  download_url?: string | null;
  stream_url?: string | null;
}

export interface DeepResearchPlanStep {
  icon?: string | null;
  title: string;
  description?: string | null;
}

export interface DeepResearchPlanMeta {
  title: string;
  steps: DeepResearchPlanStep[];
  time_estimate?: string | null;
  confirm_label?: string | null;
  edit_label?: string | null;
  edit_tooltip?: string | null;
  status?: "pending" | "running" | "finished" | string | null;
}

export interface DeepResearchReportSource {
  index: number;
  url: string;
  title: string;
  favicon_url?: string | null;
}

export interface DeepResearchUnusedSource {
  url: string;
  title: string;
  favicon_url?: string | null;
}

export interface DeepResearchVisualElement {
  marker: string;
  widget_id?: string | null;
  title?: string | null;
  description?: string | null;
}

export interface DeepResearchReportMeta {
  id: string;
  title: string;
  timestamp?: string | null;
  content_md: string;
  sources?: DeepResearchReportSource[];
  unused_sources?: DeepResearchUnusedSource[];
  visual_elements?: DeepResearchVisualElement[];
  widget_ids?: string[];
}

export interface ImmersiveCardMeta {
  id: string;
  title: string;
  kind: "code" | "document" | string;
  timestamp?: string | null;
  widget_id?: string | null;
}

export interface YoutubeVideoMeta {
  video_id: string;
  title: string;
  url: string;
  channel?: string | null;
  avatar_url?: string | null;
  snippet?: string | null;
  views?: number | null;
  likes?: number | null;
  duration_iso?: string | null;
  published_date?: string | null;
  thumbnail_url?: string | null;
}

export interface MapsPlaceMeta {
  place_id: string;
  name: string;
  category?: string | null;
  address?: string | null;
  phone?: string | null;
  rating?: number | null;
  review_count?: number | null;
  hours?: string | null;
  website?: string | null;
  maps_url?: string | null;
  lat?: number | null;
  lng?: number | null;
}

export interface MapsRouteMeta {
  title: string;
  url: string;
  summary?: string | null;
}

export interface DriveFileMeta {
  title: string;
  url: string;
  mime_type?: string | null;
  kind: "spreadsheet" | "document" | "presentation" | "file" | string;
  tag?: string | null;
}

export interface ChecklistWidgetItem {
  id: string;
  label: string;
  sublines?: string[];
  category?: string;
  checked?: boolean;
}

export interface ChecklistWidgetData {
  title: string;
  categories: string[];
  items: ChecklistWidgetItem[];
}

export interface UnknownBlock {
  context: string;
  raw: unknown;
}

export interface MessageNode {
  id: string;
  parent_id: string | null;
  children_ids: string[];
  role: Role;
  timestamp: string | null;
  thinking: string | null;
  content_md: string;
  attachments: AttachmentRef[];
  widgets: WidgetRef[];
  metadata?: unknown;
}

export interface ChatDocument {
  schema_version: number;
  id: string;
  external_id: string;
  provider: Provider;
  title: string;
  model: string | null;
  created_at: string;
  updated_at: string;
  source_url: string | null;
  content_hash: string;
  root_ids: string[];
  active_leaf_id: string | null;
  nodes: Record<string, MessageNode>;
  metadata?: unknown;
  unknown_blocks?: UnknownBlock[];
}

export interface ManualEdge {
  target_chat_id: string;
  label: string | null;
  created_at: string;
}

export interface ChatAnnotation {
  schema_version: number;
  chat_id: string;
  custom_title: string | null;
  tags: string[];
  pinned?: boolean;
  remote_pinned?: boolean;
  pinned_node_ids: string[];
  notes_md: string;
  manual_links: ManualEdge[];
  updated_at: string;
}

export interface SearchQuery {
  query: string;
  provider?: string | null;
  account_id?: string | null;
  tags: string[];
  date_from?: string | null;
  date_to?: string | null;
  only_active_branch: boolean;
  include_thinking: boolean;
  limit: number;
  offset: number;
}

export interface SearchHit {
  chat_id: string;
  title: string;
  custom_title: string | null;
  provider: string;
  account_id?: string | null;
  account_label?: string | null;
  updated_at: string;
  node_id: string | null;
  snippet: string;
  score: number;
}

export interface ChatSummaryItem {
  chat_id: string;
  external_id: string;
  provider: string;
  account_id?: string | null;
  account_label?: string | null;
  title: string;
  custom_title: string | null;
  model: string | null;
  updated_at: string;
  message_count: number;
  attachment_count: number;
  widget_count: number;
  is_pinned: boolean;
  tags: string[];
}

export interface GetChatResponse {
  chat: ChatDocument;
  annotation: ChatAnnotation | null;
  widget_urls: Record<string, string>;
}

export interface AppConfig {
  archive_dir: string | null;
  local_cache_dir: string;
  total_chats: number;
  total_messages: number;
  widget_server_base_url: string | null;
}

export interface SyncReport {
  added_or_updated_chats: string[];
  removed_chats: string[];
  updated_annotations: string[];
  unchanged_chats: number;
}

export interface TagCount {
  tag: string;
  count: number;
}

export interface IndexUpdateEvent {
  updated_chat_ids: string[];
  removed_chat_ids: string[];
  updated_annotation_chat_ids: string[];
}

export type EdgeType =
  | "semantic"
  | "manual"
  | "tag"
  | "same_project"
  | "shared_facet"
  | "shared_entity"
  | "shared_topic"
  | "continuation";

export type ProjectKind = "project" | "sphere" | "state";
export type ProjectStatus = "active" | "paused" | "done" | "ongoing";
export type ProjectLinkRole = "primary" | "facet";
export type FacetKind = "project" | "sphere" | "state" | "one_off";
export type ProjectLinkSource = "reduce" | "incremental" | "manual";

export interface ChatPassportFacet {
  kind: FacetKind;
  topic: string;
  summary: string;
  signals: string[];
  emotional_tone?: string | null;
}

export interface GraphClusterSummary {
  id: number;
  label: string;
  size: number;
  bridge_count: number;
}

export interface GraphNode {
  chat_id: string;
  title: string;
  custom_title: string | null;
  provider: string;
  account_id?: string | null;
  account_label?: string | null;
  updated_at: string;
  message_count: number;
  tags: string[];
  project_ids?: string[];
  cluster_id?: number | null;
  cluster_label?: string | null;
  is_bridge?: boolean;
  facets_count?: number;
  emotional_tone?: string | null;
}

export interface GraphEdge {
  source_chat_id: string;
  target_chat_id: string;
  edge_type: EdgeType;
  weight: number;
  label: string | null;
}

export interface ProjectNode {
  id: string;
  name: string;
  kind?: ProjectKind;
  summary: string;
  status: ProjectStatus;
  anchors: string[];
  domains: string[];
  chat_count: number;
  first_activity_at: number | null;
  last_activity_at: number | null;
}

export interface ProjectEdge {
  source_project_id: string;
  target_project_id: string;
  weight: number;
  shared_anchors: string[];
  shared_domains: string[];
  label: string | null;
}

export interface GraphData {
  nodes: GraphNode[];
  edges: GraphEdge[];
  projects?: ProjectNode[];
  project_edges?: ProjectEdge[];
  clusters?: GraphClusterSummary[];
}

export type ProjectGraphData = GraphData;

export interface MediaItem {
  chat_id: string;
  chat_title: string;
  chat_custom_title: string | null;
  provider: string;
  account_id?: string | null;
  account_label?: string | null;
  chat_updated_at: string;
  node_id: string;
  node_role: string;
  node_timestamp: string | null;
  attachment_id: string;
  sha256: string;
  filename: string;
  mime_type: string;
  size_bytes: number;
  relative_path: string;
}

export interface GeminiAuthStatus {
  authenticated: boolean;
  source: string | null;
  has_webview_cookies: boolean;
}

export interface GoogleAccountSummary {
  id: string;
  label: string;
  email?: string | null;
  source: string;
  has_myactivity: boolean;
  is_active: boolean;
  updated_at: string;
}

// Gemini pane of the desktop app; mirrors `apps/desktop/src/gemini_pane.rs`.

/** What to show when the pane opens. With neither field set it stays where the user left it. */
export interface GeminiPaneRequest {
  externalId?: string | null;
  accountId?: string | null;
  newChat?: boolean;
}

/** Physical pixels relative to the window's client area. */
export interface GeminiPaneBounds {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** Rounded rectangle in physical pixels, relative to the Gemini pane. */
export interface GeminiPaneHole {
  left: number;
  top: number;
  right: number;
  bottom: number;
  radius: number;
}

/** `data:image/...` URIs. */
export interface GeminiPaneDecor {
  brain_dark: string;
  brain_light: string;
}

export type GeminiPaneEvent =
  | { kind: "state"; host: string | null; chat_id: string | null }
  | { kind: "error"; message: string }
  | { kind: "layout"; whole: boolean }
  | { kind: "chat_missing"; external_id: string }
  | { kind: "sign_in_needed" };

export interface GeminiSaveResult {
  chat_id: string;
  changed: boolean;
}

export type SyncMode = "smart" | "check_updates" | "full";
export type SyncSource = "all" | "gemini" | "myactivity";

export interface StartSyncOptions {
  fullResync?: boolean;
  mode?: SyncMode;
  sources?: SyncSource[];
}

export interface AutoSyncConfig {
  enabled: boolean;
  interval_minutes: number;
  sync_gemini: boolean;
  sync_chatgpt: boolean;
  sync_antigravity: boolean;
  sync_deepseek?: boolean;
  sync_perplexity?: boolean;
  sync_grok?: boolean;
}

export interface AutoSyncStatus {
  enabled: boolean;
  interval_minutes: number;
  sync_gemini: boolean;
  sync_chatgpt: boolean;
  sync_antigravity: boolean;
  sync_deepseek?: boolean;
  sync_perplexity?: boolean;
  sync_grok?: boolean;
  running: boolean;
  paused_reason: string | null;
  last_run_at: string | null;
  next_run_at: string | null;
  last_result: string | null;
  consecutive_errors: number;
}

export interface GeminiSyncProgress {
  phase: string;
  current: number;
  total: number;
  chat_title: string | null;
  imported: number;
  skipped: number;
  errors: number;
  media_downloaded?: number;
  updated?: number;
  unchanged?: number;
  provider?: string | null;
  account_label?: string | null;
  account_index?: number | null;
  accounts_total?: number | null;
  last_error?: string | null;
}

export interface StatsQuery {
  provider?: string | null;
  account_id?: string | null;
  tag?: string | null;
  project_id?: string | null;
  date_from?: string | null;
  date_to?: string | null;
}

export interface AccountFilterOption {
  provider: string;
  account_id: string | null;
  account_label: string;
  chat_count: number;
}

export interface DailyActivityPoint {
  date: string;
  chats: number;
  messages: number;
  chars: number;
}

export interface MonthlyProviderPoint {
  month: string;
  provider: string;
  chats: number;
  messages: number;
  chars: number;
}

export interface MonthlyModelPoint {
  month: string;
  model: string;
  chats: number;
  messages: number;
}

export interface HourWeekdayCell {
  weekday: number; // 0 = Mon .. 6 = Sun
  hour: number;    // 0..23
  messages: number;
  chats: number;
}

export interface DailyCostPoint {
  date: string;
  chats: number;
  direct_usd: number;
  cached_usd: number;
  context_usd: number;
}

export interface MonthlyCostPoint {
  month: string;
  chats: number;
  direct_usd: number;
  cached_usd: number;
  context_usd: number;
}

export interface CodeLanguageStat {
  language: string;
  blocks: number;
  chats: number;
  chars: number;
}

export interface AccountStat {
  provider: string;
  account_id: string | null;
  account_label: string;
  chats: number;
  messages: number;
  chars: number;
  attachments: number;
  widgets: number;
  cost_direct_usd: number;
  cost_cached_usd: number;
  cost_context_usd: number;
}

export interface ProjectStat {
  project_id: string;
  name: string;
  kind: string;
  status: string;
  chats: number;
  messages: number;
  chars: number;
  cost_direct_usd: number;
  cost_cached_usd: number;
  cost_context_usd: number;
  first_activity_at: number | null;
  last_activity_at: number | null;
}

export interface LabelCountStat {
  label: string;
  count: number;
}

export interface PassportOverviewStats {
  total_passports: number;
  one_off_chats: number;
  project_linked_chats: number;
  inbox_chats: number;
  chats_with_continuations: number;
  total_continuations: number;
  top_domains: LabelCountStat[];
  top_artifacts: LabelCountStat[];
}

export interface PromptStats {
  avg_user_chars: number;
  median_user_chars: number;
  avg_assistant_chars: number;
  median_assistant_chars: number;
  response_expansion_ratio: number;
  short_prompts: number;
  medium_prompts: number;
  long_prompts: number;
  huge_prompts: number;
}

export interface DurationStats {
  avg_duration_secs: number;
  median_duration_secs: number;
  max_duration_secs: number;
  multi_day_chats: number;
  total_span_hours: number;
}

export interface ArchiveHealthStats {
  chats_with_embeddings: number;
  total_embedding_chunks: number;
  chats_with_passports: number;
  chats_with_ai_summaries: number;
  chats_with_model: number;
  chats_with_timestamps: number;
}

export interface StyleMarkerStats {
  total_user_messages: number;
  polite_messages: number;
  error_fix_messages: number;
  why_messages: number;
  brevity_messages: number;
  shout_caps_messages: number;
  user_code_messages: number;
  latex_messages: number;
  table_messages: number;
}

export interface RhythmSummary {
  peak_hour: number | null;
  peak_hour_messages: number;
  night_messages: number;
  morning_messages: number;
  day_messages: number;
  evening_messages: number;
  weekday_messages: number;
  weekend_messages: number;
  night_share_pct: number;
  weekend_share_pct: number;
}

export interface BurstWeekStat {
  week: string;
  messages: number;
  chats: number;
}

export interface PaceStats {
  avg_gap_secs: number;
  median_gap_secs: number;
  blitz_gaps: number;
  normal_gaps: number;
  deep_gaps: number;
  top_burst_weeks: BurstWeekStat[];
}

export interface KeywordStat {
  word: string;
  count: number;
  chats: number;
  trend: "rising" | "steady" | "fading" | string;
}

export interface WhatIfCostItem {
  label: string;
  provider: string;
  model: string;
  input_per_1m: number;
  output_per_1m: number;
  direct_usd: number;
  cached_usd: number;
  context_usd: number;
}

export interface ModelBattleStat {
  model: string;
  provider: string;
  chats: number;
  avg_reply_chars: number;
  code_density: number;
  thinking_share_pct: number;
  regen_ratio: number;
  avg_cost_cached_usd: number;
}

export interface ReentryChatItem {
  chat_id: string;
  title: string;
  custom_title: string | null;
  provider: string;
  max_gap_days: number;
  gaps_over_7d: number;
  message_count: number;
}

export interface ScatterPoint {
  chat_id: string;
  title: string;
  provider: string;
  message_count: number;
  cost_direct_usd: number;
  cost_cached_usd: number;
  cost_context_usd: number;
  avg_user_chars: number;
  avg_assistant_chars: number;
  code_density: number;
}

export interface ProviderPairStat {
  provider_a: string;
  provider_b: string;
  edges: number;
}

export interface GraphInsights {
  connected_components: number;
  largest_component_size: number;
  isolated_clusters: number;
  cross_provider_edges: number;
  provider_pairs: ProviderPairStat[];
  top_bridge_chats: GraphHubItem[];
}

export interface MonthDeltaStats {
  current_month: string;
  previous_month: string;
  chats_cur: number;
  chats_prev: number;
  cost_cur_cached_usd: number;
  cost_prev_cached_usd: number;
  avg_cost_cur_usd: number;
  avg_cost_prev_usd: number;
}

export interface ExactUsageStats {
  chats_with_exact_tokens: number;
  messages_with_exact_tokens: number;
  input_tokens: number;
  output_tokens: number;
  cache_read_tokens: number;
}

export interface WrappedSummary {
  archetype_id: string;
  archetype_title: string;
  archetype_desc: string;
  book_pages: number;
  war_and_peace_x: number;
  top_project_name: string | null;
  top_language: string | null;
  peak_hour: number | null;
  night_share_pct: number;
  favorite_provider: string | null;
  favorite_model: string | null;
}

export interface ProviderStat {
  provider: string;
  chats: number;
  messages: number;
  chars: number;
  attachments: number;
  widgets: number;
  input_tokens?: number;
  output_tokens?: number;
  context_input_tokens?: number;
  cost_direct_usd?: number;
  cost_cached_usd?: number;
  cost_context_usd?: number;
}

export interface ModelStat {
  model: string;
  provider: string;
  chats: number;
  messages: number;
  chars: number;
  thinking_messages: number;
  thinking_chars: number;
  assistant_chars: number;
  input_tokens?: number;
  output_tokens?: number;
  context_input_tokens?: number;
  cost_direct_usd?: number;
  cost_cached_usd?: number;
  cost_context_usd?: number;
  pricing_tier?: string;
  pricing_is_fallback?: boolean;
  thinking_share_pct?: number;
}

export interface LengthBucket {
  label: string;
  min_msgs: number;
  max_msgs: number | null;
  chats: number;
}

export interface TopChatItem {
  chat_id: string;
  title: string;
  custom_title: string | null;
  provider: string;
  model: string | null;
  updated_at: string;
  message_count: number;
  total_chars: number;
  branch_messages: number;
  attachment_count: number;
  widget_count: number;
  input_tokens?: number;
  output_tokens?: number;
  context_input_tokens?: number;
  cost_direct_usd?: number;
  cost_cached_usd?: number;
  cost_context_usd?: number;
  pricing_tier?: string;
  pricing_is_fallback?: boolean;
  duration_secs?: number;
}

export interface TagStat {
  tag: string;
  chats: number;
  total_messages: number;
  avg_messages: number;
}

export interface GraphHubItem {
  chat_id: string;
  title: string;
  custom_title: string | null;
  provider: string;
  degree: number;
  semantic_degree: number;
  manual_degree: number;
  tag_degree: number;
}

export interface GraphOverviewStats {
  total_edges: number;
  semantic_edges: number;
  manual_edges: number;
  tag_edges: number;
  connected_chats: number;
  isolated_chats: number;
  top_hubs: GraphHubItem[];
}

export interface OverviewStats {
  total_chats: number;
  total_messages: number;
  user_messages: number;
  assistant_messages: number;
  total_chars: number;
  user_chars: number;
  assistant_chars: number;
  total_thinking_chars: number;
  thinking_messages: number;
  estimated_tokens: number;
  naive_estimated_tokens?: number;
  cyrillic_share_pct?: number;
  regeneration_ratio?: number;
  median_chat_messages?: number;
  median_chat_cost_direct_usd?: number;
  median_chat_cost_cached_usd?: number;
  median_chat_cost_context_usd?: number;
  most_expensive_day?: DailyCostPoint | null;
  input_tokens?: number;
  output_tokens?: number;
  thinking_tokens?: number;
  context_input_tokens?: number;
  estimated_cost_direct_usd?: number;
  estimated_cost_cached_usd?: number;
  estimated_cost_context_usd?: number;
  avg_cost_per_chat_direct_usd?: number;
  avg_cost_per_chat_cached_usd?: number;
  avg_cost_per_chat_context_usd?: number;
  chats_with_known_model_pricing?: number;
  chats_with_fallback_pricing?: number;
  total_attachments: number;
  total_widgets: number;
  branched_chats: number;
  non_active_branch_messages: number;
  pinned_chats: number;
  annotated_chats: number;
  chats_with_notes: number;
  chats_with_custom_title: number;
  chats_with_tags: number;
  chats_with_code: number;
  current_streak_days: number;
  longest_streak_days: number;
  active_days_count: number;
  most_productive_day: DailyActivityPoint | null;
}

export interface ArchiveStats {
  overview: OverviewStats;
  daily_activity: DailyActivityPoint[];
  monthly_by_provider: MonthlyProviderPoint[];
  monthly_by_model: MonthlyModelPoint[];
  monthly_cost?: MonthlyCostPoint[];
  hourly_weekday_matrix: HourWeekdayCell[];
  providers: ProviderStat[];
  models: ModelStat[];
  length_buckets: LengthBucket[];
  top_chats_by_messages: TopChatItem[];
  top_chats_by_chars: TopChatItem[];
  top_chats_by_cost?: TopChatItem[];
  top_chats_by_duration?: TopChatItem[];
  top_chats_by_branches: TopChatItem[];
  top_chats_by_media: TopChatItem[];
  top_code_languages?: CodeLanguageStat[];
  accounts?: AccountStat[];
  project_stats?: ProjectStat[];
  passport_stats?: PassportOverviewStats;
  prompt_stats?: PromptStats;
  duration_stats?: DurationStats;
  archive_health?: ArchiveHealthStats;
  style_markers?: StyleMarkerStats;
  rhythm_summary?: RhythmSummary;
  pace_stats?: PaceStats;
  top_keywords?: KeywordStat[];
  what_if_costs?: WhatIfCostItem[];
  model_battle?: ModelBattleStat[];
  heavy_context_chats?: TopChatItem[];
  top_chats_by_density?: TopChatItem[];
  on_this_day?: TopChatItem[];
  forgotten_gems?: TopChatItem[];
  reentry_chats?: ReentryChatItem[];
  scatter_points?: ScatterPoint[];
  graph_insights?: GraphInsights;
  month_delta?: MonthDeltaStats | null;
  exact_usage?: ExactUsageStats;
  wrapped?: WrappedSummary;
  top_tags: TagStat[];
  graph_stats: GraphOverviewStats;
  available_providers: string[];
  available_accounts?: AccountFilterOption[];
  available_tags: string[];
}

export type AiProviderKind = "open_ai_compatible" | "anthropic" | "gemini";

export interface AiProviderProfile {
  id: string;
  name: string;
  kind: AiProviderKind;
  base_url: string;
  api_key?: string | null;
  /** Models of this provider the user picked for Connectome. */
  models: string[];
  /** One of `models`, or empty. */
  default_model: string;
}

export interface ModelChoice {
  profile_id: string;
  model: string;
}

export type EmbeddingConfig =
  | { mode: "off" }
  | { mode: "http"; profile_id: string; model: string };

export interface AiRoleAssignments {
  chat_profile_id?: string | null;
  chat_model?: string | null;
  fast_profile_id?: string | null;
  fast_model?: string | null;
  embeddings: EmbeddingConfig;
}

export interface CliAccountProfile {
  id: string;
  label: string;
}

export interface CliAgentsConfig {
  max_tool_rounds: number;
  max_calls_per_round: number;
  max_tool_result_chars: number;
  max_tool_trace_chars: number;
  max_history_chars: number;
  timeout_secs: number;
  stop_on_repeat: boolean;
  effort?: string | null;
  custom_instructions: string;
  default_use_archive: boolean;
  default_allow_write: boolean;
  accounts?: Partial<Record<CliAgentId, CliAccountProfile[]>>;
  active_accounts?: Partial<Record<CliAgentId, string>>;
  default_models?: Partial<Record<CliAgentId, string>>;
}

export interface AiConfig {
  profiles: AiProviderProfile[];
  roles: AiRoleAssignments;
  auto_process_after_sync?: boolean;
  cli_agents?: CliAgentsConfig;
}

export type McpTransport =
  | {
      type: "stdio";
      command: string;
      args: string[];
      env: Record<string, string>;
      cwd?: string | null;
    }
  | { type: "http"; url: string; headers: Record<string, string> };

export interface McpServerConfig {
  id: string;
  enabled: boolean;
  transport: McpTransport;
  enabled_tools: string[];
  expose_to_agent: boolean;
  timeout_sec: number;
}

export interface McpGatewayConfig {
  servers: McpServerConfig[];
}

export interface McpGatewayView {
  active: boolean;
  can_edit_stdio: boolean;
  config: McpGatewayConfig;
}

export interface McpToolInfo {
  name: string;
  description: string;
  read_only_hint: boolean;
}

export interface AiChatMessage {
  role: "system" | "user" | "assistant";
  content: string;
}

export type AskScope =
  | { type: "all" }
  | {
      type: "filtered";
      provider?: string | null;
      account_id?: string | null;
      project_id?: string | null;
      tags?: string[];
      date_from?: string | null;
      date_to?: string | null;
    }
  | { type: "around_chat"; chat_id: string };

export interface AskRequest {
  question: string;
  chat_id?: string | null;
  persist?: boolean;
  scope?: AskScope;
  history?: AiChatMessage[];
  only_user_messages?: boolean;
  max_context_chats?: number;
  /** Answers instead of the main model from the settings. */
  model?: ModelChoice | null;
}

export interface VerifiedCitation {
  chat_id: string;
  node_id: string | null;
  title: string;
  updated_at: string;
  snippet: string;
}

export interface AskResponse {
  answer: string;
  model: string;
  citations: VerifiedCitation[];
  used_chat_ids: string[];
  saved_chat_id?: string | null;
}

export interface SynthesizeRequest {
  prompt: string;
  chat_id?: string | null;
  persist?: boolean;
  scope?: AskScope;
  query_hint?: string | null;
  max_chats?: number;
  /** Answers instead of the main model from the settings. */
  model?: ModelChoice | null;
}

export interface BatchTagPreviewRequest {
  topic: string;
  target_tag: string;
  max_candidates?: number;
  /** Answers instead of the main model from the settings. */
  model?: ModelChoice | null;
}

export interface BatchTagCandidate {
  chat_id: string;
  title: string;
  existing_tags: string[];
  matched: boolean;
  confidence: string;
  reason: string;
}

export interface BatchTagApplyRequest {
  chat_ids: string[];
  tag: string;
}

export type ChatActionKind =
  | "summarize_to_notes"
  | "suggest_tags"
  | "suggest_title"
  | "suggest_links";

export interface ChatActionRequest {
  chat_id: string;
  action: ChatActionKind;
  apply?: boolean;
}

export interface SuggestedLink {
  target_chat_id: string;
  target_title: string;
  label: string;
}

export interface ChatActionResponse {
  chat_id: string;
  action: ChatActionKind;
  result_text: string;
  suggested_tags: string[];
  suggested_title: string | null;
  suggested_links: SuggestedLink[];
  applied: boolean;
}

export interface ContinueChatRequest {
  chat_id: string;
  target_node_id?: string | null;
  user_message: string;
  new_title?: string | null;
  /** Answers instead of the main model from the settings. */
  model?: ModelChoice | null;
}

export interface ContinueChatResponse {
  chat_id: string;
  forked_from: string | null;
  user_node_id: string;
  assistant_node_id: string;
  assistant_content: string;
  model: string;
  thinking?: string | null;
  metadata?: Record<string, unknown> | null;
}

export type CliAgentId = "antigravity" | "codex" | "claude_code" | "opencode";

export interface CliAccountStatus {
  /** `null` for the system default account. */
  id: string | null;
  label: string;
  is_default: boolean;
  active: boolean;
  logged_in: boolean;
  /** Best-effort identity parsed from the CLI's own status stdout. */
  identity: string | null;
  login_command: string;
}

export interface CliAgentStatus {
  id: CliAgentId;
  label: string;
  installed: boolean;
  version: string | null;
  logged_in: boolean;
  identity: string | null;
  /** Empty when the agent has no way to list its models. */
  models: string[];
  /** Whether `use_mcp` works with this agent. */
  supports_mcp: boolean;
  /** Whether isolated account profiles (env-var config dirs) are supported. */
  supports_multi_account: boolean;
  /** Active profile id, or `null` for the system default account. */
  active_account_id: string | null;
  accounts: CliAccountStatus[];
  install_command: string;
  login_command: string;
}

export interface CliAgentsView {
  /** Installing and signing in are available (desktop app only). */
  can_manage: boolean;
  can_install: boolean;
  agents: CliAgentStatus[];
}

export interface CliChatRequest {
  agent: CliAgentId;
  message: string;
  model?: string | null;
  account_id?: string | null;
  chat_id?: string | null;
  target_node_id?: string | null;
  /** Offer the external MCP tools exposed to agents for this message. */
  use_mcp?: boolean;
  /** Offer Connectome archive read tools via the universal stdin/stdout tool protocol. */
  use_archive?: boolean;
  /** Also allow archive write tools (tags, notes, links, projects). Effective only with `use_archive`. */
  allow_write?: boolean;
  /** Optional project scope: restrict tools to this project's chats and attach the chat to it. */
  project_id?: string | null;
}

export interface EmbeddingStatus {
  model_name: string;
  embedded_chats: number;
  total_chats: number;
  embedded_chunks: number;
}

export interface AgentRequest {
  message: string;
  chat_id?: string | null;
  persist?: boolean;
  scope?: AskScope;
  history?: AiChatMessage[];
  only_user_messages?: boolean;
  /** Answers instead of the main model from the settings. */
  model?: ModelChoice | null;
}

export type AgentResultKind =
  | "answer"
  | "batch_tag_preview"
  | "annotation_updated";

export interface AgentResponse {
  kind: AgentResultKind;
  answer: string;
  model: string;
  citations: VerifiedCitation[];
  used_chat_ids: string[];
  tool_steps: string[];
  saved_chat_id?: string | null;
  batch_tag_topic?: string | null;
  batch_tag_name?: string | null;
  batch_tag_candidates: BatchTagCandidate[];
}

export interface ChatGptAuthStatus {
  authenticated: boolean;
  has_access_token: boolean;
  email?: string | null;
  label?: string | null;
  source: string | null;
  updated_at: string | null;
}

export interface ImportChatGptJsonResult {
  imported: number;
  skipped: number;
  media_imported?: number;
}

export interface DeepSeekAuthStatus {
  authenticated: boolean;
  has_bearer_token: boolean;
  email?: string | null;
  label?: string | null;
  source: string | null;
  updated_at: string | null;
}

export interface PerplexityAuthStatus {
  authenticated: boolean;
  email?: string | null;
  label?: string | null;
  source: string | null;
  updated_at: string | null;
}

export interface CdpLoginStatus {
  provider: string;
  state: "idle" | "running" | "success" | "error";
  message: string | null;
  email: string | null;
  updated_at: string | null;
}

export interface ProviderSyncSource {
  id: string;
  label: string;
}

export interface ProviderDescriptor {
  id: string;
  label: string;
  color: string;
  supports_sync: boolean;
  supports_webview_login: boolean;
  supports_manual_auth: boolean;
  supports_json_import: boolean;
  supports_multi_account: boolean;
  coming_soon: boolean;
  sync_sources: ProviderSyncSource[];
}

export interface ServiceAccountSummary {
  id: string;
  provider: string;
  label: string;
  source: string;
  authenticated: boolean;
  has_myactivity: boolean;
  updated_at?: string | null;
}

export interface ProvidersSnapshot {
  providers: ProviderDescriptor[];
  accounts: ServiceAccountSummary[];
}

export interface AccountHealthStatus {
  id: string;
  provider: string;
  label: string;
  status: "ok" | "expired" | "captcha" | "error";
  message: string;
  source: string;
  has_myactivity: boolean;
  updated_at?: string | null;
  needs_reauth: boolean;
}

export interface Project {
  id: string;
  name: string;
  kind?: ProjectKind;
  summary: string;
  status: ProjectStatus;
  anchors: string[];
  domains: string[];
  is_manual: boolean;
  first_activity_at: number | null;
  last_activity_at: number | null;
  created_at: number;
  updated_at: number;
}

export interface ProjectSummary extends Project {
  chat_count: number;
  manual_chat_count: number;
}

export interface CreateProjectInput {
  id?: string | null;
  name: string;
  kind?: ProjectKind;
  summary?: string;
  status?: ProjectStatus;
  anchors?: string[];
  domains?: string[];
  is_manual?: boolean;
}

export interface UpdateProjectInput {
  name?: string | null;
  kind?: ProjectKind | null;
  summary?: string | null;
  status?: ProjectStatus | null;
  anchors?: string[] | null;
  domains?: string[] | null;
  is_manual?: boolean | null;
}

export interface ChatPassport {
  chat_id: string;
  content_hash: string;
  passport_version?: number;
  intent: string;
  project_hint: string | null;
  artifacts: string[];
  domains: string[];
  continuations: string[];
  facets?: ChatPassportFacet[];
  is_one_off: boolean;
  updated_at: number;
}

export interface ChatProjectLink {
  chat_id: string;
  project_id: string;
  role?: ProjectLinkRole;
  context_note?: string | null;
  confidence: number;
  is_manual: boolean;
  source: ProjectLinkSource;
  updated_at: number;
}

export interface ProjectChatItem {
  chat_id: string;
  title: string;
  custom_title: string | null;
  provider: string;
  created_at: string;
  updated_at: string;
  message_count: number;
  role?: ProjectLinkRole;
  context_note?: string | null;
  confidence: number;
  is_manual: boolean;
  source: ProjectLinkSource;
  intent: string | null;
  artifacts: string[];
}

export interface ChatProjectContextLink {
  project_id: string;
  project_name: string;
  project_kind: ProjectKind;
  project_status: ProjectStatus;
  role: ProjectLinkRole;
  context_note?: string | null;
  confidence: number;
  is_manual: boolean;
  source: ProjectLinkSource;
}

export interface ChatProjectContext {
  chat_id: string;
  passport: ChatPassport | null;
  links: ChatProjectContextLink[];
}

export interface InboxChatItem {
  chat_id: string;
  title: string;
  custom_title: string | null;
  provider: string;
  updated_at: string;
  message_count: number;
  intent: string | null;
  project_hint: string | null;
  artifacts: string[];
  domains: string[];
  facets?: ChatPassportFacet[];
}

export interface ProjectDetailResponse {
  project: ProjectSummary;
  chats: ProjectChatItem[];
}

export interface ExtractPassportsProgress {
  processed: number;
  total: number;
}

export interface ExtractPassportsReport {
  processed: number;
  skipped: number;
  errors: number;
  total_pending: number;
}

export interface SynthesizeProjectsRequest {
  batch_size?: number;
}

export interface ProposedNewProject {
  temp_id: string;
  name: string;
  summary: string;
  status: ProjectStatus;
  anchors: string[];
  domains: string[];
}

export interface ProposedProjectUpdate {
  project_id: string;
  name?: string | null;
  summary?: string | null;
  add_anchors: string[];
  add_domains: string[];
}

export interface ProposedChatAssignment {
  chat_id: string;
  project_ref: string;
  confidence: number;
  reason?: string | null;
}

export interface ProposedProjectMerge {
  source_project_id: string;
  target_project_id: string;
  reason?: string | null;
}

export interface ProjectSynthesisPreview {
  new_projects: ProposedNewProject[];
  project_updates: ProposedProjectUpdate[];
  chat_assignments: ProposedChatAssignment[];
  merge_suggestions: ProposedProjectMerge[];
  one_off_chat_ids: string[];
  model: string;
}

export interface ApplySynthesisRequest {
  plan: ProjectSynthesisPreview;
  apply_merges?: boolean;
}

export interface ApplySynthesisReport {
  created_projects: Project[];
  updated_projects: number;
  assigned_chats: number;
  skipped_manual_chats: number;
  skipped_manual_projects: number;
  marked_one_off: number;
  merged_projects: number;
  removed_project_ids?: string[];
  warnings?: string[];
}

export type RouteDecision =
  | "auto_assigned"
  | "llm_matched"
  | "inbox"
  | "one_off"
  | "preserved_manual";

export interface RouteChatResult {
  chat_id: string;
  assigned_project_id: string | null;
  confidence: number;
  decision: RouteDecision;
  reason: string;
}

export interface MapRouteGeometry {
  points: [number, number][];
  distance_m: number;
  duration_s: number;
}

export interface GeneratedMusicMeta {
  title: string;
  subtitle?: string | null;
  filename?: string | null;
  mime_type?: string | null;
  attachment_id?: string | null;
  download_url?: string | null;
}

export interface GeneratedVideoMeta {
  title: string;
  filename?: string | null;
  mime_type?: string | null;
  attachment_id?: string | null;
  download_url?: string | null;
}

export type CloudSyncDirection = "both" | "up" | "down" | "off";

export interface CloudFolderSelection {
  id: string;
  path: string;
}

export interface RemoteCloudFolder {
  id: string;
  name: string;
}

export interface CloudSyncConfig {
  provider: string;
  direction: CloudSyncDirection;
  interval_minutes: number;
  sync_on_change?: boolean;
  folders: Record<string, CloudFolderSelection>;
}

export interface CloudProviderInfo {
  id: string;
  display_name: string;
  implemented: boolean;
  coming_soon: boolean;
  account: string | null;
  root_folder_id: string | null;
  folder: CloudFolderSelection | null;
}

export interface CloudConflictNote {
  path: string;
  message: string;
  merged: boolean;
}

export interface CloudSyncSummary {
  uploaded: number;
  downloaded: number;
  merged: number;
  conflicts: number;
  deleted: number;
  skipped: number;
  errors: string[];
  conflict_notes: CloudConflictNote[];
}

export interface CloudSyncProgress {
  phase: string;
  done: number;
  total: number;
  current_path: string | null;
}

export interface CloudPersistedStatus {
  last_sync_ms: number | null;
  last_error: string | null;
  last_summary: CloudSyncSummary | null;
  file_count: number;
  conflicts: CloudConflictNote[];
  recent_log: string[];
}

export interface CloudSyncSnapshot {
  config: CloudSyncConfig;
  providers: CloudProviderInfo[];
  running: boolean;
  progress: CloudSyncProgress | null;
  status: CloudPersistedStatus;
}

export interface StartCloudSyncResponse {
  started: boolean;
  snapshot: CloudSyncSnapshot;
}

export interface CloudOAuthStartResult {
  provider: string;
  auth_url: string;
  redirect_uri: string | null;
  state: string;
}

export interface AppUpdateInfo {
  current_version: string;
  latest_version: string | null;
  update_available: boolean;
  is_prerelease: boolean;
  release_url: string;
  release_notes: string;
  apk_url: string | null;
  apk_name: string | null;
  apk_size_bytes: number | null;
  apk_sha256: string | null;
  can_install: boolean;
  install_kind: "apk" | "windows_zip" | "linux_tar" | null;
  supported: boolean;
}

export interface AppUpdateProgress {
  downloaded_bytes: number;
  total_bytes: number | null;
  percent: number | null;
}

export type DoctorIssueKind =
  | "invalid_json"
  | "invalid_path"
  | "missing_media"
  | "missing_widget"
  | "missing_vendor"
  | "hash_mismatch"
  | "content_hash_mismatch"
  | "orphaned_annotation"
  | "orphaned_passport"
  | "missing_project_ref";

export interface DoctorIssue {
  kind: DoctorIssueKind;
  path: string;
  ref_path?: string | null;
  expected_sha256?: string | null;
  actual_sha256?: string | null;
  detail: string;
}

export interface UnknownBlockSummary {
  provider: string;
  context: string;
  count: number;
  sample_keys: string[];
}

export interface ArchiveDoctorCounts {
  chats: number;
  annotations: number;
  projects: number;
  passports: number;
  media_files: number;
  vendor_files: number;
  widgets: number;
  invalid_json: number;
  invalid_paths: number;
  missing_media: number;
  missing_widgets: number;
  missing_vendor: number;
  hash_mismatches: number;
  content_hash_mismatches?: number;
  orphaned_annotations: number;
  orphaned_passports?: number;
  missing_project_refs?: number;
  unreferenced_media: number;
  unreferenced_vendor: number;
  unknown_blocks_total: number;
}

export interface ArchiveDoctorReport {
  ok: boolean;
  counts: ArchiveDoctorCounts;
  issues: DoctorIssue[];
  truncated_issues: number;
  unreferenced_media?: string[];
  unreferenced_vendor?: string[];
  unknown_blocks: UnknownBlockSummary[];
}

export interface ProjectExportResult {
  exported_chats: number;
  skipped_chats: number;
  included_media: number;
  target_path?: string;
}

export interface ProviderAccountSummary {
  id: string;
  provider: string;
  label: string;
  email?: string | null;
  has_token: boolean;
  source: string;
  is_active: boolean;
  updated_at: string;
}

export interface UpsertProviderAccountInput {
  account_id?: string;
  label?: string;
  cookie_header: string;
  token?: string;
  user_agent?: string;
  set_active?: boolean;
}

export interface AudioPulseFrame {
  bass: number;
  mid: number;
  high: number;
  level: number;
  beat: number;
  active: boolean;
}
