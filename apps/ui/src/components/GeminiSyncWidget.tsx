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
} from "lucide-react";
import { GeminiSparkle } from "./GeminiSparkle";
import { SyncProgressPanel } from "./SyncProgressPanel";
import type { ApiClient } from "../api/client";
import type {
  GeminiAuthStatus,
  GeminiSyncProgress,
  GoogleAccountSummary,
} from "../api/types";
import { useTranslator } from "../i18n";
import { settingsDict } from "../i18n/locales/settings";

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
  const t = useTranslator(settingsDict);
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
    let unlistenProgress: (() => void) | undefined;
    let unlistenAuth: (() => void) | undefined;
    client
      .onSyncProgress((p) => {
        setProgress(p);
        if (p.phase === "done" || p.phase === "cancelled" || p.phase === "error") {
          setSyncing(false);
          void refreshAuth();
        } else {
          setSyncing(true);
        }
        if (p.last_error) {
          setError(p.last_error);
        }
      })
      .then((fn) => {
        unlistenProgress = fn;
      })
      .catch(() => {});
    client
      .onAuthUpdated(() => {
        void refreshAuth();
      })
      .then((fn) => {
        unlistenAuth = fn;
      })
      .catch(() => {});
    return () => {
      unlistenProgress?.();
      unlistenAuth?.();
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
            <span>{t("widgetGeminiSignedIn", { source: auth.source ?? "" })}</span>
          </span>
        ) : (
          <span className="auth-badge">{t("widgetGeminiNotAuth")}</span>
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
          <span>{auth?.authenticated ? t("widgetGeminiRefreshLogin") : t("widgetGeminiSignIn")}</span>
        </button>

        <button
          type="button"
          className="btn-secondary"
          onClick={() => void handleOpenLogin("new")}
          disabled={syncing}
          title={t("widgetGeminiAddAccountTitle")}
        >
          <Plus size={14} />
          <span>{t("addAccount")}</span>
        </button>

        <button
          type="button"
          className="btn-secondary"
          onClick={refreshAuth}
          disabled={syncing}
          title={t("widgetGeminiCheckCookiesTitle")}
        >
          <RefreshCw size={14} />
        </button>

        {auth?.authenticated && (
          <button
            type="button"
            className="btn-secondary"
            onClick={handleLogout}
            disabled={syncing}
            title={t("widgetGeminiLogoutTitle")}
          >
            <LogOut size={14} />
          </button>
        )}
      </div>

      {!compact && accounts.length > 0 && (
        <div className="gem-accounts-list">
          {accounts.map((acc) => (
            <div key={acc.id} className="gem-account-row">
              <div className="gem-account-select" title={t("widgetGeminiUnifiedTitle")}>
                <Check size={14} className="gem-status-ok" />
                <span className="gem-account-label">{acc.label}</span>
                <span className="gem-account-meta">
                  {acc.source}
                  {acc.has_myactivity ? " · MyActivity" : ""}
                </span>
              </div>
              <button
                type="button"
                className="gem-icon-btn-xs"
                onClick={() => void handleOpenLogin(acc.id)}
                disabled={syncing}
                title={t("widgetGeminiReloginAccTitle")}
              >
                <LogIn size={13} />
              </button>
              <button
                type="button"
                className="gem-icon-btn-xs"
                onClick={() => void handleRemoveAccount(acc.id)}
                disabled={syncing}
                title={t("widgetGeminiRemoveAccTitle")}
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
              <span>{t("widgetGeminiFullResync")}</span>
            </label>
          )}
          <div className="gemini-sync-buttons">
            <button
              type="button"
              className="btn-primary w-full"
              onClick={handleStartSync}
              disabled={syncing || !archiveReady}
              title={t("widgetGeminiSyncTitle")}
            >
              <RefreshCw size={14} className={syncing ? "spin" : ""} />
              <span>{syncing ? t("widgetGeminiSyncing") : t("widgetGeminiSyncBtn")}</span>
            </button>
            {syncing && (
              <button
                type="button"
                className="btn-secondary"
                onClick={handleCancelSync}
                title={t("syncCancelTitle")}
              >
                <Square size={14} />
              </button>
            )}
          </div>
        </div>
      )}

      <SyncProgressPanel
        scope="gemini"
        progress={progress}
        syncing={syncing}
        onCancel={() => void handleCancelSync()}
        onDismiss={() => setProgress(null)}
      />

      <details
        className="manual-cookie-spoiler"
        open={showManual}
        onToggle={(e) => setShowManual((e.target as HTMLDetailsElement).open)}
      >
        <summary>
          <KeyRound size={12} />
          <span>{t("widgetGeminiManualSpoiler")}</span>
        </summary>
        <div className="manual-cookie-body">
          <input
            type="text"
            value={manualLabel}
            placeholder={t("widgetGeminiManualLabel")}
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
            <span>{t("widgetGeminiAddAsNew")}</span>
          </label>
          <button
            type="button"
            className="btn-secondary"
            onClick={handleSaveManual}
            disabled={!manualCookie.trim()}
          >
            {t("widgetGeminiSaveCookie")}
          </button>
        </div>
      </details>

      {error && <div className="error-banner">{error}</div>}
    </div>
  );
}
