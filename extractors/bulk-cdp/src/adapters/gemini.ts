import path from "node:path";
import type { Page, Response } from "playwright";
import type {
  ChatDocumentJson,
  ChatSummary,
  DownloadedAsset,
  ExtractedChatPayload,
  ExtractedWidget,
  RawBatchExecuteCapture,
  UnknownBlock,
} from "../types.js";
import {
  extractGeminiChatList,
  extractGeminiTurns,
  parseBatchExecuteResponse,
} from "../utils/batchexecute.js";
import { computeCanonicalChatHash, sha256Hex } from "../utils/io.js";
import type { ExtractChatOptions, ListChatsOptions, ProviderAdapter } from "./adapter.js";

const GEMINI_APP_URL = "https://gemini.google.com/app";

export class GeminiAdapter implements ProviderAdapter {
  readonly provider = "gemini" as const;

  async listChats(page: Page, options: ListChatsOptions = {}): Promise<ChatSummary[]> {
    const captures: RawBatchExecuteCapture[] = [];
    const onResponse = createBatchExecuteListener(["MaZiqc"], captures);
    page.on("response", onResponse);

    try {
      await page.goto(GEMINI_APP_URL, { waitUntil: "domcontentloaded", timeout: 45_000 });
      await waitForRpcOrTimeout(captures, "MaZiqc", 10_000);

      const seen = new Map<string, ChatSummary>();
      for (const cap of captures) {
        for (const frame of cap.parsedFrames as Array<{ rpcId?: string; payload?: unknown }>) {
          if (frame?.rpcId === "MaZiqc") {
            const { chats } = extractGeminiChatList(frame.payload);
            for (const c of chats) {
              if (!seen.has(c.externalId)) seen.set(c.externalId, c);
            }
          }
        }
      }

      // DOM fallback if sidebar already rendered before/without MaZiqc
      if (seen.size === 0) {
        const domChats = await page.evaluate(() => {
          const links = Array.from(document.querySelectorAll('a[href*="/app/"]'));
          return links
            .map((a) => {
              const href = a.getAttribute("href") ?? "";
              const match = /\/app\/([a-zA-Z0-9_-]+)/.exec(href);
              const title = (a.textContent ?? "").trim();
              if (!match?.[1] || !title) return null;
              return { externalId: match[1], title };
            })
            .filter((x): x is { externalId: string; title: string } => x !== null);
        });
        for (const item of domChats) {
          if (!seen.has(item.externalId)) {
            seen.set(item.externalId, {
              externalId: item.externalId,
              title: item.title,
              updatedAt: new Date().toISOString(),
              sourceUrl: `${GEMINI_APP_URL}/${item.externalId}`,
            });
          }
        }
      }

      const list = Array.from(seen.values());
      return options.limit ? list.slice(0, options.limit) : list;
    } finally {
      page.off("response", onResponse);
    }
  }

  async extractChat(
    page: Page,
    summary: ChatSummary,
    options: ExtractChatOptions = { downloadAssets: true },
  ): Promise<ExtractedChatPayload> {
    const captures: RawBatchExecuteCapture[] = [];
    const onResponse = createBatchExecuteListener(["hNvQHb"], captures);
    page.on("response", onResponse);

    try {
      const targetUrl = summary.sourceUrl ?? `${GEMINI_APP_URL}/${summary.externalId}`;
      await page.goto(targetUrl, { waitUntil: "domcontentloaded", timeout: 45_000 });
      await waitForRpcOrTimeout(captures, "hNvQHb", 12_000);
      await page.waitForTimeout(1000);

      let nodes: ChatDocumentJson["nodes"] = {};
      let rootIds: string[] = [];
      let activeLeafId: string | null = null;
      const unknownBlocks: UnknownBlock[] = [];

      for (const cap of captures) {
        for (const frame of cap.parsedFrames as Array<{ rpcId?: string; payload?: unknown }>) {
          if (frame?.rpcId === "hNvQHb") {
            const extracted = extractGeminiTurns(frame.payload);
            if (Object.keys(extracted.nodes).length > 0) {
              nodes = extracted.nodes;
              rootIds = extracted.rootIds;
              activeLeafId = extracted.activeLeafId;
            }
            unknownBlocks.push(...extracted.unknownBlocks);
          }
        }
      }

      // DOM fallback for Canvas, dynamic SVG/HTML widgets, and media URLs
      const domSnapshot = await collectDomFallback(page);
      const widgets: ExtractedWidget[] = [];

      for (let i = 0; i < domSnapshot.canvasBlocks.length; i++) {
        const block = domSnapshot.canvasBlocks[i]!;
        const htmlContent = wrapSnippetAsHtml(block.content, block.title);
        const hash = sha256Hex(htmlContent);
        widgets.push({
          id: `canvas_${i}`,
          sha256: hash,
          title: block.title,
          kind: block.kind,
          htmlContent,
          relativePath: `widgets/${hash}.html`,
        });
      }

      for (let i = 0; i < domSnapshot.svgBlocks.length; i++) {
        const block = domSnapshot.svgBlocks[i]!;
        const htmlContent = wrapSnippetAsHtml(block.svg, block.title);
        const hash = sha256Hex(htmlContent);
        widgets.push({
          id: `svg_${i}`,
          sha256: hash,
          title: block.title,
          kind: "svg",
          htmlContent,
          relativePath: `widgets/${hash}.html`,
        });
      }

      const assets: DownloadedAsset[] = [];
      if (options.downloadAssets) {
        const downloaded = await downloadAuthenticatedMedia(page, domSnapshot.mediaUrls);
        assets.push(...downloaded);
      }

      const now = new Date().toISOString();
      const pageTitle = (await page.title().catch(() => "")) || summary.title;

      const chatWithoutHash: Omit<ChatDocumentJson, "content_hash"> = {
        schema_version: 1,
        id: `gemini_${summary.externalId}`,
        external_id: summary.externalId,
        provider: "gemini",
        title: summary.title || pageTitle,
        model: null,
        created_at: summary.updatedAt || now,
        updated_at: summary.updatedAt || now,
        source_url: targetUrl,
        root_ids: rootIds,
        active_leaf_id: activeLeafId,
        nodes,
        ...(unknownBlocks.length > 0 ? { unknown_blocks: unknownBlocks } : {}),
      };

      const chat: ChatDocumentJson = {
        ...chatWithoutHash,
        content_hash: computeCanonicalChatHash(chatWithoutHash),
      };

      return {
        chat,
        assets,
        widgets,
        rawCaptures: captures,
        domFallbackSnapshot: {
          capturedAt: now,
          url: targetUrl,
          canvasBlocks: domSnapshot.canvasBlocks,
          svgBlocks: domSnapshot.svgBlocks,
        },
      };
    } finally {
      page.off("response", onResponse);
    }
  }
}

