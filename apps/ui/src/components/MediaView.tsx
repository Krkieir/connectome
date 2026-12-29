import { useCallback, useEffect, useMemo, useState } from "react";
import {
  ArrowUpRight,
  ChevronLeft,
  ChevronRight,
  Download,
  FileAudio,
  FileText,
  Film,
  Image as ImageIcon,
  Search,
  X,
} from "lucide-react";
import type { ApiClient } from "../api/client";
import type { GoogleAccountSummary, MediaItem } from "../api/types";
import { useI18n, useTranslator } from "../i18n";
import { projectsDict } from "../i18n/locales/projects";
import { resolveChatAccountLabel } from "../utils/accounts";
import { isMobileViewport } from "../utils/mobile";

type MediaFilter = "all" | "images" | "video" | "files";

const PAGE_DESKTOP = 120;
const PAGE_MOBILE = 48;
const dateFormatters = new Map<string, Intl.DateTimeFormat>();

function getDateFormatter(intlLocale: string): Intl.DateTimeFormat {
  let fmt = dateFormatters.get(intlLocale);
  if (!fmt) {
    fmt = new Intl.DateTimeFormat(intlLocale, {
      day: "2-digit",
      month: "short",
      year: "numeric",
    });
    dateFormatters.set(intlLocale, fmt);
  }
  return fmt;
}

interface MediaViewProps {
  client: ApiClient;
  refreshSignal?: number;
  accounts?: GoogleAccountSummary[];
  /** Chats that pass the archive filter; `null` when nothing is filtered out. */
  visibleChatIds: ReadonlySet<string> | null;
  onSelectChat: (chatId: string) => void;
}

