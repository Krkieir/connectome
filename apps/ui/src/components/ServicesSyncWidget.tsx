import { useEffect, useState } from "react";
import { AlertTriangle, CheckCircle2, Clock, Globe, Layers, Play, RefreshCw } from "lucide-react";
import { ChatGptSyncWidget } from "./ChatGptSyncWidget";
import { GeminiSyncWidget } from "./GeminiSyncWidget";
import type { ApiClient } from "../api/client";
import type { AutoSyncConfig, AutoSyncStatus, ProvidersSnapshot } from "../api/types";
import { DEFAULT_PROVIDER_DESCRIPTORS, getProviderColor } from "../utils/providers";

export function ServicesSyncWidget({
  client,
  archiveReady,
  onSyncFinished,
}: {
  client: ApiClient;
  archiveReady: boolean;
  onSyncFinished?: () => void;
}) {
  const [snapshot, setSnapshot] = useState<ProvidersSnapshot>({
    providers: DEFAULT_PROVIDER_DESCRIPTORS,
    accounts: [],
  });
  const [activeTab, setActiveTab] = useState<string>("gemini");
  const [autoSync, setAutoSync] = useState<AutoSyncStatus | null>(null);
  const [autoBusy, setAutoBusy] = useState(false);

  const refreshSummary = async () => {
    try {
      const snap = await client.listProviders();
      setSnapshot(snap);
    } catch {
      // Keep default descriptors if providers endpoint is unavailable
    }
    try {
      const status = await client.getAutoSyncStatus();
      setAutoSync(status);
    } catch {
      // Optional endpoint during transitions
    }
  };

  useEffect(() => {
    void refreshSummary();
  }, [client]);

  const updateAutoSync = async (patch: Partial<AutoSyncConfig>) => {
    if (!autoSync) return;
    setAutoBusy(true);
    try {
      const next: AutoSyncConfig = {
        enabled: patch.enabled ?? autoSync.enabled,
        interval_minutes: patch.interval_minutes ?? autoSync.interval_minutes,
        sync_gemini: patch.sync_gemini ?? autoSync.sync_gemini,
        sync_chatgpt: patch.sync_chatgpt ?? autoSync.sync_chatgpt,
        sync_antigravity: patch.sync_antigravity ?? autoSync.sync_antigravity,
      };
      const updated = await client.saveAutoSyncConfig(next);
      setAutoSync(updated);
    } catch {
      // Keep previous state
    } finally {
      setAutoBusy(false);
    }
  };

  const handleRunAutoNow = async () => {
    setAutoBusy(true);
    try {
      const updated = await client.triggerAutoSyncNow();
      setAutoSync(updated);
      onSyncFinished?.();
    } catch {
      // Ignore error
    } finally {
      setAutoBusy(false);
    }
  };

  const handleFinished = () => {
    void refreshSummary();
    onSyncFinished?.();
  };

  const serviceProviders = snapshot.providers.filter(
    (p) => p.id !== "connectome" && p.id !== "other",
  );
  const activeDesc =
    serviceProviders.find((p) => p.id === activeTab) ?? serviceProviders[0];
  const totalConnected = snapshot.accounts.length;

  return (
    <div className="gemini-sync-card services-unified-card">
      <div className="gemini-sync-header">
        <div className="gemini-sync-title">
          <Layers size={16} />
          <strong>Подключённые сервисы и аккаунты</strong>
        </div>
        <span className={`status-pill ${totalConnected > 0 ? "ok" : ""}`}>
          {totalConnected > 0 && <CheckCircle2 size={13} />}
          <span>
            {totalConnected > 0
              ? `Аккаунтов: ${totalConnected}`
              : "Нет подключённых аккаунтов"}
          </span>
        </span>
      </div>

      {totalConnected > 0 && (
        <div className="services-connected-strip">
          {snapshot.accounts.map((acc) => {
            const desc = serviceProviders.find((p) => p.id === acc.provider);
            return (
              <button
                key={`${acc.provider}:${acc.id}`}
                type="button"
                className={`service-account-chip ${activeTab === acc.provider ? "active" : ""}`}
                onClick={() => setActiveTab(acc.provider)}
              >
                <span
                  className="service-chip-badge"
                  style={{ color: getProviderColor(acc.provider) }}
                >
                  {desc?.label ?? acc.provider}
                </span>
                <span>
                  {acc.label === desc?.label
                    ? acc.source
                    : desc && acc.label.startsWith(`${desc.label} (`) && acc.label.endsWith(")")
                      ? acc.label.slice(desc.label.length + 2, -1)
                      : acc.label}
                </span>
              </button>
            );
          })}
        </div>
      )}

      <div className="services-tab-bar" role="tablist">
        {serviceProviders.map((prov) => {
          const count = snapshot.accounts.filter(
            (a) => a.provider === prov.id,
          ).length;
          return (
            <button
              key={prov.id}
              type="button"
              role="tab"
              aria-selected={activeTab === prov.id}
              className={`services-tab-btn ${activeTab === prov.id ? "active" : ""}`}
              onClick={() => setActiveTab(prov.id)}
            >
              <span>{prov.label}</span>
              {count > 0 && <span className="services-tab-count">{count}</span>}
            </button>
          );
        })}
      </div>

      <div className="services-tab-panel">
        {activeTab === "gemini" && (
          <GeminiSyncWidget
            client={client}
            archiveReady={archiveReady}
            compact
            onSyncFinished={handleFinished}
          />
        )}

        {activeTab === "chatgpt" && (
          <ChatGptSyncWidget
            client={client}
            archiveReady={archiveReady}
            onSyncFinished={handleFinished}
          />
        )}

        {activeTab === "antigravity" && (
          <div className="services-coming-soon" style={{ flexDirection: "column", alignItems: "flex-start", gap: 10 }}>
            <div>
              <strong>Antigravity (локальный импорт, read-only)</strong>
              <p style={{ marginTop: 4 }}>
                Читает <code>~/.gemini/antigravity/</code> (<code>transcript_full.jsonl</code>,{" "}
                артефакты из <code>brain/</code> и метаданные старых <code>.pb</code> из{" "}
                <code>conversation_summaries.db</code>) строго в режиме только чтения.
              </p>
            </div>
            <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
              <button
                type="button"
                className="btn-primary"
                disabled={!archiveReady || autoBusy}
                onClick={() => {
                  setAutoBusy(true);
                  void client
                    .startProviderSync("antigravity", false)
                    .finally(() => {
                      setAutoBusy(false);
                      handleFinished();
                    });
                }}
              >
                <RefreshCw size={14} />
                <span>Импорт изменений</span>
              </button>
              <button
                type="button"
                className="btn-secondary"
                disabled={!archiveReady || autoBusy}
                onClick={() => {
                  setAutoBusy(true);
                  void client
                    .startProviderSync("antigravity", true)
                    .finally(() => {
                      setAutoBusy(false);
                      handleFinished();
                    });
                }}
              >
                <span>Полный переимпорт</span>
              </button>
            </div>
          </div>
        )}

        {(activeTab === "deepseek" || activeTab === "perplexity") && (
          <div className="services-coming-soon" style={{ flexDirection: "column", alignItems: "flex-start", gap: 10 }}>
            <div>
              <strong>{activeDesc?.label ?? activeTab} — импорт JSON</strong>
              <p style={{ marginTop: 4 }}>
                {activeTab === "deepseek"
                  ? "Поддерживает официальный экспорт DeepSeek (mapping-дерево с THINK/RESPONSE) и JSON history_messages из живой сессии Chrome."
                  : "Поддерживает JSON-экспорт тредов Perplexity и ответы /rest/thread/<slug> с сохранением источников/citations."}
              </p>
            </div>
            <label className="btn-primary" style={{ cursor: archiveReady ? "pointer" : "not-allowed", opacity: archiveReady ? 1 : 0.6 }}>
              <span>Выбрать JSON файл</span>
              <input
                type="file"
                accept=".json,application/json"
                disabled={!archiveReady || autoBusy}
                style={{ display: "none" }}
                onChange={(e) => {
                  const file = e.target.files?.[0];
                  e.target.value = "";
                  if (!file) return;
                  setAutoBusy(true);
                  void file
                    .text()
                    .then((text) =>
                      activeTab === "deepseek"
                        ? client.importDeepSeekJson(text)
                        : client.importPerplexityJson(text),
                    )
                    .finally(() => {
                      setAutoBusy(false);
                      handleFinished();
                    });
                }}
              />
            </label>
          </div>
        )}

        {activeTab !== "gemini" &&
          activeTab !== "chatgpt" &&
          activeTab !== "antigravity" &&
          activeTab !== "deepseek" &&
          activeTab !== "perplexity" && (
          <div className="services-coming-soon">
            <Globe size={18} />
            <div>
              <strong>{activeDesc?.label ?? activeTab}</strong>
              <p>
                Подключение аккаунта и синхронизация этого сервиса запланированы
                в следующем обновлении.
              </p>
            </div>
          </div>
        )}
      </div>

      {autoSync && (
        <div
          className="auto-sync-bar"
          style={{
            marginTop: 12,
            padding: "10px 12px",
            borderRadius: 10,
            border: "1px solid var(--border, rgba(255,255,255,0.1))",
            background: "var(--surface-elevated, rgba(255,255,255,0.03))",
            display: "flex",
            flexDirection: "column",
            gap: 8,
            fontSize: 12,
          }}
        >
          <div style={{ display: "flex", alignItems: "center", gap: 10, flexWrap: "wrap" }}>
            <label style={{ display: "inline-flex", alignItems: "center", gap: 6, cursor: "pointer", fontWeight: 600 }}>
              <input
                type="checkbox"
                checked={autoSync.enabled}
                disabled={autoBusy || !archiveReady}
                onChange={(e) => void updateAutoSync({ enabled: e.target.checked })}
              />
              <Clock size={13} />
              <span>Авто-синхронизация (дельта)</span>
            </label>

            <select
              value={autoSync.interval_minutes}
              disabled={autoBusy}
              aria-label="Интервал авто-синхронизации"
              onChange={(e) =>
                void updateAutoSync({ interval_minutes: Number(e.target.value) })
              }
              style={{ fontSize: 12, padding: "4px 28px 4px 10px", borderRadius: 6 }}
            >
              <option value={5}>Каждые 5 мин</option>
              <option value={15}>Каждые 15 мин</option>
              <option value={30}>Каждые 30 мин</option>
              <option value={60}>Каждый час</option>
              <option value={180}>Каждые 3 часа</option>
            </select>

            <button
              type="button"
              className="btn-secondary"
              disabled={autoBusy || !archiveReady || autoSync.running}
              onClick={() => void handleRunAutoNow()}
              style={{ marginLeft: "auto", padding: "3px 8px", fontSize: 11, display: "inline-flex", alignItems: "center", gap: 4 }}
            >
              {autoSync.running ? <RefreshCw size={11} className="spin" /> : <Play size={11} />}
              <span>{autoSync.running ? "Идёт..." : "Проверить сейчас"}</span>
            </button>
          </div>

          {autoSync.paused_reason && (
            <div style={{ display: "flex", alignItems: "center", gap: 6, color: "#f59e0b" }}>
              <AlertTriangle size={13} />
              <span>Авто-пауза: {autoSync.paused_reason}</span>
            </div>
          )}

          {(autoSync.last_result || autoSync.next_run_at) && (
            <div style={{ display: "flex", gap: 12, flexWrap: "wrap", opacity: 0.78 }}>
              {autoSync.last_result && <span>Последний запуск: {autoSync.last_result}</span>}
              {autoSync.next_run_at && autoSync.enabled && !autoSync.paused_reason && (
                <span>
                  Следующий:{" "}
                  {new Date(autoSync.next_run_at).toLocaleTimeString([], {
                    hour: "2-digit",
                    minute: "2-digit",
                  })}
                </span>
              )}
            </div>
          )}
        </div>
      )}
    </div>
  );
}
