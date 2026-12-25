import type { Page } from "playwright";
import type {
  ChatSummary,
  DownloadedAsset,
  ExtractedChatPayload,
  RawBatchExecuteCapture,
} from "../types.js";
import {
  parseChatGptConversation,
  parseChatGptConversationList,
  type ChatGptAssetPointerRef,
} from "../utils/chatgpt.js";
import { computeCanonicalChatHash, sha256Hex } from "../utils/io.js";
import type { ExtractChatOptions, ListChatsOptions, ProviderAdapter } from "./adapter.js";

const CHATGPT_BASE_URL = "https://chatgpt.com";
const PAGE_SIZE = 100;

export class ChatGptAdapter implements ProviderAdapter {
  readonly provider = "chatgpt" as const;

  async listChats(page: Page, options: ListChatsOptions = {}): Promise<ChatSummary[]> {
    await ensureChatGptOrigin(page);
    const token = await fetchAccessToken(page);

    const seen = new Map<string, ChatSummary>();
    const archivedFlags = [false, true];

    for (const isArchived of archivedFlags) {
      let offset = 0;
      while (true) {
        if (options.limit && seen.size >= options.limit) {
          break;
        }

        const qs = new URLSearchParams({
          offset: String(offset),
          limit: String(PAGE_SIZE),
          order: "updated",
        });
        if (isArchived) {
          qs.set("is_archived", "true");
        }

        const url = `${CHATGPT_BASE_URL}/backend-api/conversations?${qs.toString()}`;
        const raw = await fetchJsonInPage(page, url, token);
        const { chats, hasMore } = parseChatGptConversationList(raw);

        for (const c of chats) {
          if (!seen.has(c.externalId)) {
            seen.set(c.externalId, c);
            if (options.limit && seen.size >= options.limit) {
              break;
            }
          }
        }

        if (!hasMore || chats.length === 0) {
          break;
        }
        offset += PAGE_SIZE;
        await new Promise((r) => setTimeout(r, 250));
      }
    }

    const list = Array.from(seen.values());
    return options.limit ? list.slice(0, options.limit) : list;
  }

  async extractChat(
    page: Page,
    summary: ChatSummary,
    options: ExtractChatOptions = { downloadAssets: true },
  ): Promise<ExtractedChatPayload> {
    await ensureChatGptOrigin(page);
    const token = await fetchAccessToken(page);

    const url = `${CHATGPT_BASE_URL}/backend-api/conversation/${encodeURIComponent(summary.externalId)}`;
    const rawJson = await fetchJsonInPage(page, url, token);
    const now = new Date().toISOString();

    const rawCaptures: RawBatchExecuteCapture[] = [
      {
        rpcId: "backend-api/conversation",
        url,
        capturedAt: now,
        rawText: JSON.stringify(rawJson),
        parsedFrames: [rawJson],
      },
    ];

    const parsed = parseChatGptConversation(rawJson, {
      externalIdFallback: summary.externalId,
      titleFallback: summary.title,
      sourceUrl: summary.sourceUrl ?? `${CHATGPT_BASE_URL}/c/${summary.externalId}`,
    });

    const assets: DownloadedAsset[] = [];
    if (options.downloadAssets && parsed.assetRefs.length > 0) {
      const downloaded = await downloadChatGptAssets(page, token, parsed.assetRefs);
      for (const item of downloaded) {
        assets.push(item.asset);
        const node = parsed.chat.nodes[item.nodeId];
        if (node) {
          node.attachments.push({
            id: item.asset.id,
            sha256: item.asset.sha256,
            filename: item.asset.filename,
            mime_type: item.asset.mimeType,
            size_bytes: item.asset.sizeBytes,
            relative_path: item.asset.relativePath,
          });
        }
      }
      if (downloaded.length > 0) {
        const { content_hash: _ignored, ...withoutHash } = parsed.chat;
        parsed.chat.content_hash = computeCanonicalChatHash(withoutHash);
      }
    }

    return {
      chat: parsed.chat,
      assets,
      widgets: [],
      rawCaptures,
      domFallbackSnapshot: {
        capturedAt: now,
        url: parsed.chat.source_url ?? `${CHATGPT_BASE_URL}/c/${summary.externalId}`,
        canvasBlocks: [],
        svgBlocks: [],
      },
    };
  }
}

