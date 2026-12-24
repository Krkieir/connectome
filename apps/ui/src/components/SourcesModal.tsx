import { useEffect, useMemo, useState, type ReactNode } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  ChevronDown,
  Loader2,
  LogIn,
  RefreshCw,
  Square,
  X,
} from "lucide-react";
import type { ApiClient } from "../api/client";
import type {
  AccountHealthStatus,
  AutoSyncConfig,
  AutoSyncStatus,
  GeminiSyncProgress,
  ProviderDescriptor,
  ProvidersSnapshot,
} from "../api/types";
import { formatRelativeDay } from "../utils/format";
import { getProviderColor, getProviderLabel } from "../utils/providers";
import { ChatGptSyncWidget } from "./ChatGptSyncWidget";
import { DeepSeekSyncWidget } from "./DeepSeekSyncWidget";
import { GeminiSyncWidget } from "./GeminiSyncWidget";
import { PerplexitySyncWidget } from "./PerplexitySyncWidget";
import { SyncProgressPanel } from "./SyncProgressPanel";
import { Select } from "./Select";

const HEALTH_TEXT: Record<AccountHealthStatus["status"], string> = {
  ok: "Работает",
  expired: "Нужно войти заново",
  captcha: "Нужно пройти проверку",
  error: "Не удалось проверить",
};

interface SourcesModalProps {
  client: ApiClient;
  archiveReady: boolean;
  snapshot: ProvidersSnapshot;
  health: AccountHealthStatus[];
  autoSync: AutoSyncStatus | null;
  syncing: boolean;
  progress: GeminiSyncProgress | null;
  onHealthUpdated: (items: AccountHealthStatus[]) => void;
  onAutoSyncUpdated: (status: AutoSyncStatus) => void;
  onSyncAll: () => void;
  onCancelSync: () => void;
  onDismissProgress: () => void;
  onChanged: () => void;
  onOpenSettings: () => void;
  onClose: () => void;
}

