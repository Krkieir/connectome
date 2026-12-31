import { useEffect, useMemo, useRef, useState } from "react";
import {
  BarChart3,
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  Clock,
  Code2,
  Copy,
  Download,
  DownloadCloud,
  ExternalLink,
  FileSpreadsheet,
  FileText,
  Globe,
  Headphones,
  HelpCircle,
  Layers,
  Loader2,
  LocateFixed,
  MapPin,
  Maximize2,
  Minimize2,
  Minus,
  MoreVertical,
  Navigation,
  Pause,
  Phone,
  Play,
  Plus,
  Presentation,
  Printer,
  RotateCw,
  Share2,
  Star,
  Volume2,
  VolumeX,
  X,
} from "lucide-react";
import type { ApiClient } from "../api/client";
import type {
  AttachmentRef,
  AudioOverviewMeta,
  ChecklistWidgetData,
  DeepResearchPlanMeta,
  DeepResearchReportMeta,
  DeepResearchReportSource,
  DeepResearchUnusedSource,
  DeepResearchVisualElement,
  DriveFileMeta,
  GeneratedVideoMeta,
  ImmersiveCardMeta,
  MapRouteGeometry,
  MapsPlaceMeta,
  MapsRouteMeta,
  WidgetRef,
  YoutubeVideoMeta,
} from "../api/types";
import { createTranslator, getIntlLocale, getLocale, plural, useI18n, useTranslator } from "../i18n";
import { geminiCardsDict } from "../i18n/locales/geminiCards";
import { MarkdownView } from "./MarkdownView";
import { Menu } from "./Menu";
import {
  extractHtmlTitleFromString,
  isCorruptedHtmlTitle,
  sanitizeWidgetTitle,
  WidgetFrame,
} from "./WidgetFrame";

const SPEED_CYCLE = [1, 1.25, 1.5, 0.5, 0.75] as const;
const tStatic = createTranslator(geminiCardsDict);

function formatClock(secs: number): string {
  if (!Number.isFinite(secs) || secs < 0) return "0:00";
  const whole = Math.floor(secs);
  const h = Math.floor(whole / 3600);
  const m = Math.floor((whole % 3600) / 60);
  const s = whole % 60;
  if (h > 0) {
    return `${h}:${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
  }
  return `${m}:${String(s).padStart(2, "0")}`;
}

function formatChipTimestamp(iso: string | null | undefined): string {
  if (!iso) return "";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "";
  const intlLocale = getIntlLocale();
  const day = d.getDate();
  const month = d
    .toLocaleString(intlLocale, { month: "short" })
    .replace(/\.$/, "");
  const time = d.toLocaleTimeString(intlLocale, {
    hour: "2-digit",
    minute: "2-digit",
  });
  return getLocale() === "ru"
    ? `${day} ${month}., ${time}`
    : `${month} ${day}, ${time}`;
}

function hostFromUrl(url: string): string {
  try {
    return new URL(url).hostname.replace(/^www\./, "");
  } catch {
    return url;
  }
}

/* ---------- Google Symbols / Lumi-style crisp inline icons ---------- */

function IconTravelExplore({ size = 24 }: { size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.65"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <path d="M19.5 12.2A8 8 0 1 0 12.2 19.5" />
      <path d="M4.2 10.5h3.5l1.2 2.2 1.7-1.4 1.2 1" />
      <path d="M13 3.7c1 1.4 1.4 2.7 1.1 4.1" />
      <circle cx="16.2" cy="16.2" r="3.1" />
      <path d="M18.5 18.5 21 21" />
    </svg>
  );
}

function IconSelectWindow({ size = 24 }: { size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.65"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <rect x="3.5" y="7.5" width="13" height="12.5" rx="2" />
      <path d="M3.5 11.2h13" />
      <path d="M7.5 7.5V5.8a1.8 1.8 0 0 1 1.8-1.8h9.4a1.8 1.8 0 0 1 1.8 1.8v9.4a1.8 1.8 0 0 1-1.8 1.8h-2.2" />
    </svg>
  );
}

function IconSortLines({ size = 24 }: { size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.65"
      strokeLinecap="round"
      aria-hidden="true"
    >
      <path d="M4 6.5h16" />
      <path d="M4 12h11" />
      <path d="M4 17.5h6" />
    </svg>
  );
}

function IconSchedule({ size = 24 }: { size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.65"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <circle cx="12" cy="12" r="8.5" />
      <path d="M12 7.5v4.8l3.2 2" />
    </svg>
  );
}

function IconReplay10({ size = 24 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
      <path d="M12 5V1.6L7.5 6l4.5 4.4V7c3.31 0 6 2.69 6 6s-2.69 6-6 6-6-2.69-6-6H4c0 4.42 3.58 8 8 8s8-3.58 8-8-3.58-8-8-8z" />
      <text
        x="12"
        y="15.8"
        textAnchor="middle"
        fontSize="7.8"
        fontWeight="700"
        fontFamily="var(--font-family)"
        letterSpacing="-0.04em"
      >
        10
      </text>
    </svg>
  );
}

function IconForward10({ size = 24 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
      <path d="M12 5V1.6L16.5 6 12 10.4V7c-3.31 0-6 2.69-6 6s2.69 6 6 6 6-2.69 6-6h2c0 4.42-3.58 8-8 8s-8-3.58-8-8 3.58-8 8-8z" />
      <text
        x="12"
        y="15.8"
        textAnchor="middle"
        fontSize="7.8"
        fontWeight="700"
        fontFamily="var(--font-family)"
        letterSpacing="-0.04em"
      >
        10
      </text>
    </svg>
  );
}

function SpeedLabel({ speed }: { speed: number }) {
  const txt = speed === 0.5 ? ".5×" : speed === 0.75 ? ".75×" : `${speed}×`;
  return (
    <span className={`gem-audio-speed-text ${String(speed).length >= 4 ? "compact" : ""}`}>
      {txt}
    </span>
  );
}

function StepIcon({ kind }: { kind?: string | null }) {
  if (kind === "analyze") return <IconSortLines size={24} />;
  if (kind === "report") return <IconTravelExplore size={24} />;
  return <IconSelectWindow size={24} />;
}

/* ---------- Legacy + structured metadata extractors ---------- */

export function extractNodeAudioOverviews(
  meta: Record<string, unknown> | null,
  contentMd: string,
  attachments: AttachmentRef[],
): { items: AudioOverviewMeta[]; handledAttachmentIds: Set<string> } {
  const handledAttachmentIds = new Set<string>();
  const items: AudioOverviewMeta[] = [];

  const rawList = Array.isArray(meta?.audio_overviews)
    ? (meta.audio_overviews as unknown[])
    : [];
  for (const entry of rawList) {
    if (!entry || typeof entry !== "object") continue;
    const o = entry as Record<string, unknown>;
    const title =
      typeof o.title === "string" && o.title.trim()
        ? o.title.trim()
        : tStatic("audioDefaultTitle");
    const attId = typeof o.attachment_id === "string" ? o.attachment_id : null;
    if (attId) handledAttachmentIds.add(attId);
    items.push({
      title,
      subtitle:
        typeof o.subtitle === "string" && o.subtitle.trim()
          ? o.subtitle.trim()
          : tStatic("audioDefaultSubtitle"),
      filename: typeof o.filename === "string" ? o.filename : null,
      mime_type: typeof o.mime_type === "string" ? o.mime_type : null,
      duration_secs: typeof o.duration_secs === "number" ? o.duration_secs : null,
      attachment_id: attId,
      download_url: typeof o.download_url === "string" ? o.download_url : null,
      stream_url: typeof o.stream_url === "string" ? o.stream_url : null,
    });
  }

  // Fallback for already-archived Gemini chats before re-sync
  if (items.length === 0 && /action_card_content\//i.test(contentMd)) {
    const audioAtt = attachments.find(
      (a) =>
        a.mime_type.toLowerCase().startsWith("audio/") ||
        /\.(mp3|m4a|wav|ogg|aac|opus)$/i.test(a.filename) ||
        a.relative_path.includes("=m140"),
    );
    if (audioAtt) {
      handledAttachmentIds.add(audioAtt.id);
      const baseTitle = audioAtt.filename.replace(/\.(mp3|m4a|wav|ogg|aac|opus)$/i, "").trim();
      items.push({
        title: baseTitle || tStatic("audioDefaultTitle"),
        subtitle: tStatic("audioDefaultSubtitle"),
        filename: audioAtt.filename,
        mime_type: audioAtt.mime_type.startsWith("audio/") ? audioAtt.mime_type : "audio/mpeg",
        attachment_id: audioAtt.id,
        download_url: /^https?:\/\//i.test(audioAtt.relative_path) ? audioAtt.relative_path : null,
      });
    }
  }

  return { items, handledAttachmentIds };
}

export function extractNodeDeepResearchPlan(
  meta: Record<string, unknown> | null,
): DeepResearchPlanMeta | null {
  const raw = meta?.deep_research_plan;
  if (!raw || typeof raw !== "object") return null;
  const o = raw as Record<string, unknown>;
  if (typeof o.title !== "string" || !Array.isArray(o.steps) || o.steps.length === 0) {
    return null;
  }
  const steps = o.steps
    .filter((s): s is Record<string, unknown> => !!s && typeof s === "object")
    .map((s) => ({
      icon: typeof s.icon === "string" ? s.icon : "step",
      title: typeof s.title === "string" ? s.title : "",
      description: typeof s.description === "string" ? s.description : null,
    }))
    .filter((s) => s.title.length > 0);
  if (steps.length === 0) return null;
  return {
    title: o.title,
    steps,
    time_estimate: typeof o.time_estimate === "string" ? o.time_estimate : null,
    confirm_label:
      typeof o.confirm_label === "string"
        ? o.confirm_label
        : tStatic("drPlanConfirmDefault"),
    edit_label:
      typeof o.edit_label === "string"
        ? o.edit_label
        : tStatic("drPlanEditDefault"),
    edit_tooltip: typeof o.edit_tooltip === "string" ? o.edit_tooltip : null,
    status: typeof o.status === "string" ? o.status : "finished",
  };
}

export function extractNodeDeepResearchReport(
  meta: Record<string, unknown> | null,
  contentMd: string,
  timestamp: string | null,
  widgets: WidgetRef[],
): { report: DeepResearchReportMeta | null; reportWidgetIds: Set<string> } {
  const reportWidgetIds = new Set<string>();
  const raw = meta?.deep_research_report;
  if (raw && typeof raw === "object") {
    const o = raw as Record<string, unknown>;
    if (
      typeof o.title === "string" &&
      typeof o.content_md === "string" &&
      o.content_md.trim() &&
      !o.content_md.trimStart().toLowerCase().startsWith("```quiz")
    ) {
      const wIds = Array.isArray(o.widget_ids)
        ? o.widget_ids.filter((id): id is string => typeof id === "string")
        : [];
      for (const id of wIds) reportWidgetIds.add(id);
      const sources = Array.isArray(o.sources)
        ? (o.sources as unknown[])
            .filter((s): s is Record<string, unknown> => !!s && typeof s === "object")
            .map((s, idx) => ({
              index: typeof s.index === "number" ? s.index : idx + 1,
              url: typeof s.url === "string" ? s.url : "",
              title: typeof s.title === "string" ? s.title : "",
              favicon_url: typeof s.favicon_url === "string" ? s.favicon_url : null,
            }))
            .filter((s) => s.url.length > 0)
        : [];
      const unused_sources: DeepResearchUnusedSource[] = Array.isArray(o.unused_sources)
        ? (o.unused_sources as unknown[])
            .filter((s): s is Record<string, unknown> => !!s && typeof s === "object")
            .map((s) => ({
              url: typeof s.url === "string" ? s.url : "",
              title: typeof s.title === "string" ? s.title : "",
              favicon_url: typeof s.favicon_url === "string" ? s.favicon_url : null,
            }))
            .filter((s) => s.url.length > 0)
        : [];
      const visual_elements: DeepResearchVisualElement[] = Array.isArray(o.visual_elements)
        ? (o.visual_elements as unknown[])
            .filter((v): v is Record<string, unknown> => !!v && typeof v === "object")
            .map((v) => ({
              marker: typeof v.marker === "string" ? v.marker : "",
              widget_id: typeof v.widget_id === "string" ? v.widget_id : null,
              title: typeof v.title === "string" ? v.title : null,
              description: typeof v.description === "string" ? v.description : null,
            }))
            .filter((v) => v.marker.length > 0)
        : [];
      return {
        report: {
          id: typeof o.id === "string" ? o.id : "dr_report",
          title: o.title.trim(),
          timestamp: typeof o.timestamp === "string" ? o.timestamp : timestamp,
          content_md: o.content_md,
          sources,
          unused_sources,
          visual_elements,
          widget_ids: wIds,
        },
        reportWidgetIds,
      };
    }
  }

  // Graceful fallback for already-archived Deep Research report turns before re-sync
  if (
    /immersive_entry_chip\//i.test(contentMd) &&
    /completed your research|исследование завершено/i.test(contentMd)
  ) {
    for (const w of widgets) reportWidgetIds.add(w.id);
    return {
      report: {
        id: "dr_legacy",
        title: widgets[0]?.title || tStatic("drReportDefaultTitle"),
        timestamp,
        content_md: tStatic("drReportLegacyContent"),
        sources: [],
        widget_ids: widgets.map((w) => w.id),
      },
      reportWidgetIds,
    };
  }

  return { report: null, reportWidgetIds };
}

