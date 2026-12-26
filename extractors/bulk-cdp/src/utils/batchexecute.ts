import type { ChatSummary, MessageNodeJson, UnknownBlock } from "../types.js";

export interface BatchExecuteFrame {
  rpcId: string;
  payload: unknown;
  rawFrame: unknown[];
}

/**
 * Parses Google's `batchexecute` response format:
 * - Strips anti-XSSI prefix `)]}'`
 * - Handles length-prefixed chunks or newline-delimited JSON arrays
 * - Extracts `wrb.fr` RPC envelopes and parses their inner JSON payload string
 */
export function parseBatchExecuteResponse(rawText: string): BatchExecuteFrame[] {
  let text = rawText.trim();
  if (text.startsWith(")]}'")) {
    const firstNewline = text.indexOf("\n");
    text = firstNewline === -1 ? "" : text.slice(firstNewline + 1).trim();
  }
  if (!text) return [];

  const frames: BatchExecuteFrame[] = [];
  const lines = text.split("\n");

  for (const rawLine of lines) {
    const line = rawLine.trim();
    if (!line || /^\d+$/.test(line)) {
      continue;
    }
    try {
      const parsed: unknown = JSON.parse(line);
      collectWrbFrames(parsed, frames);
    } catch {
      // Ignore non-JSON framing lines
    }
  }

  return frames;
}

function collectWrbFrames(node: unknown, out: BatchExecuteFrame[]): void {
  if (!Array.isArray(node)) return;

  if (node[0] === "wrb.fr" && typeof node[1] === "string") {
    const rpcId = node[1];
    let payload: unknown = node[2];
    if (typeof node[2] === "string") {
      try {
        payload = JSON.parse(node[2]);
      } catch {
        payload = node[2];
      }
    }
    out.push({ rpcId, payload, rawFrame: node });
    return;
  }

  for (const child of node) {
    if (Array.isArray(child)) {
      collectWrbFrames(child, out);
    }
  }
}

/**
 * Best-effort extraction of Gemini chat list from `MaZiqc` payload.
 * Never throws on unexpected schema changes; returns extracted items + unknown blocks.
 */
export function extractGeminiChatList(payload: unknown): {
  chats: ChatSummary[];
  unknownBlocks: UnknownBlock[];
} {
  const chats: ChatSummary[] = [];
  const unknownBlocks: UnknownBlock[] = [];
  const seen = new Set<string>();

  function walk(node: unknown): void {
    if (!Array.isArray(node)) return;

    // Gemini chat list items typically look like: ["c_<hex>", "Title", ...]
    if (
      typeof node[0] === "string" &&
      node[0].startsWith("c_") &&
      typeof node[1] === "string" &&
      node[1].trim().length > 0
    ) {
      const externalId = node[0];
      if (!seen.has(externalId)) {
        seen.add(externalId);
        chats.push({
          externalId,
          title: node[1].trim(),
          updatedAt: extractIsoTimestamp(node) ?? new Date().toISOString(),
          sourceUrl: `https://gemini.google.com/app/${externalId}`,
        });
      }
      return;
    }

    for (const child of node) {
      if (Array.isArray(child)) walk(child);
    }
  }

  if (Array.isArray(payload)) {
    walk(payload);
  } else if (payload !== null && payload !== undefined) {
    unknownBlocks.push({ context: "MaZiqc.root", raw: payload });
  }

  return { chats, unknownBlocks };
}

/**
 * Best-effort extraction of Gemini conversation turns from `hNvQHb` payload.
 * Preserves unknown structures in `unknownBlocks` so no data is silently lost.
 */
