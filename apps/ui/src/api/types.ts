export type Provider = "gemini" | "chatgpt" | "claude" | "deepseek" | "other";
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
  updated_at: string;
  node_id: string | null;
  snippet: string;
  score: number;
}

export interface ChatSummaryItem {
  chat_id: string;
  external_id: string;
  provider: string;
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

export interface GraphNode {
  chat_id: string;
  title: string;
  custom_title: string | null;
  provider: string;
  updated_at: string;
  message_count: number;
  tags: string[];
}

export interface GraphEdge {
  source_chat_id: string;
  target_chat_id: string;
  edge_type: "semantic" | "manual" | "tag";
  weight: number;
  label: string | null;
}

export interface GraphData {
  nodes: GraphNode[];
  edges: GraphEdge[];
}

export interface MediaItem {
  chat_id: string;
  chat_title: string;
  chat_custom_title: string | null;
  provider: string;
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
  source: string;
  has_myactivity: boolean;
  is_active: boolean;
  updated_at: string;
}

export type SyncMode = "smart" | "check_updates" | "full";
export type SyncSource = "all" | "gemini" | "myactivity";

export interface StartSyncOptions {
  fullResync?: boolean;
  mode?: SyncMode;
  sources?: SyncSource[];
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
  tag?: string | null;
  date_from?: string | null;
  date_to?: string | null;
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

export interface ProviderStat {
  provider: string;
  chats: number;
  messages: number;
  chars: number;
  attachments: number;
  widgets: number;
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
  hourly_weekday_matrix: HourWeekdayCell[];
  providers: ProviderStat[];
  models: ModelStat[];
  length_buckets: LengthBucket[];
  top_chats_by_messages: TopChatItem[];
  top_chats_by_chars: TopChatItem[];
  top_chats_by_branches: TopChatItem[];
  top_chats_by_media: TopChatItem[];
  top_tags: TagStat[];
  graph_stats: GraphOverviewStats;
  available_providers: string[];
  available_tags: string[];
}
