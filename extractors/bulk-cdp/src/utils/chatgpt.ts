import type {
  ChatDocumentJson,
  ChatSummary,
  MessageNodeJson,
  Role,
  UnknownBlock,
} from "../types.js";
import { computeCanonicalChatHash } from "./io.js";

const CHATGPT_BASE_URL = "https://chatgpt.com";

export interface ChatGptAssetPointerRef {
  nodeId: string;
  pointer: string;
  fileId: string;
  filename?: string;
  mimeType?: string;
  width?: number;
  height?: number;
}

export interface ParsedChatGptConversation {
  chat: ChatDocumentJson;
  assetRefs: ChatGptAssetPointerRef[];
}

export interface ChatGptListResult {
  chats: ChatSummary[];
  total: number;
  hasMore: boolean;
}

interface RawConversationListItem {
  id?: string;
  title?: string | null;
  create_time?: number | string | null;
  update_time?: number | string | null;
}

interface RawConversationListResponse {
  items?: RawConversationListItem[];
  total?: number;
  limit?: number;
  offset?: number;
  has_missing_conversations?: boolean;
}

interface RawMappingNode {
  id?: string;
  parent?: string | null;
  children?: string[];
  message?: RawChatGptMessage | null;
}

interface RawChatGptMessage {
  id?: string;
  author?: {
    role?: string;
    name?: string | null;
    metadata?: Record<string, unknown>;
  };
  create_time?: number | null;
  update_time?: number | null;
  content?: {
    content_type?: string;
    parts?: unknown[];
    text?: string;
    language?: string;
    thoughts?: Array<{
      summary?: string;
      content?: string;
      chunks?: unknown[];
    }>;
    content?: string;
    title?: string;
    url?: string;
    domain?: string;
    [key: string]: unknown;
  };
  metadata?: {
    model_slug?: string;
    is_visually_hidden_from_conversation?: boolean;
    attachments?: Array<{
      id?: string;
      name?: string;
      mime_type?: string;
      size?: number;
    }>;
    [key: string]: unknown;
  };
}

interface RawChatGptConversation {
  conversation_id?: string;
  id?: string;
  title?: string | null;
  create_time?: number | null;
  update_time?: number | null;
  current_node?: string | null;
  default_model_slug?: string | null;
  mapping?: Record<string, RawMappingNode>;
}

function toIsoTimestamp(value: number | string | null | undefined, fallbackIso: string): string {
  if (typeof value === "number" && Number.isFinite(value) && value > 0) {
    return new Date(value * 1000).toISOString();
  }
  if (typeof value === "string" && value.trim().length > 0) {
    const parsed = Date.parse(value);
    if (Number.isFinite(parsed)) {
      return new Date(parsed).toISOString();
    }
  }
  return fallbackIso;
}

export function extractFileIdFromPointer(pointer: string): string | null {
  const trimmed = pointer.trim();
  const match = /^(?:file-service|sediment):\/\/(.+)$/i.exec(trimmed);
  if (match?.[1]) {
    return match[1];
  }
  if (/^file[-_][a-zA-Z0-9]+$/.test(trimmed)) {
    return trimmed;
  }
  return null;
}

export function parseChatGptConversationList(raw: unknown): ChatGptListResult {
  if (!raw || typeof raw !== "object") {
    return { chats: [], total: 0, hasMore: false };
  }
  const resp = raw as RawConversationListResponse;
  const items = Array.isArray(resp.items) ? resp.items : [];
  const now = new Date().toISOString();

  const chats: ChatSummary[] = [];
  for (const item of items) {
    if (!item?.id) continue;
    chats.push({
      externalId: item.id,
      title: (item.title ?? "").trim() || "Untitled Chat",
      updatedAt: toIsoTimestamp(item.update_time ?? item.create_time, now),
      sourceUrl: `${CHATGPT_BASE_URL}/c/${item.id}`,
    });
  }

  const total = typeof resp.total === "number" ? resp.total : chats.length;
  const offset = typeof resp.offset === "number" ? resp.offset : 0;
  const hasMore = items.length > 0 && offset + items.length < total;

  return { chats, total, hasMore };
}

function mapRole(
  rawRole: string | undefined,
  nodeId: string,
  unknownBlocks: UnknownBlock[],
): Role {
  switch (rawRole) {
    case "user":
      return "user";
    case "assistant":
      return "assistant";
    case "system":
      return "system";
    case "tool":
      return "tool";
    default:
      unknownBlocks.push({
        context: `chatgpt.node[${nodeId}].role`,
        raw: rawRole ?? null,
      });
      return "assistant";
  }
}

