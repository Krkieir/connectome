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

function extFromMimeOrName(mime: string, nameOrUrl: string): string {
  const lower = (mime.split(";")[0] ?? mime).trim().toLowerCase();
  const map: Record<string, string> = {
    "image/jpeg": "jpeg",
    "image/png": "png",
    "image/webp": "webp",
    "image/gif": "gif",
    "image/svg+xml": "svg",
    "application/pdf": "pdf",
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document": "docx",
    "application/msword": "doc",
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet": "xlsx",
    "application/vnd.ms-excel": "xls",
    "application/vnd.openxmlformats-officedocument.presentationml.presentation": "pptx",
    "text/plain": "txt",
    "text/markdown": "md",
    "text/csv": "csv",
    "application/json": "json",
    "audio/mpeg": "mp3",
    "audio/wav": "wav",
    "video/mp4": "mp4",
    "video/webm": "webm",
  };
  if (map[lower]) return map[lower]!;
  const pathOnly = nameOrUrl.split("?")[0] ?? nameOrUrl;
  const dot = pathOnly.lastIndexOf(".");
  if (dot >= 0 && dot < pathOnly.length - 1) {
    const ext = pathOnly.slice(dot + 1).toLowerCase();
    if (/^[a-z0-9]{1,10}$/.test(ext)) return ext;
  }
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

function inferDeepSeekMime(file: { mime_type?: string; content_type?: string; is_image?: boolean }, filename: string): string {
  const explicit = (file.mime_type || file.content_type || "").trim();
  if (explicit) return explicit;
  const ext = filename.split(".").pop()?.toLowerCase() ?? "";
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
    case "docx":
      return "application/vnd.openxmlformats-officedocument.wordprocessingml.document";
    case "doc":
      return "application/msword";
    case "xlsx":
      return "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
    case "xls":
      return "application/vnd.ms-excel";
    case "pptx":
      return "application/vnd.openxmlformats-officedocument.presentationml.presentation";
    case "txt":
    case "log":
      return "text/plain";
    case "md":
      return "text/markdown";
    case "csv":
      return "text/csv";
    case "json":
      return "application/json";
    default:
      return file.is_image ? "image/jpeg" : "application/octet-stream";
  }
}

/**
 * DeepSeek CDP adapter (uses the live authenticated browser session at chat.deepseek.com).
 * API endpoints verified read-only against a live session:
 *   - GET /api/v0/chat_session/fetch_page?count=20
 *   - GET /api/v0/chat/history_messages?chat_session_id=<uuid>
 */
export class DeepSeekAdapter implements ProviderAdapter {
  readonly provider = "deepseek" as const;

  async listChats(page: Page, options?: ListChatsOptions): Promise<ChatSummary[]> {
    const limit = options?.limit ?? 100;
    const raw = await page.evaluate(async (maxCount: number) => {
      let token: string | null = null;
      try {
        const stored = localStorage.getItem("userToken");
        token = stored ? JSON.parse(stored).value ?? null : null;
      } catch {
        token = null;
      }
      const headers: Record<string, string> = token ? { Authorization: `Bearer ${token}` } : {};
      const collected: Array<{
        id: string;
        title?: string;
        updated_at?: number;
        pinned?: boolean;
      }> = [];
      const seen = new Set<string>();
      let cursorUpdatedAt: number | null = null;
      let cursorPinned = false;

      for (let pageIdx = 0; pageIdx < 50 && collected.length < maxCount; pageIdx++) {
        const url: string =
          cursorUpdatedAt !== null
            ? `/api/v0/chat_session/fetch_page?count=20&lte_cursor.updated_at=${encodeURIComponent(String(cursorUpdatedAt))}&lte_cursor.pinned=${cursorPinned}`
            : `/api/v0/chat_session/fetch_page?count=20`;
        const resp: Response = await fetch(url, { headers, credentials: "include" });
        if (!resp.ok) {
          throw new Error(`DeepSeek fetch_page HTTP ${resp.status}`);
        }
        const json: { data?: { biz_data?: { chat_sessions?: Array<{ id?: string; title?: string; updated_at?: number; pinned?: boolean }>; has_more?: boolean } } } = await resp.json();
        const biz = json?.data?.biz_data;
        const items = Array.isArray(biz?.chat_sessions) ? biz.chat_sessions : [];
        if (items.length === 0) break;
        let added = 0;
        for (const it of items) {
          const id = it?.id ? String(it.id) : "";
          if (id && !seen.has(id)) {
            seen.add(id);
            collected.push({ id, title: it.title, updated_at: it.updated_at, pinned: Boolean(it.pinned) });
            added++;
          }
        }
        const last = items[items.length - 1];
        if (!biz?.has_more || added === 0 || typeof last?.updated_at !== "number") break;
        cursorUpdatedAt = last.updated_at;
        cursorPinned = Boolean(last.pinned);
      }
      return collected.slice(0, maxCount);
    }, limit);

    return raw.map((item) => ({
      externalId: item.id,
      title: item.title?.trim() || "DeepSeek Chat",
      sourceUrl: `https://chat.deepseek.com/a/chat/s/${item.id}`,
      updatedAt:
        typeof item.updated_at === "number" && item.updated_at > 0
          ? new Date(item.updated_at * 1000).toISOString()
          : new Date().toISOString(),
    }));
  }