function formatBytes(bytes: number): string {
  if (!bytes || bytes <= 0) return "";
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function formatDate(iso: string | null | undefined, intlLocale: string): string {
  if (!iso) return "";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso.slice(0, 10);
  return getDateFormatter(intlLocale).format(d);
}

function getCategory(mime: string): Exclude<MediaFilter, "all"> {
  const lower = mime.toLowerCase();
  if (lower.startsWith("image/")) return "images";
  if (lower.startsWith("video/")) return "video";
  return "files";
}

function fileExt(filename: string): string {
  const dot = filename.lastIndexOf(".");
  if (dot <= 0 || dot === filename.length - 1) return "";
  return filename.slice(dot + 1).toUpperCase().slice(0, 6);
}

export function MediaView({
  client,
  refreshSignal = 0,
  accounts = [],
  visibleChatIds,
  onSelectChat,
}: MediaViewProps) {
  const { intlLocale } = useI18n();
  const t = useTranslator(projectsDict);
  const [allItems, setItems] = useState<MediaItem[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<MediaFilter>("all");
  const [brokenKeys, setBrokenKeys] = useState<Record<string, boolean>>({});
  const [lightboxIndex, setLightboxIndex] = useState<number | null>(null);
  const pageSize = useMemo(() => (isMobileViewport() ? PAGE_MOBILE : PAGE_DESKTOP), []);
  const [limit, setLimit] = useState(pageSize);

  useEffect(() => {
    setLimit(pageSize);
  }, [filter, query, visibleChatIds, pageSize]);

  const loadMedia = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const data = await client.listMedia();
      setItems(data);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setLoading(false);
    }
  }, [client]);

  useEffect(() => {
    void loadMedia();
  }, [loadMedia, refreshSignal]);

  const items = useMemo(
    () => (visibleChatIds ? allItems.filter((i) => visibleChatIds.has(i.chat_id)) : allItems),
    [allItems, visibleChatIds],
  );

  const counts = useMemo(() => {
    let images = 0;
    let video = 0;
    let files = 0;
    for (const item of items) {
      const cat = getCategory(item.mime_type);
      if (cat === "images") images += 1;
      else if (cat === "video") video += 1;
      else files += 1;
    }
    return { all: items.length, images, video, files };
  }, [items]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    return items.filter((item) => {
      if (filter !== "all" && getCategory(item.mime_type) !== filter) {
        return false;
      }
      if (!q) return true;
      const chatName = (item.chat_custom_title ?? item.chat_title).toLowerCase();
      const accName = (
        resolveChatAccountLabel(
          accounts,
          item.provider,
          item.account_id,
          item.account_label,
        ) ?? ""
      ).toLowerCase();
      return (
        item.filename.toLowerCase().includes(q) ||
        chatName.includes(q) ||
        item.provider.toLowerCase().includes(q) ||
        accName.includes(q) ||
        item.mime_type.toLowerCase().includes(q)
      );
    });
  }, [items, filter, query, accounts]);

  const activeLightboxItem =
    lightboxIndex !== null && lightboxIndex >= 0 && lightboxIndex < filtered.length
      ? filtered[lightboxIndex]
      : null;

  useEffect(() => {
    if (lightboxIndex === null) return;
    if (filtered.length === 0) {
      setLightboxIndex(null);
      return;
    }
    if (lightboxIndex >= filtered.length) {
      setLightboxIndex(filtered.length - 1);
    }
  }, [filtered.length, lightboxIndex]);

  useEffect(() => {
    if (lightboxIndex === null) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setLightboxIndex(null);
      } else if (e.key === "ArrowLeft") {
        setLightboxIndex((idx) =>
          idx === null ? null : (idx - 1 + filtered.length) % filtered.length,
        );
      } else if (e.key === "ArrowRight") {
        setLightboxIndex((idx) =>
          idx === null ? null : (idx + 1) % filtered.length,
        );
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [lightboxIndex, filtered.length]);

  const openChatFromMedia = (chatId: string) => {
    setLightboxIndex(null);
    onSelectChat(chatId);
  };

  return (
    <div className="media-view">
      <div className="media-toolbar">
        <div className="media-toolbar-left">
          <div
            className="media-filter-pills"
            role="tablist"
            aria-label={t("mediaFilterAria")}
          >
            <button
              type="button"
              className={`media-pill ${filter === "all" ? "active" : ""}`}
              onClick={() => setFilter("all")}
            >
              {t("mediaFilterAll", { count: counts.all })}
            </button>
            <button
              type="button"
              className={`media-pill ${filter === "images" ? "active" : ""}`}
              onClick={() => setFilter("images")}
            >
              {t("mediaFilterImages", { count: counts.images })}
            </button>
            {counts.video > 0 && (
              <button
                type="button"
                className={`media-pill ${filter === "video" ? "active" : ""}`}
                onClick={() => setFilter("video")}
              >
                {t("mediaFilterVideo", { count: counts.video })}
              </button>
            )}
            <button
              type="button"
              className={`media-pill ${filter === "files" ? "active" : ""}`}
              onClick={() => setFilter("files")}
            >
              {t("mediaFilterFiles", { count: counts.files })}
            </button>
          </div>
        </div>

        <div className="media-toolbar-right">
          <div className="media-search-box">
            <Search size={15} />
            <input
              type="text"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder={t("mediaSearchPlaceholder")}
              aria-label={t("mediaSearchAria")}
            />
            {query && (
              <button
                type="button"
                className="media-search-clear"
                onClick={() => setQuery("")}
                title={t("mediaSearchClear")}
              >
                <X size={14} />
              </button>
            )}
          </div>

        </div>
      </div>

      <div className="media-content">
        {loading && allItems.length === 0 ? (
          <div className="media-empty-state">{t("mediaLoading")}</div>
        ) : error ? (
          <div className="media-empty-state media-error">
            <p>
              {t("mediaLoadError", {
                error,
              })}
            </p>
            <button
              type="button"
              className="gem-btn-secondary"
              onClick={() => void loadMedia()}
            >
              {t("mediaRetry")}
            </button>
          </div>
        ) : filtered.length === 0 ? (
          <div className="media-empty-state">
            <ImageIcon size={36} strokeWidth={1.5} />
            <p>
              {allItems.length === 0
                ? t("mediaEmptyArchive")
                : t("mediaEmptyFilter")}
            </p>
          </div>
        ) : (
          <>
          <div className="media-grid">
            {filtered.slice(0, limit).map((item, idx) => {
              const itemKey = `${item.chat_id}:${item.node_id}:${item.attachment_id}`;
              const url = client.mediaUrl(item.relative_path);
              const isImage =
                item.mime_type.toLowerCase().startsWith("image/") && !brokenKeys[itemKey];
              const isVideo = item.mime_type.toLowerCase().startsWith("video/");
              const isAudio = item.mime_type.toLowerCase().startsWith("audio/");
              const chatLabel = item.chat_custom_title ?? item.chat_title;
              const ext = fileExt(item.filename);

              return (
                <div key={itemKey} className="media-card">
                  <button
                    type="button"
                    className="media-thumb-btn"
                    onClick={() => setLightboxIndex(idx)}
                    title={t("mediaOpenTitle", { name: item.filename })}
                  >
                    {isImage ? (
                      <img
                        src={url}
                        alt={item.filename}
                        loading="lazy"
                        decoding="async"
                        className="media-thumb-img"
                        onError={() =>
                          setBrokenKeys((prev) =>
                            prev[itemKey] ? prev : { ...prev, [itemKey]: true },
                          )
                        }
                      />
                    ) : (
                      <div className="media-thumb-file">
                        {isVideo ? (
                          <Film size={28} />
                        ) : isAudio ? (
                          <FileAudio size={28} />
                        ) : (
                          <FileText size={28} />
                        )}
                        {ext && <span className="media-file-ext">{ext}</span>}
                      </div>
                    )}
                    <span className="media-provider-tag">
                      {item.provider}
                      {(() => {
                        const acc = resolveChatAccountLabel(
                          accounts,
                          item.provider,
                          item.account_id,
                          item.account_label,
                        );
                        return acc ? ` · ${acc}` : "";
                      })()}
                    </span>
                  </button>

                  <div className="media-card-body">
                    <div className="media-filename" title={item.filename}>
                      {item.filename}
                    </div>
                    <div className="media-meta-row">
                      <span>{formatDate(item.node_timestamp ?? item.chat_updated_at, intlLocale)}</span>
                      {item.size_bytes > 0 && <span>{formatBytes(item.size_bytes)}</span>}
                    </div>
                    <button
                      type="button"
                      className="media-chat-link"
                      onClick={() => openChatFromMedia(item.chat_id)}
                      title={t("mediaOpenChatTitle", {
                        title: chatLabel,
                      })}
                    >
                      <span className="media-chat-link-title">{chatLabel}</span>
                      <ArrowUpRight size={14} className="media-chat-link-icon" />
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
          {filtered.length > limit && (
            <button
              type="button"
              className="btn-secondary ct-list-more"
              onClick={() => setLimit((n) => n + pageSize)}
            >
              {t("mediaShowMore", {
                count: Math.min(pageSize, filtered.length - limit),
              })}
            </button>
          )}
          </>
        )}
      </div>

      {activeLightboxItem && lightboxIndex !== null && (
        <div
          className="modal-backdrop media-lightbox-backdrop"
          onClick={() => setLightboxIndex(null)}
        >
          <div className="media-lightbox" onClick={(e) => e.stopPropagation()}>
            <div className="media-lightbox-header">
              <div className="media-lightbox-title-group">
                <strong title={activeLightboxItem.filename}>
                  {activeLightboxItem.filename}
                </strong>
                <span className="media-lightbox-sub">
                  {activeLightboxItem.mime_type}
                  {activeLightboxItem.size_bytes > 0
                    ? ` · ${formatBytes(activeLightboxItem.size_bytes)}`
                    : ""}
                  {" · "}
                  {formatDate(
                    activeLightboxItem.node_timestamp ?? activeLightboxItem.chat_updated_at,
                    intlLocale,
                  )}
                </span>
              </div>
              <div className="media-lightbox-actions">
                <button
                  type="button"
                  className="media-open-chat-btn"
                  onClick={() => openChatFromMedia(activeLightboxItem.chat_id)}
                >
                  <span>{t("mediaLightboxOpenChat")}</span>
                  <ArrowUpRight size={15} />
                </button>
                <a
                  className="gem-icon-btn"
                  href={client.mediaUrl(activeLightboxItem.relative_path)}
                  download={activeLightboxItem.filename}
                  title={t("mediaLightboxDownload")}
                >
                  <Download size={16} />
                </a>
                <button
                  type="button"
                  className="gem-icon-btn"
                  onClick={() => setLightboxIndex(null)}
                  title={t("mediaLightboxClose")}
                >
                  <X size={18} />
                </button>
              </div>
            </div>

            <div className="media-lightbox-stage">
              {filtered.length > 1 && (
                <button
                  type="button"
                  className="media-lightbox-nav prev"
                  onClick={() =>
                    setLightboxIndex((lightboxIndex - 1 + filtered.length) % filtered.length)
                  }
                  title={t("mediaLightboxPrev")}
                >
                  <ChevronLeft size={22} />
                </button>
              )}

              {activeLightboxItem.mime_type.toLowerCase().startsWith("image/") ? (
                <img
                  src={client.mediaUrl(activeLightboxItem.relative_path)}
                  alt={activeLightboxItem.filename}
                  className="media-lightbox-img"
                />
              ) : activeLightboxItem.mime_type.toLowerCase().startsWith("video/") ? (
                <video
                  src={client.mediaUrl(activeLightboxItem.relative_path)}
                  controls
                  className="media-lightbox-video"
                />
              ) : activeLightboxItem.mime_type.toLowerCase().startsWith("audio/") ? (
                <div className="media-lightbox-file-preview">
                  <FileAudio size={48} />
                  <audio
                    src={client.mediaUrl(activeLightboxItem.relative_path)}
                    controls
                  />
                </div>
              ) : (
                <div className="media-lightbox-file-preview">
                  <FileText size={48} />
                  <span>{activeLightboxItem.filename}</span>
                </div>
              )}

              {filtered.length > 1 && (
                <button
                  type="button"
                  className="media-lightbox-nav next"
                  onClick={() => setLightboxIndex((lightboxIndex + 1) % filtered.length)}
                  title={t("mediaLightboxNext")}
                >
                  <ChevronRight size={22} />
                </button>
              )}
            </div>

            <div className="media-lightbox-footer">
              <span className="media-lightbox-chat-label">
                {t("mediaLightboxChatLabel")}{" "}
                <strong>
                  {activeLightboxItem.chat_custom_title ?? activeLightboxItem.chat_title}
                </strong>{" "}
                ({activeLightboxItem.provider})
              </span>
              <span className="media-lightbox-counter">
                {lightboxIndex + 1} / {filtered.length}
              </span>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
