import type { ChatDocument, ChatSummaryItem, MessageNode } from "../api/types";
import { createTranslator } from "../i18n";
import { coreDict } from "../i18n/locales/core";

const tCore = createTranslator(coreDict);

const GEMINI_CHAT_ID = /^(?:c_)?([0-9a-f]{8,64})$/i;

/** ID usable in `gemini.google.com/app/<id>`, or `null` if the chat did not come from there. */
export function geminiChatId(chat: ChatDocument): string | null {
  if (chat.provider !== "gemini") return null;
  // MyActivity entries have their own ID and may name the chat they belong to.
  const linked = (chat.metadata as { gemini_chat_id?: unknown } | null | undefined)?.gemini_chat_id;
  const id = typeof linked === "string" ? linked : chat.external_id;
  return GEMINI_CHAT_ID.exec(id)?.[1] ?? null;
}

/** The archived copy of the chat opened as `gemini.google.com/app/<id>`. */
export function archivedGeminiChat(
  chats: ChatSummaryItem[],
  openId: string | null,
): ChatSummaryItem | null {
  if (!openId) return null;
  return (
    chats.find(
      (c) => c.provider === "gemini" && GEMINI_CHAT_ID.exec(c.external_id)?.[1] === openId,
    ) ?? null
  );
}

/** Renders the active branch of a chat as text to paste into another chat. */
export function chatAsContext(chat: ChatDocument, title = chat.title): string {
  const branch: MessageNode[] = [];
  const seen = new Set<string>();
  let id = chat.active_leaf_id;
  while (id && !seen.has(id)) {
    seen.add(id);
    const node: MessageNode | undefined = chat.nodes[id];
    if (!node) break;
    branch.unshift(node);
    id = node.parent_id;
  }
  const messages = branch
    .filter((n) => (n.role === "user" || n.role === "assistant") && n.content_md.trim())
    .map((n) => `**${tCore(n.role === "user" ? "contextRoleUser" : "contextRoleAi")}:**\n${n.content_md.trim()}`);
  return `${tCore("contextHeader", { title })}\n\n${messages.join("\n\n")}\n`;
}
