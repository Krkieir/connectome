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

test("DeepSeekAdapter handles SEARCH, TIP, FILE, elapsed_secs and picks latest leaf on branch", async () => {
  const fakePage = {
    async evaluate(fn: (...args: unknown[]) => unknown, arg: unknown) {
      const origFetch = globalThis.fetch;
      const origLs = (globalThis as { localStorage?: unknown }).localStorage;
      (globalThis as { localStorage?: unknown }).localStorage = {
        getItem: (k: string) => (k === "userToken" ? JSON.stringify({ value: "tok" }) : null),
      };
      globalThis.fetch = (async () =>
        new Response(
          JSON.stringify({
            data: {
              biz_data: {
                chat_session: { id: "s9", inserted_at: 1765000000, updated_at: 1765000100 },
                chat_messages: [
                  {
                    message_id: 1,
                    parent_id: null,
                    role: "USER",
                    inserted_at: 1765000000,
                    fragments: [
                      { type: "FILE", files: [{ id: "f-1", file_name: "pic.png", file_size: 42, is_image: true }] },
                      { type: "REQUEST", content: "Look" },
                    ],
                  },
                  {
                    message_id: 3,
                    parent_id: 1,
                    role: "ASSISTANT",
                    inserted_at: 1765000020,
                    fragments: [
                      { type: "THINK", content: "Hmm", elapsed_secs: 5.5 },
                      { type: "SEARCH", content: "ignored", queries: ["q1"], results: [{ url: "https://example.com", title: "Ex", cite_index: 1 }] },
                      { type: "TIP", content: "tip text" },
                      { type: "RESPONSE", content: "Answer [citation:1]" },
                    ],
                  },
                  {
                    message_id: 2,
                    parent_id: 1,
                    role: "ASSISTANT",
                    inserted_at: 1765000010,
                    fragments: [{ type: "RESPONSE", content: "Old branch" }],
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
  const extracted = await adapter.extractChat(fakePage, {
    externalId: "s9",
    title: "Branch",
    updatedAt: "2026-12-01T10:00:00Z",
  });
  assert.equal(extracted.chat.active_leaf_id, "ds_3");
  assert.equal(extracted.chat.nodes.ds_1?.attachments[0]?.id, "f-1");
  assert.equal(extracted.chat.nodes.ds_1?.attachments[0]?.mime_type, "image/png");
  assert.equal(extracted.chat.nodes.ds_3?.content_md, "Answer [citation:1]");
  const meta = extracted.chat.nodes.ds_3?.metadata as Record<string, unknown>;
  assert.equal(meta.thinking_elapsed_secs, 5.5);
  assert.equal((meta.citations as Array<{ cite_index: number }>)[0]?.cite_index, 1);
  assert.deepEqual(meta.search_queries, ["q1"]);
  assert.deepEqual(meta.tips, ["tip text"]);
});

test("DeepSeekAdapter downloads FILE assets via /api/v0/file/preview and records unavailable files", async () => {
  const pngBytes = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3]);
  const fetchCalls: Array<{ url: string; credentials?: RequestCredentials }> = [];
  const fakePage = {
    async evaluate(fn: (...args: unknown[]) => unknown, arg: unknown) {
      const origFetch = globalThis.fetch;
      const origLs = (globalThis as { localStorage?: unknown }).localStorage;
      const origLoc = (globalThis as { location?: unknown }).location;
      (globalThis as { localStorage?: unknown }).localStorage = {
        getItem: (k: string) => (k === "userToken" ? JSON.stringify({ value: "tok" }) : null),
      };
      (globalThis as { location?: unknown }).location = { origin: "https://chat.deepseek.com" };
      globalThis.fetch = (async (url: string, init?: RequestInit) => {
        fetchCalls.push({ url, credentials: init?.credentials });
        if (url.includes("/api/v0/chat/history_messages")) {
          return new Response(
            JSON.stringify({
              data: {
                biz_data: {
                  chat_session: { id: "s-media", inserted_at: 1765000000, updated_at: 1765000100 },
                  chat_messages: [
                    {
                      message_id: 1,
                      parent_id: null,
                      role: "USER",
                      inserted_at: 1765000000,
                      fragments: [
                        {
                          type: "FILE",
                          files: [
                            { id: "real-file-1", file_name: "shot.png", file_size: pngBytes.length, is_image: true },
                            { file_name: "no-id.pdf" },
                          ],
                        },
                      ],
                    },
                  ],
                },
              },
            }),
          );
        }
        if (url.includes("/api/v0/file/preview")) {
          return new Response(
            JSON.stringify({
              code: 0,
              data: { biz_data: { download_url: "https://oss.example.com/signed/shot.png" } },
            }),
          );
        }
        if (url === "https://oss.example.com/signed/shot.png") {
          return new Response(pngBytes, { headers: { "content-type": "image/png" } });
        }
        return new Response("not found", { status: 404 });
      }) as typeof fetch;
      try {
        return await fn(arg);
      } finally {
        globalThis.fetch = origFetch;
        (globalThis as { localStorage?: unknown }).localStorage = origLs;
        (globalThis as { location?: unknown }).location = origLoc;
      }
    },
  } as unknown as Page;

  const adapter = new DeepSeekAdapter();
  const extracted = await adapter.extractChat(
    fakePage,
    { externalId: "s-media", title: "Media", updatedAt: "2026-12-01T10:00:00Z" },
    { downloadAssets: true },
  );

  assert.equal(extracted.assets.length, 1);
  assert.ok(extracted.assets[0]!.relativePath.startsWith("assets/media/"));
  assert.ok(extracted.assets[0]!.relativePath.endsWith(".png"));
  assert.equal(extracted.chat.nodes.ds_1?.attachments.length, 1);
  assert.equal(extracted.chat.nodes.ds_1?.attachments[0]?.sha256.length, 64);

  const cdnCall = fetchCalls.find((c) => c.url === "https://oss.example.com/signed/shot.png");
  assert.equal(cdnCall?.credentials, "omit");

  const meta = extracted.chat.nodes.ds_1?.metadata as { unavailable_attachments?: Array<{ filename: string }> };
  assert.equal(meta.unavailable_attachments?.length, 1);
  assert.equal(meta.unavailable_attachments?.[0]?.filename, "no-id.pdf");
});
