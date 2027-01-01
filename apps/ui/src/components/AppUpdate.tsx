import { useEffect, useState } from "react";
import { ChevronDown, ChevronUp, Download, ExternalLink, RefreshCw, X } from "lucide-react";
import type { ApiClient } from "../api/client";
import type { AppUpdateInfo, AppUpdateProgress } from "../api/types";
import { useTranslator } from "../i18n";
import { settingsDict } from "../i18n/locales/settings";

const STARTUP_CHECK_KEY = "connectome.update.checkOnStartup";

export function loadCheckUpdatesOnStartup(): boolean {
  try {
    const raw = localStorage.getItem(STARTUP_CHECK_KEY);
    if (raw === "false") return false;
    return true;
  } catch {
    return true;
  }
}

export function saveCheckUpdatesOnStartup(enabled: boolean): void {
  try {
    localStorage.setItem(STARTUP_CHECK_KEY, enabled ? "true" : "false");
  } catch {
    // ignore storage errors
  }
}

function formatMb(bytes: number, t: ReturnType<typeof useTranslator<typeof settingsDict.ru>>): string {
  return t("updatesUnitMb", { value: (bytes / (1024 * 1024)).toFixed(1) });
}

function formatProgressText(
  p: AppUpdateProgress | null,
  totalHint: number | null,
  t: ReturnType<typeof useTranslator<typeof settingsDict.ru>>,
): string {
  if (!p) return t("updatesPreparing");
  const total = p.total_bytes ?? totalHint;
  if (p.percent !== null) {
    return total
      ? t("updatesProgressWithTotal", {
          percent: p.percent,
          done: formatMb(p.downloaded_bytes, t),
          total: formatMb(total, t),
        })
      : t("updatesProgressPercent", { percent: p.percent });
  }
  return t("updatesProgressBytes", { done: formatMb(p.downloaded_bytes, t) });
}

function ReleaseNotes({ notes }: { notes: string }) {
  const t = useTranslator(settingsDict);
  const [open, setOpen] = useState(false);
  if (!notes.trim()) return null;
  return (
    <div className="ct-update-notes">
      <button
        type="button"
        className="ct-update-notes-toggle"
        onClick={() => setOpen((v) => !v)}
        aria-expanded={open}
      >
        <span>{t("updatesWhatNew")}</span>
        {open ? <ChevronUp size={16} /> : <ChevronDown size={16} />}
      </button>
      {open && <pre className="ct-update-notes-body">{notes}</pre>}
    </div>
  );
}

function isDesktopBundle(kind: AppUpdateInfo["install_kind"]): boolean {
  return kind === "windows_zip" || kind === "linux_tar";
}

