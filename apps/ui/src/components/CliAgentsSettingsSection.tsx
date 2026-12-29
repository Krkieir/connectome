import { useState } from "react";
import {
  Check,
  ChevronDown,
  Download,
  Loader2,
  LogIn,
  LogOut,
  Plus,
  RefreshCw,
  Trash2,
} from "lucide-react";
import type { ApiClient } from "../api/client";
import type {
  CliAccountProfile,
  CliAccountStatus,
  CliAgentId,
  CliAgentStatus,
  CliAgentsConfig,
  CliAgentsView,
} from "../api/types";
import { useTranslator } from "../i18n";
import { settingsDict } from "../i18n/locales/settings";
import { Select } from "./Select";

type Translator = ReturnType<typeof useTranslator<typeof settingsDict.ru>>;

function errorText(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

function makeAccountId(): string {
  return `acc_${Date.now().toString(36)}`;
}

function statusSummary(agent: CliAgentStatus, t: Translator): string {
  if (!agent.installed) return t("cliNotInstalled");
  const active = agent.accounts?.find((a) => a.active);
  const accPart =
    active && !active.is_default ? `${active.label} · ` : "";
  if (agent.id === "opencode") {
    if (active?.logged_in) {
      return `${accPart}${
        active.identity
          ? t("cliConnectedWithIdentity", { identity: active.identity })
          : t("connected")
      }`;
    }
    return `${accPart}${t("cliFreeModelsNoLogin")}`;
  }
  if (!agent.logged_in) return `${accPart}${t("cliNeedLogin")}`;
  return `${accPart}${agent.identity ? agent.identity : t("connected")}`;
}

export function CliAgentsSettingsSection({
  client,
  cliConfig,
  cliView,
  onRefreshCli,
  onSaveCliPatch,
}: {
  client: ApiClient;
  cliConfig: CliAgentsConfig;
  cliView: CliAgentsView | null;
  onRefreshCli: () => Promise<void>;
  onSaveCliPatch: (patch: Partial<CliAgentsConfig>) => Promise<void>;
}) {
  const t = useTranslator(settingsDict);
  const [openId, setOpenId] = useState<CliAgentId | null>(null);
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [newLabels, setNewLabels] = useState<Partial<Record<CliAgentId, string>>>({});
  const [modelDrafts, setModelDrafts] = useState<Partial<Record<CliAgentId, string>>>({});

  const run = async (key: string, action: () => Promise<void>) => {
    setBusyKey(key);
    setError(null);
    setNotice(null);
    try {
      await action();
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusyKey(null);
    }
  };

  const handleRefresh = () =>
    run("refresh", async () => {
      await onRefreshCli();
    });

  const handleSelectModel = (agentId: CliAgentId, model: string) =>
    run(`model:${agentId}`, async () => {
      const trimmed = model.trim();
      const nextModels = { ...(cliConfig.default_models ?? {}) };
      if (!trimmed) {
        delete nextModels[agentId];
      } else {
        nextModels[agentId] = trimmed;
      }
      await onSaveCliPatch({ default_models: nextModels });
      setModelDrafts((prev) => ({ ...prev, [agentId]: "" }));
      setNotice(
        trimmed
          ? t("cliModelUpdated", { model: trimmed })
          : t("cliModelReset"),
      );
    });

  const handleSelectAccount = (agentId: CliAgentId, accountId: string) =>
    run(`select:${agentId}`, async () => {
      const nextActive = { ...(cliConfig.active_accounts ?? {}) };
      if (!accountId) {
        delete nextActive[agentId];
      } else {
        nextActive[agentId] = accountId;
      }
      await onSaveCliPatch({ active_accounts: nextActive });
      await onRefreshCli();
    });

  const handleAddAccount = (agent: CliAgentStatus) => {
    const rawLabel = (newLabels[agent.id] ?? "").trim();
    const label = rawLabel || t("cliDefaultAccountLabel", { index: agent.accounts?.length ?? 1 });
    const id = makeAccountId();
    return run(`add:${agent.id}`, async () => {
      const existing = cliConfig.accounts?.[agent.id] ?? [];
      const nextProfile: CliAccountProfile = { id, label };
      const nextAccounts = {
        ...(cliConfig.accounts ?? {}),
        [agent.id]: [...existing, nextProfile],
      };
      const nextActive = {
        ...(cliConfig.active_accounts ?? {}),
        [agent.id]: id,
      };
      await onSaveCliPatch({ accounts: nextAccounts, active_accounts: nextActive });
      setNewLabels((prev) => ({ ...prev, [agent.id]: "" }));
      await onRefreshCli();
      setNotice(t("cliAccountAdded", { label }));
    });
  };

  const handleRemoveAccount = (agentId: CliAgentId, account: CliAccountStatus) => {
    if (!account.id) return;
    const accId = account.id;
    return run(`remove:${agentId}:${accId}`, async () => {
      const existing = cliConfig.accounts?.[agentId] ?? [];
      const remaining = existing.filter((a) => a.id !== accId);
      const nextAccounts = { ...(cliConfig.accounts ?? {}) };
      if (remaining.length > 0) {
        nextAccounts[agentId] = remaining;
      } else {
        delete nextAccounts[agentId];
      }
      const nextActive = { ...(cliConfig.active_accounts ?? {}) };
      if (nextActive[agentId] === accId) {
        delete nextActive[agentId];
      }
      await onSaveCliPatch({ accounts: nextAccounts, active_accounts: nextActive });
      if (cliView?.can_manage) {
        await client.removeCliAccountData(agentId, accId);
      }
      await onRefreshCli();
      setNotice(t("cliAccountRemoved", { label: account.label }));
    });
  };

  const agents = cliView?.agents ?? [];

  return (
    <section className="ct-setting">
      <div className="ct-setting-head">
        <h3>{t("cliSectionTitle")}</h3>
        <button
          type="button"
          className="btn-secondary"
          disabled={busyKey !== null}
          onClick={() => void handleRefresh()}
        >
          <RefreshCw size={14} className={busyKey === "refresh" ? "spin" : ""} />
          <span>{t("check")}</span>
        </button>
      </div>
      <p>{t("cliSectionDesc")}</p>

      {error && <div className="error-banner">{error}</div>}
      {notice && <div className="status-banner">{notice}</div>}

      {!cliView ? (
        <p>{t("cliStatusUnavailable")}</p>
      ) : (
        <div className="ct-source-list ct-provider-list">
          {agents.map((agent) => {
            const open = openId === agent.id;
            const summary = statusSummary(agent, t);
            const accounts = agent.accounts ?? [];
            const activeValue = agent.active_account_id ?? "";
            const canManage = cliView.can_manage;
            const labelDraft = newLabels[agent.id] ?? "";

            return (
              <div key={agent.id} className={`ct-source ${open ? "open" : ""}`}>
                <button
                  type="button"
                  className="ct-provider-head"
                  aria-expanded={open}
                  onClick={() => setOpenId(open ? null : agent.id)}
                >
                  <div className="ct-cli-head-meta">
                    <span className="ct-cli-head-title">
                      <span
                        className={`ct-cli-dot ${
                          !agent.installed
                            ? "is-missing"
                            : agent.logged_in
                              ? "is-ok"
                              : "is-warn"
                        }`}
                        aria-hidden="true"
                      />
                      <strong>{agent.label}</strong>
                      {agent.version && <small className="ct-cli-version">{agent.version}</small>}
                    </span>
                    <small className="ct-cli-summary">{summary}</small>
                  </div>
                  <ChevronDown size={16} aria-hidden="true" />
                </button>

                {open && (
                  <div className="ct-provider-body">
                    {!agent.installed ? (
                      <div className="ct-cli-install-box">
                        <p>
                          {agent.id === "antigravity"
                            ? t("cliAntigravityMissing")
                            : t("cliOtherMissing", { label: agent.label })}
                        </p>
                        {!cliView.can_install ? (
                          <code className="ct-cli-cmd">{agent.install_command}</code>
                        ) : (
                          <div className="ct-setting-actions">
                            <button
                              type="button"
                              className="btn-secondary"
                              disabled={busyKey !== null}
                              onClick={() =>
                                void run(`install:${agent.id}`, async () => {
                                  await client.installCliAgent(agent.id);
                                  await onRefreshCli();
                                  setNotice(t("cliInstalledNotice", { label: agent.label }));
                                })
                              }
                            >
                              {busyKey === `install:${agent.id}` ? (
                                <Loader2 size={14} className="spin" />
                              ) : (
                                <Download size={14} />
                              )}
                              <span>{t("install")}</span>
                            </button>
                          </div>
                        )}
                      </div>
                    ) : (
                      <>
                        {(() => {
                          const savedModel = cliConfig.default_models?.[agent.id] ?? "";
                          const draftModel = modelDrafts[agent.id] ?? "";
                          const modelOptions =
                            savedModel && !agent.models.includes(savedModel)
                              ? [savedModel, ...agent.models]
                              : agent.models;
                          return (
                            <>
                              <label className="ct-setting-row">
                                <span>
                                  {t("cliDefaultModel")}
                                  <small>
                                    {agent.models.length > 0
                                      ? t("cliModelsFound", { count: agent.models.length })
                                      : t("cliModelsManualHint")}
                                  </small>
                                </span>
                                <Select
                                  className="gem-input"
                                  aria-label={t("cliModelAria", { label: agent.label })}
                                  value={savedModel}
                                  disabled={busyKey !== null}
                                  onChange={(value) => void handleSelectModel(agent.id, value)}
                                >
                                  <option value="">{t("cliModelDefaultOption")}</option>
                                  {modelOptions.map((m) => (
                                    <option key={m} value={m}>
                                      {m}
                                    </option>
                                  ))}
                                </Select>
                              </label>
                              <div className="ct-model-add">
                                <input
                                  className="gem-input"
                                  placeholder={t("cliModelDraftPlaceholder")}
                                  maxLength={100}
                                  value={draftModel}
                                  onChange={(e) =>
                                    setModelDrafts((prev) => ({
                                      ...prev,
                                      [agent.id]: e.target.value,
                                    }))
                                  }
                                  onKeyDown={(e) => {
                                    if (e.key === "Enter" && draftModel.trim()) {
                                      e.preventDefault();
                                      void handleSelectModel(agent.id, draftModel);
                                    }
                                  }}
                                />
                                <button
                                  type="button"
                                  className="btn-secondary"
                                  disabled={busyKey !== null || !draftModel.trim()}
                                  onClick={() => void handleSelectModel(agent.id, draftModel)}
                                >
                                  <span>{t("cliSetModel")}</span>
                                </button>
                              </div>
                            </>
                          );
                        })()}

                        {agent.supports_multi_account && (
                          <label className="ct-setting-row">
                            <span>
                              {t("cliActiveAccount")}
                              <small>{t("cliActiveAccountDesc")}</small>
                            </span>
                            <Select
                              className="gem-input"
                              aria-label={t("cliActiveAccountAria", { label: agent.label })}
                              value={activeValue}
                              disabled={busyKey !== null}
                              onChange={(value) => void handleSelectAccount(agent.id, value)}
                            >
                              {accounts.map((acc) => (
                                <option key={acc.id ?? "default"} value={acc.id ?? ""}>
                                  {acc.label}
                                  {acc.identity
                                    ? ` (${acc.identity})`
                                    : acc.logged_in
                                      ? ""
                                      : t("cliNeedLoginSuffix")}
                                </option>
                              ))}
                            </Select>
                          </label>
                        )}

                        <div className="ct-cli-accounts">
                          {accounts.map((acc) => {
                            const key = `${agent.id}:${acc.id ?? "default"}`;
                            const isLoginBusy = busyKey === `login:${key}`;
                            const isLogoutBusy = busyKey === `logout:${key}`;
                            const isRemoveBusy = busyKey === `remove:${key}`;
                            const accState = acc.logged_in
                              ? acc.identity
                                ? t("cliConnectedDotIdentity", { identity: acc.identity })
                                : t("connected")
                              : agent.id === "opencode"
                                ? t("cliFreeModelsNoLogin")
                                : t("cliNeedLogin");

                            return (
                              <div key={key} className="ct-cli-account-row">
                                <div className="ct-cli-account-info">
                                  <div className="ct-cli-account-title">
                                    <strong>{acc.label}</strong>
                                    {acc.active && (
                                      <span className="ct-cli-pill is-active">
                                        <Check size={12} aria-hidden="true" />
                                        {t("cliActiveBadge")}
                                      </span>
                                    )}
                                  </div>
                                  <small>{accState}</small>
                                  {!canManage && (
                                    <code className="ct-cli-cmd">{acc.login_command}</code>
                                  )}
                                </div>

                                {canManage && (
                                  <div className="ct-cli-account-actions">
                                    {!acc.active && agent.supports_multi_account && (
                                      <button
                                        type="button"
                                        className="btn-secondary"
                                        disabled={busyKey !== null}
                                        onClick={() =>
                                          void handleSelectAccount(agent.id, acc.id ?? "")
                                        }
                                      >
                                        <span>{t("select")}</span>
                                      </button>
                                    )}
                                    <button
                                      type="button"
                                      className="btn-secondary"
                                      disabled={busyKey !== null}
                                      onClick={() =>
                                        void run(`login:${key}`, async () => {
                                          await client.loginCliAgent(agent.id, acc.id);
                                          setNotice(
                                            t("cliLoginOpened", {
                                              label: agent.label,
                                              account: acc.label,
                                            }),
                                          );
                                        })
                                      }
                                    >
                                      {isLoginBusy ? (
                                        <Loader2 size={14} className="spin" />
                                      ) : (
                                        <LogIn size={14} />
                                      )}
                                      <span>
                                        {acc.logged_in
                                          ? agent.id === "opencode"
                                            ? t("connect")
                                            : t("cliRelogin")
                                          : t("signIn")}
                                      </span>
                                    </button>
                                    {acc.logged_in && (
                                      <button
                                        type="button"
                                        className="btn-secondary"
                                        disabled={busyKey !== null}
                                        onClick={() =>
                                          void run(`logout:${key}`, async () => {
                                            await client.logoutCliAgent(agent.id, acc.id);
                                            if (agent.id === "opencode") {
                                              setNotice(
                                                t("cliLogoutOpened", { label: agent.label }),
                                              );
                                            } else {
                                              await onRefreshCli();
                                              setNotice(
                                                t("cliLogoutDone", {
                                                  label: agent.label,
                                                  account: acc.label,
                                                }),
                                              );
                                            }
                                          })
                                        }
                                      >
                                        {isLogoutBusy ? (
                                          <Loader2 size={14} className="spin" />
                                        ) : (
                                          <LogOut size={14} />
                                        )}
                                        <span>{t("signOut")}</span>
                                      </button>
                                    )}
                                    {!acc.is_default && (
                                      <button
                                        type="button"
                                        className="gem-icon-btn"
                                        title={t("cliRemoveAccountTitle", { label: acc.label })}
                                        aria-label={t("cliRemoveAccountAria", { label: acc.label })}
                                        disabled={busyKey !== null}
                                        onClick={() => void handleRemoveAccount(agent.id, acc)}
                                      >
                                        {isRemoveBusy ? (
                                          <Loader2 size={15} className="spin" />
                                        ) : (
                                          <Trash2 size={15} />
                                        )}
                                      </button>
                                    )}
                                  </div>
                                )}
                              </div>
                            );
                          })}
                        </div>

                        {agent.supports_multi_account ? (
                          <div className="ct-model-add">
                            <input
                              className="gem-input"
                              placeholder={t("cliNewAccountPlaceholder")}
                              maxLength={80}
                              value={labelDraft}
                              onChange={(e) =>
                                setNewLabels((prev) => ({ ...prev, [agent.id]: e.target.value }))
                              }
                              onKeyDown={(e) => {
                                if (e.key === "Enter") {
                                  e.preventDefault();
                                  void handleAddAccount(agent);
                                }
                              }}
                            />
                            <button
                              type="button"
                              className="btn-secondary"
                              disabled={busyKey !== null}
                              onClick={() => void handleAddAccount(agent)}
                            >
                              {busyKey === `add:${agent.id}` ? (
                                <Loader2 size={14} className="spin" />
                              ) : (
                                <Plus size={14} />
                              )}
                              <span>{t("addAccount")}</span>
                            </button>
                          </div>
                        ) : (
                          <p className="ct-cli-note">{t("cliAntigravitySingleSession")}</p>
                        )}
                      </>
                    )}
                  </div>
                )}
              </div>
            );
          })}
        </div>
      )}
    </section>
  );
}
