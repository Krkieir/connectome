import type { Page } from "playwright";
import type { ChatDocumentJson, ChatSummary, ExtractedChatPayload, MessageNodeJson } from "../types.js";
import { computeCanonicalChatHash } from "../utils/io.js";
import type { ExtractChatOptions, ListChatsOptions, ProviderAdapter } from "./adapter.js";

/**
 * Perplexity CDP adapter (uses the live authenticated browser session at www.perplexity.ai).
 * Endpoint verified read-only against a live session:
 *   - GET /rest/thread/<slug>
 * Does not attempt to bypass Cloudflare/anti-bot challenges; run inside an already signed-in Chrome tab.
 */
export class PerplexityAdapter implements ProviderAdapter {
  readonly provider = "perplexity" as const;

  async listChats(page: Page, options?: ListChatsOptions): Promise<ChatSummary[]> {
    const limit = options?.limit ?? 50;
    const links = await page.evaluate((maxCount: number) => {
      const seen = new Set<string>();
      const out: Array<{ id: string; title: string; url: string }> = [];
      const anchors = Array.from(
        document.querySelectorAll<HTMLAnchorElement>("a[href*='/search/'], a[href*='/session/']"),
      );
      for (const a of anchors) {
        const href = a.href;
        const m = href.match(/\/(?:search|session)\/([^/?#]+)/);
        const slug = m?.[1];
        if (!slug || seen.has(slug)) continue;
        seen.add(slug);
        out.push({
          id: slug,
          title: (a.textContent || "").trim() || slug,
          url: href,
        });
        if (out.length >= maxCount) break;
      }
      return out;
    }, limit);

    const nowIso = new Date().toISOString();
    return links.map((l) => ({
      externalId: l.id,
      title: l.title,
      updatedAt: nowIso,
      sourceUrl: l.url,
    }));
  }

  async extractChat(
    page: Page,
    summary: ChatSummary,
    _options?: ExtractChatOptions,
  ): Promise<ExtractedChatPayload> {
    const rawJson = await page.evaluate(async (slug: string) => {
      const resp = await fetch(`/rest/thread/${encodeURIComponent(slug)}`, {
        credentials: "include",
      });
      if (!resp.ok) {
        throw new Error(`Perplexity /rest/thread HTTP ${resp.status}`);
      }
      return resp.json();
    }, summary.externalId);

    const parsed = rawJson as { entries?: Array<{ backend_uuid?: string; query_str?: string; text?: string; display_model?: string }> };
    const entries = Array.isArray(parsed?.entries) ? parsed.entries : [];
    const nodes: Record<string, MessageNodeJson> = {};
    const rootIds: string[] = [];
    let lastId: string | null = null;
    for (let i = 0; i < entries.length; i++) {
      const e = entries[i]!;
      const baseId = e.backend_uuid || `px_${i}`;
      if (e.query_str) {
        const uid = `${baseId}_u`;
        if (!lastId) rootIds.push(uid);
        nodes[uid] = {
          id: uid,
          parent_id: lastId,
          children_ids: [],
          role: "user",
          timestamp: null,
          thinking: null,
          content_md: e.query_str,
          attachments: [],
          widgets: [],
        };
        if (lastId && nodes[lastId]) nodes[lastId]!.children_ids.push(uid);
        lastId = uid;
      }
      if (e.text) {
        const aid = `${baseId}_a`;
        if (!lastId) rootIds.push(aid);
        nodes[aid] = {
          id: aid,
          parent_id: lastId,
          children_ids: [],
          role: "assistant",
          timestamp: null,
          thinking: null,
          content_md: e.text,
          attachments: [],
          widgets: [],
        };
        if (lastId && nodes[lastId]) nodes[lastId]!.children_ids.push(aid);
        lastId = aid;
      }
    }
    const nowIso = new Date().toISOString();
    const baseChat: Omit<ChatDocumentJson, "content_hash"> = {
      schema_version: 1,
      id: `perplexity_${summary.externalId}`,
      external_id: summary.externalId,
      provider: "perplexity",
      title: summary.title,
      model: entries[0]?.display_model ?? null,
      created_at: summary.updatedAt,
      updated_at: summary.updatedAt,
      source_url: summary.sourceUrl ?? null,
      root_ids: rootIds,
      active_leaf_id: lastId,
      nodes,
      metadata: { source_format: "perplexity_rest_thread" },
    };
    return {
      chat: { ...baseChat, content_hash: computeCanonicalChatHash(baseChat) },
      assets: [],
      widgets: [],
      rawCaptures: [
        {
          rpcId: "rest_thread",
          url: `https://www.perplexity.ai/rest/thread/${summary.externalId}`,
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
