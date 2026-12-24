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
    const raw = await page.evaluate(async (maxCount: number) => {
      const items: Array<{ slug: string; title: string; updatedAt: string }> = [];
      const seen = new Set<string>();
      for (let offset = 0; items.length < maxCount; offset += 20) {
        const resp = await fetch(`/rest/thread/list_ask_threads?limit=20&offset=${offset}`, {
          method: "POST",
          credentials: "include",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ limit: 20, offset, search_term: "" }),
        });
        if (!resp.ok) break;
        const arr: Array<{ slug?: string; uuid?: string; title?: string; last_query_datetime?: string }> = await resp.json();
        if (!Array.isArray(arr) || arr.length === 0) break;
        for (const it of arr) {
          const slug = it?.slug || it?.uuid || "";
          if (!slug || seen.has(slug)) continue;
          seen.add(slug);
          items.push({
            slug,
            title: (it.title || "").trim() || slug,
            updatedAt: it.last_query_datetime || new Date().toISOString(),
          });
          if (items.length >= maxCount) break;
        }
        if (arr.length < 20) break;
      }
      return items;
    }, limit);

    return raw.map((l) => ({
      externalId: l.slug,
      title: l.title,
      updatedAt: l.updatedAt,
      sourceUrl: `https://www.perplexity.ai/session/${l.slug}`,
    }));
  }

  async extractChat(
    page: Page,
    summary: ChatSummary,
    _options?: ExtractChatOptions,
  ): Promise<ExtractedChatPayload> {
    const rawJson = await page.evaluate(async (slug: string) => {
      const resp = await fetch(
        `/rest/thread/${encodeURIComponent(slug)}?with_parent_info=true&with_schematized_response=true&version=2.18&source=default`,
        { credentials: "include" },
      );
      if (!resp.ok) {
        throw new Error(`Perplexity /rest/thread HTTP ${resp.status}`);
      }
      return resp.json();
    }, summary.externalId);

    const parsed = rawJson as {
      entries?: Array<{
        backend_uuid?: string;
        query_str?: string;
        text?: string;
        display_model?: string;
        blocks?: Array<{
          intended_usage?: string;
          markdown_block?: { answer?: string; chunks?: string[] };
          web_result_block?: { web_results?: Array<{ name?: string; title?: string; url?: string }> };
          plan_block?: { goals?: Array<{ description?: string; text?: string } | string> };
        }>;
      }>;
    };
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
      const answerParts: string[] = [];
      const thinkingParts: string[] = [];
      const citations: Array<{ name?: string; title?: string; url?: string }> = [];
      for (const b of e.blocks ?? []) {
        if (b.markdown_block?.answer) answerParts.push(b.markdown_block.answer.trim());
        else if (b.markdown_block?.chunks?.length) answerParts.push(b.markdown_block.chunks.join("").trim());
        if (b.web_result_block?.web_results?.length) citations.push(...b.web_result_block.web_results);
        for (const g of b.plan_block?.goals ?? []) {
          const text = typeof g === "string" ? g : g.description || g.text;
          if (text?.trim()) thinkingParts.push(text.trim());
        }
      }
      if (!answerParts.length && e.text) answerParts.push(e.text.trim());
      if (answerParts.length) {
        let md = answerParts.join("\n\n");
        if (citations.length) {
          md += "\n\n---\n**Источники:**\n" + citations.map((c, idx) => `${idx + 1}. [${c.name || c.title || "Source"}](${c.url || ""})`).join("\n");
        }
        const aid = `${baseId}_a`;
        if (!lastId) rootIds.push(aid);
        nodes[aid] = {
          id: aid,
          parent_id: lastId,
          children_ids: [],
          role: "assistant",
          timestamp: null,
          thinking: thinkingParts.length ? thinkingParts.join("\n") : null,
          content_md: md,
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
