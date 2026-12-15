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
  Images,
  RefreshCw,
  Search,
  X,
} from "lucide-react";
import type { ApiClient } from "../api/client";
import type { GoogleAccountSummary, MediaItem } from "../api/types";
import { AccountSelect } from "./AccountSelect";
import {
  accountsForProviderFilter,
  buildAccountCatalog,
  matchesAccountFilter,
  providerDisplayName,
  resolveChatAccountLabel,
} from "../utils/accounts";

type MediaFilter = "all" | "images" | "video" | "files";

interface MediaViewProps {
  client: ApiClient;
  refreshSignal?: number;
  accounts?: GoogleAccountSummary[];
  onSelectChat: (chatId: string) => void;
}

function formatBytes(bytes: number): string {
  if (!bytes || bytes <= 0) return "";
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function formatDate(iso: string | null | undefined): string {
  if (!iso) return "";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso.slice(0, 10);
  return d.toLocaleDateString("ru-RU", {
    day: "2-digit",
    month: "short",
    year: "numeric",
  });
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
  onSelectChat,
}: MediaViewProps) {
  const [items, setItems] = useState<MediaItem[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<MediaFilter>("all");
  const [providerFilter, setProviderFilter] = useState<string>("all");
  const [accountFilter, setAccountFilter] = useState<string>("");
  const [brokenKeys, setBrokenKeys] = useState<Record<string, boolean>>({});
  const [lightboxIndex, setLightboxIndex] = useState<number | null>(null);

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

  const providers = useMemo(() => {
    const set = new Set<string>();
    for (const item of items) {
      if (item.provider) set.add(item.provider);
    }
    return Array.from(set).sort();
  }, [items]);

  const accountCatalog = useMemo(
    () => buildAccountCatalog(accounts, items),
    [accounts, items],
  );

  const accountGroups = useMemo(
    () => accountsForProviderFilter(accountCatalog, providerFilter),
    [accountCatalog, providerFilter],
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
      if (providerFilter !== "all" && item.provider !== providerFilter) {
        return false;
      }
      if (
        accountFilter &&
        !matchesAccountFilter(accountFilter, item.account_id, item.account_label)
      ) {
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
  }, [items, filter, providerFilter, accountFilter, query, accounts]);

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
          <div className="media-title-wrap">
            <Images size={18} />
            <h2>Медиа</h2>
            <span className="media-count-badge">
              {filtered.length === items.length
                ? items.length
                : `${filtered.length} / ${items.length}`}
            </span>
          </div>

          <div className="media-filter-pills" role="tablist" aria-label="Фильтр медиа">
            <button
              type="button"
              className={`media-pill ${filter === "all" ? "active" : ""}`}
              onClick={() => setFilter("all")}
            >
              Все ({counts.all})
            </button>
            <button
              type="button"
              className={`media-pill ${filter === "images" ? "active" : ""}`}
              onClick={() => setFilter("images")}
            >
              Изображения ({counts.images})
            </button>
            {counts.video > 0 && (
              <button
                type="button"
                className={`media-pill ${filter === "video" ? "active" : ""}`}
                onClick={() => setFilter("video")}
              >
                Видео ({counts.video})
              </button>
            )}
            <button
              type="button"
              className={`media-pill ${filter === "files" ? "active" : ""}`}
              onClick={() => setFilter("files")}
            >
              Файлы ({counts.files})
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
              placeholder="Поиск по файлу или чату..."
              aria-label="Поиск по медиа и чатам"
            />
            {query && (
              <button
                type="button"
                className="media-search-clear"
                onClick={() => setQuery("")}
                title="Очистить"
              >
                <X size={14} />
              </button>
            )}
          </div>

          {(providers.length > 1 ||
            accountGroups.connected.length + accountGroups.historical.length > 0) && (
            <select
              className="media-provider-select"
              value={providerFilter}
              onChange={(e) => {
                setProviderFilter(e.target.value);
                setAccountFilter("");
              }}
              aria-label="Фильтр по провайдеру"
            >
              <option value="all">Все провайдеры</option>
              {providers.map((p) => (
                <option key={p} value={p}>
                  {providerDisplayName(p)}
                </option>
              ))}
            </select>
          )}

          <AccountSelect
            className="media-provider-select"
            value={accountFilter}
            onChange={(val) => {
              setAccountFilter(val);
              if (
                val &&
                providerFilter === "all" &&
                accountGroups.targetProvider
              ) {
                setProviderFilter(accountGroups.targetProvider);
              }
            }}
            targetProvider={accountGroups.targetProvider}
            connected={accountGroups.connected}
            historical={accountGroups.historical}
          />

          <button
            type="button"
            className="gem-icon-btn"
            onClick={() => void loadMedia()}
            title="Обновить медиа"
            disabled={loading}
          >
            <RefreshCw size={16} className={loading ? "spin" : ""} />
          </button>
        </div>
      </div>

      <div className="media-content">
        {loading && items.length === 0 ? (
          <div className="media-empty-state">Загрузка медиа...</div>
        ) : error ? (
          <div className="media-empty-state media-error">
            <p>Не удалось загрузить медиа: {error}</p>
            <button
              type="button"
              className="gem-suggestion-chip"
              onClick={() => void loadMedia()}
            >
              Повторить
            </button>
          </div>
        ) : filtered.length === 0 ? (
          <div className="media-empty-state">
            <ImageIcon size={36} strokeWidth={1.5} />
            <p>
              {items.length === 0
                ? "В локальном архиве пока нет сохранённых медиафайлов"
                : "Ничего не найдено по текущему фильтру"}
            </p>
          </div>
        ) : (
          <div className="media-grid">
            {filtered.map((item, idx) => {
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
                    title={`Открыть ${item.filename}`}
                  >
                    {isImage ? (
                      <img
                        src={url}
                        alt={item.filename}
                        loading="lazy"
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
                      <span>{formatDate(item.node_timestamp ?? item.chat_updated_at)}</span>
                      {item.size_bytes > 0 && <span>{formatBytes(item.size_bytes)}</span>}
                    </div>
                    <button
                      type="button"
                      className="media-chat-link"
                      onClick={() => openChatFromMedia(item.chat_id)}
                      title={`Перейти в чат: ${chatLabel}`}
                    >
                      <span className="media-chat-link-title">{chatLabel}</span>
                      <ArrowUpRight size={14} className="media-chat-link-icon" />
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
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
                  )}
                </span>
              </div>
              <div className="media-lightbox-actions">
                <button
                  type="button"
                  className="media-open-chat-btn"
                  onClick={() => openChatFromMedia(activeLightboxItem.chat_id)}
                >
                  <span>Открыть чат</span>
                  <ArrowUpRight size={15} />
                </button>
                <a
                  className="gem-icon-btn"
                  href={client.mediaUrl(activeLightboxItem.relative_path)}
                  download={activeLightboxItem.filename}
                  title="Скачать файл"
                >
                  <Download size={16} />
                </a>
                <button
                  type="button"
                  className="gem-icon-btn"
                  onClick={() => setLightboxIndex(null)}
                  title="Закрыть (Esc)"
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
                  title="Предыдущий (←)"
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
                  title="Следующий (→)"
                >
                  <ChevronRight size={22} />
                </button>
              )}
            </div>

            <div className="media-lightbox-footer">
              <span className="media-lightbox-chat-label">
                Чат:{" "}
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