/* ---------- 1. Gemini Audio Overview Podcast Player ---------- */

export function GeminiAudioOverviewCard({
  item,
  attachment,
  client,
  sourceUrl,
  onMenuOpenChange,
}: {
  item: AudioOverviewMeta;
  attachment?: AttachmentRef;
  client: ApiClient;
  sourceUrl?: string | null;
  onMenuOpenChange?: (open: boolean) => void;
}) {
  const t = useTranslator(geminiCardsDict);
  const audioRef = useRef<HTMLAudioElement>(null);
  const [playing, setPlaying] = useState(false);
  const [currentTime, setCurrentTime] = useState(0);
  const [duration, setDuration] = useState(item.duration_secs ?? 0);
  const [speedIdx, setSpeedIdx] = useState(0);
  const [mediaError, setMediaError] = useState(false);
  const [copiedTitle, setCopiedTitle] = useState(false);

  const isLocal =
    !!attachment &&
    !!attachment.relative_path &&
    !/^https?:\/\//i.test(attachment.relative_path) &&
    (attachment.size_bytes > 0 || !!attachment.sha256);
  const localUrl = isLocal && attachment ? client.mediaUrl(attachment.relative_path) : "";
  const audioSrc = localUrl;
  const downloadHref =
    localUrl ||
    item.download_url ||
    (attachment && /^https?:\/\//i.test(attachment.relative_path)
      ? attachment.relative_path
      : "") ||
    "";
  const displaySubtitle =
    item.subtitle && item.subtitle !== "Аудиопересказ от Gemini"
      ? item.subtitle
      : t("audioDefaultSubtitle");
  const totalDuration = duration > 0 ? duration : item.duration_secs ?? 0;
  const progressPct =
    totalDuration > 0 ? Math.min(100, Math.max(0, (currentTime / totalDuration) * 100)) : 0;
  const currentSpeed = SPEED_CYCLE[speedIdx] ?? 1;

  useEffect(() => {
    setDuration(item.duration_secs ?? 0);
    setMediaError(false);
    setPlaying(false);
    setCurrentTime(0);
  }, [audioSrc, item.duration_secs]);

  useEffect(() => {
    if (audioRef.current) {
      audioRef.current.playbackRate = currentSpeed;
    }
  }, [currentSpeed]);

  const togglePlay = async () => {
    const el = audioRef.current;
    if (!el || !audioSrc || mediaError) return;
    if (el.paused) {
      try {
        await el.play();
      } catch {
        setMediaError(true);
      }
    } else {
      el.pause();
    }
  };

  const seekBy = (delta: number) => {
    const el = audioRef.current;
    if (!el || !audioSrc) return;
    const cap = Number.isFinite(el.duration) && el.duration > 0 ? el.duration : totalDuration;
    const next = Math.min(cap || Infinity, Math.max(0, el.currentTime + delta));
    el.currentTime = next;
    setCurrentTime(next);
  };

  const handleScrub = (val: number) => {
    setCurrentTime(val);
    const el = audioRef.current;
    if (el && audioSrc) {
      el.currentTime = val;
    }
  };

  const cycleSpeed = () => {
    setSpeedIdx((prev) => (prev + 1) % SPEED_CYCLE.length);
  };

  const handleCopyTitle = async () => {
    try {
      await navigator.clipboard.writeText(item.title);
      setCopiedTitle(true);
      setTimeout(() => setCopiedTitle(false), 1400);
    } catch {
      // Ignore clipboard failures
    }
  };

  return (
    <div className="gem-audio-wrapper">
      <div className="gem-audio-card">
        {audioSrc && (
          <audio
            ref={audioRef}
            src={audioSrc}
            preload="metadata"
            onPlay={() => setPlaying(true)}
            onPause={() => setPlaying(false)}
            onEnded={() => setPlaying(false)}
            onTimeUpdate={(e) => setCurrentTime(e.currentTarget.currentTime)}
            onLoadedMetadata={(e) => {
              const d = e.currentTarget.duration;
              if (Number.isFinite(d) && d > 0) setDuration(d);
            }}
            onError={() => {
              setMediaError(true);
              setPlaying(false);
            }}
          />
        )}

        <div className="gem-audio-head">
          <div className="gem-audio-title" title={item.title}>
            {item.title}
          </div>
          <div className="gem-audio-subtitle">
            {displaySubtitle}
            {(!audioSrc || mediaError) && (
              <span className="gem-audio-offline-hint">
                {" "}
                · {t("audioNotDownloaded")}
              </span>
            )}
          </div>
        </div>

        <div className="gem-audio-track-area">
          <div className="gem-audio-slider-wrap">
            <div className="gem-audio-slider-track">
              <div
                className="gem-audio-slider-fill"
                style={{ width: `${progressPct}%` }}
              />
            </div>
            <input
              type="range"
              className="gem-audio-slider-input"
              aria-label={t("audioPlaybackAria")}
              min={0}
              max={totalDuration > 0 ? totalDuration : 1}
              step={0.01}
              value={Math.min(currentTime, totalDuration > 0 ? totalDuration : 1)}
              disabled={!audioSrc || mediaError}
              onChange={(e) => handleScrub(Number(e.target.value))}
            />
          </div>
          <div className="gem-audio-time-row">
            <span>{formatClock(currentTime)}</span>
            <span>{formatClock(totalDuration)}</span>
          </div>
        </div>

        <div className="gem-audio-controls">
          <button
            type="button"
            className="gem-audio-icon-btn"
            onClick={cycleSpeed}
            aria-label={t("audioSpeedAria", { speed: currentSpeed })}
            title={t("audioSpeedTitle", { speed: currentSpeed })}
          >
            <SpeedLabel speed={currentSpeed} />
          </button>

          <div className="gem-audio-middle-btns">
            <button
              type="button"
              className="gem-audio-icon-btn"
              onClick={() => seekBy(-10)}
              disabled={!audioSrc || mediaError}
              aria-label={t("audioRewind10")}
              title={t("audioRewind10")}
            >
              <IconReplay10 size={24} />
            </button>

            <button
              type="button"
              className="gem-audio-play-btn"
              onClick={() => void togglePlay()}
              disabled={!audioSrc || mediaError}
              aria-label={playing ? t("audioPause") : t("audioPlayAria")}
              title={
                !audioSrc || mediaError
                  ? t("audioSyncToDownload")
                  : playing
                    ? t("audioPause")
                    : t("audioPlay")
              }
            >
              {playing ? (
                <Pause size={24} fill="currentColor" stroke="none" />
              ) : (
                <Play size={24} fill="currentColor" stroke="none" style={{ marginLeft: 2 }} />
              )}
            </button>

            <button
              type="button"
              className="gem-audio-icon-btn"
              onClick={() => seekBy(10)}
              disabled={!audioSrc || mediaError}
              aria-label={t("audioForward10")}
              title={t("audioForward10")}
            >
              <IconForward10 size={24} />
            </button>
          </div>

          <Menu
            trigger={<MoreVertical size={20} />}
            title={t("audioMoreOptions")}
            align="right"
            buttonClassName="gem-audio-icon-btn"
            onOpenChange={onMenuOpenChange}
          >
            {(close) => (
              <>
                {downloadHref && (
                  <a
                    className="ct-menu-item"
                    href={downloadHref}
                    download={item.filename ?? `${item.title}.mp3`}
                    target={isLocal ? undefined : "_blank"}
                    rel={isLocal ? undefined : "noopener noreferrer"}
                    onClick={close}
                  >
                    <Download size={16} />
                    <span>{t("download")}</span>
                  </a>
                )}
                {sourceUrl && (
                  <a
                    className="ct-menu-item"
                    href={sourceUrl}
                    target="_blank"
                    rel="noopener noreferrer"
                    onClick={close}
                  >
                    <Share2 size={16} />
                    <span>{t("openInGemini")}</span>
                  </a>
                )}
                <button
                  type="button"
                  className="ct-menu-item"
                  onClick={() => {
                    void handleCopyTitle();
                    close();
                  }}
                >
                  {copiedTitle ? <Check size={16} /> : <Copy size={16} />}
                  <span>
                    {copiedTitle ? t("copied") : t("audioCopyTitle")}
                  </span>
                </button>
              </>
            )}
          </Menu>
        </div>
      </div>
    </div>
  );
}

/* ---------- 2. Gemini Deep Research Confirmation Plan Card ---------- */

export function GeminiDeepResearchPlanCard({ plan }: { plan: DeepResearchPlanMeta }) {
  const t = useTranslator(geminiCardsDict);
  const [expandedSteps, setExpandedSteps] = useState<Record<number, boolean>>({});
  const isFinished = plan.status !== "pending";

  return (
    <div className="gem-dr-plan">
      <div className="gem-dr-plan-title" role="heading" aria-level={3}>
        {plan.title}
      </div>

      <div className="gem-dr-steps">
        {plan.steps.map((step, idx) => {
          const isLast = idx === plan.steps.length - 1;
          const isExpanded = Boolean(expandedSteps[idx]);
          const hasDesc = !!step.description && step.description.trim().length > 0;
          const isLong = !!step.description && (step.description.length > 320 || step.description.split("\n").length > 5);

          return (
            <div key={idx} className="gem-dr-step">
              <div className="gem-dr-step-title">
                <span className="gem-dr-step-icon">
                  <StepIcon kind={step.icon} />
                </span>
                <span>{step.title}</span>
              </div>
              <div className={`gem-dr-step-desc-wrap ${isLast ? "last" : ""}`}>
                {hasDesc && (
                  <>
                    <div className={`gem-dr-step-desc ${isExpanded ? "expanded" : ""}`}>
                      {step.description}
                    </div>
                    {isLong && (
                      <div className="gem-dr-toggle-wrap">
                        <button
                          type="button"
                          className="gem-dr-toggle-btn"
                          onClick={() =>
                            setExpandedSteps((prev) => ({ ...prev, [idx]: !isExpanded }))
                          }
                        >
                          {isExpanded ? t("drPlanShowLess") : t("drPlanShowMore")}
                        </button>
                      </div>
                    )}
                  </>
                )}
              </div>
            </div>
          );
        })}
      </div>

      {plan.time_estimate && (
        <div className="gem-dr-time-row">
          <IconSchedule size={24} />
          <span>{plan.time_estimate}</span>
        </div>
      )}

      <div className="gem-dr-actions">
        {plan.edit_label && (
          <button
            type="button"
            className="gem-dr-btn-edit"
            disabled
            title={plan.edit_tooltip ?? plan.edit_label}
          >
            {plan.edit_label}
          </button>
        )}
        {plan.confirm_label && (
          <button
            type="button"
            className={`gem-dr-btn-confirm ${isFinished ? "finished" : ""}`}
            disabled
          >
            {plan.confirm_label}
          </button>
        )}
      </div>
    </div>
  );
}

/* ---------- 3. Gemini Deep Research Entry Chip Card ---------- */

export function GeminiDeepResearchChipCard({
  report,
  active,
  onOpen,
}: {
  report: DeepResearchReportMeta;
  active: boolean;
  onOpen: () => void;
}) {
  const t = useTranslator(geminiCardsDict);
  const tsLabel = formatChipTimestamp(report.timestamp);
  return (
    <div
      className={`gem-dr-chip ${active ? "selected" : ""}`}
      role="button"
      tabIndex={0}
      onClick={onOpen}
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          onOpen();
        }
      }}
    >
      <span className="gem-dr-chip-icon">
        <IconTravelExplore size={28} />
      </span>
      <span className="gem-dr-chip-title">{report.title}</span>
      {tsLabel && <span className="gem-dr-chip-sub">{tsLabel}</span>}
      {!active && (
        <div className="gem-dr-chip-actions">
          <button
            type="button"
            className="gem-dr-open-btn"
            onClick={(e) => {
              e.stopPropagation();
              onOpen();
            }}
          >
            {t("open")}
          </button>
        </div>
      )}
    </div>
  );
}

/* ---------- 4. Gemini Deep Research Immersive Side Panel ---------- */

interface TocItem {
  level: number;
  text: string;
}

