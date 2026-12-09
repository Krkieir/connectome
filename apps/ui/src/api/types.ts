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

export interface GeminiSyncProgress {
  phase: string;
  current: number;
  total: number;
  chat_title: string | null;
  imported: number;
  skipped: number;
  errors: number;
  last_error?: string | null;
}
