import { useState } from "react";
import { Code2, DownloadCloud, Maximize2, Minimize2, RotateCw, X } from "lucide-react";
import type { ApiClient } from "../api/client";
import type { WidgetRef } from "../api/types";

const HEIGHT_PRESETS = [360, 540, 760];

export function WidgetFrame({
  widget,
  widgetUrl,
  client,
  compact = false,
  chatId,
  onReharvested,
}: {
  widget: WidgetRef;
  widgetUrl: string | undefined;
  client: ApiClient;
  compact?: boolean;
  chatId?: string;
  onReharvested?: () => void;
}) {
  const [heightIdx, setHeightIdx] = useState(0);
  const [reloadKey, setReloadKey] = useState(0);
  const [fullscreen, setFullscreen] = useState(false);
  const [sourceHtml, setSourceHtml] = useState<string | null>(null);
  const [sourceError, setSourceError] = useState<string | null>(null);
  const [caching, setCaching] = useState(false);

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
        <div className="widget-toolbar">
          <div className="widget-title">
            <span className="badge">{widget.kind.toUpperCase()}</span>
            {!compact && <span>{widget.title ?? widget.id}</span>}
          </div>
          <div className="widget-actions">
            {!fullscreen && !compact && (
              <button
                type="button"
                className="icon-btn-sm"
                onClick={() =>
                  setHeightIdx((prev) => (prev + 1) % HEIGHT_PRESETS.length)
                }
                title="Переключить высоту"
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
                title="Скачать и кешировать внешние скрипты/стили (Tailwind и др.) локально"
              >
                <DownloadCloud size={14} />
              </button>
            )}
            <button
              type="button"
              className="icon-btn-sm"
              onClick={() => setReloadKey((k) => k + 1)}
              title="Перезагрузить виджет"
            >
              <RotateCw size={14} />
            </button>
            <button
              type="button"
              className="icon-btn-sm"
              onClick={openSource}
              title="Исходный код HTML"
            >
              <Code2 size={14} />
            </button>
            <button
              type="button"
              className="icon-btn-sm"
              onClick={() => setFullscreen((f) => !f)}
              title={fullscreen ? "Свернуть" : "На весь экран"}
            >
              {fullscreen ? <Minimize2 size={14} /> : <Maximize2 size={14} />}
            </button>
          </div>
        </div>

        {widgetUrl ? (
          <iframe
            key={reloadKey}
            src={widgetUrl}
            sandbox="allow-scripts allow-same-origin"
            title={widget.title ?? widget.id}
            className="widget-iframe"
            style={fullscreen ? undefined : { height: `${height}px` }}
          />
        ) : (
          <div className="widget-unavailable">
            Виджет-сервер не запущен или URL виджета недоступен ({widget.relative_path}).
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
              <h3>Исходный код виджета: {widget.title ?? widget.id}</h3>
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
