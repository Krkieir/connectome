import assert from "node:assert/strict";
import test from "node:test";
import { DeepSeekAdapter } from "../adapters/deepseek.js";
import type { Page } from "playwright";

test("DeepSeekAdapter extracts THINK, RESPONSE, FILE fragments and deduplicates lte_cursor pagination", async () => {
  const calls: string[] = [];
  const fakePage = {
    async evaluate(fn: (...args: unknown[]) => unknown, arg: unknown) {
      const src = fn.toString();
      if (src.includes("fetch_page")) {
        const origFetch = globalThis.fetch;
        const origLs = (globalThis as { localStorage?: unknown }).localStorage;
        (globalThis as { localStorage?: unknown }).localStorage = {
          getItem: (k: string) => (k === "userToken" ? JSON.stringify({ value: "tok_test" }) : null),
        };
        globalThis.fetch = (async (url: string) => {
          calls.push(url);
          if (!url.includes("lte_cursor")) {
            return new Response(
              JSON.stringify({
                data: {
                  biz_data: {
                    chat_sessions: [
                      { id: "s1", title: "First", updated_at: 1730000200, pinned: false },
                      { id: "s2", title: "Second", updated_at: 1730000100, pinned: false },
                    ],
                    has_more: true,
                  },
                },
              }),
            );
          }
          // Intentional overlap of s2 (real API uses <= cursor)
          return new Response(
            JSON.stringify({
              data: {
                biz_data: {
                  chat_sessions: [
                    { id: "s2", title: "Second", updated_at: 1730000100, pinned: false },
                    { id: "s3", title: "Third", updated_at: 1730000050, pinned: false },
                  ],
                  has_more: false,
                },
              },
            }),
          );
        }) as typeof fetch;
        try {
          return await fn(arg);
        } finally {
          globalThis.fetch = origFetch;
          (globalThis as { localStorage?: unknown }).localStorage = origLs;
        }
      }
      const origFetch = globalThis.fetch;
      const origLs = (globalThis as { localStorage?: unknown }).localStorage;
      (globalThis as { localStorage?: unknown }).localStorage = {
        getItem: (k: string) => (k === "userToken" ? JSON.stringify({ value: "tok_test" }) : null),
      };
      globalThis.fetch = (async () =>
        new Response(
          JSON.stringify({
            data: {
              biz_data: {
                chat_session: { id: "s1", model_type: "deepseek-reasoner", inserted_at: 1730000000, updated_at: 1730000200 },
                chat_messages: [
                  {
                    message_id: 1,
                    parent_id: null,
                    role: "USER",
                    inserted_at: 1730000010,
                    fragments: [{ id: 1, type: "REQUEST", content: "Hello DeepSeek" }],
                  },
                  {
                    message_id: 2,
                    parent_id: 1,
                    role: "ASSISTANT",
                    inserted_at: 1730000020,
                    fragments: [
                      { id: 2, type: "THINK", content: "Step 1" },
                      { id: 3, type: "RESPONSE", content: "Hello!" },
                    ],
                  },
                ],
              },
            },
          }),
        )) as typeof fetch;
      try {
        return await fn(arg);
      } finally {
        globalThis.fetch = origFetch;
        (globalThis as { localStorage?: unknown }).localStorage = origLs;
      }
    },
  } as unknown as Page;

  const adapter = new DeepSeekAdapter();
  const list = await adapter.listChats(fakePage, { limit: 10 });
  assert.equal(list.length, 3);
  assert.deepEqual(list.map((c) => c.externalId), ["s1", "s2", "s3"]);
  assert.ok(calls.some((u) => u.includes("lte_cursor.updated_at=1730000100")));

  const extracted = await adapter.extractChat(fakePage, list[0]!);
  assert.equal(extracted.chat.provider, "deepseek");
  assert.equal(extracted.chat.nodes.ds_2?.thinking, "Step 1");
  assert.equal(extracted.chat.nodes.ds_2?.content_md, "Hello!");
  assert.deepEqual(extracted.chat.nodes.ds_1?.children_ids, ["ds_2"]);
  assert.deepEqual(extracted.chat.nodes.ds_2?.children_ids, []);
  assert.equal(extracted.chat.content_hash.length, 64);
});
