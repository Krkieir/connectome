import { useEffect, useMemo, useRef, useState } from "react";
import {
  Check,
  ChevronDown,
  Copy,
  Download,
  ExternalLink,
  Globe,
  MoreVertical,
  Pause,
  Play,
  Share2,
  X,
} from "lucide-react";
import type { ApiClient } from "../api/client";
import type {
  AttachmentRef,
  AudioOverviewMeta,
  DeepResearchPlanMeta,
  DeepResearchReportMeta,
  DeepResearchReportSource,
  WidgetRef,
} from "../api/types";
import type { SourceCitation } from "../utils/markdown";
import { MarkdownView } from "./MarkdownView";
import { Menu } from "./Menu";
import { WidgetFrame } from "./WidgetFrame";

const SPEED_CYCLE = [1, 1.25, 1.5, 0.5, 0.75] as const;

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
  const day = d.getDate();
  const month = d
    .toLocaleString("ru-RU", { month: "short" })
    .replace(/\.$/, "");
  const time = d.toLocaleTimeString("ru-RU", {
    hour: "2-digit",
    minute: "2-digit",
  });
  return `${day} ${month}., ${time}`;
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
    const title = typeof o.title === "string" && o.title.trim() ? o.title.trim() : "Аудиопересказ";
    const attId = typeof o.attachment_id === "string" ? o.attachment_id : null;
    if (attId) handledAttachmentIds.add(attId);
    items.push({
      title,
      subtitle:
        typeof o.subtitle === "string" && o.subtitle.trim()
          ? o.subtitle.trim()
          : "Аудиопересказ, сгенерированный Gemini",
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
        title: baseTitle || "Аудиопересказ",
        subtitle: "Аудиопересказ, сгенерированный Gemini",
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
    confirm_label: typeof o.confirm_label === "string" ? o.confirm_label : "Начать исследование",
    edit_label: typeof o.edit_label === "string" ? o.edit_label : "Изменить план",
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
    if (typeof o.title === "string" && typeof o.content_md === "string" && o.content_md.trim()) {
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
      return {
        report: {
          id: typeof o.id === "string" ? o.id : "dr_report",
          title: o.title,
          timestamp: typeof o.timestamp === "string" ? o.timestamp : timestamp,
          content_md: o.content_md,
          sources,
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
        title: widgets[0]?.title || "Отчёт Deep Research",
        timestamp,
        content_md:
          "Полный текст отчёта Deep Research появится здесь после повторной синхронизации этого чата с Gemini.",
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
      : "Аудиопересказ, сгенерированный Gemini";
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
                · аудио не загружено локально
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
              aria-label="Воспроизведение аудио"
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
            aria-label={`Скорость воспроизведения: ${currentSpeed}`}
            title={`Скорость: ${currentSpeed}×`}
          >
            <SpeedLabel speed={currentSpeed} />
          </button>

          <div className="gem-audio-middle-btns">
            <button
              type="button"
              className="gem-audio-icon-btn"
              onClick={() => seekBy(-10)}
              disabled={!audioSrc || mediaError}
              aria-label="Назад на 10 секунд"
              title="Назад на 10 секунд"
            >
              <IconReplay10 size={24} />
            </button>

            <button
              type="button"
              className="gem-audio-play-btn"
              onClick={() => void togglePlay()}
              disabled={!audioSrc || mediaError}
              aria-label={playing ? "Пауза" : "Воспроизвести аудио"}
              title={
                !audioSrc || mediaError
                  ? "Синхронизируйте чат для загрузки аудио"
                  : playing
                    ? "Пауза"
                    : "Воспроизвести"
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
              aria-label="Вперед на 10 секунд"
              title="Вперед на 10 секунд"
            >
              <IconForward10 size={24} />
            </button>
          </div>

          <Menu
            trigger={<MoreVertical size={20} />}
            title="Другие варианты"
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
                    <span>Скачать</span>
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
                    <span>Открыть в Gemini</span>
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
                  <span>{copiedTitle ? "Скопировано" : "Копировать название"}</span>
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
                          {isExpanded ? "Свернуть" : "Ещё"}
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
      <div className="gem-dr-chip-actions">
        <button
          type="button"
          className="gem-dr-open-btn"
          onClick={(e) => {
            e.stopPropagation();
            onOpen();
          }}
        >
          Открыть
        </button>
      </div>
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

function convertCiteMarkersToMarkdown(
  md: string,
  sources: DeepResearchReportSource[],
): string {
  if (!sources.length || !md.includes("[cite:")) return md;
  const byIdx = new Map<number, DeepResearchReportSource>();
  for (const s of sources) byIdx.set(s.index, s);
  return md.replace(/\[cite:\s*([\d,\s]+)\]/gi, (_full, rawList: string) => {
    const nums = rawList
      .split(",")
      .map((s) => Number.parseInt(s.trim(), 10))
      .filter((n) => Number.isFinite(n) && n > 0);
    const links: string[] = [];
    for (const n of nums.slice(0, 4)) {
      const src = byIdx.get(n);
      if (src) {
        const safeUrl = src.url.replace(/\(/g, "%28").replace(/\)/g, "%29");
        const safeTitle = src.title.replace(/"/g, '\\"').replace(/\r?\n/g, " ");
        links.push(`[${n}](${safeUrl} "connectome-cite: ${safeTitle}")`);
      }
    }
    return links.length > 0 ? ` ${links.join(" ")}` : "";
  });
}

export function GeminiDeepResearchPanel({
  report,
  widgets,
  widgetUrls,
  client,
  onClose,
  onMenuOpenChange,
}: {
  report: DeepResearchReportMeta;
  widgets: WidgetRef[];
  widgetUrls: Record<string, string>;
  client: ApiClient;
  onClose: () => void;
  onMenuOpenChange?: (open: boolean) => void;
}) {
  const scrollRef = useRef<HTMLDivElement>(null);
  const [sourcesOpen, setSourcesOpen] = useState(true);
  const [copiedMd, setCopiedMd] = useState(false);

  const sources = report.sources ?? [];
  const toc = useMemo(() => extractToc(report.content_md), [report.content_md]);
  const displayMd = useMemo(
    () => convertCiteMarkersToMarkdown(report.content_md, sources),
    [report.content_md, sources],
  );
  const mdCitations: SourceCitation[] = useMemo(
    () =>
      sources.map((s) => ({
        url: s.url,
        title: s.title,
        cite_index: s.index,
        site_name: hostFromUrl(s.url),
      })),
    [sources],
  );

  const reportWidgets = useMemo(() => {
    const idSet = new Set(report.widget_ids ?? []);
    return idSet.size > 0 ? widgets.filter((w) => idSet.has(w.id)) : [];
  }, [report.widget_ids, widgets]);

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
      setCopiedMd(true);
      setTimeout(() => setCopiedMd(false), 1500);
    } catch {
      // Ignore clipboard failures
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
          <IconTravelExplore size={20} />
          <h2 className="gem-dr-panel-title" title={report.title}>
            {report.title}
          </h2>
        </div>

        <div className="gem-dr-panel-actions">
          {toc.length > 0 && (
            <Menu
              trigger={
                <>
                  <span>Содержание</span>
                  <ChevronDown size={15} />
                </>
              }
              title="Содержание"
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
                <span>Экспорт</span>
                <ChevronDown size={15} />
              </>
            }
            title="Поделиться и экспортировать"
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
                    void handleCopyMarkdown();
                    close();
                  }}
                >
                  {copiedMd ? <Check size={15} /> : <Copy size={15} />}
                  <span>{copiedMd ? "Скопировано" : "Копировать Markdown"}</span>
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
                  <span>Скачать .md</span>
                </button>
              </>
            )}
          </Menu>

          <button
            type="button"
            className="gem-dr-close-btn"
            onClick={onClose}
            aria-label="Закрыть панель"
            title="Закрыть панель"
          >
            <X size={20} />
          </button>
        </div>
      </div>

      <div ref={scrollRef} className="gem-dr-panel-scroll">
        <div className="gem-dr-panel-content">
          <MarkdownView
            content={displayMd}
            provider="gemini"
            citations={mdCitations}
          />

          {reportWidgets.length > 0 && (
            <div className="gem-dr-panel-widgets">
              {reportWidgets.map((w) => (
                <WidgetFrame
                  key={w.id}
                  widget={w}
                  widgetUrl={widgetUrls[w.sha256]}
                  client={client}
                />
              ))}
            </div>
          )}

          {sources.length > 0 && (
            <div className="gem-dr-panel-sources">
              <button
                type="button"
                className={`gem-thinking-pill ${sourcesOpen ? "open" : ""}`}
                onClick={() => setSourcesOpen((v) => !v)}
              >
                <Globe size={14} />
                <span>Источники, использованные в отчете ({sources.length})</span>
                <ChevronDown
                  size={15}
                  className={`gem-thinking-chevron ${sourcesOpen ? "open" : ""}`}
                />
              </button>
              {sourcesOpen && (
                <div className="web-sources-grid">
                  {sources.map((s) => (
                    <a
                      key={`${s.index}_${s.url}`}
                      href={s.url}
                      target="_blank"
                      rel="noopener noreferrer"
                      className="web-source-card"
                      title={s.title}
                    >
                      <span className="web-source-head">
                        <span className="web-source-idx">{s.index}</span>
                        <span className="web-source-host">{hostFromUrl(s.url)}</span>
                        <ExternalLink size={11} />
                      </span>
                      <span className="web-source-title">{s.title}</span>
                    </a>
                  ))}
                </div>
              )}
            </div>
          )}
        </div>
      </div>
    </aside>
  );
}
