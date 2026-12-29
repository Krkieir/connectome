import { useEffect, useState } from "react";
import { Code2, DownloadCloud, Maximize2, Minimize2, RotateCw, X } from "lucide-react";
import type { ApiClient } from "../api/client";
import type { WidgetRef } from "../api/types";
import { useTranslator } from "../i18n";
import { chatDict } from "../i18n/locales/chat";

const HEIGHT_PRESETS = [460, 760, 1020];

export function isCorruptedHtmlTitle(title: string | null | undefined): boolean {
  if (!title) return false;
  const t = title.trim();
  if (t.length > 180) return true;
  const lower = t.toLowerCase();
  return (
    lower.startsWith("<!doctype") ||
    lower.startsWith("<html") ||
    lower.includes("<head>") ||
    lower.includes("<style>") ||
    lower.includes("<script") ||
    /\r?\n/.test(t)
  );
}

export function extractHtmlTitleFromString(html: string): string | null {
  const m = /<title[^>]*>([\s\S]*?)<\/title>/i.exec(html);
  if (!m?.[1]) return null;
  const clean = m[1].replace(/<[^>]+>/g, "").replace(/\s+/g, " ").trim();
  return clean.length > 0 && clean.length <= 180 ? clean : null;
}

export function sanitizeWidgetTitle(
  rawTitle: string | null | undefined,
  fallback: string,
): string {
  if (!rawTitle || !rawTitle.trim()) return fallback;
  if (isCorruptedHtmlTitle(rawTitle)) {
    return extractHtmlTitleFromString(rawTitle) ?? fallback;
  }
  return rawTitle.trim();
}

export function WidgetFrame({
  widget,
  widgetUrl,
  client,
  compact = false,
  chatId,
  onReharvested,
  titleOverride,
  defaultHeightIdx = 0,
  hideToolbar = false,
}: {
  widget: WidgetRef;
  widgetUrl: string | undefined;
  client: ApiClient;
  compact?: boolean;
  chatId?: string;
  onReharvested?: () => void;
  titleOverride?: string;
  defaultHeightIdx?: number;
  hideToolbar?: boolean;
}) {
  const t = useTranslator(chatDict);
  const [heightIdx, setHeightIdx] = useState(defaultHeightIdx);
  const [reloadKey, setReloadKey] = useState(0);
  const [fullscreen, setFullscreen] = useState(false);
  const [sourceHtml, setSourceHtml] = useState<string | null>(null);
  const [sourceError, setSourceError] = useState<string | null>(null);
  const [caching, setCaching] = useState(false);
  const [fetchedTitle, setFetchedTitle] = useState<string | null>(null);

  const rawCorrupted = isCorruptedHtmlTitle(widget.title);
  useEffect(() => {
    if (!rawCorrupted || titleOverride) return;
    let cancelled = false;
    void client
      .getWidgetSource(widget.sha256)
      .then((html) => {
        if (cancelled) return;
        const t = extractHtmlTitleFromString(html);
        if (t) setFetchedTitle(t);
      })
      .catch(() => {
        // Keep clean fallback
      });
    return () => {
      cancelled = true;
    };
  }, [rawCorrupted, titleOverride, client, widget.sha256]);

  const displayTitle =
    titleOverride ??
    fetchedTitle ??
    sanitizeWidgetTitle(widget.title, widget.id.startsWith("visual_element_") ? t("widgetInteractiveDiagram") : widget.id);

  const handleCacheVendors = async () => {
    if (!chatId || caching) return;
    setCaching(true);
    try {
      const res = await client.reharvestChatWidgets(chatId);
      if (res.harvested > 0) {
        onReharvested?.();
        setReloadKey((k) => k + 1);
      }
    } catch {
      // Non-fatal: widget remains viewable offline
    } finally {
      setCaching(false);
    }
  };

  const height = HEIGHT_PRESETS[heightIdx] ?? 360;

  const openSource = async () => {
    try {
      setSourceError(null);
      const html = await client.getWidgetSource(widget.sha256);
      setSourceHtml(html);
    } catch (err) {
      setSourceError(err instanceof Error ? err.message : String(err));
      setSourceHtml("");
    }
  };

  return (
    <>
      <div className={`widget-card ${fullscreen ? "widget-fullscreen" : ""} ${compact ? "widget-compact" : ""}`}>
        {!hideToolbar && (
        <div className="widget-toolbar">
          <div className="widget-title">
            <span className="badge">{widget.kind.toUpperCase()}</span>
            {!compact && <span title={displayTitle}>{displayTitle}</span>}
          </div>
          <div className="widget-actions">
            {!fullscreen && !compact && (
              <button
                type="button"
                className="icon-btn-sm"
                onClick={() =>
                  setHeightIdx((prev) => (prev + 1) % HEIGHT_PRESETS.length)
                }
                title={t("widgetToggleHeight")}
              >
                {height}px
              </button>
            )}
            {chatId && widget.vendor_hashes.length === 0 && (
              <button
                type="button"
                className="icon-btn-sm"
                disabled={caching}
                onClick={() => void handleCacheVendors()}
                title={t("widgetCacheVendors")}
              >
                <DownloadCloud size={14} />
              </button>
            )}
            <button
              type="button"
              className="icon-btn-sm"
              onClick={() => setReloadKey((k) => k + 1)}
              title={t("widgetReload")}
            >
              <RotateCw size={14} />
            </button>
            <button
              type="button"
              className="icon-btn-sm"
              onClick={openSource}
              title={t("widgetHtmlSource")}
            >
              <Code2 size={14} />
            </button>
            <button
              type="button"
              className="icon-btn-sm"
              onClick={() => setFullscreen((f) => !f)}
              title={fullscreen ? t("widgetExitFullscreen") : t("widgetFullscreen")}
            >
              {fullscreen ? <Minimize2 size={14} /> : <Maximize2 size={14} />}
            </button>
          </div>
        </div>
        )}

        {widgetUrl ? (
          <iframe
            key={reloadKey}
            src={widgetUrl}
            sandbox="allow-scripts allow-same-origin"
            title={displayTitle}
            className="widget-iframe"
            style={fullscreen ? undefined : { height: `${height}px` }}
          />
        ) : (
          <div className="widget-unavailable">
            {t("widgetServerUnavailable", { path: widget.relative_path })}
          </div>
        )}
      </div>

      {sourceHtml !== null && (
        <div className="modal-backdrop" onClick={() => setSourceHtml(null)}>
          <div
            className="modal-panel modal-wide"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="modal-header">
              <h3>{t("widgetSourceTitle", { title: displayTitle })}</h3>
              <button
                type="button"
                className="icon-btn"
                onClick={() => setSourceHtml(null)}
              >
                <X size={18} />
              </button>
            </div>
            {sourceError ? (
              <div className="error-banner">{sourceError}</div>
            ) : (
              <pre className="source-viewer">
                <code>{sourceHtml}</code>
              </pre>
            )}
          </div>
        </div>
      )}
    </>
  );
}