async function ensureChatGptOrigin(page: Page): Promise<void> {
  const current = page.url();
  if (!current.startsWith(CHATGPT_BASE_URL)) {
    await page.goto(CHATGPT_BASE_URL, { waitUntil: "domcontentloaded", timeout: 45_000 });
  }
}

async function fetchAccessToken(page: Page): Promise<string> {
  const res = await page.evaluate(async () => {
    const resp = await fetch("/api/auth/session", { credentials: "include" });
    if (!resp.ok) {
      return { ok: false as const, status: resp.status, body: await resp.text().catch(() => "") };
    }
    const data = (await resp.json().catch(() => null)) as { accessToken?: string } | null;
    return { ok: true as const, token: data?.accessToken ?? null };
  });

  if (!res.ok) {
    throw new Error(
      `ChatGPT session check failed (HTTP ${res.status}). Sign in to https://chatgpt.com in the Chrome CDP window first.`,
    );
  }
  if (!res.token) {
    throw new Error(
      "ChatGPT accessToken is missing from /api/auth/session. Sign in to https://chatgpt.com in the Chrome CDP window first.",
    );
  }
  return res.token;
}

async function fetchJsonInPage(page: Page, url: string, token: string): Promise<unknown> {
  const res = await page.evaluate(
    async ({ targetUrl, bearer }) => {
      const resp = await fetch(targetUrl, {
        credentials: "include",
        headers: {
          Authorization: `Bearer ${bearer}`,
          Accept: "application/json",
        },
      });
      const text = await resp.text();
      return { ok: resp.ok, status: resp.status, text };
    },
    { targetUrl: url, bearer: token },
  );

  if (!res.ok) {
    throw new Error(`ChatGPT API request failed (${res.status}) for ${url}: ${res.text.slice(0, 200)}`);
  }

  try {
    return JSON.parse(res.text);
  } catch (err) {
    throw new Error(
      `Invalid JSON from ChatGPT API (${url}): ${err instanceof Error ? err.message : String(err)}`,
    );
  }
}

async function downloadChatGptAssets(
  page: Page,
  token: string,
  refs: ChatGptAssetPointerRef[],
): Promise<Array<{ nodeId: string; asset: DownloadedAsset }>> {
  const results: Array<{ nodeId: string; asset: DownloadedAsset }> = [];
  const cachedByFileId = new Map<string, DownloadedAsset>();

  for (const ref of refs) {
    const existing = cachedByFileId.get(ref.fileId);
    if (existing) {
      results.push({ nodeId: ref.nodeId, asset: existing });
      continue;
    }

    try {
      const metaUrl = `${CHATGPT_BASE_URL}/backend-api/files/${encodeURIComponent(ref.fileId)}/download`;
      const meta = (await fetchJsonInPage(page, metaUrl, token)) as {
        download_url?: string;
        file_name?: string;
      };
      if (!meta?.download_url) {
        continue;
      }

      const downloaded = await page.evaluate(async (downloadUrl) => {
        const resp = await fetch(downloadUrl);
        if (!resp.ok) return null;
        const mimeType = resp.headers.get("content-type") ?? "application/octet-stream";
        const buf = await resp.arrayBuffer();
        const bytes = Array.from(new Uint8Array(buf));
        return { mimeType, bytes };
      }, meta.download_url);

      if (!downloaded || downloaded.bytes.length === 0) {
        continue;
      }

      const bytes = Uint8Array.from(downloaded.bytes);
      const rawMime = (downloaded.mimeType || ref.mimeType || "application/octet-stream")
        .split(";")[0]!
        .trim();
      const preferredName = meta.file_name || ref.filename;
      const lowerRaw = rawMime.toLowerCase();
      const mimeType =
        !lowerRaw || lowerRaw === "application/octet-stream" || lowerRaw === "binary/octet-stream"
          ? inferMimeFromBytesOrName(bytes, preferredName) ?? rawMime
          : rawMime;
      if (mimeType === "text/html" || mimeType === "application/xhtml+xml") {
        continue;
      }
      const head = new TextDecoder().decode(bytes.subarray(0, 256)).trimStart().toLowerCase();
      if (
        head.startsWith("<!doctype html") ||
        head.startsWith("<html") ||
        ((mimeType.includes("xml") || head.startsWith("<?xml")) && head.includes("<error>"))
      ) {
        continue;
      }
      const sha256 = sha256Hex(bytes);
      const ext = extensionFromMimeOrName(mimeType, preferredName);
      const filename = preferredName || `${ref.fileId}.${ext}`;

      const asset: DownloadedAsset = {
        id: sha256.slice(0, 16),
        sha256,
        filename,
        mimeType,
        sizeBytes: bytes.byteLength,
        relativePath: `assets/media/${sha256}.${ext}`,
        bytes,
      };
      cachedByFileId.set(ref.fileId, asset);
      results.push({ nodeId: ref.nodeId, asset });
    } catch (err) {
      console.warn(`[chatgpt] Failed to download asset ${ref.fileId}:`, err);
    }
  }

  return results;
}