/** The one place for connected services: accounts, sign-in state and updates. */
export function SourcesModal({
  client,
  archiveReady,
  snapshot,
  health,
  autoSync,
  syncing,
  progress,
  onHealthUpdated,
  onAutoSyncUpdated,
  onSyncAll,
  onCancelSync,
  onDismissProgress,
  onChanged,
  onOpenSettings,
  onClose,
}: SourcesModalProps) {
  const [checking, setChecking] = useState(false);
  const [savingAuto, setSavingAuto] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [expanded, setExpanded] = useState<string | null>(null);

  const providers = useMemo(() => {
    const connected = (p: ProviderDescriptor) =>
      snapshot.accounts.some((a) => a.provider === p.id) ? 0 : p.coming_soon ? 2 : 1;
    return snapshot.providers
      .filter((p) => p.id !== "connectome" && p.id !== "other")
      .sort((a, b) => connected(a) - connected(b));
  }, [snapshot]);

  const checkHealth = async () => {
    setChecking(true);
    setError(null);
    try {
      onHealthUpdated(await client.checkProvidersHealth());
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setChecking(false);
    }
  };

  useEffect(() => {
    void checkHealth();
    // Once per opening.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onClose]);

  const saveAutoSync = async (patch: Partial<AutoSyncConfig>) => {
    if (!autoSync) return;
    setSavingAuto(true);
    setError(null);
    try {
      onAutoSyncUpdated(
        await client.saveAutoSyncConfig({
          enabled: autoSync.enabled,
          interval_minutes: autoSync.interval_minutes,
          sync_gemini: autoSync.sync_gemini,
          sync_chatgpt: autoSync.sync_chatgpt,
          sync_antigravity: autoSync.sync_antigravity,
          sync_deepseek: autoSync.sync_deepseek ?? true,
          sync_perplexity: autoSync.sync_perplexity ?? true,
          ...patch,
        }),
      );
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setSavingAuto(false);
    }
  };

  const signIn = async (provider: string, accountId?: string) => {
    setError(null);
    try {
      await client.openProviderLogin(provider, accountId);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
      setExpanded(provider);
    }
  };

  const syncAntigravity = async (full: boolean) => {
    setError(null);
    try {
      await client.startProviderSync("antigravity", full);
      onChanged();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const panels: Partial<Record<string, () => ReactNode>> = {
    gemini: () => (
      <GeminiSyncWidget client={client} archiveReady={archiveReady} onSyncFinished={onChanged} />
    ),
    chatgpt: () => (
      <ChatGptSyncWidget client={client} archiveReady={archiveReady} onSyncFinished={onChanged} />
    ),
    deepseek: () => (
      <DeepSeekSyncWidget client={client} archiveReady={archiveReady} onSyncFinished={onChanged} />
    ),
    perplexity: () => (
      <PerplexitySyncWidget
        client={client}
        archiveReady={archiveReady}
        onSyncFinished={onChanged}
      />
    ),
    antigravity: () => (
      <>
        <p className="ct-source-note">
          Читает локальную историю Antigravity на этом компьютере и ничего в ней не меняет.
        </p>
        <div className="gemini-sync-actions">
          <button
            type="button"
            className="btn-secondary"
            disabled={!archiveReady || syncing}
            onClick={() => void syncAntigravity(false)}
          >
            Обновить
          </button>
          <button
            type="button"
            className="btn-secondary"
            disabled={!archiveReady || syncing}
            onClick={() => void syncAntigravity(true)}
          >
            Загрузить всё заново
          </button>
        </div>
      </>
    ),
  };

  return (
    <div
      className="modal-backdrop"
      onClick={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div
        className="modal-panel ct-sources"
        role="dialog"
        aria-modal="true"
        aria-label="Источники"
      >
        <div className="modal-header">
          <h2>Источники</h2>
          <button type="button" className="gem-icon-btn" onClick={onClose} title="Закрыть">
            <X size={18} />
          </button>
        </div>

        <div className="settings-body">
          {!archiveReady && (
            <div className="gem-inline-notice ct-flat">
              <span>Сначала выберите папку, где будет храниться архив.</span>
              <button type="button" className="btn-primary" onClick={onOpenSettings}>
                Выбрать папку
              </button>
            </div>
          )}

          <div className="ct-sync-bar">
            <button
              type="button"
              className={syncing ? "btn-secondary" : "btn-primary"}
              disabled={!archiveReady}
              onClick={syncing ? onCancelSync : onSyncAll}
            >
              {syncing ? <Square size={14} /> : <RefreshCw size={14} />}
              <span>{syncing ? "Остановить" : "Обновить всё"}</span>
            </button>
            {autoSync && (
              <>
                <label className="ct-switch">
                  <input
                    type="checkbox"
                    role="switch"
                    checked={autoSync.enabled}
                    disabled={savingAuto || !archiveReady}
                    onChange={(e) => void saveAutoSync({ enabled: e.target.checked })}
                  />
                  <span>Обновлять автоматически</span>
                </label>
                <Select
                  className="ct-filter"
                  value={autoSync.interval_minutes}
                  disabled={savingAuto || !autoSync.enabled}
                  aria-label="Как часто обновлять"
                  onChange={(value) => void saveAutoSync({ interval_minutes: Number(value) })}
                >
                  <option value={5}>каждые 5 минут</option>
                  <option value={15}>каждые 15 минут</option>
                  <option value={30}>каждые 30 минут</option>
                  <option value={60}>каждый час</option>
                  <option value={180}>каждые 3 часа</option>
                </Select>
              </>
            )}
          </div>

          {autoSync?.paused_reason && (
            <div className="error-banner">
              Автоматическое обновление остановлено: {autoSync.paused_reason}
            </div>
          )}
          {(syncing || progress) && (
            <SyncProgressPanel
              progress={progress}
              syncing={syncing}
              onCancel={onCancelSync}
              onDismiss={onDismissProgress}
            />
          )}
          {error && <div className="error-banner">{error}</div>}

          <div className="ct-source-list">
            {providers.map((p) => {
              const accounts = snapshot.accounts.filter((a) => a.provider === p.id);
              const panel = panels[p.id];
              const isOpen = expanded === p.id;
              return (
                <section key={p.id} className={`ct-source ${isOpen ? "open" : ""}`}>
                  <div className="ct-source-head">
                    <span
                      className="gem-chat-dot"
                      style={{ background: getProviderColor(p.id) }}
                      aria-hidden="true"
                    />
                    <strong>{getProviderLabel(p.id, snapshot.providers)}</strong>
                    {accounts.length === 0 && (
                      <span className="ct-source-state">
                        {panel ? "Не подключён" : "Скоро"}
                      </span>
                    )}
                    {accounts.length === 0 && p.supports_webview_login && !isOpen && (
                      <button
                        type="button"
                        className="btn-secondary"
                        onClick={() => void signIn(p.id)}
                      >
                        <LogIn size={14} />
                        <span>Войти</span>
                      </button>
                    )}
                    {panel && (
                      <button
                        type="button"
                        className="gem-icon-btn-xs ct-source-toggle"
                        aria-expanded={isOpen}
                        title={isOpen ? "Свернуть" : "Аккаунты, импорт и другие действия"}
                        onClick={() => setExpanded(isOpen ? null : p.id)}
                      >
                        <ChevronDown size={16} />
                      </button>
                    )}
                  </div>

                  {accounts.map((acc) => {
                    const state = health.find((h) => h.provider === p.id && h.id === acc.id);
                    const ok = !state || state.status === "ok";
                    return (
                      <div key={acc.id} className="ct-source-account">
                        <span className="ct-source-name">{acc.label}</span>
                        <span
                          className={`ct-source-state ${ok ? "" : "bad"}`}
                          title={state?.message}
                        >
                          {checking && !state ? (
                            <Loader2 size={13} className="spin" />
                          ) : ok ? (
                            <CheckCircle2 size={13} />
                          ) : (
                            <AlertTriangle size={13} />
                          )}
                          {state ? HEALTH_TEXT[state.status] : "Подключён"}
                          {ok && acc.updated_at && `, вход ${formatRelativeDay(acc.updated_at)}`}
                        </span>
                        {state?.needs_reauth && (
                          <button
                            type="button"
                            className="btn-primary"
                            onClick={() => void signIn(p.id, acc.id)}
                          >
                            <LogIn size={14} />
                            <span>Войти</span>
                          </button>
                        )}
                      </div>
                    );
                  })}

                  {isOpen && panel && <div className="ct-source-body">{panel()}</div>}
                </section>
              );
            })}
          </div>

          <button
            type="button"
            className="ct-text-btn"
            disabled={checking}
            onClick={() => void checkHealth()}
          >
            {checking ? "Проверяю входы…" : "Проверить входы ещё раз"}
          </button>
        </div>
      </div>
    </div>
  );
}
