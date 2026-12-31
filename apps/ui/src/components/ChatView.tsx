import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import {
  AlertCircle,
  Bot,
  Check,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  Copy,
  CornerDownRight,
  Download,
  ExternalLink,
  FileAudio,
  FileText,
  Globe,
  Info,
  Laptop,
  Paperclip,
  Search,
  Sparkles,
  Terminal,
  Wrench,
  X,
} from "lucide-react";
import type { ApiClient } from "../api/client";
import type {
  AttachmentRef,
  ChatDocument,
  MessageNode,
  Provider,
  VerifiedCitation,
} from "../api/types";
import { extractElicitations, type InlineImageBlock } from "../utils/elicitations";
import type { SourceCitation } from "../utils/markdown";
import { createTranslator, getIntlLocale, useI18n, useTranslator } from "../i18n";
import { chatDict } from "../i18n/locales/chat";

const tStatic = createTranslator(chatDict);
import {
  BatchTagPreviewCard,
  type BatchTagMetadataPayload,
} from "./BatchTagPreviewCard";
import { GeminiSparkle } from "./GeminiSparkle";
import {
  GeminiAudioOverviewCard,
  GeminiChecklistCard,
  GeminiDeepResearchChipCard,
  GeminiDeepResearchPlanCard,
  GeminiDriveFilesRow,
  GeminiImmersiveEntryCard,
  GeminiMapsSection,
  GeminiMiniAppFallbackCard,
  GeminiVideoPlayerCard,
  GeminiYoutubeCarousel,
  extractNodeAudioOverviews,
  extractNodeDeepResearchPlan,
  extractNodeDeepResearchReport,
} from "./GeminiRichCards";
import { MarkdownView } from "./MarkdownView";
import { WidgetFrame } from "./WidgetFrame";
import type {
  AudioOverviewMeta,
  DeepResearchReportMeta,
  DriveFileMeta,
  GeneratedMusicMeta,
  GeneratedVideoMeta,
  ImmersiveCardMeta,
  MapsPlaceMeta,
  MapsRouteMeta,
  WidgetRef,
  YoutubeVideoMeta,
} from "../api/types";

export type ActiveImmersivePanel =
  | { kind: "report"; report: DeepResearchReportMeta; widgets: WidgetRef[] }
  | { kind: "widget"; card: ImmersiveCardMeta; widget: WidgetRef };

const CHAT_WINDOW_INITIAL_MOBILE = 16;
const CHAT_WINDOW_INITIAL_DESKTOP = 24;
const CHAT_WINDOW_STEP = 20;

function initialChatWindow(): number {
  if (typeof window !== "undefined" && window.innerWidth <= 640) {
    return CHAT_WINDOW_INITIAL_MOBILE;
  }
  return CHAT_WINDOW_INITIAL_DESKTOP;
}

const SYNTHETIC_IMAGE_RE = /^image_\d+\.(?:jpg|jpeg|png|webp)$/i;

