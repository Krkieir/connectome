import { useEffect, useState } from "react";
import {
  ArrowLeft,
  Check,
  Cloud,
  Folder,
  FolderPlus,
  Loader2,
  LogOut,
  RefreshCw,
  Square,
} from "lucide-react";
import type { ApiClient } from "../api/client";
import type {
  CloudProviderInfo,
  CloudSyncConfig,
  CloudSyncDirection,
  CloudSyncProgress,
  CloudSyncSnapshot,
  RemoteCloudFolder,
} from "../api/types";
import { Select } from "./Select";
import "./cloud-sync.css";

const INTERVAL_OPTIONS: { value: number; label: string }[] = [
  { value: 0, label: "Только вручную" },
  { value: 15, label: "Каждые 15 минут" },
  { value: 30, label: "Каждые 30 минут" },
  { value: 60, label: "Каждый час" },
  { value: 180, label: "Каждые 3 часа" },
  { value: 360, label: "Каждые 6 часов" },
  { value: 720, label: "Каждые 12 часов" },
  { value: 1440, label: "Раз в день" },
];

const PHASE_LABELS: Record<string, string> = {
  listing_local: "Чтение локального архива…",
  listing_remote: "Чтение папки в облаке…",
  syncing: "Синхронизация файлов…",
  folders: "Обновление папок…",
  done: "Готово",
  error: "Ошибка синхронизации",
};

