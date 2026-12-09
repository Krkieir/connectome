import { useEffect, useState } from "react";
import { CheckCircle2, KeyRound, LogIn, LogOut, RefreshCw, Square } from "lucide-react";
import { GeminiSparkle } from "./GeminiSparkle";
import type { ApiClient } from "../api/client";
import type { GeminiAuthStatus, GeminiSyncProgress } from "../api/types";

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
  const [syncing, setSyncing] = useState(false);
  const [fullResync, setFullResync] = useState(false);
  const [progress, setProgress] = useState<GeminiSyncProgress | null>(null);
  const [showManual, setShowManual] = useState(false);
  const [manualCookie, setManualCookie] = useState("");
  const [error, setError] = useState<string | null>(null);

  const refreshAuth = async () => {
    try {
      const status = await client.getGeminiAuthStatus();
      setAuth(status);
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

  const handleOpenLogin = async () => {
    setError(null);
    if (
      typeof window !== "undefined" &&
      !("__TAURI_INTERNALS__" in window) &&
      !("__TAURI__" in window)
    ) {
      setShowManual(true);
      return;
    }
    try {
      await client.openGeminiLogin();
    } catch (err) {
      setShowManual(true);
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
      const status = await client.setGeminiManualCookies(manualCookie);
      setAuth(status);
      setManualCookie("");
      setShowManual(false);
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

  const handleStartMyActivity = async () => {
    setError(null);
    setSyncing(true);
    setProgress(null);
    try {
      const result = await client.startMyActivitySync();
      setProgress(result);
      onSyncFinished?.();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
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
          onClick={handleOpenLogin}
          disabled={syncing}
        >
          <LogIn size={14} />
          <span>Войти в Gemini</span>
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
            title="Выйти из аккаунта Gemini"
          >
            <LogOut size={14} />
          </button>
        )}
      </div>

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
            >
              <RefreshCw size={14} className={syncing ? "spin" : ""} />
              <span>{syncing ? "Синхронизация..." : "Синхронизировать чаты"}</span>
            </button>
            {!compact && (
              <button
                type="button"
                className="btn-secondary"
                onClick={handleStartMyActivity}
                disabled={syncing || !archiveReady}
                title="Догрузить старую историю (>900) с myactivity.google.com"
              >
                <span>MyActivity</span>
              </button>
            )}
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
            type="password"
            value={manualCookie}
            placeholder="__Secure-1PSID=...; __Secure-1PSIDTS=..."
            onChange={(e) => setManualCookie(e.target.value)}
          />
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
