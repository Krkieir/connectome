import { useEffect, useState } from "react";
import {
  ArrowLeft,
  Check,
  Cloud,
  ExternalLink,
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
import { useI18n, useTranslator } from "../i18n";
import { settingsDict } from "../i18n/locales/settings";
import { Select } from "./Select";
import "./cloud-sync.css";

function getIntervalOptions(t: ReturnType<typeof useTranslator<typeof settingsDict.ru>>): {
  value: number;
  label: string;
}[] {
  return [
    { value: 0, label: t("cloudIntervalManual") },
    { value: 15, label: t("cloudInterval15m") },
    { value: 30, label: t("cloudInterval30m") },
    { value: 60, label: t("cloudInterval1h") },
    { value: 180, label: t("cloudInterval3h") },
    { value: 360, label: t("cloudInterval6h") },
    { value: 720, label: t("cloudInterval12h") },
    { value: 1440, label: t("cloudInterval1d") },
  ];
}

function getPhaseLabels(t: ReturnType<typeof useTranslator<typeof settingsDict.ru>>): Record<
  string,
  string
> {
  return {
    listing_local: t("cloudPhaseListingLocal"),
    listing_remote: t("cloudPhaseListingRemote"),
    syncing: t("cloudPhaseSyncing"),
    folders: t("cloudPhaseFolders"),
    done: t("cloudPhaseDone"),
    error: t("cloudPhaseError"),
  };
}

export function CloudSyncSection({
  client,
  archiveReady,
}: {
  client: ApiClient;
  archiveReady: boolean;
}) {
  const { intlLocale } = useI18n();
  const t = useTranslator(settingsDict);
  const intervalOptions = getIntervalOptions(t);
  const phaseLabels = getPhaseLabels(t);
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

  // WebDAV / Nextcloud login form
  const [davUrl, setDavUrl] = useState("");
  const [davUser, setDavUser] = useState("");
  const [davPass, setDavPass] = useState("");
  const [davRoot, setDavRoot] = useState("/");

  // Seafile login form
  const [seafileUrl, setSeafileUrl] = useState("");
  const [seafileUser, setSeafileUser] = useState("");
  const [seafilePass, setSeafilePass] = useState("");
  const [seafileOtp, setSeafileOtp] = useState("");

  // OAuth PKCE form (Dropbox / Google Drive)
  const [oauthClientId, setOauthClientId] = useState("");
  const [oauthClientSecret, setOauthClientSecret] = useState("");
  const [oauthRedirectUri, setOauthRedirectUri] = useState("");
  const [oauthAuthUrl, setOauthAuthUrl] = useState<string | null>(null);
  const [oauthCode, setOauthCode] = useState("");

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
      setStatus(t("cloudFilenSignedIn"));
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleWebDavLogin = async (e: React.FormEvent, providerId: "webdav" | "nextcloud", label: string) => {
    e.preventDefault();
    setError(null);
    setStatus(null);
    setBusy(true);
    try {
      const snap = await client.webdavSignIn(providerId, davUrl, davUser, davPass, davRoot);
      setSnapshot(snap);
      setDavPass("");
      setStatus(t("cloudWebDavSignedIn", { name: label }));
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleSeafileLogin = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    setStatus(null);
    setBusy(true);
    try {
      const snap = await client.seafileSignIn(seafileUrl, seafileUser, seafilePass, seafileOtp);
      setSnapshot(snap);
      setSeafilePass("");
      setSeafileOtp("");
      setStatus(t("cloudSeafileSignedIn"));
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleOAuthStart = async (
    e: React.FormEvent,
    providerId: "dropbox" | "gdrive",
  ) => {
    e.preventDefault();
    setError(null);
    setStatus(null);
    setBusy(true);
    try {
      const res = await client.cloudOAuthStart(
        providerId,
        oauthClientId,
        oauthClientSecret || undefined,
        oauthRedirectUri || undefined,
      );
      setOauthAuthUrl(res.auth_url);
      setOauthCode("");
      window.open(res.auth_url, "_blank", "noopener,noreferrer");
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleOAuthComplete = async (
    e: React.FormEvent,
    providerId: "dropbox" | "gdrive",
    label: string,
  ) => {
    e.preventDefault();
    setError(null);
    setStatus(null);
    setBusy(true);
    try {
      const snap = await client.cloudOAuthComplete(providerId, oauthCode);
      setSnapshot(snap);
      setOauthAuthUrl(null);
      setOauthCode("");
      setOauthClientSecret("");
      setStatus(t("cloudOAuthSignedIn", { name: label }));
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
    setStatus(t("cloudFolderPicked", { path: pathLabel }));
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
        <p className="ct-cloud-meta">{t("cloudLoading")}</p>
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
        <h3>{t("cloudProviderTitle")}</h3>
        <p>{t("cloudProviderDesc")}</p>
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
                setOauthAuthUrl(null);
                setOauthCode("");
              }}
            >
              <span>{p.display_name}</span>
              <span className="ct-cloud-provider-sub">
                {p.coming_soon
                  ? t("comingSoon")
                  : p.account
                    ? t("cloudConnected")
                    : t("cloudNotConnected")}
              </span>
            </button>
          ))}
        </div>
      </section>

      {activeProvider?.id === "filen" && !activeProvider.account && (
        <section className="ct-setting">
          <h3>{t("cloudFilenSignInTitle")}</h3>
          <p>{t("cloudFilenSignInDesc")}</p>
          <form className="ct-cloud-form" onSubmit={(e) => void handleFilenLogin(e)}>
            <label className="ct-cloud-field">
              <span>{t("cloudFilenEmail")}</span>
              <input
                type="email"
                value={email}
                onChange={(e) => setEmail(e.target.value)}
                required
                autoComplete="username"
              />
            </label>
            <label className="ct-cloud-field">
              <span>{t("cloudFilenPassword")}</span>
              <input
                type="password"
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                required
                autoComplete="current-password"
              />
            </label>
            <label className="ct-cloud-field">
              <span>{t("cloudFilen2fa")}</span>
              <input
                type="text"
                inputMode="numeric"
                placeholder={t("cloudOptional")}
                value={twoFactor}
                onChange={(e) => setTwoFactor(e.target.value)}
              />
            </label>
            <div className="ct-cloud-actions">
              <button type="submit" className="btn-primary" disabled={busy}>
                {busy ? <Loader2 size={15} className="spin" /> : <Cloud size={15} />}
                <span>{t("cloudFilenSignInBtn")}</span>
              </button>
            </div>
          </form>
        </section>
      )}

      {(activeProvider?.id === "webdav" || activeProvider?.id === "nextcloud") &&
        !activeProvider.account && (
          <section className="ct-setting">
            <h3>{t("cloudWebDavSignInTitle", { name: activeProvider.display_name })}</h3>
            <p>{t("cloudWebDavSignInDesc")}</p>
            <form
              className="ct-cloud-form"
              onSubmit={(e) =>
                void handleWebDavLogin(
                  e,
                  activeProvider.id === "nextcloud" ? "nextcloud" : "webdav",
                  activeProvider.display_name,
                )
              }
            >
              <label className="ct-cloud-field">
                <span>{t("cloudWebDavUrl")}</span>
                <input
                  type="url"
                  placeholder={
                    activeProvider.id === "nextcloud"
                      ? "https://cloud.example.com"
                      : "https://dav.example.com/connectome"
                  }
                  value={davUrl}
                  onChange={(e) => setDavUrl(e.target.value)}
                  required
                />
              </label>
              <label className="ct-cloud-field">
                <span>{t("cloudWebDavUsername")}</span>
                <input
                  type="text"
                  value={davUser}
                  onChange={(e) => setDavUser(e.target.value)}
                  required
                  autoComplete="username"
                />
              </label>
              <label className="ct-cloud-field">
                <span>{t("cloudFilenPassword")}</span>
                <input
                  type="password"
                  value={davPass}
                  onChange={(e) => setDavPass(e.target.value)}
                  required
                  autoComplete="current-password"
                />
              </label>
              <label className="ct-cloud-field">
                <span>{t("cloudWebDavRootPath")}</span>
                <input
                  type="text"
                  placeholder="/"
                  value={davRoot}
                  onChange={(e) => setDavRoot(e.target.value)}
                />
              </label>
              <div className="ct-cloud-actions">
                <button type="submit" className="btn-primary" disabled={busy}>
                  {busy ? <Loader2 size={15} className="spin" /> : <Cloud size={15} />}
                  <span>{t("cloudWebDavSignInBtn", { name: activeProvider.display_name })}</span>
                </button>
              </div>
            </form>
          </section>
        )}

      {activeProvider?.id === "seafile" && !activeProvider.account && (
        <section className="ct-setting">
          <h3>{t("cloudWebDavSignInTitle", { name: activeProvider.display_name })}</h3>
          <p>{t("cloudSeafileSignInDesc")}</p>
          <form className="ct-cloud-form" onSubmit={(e) => void handleSeafileLogin(e)}>
            <label className="ct-cloud-field">
              <span>{t("cloudWebDavUrl")}</span>
              <input
                type="url"
                placeholder="https://seafile.example.com"
                value={seafileUrl}
                onChange={(e) => setSeafileUrl(e.target.value)}
                required
              />
            </label>
            <label className="ct-cloud-field">
              <span>{t("cloudSeafileUsername")}</span>
              <input
                type="text"
                value={seafileUser}
                onChange={(e) => setSeafileUser(e.target.value)}
                required
                autoComplete="username"
              />
            </label>
            <label className="ct-cloud-field">
              <span>{t("cloudFilenPassword")}</span>
              <input
                type="password"
                value={seafilePass}
                onChange={(e) => setSeafilePass(e.target.value)}
                required
                autoComplete="current-password"
              />
            </label>
            <label className="ct-cloud-field">
              <span>{t("cloudFilen2fa")}</span>
              <input
                type="text"
                inputMode="numeric"
                placeholder={t("cloudOptional")}
                value={seafileOtp}
                onChange={(e) => setSeafileOtp(e.target.value)}
              />
            </label>
            <div className="ct-cloud-actions">
              <button type="submit" className="btn-primary" disabled={busy}>
                {busy ? <Loader2 size={15} className="spin" /> : <Cloud size={15} />}
                <span>{t("cloudWebDavSignInBtn", { name: activeProvider.display_name })}</span>
              </button>
            </div>
          </form>
        </section>
      )}

      {(activeProvider?.id === "dropbox" || activeProvider?.id === "gdrive") &&
        !activeProvider.account && (
          <section className="ct-setting">
            <h3>{t("cloudWebDavSignInTitle", { name: activeProvider.display_name })}</h3>
            <p>
              {activeProvider.id === "dropbox"
                ? t("cloudDropboxOAuthDesc")
                : t("cloudGDriveOAuthDesc")}
            </p>
            <form
              className="ct-cloud-form"
              onSubmit={(e) =>
                void handleOAuthStart(
                  e,
                  activeProvider.id === "gdrive" ? "gdrive" : "dropbox",
                )
              }
            >
              <label className="ct-cloud-field">
                <span>{t("cloudOAuthClientId")}</span>
                <input
                  type="text"
                  placeholder={t("cloudOAuthClientIdPlaceholder")}
                  value={oauthClientId}
                  onChange={(e) => setOauthClientId(e.target.value)}
                  autoComplete="off"
                />
              </label>
              <label className="ct-cloud-field">
                <span>{t("cloudOAuthClientSecret")}</span>
                <input
                  type="password"
                  placeholder={t("cloudOptional")}
                  value={oauthClientSecret}
                  onChange={(e) => setOauthClientSecret(e.target.value)}
                  autoComplete="off"
                />
              </label>
              <label className="ct-cloud-field">
                <span>{t("cloudOAuthRedirectUri")}</span>
                <input
                  type="text"
                  placeholder={
                    activeProvider.id === "gdrive"
                      ? "http://127.0.0.1:53682/callback"
                      : t("cloudOptional")
                  }
                  value={oauthRedirectUri}
                  onChange={(e) => setOauthRedirectUri(e.target.value)}
                  autoComplete="off"
                />
              </label>
              <div className="ct-cloud-actions">
                <button type="submit" className="btn-primary" disabled={busy}>
                  {busy ? <Loader2 size={15} className="spin" /> : <ExternalLink size={15} />}
                  <span>{t("cloudOAuthStartBtn", { name: activeProvider.display_name })}</span>
                </button>
                {oauthAuthUrl && (
                  <a
                    href={oauthAuthUrl}
                    target="_blank"
                    rel="noopener noreferrer"
                    className="btn-secondary"
                  >
                    <ExternalLink size={14} />
                    <span>{t("cloudOAuthOpenLink")}</span>
                  </a>
                )}
              </div>
            </form>

            {oauthAuthUrl && (
              <form
                className="ct-cloud-form"
                style={{ marginTop: 12 }}
                onSubmit={(e) =>
                  void handleOAuthComplete(
                    e,
                    activeProvider.id === "gdrive" ? "gdrive" : "dropbox",
                    activeProvider.display_name,
                  )
                }
              >
                <label className="ct-cloud-field">
                  <span>{t("cloudOAuthCodeLabel")}</span>
                  <input
                    type="text"
                    placeholder={t("cloudOAuthCodePlaceholder")}
                    value={oauthCode}
                    onChange={(e) => setOauthCode(e.target.value)}
                    required
                    autoComplete="off"
                  />
                </label>
                <div className="ct-cloud-actions">
                  <button
                    type="submit"
                    className="btn-primary"
                    disabled={busy || !oauthCode.trim()}
                  >
                    {busy ? <Loader2 size={15} className="spin" /> : <Cloud size={15} />}
                    <span>{t("cloudOAuthCompleteBtn")}</span>
                  </button>
                </div>
              </form>
            )}
          </section>
        )}

      {activeProvider?.implemented && activeProvider.account && (
        <>
          <section className="ct-setting">
            <h3>{t("cloudAccountTitle", { name: activeProvider.display_name })}</h3>
            <div className="ct-cloud-account-row">
              <code>{activeProvider.account}</code>
              <button
                type="button"
                className="btn-secondary"
                disabled={busy || running}
                onClick={() => void handleSignOut(activeProvider.id)}
              >
                <LogOut size={15} />
                <span>{t("signOut")}</span>
              </button>
            </div>
          </section>

          <section className="ct-setting">
            <h3>{t("cloudFolderTitle")}</h3>
            <div className="path-box">
              <code>{activeFolder?.path || activeFolder?.id || t("cloudFolderNotSelected")}</code>
              <button
                type="button"
                className="btn-secondary"
                disabled={busy || running}
                onClick={() => void openBrowser(activeProvider)}
              >
                <Folder size={15} />
                <span>{activeFolder ? t("change") : t("chooseFolder")}</span>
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
                        <span>{t("cloudFolderUp")}</span>
                      </button>
                    )}
                    <button
                      type="button"
                      className="btn-primary"
                      disabled={
                        loadingFolders ||
                        busy ||
                        (activeProvider.id === "seafile" && stack.length <= 1)
                      }
                      title={
                        activeProvider.id === "seafile" && stack.length <= 1
                          ? t("cloudSeafilePickLibraryHint")
                          : undefined
                      }
                      onClick={() => void pickCurrentFolder()}
                    >
                      <Check size={14} />
                      <span>{t("cloudFolderPickThis")}</span>
                    </button>
                  </div>
                </div>

                <div className="ct-cloud-folder-list">
                  {loadingFolders ? (
                    <div className="ct-cloud-meta">{t("cloudFolderLoading")}</div>
                  ) : folders.length === 0 ? (
                    <div className="ct-cloud-meta">{t("cloudFolderEmpty")}</div>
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
                    placeholder={t("cloudFolderNewPlaceholder")}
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
                    <span>{t("create")}</span>
                  </button>
                </div>
              </div>
            )}
          </section>

          <section className="ct-setting ct-setting-row">
            <h3>{t("cloudDirection")}</h3>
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
              aria-label={t("cloudDirectionAria")}
            >
              <option value="both">{t("cloudDirBoth")}</option>
              <option value="up">{t("cloudDirUp")}</option>
              <option value="down">{t("cloudDirDown")}</option>
              <option value="off">{t("disabledNeutral")}</option>
            </Select>
          </section>

          <section className="ct-setting ct-setting-row">
            <h3>{t("cloudAutoSync")}</h3>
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
              aria-label={t("cloudAutoSyncAria")}
            >
              {intervalOptions.map((o) => (
                <option key={o.value} value={o.value}>
                  {o.label}
                </option>
              ))}
            </Select>
          </section>

          <section className="ct-setting">
            <label className="checkbox-inline">
              <input
                type="checkbox"
                checked={snapshot.config.sync_on_change ?? true}
                disabled={busy || running || snapshot.config.direction === "down" || snapshot.config.direction === "off"}
                onChange={(e) =>
                  void saveConfig({
                    ...snapshot.config,
                    provider: activeProvider.id,
                    sync_on_change: e.target.checked,
                  })
                }
              />
              <span>{t("cloudSyncOnChange")}</span>
            </label>
            <p className="ct-cloud-meta">{t("cloudSyncOnChangeDesc")}</p>
          </section>

          <section className="ct-setting">
            <div className="ct-cloud-actions">
              {running ? (
                <button type="button" className="btn-secondary" onClick={() => void handleCancel()}>
                  <Square size={14} />
                  <span>{t("stop")}</span>
                </button>
              ) : (
                <button
                  type="button"
                  className="btn-primary"
                  disabled={!canSync || busy}
                  onClick={() => void handleSyncNow()}
                >
                  <RefreshCw size={15} />
                  <span>{t("cloudSyncNow")}</span>
                </button>
              )}
              {snapshot.status.recent_log.length > 0 && (
                <button
                  type="button"
                  className="ct-text-btn"
                  onClick={() => setShowLog((v) => !v)}
                >
                  {showLog ? t("cloudHideLog") : t("cloudShowLog")}
                </button>
              )}
            </div>

            {!archiveReady && (
              <p className="ct-cloud-meta">{t("cloudNeedArchive")}</p>
            )}

            {running && progress && (
              <div className="ct-cloud-progress">
                <div className="ct-cloud-meta">
                  {phaseLabels[progress.phase] ?? progress.phase}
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
                {t("cloudLastSync", {
                  time: new Date(snapshot.status.last_sync_ms).toLocaleString(intlLocale),
                })}
                {lastSummary
                  ? ` — ↑${lastSummary.uploaded} ↓${lastSummary.downloaded} ⇄${lastSummary.merged} !${lastSummary.conflicts} 🗑${lastSummary.deleted}` +
                    (lastSummary.errors.length > 0
                      ? t("cloudLastSyncErrors", { count: lastSummary.errors.length })
                      : "")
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