function inferMimeFromBytesOrName(bytes: Uint8Array, filename?: string): string | undefined {
  if (bytes.length >= 3 && bytes[0] === 0xff && bytes[1] === 0xd8 && bytes[2] === 0xff) {
    return "image/jpeg";
  }
  if (
    bytes.length >= 8 &&
    bytes[0] === 0x89 &&
    bytes[1] === 0x50 &&
    bytes[2] === 0x4e &&
    bytes[3] === 0x47
  ) {
    return "image/png";
  }
  if (bytes.length >= 4 && bytes[0] === 0x47 && bytes[1] === 0x49 && bytes[2] === 0x46) {
    return "image/gif";
  }
  if (
    bytes.length >= 12 &&
    bytes[0] === 0x52 &&
    bytes[1] === 0x49 &&
    bytes[2] === 0x46 &&
    bytes[3] === 0x46 &&
    bytes[8] === 0x57 &&
    bytes[9] === 0x45 &&
    bytes[10] === 0x42 &&
    bytes[11] === 0x50
  ) {
    return "image/webp";
  }
  if (
    bytes.length >= 5 &&
    bytes[0] === 0x25 &&
    bytes[1] === 0x50 &&
    bytes[2] === 0x44 &&
    bytes[3] === 0x46 &&
    bytes[4] === 0x2d
  ) {
    return "application/pdf";
  }
  if (
    bytes.length >= 12 &&
    bytes[4] === 0x66 &&
    bytes[5] === 0x74 &&
    bytes[6] === 0x79 &&
    bytes[7] === 0x70
  ) {
    return "video/mp4";
  }

  const ext = filename?.split(".").pop()?.trim().toLowerCase();
  switch (ext) {
    case "jpg":
    case "jpeg":
      return "image/jpeg";
    case "png":
      return "image/png";
    case "webp":
      return "image/webp";
    case "gif":
      return "image/gif";
    case "svg":
      return "image/svg+xml";
    case "pdf":
      return "application/pdf";
    case "mp4":
      return "video/mp4";
    case "webm":
      return "video/webm";
    case "mp3":
      return "audio/mpeg";
    case "wav":
      return "audio/wav";
    default:
      return undefined;
  }
}

function extensionFromMimeOrName(mime: string, filename?: string): string {
  if (filename && filename.includes(".")) {
    const ext = filename.split(".").pop()?.trim().toLowerCase();
    if (ext && /^[a-z0-9]{1,10}$/.test(ext)) {
      return ext;
    }
  }
  switch (mime.toLowerCase()) {
    case "image/png":
      return "png";
    case "image/jpeg":
      return "jpeg";
    case "image/webp":
      return "webp";
    case "image/gif":
      return "gif";
    case "image/svg+xml":
      return "svg";
    case "video/mp4":
      return "mp4";
    case "video/webm":
      return "webm";
    case "audio/mpeg":
      return "mp3";
    case "audio/wav":
      return "wav";
    case "application/pdf":
      return "pdf";
    case "text/plain":
      return "txt";
    case "text/markdown":
      return "md";
    case "application/json":
      return "json";
    default:
      return "bin";
  }
}
