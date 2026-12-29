import { useEffect, useState } from "react";
import {
  Cloud,
  FileUp,
  FolderOpen,
  Moon,
  Plug,
  RefreshCw,
  ShieldCheck,
  SlidersHorizontal,
  Sparkles,
  Sun,
  Wrench,
  X,
} from "lucide-react";
import type { ApiClient } from "../api/client";
import type {
  AiConfig,
  AppConfig,
  ArchiveDoctorReport,
  ChatDocument,
  CliAgentsView,
} from "../api/types";
import type { ThemeMode } from "../utils/palette";
import {
  SUPPORTED_LOCALES,
  useI18n,
  useTranslator,
  type LocaleSetting,
} from "../i18n";
import { settingsDict } from "../i18n/locales/settings";
import { AiSettingsSection } from "./AiSettingsSection";
import { AppUpdateSection } from "./AppUpdate";
import { CloudSyncSection } from "./CloudSyncSection";
import { McpGatewaySection } from "./McpGatewaySection";
import { Select } from "./Select";

export type SettingsTab = "general" | "cloud" | "ai" | "mcp" | "service";

function getTabs(t: ReturnType<typeof useTranslator<typeof settingsDict.ru>>): {
  id: SettingsTab;
  label: string;
  icon: typeof Plug;
}[] {
  return [
    { id: "general", label: t("tabGeneral"), icon: SlidersHorizontal },
    { id: "cloud", label: t("tabCloud"), icon: Cloud },
    { id: "ai", label: t("tabAi"), icon: Sparkles },
    { id: "mcp", label: t("tabMcp"), icon: Plug },
    { id: "service", label: t("tabService"), icon: Wrench },
  ];
}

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
  const { setting, setLocaleSetting } = useI18n();
  const t = useTranslator(settingsDict);
  const tabs = getTabs(t);
  const [tab, setTab] = useState<SettingsTab>(initialTab);
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [doctorReport, setDoctorReport] = useState<ArchiveDoctorReport | null>(null);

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
      const dir = await client.pickDirectory(t("pickArchiveDirPrompt"));
      if (!dir) return null;
      const updated = await client.setArchiveDir(dir);
      onConfigUpdated(updated);
      return t("archiveDirConnected");
    });

  const rebuildIndex = () =>
    run(async () => {
      const report = await client.rebuildIndex();
      onConfigUpdated(await client.getAppConfig());
      return t("indexRebuilt", { count: report.added_or_updated_chats.length });
    });

  const runDoctor = () =>
    run(async () => {
      const report = await client.runArchiveDoctor();
      setDoctorReport(report);
      const c = report.counts;
      if (report.ok) {
        return t("archiveDoctorOk", {
          chats: c.chats,
          media: c.media_files,
          unknown: c.unknown_blocks_total,
        });
      }
      return t("archiveDoctorIssues", {
        invalid: c.invalid_json + c.invalid_paths,
        missing: c.missing_media + c.missing_widgets + c.missing_vendor,
        hash: c.hash_mismatches,
        orphans: c.orphaned_annotations,
      });
    });

  const importFixture = () =>
    run(async () => {
      const path = await client.pickFile(t("pickFixturePrompt"), ["json"]);
      if (!path) return null;
      const doc = await client.importGeminiFixture(path);
      onConfigUpdated(await client.getAppConfig());
      onFixtureImported(doc);
      return t("fixtureImported", { title: doc.title });
    });

  const languageRow = (
    <div className="ct-setting ct-setting-row">
      <h3>{t("language")}</h3>
      <Select
        className="gem-input"
        aria-label={t("language")}
        value={setting}
        onChange={(value) => setLocaleSetting(value as LocaleSetting)}
      >
        <option value="auto">{t("languageAuto")}</option>
        {SUPPORTED_LOCALES.map((loc) => (
          <option key={loc.id} value={loc.id}>
            {loc.label}
          </option>
        ))}
      </Select>
    </div>
  );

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
        aria-label={t("settingsTitle")}
      >
        <div className="modal-header">
          <h2>
            {canClose ? tabs.find((item) => item.id === tab)?.label : t("firstRunTitle")}
          </h2>
          {canClose && (
            <button type="button" className="gem-icon-btn" onClick={onClose} title={t("close")}>
              <X size={18} />
            </button>
          )}
        </div>

        <div className="ct-settings-grid">
          {canClose && (
            <nav className="ct-settings-nav" aria-label={t("settingsSectionsAria")}>
              {tabs.map((item) => (
                <button
                  key={item.id}
                  type="button"
                  className={tab === item.id ? "active" : ""}
                  aria-current={tab === item.id ? "page" : undefined}
                  onClick={() => {
                    setTab(item.id);
                    setStatus(null);
                    setError(null);
                  }}
                >
                  <item.icon size={16} aria-hidden="true" />
                  {item.label}
                </button>
              ))}
            </nav>
          )}

          <div className="settings-body" key={tab}>
            {tab === "general" && (
              <>
                <div className="ct-setting">
                  <h3>{t("archiveFolder")}</h3>
                  <p>{t("archiveFolderDesc")}</p>
                  <div className="path-box">
                    <code>{config?.archive_dir ?? t("archiveNotSelected")}</code>
                    <button
                      type="button"
                      className={canClose ? "btn-secondary" : "btn-primary"}
                      onClick={() => void pickArchiveDir()}
                      disabled={busy}
                    >
                      <FolderOpen size={15} />
                      <span>{config?.archive_dir ? t("change") : t("chooseFolder")}</span>
                    </button>
                  </div>
                </div>
                {!canClose && languageRow}
                {canClose && (
                  <>
                    <div className="ct-setting ct-setting-row">
                      <h3>{t("theme")}</h3>
                      <div className="ct-segmented" role="group" aria-label={t("theme")}>
                        <button
                          type="button"
                          className={theme === "dark" ? "active" : ""}
                          aria-pressed={theme === "dark"}
                          onClick={(e) => onThemeChange("dark", e.currentTarget)}
                        >
                          <Moon size={15} />
                          <span>{t("themeDark")}</span>
                        </button>
                        <button
                          type="button"
                          className={theme === "light" ? "active" : ""}
                          aria-pressed={theme === "light"}
                          onClick={(e) => onThemeChange("light", e.currentTarget)}
                        >
                          <Sun size={15} />
                          <span>{t("themeLight")}</span>
                        </button>
                      </div>
                    </div>
                    {languageRow}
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
                  <h3>{t("searchIndex")}</h3>
                  <p>{t("searchIndexDesc")}</p>
                  <button
                    type="button"
                    className="btn-secondary"
                    onClick={() => void rebuildIndex()}
                    disabled={busy}
                  >
                    <RefreshCw size={15} className={busy ? "spin" : ""} />
                    <span>{t("rebuildIndex")}</span>
                  </button>
                </div>
                <div className="ct-setting">
                  <h3>{t("archiveDoctor")}</h3>
                  <p>{t("archiveDoctorDesc")}</p>
                  <button
                    type="button"
                    className="btn-secondary"
                    onClick={() => void runDoctor()}
                    disabled={busy}
                  >
                    <ShieldCheck size={15} />
                    <span>{t("archiveDoctorRun")}</span>
                  </button>
                  {doctorReport && doctorReport.unknown_blocks.length > 0 && (
                    <dl className="ct-facts" style={{ marginTop: 10 }}>
                      <div>
                        <dt>
                          {t("archiveDoctorUnknownTitle", {
                            count: doctorReport.counts.unknown_blocks_total,
                          })}
                        </dt>
                        <dd>
                          {doctorReport.unknown_blocks
                            .slice(0, 8)
                            .map((ub) => `${ub.provider}/${ub.context}: ${ub.count}`)
                            .join(" · ")}
                        </dd>
                      </div>
                    </dl>
                  )}
                </div>
                <div className="ct-setting">
                  <h3>{t("developer")}</h3>
                  <button
                    type="button"
                    className="btn-secondary"
                    onClick={() => void importFixture()}
                    disabled={busy}
                  >
                    <FileUp size={15} />
                    <span>{t("importGeminiFixture")}</span>
                  </button>
                  {config && (
                    <dl className="ct-facts">
                      <div>
                        <dt>{t("localCache")}</dt>
                        <dd>{config.local_cache_dir}</dd>
                      </div>
                      <div>
                        <dt>{t("widgetServer")}</dt>
                        <dd>{config.widget_server_base_url ?? t("widgetServerStopped")}</dd>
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