function wrapCodeFence(lang: string, text: string): string {
  let maxRun = 0;
  let cur = 0;
  for (let i = 0; i < text.length; i++) {
    if (text[i] === "`") {
      cur++;
      if (cur > maxRun) maxRun = cur;
    } else {
      cur = 0;
    }
  }
  const fence = "`".repeat(Math.max(3, maxRun + 1));
  return `${fence}${lang}\n${text}\n${fence}`;
}

function pushAssetPointer(
  nodeId: string,
  pointer: string,
  mimeType: string | undefined,
  assetRefs: ChatGptAssetPointerRef[],
  width?: number,
  height?: number,
): void {
  const fileId = extractFileIdFromPointer(pointer);
  if (fileId) {
    assetRefs.push({ nodeId, pointer, fileId, mimeType, width, height });
  }
}

function extractMessageContent(
  nodeId: string,
  msg: RawChatGptMessage,
  unknownBlocks: UnknownBlock[],
  assetRefs: ChatGptAssetPointerRef[],
): { contentMd: string; thinking: string | null } {
  const content = msg.content;
  if (!content || typeof content !== "object") {
    return { contentMd: "", thinking: null };
  }

  const contentType = content.content_type ?? "text";

  if (contentType === "text" || contentType === "multimodal_text") {
    const parts = Array.isArray(content.parts) ? content.parts : [];
    const chunks: string[] = [];

    for (let i = 0; i < parts.length; i++) {
      const part = parts[i];
      if (typeof part === "string") {
        if (part.length > 0) chunks.push(part);
        continue;
      }
      if (part && typeof part === "object") {
        const obj = part as Record<string, unknown>;
        const partType = typeof obj.content_type === "string" ? obj.content_type : "";
        const pointer = typeof obj.asset_pointer === "string" ? obj.asset_pointer : null;

        if (pointer) {
          pushAssetPointer(
            nodeId,
            pointer,
            typeof obj.mime_type === "string" ? obj.mime_type : undefined,
            assetRefs,
            typeof obj.width === "number" ? obj.width : undefined,
            typeof obj.height === "number" ? obj.height : undefined,
          );
          continue;
        }

        if (partType === "real_time_user_audio_video_asset_pointer") {
          const audio = obj.audio_asset_pointer as Record<string, unknown> | undefined;
          if (audio && typeof audio.asset_pointer === "string") {
            const fmt = typeof audio.format === "string" ? audio.format : "wav";
            pushAssetPointer(nodeId, audio.asset_pointer, `audio/${fmt}`, assetRefs);
          }
          const video = obj.video_container_asset_pointer as Record<string, unknown> | undefined;
          if (video && typeof video.asset_pointer === "string") {
            const fmt = typeof video.format === "string" ? video.format : "mp4";
            pushAssetPointer(nodeId, video.asset_pointer, `video/${fmt}`, assetRefs);
          }
          if (Array.isArray(obj.frames_asset_pointers)) {
            for (const frame of obj.frames_asset_pointers) {
              if (frame && typeof frame === "object") {
                const f = frame as Record<string, unknown>;
                if (typeof f.asset_pointer === "string") {
                  pushAssetPointer(
                    nodeId,
                    f.asset_pointer,
                    typeof f.mime_type === "string" ? f.mime_type : undefined,
                    assetRefs,
                  );
                }
              }
            }
          }
          continue;
        }

        if (partType === "audio_transcription") {
          if (typeof obj.text === "string" && obj.text.trim().length > 0) {
            chunks.push(obj.text);
          }
          continue;
        }

        if (typeof obj.text === "string" && obj.text.length > 0) {
          chunks.push(obj.text);
          continue;
        }

        unknownBlocks.push({
          context: `chatgpt.node[${nodeId}].parts[${i}]`,
          raw: part,
        });
      }
    }

    return { contentMd: chunks.join("\n\n").trim(), thinking: null };
  }

  if (contentType === "thoughts") {
    const thoughts = Array.isArray(content.thoughts) ? content.thoughts : [];
    const lines: string[] = [];
    for (const t of thoughts) {
      if (!t || typeof t !== "object") continue;
      const summary = typeof t.summary === "string" ? t.summary.trim() : "";
      const body = typeof t.content === "string" ? t.content.trim() : "";
      if (summary && body) {
        lines.push(`**${summary}**\n${body}`);
      } else if (body) {
        lines.push(body);
      } else if (summary) {
        lines.push(summary);
      }
    }
    return { contentMd: "", thinking: lines.join("\n\n").trim() || null };
  }

  if (contentType === "reasoning_recap") {
    const recap = typeof content.content === "string" ? content.content.trim() : "";
    return { contentMd: "", thinking: recap || null };
  }

  if (contentType === "code") {
    const lang = typeof content.language === "string" ? content.language : "";
    const text = typeof content.text === "string" ? content.text : "";
    const fenced = text.trim().length > 0 ? wrapCodeFence(lang, text) : "";
    return { contentMd: fenced, thinking: null };
  }

  if (contentType === "execution_output") {
    const text = typeof content.text === "string" ? content.text : "";
    const fenced = text.trim().length > 0 ? wrapCodeFence("text", text) : "";
    return { contentMd: fenced, thinking: null };
  }

  if (contentType === "tether_quote" || contentType === "sonic_webpage") {
    const title = typeof content.title === "string" ? content.title.trim() : "";
    const url = typeof content.url === "string" ? content.url.trim() : "";
    const text = typeof content.text === "string" ? content.text.trim() : "";
    const header = title && url ? `[${title}](${url})` : url || title;
    const body = [header, text].filter(Boolean).join("\n\n");
    return { contentMd: body, thinking: null };
  }

  if (contentType === "tether_browsing_display") {
    const result = typeof content.result === "string" ? content.result.trim() : "";
    return { contentMd: result, thinking: null };
  }

  if (contentType === "system_error" || contentType === "stderr") {
    const text = typeof content.text === "string" ? content.text.trim() : "";
    return { contentMd: text ? `> **Error:** ${text}` : "", thinking: null };
  }

  unknownBlocks.push({
    context: `chatgpt.node[${nodeId}].content_type.${contentType}`,
    raw: content,
  });

  if (typeof content.text === "string") {
    return { contentMd: content.text.trim(), thinking: null };
  }
  return { contentMd: "", thinking: null };
}