function extractToc(md: string): TocItem[] {
  const out: TocItem[] = [];
  let inFence = false;
  for (const line of md.split(/\r?\n/)) {
    if (/^ {0,3}(`{3,}|~{3,})/.test(line)) {
      inFence = !inFence;
      continue;
    }
    if (inFence) continue;
    const m = /^(#{1,3})\s+(.+?)\s*$/.exec(line);
    if (m) {
      out.push({ level: m[1]!.length, text: m[2]!.replace(/\*\*/g, "").trim() });
    }
  }
  return out;
}

function shortUrlPath(url: string): string {
  try {
    const u = new URL(url);
    const host = u.hostname.replace(/^www\./, "");
    const p = (u.pathname + u.search).replace(/\/$/, "");
    return p.length > 0 && p !== "/" ? `${host}${p}` : host;
  } catch {
    return hostFromUrl(url);
  }
}

function convertCiteMarkersToGroups(
  md: string,
  sourcesByIdx: Map<number, DeepResearchReportSource>,
  blockPrefix: string,
): string {
  if (!sourcesByIdx.size || !md.includes("[cite:")) return md;
  let seq = 0;
  return md.replace(/\s*\[cite:\s*([\d,\s]+)\]/gi, (_full, rawList: string) => {
    const nums = rawList
      .split(",")
      .map((s) => Number.parseInt(s.trim(), 10))
      .filter((n) => Number.isFinite(n) && n > 0 && sourcesByIdx.has(n));
    if (nums.length === 0) return "";
    const unique = Array.from(new Set(nums));
    const key = `${blockPrefix}_${seq++}`;
    return `[⌄](#gem-cite "connectome-cite-group: ${key}|${unique.join(",")}")`;
  });
}

type ReportSegment =
  | { kind: "md"; text: string; key: string }
  | { kind: "ve"; marker: string; key: string };

function splitReportByVisualElements(md: string): ReportSegment[] {
  const re = /(?:https?:\/\/googleusercontent\.com\/)?(visual_element_\d+)/gi;
  const parts: ReportSegment[] = [];
  let last = 0;
  let idx = 0;
  for (const m of md.matchAll(re)) {
    const start = m.index ?? 0;
    if (start > last) {
      const chunk = md.slice(last, start).trim();
      if (chunk) parts.push({ kind: "md", text: chunk, key: `md_${idx++}` });
    }
    const marker = (m[1] ?? "").toLowerCase();
    parts.push({ kind: "ve", marker, key: `ve_${marker}_${idx++}` });
    last = start + m[0].length;
  }
  if (last < md.length) {
    const tail = md.slice(last).trim();
    if (tail) parts.push({ kind: "md", text: tail, key: `md_${idx++}` });
  }
  return parts;
}

function GeminiSourceFavicon({ url, faviconUrl }: { url: string; faviconUrl?: string | null }) {
  const [failed, setFailed] = useState(false);
  const src = faviconUrl || `https://www.google.com/s2/favicons?sz=32&domain=${encodeURIComponent(hostFromUrl(url))}`;
  if (failed) {
    return <Globe size={14} className="gem-dr-src-globe" />;
  }
  return (
    <img
      src={src}
      alt=""
      width={16}
      height={16}
      className="gem-dr-src-favicon"
      loading="lazy"
      referrerPolicy="no-referrer"
      onError={() => setFailed(true)}
    />
  );
}

function GeminiCiteGroupControl({
  indices,
  groupKey,
  expandedKey,
  onToggle,
  sourcesByIdx,
}: {
  indices: number[];
  groupKey: string;
  expandedKey: string | null;
  onToggle: (key: string) => void;
  sourcesByIdx: Map<number, DeepResearchReportSource>;
}) {
  const t = useTranslator(geminiCardsDict);
  const open = expandedKey === groupKey;
  const items = indices
    .map((n) => sourcesByIdx.get(n))
    .filter((s): s is DeepResearchReportSource => Boolean(s));
  if (items.length === 0) return null;
  const tip = open
    ? t("collapse")
    : items.map((s) => `${s.index}. ${s.title || hostFromUrl(s.url)}`).join("\n");

  return (
    <>
      <button
        type="button"
        className={`gem-dr-cite-pill ${open ? "open" : ""}`}
        aria-expanded={open}
        aria-label={open ? t("drSourcesCollapseAria") : t("drSourcesShowAria")}
        title={tip}
        onClick={(e) => {
          e.preventDefault();
          e.stopPropagation();
          onToggle(groupKey);
        }}
      >
        {open ? <ChevronUp size={14} strokeWidth={2.2} /> : <ChevronDown size={14} strokeWidth={2.2} />}
      </button>
      {open && (
        <span
          className="gem-dr-cite-carousel"
          role="region"
          aria-label={t("drPassageSourcesAria")}
        >
          {items.map((s) => (
            <a
              key={`${s.index}_${s.url}`}
              href={s.url}
              target="_blank"
              rel="noopener noreferrer"
              className="gem-dr-cite-card"
              title={s.title || s.url}
            >
              <span className="gem-dr-cite-card-title">{s.title || hostFromUrl(s.url)}</span>
              <span className="gem-dr-cite-card-meta">
                <GeminiSourceFavicon url={s.url} faviconUrl={s.favicon_url} />
                <span className="gem-dr-cite-card-url">{shortUrlPath(s.url)}</span>
              </span>
            </a>
          ))}
        </span>
      )}
    </>
  );
}

function GeminiInlineVisualCard({
  widget,
  widgetUrl,
  veMeta,
  client,
  chatId,
  onReharvested,
}: {
  widget: WidgetRef;
  widgetUrl: string | undefined;
  veMeta?: DeepResearchVisualElement;
  client: ApiClient;
  chatId?: string;
  onReharvested?: () => void;
}) {
  const t = useTranslator(geminiCardsDict);
  const [resolvedTitle, setResolvedTitle] = useState<string | null>(null);
  const rawBad = isCorruptedHtmlTitle(widget.title);

  useEffect(() => {
    if (!rawBad || veMeta?.title) return;
    let cancelled = false;
    void client
      .getWidgetSource(widget.sha256)
      .then((html) => {
        if (cancelled) return;
        const t = extractHtmlTitleFromString(html);
        if (t) setResolvedTitle(t);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [rawBad, veMeta?.title, client, widget.sha256]);

  const cardTitle =
    veMeta?.title ??
    resolvedTitle ??
    sanitizeWidgetTitle(widget.title, t("drInteractiveChartFallback"));

  return (
    <figure className="gem-dr-visual-card" id={`gem-ve-${veMeta?.marker ?? widget.id}`}>
      <WidgetFrame
        widget={widget}
        widgetUrl={widgetUrl}
        client={client}
        chatId={chatId}
        onReharvested={onReharvested}
        titleOverride={cardTitle}
        defaultHeightIdx={1}
      />
      {(veMeta?.title || veMeta?.description) && (
        <figcaption className="gem-dr-visual-caption">
          {veMeta.title && <div className="gem-dr-visual-caption-title">{veMeta.title}</div>}
          {veMeta.description && (
            <div className="gem-dr-visual-caption-desc">{veMeta.description}</div>
          )}
        </figcaption>
      )}
    </figure>
  );
}

export function GeminiDeepResearchPanel({
  report,
  widgets,
  widgetUrls,
  client,
  sourceUrl,
  chatId,
  onReharvested,
  onClose,
  onMenuOpenChange,
  hasAudioOverview,
  onScrollToAudio,
  onOpenFirstCanvas,
}: {
  report: DeepResearchReportMeta;
  widgets: WidgetRef[];
  widgetUrls: Record<string, string>;
  client: ApiClient;
  sourceUrl?: string | null;
  chatId?: string;
  onReharvested?: () => void;
  onClose: () => void;
  onMenuOpenChange?: (open: boolean) => void;
  hasAudioOverview?: boolean;
  onScrollToAudio?: () => void;
  onOpenFirstCanvas?: () => void;
}) {
  const { locale } = useI18n();
  const t = useTranslator(geminiCardsDict);
  const scrollRef = useRef<HTMLDivElement>(null);
  const [sourcesOpen, setSourcesOpen] = useState(true);
  const [unusedSourcesOpen, setUnusedSourcesOpen] = useState(false);
  const [expandedCiteKey, setExpandedCiteKey] = useState<string | null>(null);
  const [toast, setToast] = useState<string | null>(null);
  const [appPrompt, setAppPrompt] = useState("");

  const showToast = (msg: string) => {
    setToast(msg);
    window.setTimeout(() => {
      setToast((prev) => (prev === msg ? null : prev));
    }, 2000);
  };

  const sources = report.sources ?? [];
  const unusedSources = report.unused_sources ?? [];
  const sourcesByIdx = useMemo(() => {
    const map = new Map<number, DeepResearchReportSource>();
    for (const s of sources) map.set(s.index, s);
    return map;
  }, [sources]);

  const toc = useMemo(() => extractToc(report.content_md), [report.content_md]);

  const reportWidgets = useMemo(() => {
    const idSet = new Set(report.widget_ids ?? []);
    return idSet.size > 0 ? widgets.filter((w) => idSet.has(w.id)) : [];
  }, [report.widget_ids, widgets]);

  const segments = useMemo(
    () => splitReportByVisualElements(report.content_md),
    [report.content_md],
  );

  // Resolve each visual_element marker to its WidgetRef & metadata (including legacy chats before re-sync)
  const { widgetByMarker, orphanWidgets } = useMemo(() => {
    const veList = report.visual_elements ?? [];
    const veMetaMap = new Map<string, DeepResearchVisualElement>();
    for (const v of veList) veMetaMap.set(v.marker.toLowerCase(), v);

    const veMarkers = segments
      .filter((s): s is { kind: "ve"; marker: string; key: string } => s.kind === "ve")
      .map((s) => s.marker);

    const map = new Map<string, { widget: WidgetRef; veMeta?: DeepResearchVisualElement }>();
    const usedIds = new Set<string>();

    // Pass 1: exact match by widget_id or marker id
    for (const marker of veMarkers) {
      const meta = veMetaMap.get(marker);
      const targetId = meta?.widget_id ?? marker;
      const w = reportWidgets.find((rw) => rw.id === targetId || rw.id === marker);
      if (w && !usedIds.has(w.id)) {
        map.set(marker, { widget: w, veMeta: meta });
        usedIds.add(w.id);
      }
    }

    // Pass 2: positional fallback for already-archived chats (`canvas_1_0_0..N` in order)
    const remaining = reportWidgets.filter((w) => !usedIds.has(w.id));
    let remIdx = 0;
    for (const marker of veMarkers) {
      if (map.has(marker)) continue;
      const w = remaining[remIdx++];
      if (w) {
        map.set(marker, { widget: w, veMeta: veMetaMap.get(marker) });
        usedIds.add(w.id);
      }
    }

    const orphans = reportWidgets.filter((w) => !usedIds.has(w.id));
    return { widgetByMarker: map, orphanWidgets: orphans };
  }, [report.visual_elements, reportWidgets, segments]);

  const jumpToHeading = (text: string) => {
    const root = scrollRef.current;
    if (!root) return;
    const headings = Array.from(root.querySelectorAll("h1, h2, h3"));
    const target = headings.find(
      (h) => (h.textContent ?? "").replace(/\s+/g, " ").trim() === text.replace(/\s+/g, " ").trim(),
    );
    target?.scrollIntoView({ behavior: "smooth", block: "start" });
  };

  const handleCopyMarkdown = async () => {
    try {
      await navigator.clipboard.writeText(report.content_md);
      showToast(t("drContentCopied"));
    } catch {
      showToast(t("copyFailed"));
    }
  };

  const handleShareLink = async () => {
    const textToCopy = sourceUrl || report.content_md;
    try {
      await navigator.clipboard.writeText(textToCopy);
      showToast(sourceUrl ? t("drLinkCopied") : t("drTextCopied"));
    } catch {
      showToast(t("copyFailed"));
    }
  };

  const handleDownloadMarkdown = () => {
    const blob = new Blob([report.content_md], { type: "text/markdown;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    const safeName = report.title.replace(/[<>:"/\\|?*]+/g, "_").trim() || "deep-research-report";
    a.download = `${safeName}.md`;
    a.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
    showToast(t("drMarkdownSaved"));
  };

  const handleExportDocument = () => {
    const bodyHtml = scrollRef.current?.querySelector(".gem-dr-panel-content")?.innerHTML ?? "";
    const safeTitle = report.title.replace(/[<>&"]/g, "");
    const docHtml = `<!DOCTYPE html><html lang="${locale}"><head><meta charset="UTF-8"><title>${safeTitle}</title><style>body{font-family:system-ui,-apple-system,sans-serif;max-width:820px;margin:32px auto;padding:0 24px;line-height:1.55;color:#1f1f1f}table{border-collapse:collapse;width:100%;margin:16px 0}th,td{border:1px solid #d0d7de;padding:6px 10px;text-align:left}.gem-dr-cite-pill,.gem-table-footer,.gem-dr-panel-sources,.widget-toolbar{display:none!important}a{color:#0b57d0}</style></head><body>${bodyHtml}</body></html>`;
    const blob = new Blob([docHtml], { type: "text/html;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    const safeName = report.title.replace(/[<>:"/\\|?*]+/g, "_").trim() || "deep-research-report";
    a.download = `${safeName}.html`;
    a.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
    showToast(t("drHtmlExportSaved"));
  };

  const openOriginalGemini = (label: string) => {
    if (sourceUrl) {
      window.open(sourceUrl, "_blank", "noopener,noreferrer");
      showToast(t("drOpenedOriginalFor", { label }));
    } else {
      showToast(t("drCreatedInGeminiWeb", { label }));
    }
  };

  const handleJumpToFirstVisual = () => {
    const first = scrollRef.current?.querySelector(".gem-dr-visual-card");
    if (first) {
      first.scrollIntoView({ behavior: "smooth", block: "start" });
    } else {
      openOriginalGemini(t("drCreateInfographic"));
    }
  };

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  return (
    <aside className="gem-dr-panel" aria-label={report.title}>
      <div className="gem-dr-panel-toolbar">
        <div className="gem-dr-panel-left">
          <h2 className="gem-dr-panel-title" title={report.title}>
            {report.title}
          </h2>
        </div>

        <div className="gem-dr-panel-actions">
          {toc.length > 0 && (
            <Menu
              trigger={
                <>
                  <span>{t("drContents")}</span>
                  <ChevronDown size={15} />
                </>
              }
              title={t("drContents")}
              align="right"
              buttonClassName="gem-dr-toolbar-btn"
              onOpenChange={onMenuOpenChange}
            >
              {(close) => (
                <div className="gem-dr-toc-list">
                  {toc.map((item, idx) => (
                    <button
                      key={idx}
                      type="button"
                      className={`ct-menu-item gem-dr-toc-item level-${item.level}`}
                      onClick={() => {
                        jumpToHeading(item.text);
                        close();
                      }}
                    >
                      <span>{item.text}</span>
                    </button>
                  ))}
                </div>
              )}
            </Menu>
          )}

          <Menu
            trigger={
              <>
                <span className="gem-dr-btn-label-full">{t("drShareAndExport")}</span>
                <span className="gem-dr-btn-label-short">{t("drExportShort")}</span>
                <ChevronDown size={15} />
              </>
            }
            title={t("drShareAndExport")}
            align="right"
            buttonClassName="gem-dr-toolbar-btn gem-dr-toolbar-btn-filled"
            onOpenChange={onMenuOpenChange}
          >
            {(close) => (
              <>
                <button
                  type="button"
                  className="ct-menu-item"
                  onClick={() => {
                    void handleShareLink();
                    close();
                  }}
                >
                  <Share2 size={15} />
                  <span>{t("share")}</span>
                </button>
                <button
                  type="button"
                  className="ct-menu-item"
                  onClick={() => {
                    handleExportDocument();
                    close();
                  }}
                >
                  <FileText size={15} />
                  <span>{t("drExportToDocs")}</span>
                </button>
                <button
                  type="button"
                  className="ct-menu-item"
                  onClick={() => {
                    handleDownloadMarkdown();
                    close();
                  }}
                >
                  <Download size={15} />
                  <span>{t("drDownloadMarkdown")}</span>
                </button>
                <button
                  type="button"
                  className="ct-menu-item"
                  onClick={() => {
                    void handleCopyMarkdown();
                    close();
                  }}
                >
                  <Copy size={15} />
                  <span>{t("drCopyContents")}</span>
                </button>
                {sourceUrl && (
                  <button
                    type="button"
                    className="ct-menu-item"
                    onClick={() => {
                      window.open(sourceUrl, "_blank", "noopener,noreferrer");
                      close();
                    }}
                  >
                    <ExternalLink size={15} />
                    <span>{t("openOriginalInGemini")}</span>
                  </button>
                )}
              </>
            )}
          </Menu>

          <Menu
            trigger={
              <>
                <span>{t("drCreate")}</span>
                <ChevronDown size={15} />
              </>
            }
            title={t("drCreateFromReport")}
            align="right"
            buttonClassName="gem-dr-toolbar-btn gem-dr-toolbar-btn-accent"
            onOpenChange={onMenuOpenChange}
          >
            {(close) => (
              <div className="gem-dr-create-menu">
                <button
                  type="button"
                  className="ct-menu-item"
                  onClick={() => {
                    if (onOpenFirstCanvas) onOpenFirstCanvas();
                    else openOriginalGemini(t("drCreateWebPage"));
                    close();
                  }}
                >
                  <Globe size={15} />
                  <span>{t("drCreateWebPage")}</span>
                </button>
                <button
                  type="button"
                  className="ct-menu-item"
                  onClick={() => {
                    handleJumpToFirstVisual();
                    close();
                  }}
                >
                  <BarChart3 size={15} />
                  <span>{t("drCreateInfographic")}</span>
                </button>
                <button
                  type="button"
                  className="ct-menu-item"
                  onClick={() => {
                    openOriginalGemini(t("drCreateQuiz"));
                    close();
                  }}
                >
                  <HelpCircle size={15} />
                  <span>{t("drCreateQuiz")}</span>
                </button>
                <button
                  type="button"
                  className="ct-menu-item"
                  onClick={() => {
                    openOriginalGemini(t("drCreateFlashcards"));
                    close();
                  }}
                >
                  <Layers size={15} />
                  <span>{t("drCreateFlashcards")}</span>
                </button>
                <button
                  type="button"
                  className="ct-menu-item"
                  onClick={() => {
                    if (hasAudioOverview && onScrollToAudio) {
                      onScrollToAudio();
                    } else {
                      openOriginalGemini(t("audioDefaultTitle"));
                    }
                    close();
                  }}
                >
                  <Headphones size={15} />
                  <span>{t("audioDefaultTitle")}</span>
                </button>
                <div className="gem-dr-create-divider" />
                <label className="gem-dr-create-prompt-label">
                  <span>{t("drCreateDescribeApp")}</span>
                  <input
                    type="text"
                    className="gem-dr-create-prompt-input"
                    value={appPrompt}
                    placeholder={t("drCreateAppPlaceholder")}
                    onChange={(e) => setAppPrompt(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") {
                        e.preventDefault();
                        openOriginalGemini(t("drCreateCustomApp"));
                        close();
                      }
                    }}
                  />
                </label>
              </div>
            )}
          </Menu>

          <button
            type="button"
            className="gem-dr-close-btn"
            onClick={onClose}
            aria-label={t("closePanel")}
            title={t("closePanel")}
          >
            <X size={20} />
          </button>
        </div>
      </div>

      {toast && <div className="gem-dr-toast" role="status">{toast}</div>}

      <div ref={scrollRef} className="gem-dr-panel-scroll">
        <div className="gem-dr-panel-content">
          {segments.map((seg) => {
            if (seg.kind === "ve") {
              const entry = widgetByMarker.get(seg.marker);
              if (!entry) return null;
              return (
                <GeminiInlineVisualCard
                  key={seg.key}
                  widget={entry.widget}
                  widgetUrl={widgetUrls[entry.widget.sha256]}
                  veMeta={entry.veMeta}
                  client={client}
                  chatId={chatId}
                  onReharvested={onReharvested}
                />
              );
            }
            const mdWithGroups = convertCiteMarkersToGroups(seg.text, sourcesByIdx, seg.key);
            return (
              <MarkdownView
                key={seg.key}
                content={mdWithGroups}
                provider="gemini"
                renderCitationGroup={(indices, groupKey) => (
                  <GeminiCiteGroupControl
                    indices={indices}
                    groupKey={groupKey}
                    expandedKey={expandedCiteKey}
                    onToggle={(k) => setExpandedCiteKey((prev) => (prev === k ? null : k))}
                    sourcesByIdx={sourcesByIdx}
                  />
                )}
              />
            );
          })}

          {orphanWidgets.length > 0 && (
            <div className="gem-dr-panel-widgets">
              {orphanWidgets.map((w) => (
                <GeminiInlineVisualCard
                  key={w.id}
                  widget={w}
                  widgetUrl={widgetUrls[w.sha256]}
                  client={client}
                  chatId={chatId}
                  onReharvested={onReharvested}
                />
              ))}
            </div>
          )}

          {(sources.length > 0 || unusedSources.length > 0) && (
            <div className="gem-dr-panel-sources">
              {sources.length > 0 && (
                <>
                  <button
                    type="button"
                    className={`gem-dr-sources-toggle ${sourcesOpen ? "open" : ""}`}
                    onClick={() => setSourcesOpen((v) => !v)}
                  >
                    <span>{t("drSourcesUsed")}</span>
                    <span className="gem-dr-sources-count">{sources.length}</span>
                    <ChevronDown
                      size={16}
                      className={`gem-thinking-chevron ${sourcesOpen ? "open" : ""}`}
                    />
                  </button>
                  {sourcesOpen && (
                    <div className="gem-dr-sources-list">
                      {sources.map((s) => (
                        <a
                          key={`${s.index}_${s.url}`}
                          href={s.url}
                          target="_blank"
                          rel="noopener noreferrer"
                          className="gem-dr-source-row"
                          title={s.title || s.url}
                        >
                          <GeminiSourceFavicon url={s.url} faviconUrl={s.favicon_url} />
                          <span className="gem-dr-source-host">{hostFromUrl(s.url)}</span>
                          <span className="gem-dr-source-title">{s.title || hostFromUrl(s.url)}</span>
                        </a>
                      ))}
                    </div>
                  )}
                </>
              )}

              {unusedSources.length > 0 && (
                <div className="gem-dr-unused-sources">
                  <button
                    type="button"
                    className={`gem-dr-sources-toggle gem-dr-sources-toggle-pill ${unusedSourcesOpen ? "open" : ""}`}
                    onClick={() => setUnusedSourcesOpen((v) => !v)}
                  >
                    <span>{t("drSourcesUnused")}</span>
                    <span className="gem-dr-sources-count">{unusedSources.length}</span>
                    <ChevronDown
                      size={16}
                      className={`gem-thinking-chevron ${unusedSourcesOpen ? "open" : ""}`}
                    />
                  </button>
                  {unusedSourcesOpen && (
                    <div className="gem-dr-sources-list">
                      {unusedSources.map((s) => (
                        <a
                          key={s.url}
                          href={s.url}
                          target="_blank"
                          rel="noopener noreferrer"
                          className="gem-dr-source-row"
                          title={s.title || s.url}
                        >
                          <GeminiSourceFavicon url={s.url} faviconUrl={s.favicon_url} />
                          <span className="gem-dr-source-host">{hostFromUrl(s.url)}</span>
                          <span className="gem-dr-source-title">{s.title || hostFromUrl(s.url)}</span>
                        </a>
                      ))}
                    </div>
                  )}
                </div>
              )}
            </div>
          )}
        </div>
      </div>
    </aside>
  );
}

/* ---------- 5. Gemini Immersive Card (Canvas Code / PDF Doc) ---------- */

export function GeminiImmersiveEntryCard({
  card,
  active,
  widgetUrl,
  onOpen,
}: {
  card: ImmersiveCardMeta;
  active: boolean;
  widgetUrl?: string;
  onOpen: () => void;
}) {
  const t = useTranslator(geminiCardsDict);
  const tsLabel = formatChipTimestamp(card.timestamp);
  const isDoc = card.kind === "document";
  const [inlineExpanded, setInlineExpanded] = useState(isDoc && Boolean(widgetUrl));
  const iframeRef = useRef<HTMLIFrameElement>(null);

  const handlePrint = () => {
    try {
      iframeRef.current?.contentWindow?.focus();
      iframeRef.current?.contentWindow?.print();
    } catch {
      onOpen();
    }
  };

  if (isDoc && widgetUrl && inlineExpanded) {
    return (
      <div className={`gem-doc-inline-card ${active ? "selected" : ""}`}>
        <div className="gem-doc-inline-toolbar">
          <div className="gem-doc-inline-title-wrap">
            <FileText size={16} strokeWidth={1.8} />
            <span className="gem-doc-inline-title" title={card.title}>
              {card.title}
            </span>
          </div>
          <div className="gem-doc-inline-actions">
            <button
              type="button"
              className="gem-doc-inline-btn"
              onClick={handlePrint}
              title={t("docPrintSavePdf")}
            >
              <Printer size={14} />
              <span>PDF</span>
            </button>
            <a
              href={widgetUrl}
              download={`${card.title}.html`}
              className="gem-doc-inline-btn"
              title={t("docDownloadHtml")}
            >
              <Download size={14} />
            </a>
            <button
              type="button"
              className="gem-doc-inline-btn"
              onClick={onOpen}
              title={t("docOpenSidePanel")}
            >
              <Maximize2 size={14} />
            </button>
            <button
              type="button"
              className="gem-doc-inline-btn"
              onClick={() => setInlineExpanded(false)}
              title={t("docCollapsePreview")}
            >
              <ChevronUp size={15} />
            </button>
          </div>
        </div>
        <iframe
          ref={iframeRef}
          src={widgetUrl}
          sandbox="allow-scripts allow-same-origin allow-modals"
          title={card.title}
          className="gem-doc-inline-iframe"
        />
      </div>
    );
  }

  return (
    <div
      className={`gem-dr-chip ${active ? "selected" : ""}`}
      role="button"
      tabIndex={0}
      onClick={() => (isDoc && widgetUrl ? setInlineExpanded(true) : onOpen())}
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          if (isDoc && widgetUrl) setInlineExpanded(true);
          else onOpen();
        }
      }}
    >
      <span className="gem-dr-chip-icon">
        {isDoc ? <FileText size={24} strokeWidth={1.7} /> : <Code2 size={24} strokeWidth={1.7} />}
      </span>
      <span className="gem-dr-chip-title">{card.title}</span>
      {tsLabel && <span className="gem-dr-chip-sub">{tsLabel}</span>}
      <div className="gem-dr-chip-actions">
        <button
          type="button"
          className="gem-dr-open-btn"
          onClick={(e) => {
            e.stopPropagation();
            onOpen();
          }}
        >
          {t("open")}
        </button>
      </div>
    </div>
  );
}

export function GeminiWidgetSidePanel({
  title,
  kind,
  widget,
  widgetUrl,
  client,
  chatId,
  sourceUrl,
  onReharvested,
  onMenuOpenChange,
  onClose,
}: {
  title: string;
  kind: string;
  widget: WidgetRef;
  widgetUrl: string | undefined;
  client: ApiClient;
  chatId?: string;
  sourceUrl?: string | null;
  onReharvested?: () => void;
  onMenuOpenChange?: (open: boolean) => void;
  onClose: () => void;
}) {
  const t = useTranslator(geminiCardsDict);
  const [mode, setMode] = useState<"preview" | "code">("preview");
  const [fullscreen, setFullscreen] = useState(false);
  const [reloadKey, setReloadKey] = useState(0);
  const [caching, setCaching] = useState(false);
  const [sourceHtml, setSourceHtml] = useState<string | null>(null);
  const [sourceErr, setSourceErr] = useState<string | null>(null);
  const [toast, setToast] = useState<string | null>(null);
  const iframeRef = useRef<HTMLIFrameElement>(null);
  const autoTriedRef = useRef<Set<string>>(new Set());
  const onReharvestedRef = useRef(onReharvested);
  onReharvestedRef.current = onReharvested;

  const safeTitle = sanitizeWidgetTitle(
    title,
    kind === "document"
      ? t("canvasDocumentFallback")
      : t("canvasPageFallback"),
  );

  const showToast = (msg: string) => {
    setToast(msg);
    window.setTimeout(() => setToast((prev) => (prev === msg ? null : prev)), 1800);
  };

  const ensureSource = async (): Promise<string | null> => {
    if (sourceHtml !== null) return sourceHtml;
    try {
      setSourceErr(null);
      const html = await client.getWidgetSource(widget.sha256);
      setSourceHtml(html);
      return html;
    } catch (err) {
      setSourceErr(err instanceof Error ? err.message : String(err));
      return null;
    }
  };

  useEffect(() => {
    if (mode === "code" && sourceHtml === null) {
      void ensureSource();
    }
  }, [mode]);

  useEffect(() => {
    setMode("preview");
    setSourceHtml(null);
    setSourceErr(null);
  }, [widget.sha256]);

  useEffect(() => {
    if (!chatId || widget.vendor_hashes.length > 0) return;
    if (autoTriedRef.current.has(widget.id)) return;
    autoTriedRef.current.add(widget.id);

    let cancelled = false;
    setCaching(true);
    void client
      .reharvestChatWidgets(chatId)
      .then((res) => {
        if (cancelled) return;
        if (res.harvested > 0) {
          onReharvestedRef.current?.();
          setReloadKey((k) => k + 1);
        }
      })
      .catch(() => {
        // Non-fatal: widget remains viewable offline
      })
      .finally(() => {
        if (!cancelled) setCaching(false);
      });

    return () => {
      cancelled = true;
    };
  }, [chatId, widget.id, widget.vendor_hashes.length, client]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        if (fullscreen) setFullscreen(false);
        else onClose();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose, fullscreen]);

  const handleCopyHtml = async () => {
    const html = await ensureSource();
    if (!html) return;
    try {
      await navigator.clipboard.writeText(html);
      showToast(t("canvasHtmlCopied"));
    } catch {
      showToast(t("copyFailed"));
    }
  };

  const handleDownloadHtml = async () => {
    const html = await ensureSource();
    if (!html) return;
    const blob = new Blob([html], { type: "text/html;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    const fname = safeTitle.replace(/[<>:"/\\|?*]+/g, "_").trim() || "page";
    a.download = fname.endsWith(".html") ? fname : `${fname}.html`;
    a.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
    showToast(t("canvasHtmlSaved"));
  };

  const handlePrint = () => {
    try {
      iframeRef.current?.contentWindow?.focus();
      iframeRef.current?.contentWindow?.print();
    } catch {
      showToast(t("canvasSwitchToPreviewToPrint"));
    }
  };

  const handleCacheVendors = async () => {
    if (!chatId || caching) return;
    setCaching(true);
    try {
      const res = await client.reharvestChatWidgets(chatId);
      if (res.harvested > 0) {
        onReharvested?.();
        setReloadKey((k) => k + 1);
        showToast(t("canvasCdnCached", { count: res.harvested }));
      } else {
        showToast(t("canvasCdnNoneFound"));
      }
    } catch {
      showToast(t("canvasCdnCacheFailed"));
    } finally {
      setCaching(false);
    }
  };

  const handleShare = async () => {
    if (sourceUrl) {
      try {
        await navigator.clipboard.writeText(sourceUrl);
        showToast(t("canvasLinkCopied"));
      } catch {}
    } else {
      await handleCopyHtml();
    }
  };

  return (
    <aside
      className={`gem-dr-panel gem-canvas-panel ${fullscreen ? "fullscreen" : ""}`}
      aria-label={safeTitle}
    >
      <div className="gem-dr-panel-toolbar gem-canvas-toolbar">
        <div className="gem-dr-panel-left">
          <h2 className="gem-dr-panel-title" title={safeTitle}>
            {safeTitle}
          </h2>
          <span className="gem-canvas-saved" title={t("canvasSavedLocally")}>
            <CheckCircle2 size={16} strokeWidth={1.8} />
          </span>
        </div>

        <div className="gem-dr-panel-actions gem-canvas-actions">
          <div className="gem-canvas-seg" role="radiogroup" aria-label={t("canvasViewModeAria")}>
            <button
              type="button"
              role="radio"
              aria-checked={mode === "code"}
              className={`gem-canvas-seg-btn ${mode === "code" ? "active" : ""}`}
              onClick={() => setMode("code")}
            >
              {t("canvasCode")}
            </button>
            <button
              type="button"
              role="radio"
              aria-checked={mode === "preview"}
              className={`gem-canvas-seg-btn ${mode === "preview" ? "active" : ""}`}
              onClick={() => setMode("preview")}
            >
              {t("canvasPreview")}
            </button>
          </div>

          <Menu
            trigger={
              <>
                <span>{t("canvasExport")}</span>
                <ChevronDown size={15} />
              </>
            }
            title={t("canvasExportPage")}
            align="right"
            buttonClassName="gem-dr-toolbar-btn gem-dr-toolbar-btn-filled"
            onOpenChange={onMenuOpenChange}
          >
            {(close) => (
              <>
                <button
                  type="button"
                  className="ct-menu-item"
                  onClick={() => {
                    void handleDownloadHtml();
                    close();
                  }}
                >
                  <Download size={15} />
                  <span>{t("canvasDownloadHtml")}</span>
                </button>
                <button
                  type="button"
                  className="ct-menu-item"
                  onClick={() => {
                    void handleCopyHtml();
                    close();
                  }}
                >
                  <Copy size={15} />
                  <span>{t("canvasCopyCode")}</span>
                </button>
                <button
                  type="button"
                  className="ct-menu-item"
                  onClick={() => {
                    handlePrint();
                    close();
                  }}
                >
                  <Printer size={15} />
                  <span>{t("canvasPrintPdf")}</span>
                </button>
                {sourceUrl && (
                  <button
                    type="button"
                    className="ct-menu-item"
                    onClick={() => {
                      window.open(sourceUrl, "_blank", "noopener,noreferrer");
                      close();
                    }}
                  >
                    <ExternalLink size={15} />
                    <span>{t("openOriginalInGemini")}</span>
                  </button>
                )}
              </>
            )}
          </Menu>

          {chatId && widget.vendor_hashes.length === 0 && (
            <button
              type="button"
              className="gem-dr-close-btn"
              disabled={caching}
              onClick={() => void handleCacheVendors()}
              aria-label={t("canvasCacheCdnAria")}
              title={t("canvasCacheCdnTitle")}
            >
              <DownloadCloud size={17} />
            </button>
          )}
          <button
            type="button"
            className="gem-dr-close-btn"
            onClick={() => void handleShare()}
            aria-label={t("share")}
            title={sourceUrl ? t("canvasCopyOriginalLink") : t("canvasCopyHtml")}
          >
            <Share2 size={17} />
          </button>
          <button
            type="button"
            className="gem-dr-close-btn"
            onClick={() => setReloadKey((k) => k + 1)}
            aria-label={t("canvasReload")}
            title={t("canvasReloadPreview")}
          >
            <RotateCw size={17} />
          </button>
          <button
            type="button"
            className="gem-dr-close-btn"
            onClick={() => setFullscreen((f) => !f)}
            aria-label={fullscreen ? t("canvasExitFullscreen") : t("canvasFullscreen")}
            title={fullscreen ? t("canvasExitFullscreen") : t("canvasFullscreen")}
          >
            {fullscreen ? <Minimize2 size={17} /> : <Maximize2 size={17} />}
          </button>
          <button
            type="button"
            className="gem-dr-close-btn"
            onClick={onClose}
            aria-label={t("closePanel")}
            title={t("closePanel")}
          >
            <X size={20} />
          </button>
        </div>
      </div>

      {toast && <div className="gem-dr-toast" role="status">{toast}</div>}

      <div className="gem-canvas-body">
        {mode === "preview" ? (
          widgetUrl ? (
            <iframe
              key={reloadKey}
              ref={iframeRef}
              src={widgetUrl}
              sandbox="allow-scripts allow-same-origin"
              title={safeTitle}
              className="gem-canvas-iframe"
            />
          ) : (
            <div className="widget-unavailable">
              {t("canvasWidgetUnavailable", { path: widget.relative_path })}
            </div>
          )
        ) : (
          <div className="gem-canvas-code-wrap">
            <div className="gem-canvas-code-head">
              <span>HTML</span>
              <button
                type="button"
                className="gem-dr-toolbar-btn"
                onClick={() => void handleCopyHtml()}
              >
                <Copy size={14} />
                <span>{t("canvasCopyCode")}</span>
              </button>
            </div>
            {sourceErr ? (
              <div className="error-banner">{sourceErr}</div>
            ) : (
              <pre className="gem-canvas-code">
                <code>{sourceHtml ?? t("loading")}</code>
              </pre>
            )}
          </div>
        )}
      </div>
    </aside>
  );
}

/* ---------- 6. Gemini Interactive Checklist Widget (<TemplateWidget templateName="checklist">) ---------- */

export function GeminiChecklistCard({ data }: { data: ChecklistWidgetData }) {
  const t = useTranslator(geminiCardsDict);
  const [checkedMap, setCheckedMap] = useState<Record<string, boolean>>(() => {
    const init: Record<string, boolean> = {};
    for (const it of data.items) init[it.id] = Boolean(it.checked);
    return init;
  });
  const [activeCat, setActiveCat] = useState<string>("__all__");

  const categories = useMemo(() => {
    if (data.categories.length > 0) return data.categories;
    return Array.from(
      new Set(data.items.map((i) => i.category).filter((c): c is string => Boolean(c))),
    );
  }, [data]);

  const toggleItem = (id: string) => {
    setCheckedMap((prev) => ({ ...prev, [id]: !prev[id] }));
  };

  const shownCategories =
    activeCat === "__all__" ? (categories.length ? categories : [""]) : [activeCat];

  return (
    <div className="gem-checklist-card">
      <div className="gem-checklist-title">{data.title}</div>

      {categories.length > 1 && (
        <div className="gem-checklist-pills" role="tablist">
          <button
            type="button"
            role="tab"
            aria-selected={activeCat === "__all__"}
            className={`gem-checklist-pill ${activeCat === "__all__" ? "active" : ""}`}
            onClick={() => setActiveCat("__all__")}
          >
            {t("checklistAll")}
          </button>
          {categories.map((cat) => (
            <button
              key={cat}
              type="button"
              role="tab"
              aria-selected={activeCat === cat}
              className={`gem-checklist-pill ${activeCat === cat ? "active" : ""}`}
              onClick={() => setActiveCat(cat)}
            >
              {cat}
            </button>
          ))}
        </div>
      )}

      <div className="gem-checklist-groups">
        {shownCategories.map((cat, gIdx) => {
          const items = cat
            ? data.items.filter((it) => it.category === cat)
            : data.items;
          if (items.length === 0) return null;
          return (
            <div key={cat || "all"} className={`gem-checklist-group ${gIdx > 0 ? "divided" : ""}`}>
              {cat && <div className="gem-checklist-cat-label">{cat}</div>}
              {items.map((item) => {
                const isChecked = Boolean(checkedMap[item.id]);
                return (
                  <button
                    key={item.id}
                    type="button"
                    className={`gem-checklist-row ${isChecked ? "checked" : ""}`}
                    onClick={() => toggleItem(item.id)}
                  >
                    <span className={`gem-checklist-box ${isChecked ? "checked" : ""}`}>
                      {isChecked && <Check size={12} strokeWidth={3} />}
                    </span>
                    <span className="gem-checklist-text">
                      <span className="gem-checklist-label">{item.label}</span>
                      {item.sublines &&
                        item.sublines.map((sub, sIdx) => (
                          <span key={sIdx} className="gem-checklist-sub">
                            {sub}
                          </span>
                        ))}
                    </span>
                  </button>
                );
              })}
            </div>
          );
        })}
      </div>
    </div>
  );
}

/* ---------- 7. Gemini YouTube Video Carousel ---------- */

function formatIsoDuration(iso?: string | null): string {
  if (!iso) return "";
  const m = /^PT(?:(\d+)H)?(?:(\d+)M)?(?:(\d+)S)?$/i.exec(iso);
  if (!m) return "";
  const h = Number(m[1] ?? 0);
  const min = Number(m[2] ?? 0);
  const s = Number(m[3] ?? 0);
  if (h > 0) return `${h}:${String(min).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
  return `${min}:${String(s).padStart(2, "0")}`;
}

function formatViews(v?: number | null): string {
  if (!v || v <= 0) return "";
  if (v >= 1_000_000) {
    const num = (v / 1_000_000).toFixed(1).replace(/\.0$/, "");
    return tStatic("youtubeViewsMillions", { count: num });
  }
  if (v >= 1_000) {
    const num = Math.round(v / 1_000);
    return tStatic("youtubeViewsThousands", { count: num });
  }
  const unit = plural(v, ["просмотр", "просмотра", "просмотров"], ["view", "views"]);
  return `${v} ${unit}`;
}

export function GeminiYoutubeCarousel({ videos }: { videos: YoutubeVideoMeta[] }) {
  const t = useTranslator(geminiCardsDict);
  if (videos.length === 0) return null;
  return (
    <div className="gem-yt-carousel" role="region" aria-label={t("youtubeVideosAria")}>
      {videos.map((v) => {
        const dur = formatIsoDuration(v.duration_iso);
        const views = formatViews(v.views);
        return (
          <a
            key={v.video_id}
            href={v.url}
            target="_blank"
            rel="noopener noreferrer"
            className="gem-yt-card"
            title={v.title}
          >
            <div className="gem-yt-thumb-wrap">
              {v.thumbnail_url ? (
                <img src={v.thumbnail_url} alt={v.title} loading="lazy" className="gem-yt-thumb" />
              ) : (
                <div className="gem-yt-thumb-fallback">
                  <Play size={28} />
                </div>
              )}
              {dur && <span className="gem-yt-duration">{dur}</span>}
            </div>
            <div className="gem-yt-body">
              <div className="gem-yt-title">{v.title}</div>
              <div className="gem-yt-meta">
                <span className="gem-yt-dot" aria-hidden="true" />
                <span>{v.channel || "YouTube"}</span>
              </div>
              {(views || v.published_date) && (
                <div className="gem-yt-sub">
                  {[views, v.published_date ?? ""]
                    .filter(Boolean)
                    .join(" · ")}
                </div>
              )}
            </div>
          </a>
        );
      })}
    </div>
  );
}

/* ---------- 8. Gemini Google Maps Places & Route ---------- */

/* ---------- 8. Gemini Google Maps Places, Interactive Preview & Route ---------- */

const TILE_SIZE = 256;
const MIN_MAP_ZOOM = 2;
const MAX_MAP_ZOOM = 18;
const MAP_HEIGHT = 340;

interface LatLng {
  lat: number;
  lng: number;
}

function latLngToWorldPx(lat: number, lng: number, zoom: number): { x: number; y: number } {
  const scale = TILE_SIZE * Math.pow(2, zoom);
  const clampedLat = Math.max(-85.0511, Math.min(85.0511, lat));
  const sinLat = Math.sin((clampedLat * Math.PI) / 180);
  const x = ((lng + 180) / 360) * scale;
  const y = (0.5 - Math.log((1 + sinLat) / (1 - sinLat)) / (4 * Math.PI)) * scale;
  return { x, y };
}

function worldPxToLatLng(x: number, y: number, zoom: number): LatLng {
  const scale = TILE_SIZE * Math.pow(2, zoom);
  const lng = (x / scale) * 360 - 180;
  const n = Math.PI - (2 * Math.PI * y) / scale;
  const lat = (180 / Math.PI) * Math.atan(0.5 * (Math.exp(n) - Math.exp(-n)));
  return { lat, lng };
}

function parseRoutePoints(route: MapsRouteMeta | null): LatLng[] {
  if (!route?.url) return [];
  const pts: LatLng[] = [];
  const re = /!1d(-?\d+(?:\.\d+)?)!2d(-?\d+(?:\.\d+)?)/g;
  let m: RegExpExecArray | null;
  while ((m = re.exec(route.url)) !== null) {
    const lng = Number(m[1]);
    const lat = Number(m[2]);
    if (Number.isFinite(lat) && Number.isFinite(lng) && Math.abs(lat) <= 85 && Math.abs(lng) <= 180) {
      pts.push({ lat, lng });
    }
  }
  return pts;
}

function computeInitialMapView(
  points: LatLng[],
  width: number,
  height: number,
): { center: LatLng; zoom: number } {
  if (points.length === 0) {
    return { center: { lat: 55.7558, lng: 37.6173 }, zoom: 12 };
  }
  if (points.length === 1) {
    return { center: points[0]!, zoom: 15 };
  }
  let minLat = Infinity;
  let maxLat = -Infinity;
  let minLng = Infinity;
  let maxLng = -Infinity;
  for (const p of points) {
    if (p.lat < minLat) minLat = p.lat;
    if (p.lat > maxLat) maxLat = p.lat;
    if (p.lng < minLng) minLng = p.lng;
    if (p.lng > maxLng) maxLng = p.lng;
  }
  const center = { lat: (minLat + maxLat) / 2, lng: (minLng + maxLng) / 2 };
  const padW = Math.max(80, width - 120);
  const padH = Math.max(80, height - 110);
  let zoom = 15;
  for (let z = 16; z >= MIN_MAP_ZOOM; z--) {
    const tl = latLngToWorldPx(maxLat, minLng, z);
    const br = latLngToWorldPx(minLat, maxLng, z);
    if (Math.abs(br.x - tl.x) <= padW && Math.abs(br.y - tl.y) <= padH) {
      zoom = z;
      break;
    }
  }
  return { center, zoom };
}

function GeminiMapsPreview({
  places,
  route,
  client,
  onRouteResolved,
}: {
  places: MapsPlaceMeta[];
  route: MapsRouteMeta | null;
  client: ApiClient;
  onRouteResolved?: (geom: MapRouteGeometry | null) => void;
}) {
  const { intlLocale } = useI18n();
  const t = useTranslator(geminiCardsDict);
  const containerRef = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ width: 680, height: MAP_HEIGHT });
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [failedTiles, setFailedTiles] = useState(0);
  const [totalTiles, setTotalTiles] = useState(0);
  const [roadRoute, setRoadRoute] = useState<MapRouteGeometry | null>(null);
  const [tileDataUrls, setTileDataUrls] = useState<Record<string, string>>({});
  const fetchedTilesRef = useRef<Set<string>>(new Set());
  const dragRef = useRef<{
    pointerId: number;
    startX: number;
    startY: number;
    startCenterPx: { x: number; y: number };
    zoom: number;
    moved: boolean;
  } | null>(null);

  const validPlaces = useMemo(
    () =>
      places.filter(
        (p): p is MapsPlaceMeta & { lat: number; lng: number } =>
          typeof p.lat === "number" &&
          typeof p.lng === "number" &&
          Number.isFinite(p.lat) &&
          Number.isFinite(p.lng),
      ),
    [places],
  );
  const routePoints = useMemo(() => parseRoutePoints(route), [route]);
  const allPoints = useMemo(
    () =>
      validPlaces.length > 0
        ? validPlaces.map((p) => ({ lat: p.lat, lng: p.lng }))
        : routePoints,
    [validPlaces, routePoints],
  );

  const [view, setView] = useState(() =>
    computeInitialMapView(
      allPoints.length > 0 ? allPoints : routePoints,
      680,
      MAP_HEIGHT,
    ),
  );

  const resetView = () => {
    const pts = validPlaces.length > 0 ? validPlaces.map((p) => ({ lat: p.lat, lng: p.lng })) : routePoints;
    setView(computeInitialMapView(pts.length > 0 ? pts : routePoints, size.width, size.height));
  };

  useEffect(() => {
    const el = containerRef.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver((entries) => {
      const rect = entries[0]?.contentRect;
      if (rect && rect.width > 0) {
        setSize({ width: Math.round(rect.width), height: MAP_HEIGHT });
      }
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  useEffect(() => {
    setView(
      computeInitialMapView(
        allPoints.length > 0 ? allPoints : routePoints,
        size.width,
        size.height,
      ),
    );
    // Re-fit only when the underlying place/route set changes, not on drag.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [validPlaces.map((p) => p.place_id).join(","), route?.url ?? ""]);

  // Fetch real road driving geometry via OSRM proxy (graceful fallback to straight line)
  useEffect(() => {
    if (routePoints.length < 2) {
      setRoadRoute(null);
      onRouteResolved?.(null);
      return;
    }
    let cancelled = false;
    const from = `${routePoints[0]!.lat},${routePoints[0]!.lng}`;
    const to = `${routePoints[routePoints.length - 1]!.lat},${routePoints[routePoints.length - 1]!.lng}`;
    client
      .getMapRoute(from, to)
      .then((geom) => {
        if (!cancelled) {
          setRoadRoute(geom);
          onRouteResolved?.(geom);
        }
      })
      .catch(() => {
        if (!cancelled) {
          setRoadRoute(null);
          onRouteResolved?.(null);
        }
      });
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [route?.url ?? ""]);

  if (validPlaces.length === 0 && routePoints.length === 0) return null;

  const centerPx = latLngToWorldPx(view.center.lat, view.center.lng, view.zoom);
  const halfW = size.width / 2;
  const halfH = size.height / 2;
  const minTileX = Math.floor((centerPx.x - halfW) / TILE_SIZE);
  const maxTileX = Math.floor((centerPx.x + halfW) / TILE_SIZE);
  const minTileY = Math.floor((centerPx.y - halfH) / TILE_SIZE);
  const maxTileY = Math.floor((centerPx.y + halfH) / TILE_SIZE);
  const numTiles = Math.pow(2, view.zoom);

  const tiles: { key: string; z: number; x: number; y: number; url: string; left: number; top: number }[] = [];
  for (let tx = minTileX; tx <= maxTileX; tx++) {
    for (let ty = minTileY; ty <= maxTileY; ty++) {
      if (ty < 0 || ty >= numTiles) continue;
      const wrappedX = ((tx % numTiles) + numTiles) % numTiles;
      const tileId = `${view.zoom}/${wrappedX}/${ty}`;
      const cachedUrl = tileDataUrls[tileId];
      tiles.push({
        key: `${tileId}/${tx}`,
        z: view.zoom,
        x: wrappedX,
        y: ty,
        url: cachedUrl ?? client.mapTileUrl(view.zoom, wrappedX, ty),
        left: tx * TILE_SIZE - centerPx.x + halfW,
        top: ty * TILE_SIZE - centerPx.y + halfH,
      });
      if (client.getMapTileDataUrl && !fetchedTilesRef.current.has(tileId)) {
        fetchedTilesRef.current.add(tileId);
        client
          .getMapTileDataUrl(view.zoom, wrappedX, ty)
          .then((dataUrl) => {
            setTileDataUrls((prev) => (prev[tileId] ? prev : { ...prev, [tileId]: dataUrl }));
          })
          .catch(() => {
            // Direct OSM URL remains active as fallback
          });
      }
    }
  }

  const project = (pt: LatLng) => {
    const wp = latLngToWorldPx(pt.lat, pt.lng, view.zoom);
    return { x: wp.x - centerPx.x + halfW, y: wp.y - centerPx.y + halfH };
  };

  const selectedPlace = validPlaces.find((p) => p.place_id === selectedId) ?? null;

  const handlePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if ((e.target as HTMLElement).closest("button, a")) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    dragRef.current = {
      pointerId: e.pointerId,
      startX: e.clientX,
      startY: e.clientY,
      startCenterPx: centerPx,
      zoom: view.zoom,
      moved: false,
    };
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const d = dragRef.current;
    if (!d || d.pointerId !== e.pointerId) return;
    const dx = e.clientX - d.startX;
    const dy = e.clientY - d.startY;
    if (Math.abs(dx) > 3 || Math.abs(dy) > 3) d.moved = true;
    const next = worldPxToLatLng(d.startCenterPx.x - dx, d.startCenterPx.y - dy, d.zoom);
    setView({ center: next, zoom: d.zoom });
  };

  const handlePointerUp = (e: React.PointerEvent<HTMLDivElement>) => {
    const d = dragRef.current;
    if (!d || d.pointerId !== e.pointerId) return;
    if (!d.moved) setSelectedId(null);
    dragRef.current = null;
  };

  const zoomBy = (delta: number) => {
    setView((prev) => ({
      ...prev,
      zoom: Math.max(MIN_MAP_ZOOM, Math.min(MAX_MAP_ZOOM, prev.zoom + delta)),
    }));
  };

  const activeRoutePts: LatLng[] = roadRoute
    ? roadRoute.points.map(([lat, lng]) => ({ lat, lng }))
    : routePoints;
  const routeScreenPts = activeRoutePts.map(project);
  const isRoadLine = Boolean(roadRoute && roadRoute.points.length >= 2);
  const allTilesFailed = totalTiles > 0 && failedTiles >= tiles.length;

  return (
    <div
      ref={containerRef}
      className="gem-map-preview"
      onPointerDown={handlePointerDown}
      onPointerMove={handlePointerMove}
      onPointerUp={handlePointerUp}
      onPointerCancel={handlePointerUp}
      role="region"
      aria-label={t("mapsPreviewAria")}
    >
      <div className="gem-map-tiles-layer">
        {tiles.map((t) => (
          <img
            key={t.key}
            src={t.url}
            alt=""
            width={TILE_SIZE}
            height={TILE_SIZE}
            draggable={false}
            className="gem-map-tile"
            style={{ left: t.left, top: t.top }}
            onLoad={() => setTotalTiles((n) => n + 1)}
            onError={() => {
              setTotalTiles((n) => n + 1);
              setFailedTiles((n) => n + 1);
            }}
          />
        ))}
      </div>

      {routeScreenPts.length >= 2 && (
        <svg
          className="gem-map-route-svg"
          width={size.width}
          height={size.height}
          viewBox={`0 0 ${size.width} ${size.height}`}
          aria-hidden="true"
        >
          {isRoadLine && (
            <polyline
              points={routeScreenPts.map((p) => `${p.x},${p.y}`).join(" ")}
              fill="none"
              stroke="#ffffff"
              strokeWidth="6.5"
              strokeLinecap="round"
              strokeLinejoin="round"
              opacity="0.85"
            />
          )}
          <polyline
            points={routeScreenPts.map((p) => `${p.x},${p.y}`).join(" ")}
            fill="none"
            stroke="#1a73e8"
            strokeWidth={isRoadLine ? "4" : "3.5"}
            strokeLinecap="round"
            strokeLinejoin="round"
            strokeDasharray={isRoadLine ? undefined : "7 7"}
            opacity="0.95"
          />
          <circle
            cx={routeScreenPts[0]!.x}
            cy={routeScreenPts[0]!.y}
            r="6"
            fill="#1a73e8"
            stroke="#fff"
            strokeWidth="2.5"
          />
        </svg>
      )}

      <div className="gem-map-pins-layer">
        {validPlaces.map((pl) => {
          const pt = project({ lat: pl.lat, lng: pl.lng });
          const isActive = selectedId === pl.place_id;
          return (
            <button
              key={pl.place_id}
              type="button"
              className={`gem-map-marker ${isActive ? "active" : ""}`}
              style={{ left: pt.x, top: pt.y }}
              title={pl.name}
              aria-label={pl.name}
              onClick={(e) => {
                e.stopPropagation();
                setSelectedId(isActive ? null : pl.place_id);
              }}
            >
              <svg width="30" height="38" viewBox="0 0 30 38" aria-hidden="true">
                <path
                  d="M15 1C7.27 1 1 7.27 1 15c0 10.5 14 22 14 22s14-11.5 14-22C29 7.27 22.73 1 15 1z"
                  fill="#ea4335"
                  stroke="#ffffff"
                  strokeWidth="2"
                />
                <circle cx="15" cy="14.5" r="5" fill="#b31412" />
              </svg>
            </button>
          );
        })}
      </div>

      <div className="gem-map-head-pill">
        <MapPin size={14} />
        <span>
          {validPlaces.length === 1
            ? validPlaces[0]!.name
            : t("mapsPlacesCount", {
                count: validPlaces.length || routePoints.length,
              })}
        </span>
      </div>

      {selectedPlace && (
        <div className="gem-map-popup" onClick={(e) => e.stopPropagation()}>
          <div className="gem-map-popup-head">
            <strong>{selectedPlace.name}</strong>
            <button
              type="button"
              className="gem-map-popup-close"
              onClick={() => setSelectedId(null)}
              aria-label={t("mapsClosePopupAria")}
            >
              <X size={14} />
            </button>
          </div>
          {typeof selectedPlace.rating === "number" && (
            <div className="gem-maps-rating-row">
              <span className="gem-maps-rating">
                <Star size={11} fill="currentColor" stroke="none" />
                <span>{selectedPlace.rating.toFixed(1)}</span>
              </span>
              {selectedPlace.review_count ? (
                <span className="gem-maps-muted">
                  ({selectedPlace.review_count.toLocaleString(intlLocale)})
                </span>
              ) : null}
              {selectedPlace.category && (
                <span className="gem-maps-muted">· {selectedPlace.category}</span>
              )}
            </div>
          )}
          {selectedPlace.address && (
            <div className="gem-maps-muted">{selectedPlace.address}</div>
          )}
          {selectedPlace.maps_url && (
            <a
              href={selectedPlace.maps_url}
              target="_blank"
              rel="noopener noreferrer"
              className="gem-map-popup-link"
            >
              <span>{t("mapsOpenInGoogleMaps")}</span>
              <ExternalLink size={11} />
            </a>
          )}
        </div>
      )}

      {allTilesFailed && (
        <div className="gem-map-offline-pill">
          {t("mapsTilesOffline")}
        </div>
      )}

      <div className="gem-map-controls">
        <button
          type="button"
          className="gem-map-ctrl-btn"
          onClick={resetView}
          aria-label={t("mapsFitAllMarkers")}
          title={t("mapsFitAllMarkers")}
        >
          <LocateFixed size={15} />
        </button>
        <div className="gem-map-zoom-group">
          <button
            type="button"
            className="gem-map-ctrl-btn"
            onClick={() => zoomBy(1)}
            disabled={view.zoom >= MAX_MAP_ZOOM}
            aria-label={t("mapsZoomIn")}
            title={t("mapsZoomIn")}
          >
            <Plus size={16} />
          </button>
          <span className="gem-map-zoom-sep" />
          <button
            type="button"
            className="gem-map-ctrl-btn"
            onClick={() => zoomBy(-1)}
            disabled={view.zoom <= MIN_MAP_ZOOM}
            aria-label={t("mapsZoomOut")}
            title={t("mapsZoomOut")}
          >
            <Minus size={16} />
          </button>
        </div>
      </div>

      <a
        href="https://www.openstreetmap.org/copyright"
        target="_blank"
        rel="noopener noreferrer"
        className="gem-map-attribution"
      >
        © OpenStreetMap
      </a>
    </div>
  );
}

function formatRouteStats(geom: MapRouteGeometry | null): string | null {
  if (!geom || geom.distance_m <= 0) return null;
  const isRu = getLocale() === "ru";
  const kmRaw = (geom.distance_m / 1000).toFixed(1);
  const km = isRu ? kmRaw.replace(".", ",") : kmRaw;
  const mins = Math.max(1, Math.round(geom.duration_s / 60));
  return tStatic("mapsRouteStats", { km, mins });
}

export function GeminiMapsSection({
  places,
  route,
  client,
}: {
  places: MapsPlaceMeta[];
  route: MapsRouteMeta | null;
  client: ApiClient;
}) {
  const { intlLocale } = useI18n();
  const t = useTranslator(geminiCardsDict);
  const [resolvedRoute, setResolvedRoute] = useState<MapRouteGeometry | null>(null);
  if (places.length === 0 && !route) return null;
  const routeStats = formatRouteStats(resolvedRoute);
  return (
    <div className="gem-maps-section">
      <GeminiMapsPreview
        places={places}
        route={route}
        client={client}
        onRouteResolved={setResolvedRoute}
      />
      {places.length > 0 && (
        <div className="gem-maps-grid">
          {places.map((pl) => (
            <div key={pl.place_id} className="gem-maps-card">
              <div className="gem-maps-card-head">
                <span className="gem-maps-pin">
                  <MapPin size={18} />
                </span>
                <div className="gem-maps-card-title-wrap">
                  <div className="gem-maps-title">{pl.name}</div>
                  <div className="gem-maps-rating-row">
                    {typeof pl.rating === "number" && (
                      <span className="gem-maps-rating">
                        <Star size={12} fill="currentColor" stroke="none" />
                        <span>{pl.rating.toFixed(1)}</span>
                        {pl.review_count ? (
                          <span className="gem-maps-muted">({pl.review_count.toLocaleString(intlLocale)})</span>
                        ) : null}
                      </span>
                    )}
                    {pl.category && <span className="gem-maps-muted">· {pl.category}</span>}
                  </div>
                </div>
              </div>
              {pl.address && <div className="gem-maps-detail">{pl.address}</div>}
              {pl.hours && (
                <div className="gem-maps-detail">
                  <Clock size={12} />
                  <span>{pl.hours}</span>
                </div>
              )}
              {pl.phone && (
                <div className="gem-maps-detail">
                  <Phone size={12} />
                  <span>{pl.phone}</span>
                </div>
              )}
              {pl.maps_url && (
                <div className="gem-maps-actions">
                  <a
                    href={pl.maps_url}
                    target="_blank"
                    rel="noopener noreferrer"
                    className="gem-maps-btn"
                  >
                    <span>{t("mapsOpenInMaps")}</span>
                    <ExternalLink size={12} />
                  </a>
                </div>
              )}
            </div>
          ))}
        </div>
      )}

      {route && (
        <a
          href={route.url}
          target="_blank"
          rel="noopener noreferrer"
          className="gem-maps-route-card"
        >
          <span className="gem-maps-pin route">
            <Navigation size={18} />
          </span>
          <div className="gem-maps-route-meta">
            <div className="gem-maps-title">{route.title}</div>
            {(route.summary || routeStats) && (
              <div className="gem-maps-muted">
                {[route.summary, routeStats].filter(Boolean).join(" · ")}
              </div>
            )}
          </div>
          <span className="gem-dr-open-btn gem-maps-route-btn">{t("mapsDirections")}</span>
        </a>
      )}
    </div>
  );
}

/* ---------- 9. Gemini Google Drive File Chips (Docs / Sheets / Slides) ---------- */

export function GeminiDriveFilesRow({ files }: { files: DriveFileMeta[] }) {
  const t = useTranslator(geminiCardsDict);
  const [copiedIdx, setCopiedIdx] = useState<number | null>(null);
  if (files.length === 0) return null;
  const handleCopy = async (e: React.MouseEvent, url: string, idx: number) => {
    e.preventDefault();
    e.stopPropagation();
    try {
      await navigator.clipboard.writeText(url);
      setCopiedIdx(idx);
      setTimeout(() => setCopiedIdx(null), 1400);
    } catch {
      // Ignore clipboard failures
    }
  };
  return (
    <div className="gem-drive-row">
      {files.map((f, idx) => {
        const isSheet = f.kind === "spreadsheet";
        const isDoc = f.kind === "document";
        const isSlide = f.kind === "presentation";
        const label = isSheet
          ? t("driveSheets")
          : isDoc
            ? t("driveDocs")
            : isSlide
              ? t("driveSlides")
              : t("driveDefault");
        const badgeCls = isSheet
          ? "sheets"
          : isDoc
            ? "docs"
            : isSlide
              ? "slides"
              : "drive";
        return (
          <a
            key={`${f.url}_${idx}`}
            href={f.url}
            target="_blank"
            rel="noopener noreferrer"
            className="gem-drive-chip"
            title={f.title}
          >
            <span className={`gem-drive-icon ${badgeCls}`}>
              {isSheet ? (
                <FileSpreadsheet size={18} />
              ) : isSlide ? (
                <Presentation size={18} />
              ) : (
                <FileText size={18} />
              )}
            </span>
            <span className="gem-drive-meta">
              <span className="gem-drive-title">{f.title}</span>
              <span className="gem-drive-sub">{label}</span>
            </span>
            <button
              type="button"
              className="gem-drive-copy-btn"
              title={t("driveCopyLink")}
              aria-label={t("driveCopyLink")}
              onClick={(e) => void handleCopy(e, f.url, idx)}
            >
              {copiedIdx === idx ? <Check size={14} /> : <Copy size={14} />}
            </button>
            <span className="gem-drive-open">{t("open")}</span>
          </a>
        );
      })}
    </div>
  );
}

/* ---------- 10. Gemini Generated Video Player & Mini-App Fallback ---------- */

export function GeminiVideoPlayerCard({
  item,
  attachment,
  client,
  sourceUrl,
  chatId,
  nodeId,
}: {
  item: GeneratedVideoMeta;
  attachment?: AttachmentRef;
  client: ApiClient;
  sourceUrl?: string | null;
  chatId?: string;
  nodeId?: string;
}) {
  const t = useTranslator(geminiCardsDict);
  const frameRef = useRef<HTMLDivElement | null>(null);
  const videoRef = useRef<HTMLVideoElement | null>(null);
  const [resolvedAtt, setResolvedAtt] = useState<AttachmentRef | undefined>(attachment);
  const [fetching, setFetching] = useState(false);
  const [fetchError, setFetchError] = useState<string | null>(null);
  const [autoPlayAfterFetch, setAutoPlayAfterFetch] = useState(false);
  const [playing, setPlaying] = useState(false);
  const [muted, setMuted] = useState(false);
  const [currentTime, setCurrentTime] = useState(0);
  const [duration, setDuration] = useState(0);
  const [speedIdx, setSpeedIdx] = useState(0);
  const [isFullscreen, setIsFullscreen] = useState(false);
  const [controlsVisible, setControlsVisible] = useState(true);
  const [mediaError, setMediaError] = useState(false);
  const hideTimerRef = useRef<number | null>(null);

  useEffect(() => {
    setResolvedAtt(attachment);
  }, [attachment]);

  const activeAtt = resolvedAtt;
  const hasLocalBytes =
    !!activeAtt &&
    !!activeAtt.relative_path &&
    !/^https?:\/\//i.test(activeAtt.relative_path) &&
    (activeAtt.size_bytes > 0 || !!activeAtt.sha256);

  const localUrl = hasLocalBytes && activeAtt ? client.mediaUrl(activeAtt.relative_path) : "";
  const attMime = (activeAtt?.mime_type ?? "").toLowerCase();
  const relLower = (activeAtt?.relative_path ?? "").toLowerCase();
  const isPosterImage =
    hasLocalBytes &&
    (attMime.startsWith("image/") ||
      relLower.endsWith(".jpeg") ||
      relLower.endsWith(".jpg") ||
      relLower.endsWith(".png") ||
      relLower.endsWith(".webp"));
  const isLocalVideo =
    hasLocalBytes &&
    !isPosterImage &&
    (attMime.startsWith("video/") || relLower.endsWith(".mp4") || relLower.endsWith(".webm"));

  const canRefetch = Boolean(chatId && nodeId);
  const openHref = sourceUrl || item.download_url || "";
  const downloadHref = isLocalVideo ? localUrl : item.download_url || sourceUrl || "";
  const filename = item.filename ?? `${item.title || "video"}.mp4`;
  const speed = SPEED_CYCLE[speedIdx] ?? 1;
  const progressPct = duration > 0 ? Math.min(100, Math.max(0, (currentTime / duration) * 100)) : 0;

  useEffect(() => {
    setPlaying(false);
    setCurrentTime(0);
    setDuration(0);
    setMediaError(false);
    setControlsVisible(true);
  }, [localUrl]);

  useEffect(() => {
    if (isLocalVideo && autoPlayAfterFetch && videoRef.current) {
      setAutoPlayAfterFetch(false);
      void videoRef.current.play().catch(() => {});
    }
  }, [isLocalVideo, autoPlayAfterFetch, localUrl]);

  const handleRefetch = async () => {
    if (!chatId || !nodeId || fetching) return;
    setFetching(true);
    setFetchError(null);
    try {
      const updated = await client.refetchChatVideo(
        chatId,
        nodeId,
        item.attachment_id ?? activeAtt?.id ?? null,
      );
      const node = updated.nodes[nodeId];
      const nextAtt = node?.attachments.find(
        (a) =>
          (item.attachment_id && a.id === item.attachment_id) ||
          a.mime_type.toLowerCase().startsWith("video/"),
      );
      if (nextAtt && nextAtt.mime_type.toLowerCase().startsWith("video/")) {
        setResolvedAtt(nextAtt);
        setAutoPlayAfterFetch(true);
      } else {
        setFetchError(t("videoLoadError"));
      }
    } catch (err) {
      setFetchError(err instanceof Error ? err.message : String(err));
    } finally {
      setFetching(false);
    }
  };

  useEffect(() => {
    if (videoRef.current) {
      videoRef.current.playbackRate = speed;
    }
  }, [speed]);

  useEffect(() => {
    const onFsChange = () => {
      setIsFullscreen(document.fullscreenElement === frameRef.current);
    };
    document.addEventListener("fullscreenchange", onFsChange);
    return () => {
      document.removeEventListener("fullscreenchange", onFsChange);
      if (hideTimerRef.current !== null) window.clearTimeout(hideTimerRef.current);
    };
  }, []);

  const revealControls = (autoHide = true) => {
    setControlsVisible(true);
    if (hideTimerRef.current !== null) {
      window.clearTimeout(hideTimerRef.current);
      hideTimerRef.current = null;
    }
    if (autoHide && playing) {
      hideTimerRef.current = window.setTimeout(() => setControlsVisible(false), 2400);
    }
  };

  const togglePlay = async () => {
    const el = videoRef.current;
    if (!el || !isLocalVideo || mediaError) return;
    if (el.paused) {
      try {
        await el.play();
        revealControls(true);
      } catch {
        setMediaError(true);
      }
    } else {
      el.pause();
      revealControls(false);
    }
  };

  const toggleMute = () => {
    const el = videoRef.current;
    if (!el) return;
    const next = !el.muted;
    el.muted = next;
    setMuted(next);
  };

  const toggleFullscreen = async () => {
    const host = frameRef.current;
    const el = videoRef.current;
    try {
      if (document.fullscreenElement === host) {
        await document.exitFullscreen();
      } else if (host?.requestFullscreen) {
        await host.requestFullscreen();
      } else if (el && "webkitEnterFullscreen" in el) {
        (el as HTMLVideoElement & { webkitEnterFullscreen?: () => void }).webkitEnterFullscreen?.();
      }
    } catch {
      // Ignore unsupported fullscreen errors
    }
  };

  const handleScrub = (val: number) => {
    const el = videoRef.current;
    setCurrentTime(val);
    if (el) el.currentTime = val;
  };

  const cycleSpeed = () => {
    setSpeedIdx((i) => (i + 1) % SPEED_CYCLE.length);
  };

  const formatTime = (secs: number) => {
    if (!Number.isFinite(secs) || secs < 0) return "0:00";
    const total = Math.floor(secs);
    const m = Math.floor(total / 60);
    const s = total % 60;
    return `${m}:${String(s).padStart(2, "0")}`;
  };

  const showBar = !playing || controlsVisible || mediaError;

  return (
    <div
      ref={frameRef}
      className={`gem-video-card ${playing ? "is-playing" : "is-paused"} ${showBar ? "controls-visible" : ""}`}
      onMouseMove={() => isLocalVideo && revealControls(playing)}
      onMouseLeave={() => {
        if (isLocalVideo && playing) setControlsVisible(false);
      }}
    >
      <div className="gem-video-stage">
        {isLocalVideo && !mediaError ? (
          <>
            <video
              ref={videoRef}
              src={localUrl}
              playsInline
              preload="metadata"
              className="gem-video-el"
              onClick={() => void togglePlay()}
              onDoubleClick={() => void toggleFullscreen()}
              onPlay={() => {
                setPlaying(true);
                revealControls(true);
              }}
              onPause={() => {
                setPlaying(false);
                revealControls(false);
              }}
              onEnded={() => {
                setPlaying(false);
                setControlsVisible(true);
              }}
              onTimeUpdate={(e) => setCurrentTime(e.currentTarget.currentTime)}
              onLoadedMetadata={(e) => {
                const d = e.currentTarget.duration;
                if (Number.isFinite(d) && d > 0) setDuration(d);
              }}
              onError={() => {
                setMediaError(true);
                setPlaying(false);
              }}
            />

            {!playing && (
              <button
                type="button"
                className="gem-video-center-play"
                aria-label={t("videoPlay")}
                onClick={() => void togglePlay()}
              >
                <Play size={26} fill="currentColor" strokeWidth={1.6} />
              </button>
            )}

            <div className="gem-video-top-actions">
              {downloadHref && (
                <a
                  href={downloadHref}
                  download={filename}
                  className="gem-video-pill-btn"
                  title={t("download")}
                  aria-label={t("download")}
                >
                  <Download size={15} />
                </a>
              )}
              {openHref && (
                <a
                  href={openHref}
                  target="_blank"
                  rel="noopener noreferrer"
                  className="gem-video-pill-btn"
                  title={t("openInGemini")}
                  aria-label={t("openInGemini")}
                >
                  <ExternalLink size={15} />
                </a>
              )}
            </div>

            <div className="gem-video-controls" onClick={(e) => e.stopPropagation()}>
              <div className="gem-video-scrub-wrap">
                <input
                  type="range"
                  min={0}
                  max={duration > 0 ? duration : 1}
                  step={0.05}
                  value={Math.min(currentTime, duration > 0 ? duration : 1)}
                  aria-label={item.title}
                  className="gem-video-scrub"
                  style={{ "--gem-video-pct": `${progressPct}%` } as React.CSSProperties}
                  onChange={(e) => handleScrub(Number(e.target.value))}
                />
              </div>
              <div className="gem-video-controls-row">
                <div className="gem-video-controls-left">
                  <button
                    type="button"
                    className="gem-video-ctrl-btn"
                    aria-label={playing ? t("videoPause") : t("videoPlay")}
                    title={playing ? t("videoPause") : t("videoPlay")}
                    onClick={() => void togglePlay()}
                  >
                    {playing ? (
                      <Pause size={18} fill="currentColor" />
                    ) : (
                      <Play size={18} fill="currentColor" />
                    )}
                  </button>
                  <span className="gem-video-time">
                    {formatTime(currentTime)} / {formatTime(duration)}
                  </span>
                </div>
                <div className="gem-video-controls-right">
                  <button
                    type="button"
                    className="gem-video-ctrl-btn gem-video-speed-btn"
                    title={t("videoSpeed")}
                    onClick={cycleSpeed}
                  >
                    {speed}×
                  </button>
                  <button
                    type="button"
                    className="gem-video-ctrl-btn"
                    aria-label={muted ? t("videoUnmute") : t("videoMute")}
                    title={muted ? t("videoUnmute") : t("videoMute")}
                    onClick={toggleMute}
                  >
                    {muted ? <VolumeX size={18} /> : <Volume2 size={18} />}
                  </button>
                  <button
                    type="button"
                    className="gem-video-ctrl-btn"
                    aria-label={isFullscreen ? t("videoExitFullscreen") : t("videoFullscreen")}
                    title={isFullscreen ? t("videoExitFullscreen") : t("videoFullscreen")}
                    onClick={() => void toggleFullscreen()}
                  >
                    {isFullscreen ? <Minimize2 size={17} /> : <Maximize2 size={17} />}
                  </button>
                </div>
              </div>
            </div>
          </>
        ) : isPosterImage && localUrl ? (
          <div className="gem-video-poster-wrap">
            <img src={localUrl} alt={item.title} className="gem-video-poster-img" />
            <div className="gem-video-poster-scrim" />
            {canRefetch ? (
              <button
                type="button"
                className={`gem-video-center-play ${fetching ? "is-loading" : ""}`}
                aria-label={fetching ? t("videoLoading") : t("videoPlay")}
                title={fetching ? t("videoLoading") : t("videoPlay")}
                disabled={fetching}
                onClick={() => void handleRefetch()}
              >
                {fetching ? (
                  <Loader2 size={26} className="spin" />
                ) : (
                  <Play size={26} fill="currentColor" strokeWidth={1.6} />
                )}
              </button>
            ) : openHref ? (
              <a
                href={openHref}
                target="_blank"
                rel="noopener noreferrer"
                className="gem-video-center-play"
                aria-label={t("openInGemini")}
                title={t("openInGemini")}
              >
                <Play size={26} fill="currentColor" strokeWidth={1.6} />
              </a>
            ) : (
              <span className="gem-video-center-play is-disabled" aria-hidden="true">
                <Play size={26} fill="currentColor" strokeWidth={1.6} />
              </span>
            )}
            <div className="gem-video-top-actions is-always">
              {openHref && (
                <a
                  href={openHref}
                  target="_blank"
                  rel="noopener noreferrer"
                  className="gem-video-pill-btn gem-video-pill-labeled"
                >
                  <ExternalLink size={14} />
                  <span>{t("openInGemini")}</span>
                </a>
              )}
              {downloadHref && (
                <a
                  href={downloadHref}
                  download={filename}
                  target="_blank"
                  rel="noopener noreferrer"
                  className="gem-video-pill-btn"
                  title={t("download")}
                  aria-label={t("download")}
                >
                  <Download size={15} />
                </a>
              )}
            </div>
            <div className="gem-video-poster-caption">
              <span className="gem-video-poster-hint">
                {fetching
                  ? t("videoLoading")
                  : fetchError
                    ? t("videoFetchFailed", { error: fetchError })
                    : t("videoPosterOnlyHint")}
              </span>
            </div>
          </div>
        ) : (
          <div className="gem-video-offline">
            <p>
              {fetchError
                ? t("videoFetchFailed", { error: fetchError })
                : mediaError
                  ? t("videoLoadError")
                  : t("videoNotDownloaded")}
            </p>
            <div className="gem-video-offline-actions">
              {canRefetch && (
                <button
                  type="button"
                  className="gem-maps-btn"
                  disabled={fetching}
                  onClick={() => void handleRefetch()}
                >
                  {fetching ? <Loader2 size={13} className="spin" /> : <RotateCw size={13} />}
                  <span>{fetching ? t("videoLoading") : t("videoRetry")}</span>
                </button>
              )}
              {openHref && (
                <a
                  href={openHref}
                  target="_blank"
                  rel="noopener noreferrer"
                  className="gem-maps-btn"
                >
                  <ExternalLink size={13} />
                  <span>{t("openInGemini")}</span>
                </a>
              )}
              {downloadHref && (
                <a
                  href={downloadHref}
                  download={filename}
                  target={isLocalVideo ? undefined : "_blank"}
                  rel={isLocalVideo ? undefined : "noopener noreferrer"}
                  className="gem-maps-btn"
                >
                  <Download size={13} />
                  <span>{t("download")}</span>
                </a>
              )}
            </div>
          </div>
        )}
      </div>
    </div>
  );
}

export function GeminiMiniAppFallbackCard({
  title,
  templateName,
  sourceUrl,
}: {
  title: string;
  templateName: string;
  sourceUrl?: string | null;
}) {
  const t = useTranslator(geminiCardsDict);
  return (
    <div className="gem-miniapp-fallback">
      <span className="gem-dr-chip-icon">
        <Code2 size={22} strokeWidth={1.7} />
      </span>
      <div className="gem-miniapp-meta">
        <div className="gem-maps-title">{title}</div>
        <div className="gem-maps-muted">
          {t("miniAppUnavailable", { name: templateName })}
        </div>
      </div>
      {sourceUrl && (
        <a
          href={sourceUrl}
          target="_blank"
          rel="noopener noreferrer"
          className="gem-dr-open-btn gem-maps-route-btn"
        >
          {t("openInGemini")}
        </a>
      )}
    </div>
  );
}
