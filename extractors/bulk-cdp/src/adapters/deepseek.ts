import type { Page } from "playwright";
import type { ChatDocumentJson, ChatSummary, ExtractedChatPayload, MessageNodeJson } from "../types.js";
import { computeCanonicalChatHash } from "../utils/io.js";
import type { ExtractChatOptions, ListChatsOptions, ProviderAdapter } from "./adapter.js";

/**
 * DeepSeek CDP adapter (uses the live authenticated browser session at chat.deepseek.com).
 * API endpoints verified read-only against a live session:
 *   - GET /api/v0/chat_session/fetch_page?count=20
 *   - GET /api/v0/chat/history_messages?chat_session_id=<uuid>
 */
export class DeepSeekAdapter implements ProviderAdapter {
  readonly provider = "deepseek" as const;

  async listChats(page: Page, options?: ListChatsOptions): Promise<ChatSummary[]> {
    const limit = options?.limit ?? 100;
    const raw = await page.evaluate(async (maxCount: number) => {
      let token: string | null = null;
      try {
        const stored = localStorage.getItem("userToken");
        token = stored ? JSON.parse(stored).value ?? null : null;
      } catch {
        token = null;
      }
      const headers: Record<string, string> = token ? { Authorization: `Bearer ${token}` } : {};
      const collected: Array<{
        id: string;
        title?: string;
        updated_at?: number;
      }> = [];
      let beforeId: string | null = null;

      for (let pageIdx = 0; pageIdx < 20 && collected.length < maxCount; pageIdx++) {
        const url: string = beforeId
          ? `/api/v0/chat_session/fetch_page?count=20&before_id=${encodeURIComponent(beforeId)}`
          : `/api/v0/chat_session/fetch_page?count=20`;
        const resp: Response = await fetch(url, { headers, credentials: "include" });
        if (!resp.ok) {
          throw new Error(`DeepSeek fetch_page HTTP ${resp.status}`);
        }
        const json: { data?: { biz_data?: { chat_sessions?: Array<{ id?: string; title?: string; updated_at?: number }>; has_more?: boolean } } } = await resp.json();
        const biz = json?.data?.biz_data;
        const items = Array.isArray(biz?.chat_sessions) ? biz.chat_sessions : [];
        if (items.length === 0) break;
        for (const it of items) {
          if (it?.id) {
            collected.push({ id: String(it.id), title: it.title, updated_at: it.updated_at });
          }
        }
        beforeId = String(items[items.length - 1]?.id ?? "");
        if (!biz?.has_more || !beforeId) break;
      }
      return collected.slice(0, maxCount);
    }, limit);

    return raw.map((item) => ({
      externalId: item.id,
      title: item.title?.trim() || "DeepSeek Chat",
      sourceUrl: `https://chat.deepseek.com/a/chat/s/${item.id}`,
      updatedAt:
        typeof item.updated_at === "number" && item.updated_at > 0
          ? new Date(item.updated_at * 1000).toISOString()
          : new Date().toISOString(),
    }));
  }

  async extractChat(
    page: Page,
    summary: ChatSummary,
    _options?: ExtractChatOptions,
  ): Promise<ExtractedChatPayload> {
    const rawJson = await page.evaluate(async (chatId: string) => {
      let token: string | null = null;
      try {
        const stored = localStorage.getItem("userToken");
        token = stored ? JSON.parse(stored).value ?? null : null;
      } catch {
        token = null;
      }
      const headers: Record<string, string> = token ? { Authorization: `Bearer ${token}` } : {};
      const resp = await fetch(
        `/api/v0/chat/history_messages?chat_session_id=${encodeURIComponent(chatId)}`,
        { headers, credentials: "include" },
      );
      if (!resp.ok) {
        throw new Error(`DeepSeek history_messages HTTP ${resp.status}`);
      }
      return resp.json();
    }, summary.externalId);

    const biz = (rawJson as { data?: { biz_data?: { chat_session?: { inserted_at?: number; updated_at?: number; model_type?: string }; chat_messages?: Array<{ message_id?: number; parent_id?: number | null; role?: string; model?: string; inserted_at?: number; fragments?: Array<{ type?: string; content?: string }> }> } } })?.data?.biz_data;
    const msgs = Array.isArray(biz?.chat_messages) ? biz.chat_messages : [];
    const nodes: Record<string, MessageNodeJson> = {};
    const rootIds: string[] = [];
    let lastId: string | null = null;
    for (const m of msgs) {
      const id = `ds_${m.message_id ?? Object.keys(nodes).length}`;
      const parentId = m.parent_id != null ? `ds_${m.parent_id}` : null;
      const frags = Array.isArray(m.fragments) ? m.fragments : [];
      const thinkingParts: string[] = [];
      const contentParts: string[] = [];
      for (const f of frags) {
        const ft = (f.type ?? "").toUpperCase();
        if (ft === "THINK" && f.content) thinkingParts.push(f.content);
        else if (f.content) contentParts.push(f.content);
      }
      if (!parentId) rootIds.push(id);
      nodes[id] = {
        id,
        parent_id: parentId,
        children_ids: [],
        role: (m.role ?? "").toUpperCase() === "USER" ? "user" : "assistant",
        timestamp: typeof m.inserted_at === "number" ? new Date(m.inserted_at * 1000).toISOString() : null,
        thinking: thinkingParts.length ? thinkingParts.join("\n\n") : null,
        content_md: contentParts.join("\n\n"),
        attachments: [],
        widgets: [],
      };
      lastId = id;
    }
    const createdAt = typeof biz?.chat_session?.inserted_at === "number"
      ? new Date(biz.chat_session.inserted_at * 1000).toISOString()
      : summary.updatedAt;
    const baseChat: Omit<ChatDocumentJson, "content_hash"> = {
      schema_version: 1,
      id: `deepseek_${summary.externalId}`,
      external_id: summary.externalId,
      provider: "deepseek",
      title: summary.title,
      model: biz?.chat_session?.model_type ?? null,
      created_at: createdAt,
      updated_at: summary.updatedAt,
      source_url: summary.sourceUrl ?? null,
      root_ids: rootIds,
      active_leaf_id: lastId,
      nodes,
      metadata: { source_format: "deepseek_history_messages" },
    };
    const nowIso = new Date().toISOString();
    return {
      chat: { ...baseChat, content_hash: computeCanonicalChatHash(baseChat) },
      assets: [],
      widgets: [],
      rawCaptures: [
        {
          rpcId: "history_messages",
          url: `https://chat.deepseek.com/api/v0/chat/history_messages?chat_session_id=${summary.externalId}`,
          capturedAt: nowIso,
          rawText: JSON.stringify(rawJson),
          parsedFrames: [],
        },
      ],
      domFallbackSnapshot: {
        capturedAt: nowIso,
        url: summary.sourceUrl ?? "",
        canvasBlocks: [],
        svgBlocks: [],
      },
    };
  }
}
