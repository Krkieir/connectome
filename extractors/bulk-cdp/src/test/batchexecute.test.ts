import assert from "node:assert/strict";
import test from "node:test";
import type { ChatDocumentJson } from "../types.js";
import {
  extractGeminiChatList,
  extractGeminiTurns,
  parseBatchExecuteResponse,
} from "../utils/batchexecute.js";
import { computeCanonicalChatHash } from "../utils/io.js";

test("parseBatchExecuteResponse strips XSSI prefix and extracts wrb.fr frames", () => {
  const inner = JSON.stringify([[["c_abc123", "Test Chat Title"]]]);
  const raw = `)]}'\n\n42\n[["wrb.fr","MaZiqc",${JSON.stringify(inner)},null,null,null,"generic"]]\n`;

  const frames = parseBatchExecuteResponse(raw);
  assert.equal(frames.length, 1);
  assert.equal(frames[0]?.rpcId, "MaZiqc");

  const { chats, unknownBlocks } = extractGeminiChatList(frames[0]?.payload);
  assert.equal(unknownBlocks.length, 0);
  assert.equal(chats.length, 1);
  assert.equal(chats[0]?.externalId, "c_abc123");
  assert.equal(chats[0]?.title, "Test Chat Title");
});

test("extractGeminiTurns parses turns chronologically, extracts cand[37] thinking, and records unknown blocks", () => {
  const payload = [
    [
      "unexpected-scalar-turn",
      [
        ["c_1", "r_2"],
        ["c_1", "r_1", "rc_1"],
        ["Follow up"],
        [
          [
            [
              "rc_2",
              ["Second reply.\n\nhttps://googleusercontent.com/image_agent_tag_1\nDone."],
              ...Array(35).fill(null),
              [["**Thinking step**\n\nChecked details."]],
            ],
          ],
          null,
          null,
          "rc_2",
        ],
      ],
      [
        ["c_1", "r_1"],
        ["c_1", null, null],
        ["Hello Gemini"],
        [[["rc_1", ["Hi! Here is **Markdown**."]]], null, null, "rc_1"],
      ],
    ],
  ];

  const { nodes, rootIds, activeLeafId, unknownBlocks } = extractGeminiTurns(payload);
  assert.deepEqual(rootIds, ["r_1"]);
  assert.equal(Object.keys(nodes).length, 4);
  assert.equal(nodes["r_1"]?.content_md, "Hello Gemini");
  assert.equal(nodes["rc_1"]?.content_md, "Hi! Here is **Markdown**.");
  assert.equal(nodes["rc_1"]?.children_ids[0], "r_2");
  assert.equal(nodes["rc_2"]?.thinking, "**Thinking step**\n\nChecked details.");
  assert.ok(!nodes["rc_2"]?.content_md.includes("image_agent_tag_1"));
  assert.equal(activeLeafId, "rc_2");
  assert.equal(unknownBlocks.length, 1);
  assert.equal(unknownBlocks[0]?.context, "hNvQHb.turn[2]");
});

test("computeCanonicalChatHash ignores updated_at and key insertion order", () => {
  const baseA: Omit<ChatDocumentJson, "content_hash"> = {
    schema_version: 1,
    id: "gemini_c_1",
    external_id: "c_1",
    provider: "gemini",
    title: "Hash Test",
    model: null,
    created_at: "2026-12-01T00:00:00.000Z",
    updated_at: "2026-12-01T00:00:00.000Z",
    source_url: null,
    root_ids: ["u_0"],
    active_leaf_id: "u_0",
    nodes: {
      u_0: {
        id: "u_0",
        parent_id: null,
        children_ids: [],
        role: "user",
        timestamp: null,
        thinking: null,
        content_md: "Ping",
        attachments: [],
        widgets: [],
      },
    },
  };

  const baseB: Omit<ChatDocumentJson, "content_hash"> = {
    ...baseA,
    updated_at: "2026-12-03T12:34:56.000Z",
  };

  assert.equal(computeCanonicalChatHash(baseA), computeCanonicalChatHash(baseB));
});