export function CloudSyncSection({
  client,
  archiveReady,
}: {
  client: ApiClient;
  archiveReady: boolean;
}) {
  const [snapshot, setSnapshot] = useState<CloudSyncSnapshot | null>(null);
  const [progress, setProgress] = useState<CloudSyncProgress | null>(null);
  const [selectedProvider, setSelectedProvider] = useState<string>("filen");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [status, setStatus] = useState<string | null>(null);

  // Filen login form
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [twoFactor, setTwoFactor] = useState("");

  // Folder browser
  const [browsing, setBrowsing] = useState(false);
  const [stack, setStack] = useState<{ id: string; name: string }[]>([]);
  const [folders, setFolders] = useState<RemoteCloudFolder[]>([]);
  const [loadingFolders, setLoadingFolders] = useState(false);
  const [newFolderName, setNewFolderName] = useState("");
  const [showLog, setShowLog] = useState(false);

  const loadSnapshot = async () => {
    try {
      const snap = await client.getCloudSyncSnapshot();
      setSnapshot(snap);
      setProgress(snap.progress);
      if (snap.config.provider !== "none") {
        setSelectedProvider(snap.config.provider);
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  useEffect(() => {
    void loadSnapshot();
    let unlisten: (() => void) | undefined;
    void client.onCloudSyncProgress((p) => {
      setProgress(p);
      if (p.phase === "done" || p.phase === "error") {
        void loadSnapshot();
      }
    }).then((fn) => {
      unlisten = fn;
    });
    return () => {
      unlisten?.();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [client]);

  const activeProvider: CloudProviderInfo | undefined = snapshot?.providers.find(
    (p) => p.id === selectedProvider,
  );

  const saveConfig = async (next: CloudSyncConfig) => {
    setError(null);
    setBusy(true);
    try {
      const snap = await client.saveCloudSyncConfig(next);
      setSnapshot(snap);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleFilenLogin = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    setStatus(null);
    setBusy(true);
    try {
      const snap = await client.filenSignIn(email, password, twoFactor);
      setSnapshot(snap);
      setPassword("");
      setTwoFactor("");
      setStatus("Вход в Filen выполнен. Выберите папку для архива.");
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleSignOut = async (providerId: string) => {
    setError(null);
    setStatus(null);
    setBusy(true);
    try {
      const snap = await client.cloudSignOut(providerId);
      setSnapshot(snap);
      setBrowsing(false);
      setStack([]);
      setFolders([]);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const loadRemoteFolders = async (providerId: string, parentId: string) => {
    setError(null);
    setLoadingFolders(true);
    try {
      const list = await client.cloudListFolders(providerId, parentId);
      setFolders(list);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setLoadingFolders(false);
    }
  };

  const openBrowser = async (provider: CloudProviderInfo) => {
    if (!provider.root_folder_id) return;
    setBrowsing(true);
    const root = { id: provider.root_folder_id, name: provider.display_name };
    setStack([root]);
    await loadRemoteFolders(provider.id, root.id);
  };

  const enterFolder = async (folder: RemoteCloudFolder) => {
    if (!activeProvider) return;
    setStack((prev) => [...prev, folder]);
    await loadRemoteFolders(activeProvider.id, folder.id);
  };

  const goUp = async () => {
    if (!activeProvider || stack.length <= 1) return;
    const next = stack.slice(0, -1);
    setStack(next);
    await loadRemoteFolders(activeProvider.id, next[next.length - 1].id);
  };

  const createFolder = async () => {
    if (!activeProvider || stack.length === 0 || !newFolderName.trim()) return;
    setError(null);
    setLoadingFolders(true);
    try {
      const parentId = stack[stack.length - 1].id;
      await client.cloudCreateFolder(activeProvider.id, parentId, newFolderName.trim());
      setNewFolderName("");
      await loadRemoteFolders(activeProvider.id, parentId);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
      setLoadingFolders(false);
    }
  };

  const pickCurrentFolder = async () => {
    if (!snapshot || !activeProvider || stack.length === 0) return;
    const current = stack[stack.length - 1];
    const pathLabel = stack.map((s) => s.name).join(" / ");
    await saveConfig({
      ...snapshot.config,
      provider: activeProvider.id,
      folders: {
        ...snapshot.config.folders,
        [activeProvider.id]: { id: current.id, path: pathLabel },
      },
    });
    setBrowsing(false);
    setStatus(`Выбрана папка «${pathLabel}».`);
  };

  const handleSyncNow = async () => {
    setError(null);
    setStatus(null);
    setBusy(true);
    try {
      const res = await client.cloudSyncNow();
      setSnapshot(res.snapshot);
      setProgress(res.snapshot.progress ?? { phase: "listing_local", done: 0, total: 0, current_path: null });
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleCancel = async () => {
    try {
      const snap = await client.cloudCancelSync();
      setSnapshot(snap);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  if (!snapshot) {
    return (
      <div className="ct-setting">
        <p className="ct-cloud-meta">Загрузка настроек облачной синхронизации…</p>
      </div>
    );
  }

  const running = snapshot.running || (progress != null && progress.phase !== "done" && progress.phase !== "error");
  const canSync =
    archiveReady &&
    Boolean(activeProvider?.implemented && activeProvider.account && snapshot.config.folders[activeProvider.id]?.id) &&
    snapshot.config.direction !== "off";
  const pct = progress && progress.total > 0 ? Math.min(100, Math.round((progress.done / progress.total) * 100)) : 0;
  const lastSummary = snapshot.status.last_summary;
  const activeFolder = activeProvider ? snapshot.config.folders[activeProvider.id] : undefined;

  return (
    <>
      <section className="ct-setting">
        <h3>Провайдер облака</h3>
        <p>
          Архив синхронизируется по baseline с автоматическим объединением JSON-файлов (аннотации,
          новые сообщения чатов, проекты, паспорта). Локальный кэш и токены не отправляются.
        </p>
        <div className="ct-cloud-providers">
          {snapshot.providers.map((p) => (
            <button
              key={p.id}
              type="button"
              className={`ct-cloud-provider ${selectedProvider === p.id ? "active" : ""}`}
              disabled={p.coming_soon}
              onClick={() => {
                setSelectedProvider(p.id);
                setBrowsing(false);
                setError(null);
              }}
            >
              <span>{p.display_name}</span>
              <span className="ct-cloud-provider-sub">
                {p.coming_soon ? "Скоро" : p.account ? "Подключено" : "Не подключено"}
              </span>
            </button>
          ))}
        </div>
      </section>

      {activeProvider?.id === "filen" && !activeProvider.account && (
        <section className="ct-setting">
          <h3>Вход в Filen</h3>
          <p>
            Шифрование выполняется локально (AES-256-GCM, auth v2/v3). Сессия сохраняется только в
            локальном кэше приложения.
          </p>
          <form className="ct-cloud-form" onSubmit={(e) => void handleFilenLogin(e)}>
            <label className="ct-cloud-field">
              <span>Email</span>
              <input
                type="email"
                value={email}
                onChange={(e) => setEmail(e.target.value)}
                required
                autoComplete="username"
              />
            </label>
            <label className="ct-cloud-field">
              <span>Пароль</span>
              <input
                type="password"
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                required
                autoComplete="current-password"
              />
            </label>
            <label className="ct-cloud-field">
              <span>Код 2FA (если включена)</span>
              <input
                type="text"
                inputMode="numeric"
                placeholder="Необязательно"
                value={twoFactor}
                onChange={(e) => setTwoFactor(e.target.value)}
              />
            </label>
            <div className="ct-cloud-actions">
              <button type="submit" className="btn-primary" disabled={busy}>
                {busy ? <Loader2 size={15} className="spin" /> : <Cloud size={15} />}
                <span>Войти в Filen</span>
              </button>
            </div>
          </form>
        </section>
      )}

      {activeProvider?.implemented && activeProvider.account && (
        <>
          <section className="ct-setting">
            <h3>Аккаунт {activeProvider.display_name}</h3>
            <div className="ct-cloud-account-row">
              <code>{activeProvider.account}</code>
              <button
                type="button"
                className="btn-secondary"
                disabled={busy || running}
                onClick={() => void handleSignOut(activeProvider.id)}
              >
                <LogOut size={15} />
                <span>Выйти</span>
              </button>
            </div>
          </section>

          <section className="ct-setting">
            <h3>Папка в облаке</h3>
            <div className="path-box">
              <code>{activeFolder?.path || activeFolder?.id || "Не выбрана"}</code>
              <button
                type="button"
                className="btn-secondary"
                disabled={busy || running}
                onClick={() => void openBrowser(activeProvider)}
              >
                <Folder size={15} />
                <span>{activeFolder ? "Сменить" : "Выбрать папку"}</span>
              </button>
            </div>

            {browsing && (
              <div className="ct-cloud-browser">
                <div className="ct-cloud-crumb">
                  <span>{stack.map((s) => s.name).join(" / ")}</span>
                  <div className="ct-cloud-actions">
                    {stack.length > 1 && (
                      <button
                        type="button"
                        className="btn-secondary"
                        disabled={loadingFolders}
                        onClick={() => void goUp()}
                      >
                        <ArrowLeft size={14} />
                        <span>Вверх</span>
                      </button>
                    )}
                    <button
                      type="button"
                      className="btn-primary"
                      disabled={loadingFolders || busy}
                      onClick={() => void pickCurrentFolder()}
                    >
                      <Check size={14} />
                      <span>Выбрать эту</span>
                    </button>
                  </div>
                </div>

                <div className="ct-cloud-folder-list">
                  {loadingFolders ? (
                    <div className="ct-cloud-meta">Загрузка папок…</div>
                  ) : folders.length === 0 ? (
                    <div className="ct-cloud-meta">Вложенных папок нет</div>
                  ) : (
                    folders.map((f) => (
                      <button
                        key={f.id}
                        type="button"
                        className="ct-cloud-folder-item"
                        onClick={() => void enterFolder(f)}
                      >
                        <Folder size={15} />
                        <span>{f.name}</span>
                      </button>
                    ))
                  )}
                </div>

                <div className="ct-cloud-new-folder">
                  <input
                    type="text"
                    placeholder="Новая папка…"
                    value={newFolderName}
                    onChange={(e) => setNewFolderName(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") {
                        e.preventDefault();
                        void createFolder();
                      }
                    }}
                  />
                  <button
                    type="button"
                    className="btn-secondary"
                    disabled={loadingFolders || !newFolderName.trim()}
                    onClick={() => void createFolder()}
                  >
                    <FolderPlus size={14} />
                    <span>Создать</span>
                  </button>
                </div>
              </div>
            )}
          </section>

          <section className="ct-setting ct-setting-row">
            <h3>Направление</h3>
            <Select
              value={snapshot.config.direction}
              disabled={busy || running}
              onChange={(val) =>
                void saveConfig({
                  ...snapshot.config,
                  provider: activeProvider.id,
                  direction: val as CloudSyncDirection,
                })
              }
              aria-label="Направление синхронизации"
            >
              <option value="both">В обе стороны</option>
              <option value="up">Только отправка в облако</option>
              <option value="down">Только загрузка из облака</option>
              <option value="off">Выключено</option>
            </Select>
          </section>

          <section className="ct-setting ct-setting-row">
            <h3>Автосинхронизация</h3>
            <Select
              value={snapshot.config.interval_minutes}
              disabled={busy || running}
              onChange={(val) =>
                void saveConfig({
                  ...snapshot.config,
                  provider: activeProvider.id,
                  interval_minutes: Number(val),
                })
              }
              aria-label="Интервал автосинхронизации"
            >
              {INTERVAL_OPTIONS.map((o) => (
                <option key={o.value} value={o.value}>
                  {o.label}
                </option>
              ))}
            </Select>
          </section>

          <section className="ct-setting">
            <div className="ct-cloud-actions">
              {running ? (
                <button type="button" className="btn-secondary" onClick={() => void handleCancel()}>
                  <Square size={14} />
                  <span>Остановить</span>
                </button>
              ) : (
                <button
                  type="button"
                  className="btn-primary"
                  disabled={!canSync || busy}
                  onClick={() => void handleSyncNow()}
                >
                  <RefreshCw size={15} />
                  <span>Синхронизировать сейчас</span>
                </button>
              )}
              {snapshot.status.recent_log.length > 0 && (
                <button
                  type="button"
                  className="ct-text-btn"
                  onClick={() => setShowLog((v) => !v)}
                >
                  {showLog ? "Скрыть журнал" : "Показать журнал"}
                </button>
              )}
            </div>

            {!archiveReady && (
              <p className="ct-cloud-meta">Сначала выберите локальную папку архива во вкладке «Общие».</p>
            )}

            {running && progress && (
              <div className="ct-cloud-progress">
                <div className="ct-cloud-meta">
                  {PHASE_LABELS[progress.phase] ?? progress.phase}
                  {progress.total > 0 ? ` (${progress.done}/${progress.total})` : ""}
                </div>
                <div className="ct-cloud-progress-bar">
                  <div className="ct-cloud-progress-fill" style={{ width: `${pct}%` }} />
                </div>
                {progress.current_path && <div className="ct-cloud-meta">{progress.current_path}</div>}
              </div>
            )}

            {!running && snapshot.status.last_sync_ms && (
              <div className="ct-cloud-meta">
                Последняя синхронизация: {new Date(snapshot.status.last_sync_ms).toLocaleString()}
                {lastSummary
                  ? ` — ↑${lastSummary.uploaded} ↓${lastSummary.downloaded} ⇄${lastSummary.merged} !${lastSummary.conflicts} 🗑${lastSummary.deleted}` +
                    (lastSummary.errors.length > 0 ? ` (ошибок: ${lastSummary.errors.length})` : "")
                  : ""}
              </div>
            )}

            {!running && snapshot.status.last_error && (
              <div className="error-banner">{snapshot.status.last_error}</div>
            )}

            {snapshot.status.conflicts.length > 0 && (
              <div className="ct-cloud-meta">
                {snapshot.status.conflicts.slice(-5).map((c, idx) => (
                  <div key={`${c.path}-${idx}`}>
                    {c.merged ? "⇄" : "!"} <strong>{c.path}</strong>: {c.message}
                  </div>
                ))}
              </div>
            )}

            {showLog && snapshot.status.recent_log.length > 0 && (
              <div className="ct-cloud-log">{snapshot.status.recent_log.join("\n")}</div>
            )}
          </section>
        </>
      )}

      {status && <div className="status-banner">{status}</div>}
      {error && <div className="error-banner">{error}</div>}
    </>
  );
}
