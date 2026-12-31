import { useEffect, useRef, useState } from "react";
import {
  CheckCircle2,
  KeyRound,
  LogIn,
  LogOut,
  Plus,
  RefreshCw,
  Square,
  Upload,
} from "lucide-react";
import { ProviderAccountsBar } from "./ProviderAccountsBar";
import { SyncProgressPanel } from "./SyncProgressPanel";
import type { ApiClient } from "../api/client";
import type { DeepSeekAuthStatus, GeminiSyncProgress } from "../api/types";
import { useTranslator } from "../i18n";
import { settingsDict } from "../i18n/locales/settings";

export function DeepSeekSyncWidget({
  client,
  archiveReady,
  onSyncFinished,
}: {
  client: ApiClient;
  archiveReady: boolean;
  onSyncFinished?: () => void;
}) {
  const t = useTranslator(settingsDict);
  const [auth, setAuth] = useState<DeepSeekAuthStatus | null>(null);
  const [syncing, setSyncing] = useState(false);
  const [fullResync, setFullResync] = useState(false);
  const [progress, setProgress] = useState<GeminiSyncProgress | null>(null);
  const [showAdd, setShowAdd] = useState(false);
  const [showManual, setShowManual] = useState(false);
  const [manualCookie, setManualCookie] = useState("");
  const [manualToken, setManualToken] = useState("");
  const [loginMsg, setLoginMsg] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [importMsg, setImportMsg] = useState<string | null>(null);
  const fileInputRef = useRef<HTMLInputElement | null>(null);

  const refreshAuth = async () => {
    try {
      const status = await client.getDeepSeekAuthStatus();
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
    let unlisten: (() => void) | null = null;
    let active = true;
    void client
      .onSyncProgress((prog) => {
        if (!active || prog.provider !== "deepseek") return;
        setProgress(prog);
        if (prog.phase === "done" || prog.phase === "cancelled" || prog.phase === "error") {
          setSyncing(false);
          if (prog.phase === "error" && prog.last_error) setError(prog.last_error);
          onSyncFinished?.();
        } else {
          setSyncing(true);
        }
      })
      .then((fn) => {
        if (!active) fn();
        else unlisten = fn;
      });
    return () => {
      active = false;
      unlisten?.();
    };
  }, [client, onSyncFinished]);

  const handleOpenLogin = async () => {
    setError(null);
    setLoginMsg(t("widgetDeepSeekOpeningLogin"));
    try {
      await client.openDeepSeekLogin();
      await refreshAuth();
      setLoginMsg(t("widgetLoginUpdated"));
      onSyncFinished?.();
    } catch (err) {
      setLoginMsg(null);
      setError(err instanceof Error ? err.message : String(err));
      setShowManual(true);
    }
  };

  const handleSaveManual = async () => {
    if (!manualCookie.trim() && !manualToken.trim()) return;
    setError(null);
    try {
      const status = await client.setDeepSeekManualAuth(
        manualCookie.trim(),
        manualToken.trim() || undefined,
      );
      setAuth(status);
      setManualCookie("");
      setManualToken("");
      setShowManual(false);
      onSyncFinished?.();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleLogout = async () => {
    setError(null);
    try {
      await client.logoutDeepSeek();
      await refreshAuth();
      onSyncFinished?.();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleSync = async () => {
    setError(null);
    setImportMsg(null);
    setSyncing(true);
    setProgress({
      phase: "listing",
      current: 0,
      total: 0,
      imported: 0,
      skipped: 0,
      errors: 0,
      chat_title: t("widgetDeepSeekLoadingList"),
      last_error: null,
      provider: "deepseek",
    });
    try {
      await client.startDeepSeekSync(fullResync);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
      setSyncing(false);
    }
  };

  const handleImportJsonFile = async (file: File) => {
    setError(null);
    setImportMsg(null);
    try {
      const text = await file.text();
      const res = await client.importDeepSeekJson(text);
      setImportMsg(t("widgetImportedChats", { imported: res.imported, skipped: res.skipped }));
      onSyncFinished?.();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  return (
    <div className="gemini-sync-card">
      <div className="gemini-sync-header">
        <span className="gemini-sync-title">{t("widgetDeepSeekTitle")}</span>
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
          <span>{t("widgetDeepSeekSignIn")}</span>
        </button>

        <button
          type="button"
          className="btn-secondary"
          onClick={() => setShowAdd((v) => !v)}
          disabled={syncing}
        >
          <Plus size={14} />
          <span>{t("addAccount")}</span>
        </button>

        <button
          type="button"
          className="btn-secondary"
          onClick={() => fileInputRef.current?.click()}
          disabled={syncing || !archiveReady}
          title={t("widgetDeepSeekImportTitle")}
        >
          <Upload size={14} />
          <span>{t("importJson")}</span>
        </button>
        <input
          ref={fileInputRef}
          type="file"
          accept=".json,application/json"
          style={{ display: "none" }}
          onChange={(e) => {
            const f = e.target.files?.[0];
            if (f) void handleImportJsonFile(f);
            e.target.value = "";
          }}
        />

        <button
          type="button"
          className="btn-secondary"
          onClick={() => void refreshAuth()}
          disabled={syncing}
          title={t("checkSession")}
        >
          <RefreshCw size={14} />
        </button>

        {auth?.authenticated && (
          <button
            type="button"
            className="btn-secondary"
            onClick={() => void handleLogout()}
            disabled={syncing}
            title={t("signOut")}
          >
            <LogOut size={14} />
          </button>
        )}
      </div>

      <ProviderAccountsBar
        client={client}
        provider="deepseek"
        supportsToken
        cookiePlaceholder={t("widgetDeepSeekCookiePlaceholder")}
        tokenPlaceholder={t("widgetDeepSeekTokenPlaceholder")}
        refreshKey={auth?.updated_at ?? String(auth?.authenticated ?? false)}
        showAdd={showAdd}
        onShowAddChange={setShowAdd}
        onChanged={() => {
          void refreshAuth();
          onSyncFinished?.();
        }}
        onError={(msg) => setError(msg)}
      />

      {auth?.authenticated && (
        <div className="gemini-sync-run">
          <label className="checkbox-inline">
            <input
              type="checkbox"
              checked={fullResync}
              onChange={(e) => setFullResync(e.target.checked)}
              disabled={syncing}
            />
            <span>{t("fullResync")}</span>
          </label>
          <div className="gemini-sync-buttons">
            <button
              type="button"
              className="btn-primary w-full"
              onClick={() => void handleSync()}
              disabled={syncing || !archiveReady}
            >
              <RefreshCw size={14} className={syncing ? "spin" : ""} />
              <span>{t("widgetDeepSeekSyncBtn")}</span>
            </button>
            {syncing && (
              <button
                type="button"
                className="btn-secondary"
                onClick={() => void client.cancelDeepSeekSync()}
                title={t("stop")}
              >
                <Square size={14} />
              </button>
            )}
          </div>
        </div>
      )}

      {progress && (
        <SyncProgressPanel
          scope="deepseek"
          progress={progress}
          syncing={syncing}
          onCancel={() => void client.cancelDeepSeekSync()}
          onDismiss={() => setProgress(null)}
        />
      )}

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
          <textarea
            rows={2}
            value={manualCookie}
            onChange={(e) => setManualCookie(e.target.value)}
            placeholder={t("widgetDeepSeekCookiePlaceholder")}
          />
          <textarea
            rows={2}
            value={manualToken}
            onChange={(e) => setManualToken(e.target.value)}
            placeholder={t("widgetDeepSeekTokenPlaceholder")}
          />
          <button
            type="button"
            className="btn-secondary"
            onClick={() => void handleSaveManual()}
            disabled={!manualCookie.trim() && !manualToken.trim()}
          >
            {t("saveSession")}
          </button>
        </div>
      </details>

      {loginMsg && <div className="auth-badge ok">{loginMsg}</div>}
      {importMsg && <div className="auth-badge ok">{importMsg}</div>}
      {error && <div className="error-banner">{error}</div>}
    </div>
  );
}
