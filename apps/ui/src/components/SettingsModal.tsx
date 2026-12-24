import { useEffect, useState } from "react";
import { FileUp, FolderOpen, RefreshCw, X } from "lucide-react";
import type { ApiClient } from "../api/client";
import type { AppConfig, ChatDocument } from "../api/types";
import { ServicesSyncWidget } from "./ServicesSyncWidget";
import { AiSettingsSection } from "./AiSettingsSection";
import { McpGatewaySection } from "./McpGatewaySection";

export function SettingsModal({
  config,
  client,
  canClose,
  onClose,
  onConfigUpdated,
  onFixtureImported,
}: {
  config: AppConfig | null;
  client: ApiClient;
  canClose: boolean;
  onClose: () => void;
  onConfigUpdated: (cfg: AppConfig) => void;
  onFixtureImported: (doc: ChatDocument) => void;
}) {
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!canClose) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [canClose, onClose]);

  const handlePickArchiveDir = async () => {
    setError(null);
    setStatus(null);
    const dir = await client.pickDirectory("Выберите папку архива (<ARCHIVE_DIR>)");
    if (!dir) return;
    setBusy(true);
    try {
      const updated = await client.setArchiveDir(dir);
      onConfigUpdated(updated);
      setStatus(`Папка архива подключена: ${updated.archive_dir}`);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleRebuildIndex = async () => {
    setError(null);
    setStatus(null);
    setBusy(true);
    try {
      const report = await client.rebuildIndex();
      const cfg = await client.getAppConfig();
      onConfigUpdated(cfg);
      setStatus(
        `Индекс пересобран: ${report.added_or_updated_chats.length} чатов проиндексировано.`,
      );
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleImportFixture = async () => {
    setError(null);
    setStatus(null);
    const filePath = await client.pickFile(
      "Выберите Gemini fixture (.fixture.json)",
      ["json"],
    );
    if (!filePath) return;
    setBusy(true);
    try {
      const doc = await client.importGeminiFixture(filePath);
      const cfg = await client.getAppConfig();
      onConfigUpdated(cfg);
      onFixtureImported(doc);
      setStatus(`Фикстура импортирована: ${doc.title} (${Object.keys(doc.nodes).length} узлов)`);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div
      className="modal-backdrop"
      onClick={(e) => {
        if (canClose && e.target === e.currentTarget) onClose();
      }}
    >
      <div className="modal-panel">
        <div className="modal-header">
          <h2>Настройки и архив</h2>
          {canClose && (
            <button type="button" className="icon-btn" onClick={onClose}>
              <X size={18} />
            </button>
          )}
        </div>

        <div className="settings-body">
          <div className="setting-row">
            <label>Папка архива (&lt;ARCHIVE_DIR&gt;)</label>
            <div className="path-box">
              <code>{config?.archive_dir ?? "Не выбрана"}</code>
              <button
                type="button"
                className="btn-secondary"
                onClick={handlePickArchiveDir}
                disabled={busy}
              >
                <FolderOpen size={15} />
                <span>Выбрать папку</span>
              </button>
            </div>
          </div>

          {config && (
            <div className="stats-grid">
              <div className="stat-card">
                <span className="stat-label">Чатов в индексе</span>
                <strong>{config.total_chats}</strong>
              </div>
              <div className="stat-card">
                <span className="stat-label">Сообщений</span>
                <strong>{config.total_messages}</strong>
              </div>
              <div className="stat-card">
                <span className="stat-label">Локальный кэш</span>
                <code className="small-code">{config.local_cache_dir}</code>
              </div>
              <div className="stat-card">
                <span className="stat-label">Widget Server</span>
                <code className="small-code">
                  {config.widget_server_base_url ?? "Не запущен"}
                </code>
              </div>
            </div>
          )}

          <ServicesSyncWidget
            client={client}
            archiveReady={Boolean(config?.archive_dir)}
            onSyncFinished={async () => {
              const cfg = await client.getAppConfig();
              onConfigUpdated(cfg);
            }}
          />

          <AiSettingsSection client={client} />

          <McpGatewaySection client={client} config={config} />

          <div className="settings-actions">
            <button
              type="button"
              className="btn-secondary"
              onClick={handleRebuildIndex}
              disabled={busy || !config?.archive_dir}
            >
              <RefreshCw size={15} />
              <span>Пересобрать индекс</span>
            </button>

            <button
              type="button"
              className="btn-secondary"
              onClick={handleImportFixture}
              disabled={busy || !config?.archive_dir}
            >
              <FileUp size={15} />
              <span>Импорт .fixture.json</span>
            </button>
          </div>

          {status && <div className="status-banner">{status}</div>}
          {error && <div className="error-banner">{error}</div>}
        </div>
      </div>
    </div>
  );
}
