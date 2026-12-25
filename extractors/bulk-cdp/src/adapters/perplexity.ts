import type { Page } from "playwright";
import type {
  AttachmentRefJson,
  ChatDocumentJson,
  ChatSummary,
  DownloadedAsset,
  ExtractedChatPayload,
  MessageNodeJson,
} from "../types.js";
import { computeCanonicalChatHash, sha256Hex } from "../utils/io.js";
import type { ExtractChatOptions, ListChatsOptions, ProviderAdapter } from "./adapter.js";

function inferPerplexityAttachment(url: string, idx: number): { filename: string; mimeType: string } {
  const pathOnly = url.split("?")[0] ?? url;
  const rawName = pathOnly.split("/").pop()?.trim() ?? "";
  const filename = rawName && rawName.includes(".") && rawName.length <= 180 ? rawName : `attachment_${idx}`;
  const ext = filename.split(".").pop()?.toLowerCase() ?? "";
  switch (ext) {
    case "jpg":
    case "jpeg":
      return { filename, mimeType: "image/jpeg" };
    case "png":
      return { filename, mimeType: "image/png" };
    case "webp":
      return { filename, mimeType: "image/webp" };
    case "gif":
      return { filename, mimeType: "image/gif" };
    case "svg":
      return { filename, mimeType: "image/svg+xml" };
    case "avif":
      return { filename, mimeType: "image/avif" };
    case "bmp":
      return { filename, mimeType: "image/bmp" };
    case "pdf":
      return { filename, mimeType: "application/pdf" };
    case "docx":
      return {
        filename,
        mimeType: "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
      };
    case "xlsx":
      return {
        filename,
        mimeType: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
      };
    case "pptx":
      return {
        filename,
        mimeType: "application/vnd.openxmlformats-officedocument.presentationml.presentation",
      };
    case "txt":
    case "log":
      return { filename, mimeType: "text/plain" };
    case "md":
      return { filename, mimeType: "text/markdown" };
    case "csv":
      return { filename, mimeType: "text/csv" };
    case "json":
      return { filename, mimeType: "application/json" };
    case "mp4":
      return { filename, mimeType: "video/mp4" };
    case "webm":
      return { filename, mimeType: "video/webm" };
    case "mov":
      return { filename, mimeType: "video/quicktime" };
    case "mp3":
      return { filename, mimeType: "audio/mpeg" };
    case "wav":
      return { filename, mimeType: "audio/wav" };
    case "ogg":
      return { filename, mimeType: "audio/ogg" };
    default:
      return { filename, mimeType: "application/octet-stream" };
  }
}

function isLikelyMediaUrl(url: string): boolean {
  const { mimeType } = inferPerplexityAttachment(url, 0);
  return (
    mimeType.startsWith("image/") ||
    mimeType.startsWith("video/") ||
    mimeType.startsWith("audio/") ||
    mimeType === "application/pdf" ||
    mimeType.includes("officedocument")
  );
}

function firstHttpUrl(obj: Record<string, unknown>, keys: string[]): string | undefined {
  for (const key of keys) {
    const val = obj[key];
    if (typeof val === "string") {
      const trimmed = val.trim();
      if (trimmed.startsWith("http://") || trimmed.startsWith("https://")) {
        return trimmed;
      }
    }
  }
  return undefined;
}

