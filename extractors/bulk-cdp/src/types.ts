export type ProviderId = "gemini" | "chatgpt" | "claude" | "deepseek" | "perplexity" | "other";

export type Role = "user" | "assistant" | "system" | "tool";

export type WidgetKind = "html" | "svg" | "canvas" | "other";

export interface ChatSummary {
  externalId: string;
  title: string;
  updatedAt: string;
  sourceUrl?: string;
}

export interface DownloadedAsset {
  id: string;
  sha256: string;
  filename: string;
  mimeType: string;
  sizeBytes: number;
  relativePath: string;
  bytes: Uint8Array;
}

export interface ExtractedWidget {
  id: string;
  sha256: string;
  title?: string;
  kind: WidgetKind;
  htmlContent: string;
  relativePath: string;
}

export interface UnknownBlock {
  context: string;
  raw: unknown;
}

export interface AttachmentRefJson {
  id: string;
  sha256: string;
  filename: string;
  mime_type: string;
  size_bytes: number;
  relative_path: string;
}

export interface MessageNodeJson {
  id: string;
  parent_id: string | null;
  children_ids: string[];
  role: Role;
  timestamp: string | null;
  thinking: string | null;
  content_md: string;
  attachments: AttachmentRefJson[];
  widgets: Array<{
    id: string;
    sha256: string;
    title: string | null;
    kind: WidgetKind;
    relative_path: string;
    vendor_hashes: string[];
  }>;
  metadata?: Record<string, unknown>;
}

export interface ChatDocumentJson {
  schema_version: number;
  id: string;
  external_id: string;
  provider: ProviderId;
  title: string;
  model: string | null;
  created_at: string;
  updated_at: string;
  source_url: string | null;
  content_hash: string;
  root_ids: string[];
  active_leaf_id: string | null;
  nodes: Record<string, MessageNodeJson>;
  metadata?: Record<string, unknown>;
  unknown_blocks?: UnknownBlock[];
}

export interface RawBatchExecuteCapture {
  rpcId: string;
  url: string;
  capturedAt: string;
  rawText: string;
  parsedFrames: unknown[];
}

export interface ExtractedChatPayload {
  chat: ChatDocumentJson;
  assets: DownloadedAsset[];
  widgets: ExtractedWidget[];
  rawCaptures: RawBatchExecuteCapture[];
  domFallbackSnapshot: {
    capturedAt: string;
    url: string;
    canvasBlocks: Array<{ title?: string; content: string; kind: WidgetKind }>;
    svgBlocks: Array<{ title?: string; svg: string }>;
  };
}

export interface ChatCheckpoint {
  updatedAt: string;
  contentHash: string;
  syncedAt: string;
  status: "ok" | "error";
  lastError?: string;
}

export interface SyncState {
  version: number;
  provider: ProviderId;
  lastRunAt: string | null;
  chats: Record<string, ChatCheckpoint>;
}
