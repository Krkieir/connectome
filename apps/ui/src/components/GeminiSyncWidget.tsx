import { useEffect, useState } from "react";
import {
  Check,
  CheckCircle2,
  KeyRound,
  LogIn,
  LogOut,
  Plus,
  RefreshCw,
  Square,
  Trash2,
  UserCheck,
} from "lucide-react";
import { GeminiSparkle } from "./GeminiSparkle";
import type { ApiClient } from "../api/client";
import type {
  GeminiAuthStatus,
  GeminiSyncProgress,
  GoogleAccountSummary,
} from "../api/types";

export function GeminiSyncWidget({
  client,
  archiveReady,
  compact = false,
  onSyncFinished,
}: {
  client: ApiClient;
  archiveReady: boolean;
  compact?: boolean;
  onSyncFinished?: () => void;
}) {
  const [auth, setAuth] = useState<GeminiAuthStatus | null>(null);
  const [accounts, setAccounts] = useState<GoogleAccountSummary[]>([]);
  const [syncing, setSyncing] = useState(false);
  const [fullResync, setFullResync] = useState(false);
  const [progress, setProgress] = useState<GeminiSyncProgress | null>(null);
  const [showManual, setShowManual] = useState(false);
  const [manualCookie, setManualCookie] = useState("");
  const [manualLabel, setManualLabel] = useState("");
  const [manualAsNew, setManualAsNew] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const refreshAuth = async () => {
    try {
      const [status, accs] = await Promise.all([
        client.getGeminiAuthStatus(),
        client.listGoogleAccounts().catch(() => [] as GoogleAccountSummary[]),
      ]);
      setAuth(status);
      setAccounts(accs);
      setError(null);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  useEffect(() => {
    void refreshAuth();
  }, [client]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    client
      .onSyncProgress((p) => {
        setProgress(p);
        if (p.phase === "done" || p.phase === "cancelled" || p.phase === "error") {
          setSyncing(false);
        }
        if (p.last_error) {
          setError(p.last_error);
        }
      })
      .then((fn) => {
        unlisten = fn;
      })
      .catch(() => {});
    return () => {
      unlisten?.();
    };
  }, [client]);

  const handleOpenLogin = async (accountId?: string) => {
    setError(null);
    if (
      typeof window !== "undefined" &&
      !("__TAURI_INTERNALS__" in window) &&
      !("__TAURI__" in window)
    ) {
      setManualAsNew(accountId === "new");
      setShowManual(true);
      return;
    }
    try {
      await client.openGeminiLogin(accountId);
    } catch (err) {
      setManualAsNew(accountId === "new");
      setShowManual(true);
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleSwitchAccount = async (accountId: string) => {
    setError(null);
    try {
      const accs = await client.switchGoogleAccount(accountId);
      setAccounts(accs);
      await refreshAuth();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleRemoveAccount = async (accountId: string) => {
    setError(null);
    try {
      const accs = await client.removeGoogleAccount(accountId);
      setAccounts(accs);
      await refreshAuth();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleLogout = async () => {
    setError(null);
    try {
      await client.logoutGemini();
      await refreshAuth();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleSaveManual = async () => {
    setError(null);
    try {
      const status = await client.setGeminiManualCookies(
        manualCookie,
        manualLabel.trim() || undefined,
        manualAsNew,
      );
      setAuth(status);
      setManualCookie("");
      setManualLabel("");
      setManualAsNew(false);
      setShowManual(false);
      await refreshAuth();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleStartSync = async () => {
    setError(null);
    setSyncing(true);
    setProgress(null);
    try {
      const result = await client.startGeminiSync(fullResync);
      setProgress(result);
      onSyncFinished?.();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setSyncing(false);
    }
  };

  const handleCancelSync = async () => {
    try {
      await client.cancelGeminiSync();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const pct =
    progress && progress.total > 0
      ? Math.round((progress.current / progress.total) * 100)
      : 0;

  return (
    <div className={`gemini-sync-card ${compact ? "compact" : ""}`}>
      <div className="gemini-sync-header">
        <span className="gemini-sync-title" style={{ display: "inline-flex", alignItems: "center", gap: 8 }}>
          <GeminiSparkle size={18} spinning={syncing} />
          <span>Google Gemini</span>
        </span>
        {auth?.authenticated ? (
          <span className="auth-badge ok">
            <CheckCircle2 size={12} />
            <span>Вход выполнен ({auth.source})</span>
          </span>
        ) : (
          <span className="auth-badge">Не авторизован</span>
        )}
      </div>

      <div className="gemini-sync-buttons">
        <button
          type="button"
          className="btn-secondary"
          onClick={() => void handleOpenLogin()}
          disabled={syncing}
        >
          <LogIn size={14} />
          <span>{auth?.authenticated ? "Обновить вход" : "Войти в Gemini"}</span>
        </button>

        <button
          type="button"
          className="btn-secondary"
          onClick={() => void handleOpenLogin("new")}
          disabled={syncing}
          title="Добавить ещё один аккаунт Google"
        >
          <Plus size={14} />
          <span>Добавить аккаунт</span>
        </button>

        <button
          type="button"
          className="btn-secondary"
          onClick={refreshAuth}
          disabled={syncing}
          title="Проверить куки после входа"
        >
          <RefreshCw size={14} />
        </button>

        {auth?.authenticated && (
          <button
            type="button"
            className="btn-secondary"
            onClick={handleLogout}
            disabled={syncing}
            title="Выйти из активного аккаунта Gemini"
          >
            <LogOut size={14} />
          </button>
        )}
      </div>

      {!compact && accounts.length > 0 && (
        <div className="gem-accounts-list">
          {accounts.map((acc) => (
            <div
              key={acc.id}
              className={`gem-account-row ${acc.is_active ? "active" : ""}`}
            >
              <button
                type="button"
                className="gem-account-select"
                onClick={() => void handleSwitchAccount(acc.id)}
                disabled={syncing}
                title={acc.is_active ? "Активный аккаунт" : "Переключиться на этот аккаунт"}
              >
                {acc.is_active ? (
                  <Check size={14} className="gem-status-ok" />
                ) : (
                  <UserCheck size={14} />
                )}
                <span className="gem-account-label">{acc.label}</span>
                <span className="gem-account-meta">
                  {acc.source}
                  {acc.has_myactivity ? " · MyActivity" : ""}
                </span>
              </button>
              <button
                type="button"
                className="gem-icon-btn-xs"
                onClick={() => void handleRemoveAccount(acc.id)}
                disabled={syncing}
                title="Удалить аккаунт"
              >
                <Trash2 size={13} />
              </button>
            </div>
          ))}
        </div>
      )}

      {auth?.authenticated && (
        <div className="gemini-sync-run">
          {!compact && (
            <label className="checkbox-inline">
              <input
                type="checkbox"
                checked={fullResync}
                onChange={(e) => setFullResync(e.target.checked)}
                disabled={syncing}
              />
              <span>Полная пересинхронизация (без пропуска старых)</span>
            </label>
          )}
          <div className="gemini-sync-buttons">
            <button
              type="button"
              className="btn-primary w-full"
              onClick={handleStartSync}
              disabled={syncing || !archiveReady}
              title="Синхронизировать чаты Gemini и глубокую историю MyActivity"
            >
              <RefreshCw size={14} className={syncing ? "spin" : ""} />
              <span>{syncing ? "Синхронизация..." : "Синхронизировать чаты"}</span>
            </button>
            {syncing && (
              <button
                type="button"
                className="btn-secondary"
                onClick={handleCancelSync}
                title="Отменить синхронизацию"
              >
                <Square size={14} />
              </button>
            )}
          </div>
        </div>
      )}

      {progress && (
        <div className="sync-progress-box">
          <div className="progress-bar-track">
            <div className="progress-bar-fill" style={{ width: `${pct}%` }} />
          </div>
          <div className="sync-progress-meta">
            <span>
              {progress.phase === "auth"
                ? "Проверка сессии..."
                : progress.phase === "listing"
                  ? "Получение списка чатов..."
                  : progress.phase === "done"
                    ? `Готово: +${progress.imported}, пропущено ${progress.skipped}, ошибок ${progress.errors}`
                    : progress.phase === "cancelled"
                      ? "Отменено"
                      : `${progress.current}/${progress.total}: ${progress.chat_title ?? ""}`}
            </span>
          </div>
        </div>
      )}

      <details
        className="manual-cookie-spoiler"
        open={showManual}
        onToggle={(e) => setShowManual((e.target as HTMLDetailsElement).open)}
      >
        <summary>
          <KeyRound size={12} />
          <span>Проблема со входом в WebView? Вставить Cookie вручную</span>
        </summary>
        <div className="manual-cookie-body">
          <input
            type="text"
            value={manualLabel}
            placeholder="Название аккаунта (например, Личный или Рабочий)"
            onChange={(e) => setManualLabel(e.target.value)}
          />
          <input
            type="password"
            value={manualCookie}
            placeholder="__Secure-1PSID=...; __Secure-1PSIDTS=..."
            onChange={(e) => setManualCookie(e.target.value)}
          />
          <label className="checkbox-inline">
            <input
              type="checkbox"
              checked={manualAsNew}
              onChange={(e) => setManualAsNew(e.target.checked)}
            />
            <span>Добавить как новый аккаунт</span>
          </label>
          <button
            type="button"
            className="btn-secondary"
            onClick={handleSaveManual}
            disabled={!manualCookie.trim()}
          >
            Сохранить Cookie
          </button>
        </div>
      </details>

      {error && <div className="error-banner">{error}</div>}
    </div>
  );
}