function extractMediaItemRef(
  item: unknown,
  id: string,
  prefix: string,
  idx: number,
  isFeatured: boolean,
): AttachmentRefJson | null {
  let url: string | undefined;
  let explicitMime: string | undefined;
  let isVideoHint = false;
  let isImageHint = isFeatured;

  if (typeof item === "string") {
    const u = item.trim();
    if (!u.startsWith("http://") && !u.startsWith("https://")) return null;
    url = u;
  } else if (item && typeof item === "object") {
    const obj = item as Record<string, unknown>;
    const rawMime = (typeof obj.mime_type === "string" ? obj.mime_type : typeof obj.content_type === "string" ? obj.content_type : "").trim();
    explicitMime = rawMime || undefined;
    const medium = (typeof obj.medium === "string" ? obj.medium : typeof obj.type === "string" ? obj.type : "").toLowerCase();
    isVideoHint = medium.includes("video") || Boolean(explicitMime?.toLowerCase().startsWith("video/"));
    isImageHint = isFeatured || medium.includes("image") || Boolean(explicitMime?.toLowerCase().startsWith("image/"));

    const primaryKeys = isVideoHint
      ? ["video", "video_url", "signed_url", "image", "image_url", "thumbnail", "src"]
      : ["image", "image_url", "signed_url", "thumbnail", "src", "video", "video_url"];
    url = firstHttpUrl(obj, primaryKeys);
    if (!url) {
      const fallbackUrl = firstHttpUrl(obj, ["url"]);
      const mimeIsMedia = Boolean(
        explicitMime &&
          ["image/", "video/", "audio/"].some((p) => explicitMime!.toLowerCase().startsWith(p)),
      );
      if (fallbackUrl && (mimeIsMedia || isLikelyMediaUrl(fallbackUrl))) {
        url = fallbackUrl;
      }
    }
    if (!url) return null;
    if (firstHttpUrl(obj, ["image", "image_url", "thumbnail"])) isImageHint = true;
  } else {
    return null;
  }

  const inferred = inferPerplexityAttachment(url, idx);
  const filename = inferred.filename === `attachment_${idx}` ? `${prefix}_${idx}` : inferred.filename;
  const mimeType =
    explicitMime ||
    (inferred.mimeType !== "application/octet-stream"
      ? inferred.mimeType
      : isVideoHint
        ? "video/mp4"
        : isImageHint
          ? "image/jpeg"
          : "application/octet-stream");

  return {
    id,
    sha256: "",
    filename,
    mime_type: mimeType,
    size_bytes: 0,
    relative_path: url,
  };
}

function extFromMimeOrFilename(mime: string, filename: string): string {
  const lower = (mime.split(";")[0] ?? mime).trim().toLowerCase();
  const map: Record<string, string> = {
    "image/jpeg": "jpeg",
    "image/png": "png",
    "image/webp": "webp",
    "image/gif": "gif",
    "image/svg+xml": "svg",
    "image/avif": "avif",
    "application/pdf": "pdf",
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document": "docx",
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet": "xlsx",
    "application/vnd.openxmlformats-officedocument.presentationml.presentation": "pptx",
    "text/plain": "txt",
    "text/markdown": "md",
    "text/csv": "csv",
    "video/mp4": "mp4",
    "video/webm": "webm",
    "audio/mpeg": "mp3",
    "audio/wav": "wav",
  };
  if (map[lower]) return map[lower]!;
  if (filename.includes(".")) return filename.split(".").pop()!.toLowerCase();
  return "bin";
}

function inferMimeFromBytes(bytes: Uint8Array, fallback: string): string {
  const lower = fallback.toLowerCase();
  if (lower && lower !== "application/octet-stream" && lower !== "binary/octet-stream") {
    return fallback;
  }
  if (bytes.length >= 3 && bytes[0] === 0xff && bytes[1] === 0xd8 && bytes[2] === 0xff) return "image/jpeg";
  if (bytes.length >= 8 && bytes[0] === 0x89 && bytes[1] === 0x50 && bytes[2] === 0x4e && bytes[3] === 0x47) return "image/png";
  if (bytes.length >= 6 && bytes[0] === 0x47 && bytes[1] === 0x49 && bytes[2] === 0x46) return "image/gif";
  if (
    bytes.length >= 12 &&
    bytes[0] === 0x52 && bytes[1] === 0x49 && bytes[2] === 0x46 && bytes[3] === 0x46 &&
    bytes[8] === 0x57 && bytes[9] === 0x45 && bytes[10] === 0x42 && bytes[11] === 0x50
  ) return "image/webp";
  if (bytes.length >= 5 && bytes[0] === 0x25 && bytes[1] === 0x50 && bytes[2] === 0x44 && bytes[3] === 0x46) return "application/pdf";
  return fallback || "application/octet-stream";
}

