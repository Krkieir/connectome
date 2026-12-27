import { useEffect, useState } from "react";
import {
  Cloud,
  FileUp,
  FolderOpen,
  Moon,
  Plug,
  RefreshCw,
  SlidersHorizontal,
  Sparkles,
  Sun,
  Wrench,
  X,
} from "lucide-react";
import type { ApiClient } from "../api/client";
import type { AiConfig, AppConfig, ChatDocument, CliAgentsView } from "../api/types";
import type { ThemeMode } from "../utils/palette";
import { AiSettingsSection } from "./AiSettingsSection";
import { AppUpdateSection } from "./AppUpdate";
import { CloudSyncSection } from "./CloudSyncSection";
import { McpGatewaySection } from "./McpGatewaySection";

export type SettingsTab = "general" | "cloud" | "ai" | "mcp" | "service";

const TABS: { id: SettingsTab; label: string; icon: typeof Plug }[] = [
  { id: "general", label: "Общие", icon: SlidersHorizontal },
  { id: "cloud", label: "Облако", icon: Cloud },
  { id: "ai", label: "Модели AI", icon: Sparkles },
  { id: "mcp", label: "MCP-серверы", icon: Plug },
  { id: "service", label: "Обслуживание", icon: Wrench },
];

export function SettingsModal({
  config,
  client,
  cliView,
  theme,
  canClose,
  initialTab,
  onThemeChange,
  onClose,
  onConfigUpdated,
  onFixtureImported,
  onAiConfigSaved,
  onRefreshCli,
}: {
  config: AppConfig | null;
  client: ApiClient;
  cliView: CliAgentsView | null;
  theme: ThemeMode;
  canClose: boolean;
  initialTab: SettingsTab;
  onThemeChange: (theme: ThemeMode, origin: HTMLElement) => void;
  onClose: () => void;
  onConfigUpdated: (cfg: AppConfig) => void;
  onFixtureImported: (doc: ChatDocument) => void;
  onAiConfigSaved: (config: AiConfig) => void;
  onRefreshCli: () => Promise<void>;
}) {
  const [tab, setTab] = useState<SettingsTab>(initialTab);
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

  /** Runs an action and shows the message it returns; `null` means the user cancelled. */
  const run = async (action: () => Promise<string | null>) => {
    setError(null);
    setStatus(null);
    setBusy(true);
    try {
      setStatus(await action());
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const pickArchiveDir = () =>
    run(async () => {
      const dir = await client.pickDirectory("Выберите папку архива");
      if (!dir) return null;
      const updated = await client.setArchiveDir(dir);
      onConfigUpdated(updated);
      return "Папка архива подключена.";
    });

  const rebuildIndex = () =>
    run(async () => {
      const report = await client.rebuildIndex();
      onConfigUpdated(await client.getAppConfig());
      return `Индекс пересобран, чатов: ${report.added_or_updated_chats.length}.`;
    });

  const importFixture = () =>
    run(async () => {
      const path = await client.pickFile("Выберите Gemini fixture (.fixture.json)", ["json"]);
      if (!path) return null;
      const doc = await client.importGeminiFixture(path);
      onConfigUpdated(await client.getAppConfig());
      onFixtureImported(doc);
      return `Импортирован чат «${doc.title}».`;
    });

  return (
    <div
      className="modal-backdrop"
      onClick={(e) => {
        if (canClose && e.target === e.currentTarget) onClose();
      }}
    >
      <div
        className={`modal-panel ct-settings ${canClose ? "" : "first-run"}`}
        role="dialog"
        aria-modal="true"
        aria-label="Настройки"
      >
        <div className="modal-header">
          <h2>
            {canClose ? TABS.find((t) => t.id === tab)?.label : "Где хранить архив?"}
          </h2>
          {canClose && (
            <button type="button" className="gem-icon-btn" onClick={onClose} title="Закрыть">
              <X size={18} />
            </button>
          )}
        </div>

        <div className="ct-settings-grid">
          {canClose && (
            <nav className="ct-settings-nav" aria-label="Разделы настроек">
              {TABS.map((t) => (
                <button
                  key={t.id}
                  type="button"
                  className={tab === t.id ? "active" : ""}
                  aria-current={tab === t.id ? "page" : undefined}
                  onClick={() => {
                    setTab(t.id);
                    setStatus(null);
                    setError(null);
                  }}
                >
                  <t.icon size={16} aria-hidden="true" />
                  {t.label}
                </button>
              ))}
            </nav>
          )}

          <div className="settings-body" key={tab}>
            {tab === "general" && (
              <>
                <div className="ct-setting">
                  <h3>Папка архива</h3>
                  <p>
                    Здесь лежат ваши чаты, заметки и проекты. Папку можно синхронизировать между
                    компьютерами.
                  </p>
                  <div className="path-box">
                    <code>{config?.archive_dir ?? "Не выбрана"}</code>
                    <button
                      type="button"
                      className={canClose ? "btn-secondary" : "btn-primary"}
                      onClick={() => void pickArchiveDir()}
                      disabled={busy}
                    >
                      <FolderOpen size={15} />
                      <span>{config?.archive_dir ? "Сменить" : "Выбрать папку"}</span>
                    </button>
                  </div>
                </div>
                {canClose && (
                  <>
                    <div className="ct-setting ct-setting-row">
                      <h3>Тема</h3>
                      <div className="ct-segmented" role="group" aria-label="Тема">
                        <button
                          type="button"
                          className={theme === "dark" ? "active" : ""}
                          aria-pressed={theme === "dark"}
                          onClick={(e) => onThemeChange("dark", e.currentTarget)}
                        >
                          <Moon size={15} />
                          <span>Тёмная</span>
                        </button>
                        <button
                          type="button"
                          className={theme === "light" ? "active" : ""}
                          aria-pressed={theme === "light"}
                          onClick={(e) => onThemeChange("light", e.currentTarget)}
                        >
                          <Sun size={15} />
                          <span>Светлая</span>
                        </button>
                      </div>
                    </div>
                    <AppUpdateSection client={client} />
                  </>
                )}
              </>
            )}

            {tab === "cloud" && (
              <CloudSyncSection
                client={client}
                archiveReady={Boolean(config?.archive_dir)}
              />
            )}

            {tab === "ai" && (
              <AiSettingsSection
                client={client}
                cliView={cliView}
                onRefreshCli={onRefreshCli}
                onSaved={onAiConfigSaved}
              />
            )}
            {tab === "mcp" && <McpGatewaySection client={client} config={config} />}

            {tab === "service" && (
              <>
                <div className="ct-setting">
                  <h3>Поисковый индекс</h3>
                  <p>Пересоберите его, если поиск не находит чаты, которые есть в архиве.</p>
                  <button
                    type="button"
                    className="btn-secondary"
                    onClick={() => void rebuildIndex()}
                    disabled={busy}
                  >
                    <RefreshCw size={15} className={busy ? "spin" : ""} />
                    <span>Пересобрать индекс</span>
                  </button>
                </div>
                <div className="ct-setting">
                  <h3>Для разработчика</h3>
                  <button
                    type="button"
                    className="btn-secondary"
                    onClick={() => void importFixture()}
                    disabled={busy}
                  >
                    <FileUp size={15} />
                    <span>Импортировать фикстуру Gemini</span>
                  </button>
                  {config && (
                    <dl className="ct-facts">
                      <div>
                        <dt>Локальный кэш</dt>
                        <dd>{config.local_cache_dir}</dd>
                      </div>
                      <div>
                        <dt>Сервер виджетов</dt>
                        <dd>{config.widget_server_base_url ?? "Не запущен"}</dd>
                      </div>
                    </dl>
                  )}
                </div>
              </>
            )}

            {status && <div className="status-banner">{status}</div>}
            {error && <div className="error-banner">{error}</div>}
          </div>
        </div>
      </div>
    </div>
  );
}
