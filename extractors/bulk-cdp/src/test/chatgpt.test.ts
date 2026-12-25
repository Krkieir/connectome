import assert from "node:assert/strict";
import test from "node:test";
import {
  extractFileIdFromPointer,
  parseChatGptConversation,
  parseChatGptConversationList,
} from "../utils/chatgpt.js";

test("extractFileIdFromPointer handles file-service and sediment pointers", () => {
  assert.equal(extractFileIdFromPointer("file-service://file-abc123"), "file-abc123");
  assert.equal(extractFileIdFromPointer("sediment://file_xyz789"), "file_xyz789");
  assert.equal(extractFileIdFromPointer("file-direct1"), "file-direct1");
  assert.equal(extractFileIdFromPointer("https://example.com/img.png"), null);
});

test("parseChatGptConversationList parses items and pagination", () => {
  const res = parseChatGptConversationList({
    items: [
      { id: "conv-1", title: "  Rust Help  ", update_time: 1730000000 },
      { id: "conv-2", title: null, create_time: 1730000100 },
    ],
    total: 5,
    limit: 2,
    offset: 0,
  });

  assert.equal(res.chats.length, 2);
  assert.equal(res.hasMore, true);
  assert.equal(res.chats[0]?.externalId, "conv-1");
  assert.equal(res.chats[0]?.title, "Rust Help");
  assert.equal(res.chats[0]?.sourceUrl, "https://chatgpt.com/c/conv-1");
  assert.equal(res.chats[1]?.title, "Untitled Chat");
});

test("parseChatGptConversation bridges empty root/hidden nodes and preserves branches", () => {
  const raw = {
    conversation_id: "conv-branch",
    title: "Branching Test",
    create_time: 1730000000,
    update_time: 1730000500,
    current_node: "a-2",
    default_model_slug: "gpt-4o",
    mapping: {
      "client-created-root": {
        id: "client-created-root",
        parent: null,
        children: ["sys-1"],
        message: null,
      },
      "sys-1": {
        id: "sys-1",
        parent: "client-created-root",
        children: ["u-1"],
        message: {
          id: "sys-1",
          author: { role: "system" },
          content: { content_type: "text", parts: [""] },
          metadata: { is_visually_hidden_from_conversation: true },
        },
      },
      "u-1": {
        id: "u-1",
        parent: "sys-1",
        children: ["a-1", "a-2"],
        message: {
          id: "u-1",
          author: { role: "user" },
          create_time: 1730000010,
          content: {
            content_type: "multimodal_text",
            parts: [
              "What is in this image?",
              {
                content_type: "image_asset_pointer",
                asset_pointer: "file-service://file-img001",
                mime_type: "image/png",
              },
            ],
          },
        },
      },
      "a-1": {
        id: "a-1",
        parent: "u-1",
        children: [],
        message: {
          id: "a-1",
          author: { role: "assistant" },
          create_time: 1730000020,
          content: { content_type: "text", parts: ["First answer"] },
        },
      },
      "a-2": {
        id: "a-2",
        parent: "u-1",
        children: [],
        message: {
          id: "a-2",
          author: { role: "assistant" },
          create_time: 1730000030,
          content: { content_type: "text", parts: ["Regenerated answer"] },
        },
      },
    },
  };

  const { chat, assetRefs } = parseChatGptConversation(raw);
  assert.equal(chat.id, "chatgpt_conv-branch");
  assert.equal(chat.provider, "chatgpt");
  assert.equal(chat.model, "gpt-4o");
  assert.deepEqual(chat.root_ids, ["u-1"]);
  assert.equal(chat.active_leaf_id, "a-2");
  assert.equal(chat.nodes["u-1"]?.parent_id, null);
  assert.deepEqual(chat.nodes["u-1"]?.children_ids, ["a-1", "a-2"]);
  assert.equal(chat.nodes["u-1"]?.content_md, "What is in this image?");
  assert.equal(assetRefs.length, 1);
  assert.equal(assetRefs[0]?.fileId, "file-img001");
  assert.equal(assetRefs[0]?.nodeId, "u-1");
});

test("parseChatGptConversation handles thoughts, code, tools, and unknown content_type", () => {
  const raw = {
    conversation_id: "conv-tools",
    title: "Tools & Thinking",
    create_time: 1730000000,
    update_time: 1730000100,
    current_node: "a-final",
    mapping: {
      "t-1": {
        id: "t-1",
        parent: null,
        children: ["c-1"],
        message: {
          id: "t-1",
          author: { role: "assistant" },
          content: {
            content_type: "thoughts",
            thoughts: [{ summary: "Plan", content: "Step 1: compute." }],
          },
        },
      },
      "c-1": {
        id: "c-1",
        parent: "t-1",
        children: ["u-unk"],
        message: {
          id: "c-1",
          author: { role: "tool", name: "python" },
          content: {
            content_type: "code",
            language: "python",
            text: "print(2 + 2)",
          },
        },
      },
      "u-unk": {
        id: "u-unk",
        parent: "c-1",
        children: ["a-final"],
        message: {
          id: "u-unk",
          author: { role: "assistant" },
          content: {
            content_type: "future_widget_v9",
            payload: { ok: true },
          },
        },
      },
      "a-final": {
        id: "a-final",
        parent: "u-unk",
        children: [],
        message: {
          id: "a-final",
          author: { role: "assistant" },
          content: { content_type: "text", parts: ["Result is 4."] },
        },
      },
    },
  };

  const { chat } = parseChatGptConversation(raw);
  assert.equal(chat.nodes["t-1"], undefined);
  assert.equal(chat.nodes["c-1"], undefined);
  assert.ok(chat.nodes["a-final"]?.thinking?.includes("**Plan**\nStep 1: compute."));
  assert.ok(chat.nodes["a-final"]?.thinking?.includes("**Tool (python):**\n```python\nprint(2 + 2)\n```"));
  assert.equal(chat.unknown_blocks?.length, 1);
  assert.equal(chat.unknown_blocks?.[0]?.context, "chatgpt.node[u-unk].content_type.future_widget_v9");
});