function isHtmlDocumentMarkdown(md: string): boolean {
  let s = md.trimStart();
  const fenceMatch = /^```(?:html|htm)?\s*/i.exec(s);
  if (fenceMatch) s = s.slice(fenceMatch[0].length).trimStart();
  const lower = s.toLowerCase();
  return lower.startsWith("<!doctype html") || lower.startsWith("<html");
}

function GeminiInlineImage({
  image,
  onOpenLightbox,
}: {
  image: InlineImageBlock;
  onOpenLightbox: (url: string) => void;
}) {
  const t = useTranslator(chatDict);
  const [orientation, setOrientation] = useState<"portrait" | "landscape" | null>(null);
  const [failed, setFailed] = useState(false);

  if (failed) {
    const label = image.caption ?? image.alt;
    return label ? (
      <p className="gem-inline-caption">🖼 {label}</p>
    ) : null;
  }

  const cls = [
    "gem-inline-figure",
    image.kind === "generated"
      ? "gem-inline-figure--generated"
      : "gem-inline-figure--search",
    orientation ? `is-${orientation}` : "",
  ]
    .filter(Boolean)
    .join(" ");

  return (
    <figure className={cls}>
      <button
        type="button"
        className="gem-inline-img-btn"
        onClick={() => onOpenLightbox(image.url)}
        title={image.alt || image.caption || t("openImage")}
      >
        <img
          src={image.url}
          alt={image.alt || image.caption || ""}
          loading="lazy"
          decoding="async"
          onLoad={(e) => {
            const { naturalWidth, naturalHeight } = e.currentTarget;
            if (naturalWidth > 0 && naturalHeight > 0) {
              setOrientation(naturalHeight > naturalWidth ? "portrait" : "landscape");
            }
          }}
          onError={() => setFailed(true)}
        />
      </button>
      {image.caption && (
        <figcaption className="gem-inline-caption">{image.caption}</figcaption>
      )}
    </figure>
  );
}

interface UnavailableAttachment {
  id?: string;
  filename?: string;
  reason?: string;
  mime_type?: string;
}

interface ToolCallMeta {
  name?: string;
  args?: Record<string, unknown>;
}

function summarizeToolCallArg(tc: ToolCallMeta): string | null {
  const args = tc.args;
  if (!args || typeof args !== "object") return null;
  if (typeof args.toolSummary === "string" && args.toolSummary.trim()) {
    return args.toolSummary.trim();
  }
  if (typeof args.Path === "string" && args.Path.trim()) {
    const parts = args.Path.replace(/\\/g, "/").split("/");
    return parts[parts.length - 1] || args.Path;
  }
  if (typeof args.CommandLine === "string" && args.CommandLine.trim()) {
    return args.CommandLine.trim().slice(0, 48);
  }
  if (typeof args.query === "string" && args.query.trim()) {
    return args.query.trim().slice(0, 40);
  }
  return null;
}

function isEmptyOrRemoteSynthetic(att: AttachmentRef): boolean {
  const isRemote = /^https?:\/\//i.test(att.relative_path);
  return SYNTHETIC_IMAGE_RE.test(att.filename) && (att.size_bytes === 0 || isRemote || !att.sha256);
}

function displayAttachmentFilename(att: AttachmentRef): string {
  const m = /^image_(\d+)\.jpg$/i.exec(att.filename);
  if (!m || att.mime_type.startsWith("image/")) {
    return att.filename;
  }
  const dot = att.relative_path.lastIndexOf(".");
  if (dot > 0 && dot < att.relative_path.length - 1) {
    const ext = att.relative_path.slice(dot + 1).toLowerCase();
    if (ext && ext !== "jpg" && ext !== "jpeg" && ext !== "bin" && /^[a-z0-9]{1,10}$/.test(ext)) {
      return `document_${m[1]}.${ext}`;
    }
  }
  if (att.mime_type === "application/pdf") return `document_${m[1]}.pdf`;
  return att.filename;
}

function docBadgeLabel(att: AttachmentRef, displayName: string): string {
  const lower = displayName.toLowerCase();
  const dot = lower.lastIndexOf(".");
  if (dot > 0 && dot < lower.length - 1) {
    return lower.slice(dot + 1).toUpperCase().slice(0, 5);
  }
  if (att.mime_type === "application/pdf") return "PDF";
  if (att.mime_type.includes("wordprocessingml") || att.mime_type === "application/msword") return "DOCX";
  if (att.mime_type.includes("spreadsheetml") || att.mime_type === "application/vnd.ms-excel") return "XLSX";
  if (att.mime_type.includes("presentationml") || att.mime_type === "application/vnd.ms-powerpoint") return "PPTX";
  return "FILE";
}

function ProviderAvatar({ provider }: { provider: Provider }) {
  if (provider === "gemini" || provider === "connectome") {
    return <GeminiSparkle size={22} />;
  }
  const map: Record<string, { label: string; title: string }> = {
    deepseek: { label: "DS", title: "DeepSeek" },
    perplexity: { label: "Px", title: "Perplexity" },
    grok: { label: "Gk", title: "Grok" },
    chatgpt: { label: "G", title: "ChatGPT" },
    antigravity: { label: "Ag", title: "Antigravity" },
    claude: { label: "Cl", title: "Claude" },
  };
  const entry = map[provider];
  if (!entry) return <Bot size={18} />;
  return (
    <span className={`provider-avatar-mark provider-avatar-${provider}`} title={entry.title}>
      {entry.label}
    </span>
  );
}

function formatDuration(secs: number): string {
  if (!Number.isFinite(secs) || secs <= 0) return "";
  if (secs < 60) return tStatic("durationSeconds", { s: Math.max(1, Math.round(secs)) });
  const m = Math.floor(secs / 60);
  const s = Math.round(secs % 60);
  return s > 0
    ? tStatic("durationMinutesSeconds", { m, s })
    : tStatic("durationMinutes", { m });
}

function hostFromUrl(url: string): string {
  try {
    return new URL(url).hostname.replace(/^www\./, "");
  } catch {
    return url;
  }
}

function AttachmentGallery({
  attachments,
  client,
  onOpenLightbox,
  sourceUrl,
  timestamp,
}: {
  attachments: AttachmentRef[];
  client: ApiClient;
  onOpenLightbox: (url: string) => void;
  sourceUrl?: string | null;
  timestamp?: string | null;
}) {
  const t = useTranslator(chatDict);
  const intlLocale = getIntlLocale();
  const [failedIds, setFailedIds] = useState<Record<string, boolean>>({});

  const visible = useMemo(() => {
    const seenSha = new Set<string>();
    return attachments.filter((att) => {
      if (isEmptyOrRemoteSynthetic(att)) return false;
      if (att.sha256) {
        if (seenSha.has(att.sha256)) return false;
        seenSha.add(att.sha256);
      }
      if (failedIds[att.id] && SYNTHETIC_IMAGE_RE.test(att.filename)) {
        return false;
      }
      return true;
    });
  }, [attachments, failedIds]);

  if (visible.length === 0) return null;

  return (
    <div className="attachments-row">
      {visible.map((att) => {
        const isRemote = /^https?:\/\//i.test(att.relative_path);
        const hasLocalBytes = att.size_bytes > 0 || (!!att.sha256 && !isRemote);
        const mimeLower = att.mime_type.toLowerCase();
        const url = att.relative_path && !isRemote ? client.mediaUrl(att.relative_path) : "";
        const isImg =
          mimeLower.startsWith("image/") &&
          !!url &&
          hasLocalBytes &&
          !failedIds[att.id];

        if (isImg && url) {
          return (
            <button
              key={att.id}
              type="button"
              className="attachment-thumb"
              onClick={() => onOpenLightbox(url)}
            >
              <img
                src={url}
                alt={att.filename}
                loading="lazy"
                decoding="async"
                onError={() =>
                  setFailedIds((prev) => (prev[att.id] ? prev : { ...prev, [att.id]: true }))
                }
              />
              <span>{att.filename}</span>
            </button>
          );
        }

        if (mimeLower.startsWith("audio/") && url && hasLocalBytes) {
          return (
            <div key={att.id} className="attachment-audio-card">
              <div className="attachment-audio-head">
                <FileAudio size={14} />
                <span title={att.filename}>{att.filename}</span>
                <a href={url} download={att.filename} title={t("download")}>
                  <Download size={12} />
                </a>
              </div>
              <audio src={url} controls preload="metadata" />
            </div>
          );
        }

        if (mimeLower.startsWith("video/") && url && hasLocalBytes) {
          return (
            <div key={att.id} className="attachment-video-card">
              <video src={url} controls preload="metadata" />
              <div className="attachment-audio-head">
                <span title={att.filename}>{att.filename}</span>
                <a href={url} download={att.filename} title={t("download")}>
                  <Download size={12} />
                </a>
              </div>
            </div>
          );
        }

        const sizeLabel =
          att.size_bytes > 0
            ? att.size_bytes < 1024 * 1024
              ? `${(att.size_bytes / 1024).toFixed(1)} KB`
              : `${(att.size_bytes / (1024 * 1024)).toFixed(1)} MB`
            : "";
        const timeLabel = timestamp
          ? new Date(timestamp).toLocaleString(intlLocale, {
              day: "numeric",
              month: "short",
              hour: "2-digit",
              minute: "2-digit",
            })
          : "";
        const displayName = displayAttachmentFilename(att);
        const isDocCard =
          att.id.startsWith("chip_") ||
          mimeLower === "application/pdf" ||
          mimeLower.includes("officedocument") ||
          !url;
        const openHref = url || sourceUrl || "";

        if (isDocCard) {
          const badge = docBadgeLabel(att, displayName);
          const subtitle = [
            sizeLabel,
            !url && isRemote ? t("remoteFileNotDownloaded") : "",
            !url && !isRemote && timeLabel ? timeLabel : "",
          ]
            .filter(Boolean)
            .join(" · ");
          return (
            <div key={att.id} className="attachment-doc-card">
              <div className="attachment-doc-badge" aria-hidden="true">
                <FileText size={16} />
                <span>{badge}</span>
              </div>
              <div className="attachment-doc-meta">
                <div className="attachment-doc-title" title={displayName}>
                  {displayName}
                </div>
                {subtitle && <div className="attachment-doc-sub">{subtitle}</div>}
              </div>
              {openHref && (
                <a
                  href={openHref}
                  target="_blank"
                  rel="noopener noreferrer"
                  download={url ? displayName : undefined}
                  className="attachment-doc-open-btn"
                >
                  {t("open")}
                </a>
              )}
            </div>
          );
        }

        if (url) {
          return (
            <a
              key={att.id}
              href={url}
              target="_blank"
              rel="noopener noreferrer"
              download={att.filename}
              className="attachment-chip attachment-chip-link"
              title={`${att.filename}${att.mime_type ? ` (${att.mime_type})` : ""}${sizeLabel ? ` · ${sizeLabel}` : ""}`}
            >
              <FileText size={13} />
              <span>{att.filename}</span>
              {sizeLabel && <span className="attachment-chip-size">{sizeLabel}</span>}
              <Download size={12} />
            </a>
          );
        }
        return (
          <div key={att.id} className="attachment-chip">
            <Paperclip size={13} />
            <span>{att.filename}</span>
          </div>
        );
      })}
    </div>
  );
}

interface BranchStep {
  node: MessageNode;
  siblingsCount: number;
  siblingIndex: number;
  parentKey: string;
}

function buildActivePathSet(chat: ChatDocument): Set<string> {
  const set = new Set<string>();
  let cursor = chat.active_leaf_id;
  while (cursor) {
    if (set.has(cursor)) break;
    set.add(cursor);
    cursor = chat.nodes[cursor]?.parent_id ?? null;
  }
  return set;
}

export function ChatView({
  chat,
  widgetUrls,
  client,
  onActiveLeafChange,
  onOpenChat,
  onBatchTagApplied,
  onMenuOpenChange,
  activeReportId,
  onToggleReport,
}: {
  chat: ChatDocument;
  widgetUrls: Record<string, string>;
  client: ApiClient;
  onActiveLeafChange?: (leafId: string | null) => void;
  onOpenChat?: (chatId: string) => void;
  onBatchTagApplied?: () => void;
  onMenuOpenChange?: (open: boolean) => void;
  activeReportId?: string | null;
  onToggleReport?: (payload: ActiveImmersivePanel | null) => void;
}) {
  const { locale, intlLocale } = useI18n();
  const [branchChoices, setBranchChoices] = useState<Record<string, number>>({});
  const [expandedThinking, setExpandedThinking] = useState<Record<string, boolean>>({});
  const [expandedToolNodes, setExpandedToolNodes] = useState<Record<string, boolean>>({});
  const [expandedSources, setExpandedSources] = useState<Record<string, boolean>>({});
  const [expandedSteps, setExpandedSteps] = useState<Record<string, boolean>>({});
  const [expandedToolCallArgs, setExpandedToolCallArgs] = useState<Record<string, boolean>>({});
  const [expandedUserMsgs, setExpandedUserMsgs] = useState<Record<string, boolean>>({});
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [copiedQueryKey, setCopiedQueryKey] = useState<string | null>(null);
  const [lightboxUrl, setLightboxUrl] = useState<string | null>(null);
  const [windowSize, setWindowSize] = useState<number>(initialChatWindow);

  const scrollRef = useRef<HTMLDivElement>(null);
  const prependAnchorRef = useRef<number | null>(null);

  useLayoutEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    el.scrollTop = el.scrollHeight;
  }, [chat.id]);

  // Keep scroll position stable when older messages are prepended above the viewport.
  useLayoutEffect(() => {
    const prevHeight = prependAnchorRef.current;
    if (prevHeight === null) return;
    prependAnchorRef.current = null;
    const el = scrollRef.current;
    if (!el) return;
    el.scrollTop += el.scrollHeight - prevHeight;
  }, [windowSize]);

  const parsedNodeCache = useMemo(
    () =>
      new WeakMap<
        MessageNode,
        {
          meta: Record<string, unknown> | null;
          unavailableAtts: UnavailableAttachment[];
          internalCitations: VerifiedCitation[];
          webCitations: SourceCitation[];
          thinkingLabel: string;
          thinkingTokens: number;
          toolCalls: ToolCallMeta[];
          responseMetaLine: string | null;
          relatedQueries: string[];
          tips: string[];
          searchQueries: string[];
          researchPlan: { goals: string[]; queries: string[] } | null;
          batchTagMeta: BatchTagMetadataPayload | undefined;
          segments: ReturnType<typeof extractElicitations>["segments"];
          elicitationGroups: ReturnType<typeof extractElicitations>["groups"];
          audioOverviews: ReturnType<typeof extractNodeAudioOverviews>["items"];
          deepResearchPlan: ReturnType<typeof extractNodeDeepResearchPlan>;
          deepResearchReport: ReturnType<typeof extractNodeDeepResearchReport>["report"];
          immersiveCards: ImmersiveCardMeta[];
          youtubeVideos: YoutubeVideoMeta[];
          mapsPlaces: MapsPlaceMeta[];
          mapsRoute: MapsRouteMeta | null;
          driveFiles: DriveFileMeta[];
          remainingAttachments: AttachmentRef[];
          remainingWidgets: WidgetRef[];
        }
      >(),
    [client, chat.provider, locale],
  );

  const activeSet = useMemo(() => buildActivePathSet(chat), [chat]);

  const steps = useMemo<BranchStep[]>(() => {
    const out: BranchStep[] = [];
    if (chat.root_ids.length === 0) return out;

    const defaultRootIdx = Math.max(
      0,
      chat.root_ids.findIndex((id) => activeSet.has(id)),
    );
    const rootIdx = Math.min(
      branchChoices["__root__"] ?? defaultRootIdx,
      chat.root_ids.length - 1,
    );
    let currentId: string | undefined = chat.root_ids[rootIdx];
    let currentSiblingsCount = chat.root_ids.length;
    let currentSiblingIdx = rootIdx;
    let currentParentKey = "__root__";

    const visited = new Set<string>();
    while (currentId && !visited.has(currentId)) {
      visited.add(currentId);
      const node: MessageNode | undefined = chat.nodes[currentId];
      if (!node) break;

      out.push({
        node,
        siblingsCount: currentSiblingsCount,
        siblingIndex: currentSiblingIdx,
        parentKey: currentParentKey,
      });

      if (node.children_ids.length === 0) break;
      const defaultChildIdx = Math.max(
        0,
        node.children_ids.findIndex((id) => activeSet.has(id)),
      );
      const chosenIdx = Math.min(
        branchChoices[node.id] ?? defaultChildIdx,
        node.children_ids.length - 1,
      );
      currentParentKey = node.id;
      currentSiblingsCount = node.children_ids.length;
      currentSiblingIdx = chosenIdx;
      currentId = node.children_ids[chosenIdx];
    }

    return out;
  }, [chat, activeSet, branchChoices]);

  const currentLeafId = steps.length > 0 ? steps[steps.length - 1].node.id : null;
  useEffect(() => {
    onActiveLeafChange?.(currentLeafId);
  }, [currentLeafId, onActiveLeafChange]);

  const shiftBranch = (
    parentKey: string,
    currentIdx: number,
    count: number,
    delta: number,
  ) => {
    const next = (currentIdx + delta + count) % count;
    setBranchChoices((prev) => ({ ...prev, [parentKey]: next }));
  };

  const handleCopyMessage = async (node: MessageNode) => {
    try {
      await navigator.clipboard.writeText(node.content_md);
      setCopiedId(node.id);
      setTimeout(() => setCopiedId((id) => (id === node.id ? null : id)), 1500);
    } catch {
      // Ignore clipboard failures
    }
  };

  const handleCopyQuery = async (key: string, query: string) => {
    try {
      await navigator.clipboard.writeText(query);
      setCopiedQueryKey(key);
      setTimeout(
        () => setCopiedQueryKey((prev) => (prev === key ? null : prev)),
        1500,
      );
    } catch {
      // Ignore clipboard failures
    }
  };

  const hiddenCount = Math.max(0, steps.length - windowSize);
  const visibleSteps = hiddenCount > 0 ? steps.slice(hiddenCount) : steps;

  const loadEarlier = () => {
    if (hiddenCount <= 0) return;
    const el = scrollRef.current;
    if (el) prependAnchorRef.current = el.scrollHeight;
    setWindowSize((prev) => prev + CHAT_WINDOW_STEP);
  };

  const handleScroll = (e: React.UIEvent<HTMLDivElement>) => {
    if (hiddenCount <= 0 || prependAnchorRef.current !== null) return;
    if (e.currentTarget.scrollTop < 260) {
      prependAnchorRef.current = e.currentTarget.scrollHeight;
      setWindowSize((prev) => prev + CHAT_WINDOW_STEP);
    }
  };

  const deviceName =
    chat.metadata &&
    typeof chat.metadata === "object" &&
    !Array.isArray(chat.metadata) &&
    typeof (chat.metadata as Record<string, unknown>).device_name === "string"
      ? ((chat.metadata as Record<string, unknown>).device_name as string).trim()
      : "";

  return (
    <div ref={scrollRef} className="gem-chat-scroll" onScroll={handleScroll}>
      <div className="gem-chat-column">
        {deviceName && (
          <div className="gem-device-badge-row">
            <span
              className="gem-device-badge"
              title={tStatic("deviceBadgeTitle", { device: deviceName })}
            >
              <Laptop size={12} />
              <span>{deviceName}</span>
            </span>
          </div>
        )}
        {hiddenCount > 0 && (
          <div className="gem-load-earlier-wrap">
            <button
              type="button"
              className="gem-load-earlier-btn"
              onClick={loadEarlier}
            >
              {tStatic("loadEarlier", { count: hiddenCount })}
            </button>
          </div>
        )}
        {visibleSteps.map(({ node, siblingsCount, siblingIndex, parentKey }) => {
          const isThinkingOpen = Boolean(expandedThinking[node.id]);
          let cached = parsedNodeCache.get(node);
          if (!cached) {
            const meta =
              typeof node.metadata === "object" && node.metadata !== null
                ? (node.metadata as Record<string, unknown>)
                : null;
            const unavailableAtts = Array.isArray(meta?.unavailable_attachments)
              ? (meta.unavailable_attachments as UnavailableAttachment[])
              : [];
            const rawCitations = Array.isArray(meta?.citations)
              ? (meta.citations as Array<Record<string, unknown>>)
              : [];
            const internalCitations = rawCitations.filter(
              (c) => typeof c.chat_id === "string" && c.chat_id.length > 0,
            ) as unknown as VerifiedCitation[];
            const webCitations: SourceCitation[] = rawCitations
              .filter((c) => typeof c.url === "string" && (c.url as string).trim().length > 0)
              .map((c) => ({
                url: String(c.url),
                title: typeof c.title === "string" ? c.title : null,
                name: typeof c.name === "string" ? c.name : null,
                snippet: typeof c.snippet === "string" ? c.snippet : null,
                cite_index: typeof c.cite_index === "number" ? c.cite_index : null,
                site_name: typeof c.site_name === "string" ? c.site_name : null,
              }));
            const thinkingElapsed =
              typeof meta?.thinking_elapsed_secs === "number"
                ? meta.thinking_elapsed_secs
                : null;
            const thinkingLabel =
              thinkingElapsed && thinkingElapsed > 0
                ? tStatic("thinkingWithDuration", { duration: formatDuration(thinkingElapsed) })
                : tStatic("showThinking");
            const toolCalls = Array.isArray(meta?.tool_calls)
              ? (meta.tool_calls as ToolCallMeta[])
              : [];
            const usageMeta =
              meta?.usage && typeof meta.usage === "object"
                ? (meta.usage as Record<string, unknown>)
                : null;
            const thinkingTokens =
              typeof usageMeta?.thinking_tokens === "number" ? usageMeta.thinking_tokens : 0;
            const durationSecs =
              typeof meta?.duration_seconds === "number" ? meta.duration_seconds : null;
            const responseMetaParts: string[] = [];
            if (durationSecs && durationSecs > 0) {
              responseMetaParts.push(tStatic("metaSeconds", { value: durationSecs.toFixed(1) }));
            }
            if (usageMeta) {
              const totalTok =
                typeof usageMeta.total_tokens === "number"
                  ? usageMeta.total_tokens
                  : (typeof usageMeta.input_tokens === "number" ? usageMeta.input_tokens : 0) +
                    (typeof usageMeta.output_tokens === "number" ? usageMeta.output_tokens : 0);
              if (totalTok > 0) {
                responseMetaParts.push(
                  tStatic("metaTokens", { value: totalTok.toLocaleString(intlLocale) }),
                );
              }
              if (thinkingTokens > 0) {
                responseMetaParts.push(
                  tStatic("metaThinkingTokens", { value: thinkingTokens.toLocaleString(intlLocale) }),
                );
              }
            }
            const responseMetaLine =
              responseMetaParts.length > 0 ? responseMetaParts.join(" · ") : null;
            const relatedQueries = Array.isArray(meta?.related_queries)
              ? (meta.related_queries as unknown[]).filter(
                  (q): q is string => typeof q === "string" && q.trim().length > 0,
                )
              : [];
            const tips = Array.isArray(meta?.tips)
              ? (meta.tips as unknown[]).filter(
                  (s): s is string => typeof s === "string" && s.trim().length > 0,
                )
              : [];
            const searchQueries = Array.isArray(meta?.search_queries)
              ? (meta.search_queries as unknown[]).filter(
                  (s): s is string => typeof s === "string" && s.trim().length > 0,
                )
              : [];
            const rawPlan =
              meta?.research_plan && typeof meta.research_plan === "object"
                ? (meta.research_plan as Record<string, unknown>)
                : null;
            const planGoals = rawPlan && Array.isArray(rawPlan.goals)
              ? rawPlan.goals.filter((g): g is string => typeof g === "string" && g.trim().length > 0)
              : [];
            const planQueries = rawPlan && Array.isArray(rawPlan.queries)
              ? rawPlan.queries.filter((q): q is string => typeof q === "string" && q.trim().length > 0)
              : [];
            const researchPlan =
              planGoals.length > 0 || planQueries.length > 0
                ? { goals: planGoals, queries: planQueries }
                : null;
            const batchTagMeta = meta?.batch_tag as BatchTagMetadataPayload | undefined;

            const isModel = node.role === "assistant";
            const isGemini = isModel && chat.provider === "gemini";
            const {
              segments,
              groups: elicitationGroups,
              inlineAttachmentIds,
            } = isGemini
              ? extractElicitations(
                  node.content_md,
                  node.attachments,
                  (rel) => client.mediaUrl(rel),
                )
              : {
                  segments:
                    isModel && node.content_md.trim()
                      ? [{ type: "markdown" as const, content: node.content_md }]
                      : [],
                  groups: [],
                  inlineAttachmentIds: [] as string[],
                };
            const {
              items: audioOverviews,
              handledAttachmentIds: audioHandledAttIds,
            } = isGemini
              ? extractNodeAudioOverviews(meta, node.content_md, node.attachments)
              : { items: [], handledAttachmentIds: new Set<string>() };
            const deepResearchPlan = isGemini ? extractNodeDeepResearchPlan(meta) : null;
            const { report: rawDeepResearchReport, reportWidgetIds } = isGemini
              ? extractNodeDeepResearchReport(
                  meta,
                  node.content_md,
                  node.timestamp,
                  node.widgets,
                )
              : { report: null, reportWidgetIds: new Set<string>() };
            const rawImmersiveCards =
              isGemini && Array.isArray(meta?.immersive_cards)
                ? (meta.immersive_cards as ImmersiveCardMeta[]).filter(
                    (c) => c && typeof c.title === "string" && typeof c.id === "string",
                  )
                : [];
            const isMisclassifiedCanvas =
              !!rawDeepResearchReport && isHtmlDocumentMarkdown(rawDeepResearchReport.content_md);
            const deepResearchReport = isMisclassifiedCanvas ? null : rawDeepResearchReport;
            const immersiveCards: ImmersiveCardMeta[] =
              isMisclassifiedCanvas && rawDeepResearchReport && rawImmersiveCards.length === 0
                ? [
                    {
                      id: rawDeepResearchReport.id,
                      title: rawDeepResearchReport.title,
                      kind: "code",
                      timestamp: rawDeepResearchReport.timestamp ?? node.timestamp,
                      widget_id:
                        node.widgets.find((w) => w.id === rawDeepResearchReport.id)?.id ??
                        node.widgets[0]?.id ??
                        null,
                    },
                  ]
                : rawImmersiveCards;
            const youtubeVideos =
              isGemini && Array.isArray(meta?.youtube_videos)
                ? (meta.youtube_videos as YoutubeVideoMeta[]).filter(
                    (v) => v && typeof v.url === "string" && typeof v.title === "string",
                  )
                : [];
            const mapsPlaces =
              isGemini && Array.isArray(meta?.maps_places)
                ? (meta.maps_places as MapsPlaceMeta[]).filter(
                    (p) => p && typeof p.name === "string",
                  )
                : [];
            const mapsRoute =
              isGemini && meta?.maps_route && typeof meta.maps_route === "object"
                ? (meta.maps_route as MapsRouteMeta)
                : null;
            const driveFiles =
              isGemini && Array.isArray(meta?.drive_files)
                ? (meta.drive_files as DriveFileMeta[]).filter(
                    (f) => f && typeof f.url === "string" && typeof f.title === "string",
                  )
                : [];
            const immersiveWidgetIds = new Set<string>(
              immersiveCards
                .map((c) => c.widget_id)
                .filter((id): id is string => typeof id === "string" && id.length > 0),
            );
            const inlineIdSet = new Set(inlineAttachmentIds);
            const inlineFilenames = new Set(
              node.attachments
                .filter((a) => inlineIdSet.has(a.id) && a.filename)
                .map((a) => a.filename),
            );
            const hasInlineImageTags = isGemini && /<Image\b/i.test(node.content_md);
            const generatedMediaAttIds = new Set<string>();
            if (Array.isArray(meta?.generated_videos)) {
              for (const v of meta.generated_videos as GeneratedVideoMeta[]) {
                if (v?.attachment_id) generatedMediaAttIds.add(v.attachment_id);
              }
            }
            if (Array.isArray(meta?.generated_music)) {
              for (const m of meta.generated_music as GeneratedMusicMeta[]) {
                if (m?.attachment_id) generatedMediaAttIds.add(m.attachment_id);
              }
            }
            const remainingAttachments = node.attachments.filter((att) => {
              if (
                inlineIdSet.has(att.id) ||
                audioHandledAttIds.has(att.id) ||
                generatedMediaAttIds.has(att.id)
              ) {
                return false;
              }
              if (deepResearchReport && deepResearchReport.id === "dr_legacy") return false;
              if (
                att.filename.startsWith("watermarked_img_") &&
                inlineFilenames.has(att.filename)
              ) {
                return false;
              }
              if (
                hasInlineImageTags &&
                (att.id.startsWith("image_agent_tag_") || att.id.startsWith("lmdx_image/"))
              ) {
                return false;
              }
              if (
                immersiveCards.length > 0 &&
                !hasInlineImageTags &&
                (SYNTHETIC_IMAGE_RE.test(att.filename) ||
                  att.id.startsWith("image_agent_tag_") ||
                  att.id.startsWith("lmdx_image/"))
              ) {
                return false;
              }
              return true;
            });
            const remainingWidgets = node.widgets.filter(
              (w) => !reportWidgetIds.has(w.id) && !immersiveWidgetIds.has(w.id),
            );
            cached = {
              meta,
              unavailableAtts,
              internalCitations,
              webCitations,
              thinkingLabel,
              thinkingTokens,
              toolCalls,
              responseMetaLine,
              relatedQueries,
              tips,
              searchQueries,
              researchPlan,
              batchTagMeta,
              segments,
              elicitationGroups,
              audioOverviews,
              deepResearchPlan,
              deepResearchReport,
              immersiveCards,
              youtubeVideos,
              mapsPlaces,
              mapsRoute,
              driveFiles,
              remainingAttachments,
              remainingWidgets,
            };
            parsedNodeCache.set(node, cached);
          }
          const { meta, unavailableAtts } = cached;

          if (node.role === "user") {
            const isLongPrompt =
              node.content_md.length > 360 || node.content_md.split("\n").length > 6;
            const isUserExpanded = Boolean(expandedUserMsgs[node.id]);

            return (
              <div key={node.id} className="gem-turn gem-turn-user">
                <div
                  className={`gem-user-bubble ${isLongPrompt ? "collapsible" : ""} ${isLongPrompt && !isUserExpanded ? "collapsed" : ""}`}
                >
                  <div className="gem-user-bubble-inner">
                    <MarkdownView content={node.content_md} provider={chat.provider} />
                  </div>
                  {isLongPrompt && (
                    <button
                      type="button"
                      className="gem-user-expand-btn"
                      onClick={() =>
                        setExpandedUserMsgs((prev) => ({
                          ...prev,
                          [node.id]: !isUserExpanded,
                        }))
                      }
                      title={isUserExpanded ? tStatic("collapse") : tStatic("expand")}
                    >
                      <ChevronDown
                        size={14}
                        className={`gem-thinking-chevron ${isUserExpanded ? "open" : ""}`}
                      />
                      <span>{isUserExpanded ? tStatic("collapse") : tStatic("expand")}</span>
                    </button>
                  )}
                  <AttachmentGallery
                    attachments={node.attachments}
                    client={client}
                    onOpenLightbox={setLightboxUrl}
                    sourceUrl={chat.source_url}
                    timestamp={node.timestamp}
                  />
                  {unavailableAtts.length > 0 && (
                    <div className="attachments-row">
                      {unavailableAtts.map((ua, idx) => (
                        <div
                          key={`${ua.id ?? ua.filename ?? idx}`}
                          className="attachment-chip attachment-chip-unavailable"
                          title={ua.reason ?? tStatic("fileUnavailableReason")}
                        >
                          <AlertCircle size={13} />
                          <span>{ua.filename ?? tStatic("fileFallback")}</span>
                          <span className="attachment-chip-size">{tStatic("fileUnavailableBadge")}</span>
                        </div>
                      ))}
                    </div>
                  )}
                </div>
                {siblingsCount > 1 && (
                  <div className="gem-branch-pill">
                    <button
                      type="button"
                      className="gem-icon-btn-xs"
                      onClick={() =>
                        shiftBranch(parentKey, siblingIndex, siblingsCount, -1)
                      }
                      title={tStatic("prevBranch")}
                    >
                      <ChevronLeft size={13} />
                    </button>
                    <span>
                      {siblingIndex + 1} / {siblingsCount}
                    </span>
                    <button
                      type="button"
                      className="gem-icon-btn-xs"
                      onClick={() =>
                        shiftBranch(parentKey, siblingIndex, siblingsCount, 1)
                      }
                      title={tStatic("nextBranch")}
                    >
                      <ChevronRight size={13} />
                    </button>
                  </div>
                )}
              </div>
            );
          }

          if (node.role === "tool") {
            const isToolOpen = Boolean(expandedToolNodes[node.id]);
            const exitCode = typeof meta?.exit_code === "number" ? meta.exit_code : null;
            const isError =
              meta?.status === "ERROR" ||
              typeof meta?.error === "string" ||
              (exitCode !== null && exitCode !== 0);
            const cleanedPreview = node.content_md
              .replace(/^(?:Created At:[^\n]*\n)?(?:Completed At:[^\n]*\n)?/, "")
              .replace(/\s+/g, " ")
              .trim()
              .slice(0, 96);
            return (
              <div key={node.id} className="gem-turn gem-turn-tool">
                <button
                  type="button"
                  className={`gem-tool-pill ${isToolOpen ? "open" : ""} ${isError ? "gem-tool-pill-error" : ""}`}
                  onClick={() =>
                    setExpandedToolNodes((prev) => ({
                      ...prev,
                      [node.id]: !isToolOpen,
                    }))
                  }
                >
                  <Terminal size={13} />
                  <span className="gem-tool-pill-label">
                    {isError ? tStatic("toolError") : tStatic("toolResult")}
                    {exitCode !== null && exitCode !== 0
                      ? tStatic("toolExitCode", { code: exitCode })
                      : ""}
                  </span>
                  {!isToolOpen && cleanedPreview && (
                    <span className="gem-tool-pill-preview">{cleanedPreview}</span>
                  )}
                  <ChevronDown
                    size={14}
                    className={`gem-thinking-chevron ${isToolOpen ? "open" : ""}`}
                  />
                </button>
                {isToolOpen && (
                  <div className="gem-tool-content">
                    <MarkdownView
                      content={node.content_md}
                      provider={chat.provider}
                      onOpenChat={onOpenChat}
                    />
                  </div>
                )}
              </div>
            );
          }

          if (node.role === "system") {
            const stepType = typeof meta?.step_type === "string" ? meta.step_type : "";
            const isCollapsibleSystem =
              stepType === "CHECKPOINT" || stepType === "SYSTEM_MESSAGE";
            if (isCollapsibleSystem) {
              const isSysOpen = Boolean(expandedToolNodes[node.id]);
              const sender = typeof meta?.system_sender === "string" ? meta.system_sender : null;
              const priority =
                typeof meta?.system_priority === "string" ? meta.system_priority.trim() : null;
              const label =
                stepType === "CHECKPOINT"
                  ? tStatic("systemCheckpoint")
                  : sender
                    ? tStatic("systemMessageSender", { sender: sender.split("/").pop() ?? sender })
                    : tStatic("systemMessage");
              return (
                <div key={node.id} className="gem-turn gem-turn-tool">
                  <button
                    type="button"
                    className={`gem-tool-pill ${isSysOpen ? "open" : ""}`}
                    onClick={() =>
                      setExpandedToolNodes((prev) => ({
                        ...prev,
                        [node.id]: !isSysOpen,
                      }))
                    }
                  >
                    <Sparkles size={12} />
                    <span className="gem-tool-pill-label">{label}</span>
                    {priority && (
                      <span className="gem-sys-priority-badge">
                        {tStatic("systemPriority", { priority })}
                      </span>
                    )}
                    <ChevronDown
                      size={14}
                      className={`gem-thinking-chevron ${isSysOpen ? "open" : ""}`}
                    />
                  </button>
                  {isSysOpen && (
                    <div className="gem-tool-content">
                      <MarkdownView
                        content={node.content_md}
                        provider={chat.provider}
                        onOpenChat={onOpenChat}
                      />
                    </div>
                  )}
                </div>
              );
            }
            return (
              <div key={node.id} className="gem-turn gem-turn-system">
                <div className="gem-system-note">
                  <MarkdownView
                    content={node.content_md}
                    provider={chat.provider}
                    onOpenChat={onOpenChat}
                  />
                </div>
              </div>
            );
          }

          const {
            internalCitations,
            webCitations,
            thinkingLabel,
            thinkingTokens,
            toolCalls,
            responseMetaLine,
            relatedQueries,
            tips,
            searchQueries,
            researchPlan,
            batchTagMeta,
            segments,
            elicitationGroups,
            audioOverviews,
            deepResearchPlan,
            deepResearchReport,
            immersiveCards,
            youtubeVideos,
            mapsPlaces,
            mapsRoute,
            driveFiles,
            remainingAttachments,
            remainingWidgets,
          } = cached;

          const isSourcesOpen = Boolean(expandedSources[node.id]);
          const isStepsOpen = Boolean(expandedSteps[node.id]);
          const showTopSourcesStrip =
            chat.provider === "perplexity" && webCitations.length > 0;
          const allPlanQueries =
            researchPlan?.queries.length ? researchPlan.queries : searchQueries;

          return (
            <div key={node.id} className="gem-turn gem-turn-model">
              <div className="gem-model-row">
                <div className="gem-model-avatar" title={chat.provider}>
                  <ProviderAvatar provider={chat.provider} />
                </div>

                <div className="gem-model-body">
                  {node.thinking && node.thinking.trim().length > 0 ? (
                    <div className="gem-thinking-wrap">
                      <button
                        type="button"
                        className={`gem-thinking-pill ${isThinkingOpen ? "open" : ""}`}
                        onClick={() =>
                          setExpandedThinking((prev) => ({
                            ...prev,
                            [node.id]: !isThinkingOpen,
                          }))
                        }
                      >
                        <Sparkles size={13} />
                        <span>{thinkingLabel}</span>
                        <ChevronDown
                          size={14}
                          className={`gem-thinking-chevron ${isThinkingOpen ? "open" : ""}`}
                        />
                      </button>
                      {isThinkingOpen && (
                        <div className="gem-thinking-content">
                          <MarkdownView
                            content={node.thinking}
                            provider={chat.provider}
                            citations={webCitations}
                          />
                        </div>
                      )}
                    </div>
                  ) : thinkingTokens > 0 ? (
                    <div className="gem-thinking-wrap">
                      <span
                        className="gem-thinking-pill gem-thinking-tokens-only"
                        title={tStatic("thinkingTokensOnlyTitle")}
                      >
                        <Sparkles size={13} />
                        <span>
                          {tStatic("thoughtTokens", { count: thinkingTokens.toLocaleString(intlLocale) })}
                        </span>
                      </span>
                    </div>
                  ) : null}

                  {showTopSourcesStrip && (
                    <div className="px-sources-strip" aria-label={tStatic("sourcesCount", { count: webCitations.length })}>
                      {webCitations.slice(0, 4).map((c, idx) => {
                        const href = c.url ?? "";
                        const label = c.title || c.name || hostFromUrl(href);
                        const num = c.cite_index ?? idx + 1;
                        return (
                          <a
                            key={`strip_${href}_${num}`}
                            href={href}
                            target="_blank"
                            rel="noopener noreferrer"
                            className="px-source-strip-card"
                            title={label}
                          >
                            <span className="web-source-head">
                              <span className="web-source-idx">{num}</span>
                              <span className="web-source-host">
                                {c.site_name || hostFromUrl(href)}
                              </span>
                            </span>
                            <span className="web-source-title">{label}</span>
                          </a>
                        );
                      })}
                      {webCitations.length > 4 && (
                        <button
                          type="button"
                          className="px-source-strip-more"
                          onClick={() =>
                            setExpandedSources((prev) => ({
                              ...prev,
                              [node.id]: !isSourcesOpen,
                            }))
                          }
                        >
                          <Globe size={13} />
                          <span>
                            {tStatic("moreSourcesBadge", { count: webCitations.length - 4 })}
                          </span>
                        </button>
                      )}
                    </div>
                  )}

                  {(researchPlan || allPlanQueries.length > 0) && (
                    <div className="gem-thinking-wrap">
                      <button
                        type="button"
                        className={`gem-thinking-pill ${isStepsOpen ? "open" : ""}`}
                        onClick={() =>
                          setExpandedSteps((prev) => ({
                            ...prev,
                            [node.id]: !isStepsOpen,
                          }))
                        }
                      >
                        <Search size={13} />
                        <span>
                          {tStatic("researchStepsCount", {
                            count:
                              (researchPlan?.goals.length ?? 0) + allPlanQueries.length,
                          })}
                        </span>
                        <ChevronDown
                          size={14}
                          className={`gem-thinking-chevron ${isStepsOpen ? "open" : ""}`}
                        />
                      </button>
                      {isStepsOpen && (
                        <div className="gem-steps-panel">
                          {researchPlan && researchPlan.goals.length > 0 && (
                            <ul className="gem-plan-goals">
                              {researchPlan.goals.map((g, gIdx) => (
                                <li key={gIdx}>{g}</li>
                              ))}
                            </ul>
                          )}
                          {allPlanQueries.length > 0 && (
                            <div className="gem-query-chips-wrap">
                              <span className="gem-query-chips-label">
                                {tStatic("searchQueriesLabel")}
                              </span>
                              <div className="gem-query-chips">
                                {allPlanQueries.map((q, qIdx) => (
                                  <span key={qIdx} className="gem-query-chip">
                                    <Search size={11} />
                                    <span>{q}</span>
                                  </span>
                                ))}
                              </div>
                            </div>
                          )}
                        </div>
                      )}
                    </div>
                  )}

                  {tips.length > 0 && (
                    <div className="gem-tips-stack">
                      {tips.map((tip, tIdx) => (
                        <div key={tIdx} className="gem-tip-banner">
                          <Info size={13} />
                          <span>{tip}</span>
                        </div>
                      ))}
                    </div>
                  )}

                  {toolCalls.length > 0 && (
                    <div className="gem-tool-calls-row">
                      {toolCalls.map((tc, idx) => {
                        const summary = summarizeToolCallArg(tc);
                        const tcKey = `${node.id}_tc_${idx}`;
                        const tcOpen = Boolean(expandedToolCallArgs[tcKey]);
                        const hasArgs = Boolean(tc.args && Object.keys(tc.args).length > 0);
                        return (
                          <div key={tcKey} className="gem-tool-call-item">
                            <button
                              type="button"
                              className={`gem-tool-call-badge ${hasArgs ? "clickable" : ""} ${tcOpen ? "open" : ""}`}
                              title={tc.args ? JSON.stringify(tc.args, null, 2).slice(0, 400) : tc.name}
                              onClick={() => {
                                if (!hasArgs) return;
                                setExpandedToolCallArgs((prev) => ({
                                  ...prev,
                                  [tcKey]: !tcOpen,
                                }));
                              }}
                            >
                              <Wrench size={11} />
                              <span>{tc.name ?? "tool"}</span>
                              {summary && <span className="gem-tool-call-arg">· {summary}</span>}
                              {hasArgs && (
                                <ChevronDown
                                  size={11}
                                  className={`gem-thinking-chevron ${tcOpen ? "open" : ""}`}
                                />
                              )}
                            </button>
                            {tcOpen && hasArgs && (
                              <pre className="gem-tool-call-detail">
                                {JSON.stringify(tc.args, null, 2)}
                              </pre>
                            )}
                          </div>
                        );
                      })}
                    </div>
                  )}

                  {segments.map((seg, sIdx) => {
                    if (seg.type === "markdown") {
                      return (
                        <MarkdownView
                          key={sIdx}
                          content={seg.content}
                          provider={chat.provider}
                          citations={webCitations}
                          stripTrailingSourcesBlock={webCitations.length > 0}
                          onOpenChat={onOpenChat}
                        />
                      );
                    }
                    if (seg.type === "steps") {
                      return (
                        <div key={sIdx} className="gem-steps-card">
                          {seg.items.map((step, stIdx) => (
                            <div key={stIdx} className="gem-step-row">
                              <div className="gem-step-rail">
                                <span className="gem-step-num">{stIdx + 1}</span>
                                {stIdx < seg.items.length - 1 && (
                                  <span className="gem-step-line" />
                                )}
                              </div>
                              <div className="gem-step-content">
                                <div className="gem-step-head">
                                  <span className="gem-step-title">{step.title}</span>
                                  {step.subtitle && (
                                    <span className="gem-step-subtitle">
                                      {step.subtitle}
                                    </span>
                                  )}
                                </div>
                                {step.bodyMd && (
                                  <div className="gem-step-body">
                                    <MarkdownView
                                      content={step.bodyMd}
                                      provider={chat.provider}
                                      citations={webCitations}
                                    />
                                  </div>
                                )}
                              </div>
                            </div>
                          ))}
                        </div>
                      );
                    }
                    if (seg.type === "timeline") {
                      return (
                        <div key={sIdx} className="gem-timeline-card">
                          {seg.items.map((ev, eIdx) => (
                            <div key={eIdx} className="gem-timeline-row">
                              <div className="gem-step-rail">
                                <span className="gem-timeline-dot" />
                                {eIdx < seg.items.length - 1 && (
                                  <span className="gem-step-line" />
                                )}
                              </div>
                              <div className="gem-step-content">
                                <div className="gem-step-head">
                                  {ev.time && (
                                    <span className="gem-step-subtitle">{ev.time}</span>
                                  )}
                                  {ev.title && (
                                    <span className="gem-step-title">{ev.title}</span>
                                  )}
                                </div>
                                {ev.bodyMd && (
                                  <div className="gem-step-body">
                                    <MarkdownView
                                      content={ev.bodyMd}
                                      provider={chat.provider}
                                      citations={webCitations}
                                    />
                                  </div>
                                )}
                              </div>
                            </div>
                          ))}
                        </div>
                      );
                    }
                    if (seg.type === "checklist") {
                      return <GeminiChecklistCard key={sIdx} data={seg.data} />;
                    }
                    if (seg.type === "mini_app_fallback") {
                      return (
                        <GeminiMiniAppFallbackCard
                          key={sIdx}
                          title={seg.data.title}
                          templateName={seg.data.templateName}
                          sourceUrl={chat.source_url}
                        />
                      );
                    }
                    if (seg.type === "image") {
                      return (
                        <GeminiInlineImage
                          key={sIdx}
                          image={seg.image}
                          onOpenLightbox={setLightboxUrl}
                        />
                      );
                    }
                    return (
                      <div
                        key={sIdx}
                        className={`gem-callout gem-callout-${seg.item.kind}`}
                      >
                        {seg.item.title && (
                          <div className="gem-callout-title">{seg.item.title}</div>
                        )}
                        <MarkdownView
                          content={seg.item.bodyMd}
                          provider={chat.provider}
                          citations={webCitations}
                        />
                      </div>
                    );
                  })}

                  {deepResearchPlan && (
                    <GeminiDeepResearchPlanCard plan={deepResearchPlan} />
                  )}

                  {deepResearchReport && (
                    <GeminiDeepResearchChipCard
                      report={deepResearchReport}
                      active={activeReportId === deepResearchReport.id}
                      onOpen={() =>
                        onToggleReport?.(
                          activeReportId === deepResearchReport.id
                            ? null
                            : { kind: "report", report: deepResearchReport, widgets: node.widgets },
                        )
                      }
                    />
                  )}

                  {immersiveCards.map((card) => {
                    const matchedWidget = card.widget_id
                      ? node.widgets.find((w) => w.id === card.widget_id)
                      : node.widgets[0];
                    if (!matchedWidget) return null;
                    return (
                      <GeminiImmersiveEntryCard
                        key={card.id}
                        card={card}
                        active={activeReportId === card.id}
                        widgetUrl={widgetUrls[matchedWidget.sha256]}
                        onOpen={() =>
                          onToggleReport?.(
                            activeReportId === card.id
                              ? null
                              : { kind: "widget", card, widget: matchedWidget },
                          )
                        }
                      />
                    );
                  })}

                  {driveFiles.length > 0 && (
                    <GeminiDriveFilesRow files={driveFiles} />
                  )}

                  {youtubeVideos.length > 0 && (
                    <GeminiYoutubeCarousel videos={youtubeVideos} />
                  )}

                  {(mapsPlaces.length > 0 || mapsRoute) && (
                    <GeminiMapsSection places={mapsPlaces} route={mapsRoute} client={client} />
                  )}

                  {Array.isArray(meta?.generated_music) &&
                    (meta.generated_music as GeneratedMusicMeta[]).map((m, mIdx) => {
                      const matchedAtt = m.attachment_id
                        ? node.attachments.find((a) => a.id === m.attachment_id)
                        : undefined;
                      const ov: AudioOverviewMeta = {
                        title: m.title,
                        subtitle: m.subtitle ?? tStatic("geminiGeneratedMusic"),
                        filename: m.filename ?? null,
                        mime_type: m.mime_type ?? null,
                        duration_secs: null,
                        attachment_id: m.attachment_id ?? null,
                        download_url: m.download_url ?? null,
                        stream_url: null,
                      };
                      return (
                        <GeminiAudioOverviewCard
                          key={`${node.id}_music_${mIdx}`}
                          item={ov}
                          attachment={matchedAtt}
                          client={client}
                          sourceUrl={chat.source_url}
                          onMenuOpenChange={onMenuOpenChange}
                        />
                      );
                    })}

                  {Array.isArray(meta?.generated_videos) &&
                    (meta.generated_videos as GeneratedVideoMeta[]).map((v, vIdx) => {
                      const matchedAtt = v.attachment_id
                        ? node.attachments.find((a) => a.id === v.attachment_id)
                        : undefined;
                      return (
                        <GeminiVideoPlayerCard
                          key={`${node.id}_vid_${vIdx}`}
                          item={v}
                          attachment={matchedAtt}
                          client={client}
                          sourceUrl={chat.source_url}
                          chatId={chat.id}
                          nodeId={node.id}
                        />
                      );
                    })}

                  {audioOverviews.length > 0 && (
                    <div className="gem-audio-stack">
                      {audioOverviews.map((ov, ovIdx) => {
                        const matchedAtt = ov.attachment_id
                          ? node.attachments.find((a) => a.id === ov.attachment_id)
                          : node.attachments.find((a) =>
                              a.mime_type.toLowerCase().startsWith("audio/"),
                            );
                        return (
                          <GeminiAudioOverviewCard
                            key={`${node.id}_aud_${ovIdx}`}
                            item={ov}
                            attachment={matchedAtt}
                            client={client}
                            sourceUrl={chat.source_url}
                            onMenuOpenChange={onMenuOpenChange}
                          />
                        );
                      })}
                    </div>
                  )}

                  {elicitationGroups.length > 0 && (
                    <div className="gem-elicitations-stack">
                      {elicitationGroups.map((group, gIdx) => (
                        <div key={gIdx} className="gem-elicitations-group">
                          {group.message && (
                            <div className="gem-elicitations-msg">
                              {group.message}
                            </div>
                          )}
                          <div className="gem-elicitations-chips">
                            {group.items.map((item, iIdx) => {
                              const chipKey = `${node.id}_${gIdx}_${iIdx}`;
                              const isCopied = copiedQueryKey === chipKey;
                              return (
                                <button
                                  key={chipKey}
                                  type="button"
                                  className="gem-elicitation-chip"
                                  onClick={() => handleCopyQuery(chipKey, item.query)}
                                  title={item.query}
                                >
                                  {isCopied ? (
                                    <Check size={14} className="gem-status-ok" />
                                  ) : (
                                    <CornerDownRight size={14} />
                                  )}
                                  <span>
                                    {isCopied ? tStatic("copied") : item.label}
                                  </span>
                                </button>
                              );
                            })}
                          </div>
                        </div>
                      ))}
                    </div>
                  )}

                  <AttachmentGallery
                    attachments={remainingAttachments}
                    client={client}
                    onOpenLightbox={setLightboxUrl}
                    sourceUrl={chat.source_url}
                    timestamp={node.timestamp}
                  />

                  {unavailableAtts.length > 0 && (
                    <div className="attachments-row">
                      {unavailableAtts.map((ua, idx) => (
                        <div
                          key={`${ua.id ?? ua.filename ?? idx}`}
                          className="attachment-chip attachment-chip-unavailable"
                          title={ua.reason ?? tStatic("fileUnavailableReason")}
                        >
                          <AlertCircle size={13} />
                          <span>{ua.filename ?? tStatic("fileFallback")}</span>
                          <span className="attachment-chip-size">{tStatic("fileUnavailableBadge")}</span>
                        </div>
                      ))}
                    </div>
                  )}

                  {remainingWidgets.length > 0 && (
                    <div className="widgets-stack">
                      {remainingWidgets.map((w) => (
                        <WidgetFrame
                          key={w.id}
                          widget={w}
                          widgetUrl={widgetUrls[w.sha256]}
                          client={client}
                          chatId={chat.id}
                        />
                      ))}
                    </div>
                  )}

                  {webCitations.length > 0 && (
                    <div className="web-sources-wrap">
                      <button
                        type="button"
                        className={`gem-thinking-pill ${isSourcesOpen ? "open" : ""}`}
                        onClick={() =>
                          setExpandedSources((prev) => ({
                            ...prev,
                            [node.id]: !isSourcesOpen,
                          }))
                        }
                      >
                        <Globe size={13} />
                        <span>{tStatic("sourcesCount", { count: webCitations.length })}</span>
                        <ChevronDown
                          size={14}
                          className={`gem-thinking-chevron ${isSourcesOpen ? "open" : ""}`}
                        />
                      </button>
                      {isSourcesOpen && (
                        <div className="web-sources-grid">
                          {webCitations.map((c, idx) => {
                            const href = c.url ?? "";
                            const label = c.title || c.name || hostFromUrl(href);
                            const num = c.cite_index ?? idx + 1;
                            return (
                              <a
                                key={`${href}_${num}`}
                                href={href}
                                target="_blank"
                                rel="noopener noreferrer"
                                className="web-source-card"
                                title={c.snippet ?? label}
                              >
                                <span className="web-source-head">
                                  <span className="web-source-idx">{num}</span>
                                  <span className="web-source-host">
                                    {c.site_name || hostFromUrl(href)}
                                  </span>
                                  <ExternalLink size={11} />
                                </span>
                                <span className="web-source-title">{label}</span>
                              </a>
                            );
                          })}
                        </div>
                      )}
                    </div>
                  )}

                  {relatedQueries.length > 0 && (
                    <div className="gem-elicitations-stack">
                      <div className="gem-elicitations-msg">{tStatic("relatedQueries")}</div>
                      <div className="gem-elicitations-chips">
                        {relatedQueries.map((q, qIdx) => {
                          const key = `${node.id}_rq_${qIdx}`;
                          const isCopied = copiedQueryKey === key;
                          return (
                            <button
                              key={key}
                              type="button"
                              className="gem-elicitation-chip"
                              onClick={() => handleCopyQuery(key, q)}
                              title={q}
                            >
                              {isCopied ? (
                                <Check size={14} className="gem-status-ok" />
                              ) : (
                                <CornerDownRight size={14} />
                              )}
                              <span>{isCopied ? tStatic("copied") : q}</span>
                            </button>
                          );
                        })}
                      </div>
                    </div>
                  )}

                  {internalCitations.length > 0 && (
                    <div className="ai-citations-wrap">
                      <div className="ai-citations-label">
                        {tStatic("verifiedSourcesColon", { count: internalCitations.length })}
                      </div>
                      <div className="ai-citations-grid">
                        {internalCitations.map((c, idx) => (
                          <button
                            key={`${c.chat_id}_${c.node_id ?? idx}`}
                            type="button"
                            className="ai-citation-card"
                            onClick={() => onOpenChat?.(c.chat_id)}
                          >
                            <span className="ai-citation-title">{c.title}</span>
                            <span className="ai-citation-snippet">
                              {c.snippet}
                            </span>
                          </button>
                        ))}
                      </div>
                    </div>
                  )}

                  {batchTagMeta &&
                    Array.isArray(batchTagMeta.candidates) &&
                    batchTagMeta.candidates.length > 0 && (
                      <div style={{ marginTop: 12 }}>
                        <BatchTagPreviewCard
                          client={client}
                          topic={batchTagMeta.topic}
                          tag={batchTagMeta.tag}
                          candidates={batchTagMeta.candidates}
                          onOpenChat={onOpenChat}
                          onApplied={onBatchTagApplied}
                        />
                      </div>
                    )}

                  {responseMetaLine && (
                    <div className="gem-response-meta">{responseMetaLine}</div>
                  )}

                  <div className="gem-model-actions">
                    <button
                      type="button"
                      className="gem-action-btn"
                      onClick={() => handleCopyMessage(node)}
                      title={tStatic("copyResponse")}
                    >
                      {copiedId === node.id ? <Check size={15} /> : <Copy size={15} />}
                    </button>

                    {siblingsCount > 1 && (
                      <div className="gem-branch-pill">
                        <button
                          type="button"
                          className="gem-icon-btn-xs"
                          onClick={() =>
                            shiftBranch(parentKey, siblingIndex, siblingsCount, -1)
                          }
                          title={tStatic("prevDraft")}
                        >
                          <ChevronLeft size={13} />
                        </button>
                        <span>
                          {siblingIndex + 1} / {siblingsCount}
                        </span>
                        <button
                          type="button"
                          className="gem-icon-btn-xs"
                          onClick={() =>
                            shiftBranch(parentKey, siblingIndex, siblingsCount, 1)
                          }
                          title={tStatic("nextDraft")}
                        >
                          <ChevronRight size={13} />
                        </button>
                      </div>
                    )}
                    {node.timestamp && (
                      <span className="gem-msg-time">
                        {new Date(node.timestamp).toLocaleTimeString(intlLocale, {
                          hour: "2-digit",
                          minute: "2-digit",
                        })}
                      </span>
                    )}
                  </div>
                </div>
              </div>
            </div>
          );
        })}
      </div>

      {lightboxUrl && (
        <div className="modal-backdrop" onClick={() => setLightboxUrl(null)}>
          <div className="lightbox-wrap" onClick={(e) => e.stopPropagation()}>
            <button
              type="button"
              className="icon-btn lightbox-close"
              onClick={() => setLightboxUrl(null)}
            >
              <X size={20} />
            </button>
            <img src={lightboxUrl} alt={tStatic("attachmentPreviewAlt")} className="lightbox-img" />
          </div>
        </div>
      )}
    </div>
  );
}
