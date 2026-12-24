import assert from "node:assert/strict";
import test from "node:test";
import { PerplexityAdapter } from "../adapters/perplexity.js";
import type { Page } from "playwright";

test("PerplexityAdapter uses POST list_ask_threads and parses schematized blocks with citations and plan", async () => {
  let listMethod = "";
  const fakePage = {
    async evaluate(fn: (...args: unknown[]) => unknown, arg: unknown) {
      const src = fn.toString();
      const origFetch = globalThis.fetch;
      globalThis.fetch = (async (url: string, init?: RequestInit) => {
        if (src.includes("list_ask_threads")) {
          listMethod = init?.method ?? "GET";
          return new Response(
            JSON.stringify([
              {
                slug: "anon-thread-1",
                title: "Anon Question",
                last_query_datetime: "2026-12-01T10:00:00Z",
              },
            ]),
          );
        }
        assert.ok(url.includes("with_schematized_response=true"));
        return new Response(
          JSON.stringify({
            entries: [
              {
                backend_uuid: "e1",
                query_str: "What is Rust?",
                display_model: "turbo",
                blocks: [
                  { intended_usage: "plan", plan_block: { goals: [{ description: "Search Rust docs" }] } },
                  { intended_usage: "ask_text", markdown_block: { answer: "Rust is a systems language." } },
                  {
                    intended_usage: "web_results",
                    web_result_block: {
                      web_results: [{ name: "Rust Lang", url: "https://example.com/rust" }],
                    },
                  },
                ],
              },
            ],
          }),
        );
      }) as typeof fetch;
      try {
        return await fn(arg);
      } finally {
        globalThis.fetch = origFetch;
      }
    },
  } as unknown as Page;

  const adapter = new PerplexityAdapter();
  const list = await adapter.listChats(fakePage, { limit: 5 });
  assert.equal(listMethod, "POST");
  assert.equal(list.length, 1);
  assert.equal(list[0]?.externalId, "anon-thread-1");

  const extracted = await adapter.extractChat(fakePage, list[0]!);
  assert.equal(extracted.chat.provider, "perplexity");
  assert.equal(extracted.chat.nodes.e1_a?.thinking, "Search Rust docs");
  assert.ok(extracted.chat.nodes.e1_a?.content_md.includes("Rust is a systems language."));
  assert.ok(extracted.chat.nodes.e1_a?.content_md.includes("https://example.com/rust"));
});

test("PerplexityAdapter deduplicates ask_text_0_markdown and ask_text and keeps attachment refs", async () => {
  const fakePage = {
    async evaluate(fn: (...args: unknown[]) => unknown, arg: unknown) {
      const origFetch = globalThis.fetch;
      globalThis.fetch = (async () =>
        new Response(
          JSON.stringify({
            entries: [
              {
                backend_uuid: "e2",
                query_str: "Read file",
                attachments: ["https://ppl-ai-file-upload.s3.amazonaws.com/web/direct-files/demo.pdf?X-Amz-Expires=600"],
                blocks: [
                  { intended_usage: "ask_text_0_markdown", markdown_block: { answer: "Single reply." } },
                  { intended_usage: "ask_text", markdown_block: { answer: "Single reply." } },
                  { intended_usage: "pro_search_steps", plan_block: { steps: [{ web_search_queries: ["demo query"] }] } },
                ],
              },
            ],
          }),
        )) as typeof fetch;
      try {
        return await fn(arg);
      } finally {
        globalThis.fetch = origFetch;
      }
    },
  } as unknown as Page;

  const adapter = new PerplexityAdapter();
  const extracted = await adapter.extractChat(
    fakePage,
    { externalId: "dedup", title: "Dedup", updatedAt: "2026-12-01T10:00:00Z" },
    { downloadAssets: false },
  );
  const ans = extracted.chat.nodes.e2_a?.content_md ?? "";
  assert.equal(ans.split("Single reply.").length - 1, 1);
  assert.equal(extracted.chat.nodes.e2_u?.attachments[0]?.filename, "demo.pdf");
  assert.equal(extracted.chat.nodes.e2_u?.attachments[0]?.mime_type, "application/pdf");
  assert.ok(extracted.chat.nodes.e2_a?.thinking?.includes("demo query"));
});

test("PerplexityAdapter extracts and downloads media_items, featured_images and image_block without webpage URLs", async () => {
  const pngBytes = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 7, 8]);
  const calls: Array<{ url: string; credentials?: RequestCredentials }> = [];
  const fakePage = {
    async evaluate(fn: (...args: unknown[]) => unknown, arg: unknown) {
      const origFetch = globalThis.fetch;
      globalThis.fetch = (async (url: string, init?: RequestInit) => {
        calls.push({ url, credentials: init?.credentials });
        if (url.includes("/rest/thread/")) {
          return new Response(
            JSON.stringify({
              entries: [
                {
                  backend_uuid: "e3",
                  query_str: "Images please",
                  media_items: [
                    { medium: "image", image: "https://images.example.com/pic", url: "https://blog.example.com/post" },
                    { medium: "image", url: "https://blog.example.com/html-only" },
                  ],
                  featured_images: [
                    { image: "https://images.example.com/pic" },
                  ],
                  blocks: [
                    {
                      intended_usage: "media",
                      image_block: { images: [{ image: "https://images.example.com/block.png" }] },
                    },
                    { intended_usage: "ask_text_0_markdown", markdown_block: { answer: "Done." } },
                  ],
                },
              ],
            }),
          );
        }
        return new Response(pngBytes, { headers: { "content-type": "image/png" } });
      }) as typeof fetch;
      try {
        return await fn(arg);
      } finally {
        globalThis.fetch = origFetch;
      }
    },
  } as unknown as Page;

  const adapter = new PerplexityAdapter();
  const extracted = await adapter.extractChat(
    fakePage,
    { externalId: "px-media", title: "Media", updatedAt: "2026-12-01T10:00:00Z" },
    { downloadAssets: true },
  );

  // Deduplicated: block.png + pic (featured duplicate skipped, html-only webpage skipped)
  assert.equal(extracted.assets.length, 2);
  const atts = extracted.chat.nodes.e3_a?.attachments ?? [];
  assert.equal(atts.length, 2);
  assert.equal(atts[0]?.filename, "block.png");
  assert.equal(atts[1]?.filename, "media_0.png");
  assert.equal(atts[0]?.sha256.length, 64);

  const imgCall = calls.find((c) => c.url === "https://images.example.com/block.png");
  assert.equal(imgCall?.credentials, "omit");
});