export function AppUpdateSection({ client }: { client: ApiClient }) {
  const t = useTranslator(settingsDict);
  const [currentVersion, setCurrentVersion] = useState<string | null>(null);
  const [checkOnStartup, setCheckOnStartup] = useState<boolean>(loadCheckUpdatesOnStartup);
  const [checking, setChecking] = useState(false);
  const [info, setInfo] = useState<AppUpdateInfo | null>(null);
  const [downloading, setDownloading] = useState(false);
  const [applying, setApplying] = useState(false);
  const [progress, setProgress] = useState<AppUpdateProgress | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let active = true;
    void client
      .getAppVersion()
      .then((v) => {
        if (active) setCurrentVersion(v);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [client]);

  useEffect(() => {
    if (!downloading) return;
    let unlisten: (() => void) | null = null;
    void client.onAppUpdateProgress((p) => setProgress(p)).then((fn) => {
      unlisten = fn;
    });
    return () => {
      unlisten?.();
    };
  }, [client, downloading]);

  if (currentVersion === null) return null;

  const checkNow = async () => {
    setError(null);
    setChecking(true);
    try {
      const res = await client.checkAppUpdate();
      setInfo(res);
      if (res.current_version) setCurrentVersion(res.current_version);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setChecking(false);
    }
  };

  const install = async () => {
    if (!info?.apk_url) return;
    setError(null);
    setDownloading(true);
    setProgress(null);
    try {
      await client.downloadAndInstallUpdate(info.apk_url, info.apk_sha256);
      if (isDesktopBundle(info.install_kind)) {
        setApplying(true);
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setDownloading(false);
      setProgress(null);
    }
  };

  const openRelease = () => {
    if (!info) return;
    void client.openReleaseUrl(info.release_url).catch((err) => {
      setError(err instanceof Error ? err.message : String(err));
    });
  };

  return (
    <div className="ct-setting">
      <h3>{t("updatesTitle")}</h3>
      <p>
        {t("updatesInstalledVersion")}
        <code>{currentVersion}</code>
        {t("updatesCheckSource")}
      </p>

      <label className="ct-update-check-row">
        <input
          type="checkbox"
          checked={checkOnStartup}
          onChange={(e) => {
            const next = e.target.checked;
            setCheckOnStartup(next);
            saveCheckUpdatesOnStartup(next);
          }}
        />
        <span>{t("updatesCheckOnStartup")}</span>
      </label>

      <div className="ct-update-actions">
        <button
          type="button"
          className="btn-secondary"
          onClick={() => void checkNow()}
          disabled={checking || downloading}
        >
          <RefreshCw size={15} className={checking ? "spin" : ""} />
          <span>{checking ? t("updatesChecking") : t("updatesCheckNow")}</span>
        </button>
      </div>

      {info && !info.supported && (
        <div className="status-banner">{t("updatesUnsupported")}</div>
      )}

      {info && info.supported && !info.update_available && (
        <div className="status-banner">
          {t("updatesUpToDate", { version: info.current_version })}
        </div>
      )}

      {info && info.supported && info.update_available && (
        <div className="ct-update-card">
          <div className="ct-update-card-title">
            {t("updatesAvailablePrefix")}
            <strong>{info.latest_version}</strong>
            {info.is_prerelease ? t("updatesPrerelease") : ""}
            {info.apk_size_bytes ? ` · ${formatMb(info.apk_size_bytes, t)}` : ""}
          </div>

          <ReleaseNotes notes={info.release_notes} />

          {downloading && (
            <div className="ct-update-progress">
              <div className="ct-update-progress-track">
                <div
                  className="ct-update-progress-fill"
                  style={{ width: `${progress?.percent ?? 5}%` }}
                />
              </div>
              <span>{formatProgressText(progress, info.apk_size_bytes, t)}</span>
            </div>
          )}

          {applying && (
            <div className="status-banner">{t("updatesApplying")}</div>
          )}

          <div className="ct-update-actions">
            {info.can_install && info.apk_url && (
              <button
                type="button"
                className="btn-primary"
                onClick={() => void install()}
                disabled={downloading || applying}
              >
                <Download size={15} />
                <span>
                  {downloading
                    ? t("updatesDownloading")
                    : isDesktopBundle(info.install_kind)
                      ? t("updatesDownloadAndUpdate")
                      : t("updatesDownloadAndInstall")}
                </span>
              </button>
            )}
            <button type="button" className="btn-secondary" onClick={openRelease}>
              <ExternalLink size={15} />
              <span>{t("openRelease")}</span>
            </button>
          </div>
        </div>
      )}

      {error && <div className="error-banner">{error}</div>}
    </div>
  );
}

export function AppUpdatePrompt({
  client,
  onOpenChange,
}: {
  client: ApiClient;
  onOpenChange?: (open: boolean) => void;
}) {
  const t = useTranslator(settingsDict);
  const [info, setInfo] = useState<AppUpdateInfo | null>(null);
  const [downloading, setDownloading] = useState(false);
  const [applying, setApplying] = useState(false);
  const [progress, setProgress] = useState<AppUpdateProgress | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!loadCheckUpdatesOnStartup()) return;
    let active = true;
    const timer = window.setTimeout(() => {
      void client
        .checkAppUpdate()
        .then((res) => {
          if (active && res.supported && res.update_available) {
            setInfo(res);
          }
        })
        .catch(() => {});
    }, 1500);
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [client]);

  useEffect(() => {
    onOpenChange?.(info !== null);
  }, [info, onOpenChange]);

  useEffect(() => {
    if (!downloading) return;
    let unlisten: (() => void) | null = null;
    void client.onAppUpdateProgress((p) => setProgress(p)).then((fn) => {
      unlisten = fn;
    });
    return () => {
      unlisten?.();
    };
  }, [client, downloading]);

  if (!info) return null;

  const dismiss = () => {
    if (downloading) return;
    setInfo(null);
    setError(null);
  };

  const turnOff = () => {
    saveCheckUpdatesOnStartup(false);
    setInfo(null);
    setError(null);
  };

  const downloadOrOpen = async () => {
    if (info.can_install && info.apk_url) {
      setError(null);
      setDownloading(true);
      setProgress(null);
      try {
        await client.downloadAndInstallUpdate(info.apk_url, info.apk_sha256);
        if (isDesktopBundle(info.install_kind)) {
          setApplying(true);
        } else {
          setInfo(null);
        }
      } catch (err) {
        setError(err instanceof Error ? err.message : String(err));
      } finally {
        setDownloading(false);
        setProgress(null);
      }
      return;
    }
    void client.openReleaseUrl(info.release_url).catch(() => {});
    setInfo(null);
  };

  return (
    <div
      className="gem-modal-backdrop"
      role="dialog"
      aria-modal="true"
      aria-label={t("updatesModalTitle")}
      onKeyDown={(e) => {
        if (e.key === "Escape") dismiss();
      }}
    >
      <div className="gem-modal ct-update-modal">
        <div className="gem-modal-header">
          <h2>{t("updatesModalTitle")}</h2>
          <button
            type="button"
            className="gem-icon-btn"
            onClick={dismiss}
            disabled={downloading}
            title={t("close")}
          >
            <X size={18} />
          </button>
        </div>

        <p className="gem-modal-text">
          {applying
            ? t("updatesApplying")
            : downloading
              ? formatProgressText(progress, info.apk_size_bytes, t)
              : t("updatesModalText", {
                  latest: info.latest_version ?? "",
                  pre: info.is_prerelease ? t("updatesPrerelease") : "",
                  current: info.current_version,
                  size: info.apk_size_bytes
                    ? t("updatesModalSize", { size: formatMb(info.apk_size_bytes, t) })
                    : "",
                })}
        </p>

        {downloading && (
          <div className="ct-update-progress-track">
            <div
              className="ct-update-progress-fill"
              style={{ width: `${progress?.percent ?? 5}%` }}
            />
          </div>
        )}

        <ReleaseNotes notes={info.release_notes} />

        {error && <div className="error-banner">{error}</div>}

        <div className="ct-update-modal-actions">
          <button
            type="button"
            className="btn-secondary"
            onClick={turnOff}
            disabled={downloading}
          >
            {t("updatesDoNotCheck")}
          </button>
          <button
            type="button"
            className="btn-secondary"
            onClick={dismiss}
            disabled={downloading}
          >
            {t("updatesLater")}
          </button>
          <button
            type="button"
            className="btn-primary"
            onClick={() => void downloadOrOpen()}
            disabled={downloading || applying}
          >
            {info.can_install && info.apk_url ? (
              <>
                <Download size={15} />
                <span>
                  {applying
                    ? t("updatesRestarting")
                    : downloading
                      ? t("updatesDownloading")
                      : isDesktopBundle(info.install_kind)
                        ? t("updatesUpdate")
                        : t("updatesDownload")}
                </span>
              </>
            ) : (
              <>
                <ExternalLink size={15} />
                <span>{t("openRelease")}</span>
              </>
            )}
          </button>
        </div>
      </div>
    </div>
  );
}