function collectChatGptCitations(msg: RawChatGptMessage): Array<Record<string, unknown>> {
  const out: Array<Record<string, unknown>> = [];
  const seen = new Set<string>();
  const meta = msg.metadata;
  if (!meta) return out;
  const push = (url: unknown, title?: unknown, snippet?: unknown) => {
    if (typeof url !== "string") return;
    const u = url.trim();
    if (!u || (!u.startsWith("http://") && !u.startsWith("https://")) || seen.has(u)) return;
    seen.add(u);
    const obj: Record<string, unknown> = { url: u };
    if (typeof title === "string" && title.trim()) obj.title = title.trim();
    if (typeof snippet === "string" && snippet.trim()) obj.snippet = snippet.trim();
    out.push(obj);
  };
  if (Array.isArray(meta.content_references)) {
    for (const r of meta.content_references as Array<Record<string, unknown>>) {
      if (Array.isArray(r?.items)) {
        for (const it of r.items as Array<Record<string, unknown>>) {
          push(it?.url, it?.title, it?.snippet);
        }
      }
      if (Array.isArray(r?.safe_urls)) {
        for (const u of r.safe_urls) push(u, r?.alt);
      }
    }
  }
  if (Array.isArray(meta.search_result_groups)) {
    for (const g of meta.search_result_groups as Array<Record<string, unknown>>) {
      if (Array.isArray(g?.entries)) {
        for (const e of g.entries as Array<Record<string, unknown>>) {
          push(e?.url, e?.title, e?.snippet);
        }
      }
    }
  }
  if (Array.isArray(meta.citations)) {
    for (const a of meta.citations as Array<{ metadata?: Record<string, unknown> }>) {
      push(a?.metadata?.url, a?.metadata?.title, a?.metadata?.text);
    }
  }
  return out;
}

function collectMetadataAttachments(
  nodeId: string,
  msg: RawChatGptMessage,
  assetRefs: ChatGptAssetPointerRef[],
): void {
  const atts = msg.metadata?.attachments;
  if (!Array.isArray(atts) || atts.length === 0) return;

  const existingForNode = new Set(
    assetRefs.filter((r) => r.nodeId === nodeId).map((r) => r.fileId),
  );

  for (const att of atts) {
    if (!att || typeof att.id !== "string" || !att.id.trim()) continue;
    const fileId = extractFileIdFromPointer(att.id) ?? att.id.trim();
    if (existingForNode.has(fileId)) continue;
    existingForNode.add(fileId);

    const rawName = typeof att.name === "string" ? att.name.trim() : "";
    const filename = rawName ? rawName.split("/").pop() || rawName : undefined;
    assetRefs.push({
      nodeId,
      pointer: att.id,
      fileId,
      filename,
      mimeType: typeof att.mime_type === "string" ? att.mime_type : undefined,
    });
  }
}