test("parseChatGptConversation drops empty thoughts, merges reasoning_recap, extracts metadata.attachments, and resolves auto model", () => {
  const raw = {
    conversation_id: "conv-recap",
    title: "Recap & Attachments",
    create_time: 1730000000,
    update_time: 1730000100,
    current_node: "a-1",
    default_model_slug: "auto",
    mapping: {
      "u-1": {
        id: "u-1",
        parent: null,
        children: ["t-empty"],
        message: {
          id: "u-1",
          author: { role: "user" },
          content: { content_type: "text", parts: ["Check this video"] },
          metadata: {
            model_slug: "auto",
            attachments: [
              {
                id: "file_vid123",
                name: "user-1/mnt/data/clip.mp4",
                mime_type: "video/mp4",
              },
            ],
          },
        },
      },
      "t-empty": {
        id: "t-empty",
        parent: "u-1",
        children: ["r-1"],
        message: {
          id: "t-empty",
          author: { role: "assistant" },
          content: { content_type: "thoughts", thoughts: [] },
          metadata: { model_slug: "gpt-5-t-mini" },
        },
      },
      "r-1": {
        id: "r-1",
        parent: "t-empty",
        children: ["a-1"],
        message: {
          id: "r-1",
          author: { role: "assistant" },
          content: { content_type: "reasoning_recap", content: "Thought for 12s" },
          metadata: { model_slug: "gpt-5-t-mini" },
        },
      },
      "a-1": {
        id: "a-1",
        parent: "r-1",
        children: [],
        message: {
          id: "a-1",
          author: { role: "assistant" },
          content: { content_type: "text", parts: ["Done!"] },
          metadata: { model_slug: "gpt-5-t-mini" },
        },
      },
    },
  };

  const { chat, assetRefs } = parseChatGptConversation(raw);
  assert.equal(chat.model, "gpt-5-t-mini");
  assert.deepEqual(Object.keys(chat.nodes).sort(), ["a-1", "u-1"]);
  assert.equal(chat.nodes["u-1"]?.children_ids[0], "a-1");
  assert.equal(chat.nodes["a-1"]?.parent_id, "u-1");
  assert.equal(chat.nodes["a-1"]?.thinking, "Thought for 12s");
  assert.equal(chat.nodes["a-1"]?.content_md, "Done!");
  assert.equal(assetRefs.length, 1);
  assert.equal(assetRefs[0]?.fileId, "file_vid123");
  assert.equal(assetRefs[0]?.filename, "clip.mp4");
});

test("parseChatGptConversation produces deterministic content_hash across update_time and key order", () => {
  const base = {
    conversation_id: "conv-hash",
    title: "Hash",
    create_time: 1730000000,
    update_time: 1730000100,
    current_node: "n1",
    mapping: {
      n1: {
        id: "n1",
        parent: null,
        children: [],
        message: {
          id: "n1",
          author: { role: "user" },
          content: { content_type: "text", parts: ["hi"] },
        },
      },
    },
  };

  const variant = {
    ...base,
    update_time: 1740000999,
  };

  const a = parseChatGptConversation(base);
  const b = parseChatGptConversation(variant);
  assert.equal(a.chat.content_hash, b.chat.content_hash);
});

test("parseChatGptConversation handles realtime audio pointers, empty audio_transcription, dynamic fences, and citations", () => {
  const raw = {
    conversation_id: "conv-rich",
    title: "Rich",
    create_time: 1730000000,
    update_time: 1730000200,
    current_node: "a-1",
    mapping: {
      "u-1": {
        id: "u-1",
        parent: null,
        children: ["c-1"],
        message: {
          id: "u-1",
          author: { role: "user" },
          content: {
            content_type: "multimodal_text",
            parts: [
              {
                content_type: "real_time_user_audio_video_asset_pointer",
                audio_asset_pointer: { asset_pointer: "sediment://file_aud1", format: "wav" },
                frames_asset_pointers: [],
              },
              { content_type: "audio_transcription", text: "" },
              { content_type: "audio_transcription", text: "Spoken prompt" },
            ],
          },
        },
      },
      "c-1": {
        id: "c-1",
        parent: "u-1",
        children: ["a-1"],
        message: {
          id: "c-1",
          author: { role: "assistant" },
          content: { content_type: "code", language: "md", text: "```ts\n1\n```" },
        },
      },
      "a-1": {
        id: "a-1",
        parent: "c-1",
        children: [],
        message: {
          id: "a-1",
          author: { role: "assistant" },
          content: { content_type: "text", parts: ["OK"] },
          metadata: {
            content_references: [{ items: [{ url: "https://example.com/r", title: "Ref" }] }],
          },
        },
      },
    },
  };
  const { chat, assetRefs } = parseChatGptConversation(raw);
  assert.equal(chat.unknown_blocks, undefined);
  assert.equal(assetRefs.length, 1);
  assert.equal(assetRefs[0]?.fileId, "file_aud1");
  assert.equal(assetRefs[0]?.mimeType, "audio/wav");
  assert.equal(chat.nodes["u-1"]?.content_md, "Spoken prompt");
  assert.ok(chat.nodes["a-1"]?.thinking?.includes("````md\n"));
  const meta = chat.nodes["a-1"]?.metadata as Record<string, unknown>;
  assert.equal((meta.citations as Array<{ url: string }>)[0]?.url, "https://example.com/r");
});