function createBatchExecuteListener(
  targetRpcs: string[],
  out: RawBatchExecuteCapture[],
): (res: Response) => Promise<void> {
  return async (res: Response) => {
    const url = res.url();
    if (!url.includes("/batchexecute")) return;
    try {
      const rawText = await res.text();
      const parsedFrames = parseBatchExecuteResponse(rawText);
      const matched = parsedFrames.filter((f) => targetRpcs.includes(f.rpcId));
      if (matched.length > 0) {
        out.push({
          rpcId: matched.map((m) => m.rpcId).join(","),
          url,
          capturedAt: new Date().toISOString(),
          rawText,
          parsedFrames: matched,
        });
      }
    } catch {
      // Response body may be unavailable on aborted navigations
    }
  };
}

async function waitForRpcOrTimeout(
  captures: RawBatchExecuteCapture[],
  rpcId: string,
  timeoutMs: number,
): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (captures.some((c) => c.rpcId.includes(rpcId))) {
      return;
    }
    await new Promise((r) => setTimeout(r, 250));
  }
}

async function collectDomFallback(page: Page): Promise<{
  canvasBlocks: Array<{ title?: string; content: string; kind: "canvas" | "html" }>;
  svgBlocks: Array<{ title?: string; svg: string }>;
  mediaUrls: string[];
}> {
  const domData = await page.evaluate(() => {
    const canvasBlocks: Array<{ title?: string; content: string; kind: "canvas" | "html" }> = [];
    const svgBlocks: Array<{ title?: string; svg: string }> = [];
    const mediaUrls = new Set<string>();

    // Canvas / Artifact immersive panels
    const immersivePanels = document.querySelectorAll(
      '[data-test-id*="immersive"], [class*="immersive"], [class*="canvas-container"]',
    );
    immersivePanels.forEach((el, idx) => {
      const html = el.innerHTML.trim();
      if (html.length > 0) {
        canvasBlocks.push({
          title: el.getAttribute("aria-label") ?? `Canvas ${idx + 1}`,
          content: html,
          kind: "canvas",
        });
      }
    });

    // Large inline SVG visualizations (skip small UI icons <= 48px)
    document.querySelectorAll("main svg, article svg").forEach((svg, idx) => {
      const rect = svg.getBoundingClientRect();
      if (rect.width > 80 && rect.height > 80) {
        svgBlocks.push({
          title: svg.getAttribute("aria-label") ?? `SVG ${idx + 1}`,
          svg: svg.outerHTML,
        });
      }
    });

    // User attachments & generated images
    document.querySelectorAll("main img").forEach((img) => {
      const src = img.getAttribute("src");
      if (src && (src.startsWith("https://") || src.startsWith("blob:"))) {
        if (!src.includes("googleusercontent.com/a/")) {
          mediaUrls.add(src);
        }
      }
    });

    return {
      canvasBlocks,
      svgBlocks,
      mediaUrls: Array.from(mediaUrls),
    };
  });

  // Capture inline <mini-app> / Canvas sandboxed iframes served from scf.usercontent.goog
  const seenTitles = new Set(domData.canvasBlocks.map((b) => b.title).filter(Boolean));
  let miniIdx = 0;
  for (const frame of page.frames()) {
    const frameUrl = frame.url();
    if (!frameUrl.includes("scf.usercontent.goog")) continue;
    try {
      const captured = await frame.evaluate(() => {
        const clone = document.documentElement.cloneNode(true) as HTMLElement;
        clone.querySelectorAll('[data-bard-client-injected="true"]').forEach((el) => el.remove());
        const bodyText = (document.body?.innerText || "").trim();
        return {
          title: (document.title || "").trim(),
          html: "<!DOCTYPE html>\n" + clone.outerHTML,
          hasContent: bodyText.length > 0 || document.querySelectorAll("canvas, svg, input").length > 0,
        };
      });
      if (!captured.hasContent || captured.html.length < 120) continue;
      miniIdx += 1;
      const title = captured.title || `Mini App ${miniIdx}`;
      if (seenTitles.has(title)) continue;
      seenTitles.add(title);
      domData.canvasBlocks.push({
        title,
        content: captured.html,
        kind: "html",
      });
    } catch {
      // Cross-origin or detached iframe — skip safely
    }
  }

  return domData;
}