function isPlaceholderName(name: string): boolean {
  return !name.includes(".") && /^(attachment|media|featured|bmedia|bimg|bfeat|bitem)_\d+$/.test(name);
}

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
    options?: ExtractChatOptions,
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
        attachments?: Array<string | { url?: string; signed_url?: string; filename?: string; name?: string; mime_type?: string; size_bytes?: number }>;
        related_queries?: string[];
        sources?: unknown;
        media_items?: unknown[];
        featured_images?: unknown[];
        blocks?: Array<{
          intended_usage?: string;
          markdown_block?: { answer?: string; chunks?: string[] };
          web_result_block?: { web_results?: Array<{ name?: string; title?: string; url?: string; snippet?: string }> };
          plan_block?: {
            goals?: Array<{ description?: string; text?: string } | string>;
            steps?: Array<{ web_search_queries?: string[] }>;
          };
          media_block?: Record<string, unknown>;
          image_block?: Record<string, unknown>;
          media_items_block?: Record<string, unknown>;
        }>;
      }>;
    };
    const entries = Array.isArray(parsed?.entries) ? parsed.entries : [];
    const nodes: Record<string, MessageNodeJson> = {};
    const rootIds: string[] = [];
    const assets: DownloadedAsset[] = [];
    const urlAssetCache = new Map<string, Omit<DownloadedAsset, "id">>();
    let lastId: string | null = null;

    const downloadAttachmentList = async (
      pending: AttachmentRefJson[],
    ): Promise<{
      resolved: AttachmentRefJson[];
      unavailable: Array<{ id: string; filename: string; mime_type: string; reason: string; url: string }>;
    }> => {
      const resolved: AttachmentRefJson[] = [];
      const unavailable: Array<{ id: string; filename: string; mime_type: string; reason: string; url: string }> = [];
      for (const att of pending) {
        const url = att.relative_path;
        if (!options?.downloadAssets) {
          resolved.push(att);
          continue;
        }
        const cached = urlAssetCache.get(url);
        if (cached) {
          const ext = cached.relativePath.split(".").pop()?.toLowerCase() ?? "";
          const filename = isPlaceholderName(att.filename) && ext && ext !== "bin" ? `${att.filename}.${ext}` : att.filename;
          resolved.push({
            id: att.id,
            sha256: cached.sha256,
            filename,
            mime_type: cached.mimeType,
            size_bytes: cached.sizeBytes,
            relative_path: cached.relativePath,
          });
          continue;
        }
        try {
          const dl = await page.evaluate(async (targetUrl: string) => {
            const sameOrigin = (() => {
              try {
                const h = new URL(targetUrl).hostname;
                return h === "www.perplexity.ai" || h.endsWith(".perplexity.ai");
              } catch {
                return false;
              }
            })();
            const r = await fetch(targetUrl, { credentials: sameOrigin ? "include" : "omit" });
            if (!r.ok) return { ok: false as const, reason: `HTTP ${r.status}` };
            const ct = (r.headers.get("content-type") ?? "application/octet-stream").split(";")[0]!.trim();
            if (ct === "text/html" || ct === "application/xhtml+xml") {
              return { ok: false as const, reason: `Некорректный тип медиа (${ct})` };
            }
            const buf = new Uint8Array(await r.arrayBuffer());
            if (buf.length === 0) return { ok: false as const, reason: "Пустой ответ" };
            if (ct.includes("xml")) {
              const head = new TextDecoder().decode(buf.slice(0, 256)).toLowerCase();
              if (head.includes("<error>")) return { ok: false as const, reason: "XML error response" };
            }
            return { ok: true as const, ct, bytes: Array.from(buf) };
          }, url);
          if (dl.ok && dl.bytes.length > 0) {
            const bytes = Uint8Array.from(dl.bytes);
            const effectiveMime = inferMimeFromBytes(bytes, dl.ct !== "application/octet-stream" ? dl.ct : att.mime_type);
            const sha256 = sha256Hex(bytes);
            const ext = extFromMimeOrFilename(effectiveMime, att.filename);
            const relPath = `assets/media/${sha256}.${ext}`;
            const filename = isPlaceholderName(att.filename) && ext && ext !== "bin" ? `${att.filename}.${ext}` : att.filename;
            const assetEntry = {
              sha256,
              filename,
              mimeType: effectiveMime,
              sizeBytes: bytes.byteLength,
              relativePath: relPath,
              bytes,
            };
            urlAssetCache.set(url, assetEntry);
            assets.push({ id: att.id, ...assetEntry });
            resolved.push({
              id: att.id,
              sha256,
              filename,
              mime_type: effectiveMime,
              size_bytes: bytes.byteLength,
              relative_path: relPath,
            });
            continue;
          }
          const reason = dl.ok ? "Пустой ответ" : dl.reason;
          console.warn(`[bulk-cdp] Perplexity attachment unavailable (${summary.externalId} / ${att.filename}): ${reason}`);
          unavailable.push({ id: att.id, filename: att.filename, mime_type: att.mime_type, reason, url });
        } catch (err) {
          const reason = err instanceof Error ? err.message : String(err);
          console.warn(`[bulk-cdp] Perplexity attachment error (${summary.externalId} / ${att.filename}): ${reason}`);
          unavailable.push({ id: att.id, filename: att.filename, mime_type: att.mime_type, reason, url });
        }
      }
      return { resolved, unavailable };
    };

    for (let i = 0; i < entries.length; i++) {
      const e = entries[i]!;
      const baseId = e.backend_uuid || `px_${i}`;

      const pendingUserAttachments: AttachmentRefJson[] = [];
      for (let ai = 0; ai < (e.attachments?.length ?? 0); ai++) {
        const item = e.attachments![ai]!;
        const url = (typeof item === "string" ? item : item.url || item.signed_url || "").trim();
        if (!url || (!url.startsWith("http://") && !url.startsWith("https://"))) continue;
        const inferred = inferPerplexityAttachment(url, ai);
        const filename = (typeof item === "object" && (item.filename || item.name)) || inferred.filename;
        const mimeType = (typeof item === "object" && item.mime_type) || inferred.mimeType;
        const sizeBytes = typeof item === "object" && typeof item.size_bytes === "number" ? item.size_bytes : 0;
        pendingUserAttachments.push({
          id: `${baseId}_att_${ai}`,
          sha256: "",
          filename,
          mime_type: mimeType,
          size_bytes: sizeBytes,
          relative_path: url,
        });
      }

      const userDl = await downloadAttachmentList(pendingUserAttachments);
      if (e.query_str || pendingUserAttachments.length > 0) {
        const uid = `${baseId}_u`;
        if (!lastId) rootIds.push(uid);
        const uMeta = userDl.unavailable.length ? { unavailable_attachments: userDl.unavailable } : undefined;
        nodes[uid] = {
          id: uid,
          parent_id: lastId,
          children_ids: [],
          role: "user",
          timestamp: null,
          thinking: null,
          content_md: e.query_str ?? "",
          attachments: userDl.resolved,
          widgets: [],
          ...(uMeta ? { metadata: uMeta } : {}),
        };
        if (lastId && nodes[lastId]) nodes[lastId]!.children_ids.push(uid);
        lastId = uid;
      }

      const answerParts: string[] = [];
      const thinkingParts: string[] = [];
      const citations: Array<{ name?: string; title?: string; url?: string; snippet?: string }> = [];
      const pendingMediaAttachments: AttachmentRefJson[] = [];
      const seenMediaUrls = new Set<string>();
      const pushUniqueMedia = (arr: unknown[] | undefined, prefix: string, isFeatured: boolean) => {
        if (!Array.isArray(arr)) return;
        for (let mi = 0; mi < arr.length; mi++) {
          const ref = extractMediaItemRef(arr[mi], `${baseId}_${prefix}_${mi}`, prefix, mi, isFeatured);
          if (ref && !seenMediaUrls.has(ref.relative_path)) {
            seenMediaUrls.add(ref.relative_path);
            pendingMediaAttachments.push(ref);
          }
        }
      };

      const blocks = e.blocks ?? [];
      const hasIndexedMarkdown = blocks.some(
        (b) =>
          typeof b.intended_usage === "string" &&
          b.intended_usage.startsWith("ask_text_") &&
          b.intended_usage.endsWith("_markdown"),
      );

      for (const b of blocks) {
        if (b.markdown_block) {
          if (hasIndexedMarkdown && b.intended_usage === "ask_text") continue;
          const text = b.markdown_block.answer
            ? b.markdown_block.answer.trim()
            : b.markdown_block.chunks?.length
              ? b.markdown_block.chunks.join("").trim()
              : "";
          if (text && !answerParts.includes(text)) answerParts.push(text);
        }
        if (b.web_result_block?.web_results?.length) {
          for (const item of b.web_result_block.web_results) {
            if (item.url && citations.some((c) => c.url === item.url)) continue;
            citations.push(item);
          }
        }
        const mb = b.media_block ?? b.image_block ?? b.media_items_block;
        if (mb && typeof mb === "object") {
          const before = pendingMediaAttachments.length;
          pushUniqueMedia(mb.media_items as unknown[] | undefined, "bmedia", false);
          pushUniqueMedia(mb.images as unknown[] | undefined, "bimg", true);
          pushUniqueMedia(mb.featured_images as unknown[] | undefined, "bfeat", true);
          pushUniqueMedia(mb.items as unknown[] | undefined, "bitem", false);
          if (pendingMediaAttachments.length === before) {
            const ref = extractMediaItemRef(mb, `${baseId}_bmedia_0`, "bmedia", 0, Boolean(b.image_block));
            if (ref && !seenMediaUrls.has(ref.relative_path)) {
              seenMediaUrls.add(ref.relative_path);
              pendingMediaAttachments.push(ref);
            }
          }
        }
        for (const g of b.plan_block?.goals ?? []) {
          const text = typeof g === "string" ? g : g.description || g.text;
          if (text?.trim() && !thinkingParts.includes(text.trim())) thinkingParts.push(text.trim());
        }
        for (const s of b.plan_block?.steps ?? []) {
          for (const q of s.web_search_queries ?? []) {
            const line = `Поиск: ${q.trim()}`;
            if (q.trim() && !thinkingParts.includes(line)) thinkingParts.push(line);
          }
        }
      }
      pushUniqueMedia(e.media_items, "media", false);
      pushUniqueMedia(e.featured_images, "featured", true);

      if (!answerParts.length && e.text) answerParts.push(e.text.trim());
      if (answerParts.length || pendingMediaAttachments.length > 0) {
        const mediaDl = await downloadAttachmentList(pendingMediaAttachments);
        let md = answerParts.join("\n\n");
        if (citations.length) {
          md +=
            "\n\n---\n**Источники:**\n" +
            citations
              .map((c, idx) => `${idx + 1}. [${c.name || c.title || "Source"}](${c.url || ""})`)
              .join("\n");
        }
        const meta: Record<string, unknown> = {};
        if (citations.length) meta.citations = citations;
        if (e.sources !== undefined) meta.sources = e.sources;
        if (e.related_queries !== undefined) meta.related_queries = e.related_queries;
        if (e.media_items?.length) meta.media_items = e.media_items;
        if (e.featured_images?.length) meta.featured_images = e.featured_images;
        if (mediaDl.unavailable.length) meta.unavailable_attachments = mediaDl.unavailable;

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
          attachments: mediaDl.resolved,
          widgets: [],
          ...(Object.keys(meta).length ? { metadata: meta } : {}),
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
      assets,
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
