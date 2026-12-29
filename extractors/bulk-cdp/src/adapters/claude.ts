import type {
  ChatDocumentJson,
  MessageNodeJson,
  Role,
  UnknownBlock,
} from "../types.js";
import { computeCanonicalChatHash } from "../utils/io.js";

function mapRole(sender: unknown): Role {
  const s = typeof sender === "string" ? sender.trim().toLowerCase() : "";
  if (s === "human" || s === "user") return "user";
  if (s === "system") return "system";
  if (s === "tool") return "tool";
  return "assistant";
}

/**
 * Pure parser converting a Claude (`claude.ai`) JSON conversation payload into Connectome's
 * canonical `ChatDocumentJson` format with a `content_hash` matching `crates/core/src/parsers/claude.rs`.
 */
export function parseClaudeConversationJson(raw: Record<string, unknown>): ChatDocumentJson {
  const externalId = String(raw.uuid ?? raw.id ?? "").trim();
  if (!externalId) {
    throw new Error("Claude conversation missing uuid/id");
  }
  const title =
    typeof raw.name === "string" && raw.name.trim()
      ? raw.name.trim()
      : typeof raw.title === "string" && raw.title.trim()
        ? raw.title.trim()
        : "Claude conversation";

  const createdAt =
    typeof raw.created_at === "string" && raw.created_at.trim()
      ? raw.created_at.trim()
      : new Date().toISOString();
  const updatedAt =
    typeof raw.updated_at === "string" && raw.updated_at.trim()
      ? raw.updated_at.trim()
      : createdAt;
  const model =
    typeof raw.model === "string" && raw.model.trim() ? raw.model.trim() : null;

  const nodes: Record<string, MessageNodeJson> = {};
  const rootIds: string[] = [];
  const unknownBlocks: UnknownBlock[] = [];
  let prevId: string | null = null;

  const rawMsgs = Array.isArray(raw.chat_messages)
    ? raw.chat_messages
    : Array.isArray(raw.messages)
      ? raw.messages
      : [];

  for (let i = 0; i < rawMsgs.length; i++) {
    const entry = rawMsgs[i];
    if (!entry || typeof entry !== "object") {
      unknownBlocks.push({ context: `claude_message_${i}`, raw: entry });
      continue;
    }
    const m = entry as Record<string, unknown>;
    const nodeId =
      typeof m.uuid === "string" && m.uuid.trim()
        ? m.uuid.trim()
        : typeof m.id === "string" && m.id.trim()
          ? m.id.trim()
          : `msg_${i}`;

    const textParts: string[] = [];
    const thinkingParts: string[] = [];
    const citations: unknown[] = [];
    const toolCalls: unknown[] = [];

    if (Array.isArray(m.content)) {
      for (const block of m.content) {
        if (!block || typeof block !== "object") continue;
        const b = block as Record<string, unknown>;
        const btype = typeof b.type === "string" ? b.type.trim().toLowerCase() : "";
        if (btype === "text") {
          if (typeof b.text === "string" && b.text) textParts.push(b.text);
          if (Array.isArray(b.citations)) citations.push(...b.citations);
        } else if (btype === "thinking") {
          const t =
            typeof b.thinking === "string"
              ? b.thinking
              : typeof b.text === "string"
                ? b.text
                : "";
          if (t.trim()) thinkingParts.push(t.trim());
        } else if (btype === "tool_use") {
          toolCalls.push({
            name: typeof b.name === "string" ? b.name : "tool",
            args: b.input ?? null,
          });
        } else {
          unknownBlocks.push({
            context: `claude_block_${btype || "unknown"}`,
            raw: block,
          });
        }
      }
    }
    if (textParts.length === 0 && typeof m.text === "string" && m.text) {
      textParts.push(m.text);
    }

    const metadata: Record<string, unknown> = {};
    if (citations.length > 0) metadata.citations = citations;
    if (toolCalls.length > 0) metadata.tool_calls = toolCalls;
    if (Array.isArray(m.attachments) && m.attachments.length > 0) {
      metadata.attachments = m.attachments;
    }
    if (Array.isArray(m.files) && m.files.length > 0) {
      metadata.files = m.files;
    }

    if (prevId && nodes[prevId]) {
      nodes[prevId]!.children_ids.push(nodeId);
    } else {
      rootIds.push(nodeId);
    }

    nodes[nodeId] = {
      id: nodeId,
      parent_id: prevId,
      children_ids: [],
      role: mapRole(m.sender ?? m.role),
      timestamp: typeof m.created_at === "string" ? m.created_at : null,
      thinking: thinkingParts.length > 0 ? thinkingParts.join("\n\n") : null,
      content_md: textParts.join("\n\n"),
      attachments: [],
      widgets: [],
      ...(Object.keys(metadata).length > 0 ? { metadata } : {}),
    };
    prevId = nodeId;
  }

  const doc: ChatDocumentJson = {
    schema_version: 1,
    id: `claude_${externalId}`,
    external_id: externalId,
    provider: "claude",
    title,
    model,
    created_at: createdAt,
    updated_at: updatedAt,
    source_url: `https://claude.ai/chat/${externalId}`,
    content_hash: "",
    root_ids: rootIds,
    active_leaf_id: prevId,
    nodes,
    ...(unknownBlocks.length > 0 ? { unknown_blocks: unknownBlocks } : {}),
  };
  doc.content_hash = computeCanonicalChatHash(doc);
  return doc;
}
