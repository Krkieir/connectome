import { useEffect, useState } from "react";
import { ChevronDown, ChevronUp, Download, ExternalLink, RefreshCw, X } from "lucide-react";
import type { ApiClient } from "../api/client";
import type { AppUpdateInfo, AppUpdateProgress } from "../api/types";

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

function formatMb(bytes: number): string {
  return `${(bytes / (1024 * 1024)).toFixed(1)} МБ`;
}

function formatProgressText(p: AppUpdateProgress | null, totalHint: number | null): string {
  if (!p) return "Подготовка загрузки…";
  const total = p.total_bytes ?? totalHint;
  if (p.percent !== null) {
    return total
      ? `Загрузка: ${p.percent}% (${formatMb(p.downloaded_bytes)} / ${formatMb(total)})`
      : `Загрузка: ${p.percent}%`;
  }
  return `Загрузка: ${formatMb(p.downloaded_bytes)}`;
}

function ReleaseNotes({ notes }: { notes: string }) {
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
        <span>Что нового</span>
        {open ? <ChevronUp size={16} /> : <ChevronDown size={16} />}
      </button>
      {open && <pre className="ct-update-notes-body">{notes}</pre>}
    </div>
  );
}

export function AppUpdateSection({ client }: { client: ApiClient }) {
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
      if (info.install_kind === "windows_zip") {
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
      <h3>Обновления</h3>
      <p>
        Установленная версия: <code>{currentVersion}</code>. Проверка идёт через релизы GitHub.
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
        <span>Проверять обновления при запуске</span>
      </label>

      <div className="ct-update-actions">
        <button
          type="button"
          className="btn-secondary"
          onClick={() => void checkNow()}
          disabled={checking || downloading}
        >
          <RefreshCw size={15} className={checking ? "spin" : ""} />
          <span>{checking ? "Проверка…" : "Проверить обновления"}</span>
        </button>
      </div>

      {info && !info.supported && (
        <div className="status-banner">Проверка обновлений доступна только в приложении.</div>
      )}

      {info && info.supported && !info.update_available && (
        <div className="status-banner">
          У вас актуальная версия ({info.current_version}).
        </div>
      )}

      {info && info.supported && info.update_available && (
        <div className="ct-update-card">
          <div className="ct-update-card-title">
            Доступна версия <strong>{info.latest_version}</strong>
            {info.is_prerelease ? " (пререлиз)" : ""}
            {info.apk_size_bytes ? ` · ${formatMb(info.apk_size_bytes)}` : ""}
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
              <span>{formatProgressText(progress, info.apk_size_bytes)}</span>
            </div>
          )}

          {applying && (
            <div className="status-banner">
              Применение обновления и перезапуск приложения…
            </div>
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
                    ? "Загрузка…"
                    : info.install_kind === "windows_zip"
                      ? "Скачать и обновить"
                      : "Скачать и установить"}
                </span>
              </button>
            )}
            <button type="button" className="btn-secondary" onClick={openRelease}>
              <ExternalLink size={15} />
              <span>Открыть релиз</span>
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
        if (info.install_kind === "windows_zip") {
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
      aria-label="Доступно обновление"
      onKeyDown={(e) => {
        if (e.key === "Escape") dismiss();
      }}
    >
      <div className="gem-modal ct-update-modal">
        <div className="gem-modal-header">
          <h2>Доступно обновление</h2>
          <button
            type="button"
            className="gem-icon-btn"
            onClick={dismiss}
            disabled={downloading}
            title="Закрыть"
          >
            <X size={18} />
          </button>
        </div>

        <p className="gem-modal-text">
          {applying
            ? "Применение обновления и перезапуск приложения…"
            : downloading
              ? formatProgressText(progress, info.apk_size_bytes)
              : `Вышла версия ${info.latest_version ?? ""}${info.is_prerelease ? " (пререлиз)" : ""}. Установлена ${info.current_version}.${info.apk_size_bytes ? ` Размер: ${formatMb(info.apk_size_bytes)}.` : ""}`}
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
            Не проверять
          </button>
          <button
            type="button"
            className="btn-secondary"
            onClick={dismiss}
            disabled={downloading}
          >
            Позже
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
                    ? "Перезапуск…"
                    : downloading
                      ? "Загрузка…"
                      : info.install_kind === "windows_zip"
                        ? "Обновить"
                        : "Скачать"}
                </span>
              </>
            ) : (
              <>
                <ExternalLink size={15} />
                <span>Открыть релиз</span>
              </>
            )}
          </button>
        </div>
      </div>
    </div>
  );
}