export function extractGeminiTurns(payload: unknown): {
  nodes: Record<string, MessageNodeJson>;
  rootIds: string[];
  activeLeafId: string | null;
  unknownBlocks: UnknownBlock[];
} {
  const nodes: Record<string, MessageNodeJson> = {};
  const rootIds: string[] = [];
  const unknownBlocks: UnknownBlock[] = [];
  let prevNodeId: string | null = null;

  if (!Array.isArray(payload)) {
    if (payload !== null && payload !== undefined) {
      unknownBlocks.push({ context: "hNvQHb.root", raw: payload });
    }
    return { nodes, rootIds, activeLeafId: null, unknownBlocks };
  }

  // Locate turn array in hNvQHb positional payload: payload[0] is typically array of turns.
  // Gemini returns turns newest-first; reverse to chronological (oldest-first) order to match Rust.
  const turnsCandidate = Array.isArray(payload[0]) ? payload[0] : payload;
  const turnsChronological = [...turnsCandidate].reverse();

  for (let i = 0; i < turnsChronological.length; i++) {
    const turn = turnsChronological[i];
    if (!Array.isArray(turn)) {
      unknownBlocks.push({ context: `hNvQHb.turn[${i}]`, raw: turn });
      continue;
    }

    const turnId =
      Array.isArray(turn[0]) && typeof turn[0][1] === "string" && turn[0][1].trim()
        ? turn[0][1]
        : `u_${i}`;
    const parentRef = Array.isArray(turn[1]) ? turn[1] : null;
    const parentCandId = parentRef && typeof parentRef[2] === "string" ? parentRef[2] : null;
    const parentTurnId = parentRef && typeof parentRef[1] === "string" ? parentRef[1] : null;
    const resolvedParent: string | null =
      (parentCandId && nodes[parentCandId] ? parentCandId : null) ??
      (parentTurnId && nodes[parentTurnId] ? parentTurnId : null) ??
      prevNodeId;

    const userText = extractFirstString(turn[2]);
    const assistantBlock = Array.isArray(turn[3]) ? turn[3] : null;
    const selectedCandId =
      assistantBlock && typeof assistantBlock[3] === "string" ? assistantBlock[3] : null;
    const modelName =
      assistantBlock && typeof assistantBlock[21] === "string" ? assistantBlock[21] : null;
    const modelId =
      assistantBlock && typeof assistantBlock[31] === "string" ? assistantBlock[31] : null;
    const assistantCandidates = extractAssistantCandidates(assistantBlock);
    const turnTs = extractIsoTimestamp(turn) ?? null;

    let turnAnchor: string | null = resolvedParent;

    if (userText !== null) {
      nodes[turnId] = {
        id: turnId,
        parent_id: resolvedParent,
        children_ids: [],
        role: "user",
        timestamp: turnTs,
        thinking: null,
        content_md: userText,
        attachments: [],
        widgets: [],
      };
      const prevNode: MessageNodeJson | undefined = resolvedParent ? nodes[resolvedParent] : undefined;
      if (prevNode) {
        if (!prevNode.children_ids.includes(turnId)) prevNode.children_ids.push(turnId);
      } else {
        rootIds.push(turnId);
      }
      turnAnchor = turnId;
      prevNodeId = turnId;
    }

    if (assistantCandidates.length > 0) {
      let chosenBranchId: string | null = null;

      for (let b = 0; b < assistantCandidates.length; b++) {
        const cand = assistantCandidates[b]!;
        const assistantId: string = cand.id || `${turnId}_c${b}`;
        const meta: Record<string, unknown> = {};
        if (modelId) meta.model_id = modelId;
        if (modelName) meta.model_name = modelName;
        nodes[assistantId] = {
          id: assistantId,
          parent_id: turnAnchor,
          children_ids: [],
          role: "assistant",
          timestamp: turnTs,
          thinking: cand.thinking,
          content_md: cand.contentMd,
          attachments: [],
          widgets: [],
          ...(Object.keys(meta).length ? { metadata: meta } : {}),
        };
        const parentNode: MessageNodeJson | undefined = turnAnchor ? nodes[turnAnchor] : undefined;
        if (parentNode) {
          if (!parentNode.children_ids.includes(assistantId)) parentNode.children_ids.push(assistantId);
        } else if (b === 0) {
          rootIds.push(assistantId);
        }
        if (selectedCandId && assistantId === selectedCandId) {
          chosenBranchId = assistantId;
        }
      }
      prevNodeId = chosenBranchId ?? assistantCandidates[0]?.id ?? `${turnId}_c0`;
    } else if (userText === null) {
      unknownBlocks.push({ context: `hNvQHb.turn[${i}].unrecognized`, raw: turn });
    }
  }

  return {
    nodes,
    rootIds,
    activeLeafId: prevNodeId,
    unknownBlocks,
  };
}