function normalizeFullSizeMediaUrl(rawUrl: string): string {
  try {
    const parsed = new URL(rawUrl);
    const host = parsed.hostname;
    const isFifeHost =
      (host.startsWith("lh") && host.endsWith(".googleusercontent.com")) ||
      host.endsWith(".ggpht.com");
    if (!isFifeHost) return rawUrl;

    const qIdx = rawUrl.indexOf("?");
    const base = qIdx >= 0 ? rawUrl.slice(0, qIdx) : rawUrl;
    const query = qIdx >= 0 ? rawUrl.slice(qIdx) : "";
    const slashIdx = base.lastIndexOf("/");
    const prefix = base.slice(0, slashIdx + 1);
    const lastSeg = base.slice(slashIdx + 1);
    if (!lastSeg) return rawUrl;

    const eqIdx = lastSeg.indexOf("=");
    if (eqIdx >= 0) {
      const idPart = lastSeg.slice(0, eqIdx);
      const params = lastSeg.slice(eqIdx + 1);
      const looksFife =
        params.length > 0 &&
        params.split("-").every((tok) => /^[swhcpknrfdlbgovm]/.test(tok));
      return `${prefix}${looksFife ? idPart : lastSeg}=s0${query}`;
    }
    return `${prefix}${lastSeg}=s0${query}`;
  } catch {
    return rawUrl;
  }
}

async function downloadAuthenticatedMedia(
  page: Page,
  urls: string[],
): Promise<DownloadedAsset[]> {
  const assets: DownloadedAsset[] = [];
  const seenHashes = new Set<string>();

  for (let i = 0; i < urls.length; i++) {
    const rawUrl = urls[i]!;
    if (!rawUrl.startsWith("https://")) continue;

    try {
      const fullUrl = normalizeFullSizeMediaUrl(rawUrl);
      let response = await page.context().request.get(fullUrl, { timeout: 20_000 });
      if (!response.ok() && fullUrl !== rawUrl) {
        response = await page.context().request.get(rawUrl, { timeout: 20_000 });
      }
      if (!response.ok()) continue;

      const bytes = new Uint8Array(await response.body());
      const hash = sha256Hex(bytes);
      if (seenHashes.has(hash)) continue;
      seenHashes.add(hash);

      const mimeType = response.headers()["content-type"]?.split(";")[0]?.trim() || "application/octet-stream";
      const ext = extFromMime(mimeType, rawUrl);
      const filename = `${hash}.${ext}`;

      assets.push({
        id: `asset_${i}`,
        sha256: hash,
        filename,
        mimeType,
        sizeBytes: bytes.byteLength,
        relativePath: `assets/media/${filename}`,
        bytes,
      });
    } catch {
      // Skip transient failed media downloads without aborting the chat
    }
  }

  return assets;
}

function extFromMime(mime: string, url: string): string {
  if (mime === "image/png") return "png";
  if (mime === "image/jpeg") return "jpg";
  if (mime === "image/webp") return "webp";
  if (mime === "image/svg+xml") return "svg";
  if (mime === "application/pdf") return "pdf";
  const urlExt = path.extname(new URL(url).pathname).replace(".", "").toLowerCase();
  return urlExt || "bin";
}

function wrapSnippetAsHtml(body: string, title?: string): string {
  const safeTitle = (title ?? "Widget").replace(/[<>&"]/g, "");
  return `<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1.0" />
<title>${safeTitle}</title>
</head>
<body>
${body}
</body>
</html>
`;
}