  async extractChat(
    page: Page,
    summary: ChatSummary,
    options?: ExtractChatOptions,
  ): Promise<ExtractedChatPayload> {
    const rawJson = await page.evaluate(async (chatId: string) => {
      let token: string | null = null;
      try {
        const stored = localStorage.getItem("userToken");
        token = stored ? JSON.parse(stored).value ?? null : null;
      } catch {
        token = null;
      }
      const headers: Record<string, string> = token ? { Authorization: `Bearer ${token}` } : {};
      const resp = await fetch(
        `/api/v0/chat/history_messages?chat_session_id=${encodeURIComponent(chatId)}`,
        { headers, credentials: "include" },
      );
      if (!resp.ok) {
        throw new Error(`DeepSeek history_messages HTTP ${resp.status}`);
      }
      return resp.json();
    }, summary.externalId);

    const biz = (rawJson as {
      data?: {
        biz_data?: {
          chat_session?: { inserted_at?: number; updated_at?: number; model_type?: string };
          chat_messages?: Array<{
            message_id?: number;
            parent_id?: number | null;
            role?: string;
            model?: string;
            inserted_at?: number;
            search_enabled?: boolean;
            fragments?: Array<{
              type?: string;
              content?: string;
              elapsed_secs?: number;
              queries?: Array<string | { query?: string }>;
              results?: Array<{
                url?: string;
                title?: string;
                snippet?: string;
                cite_index?: number;
                site_name?: string;
                published_at?: unknown;
              }>;
              files?: Array<{
                id?: string | number;
                file_id?: string | number;
                file_name?: string;
                name?: string;
                filename?: string;
                file_size?: number;
                size?: number;
                mime_type?: string;
                content_type?: string;
                is_image?: boolean;
                download_url?: string;
                file_url?: string;
                url?: string;
                preview_url?: string;
                signed_url?: string;
              }>;
            }>;
          }>;
        };
      };
    })?.data?.biz_data;
    const msgs = Array.isArray(biz?.chat_messages) ? biz.chat_messages : [];
    const nodes: Record<string, MessageNodeJson> = {};
    const rootIds: string[] = [];
    const assets: DownloadedAsset[] = [];

    for (const m of msgs) {
      const id = `ds_${m.message_id ?? Object.keys(nodes).length}`;
      const parentId = m.parent_id != null ? `ds_${m.parent_id}` : null;
      const frags = Array.isArray(m.fragments) ? m.fragments : [];
      const thinkingParts: string[] = [];
      const contentParts: string[] = [];
      const attachments: AttachmentRefJson[] = [];
      const filesMeta: unknown[] = [];
      const unavailableAttachments: Array<{ id: string; filename: string; mime_type: string; reason: string }> = [];
      const citations: Array<Record<string, unknown>> = [];
      const searchQueries: string[] = [];
      const tips: string[] = [];
      let thinkingElapsedSecs = 0;

      for (const f of frags) {
        const ft = (f.type ?? "").toUpperCase();
        if (ft === "THINK") {
          if (f.content?.trim()) thinkingParts.push(f.content.trim());
          if (typeof f.elapsed_secs === "number" && Number.isFinite(f.elapsed_secs) && f.elapsed_secs > 0) {
            thinkingElapsedSecs += f.elapsed_secs;
          }
        } else if (ft === "REQUEST" || ft === "RESPONSE") {
          if (f.content?.trim()) contentParts.push(f.content.trim());
        } else if (ft === "SEARCH") {
          for (const q of f.queries ?? []) {
            const qs = (typeof q === "string" ? q : q?.query ?? "").trim();
            if (qs && !searchQueries.includes(qs)) searchQueries.push(qs);
          }
          for (const res of f.results ?? []) {
            const url = (res.url ?? "").trim();
            if (!url) continue;
            const citeIdx = typeof res.cite_index === "number" ? res.cite_index : undefined;
            if (citations.some((c) => c.url === url && c.cite_index === citeIdx)) continue;
            const obj: Record<string, unknown> = { url };
            if (res.title?.trim()) obj.title = res.title.trim();
            if (res.snippet?.trim()) obj.snippet = res.snippet.trim();
            if (citeIdx !== undefined) obj.cite_index = citeIdx;
            if (res.site_name?.trim()) obj.site_name = res.site_name.trim();
            if (res.published_at != null) obj.published_at = res.published_at;
            citations.push(obj);
          }
        } else if (ft === "TIP") {
          if (f.content?.trim()) tips.push(f.content.trim());
        } else if (ft === "FILE") {
          const arr = Array.isArray(f.files) ? f.files : [];
          for (let fi = 0; fi < arr.length; fi++) {
            const file = arr[fi]!;
            filesMeta.push(file);
            const name = (file.file_name || file.name || file.filename || "").trim();
            if (name) {
              contentParts.push(`*[File: ${name}]*`);
              const rawId = file.id ?? file.file_id;
              const explicitId = rawId != null ? String(rawId).trim() : "";
              const fileId = explicitId || `${id}_file_${fi}`;
              const directUrl = [file.download_url, file.file_url, file.url, file.preview_url, file.signed_url]
                .find((u): u is string => typeof u === "string" && (u.startsWith("https://") || u.startsWith("http://")))
                ?.trim() ?? "";
              const mimeType = inferDeepSeekMime(file, name);
              const sizeBytes = typeof file.file_size === "number" ? file.file_size : typeof file.size === "number" ? file.size : 0;

              if (options?.downloadAssets) {
                if (!explicitId && !directUrl) {
                  unavailableAttachments.push({
                    id: fileId,
                    filename: name,
                    mime_type: mimeType,
                    reason: "У вложения DeepSeek отсутствует идентификатор файла (id)",
                  });
                  continue;
                }
                try {
                  const dl = await page.evaluate(
                    async (args: { fileId: string; hasExplicitId: boolean; chatId: string; directUrl: string }) => {
                      let token: string | null = null;
                      try {
                        const stored = localStorage.getItem("userToken");
                        token = stored ? JSON.parse(stored).value ?? null : null;
                      } catch {
                        token = null;
                      }
                      const authHeaders: Record<string, string> = token ? { Authorization: `Bearer ${token}` } : {};
                      const extractUrl = (obj: unknown): string | null => {
                        if (!obj || typeof obj !== "object") return null;
                        const rec = obj as Record<string, unknown>;
                        for (const key of ["download_url", "file_url", "url", "preview_url", "signed_url"]) {
                          const val = rec[key];
                          if (typeof val === "string") {
                            const t = val.trim();
                            if (t.startsWith("https://") || t.startsWith("http://")) return t;
                            if (t.startsWith("/") && !t.startsWith("//")) return `${location.origin}${t}`;
                          }
                        }
                        for (const nested of ["file", "file_info", "data"]) {
                          const got = extractUrl(rec[nested]);
                          if (got) return got;
                        }
                        return null;
                      };
                      const tryFetch = async (url: string): Promise<{ ok: true; ct: string; bytes: number[] } | { ok: false; reason: string; notFound?: boolean }> => {
                        const sameOrigin = (() => {
                          try {
                            const h = new URL(url, location.origin).hostname;
                            return h === "chat.deepseek.com" || h.endsWith(".deepseek.com");
                          } catch {
                            return false;
                          }
                        })();
                        const r = await fetch(url, sameOrigin ? { headers: authHeaders, credentials: "include" } : { credentials: "omit" });
                        if (r.status === 404 || r.status === 410) {
                          return { ok: false, reason: "Файл удалён или срок хранения на сервере DeepSeek истёк", notFound: true };
                        }
                        if (!r.ok) {
                          return { ok: false, reason: `HTTP ${r.status}` };
                        }
                        const ct = (r.headers.get("content-type") ?? "application/octet-stream").split(";")[0]!.trim();
                        if (ct === "text/html" || ct === "application/xhtml+xml") {
                          return { ok: false, reason: `Некорректный тип медиа (${ct})` };
                        }
                        const buf = new Uint8Array(await r.arrayBuffer());
                        if (buf.length === 0) return { ok: false, reason: "Пустой ответ" };
                        if (sameOrigin && url.includes("/api/") && ct.toLowerCase().includes("json")) {
                          try {
                            const text = new TextDecoder().decode(buf);
                            const env = JSON.parse(text) as { code?: number; msg?: string };
                            if (typeof env.code === "number" && env.code !== 0) {
                              return { ok: false, reason: env.msg || `DeepSeek code=${env.code}` };
                            }
                          } catch {
                            // Keep bytes if not an error envelope
                          }
                        }
                        return { ok: true, ct, bytes: Array.from(buf) };
                      };

                      let lastReason = "Файл удалён или срок хранения на сервере DeepSeek истёк";
                      if (args.directUrl) {
                        const res = await tryFetch(args.directUrl);
                        if (res.ok) return res;
                        lastReason = res.reason;
                      }
                      if (args.hasExplicitId) {
                        let resolvedUrl: string | null = null;
                        const prevResp = await fetch(
                          `/api/v0/file/preview?file_id=${encodeURIComponent(args.fileId)}&chat_session_id=${encodeURIComponent(args.chatId)}`,
                          { headers: authHeaders, credentials: "include" },
                        );
                        if (prevResp.ok) {
                          const pj = (await prevResp.json()) as { code?: number; msg?: string; data?: { biz_data?: unknown } };
                          if (pj.code === 0 || pj.code === undefined) {
                            resolvedUrl = extractUrl(pj?.data?.biz_data);
                          } else if (pj.msg) {
                            lastReason = pj.msg;
                          }
                        } else {
                          lastReason = `preview HTTP ${prevResp.status}`;
                        }
                        if (!resolvedUrl) {
                          const fetchResp = await fetch(
                            `/api/v0/file/fetch_files?file_ids=${encodeURIComponent(args.fileId)}`,
                            { headers: authHeaders, credentials: "include" },
                          );
                          if (fetchResp.ok) {
                            const fj = (await fetchResp.json()) as { code?: number; msg?: string; data?: { biz_data?: { files?: Array<{ id?: string | number; file_id?: string | number }> } } };
                            const flist = Array.isArray(fj?.data?.biz_data?.files) ? fj.data!.biz_data!.files! : [];
                            const matched = flist.find((it) => String(it?.id ?? it?.file_id ?? "") === args.fileId) ?? flist[0];
                            resolvedUrl = extractUrl(matched);
                            if (!resolvedUrl && fj.msg) lastReason = fj.msg;
                          } else {
                            lastReason = `fetch_files HTTP ${fetchResp.status}`;
                          }
                        }
                        if (resolvedUrl) {
                          return await tryFetch(resolvedUrl);
                        }
                      }
                      return { ok: false as const, reason: lastReason };
                    },
                    { fileId, hasExplicitId: Boolean(explicitId), chatId: summary.externalId, directUrl },
                  );

                  if (dl.ok && dl.bytes.length > 0) {
                    const bytes = Uint8Array.from(dl.bytes);
                    const effectiveMime = inferMimeFromBytes(bytes, dl.ct !== "application/octet-stream" ? dl.ct : mimeType);
                    const sha256 = sha256Hex(bytes);
                    const ext = extFromMimeOrName(effectiveMime, name);
                    const relPath = `assets/media/${sha256}.${ext}`;
                    assets.push({
                      id: fileId,
                      sha256,
                      filename: name,
                      mimeType: effectiveMime,
                      sizeBytes: bytes.byteLength,
                      relativePath: relPath,
                      bytes,
                    });
                    attachments.push({
                      id: fileId,
                      sha256,
                      filename: name,
                      mime_type: effectiveMime,
                      size_bytes: bytes.byteLength,
                      relative_path: relPath,
                    });
                    continue;
                  }
                  const reason = dl.ok ? "Пустой ответ" : dl.reason;
                  console.warn(`[bulk-cdp] DeepSeek attachment unavailable (${summary.externalId} / ${name}): ${reason}`);
                  unavailableAttachments.push({ id: fileId, filename: name, mime_type: mimeType, reason });
                  continue;
                } catch (err) {
                  const reason = err instanceof Error ? err.message : String(err);
                  console.warn(`[bulk-cdp] DeepSeek attachment error (${summary.externalId} / ${name}): ${reason}`);
                  unavailableAttachments.push({ id: fileId, filename: name, mime_type: mimeType, reason });
                  continue;
                }
              }

              attachments.push({
                id: fileId,
                sha256: "",
                filename: name,
                mime_type: mimeType,
                size_bytes: sizeBytes,
                relative_path: directUrl,
              });
            }
          }
        } else if (f.content?.trim()) {
          contentParts.push(f.content.trim());
        }
      }

      citations.sort((a, b) => Number(a.cite_index ?? Number.MAX_SAFE_INTEGER) - Number(b.cite_index ?? Number.MAX_SAFE_INTEGER));

      const meta: Record<string, unknown> = {};
      if (m.model) meta.model = m.model;
      if (filesMeta.length) meta.files = filesMeta;
      if (unavailableAttachments.length) meta.unavailable_attachments = unavailableAttachments;
      if (citations.length) meta.citations = citations;
      if (searchQueries.length) meta.search_queries = searchQueries;
      if (thinkingElapsedSecs > 0) meta.thinking_elapsed_secs = thinkingElapsedSecs;
      if (tips.length) meta.tips = tips;
      if (m.search_enabled !== undefined) meta.search_enabled = m.search_enabled;

      if (!parentId) rootIds.push(id);
      nodes[id] = {
        id,
        parent_id: parentId,
        children_ids: [],
        role: (m.role ?? "").toUpperCase() === "USER" ? "user" : "assistant",
        timestamp: typeof m.inserted_at === "number" ? new Date(m.inserted_at * 1000).toISOString() : null,
        thinking: thinkingParts.length ? thinkingParts.join("\n\n") : null,
        content_md: contentParts.join("\n\n"),
        attachments,
        widgets: [],
        ...(Object.keys(meta).length ? { metadata: meta } : {}),
      };
    }

    // Same wiring as the Rust parser, so both produce identical content hashes.
    for (const id of Object.keys(nodes).sort()) {
      const parentId = nodes[id]!.parent_id;
      const parent = parentId ? nodes[parentId] : undefined;
      if (parent && !parent.children_ids.includes(id)) parent.children_ids.push(id);
    }

    // Pick the real latest leaf node (same ordering as Rust parser).
    const leaves = Object.values(nodes).filter((n) => !n.children_ids.some((c) => nodes[c]));
    leaves.sort((a, b) => {
      const ta = a.timestamp ?? "";
      const tb = b.timestamp ?? "";
      if (ta !== tb) return ta < tb ? -1 : 1;
      const na = Number.parseInt(a.id.replace(/^ds_/, ""), 10);
      const nb = Number.parseInt(b.id.replace(/^ds_/, ""), 10);
      if (Number.isFinite(na) && Number.isFinite(nb) && na !== nb) return na - nb;
      return a.id.localeCompare(b.id);
    });
    const activeLeafId = leaves.length > 0 ? leaves[leaves.length - 1]!.id : null;

    const createdAt =
      typeof biz?.chat_session?.inserted_at === "number"
        ? new Date(biz.chat_session.inserted_at * 1000).toISOString()
        : summary.updatedAt;
    const baseChat: Omit<ChatDocumentJson, "content_hash"> = {
      schema_version: 1,
      id: `deepseek_${summary.externalId}`,
      external_id: summary.externalId,
      provider: "deepseek",
      title: summary.title,
      model: biz?.chat_session?.model_type ?? null,
      created_at: createdAt,
      updated_at: summary.updatedAt,
      source_url: summary.sourceUrl ?? null,
      root_ids: rootIds,
      active_leaf_id: activeLeafId,
      nodes,
      metadata: { source_format: "deepseek_history_messages" },
    };
    const nowIso = new Date().toISOString();
    return {
      chat: { ...baseChat, content_hash: computeCanonicalChatHash(baseChat) },
      assets,
      widgets: [],
      rawCaptures: [
        {
          rpcId: "history_messages",
          url: `https://chat.deepseek.com/api/v0/chat/history_messages?chat_session_id=${summary.externalId}`,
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