function shouldKeepNode(
  rawNode: RawMappingNode,
  parsedContent: string,
  thinking: string | null,
  hasAssets: boolean,
): boolean {
  const msg = rawNode.message;
  if (!msg) return false;
  if (msg.metadata?.is_visually_hidden_from_conversation === true) {
    return false;
  }
  // Drop empty wrapper nodes (e.g. thoughts: [], empty tether_browsing_display, empty system)
  if (!parsedContent && !thinking && !hasAssets) {
    return false;
  }
  return true;
}

export function parseChatGptConversation(
  raw: unknown,
  options: {
    externalIdFallback?: string;
    titleFallback?: string;
    sourceUrl?: string;
  } = {},
): ParsedChatGptConversation {
  const conv = (raw && typeof raw === "object" ? raw : {}) as RawChatGptConversation;
  const now = new Date().toISOString();
  const externalId = conv.conversation_id || conv.id || options.externalIdFallback || "unknown";
  const title = (conv.title ?? "").trim() || options.titleFallback || "Untitled Chat";
  const createdAt = toIsoTimestamp(conv.create_time, now);
  const updatedAt = toIsoTimestamp(conv.update_time ?? conv.create_time, createdAt);
  const sourceUrl = options.sourceUrl ?? `${CHATGPT_BASE_URL}/c/${externalId}`;

  const mapping = conv.mapping && typeof conv.mapping === "object" ? conv.mapping : {};
  const unknownBlocks: UnknownBlock[] = [];
  const assetRefs: ChatGptAssetPointerRef[] = [];

  interface IntermediateNode {
    id: string;
    rawParent: string | null;
    rawChildren: string[];
    role: Role;
    timestamp: string | null;
    thinking: string | null;
    contentMd: string;
    isIntermediateStep: boolean;
    stepLabel?: string;
    modelSlug?: string;
    metadata?: Record<string, unknown>;
  }

  const kept = new Map<string, IntermediateNode>();
  let detectedModel: string | null =
    conv.default_model_slug && conv.default_model_slug !== "auto"
      ? conv.default_model_slug
      : null;

  for (const nodeId of Object.keys(mapping).sort()) {
    const rawNode = mapping[nodeId];
    if (!rawNode || !rawNode.message) continue;

    const msg = rawNode.message;
    const beforeAssetCount = assetRefs.length;
    const { contentMd, thinking } = extractMessageContent(nodeId, msg, unknownBlocks, assetRefs);
    collectMetadataAttachments(nodeId, msg, assetRefs);
    const hasAssets = assetRefs.length > beforeAssetCount;

    if (!shouldKeepNode(rawNode, contentMd, thinking, hasAssets)) {
      // Remove any assetRefs collected from a dropped hidden/empty node
      assetRefs.length = beforeAssetCount;
      continue;
    }

    const role = mapRole(msg.author?.role, nodeId, unknownBlocks);
    const modelSlug = typeof msg.metadata?.model_slug === "string" ? msg.metadata.model_slug : undefined;
    if (!detectedModel && role === "assistant" && modelSlug && modelSlug !== "auto") {
      detectedModel = modelSlug;
    }

    const contentType = msg.content?.content_type ?? "text";
    const authorName = typeof msg.author?.name === "string" && msg.author.name ? msg.author.name : undefined;

    const metadata: Record<string, unknown> = {};
    if (modelSlug) metadata.model_slug = modelSlug;
    if (authorName) metadata.author_name = authorName;
    const citations = collectChatGptCitations(msg);
    if (citations.length > 0) metadata.citations = citations;

    const intermediateTypes = new Set([
      "thoughts",
      "reasoning_recap",
      "code",
      "execution_output",
      "system_error",
      "stderr",
    ]);
    const isIntermediateStep =
      role === "tool" || (role === "assistant" && intermediateTypes.has(contentType));
    const stepLabel =
      role === "tool"
        ? authorName
          ? `**Tool (${authorName}):**`
          : "**Tool:**"
        : contentType === "code"
          ? "**Step:**"
          : undefined;

    kept.set(nodeId, {
      id: nodeId,
      rawParent: rawNode.parent ?? null,
      rawChildren: Array.isArray(rawNode.children) ? rawNode.children : [],
      role,
      timestamp: msg.create_time ? toIsoTimestamp(msg.create_time, createdAt) : null,
      thinking,
      contentMd,
      isIntermediateStep,
      stepLabel,
      modelSlug,
      metadata: Object.keys(metadata).length > 0 ? metadata : undefined,
    });
  }

  // Fold intermediate reasoning/tool steps (thoughts, reasoning_recap, code, tool outputs)
  // into the following assistant response's `thinking` block, preserving branches.
  const findNearestKeptChildren = (parentId: string): string[] => {
    const out: string[] = [];
    const queue = [...(mapping[parentId]?.children ?? [])];
    const seen = new Set<string>();
    while (queue.length > 0) {
      const cid = queue.shift()!;
      if (seen.has(cid)) continue;
      seen.add(cid);
      if (kept.has(cid)) {
        out.push(cid);
      } else {
        for (const next of mapping[cid]?.children ?? []) {
          queue.push(next);
        }
      }
    }
    return out;
  };

  let mergedAny = true;
  while (mergedAny) {
    mergedAny = false;
    for (const [nodeId, item] of kept) {
      if (!item.isIntermediateStep) continue;
      const directChildren = findNearestKeptChildren(nodeId);
      if (directChildren.length === 1) {
        const dstId = directChildren[0]!;
        const target = kept.get(dstId);
        if (target && (target.role === "assistant" || target.isIntermediateStep)) {
          const parts: string[] = [];
          if (item.thinking) parts.push(item.thinking);
          if (item.contentMd) {
            parts.push(item.stepLabel ? `${item.stepLabel}\n${item.contentMd}` : item.contentMd);
          }
          const srcThinking = parts.join("\n\n");
          if (srcThinking) {
            target.thinking = target.thinking
              ? `${srcThinking}\n\n${target.thinking}`
              : srcThinking;
          }
          for (const ref of assetRefs) {
            if (ref.nodeId === nodeId) {
              ref.nodeId = dstId;
            }
          }
          kept.delete(nodeId);
          mergedAny = true;
          break;
        }
      }
    }
  }

  const resolveKeptAncestor = (startId: string | null | undefined): string | null => {
    const visited = new Set<string>();
    let cur = startId ?? null;
    while (cur && !visited.has(cur)) {
      visited.add(cur);
      if (kept.has(cur)) return cur;
      cur = mapping[cur]?.parent ?? null;
    }
    return null;
  };

  const nodes: Record<string, MessageNodeJson> = {};
  const rootIds: string[] = [];

  for (const nodeId of Array.from(kept.keys()).sort()) {
    const item = kept.get(nodeId)!;
    const parentId = resolveKeptAncestor(item.rawParent);
    nodes[nodeId] = {
      id: nodeId,
      parent_id: parentId,
      children_ids: [],
      role: item.role,
      timestamp: item.timestamp,
      thinking: item.thinking,
      content_md: item.contentMd,
      attachments: [],
      widgets: [],
      ...(item.metadata ? { metadata: item.metadata } : {}),
    };
    if (parentId === null) {
      rootIds.push(nodeId);
    }
  }

  // Populate children_ids preserving original mapping order where possible
  for (const nodeId of Object.keys(nodes)) {
    const node = nodes[nodeId]!;
    if (node.parent_id && nodes[node.parent_id]) {
      nodes[node.parent_id]!.children_ids.push(nodeId);
    }
  }

  // Re-order children_ids according to rawChildren traversal order if available
  for (const parentId of Object.keys(nodes)) {
    const parent = nodes[parentId]!;
    if (parent.children_ids.length <= 1) continue;
    const rawOrder = mapping[parentId]?.children ?? [];
    const orderIndex = new Map(rawOrder.map((id, idx) => [id, idx]));
    parent.children_ids.sort((a, b) => {
      const ia = orderIndex.get(a) ?? Number.MAX_SAFE_INTEGER;
      const ib = orderIndex.get(b) ?? Number.MAX_SAFE_INTEGER;
      return ia !== ib ? ia - ib : a.localeCompare(b);
    });
  }

  let activeLeafId: string | null = resolveKeptAncestor(conv.current_node);
  if (!activeLeafId) {
    const allIds = Object.keys(nodes);
    activeLeafId = allIds.length > 0 ? allIds[allIds.length - 1]! : null;
  }

  const chatWithoutHash: Omit<ChatDocumentJson, "content_hash"> = {
    schema_version: 1,
    id: `chatgpt_${externalId}`,
    external_id: externalId,
    provider: "chatgpt",
    title,
    model: detectedModel,
    created_at: createdAt,
    updated_at: updatedAt,
    source_url: sourceUrl,
    root_ids: rootIds,
    active_leaf_id: activeLeafId,
    nodes,
    ...(unknownBlocks.length > 0 ? { unknown_blocks: unknownBlocks } : {}),
  };

  const chat: ChatDocumentJson = {
    ...chatWithoutHash,
    content_hash: computeCanonicalChatHash(chatWithoutHash),
  };

  return { chat, assetRefs };
}