function extractFirstString(val: unknown): string | null {
  if (typeof val === "string") return val;
  if (Array.isArray(val)) {
    for (const item of val) {
      const found = extractFirstString(item);
      if (found !== null && found.trim().length > 0) return found;
    }
  }
  return null;
}

function cleanGeminiMarkers(md: string): string {
  return md
    .split("\n")
    .filter((line) => {
      const t = line.trim();
      if (t.startsWith("[file-tag:") && t.endsWith("]")) return false;
      const rest = t.startsWith("http://googleusercontent.com/")
        ? t.slice("http://googleusercontent.com/".length)
        : t.startsWith("https://googleusercontent.com/")
          ? t.slice("https://googleusercontent.com/".length)
          : null;
      if (rest === null) return true;
      return !(
        rest.startsWith("image_generation_content/") ||
        rest.startsWith("image_collection/") ||
        rest.startsWith("map_content/") ||
        rest.startsWith("youtube_content/") ||
        rest.startsWith("deep_research_confirmation_content/") ||
        rest.startsWith("action_card_content/") ||
        rest.startsWith("audio_gen_chip/") ||
        rest.startsWith("generated_music_content/") ||
        rest.startsWith("generated_video_content/") ||
        rest.startsWith("image_agent_tag_") ||
        rest.startsWith("lmdx_image/") ||
        rest.startsWith("file_content/")
      );
    })
    .join("\n")
    .trim();
}

function extractThinkingText(val: unknown): string | null {
  if (typeof val === "string" && val.trim().length > 0) return val;
  if (Array.isArray(val)) {
    if (val.length > 0) {
      const first = extractFirstString(val[0]);
      if (first && first.trim().length > 0) return first;
    }
    const any = extractFirstString(val);
    if (any && any.trim().length > 0) return any;
  }
  return null;
}

function extractAssistantCandidates(
  val: unknown,
): Array<{ id: string | null; contentMd: string; thinking: string | null }> {
  const results: Array<{ id: string | null; contentMd: string; thinking: string | null }> = [];
  if (!Array.isArray(val)) return results;

  // Gemini stores candidate responses as nested arrays: [[rcid, [markdownText], ...], ...]
  const candidatesList = Array.isArray(val[0]) && Array.isArray(val[0][0]) ? val[0] : val;
  for (const cand of candidatesList) {
    if (!Array.isArray(cand)) continue;
    const rawText = extractFirstString(cand[1]) ?? extractFirstString(cand);
    if (rawText && rawText.trim().length > 0) {
      const id = typeof cand[0] === "string" && cand[0].trim() ? cand[0] : null;
      const thinking = extractThinkingText(cand[37]);
      const cleaned = cleanGeminiMarkers(rawText);
      results.push({ id, contentMd: cleaned || rawText, thinking });
    }
  }
  return results;
}

function extractIsoTimestamp(node: unknown): string | null {
  if (!Array.isArray(node)) return null;
  for (const item of node) {
    if (Array.isArray(item) && typeof item[0] === "number" && item[0] > 1_600_000_000) {
      const ms = item[0] > 1e12 ? item[0] : item[0] * 1000;
      const d = new Date(ms);
      if (!Number.isNaN(d.getTime())) return d.toISOString();
    }
  }
  return null;
}
