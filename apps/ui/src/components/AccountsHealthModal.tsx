import { useEffect, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Clock,
  LogIn,
  RefreshCw,
  Settings,
  ShieldAlert,
  X,
  XCircle,
} from "lucide-react";
import type { ApiClient } from "../api/client";
import type { AccountHealthStatus, ProviderDescriptor } from "../api/types";
import { getProviderColor, getProviderLabel } from "../utils/providers";

export function AccountsHealthModal({
  client,
  descriptors,
  onClose,
  onOpenSettings,
  onHealthUpdated,
}: {
  client: ApiClient;
  descriptors: ProviderDescriptor[];
  onClose: () => void;
  onOpenSettings: () => void;
  onHealthUpdated?: (items: AccountHealthStatus[]) => void;
}) {
  const [items, setItems] = useState<AccountHealthStatus[]>([]);
  const [checking, setChecking] = useState(false);
  const [checkedAt, setCheckedAt] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const runHealthCheck = async () => {
    setChecking(true);
    setError(null);
    try {
      const res = await client.checkProvidersHealth();
      setItems(res);
      onHealthUpdated?.(res);
      setCheckedAt(new Date().toLocaleTimeString());
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setChecking(false);
    }
  };

  useEffect(() => {
    void runHealthCheck();
  }, [client]);

  const handleReauth = async (provider: string, accountId: string) => {
    setError(null);
    try {
      await client.openProviderLogin(provider, accountId);
    } catch {
      onClose();
      onOpenSettings();
    }
  };

  const renderStatusBadge = (item: AccountHealthStatus) => {
    switch (item.status) {
      case "ok":
        return (
          <span className="status-pill ok">
            <CheckCircle2 size={13} />
            <span>Доступен</span>
          </span>
        );
      case "captcha":
        return (
          <span className="status-pill health-warn">
            <ShieldAlert size={13} />
            <span>Требуется капча / проверка</span>
          </span>
        );
      case "expired":
        return (
          <span className="status-pill health-err">
            <XCircle size={13} />
            <span>Сессия истекла</span>
          </span>
        );
      default:
        return (
          <span className="status-pill health-err">
            <AlertTriangle size={13} />
            <span>Ошибка проверки</span>
          </span>
        );
    }
  };

  const formatTime = (iso?: string | null) => {
    if (!iso) return "—";
    const ms = Date.parse(iso);
    if (!Number.isFinite(ms)) return iso;
    return new Date(ms).toLocaleString();
  };

  return (
    <div className="modal-backdrop">
      <div className="modal-panel">
        <div className="modal-header">
          <h2>Доступность аккаунтов и сессий</h2>
          <button type="button" className="icon-btn" onClick={onClose}>
            <X size={18} />
          </button>
        </div>

        <div className="settings-body">
          <div className="health-toolbar">
            <button
              type="button"
              className="btn-primary"
              onClick={() => void runHealthCheck()}
              disabled={checking}
            >
              <RefreshCw size={14} className={checking ? "spin" : ""} />
              <span>{checking ? "Проверка кук…" : "Проверить доступность"}</span>
            </button>
            {checkedAt && (
              <span className="stat-label">Проверено в {checkedAt}</span>
            )}
          </div>

          {error && <div className="error-banner">{error}</div>}

          {!checking && items.length === 0 ? (
            <div className="services-coming-soon">
              <AlertTriangle size={18} />
              <div>
                <strong>Нет подключённых аккаунтов</strong>
                <p>
                  Подключите Google Gemini или ChatGPT в настройках, чтобы
                  отслеживать статус кук и доступность.
                </p>
              </div>
            </div>
          ) : (
            <div className="health-list">
              {items.map((item) => {
                const provLabel = getProviderLabel(item.provider, descriptors);
                const provColor = getProviderColor(item.provider);
                return (
                  <div key={`${item.provider}:${item.id}`} className="health-card">
                    <div className="health-card-top">
                      <div className="health-card-title">
                        <span
                          className="service-chip-badge"
                          style={{ color: provColor }}
                        >
                          {provLabel}
                        </span>
                        <strong>{item.label}</strong>
                      </div>
                      {renderStatusBadge(item)}
                    </div>

                    <div className="health-card-meta">
                      <span>
                        <Clock size={12} /> Обновлён: {formatTime(item.updated_at)}
                      </span>
                      <span>Источник: {item.source}</span>
                      {item.has_myactivity && <span>MyActivity: да</span>}
                    </div>

                    <div className="health-card-message">{item.message}</div>

                    {item.needs_reauth && (
                      <div className="health-card-actions">
                        <button
                          type="button"
                          className="btn-secondary"
                          onClick={() => void handleReauth(item.provider, item.id)}
                        >
                          <LogIn size={14} />
                          <span>
                            {item.status === "captcha"
                              ? "Пройти капчу / войти"
                              : "Обновить вход"}
                          </span>
                        </button>
                      </div>
                    )}
                  </div>
                );
              })}
            </div>
          )}

          <div className="settings-actions">
            <button
              type="button"
              className="btn-secondary"
              onClick={() => {
                onClose();
                onOpenSettings();
              }}
            >
              <Settings size={15} />
              <span>Управление сервисами в Настройках</span>
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
