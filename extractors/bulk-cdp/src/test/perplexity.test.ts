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
