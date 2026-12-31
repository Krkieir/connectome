import { useEffect, useRef, useState } from "react";
import {
  CheckCircle2,
  KeyRound,
  LogIn,
  LogOut,
  RefreshCw,
  Square,
  Upload,
} from "lucide-react";
import { ProviderAccountsBar } from "./ProviderAccountsBar";
import { SyncProgressPanel } from "./SyncProgressPanel";
import type { ApiClient } from "../api/client";
import type { ChatGptAuthStatus, GeminiSyncProgress } from "../api/types";
import { useTranslator } from "../i18n";
import { settingsDict } from "../i18n/locales/settings";

export function ChatGptSyncWidget({
  client,
  archiveReady,
  onSyncFinished,
}: {
  client: ApiClient;
  archiveReady: boolean;
  onSyncFinished?: () => void;
}) {
  const t = useTranslator(settingsDict);
  const [auth, setAuth] = useState<ChatGptAuthStatus | null>(null);
  const [syncing, setSyncing] = useState(false);
  const [fullResync, setFullResync] = useState(false);
  const [progress, setProgress] = useState<GeminiSyncProgress | null>(null);
  const [showManual, setShowManual] = useState(false);
  const [manualCookie, setManualCookie] = useState("");
  const [manualToken, setManualToken] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [importMsg, setImportMsg] = useState<string | null>(null);
  const [importing, setImporting] = useState(false);
  const fileInputRef = useRef<HTMLInputElement | null>(null);

  const refreshAuth = async () => {
    try {
      const status = await client.getChatGptAuthStatus();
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
    let unlistenProgress: (() => void) | null = null;
    let active = true;

    void client
      .onSyncProgress((prog) => {
        if (!active || prog.provider !== "chatgpt") return;
        setProgress(prog);
        if (
          prog.phase === "done" ||
          prog.phase === "cancelled" ||
          prog.phase === "error"
        ) {
          setSyncing(false);
          if (prog.phase === "error" && prog.last_error) {
            setError(prog.last_error);
          }
          onSyncFinished?.();
        } else {
          setSyncing(true);
        }
      })
      .then((fn) => {
        if (!active) fn();
        else unlistenProgress = fn;
      });

    return () => {
      active = false;
      unlistenProgress?.();
    };
  }, [client, onSyncFinished]);

  const handleOpenLogin = async () => {
    setError(null);
    try {
      await client.openChatGptLogin();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
      setShowManual(true);
    }
  };

  const handleSaveManual = async () => {
    if (!manualCookie.trim() && !manualToken.trim()) return;
    setError(null);
    try {
      const status = await client.setChatGptManualAuth(
        manualCookie.trim(),
        manualToken.trim() || undefined,
      );
      setAuth(status);
      setManualCookie("");
      setManualToken("");
      setShowManual(false);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleLogout = async () => {
    setError(null);
    try {
      await client.logoutChatGpt();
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
      chat_title: t("widgetChatGptLoadingList"),
      last_error: null,
      provider: "chatgpt",
    });
    try {
      await client.startChatGptSync(fullResync);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
      setSyncing(false);
    }
  };

  const formatImportResult = (res: { imported: number; skipped: number; media_imported?: number }) =>
    res.media_imported && res.media_imported > 0
      ? t("widgetImportedChatsWithMedia", {
          imported: res.imported,
          media: res.media_imported,
          skipped: res.skipped,
        })
      : t("widgetImportedChats", { imported: res.imported, skipped: res.skipped });

  const handleImportClick = async () => {
    if (
      client.importChatGptFile &&
      typeof window !== "undefined" &&
      ("__TAURI_INTERNALS__" in window || "__TAURI__" in window)
    ) {
      setError(null);
      setImportMsg(null);
      try {
        const path = await client.pickFile(t("widgetChatGptImportTitle"), ["zip", "json"]);
        if (!path) return;
        setImporting(true);
        const res = await client.importChatGptFile(path);
        setImportMsg(formatImportResult(res));
        onSyncFinished?.();
      } catch (err) {
        setError(err instanceof Error ? err.message : String(err));
      } finally {
        setImporting(false);
      }
      return;
    }
    fileInputRef.current?.click();
  };

  const handleImportExportFile = async (file: File) => {
    setError(null);
    setImportMsg(null);
    setImporting(true);
    try {
      const isZip = file.name.toLowerCase().endsWith(".zip");
      const res = isZip
        ? await client.importChatGptZip(file)
        : await client.importChatGptJson(await file.text());
      setImportMsg(formatImportResult(res));
      onSyncFinished?.();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setImporting(false);
    }
  };

  return (
    <div className="gemini-sync-card">
      <div className="gemini-sync-header">
        <div className="gemini-sync-title">
          <strong>{t("widgetChatGptTitle")}</strong>
        </div>
        {auth?.authenticated ? (
          <span className="status-pill ok">
            <CheckCircle2 size={13} />
            <span>
              {auth.label && auth.label !== "ChatGPT"
                ? auth.label
                : t("sessionActive")}
              {auth.source ? ` (${auth.source})` : ""}
            </span>
          </span>
        ) : (
          <span className="status-pill">{t("notConnectedNeutral")}</span>
        )}
      </div>

      <ProviderAccountsBar
        client={client}
        provider="chatgpt"
        supportsToken
        cookiePlaceholder={t("widgetChatGptCookiePlaceholder")}
        tokenPlaceholder={t("widgetChatGptTokenPlaceholder")}
        refreshKey={auth?.updated_at ?? String(auth?.authenticated ?? false)}
        onChanged={() => {
          void refreshAuth();
          onSyncFinished?.();
        }}
        onError={(msg) => setError(msg)}
      />

      <div className="gemini-sync-actions">
        <button
          type="button"
          className="btn-secondary"
          onClick={handleOpenLogin}
          disabled={syncing}
        >
          <LogIn size={14} />
          <span>{t("widgetChatGptSignIn")}</span>
        </button>

        <button
          type="button"
          className="btn-secondary"
          onClick={() => void refreshAuth()}
          disabled={syncing}
        >
          <RefreshCw size={14} />
          <span>{t("checkSession")}</span>
        </button>

        <button
          type="button"
          className="btn-secondary"
          onClick={() => setShowManual((v) => !v)}
          disabled={syncing}
        >
          <KeyRound size={14} />
          <span>Cookie / Token</span>
        </button>

        <button
          type="button"
          className="btn-secondary"
          onClick={() => void handleImportClick()}
          disabled={syncing || importing || !archiveReady}
          title={t("widgetChatGptImportTitle")}
        >
          <Upload size={14} />
          <span>{t("importJsonOrZip")}</span>
        </button>
        <input
          ref={fileInputRef}
          type="file"
          accept=".json,.zip,application/json,application/zip,application/x-zip-compressed"
          style={{ display: "none" }}
          onChange={(e) => {
            const f = e.target.files?.[0];
            if (f) void handleImportExportFile(f);
            e.target.value = "";
          }}
        />

        {auth?.authenticated && (
          <button
            type="button"
            className="btn-secondary"
            onClick={handleLogout}
            disabled={syncing}
          >
            <LogOut size={14} />
            <span>{t("signOut")}</span>
          </button>
        )}
      </div>

      {showManual && (
        <div className="manual-cookies-box">
          <textarea
            rows={2}
            value={manualCookie}
            onChange={(e) => setManualCookie(e.target.value)}
            placeholder={t("widgetChatGptCookiePlaceholder")}
          />
          <textarea
            rows={2}
            value={manualToken}
            onChange={(e) => setManualToken(e.target.value)}
            placeholder={t("widgetChatGptTokenPlaceholder")}
          />
          <div className="manual-cookies-actions">
            <button
              type="button"
              className="btn-primary"
              onClick={handleSaveManual}
            >
              {t("saveSession")}
            </button>
          </div>
        </div>
      )}

      <div className="gemini-sync-run-row">
        {!syncing ? (
          <button
            type="button"
            className="btn-primary"
            onClick={handleSync}
            disabled={!archiveReady || !auth?.authenticated}
          >
            <RefreshCw size={14} />
            <span>{t("widgetChatGptSyncBtn")}</span>
          </button>
        ) : (
          <button
            type="button"
            className="btn-secondary"
            onClick={() => void client.cancelChatGptSync()}
          >
            <Square size={14} />
            <span>{t("stop")}</span>
          </button>
        )}

        <label className="checkbox-inline">
          <input
            type="checkbox"
            checked={fullResync}
            onChange={(e) => setFullResync(e.target.checked)}
            disabled={syncing}
          />
          <span>{t("fullResync")}</span>
        </label>
      </div>

      {progress && (
        <SyncProgressPanel
          scope="chatgpt"
          progress={progress}
          syncing={syncing}
          onCancel={() => void client.cancelChatGptSync()}
          onDismiss={() => setProgress(null)}
        />
      )}
      {importMsg && <div className="status-pill ok">{importMsg}</div>}
      {error && <div className="error-banner">{error}</div>}
    </div>
  );
}
