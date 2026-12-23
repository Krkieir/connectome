import { useEffect, useState } from "react";
import { CheckCircle2, Globe, Layers } from "lucide-react";
import { ChatGptSyncWidget } from "./ChatGptSyncWidget";
import { GeminiSyncWidget } from "./GeminiSyncWidget";
import type { ApiClient } from "../api/client";
import type { ProvidersSnapshot } from "../api/types";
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

  const refreshSummary = async () => {
    try {
      const snap = await client.listProviders();
      setSnapshot(snap);
    } catch {
      // Keep default descriptors if providers endpoint is unavailable
    }
  };

  useEffect(() => {
    void refreshSummary();
  }, [client]);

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
                <span>{acc.label === desc?.label ? acc.source : acc.label}</span>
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

        {activeTab !== "gemini" && activeTab !== "chatgpt" && (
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
    </div>
  );
}
