import assert from "node:assert/strict";
import test from "node:test";
import { parseClaudeConversationJson } from "../adapters/claude.js";

test("parseClaudeConversationJson handles thinking, tools, citations, and unknown blocks", () => {
  const doc = parseClaudeConversationJson({
    uuid: "c-hash-1",
    name: "Hash Parity Test",
    model: "claude-sonnet-4",
    created_at: "2026-01-01T10:00:00Z",
    updated_at: "2026-01-01T10:05:00Z",
    chat_messages: [
      {
        uuid: "m-1",
        sender: "human",
        text: "Hello Claude",
        created_at: "2026-01-01T10:00:00Z",
      },
      {
        uuid: "m-2",
        sender: "assistant",
        created_at: "2026-01-01T10:01:00Z",
        content: [
          { type: "thinking", thinking: "Step by step." },
          { type: "tool_use", name: "search", input: { q: "rust" } },
          {
            type: "text",
            text: "Result ready.",
            citations: [{ url: "https://example.com", title: "Example" }],
          },
          { type: "future_block", x: 1 },
        ],
      },
    ],
  });

  assert.equal(doc.id, "claude_c-hash-1");
  assert.equal(doc.provider, "claude");
  assert.equal(doc.content_hash.length, 64);
  assert.equal(doc.root_ids[0], "m-1");
  assert.equal(doc.active_leaf_id, "m-2");
  assert.equal(doc.nodes["m-2"]?.thinking, "Step by step.");
  assert.equal(doc.unknown_blocks?.length, 1);
  assert.equal(doc.unknown_blocks?.[0]?.context, "claude_block_future_block");
  assert.deepEqual(doc.nodes["m-2"]?.metadata?.tool_calls, [
    { name: "search", args: { q: "rust" } },
  ]);

  // Verify updated_at does not affect canonical content_hash.
  const docLater = parseClaudeConversationJson({
    uuid: "c-hash-1",
    name: "Hash Parity Test",
    model: "claude-sonnet-4",
    created_at: "2026-01-01T10:00:00Z",
    updated_at: "2026-02-02T12:00:00Z",
    chat_messages: [
      {
        uuid: "m-1",
        sender: "human",
        text: "Hello Claude",
        created_at: "2026-01-01T10:00:00Z",
      },
      {
        uuid: "m-2",
        sender: "assistant",
        created_at: "2026-01-01T10:01:00Z",
        content: [
          { type: "thinking", thinking: "Step by step." },
          { type: "tool_use", name: "search", input: { q: "rust" } },
          {
            type: "text",
            text: "Result ready.",
            citations: [{ url: "https://example.com", title: "Example" }],
          },
          { type: "future_block", x: 1 },
        ],
      },
    ],
  });
  assert.equal(doc.content_hash, docLater.content_hash);
});
