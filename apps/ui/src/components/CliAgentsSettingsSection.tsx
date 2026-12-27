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
import { Select } from "./Select";

function errorText(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

function makeAccountId(): string {
  return `acc_${Date.now().toString(36)}`;
}

function statusSummary(agent: CliAgentStatus): string {
  if (!agent.installed) return "Не установлен";
  const active = agent.accounts?.find((a) => a.active);
  const accPart =
    active && !active.is_default ? `${active.label} · ` : "";
  if (agent.id === "opencode") {
    if (active?.logged_in) {
      return `${accPart}${active.identity ? `Подключён (${active.identity})` : "Подключён"}`;
    }
    return `${accPart}Бесплатные модели (без входа)`;
  }
  if (!agent.logged_in) return `${accPart}Нужен вход`;
  return `${accPart}${agent.identity ? agent.identity : "Подключён"}`;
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
          ? `Модель по умолчанию обновлена: ${trimmed}`
          : "Сброшено на модель по умолчанию CLI.",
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
    const label = rawLabel || `Аккаунт ${(agent.accounts?.length ?? 1)}`;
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
      setNotice(`Профиль «${label}» добавлен. Нажмите «Войти», чтобы авторизовать его.`);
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
      setNotice(`Профиль «${account.label}» удалён.`);
    });
  };

  const agents = cliView?.agents ?? [];

  return (
    <section className="ct-setting">
      <div className="ct-setting-head">
        <h3>CLI-агенты и аккаунты</h3>
        <button
          type="button"
          className="btn-secondary"
          disabled={busyKey !== null}
          onClick={() => void handleRefresh()}
        >
          <RefreshCw size={14} className={busyKey === "refresh" ? "spin" : ""} />
          <span>Проверить</span>
        </button>
      </div>
      <p>
        Подключайте аккаунты и выбирайте активный профиль для каждого CLI. Для Codex, Claude Code и
        OpenCode дополнительные аккаунты хранятся в отдельных папках локального кэша и изолированы
        друг от друга; Connectome не читает их токены.
      </p>

      {error && <div className="error-banner">{error}</div>}
      {notice && <div className="status-banner">{notice}</div>}

      {!cliView ? (
        <p>Статус CLI-агентов недоступен. Убедитесь, что включена авторизация сервера, или нажмите «Проверить».</p>
      ) : (
        <div className="ct-source-list ct-provider-list">
          {agents.map((agent) => {
            const open = openId === agent.id;
            const summary = statusSummary(agent);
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
                            ? "Antigravity CLI (agy) не установлен. Нужен отдельный CLI, а не десктопный Antigravity или IDE."
                            : `${agent.label} CLI не установлен.`}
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
                                  setNotice(`${agent.label} CLI установлен.`);
                                })
                              }
                            >
                              {busyKey === `install:${agent.id}` ? (
                                <Loader2 size={14} className="spin" />
                              ) : (
                                <Download size={14} />
                              )}
                              <span>Установить</span>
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
                                  Модель по умолчанию
                                  <small>
                                    {agent.models.length > 0
                                      ? `Найдено моделей: ${agent.models.length}`
                                      : "Список не получен — можно ввести имя вручную"}
                                  </small>
                                </span>
                                <Select
                                  className="gem-input"
                                  aria-label={`Модель ${agent.label}`}
                                  value={savedModel}
                                  disabled={busyKey !== null}
                                  onChange={(value) => void handleSelectModel(agent.id, value)}
                                >
                                  <option value="">По умолчанию (CLI)</option>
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
                                  placeholder="Своё имя модели (например, opencode/deepseek-...)"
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
                                  <span>Задать</span>
                                </button>
                              </div>
                            </>
                          );
                        })()}

                        {agent.supports_multi_account && (
                          <label className="ct-setting-row">
                            <span>
                              Активный аккаунт
                              <small>Используется в чате и при проверке списка моделей</small>
                            </span>
                            <Select
                              className="gem-input"
                              aria-label={`Активный аккаунт ${agent.label}`}
                              value={activeValue}
                              disabled={busyKey !== null}
                              onChange={(value) => void handleSelectAccount(agent.id, value)}
                            >
                              {accounts.map((acc) => (
                                <option key={acc.id ?? "default"} value={acc.id ?? ""}>
                                  {acc.label}
                                  {acc.identity ? ` (${acc.identity})` : acc.logged_in ? "" : " — нужен вход"}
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
                                ? `Подключён · ${acc.identity}`
                                : "Подключён"
                              : agent.id === "opencode"
                                ? "Бесплатные модели (без входа)"
                                : "Нужен вход";

                            return (
                              <div key={key} className="ct-cli-account-row">
                                <div className="ct-cli-account-info">
                                  <div className="ct-cli-account-title">
                                    <strong>{acc.label}</strong>
                                    {acc.active && (
                                      <span className="ct-cli-pill is-active">
                                        <Check size={12} aria-hidden="true" />
                                        Активен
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
                                        <span>Выбрать</span>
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
                                            `Окно входа ${agent.label} (${acc.label}) открыто. После входа нажмите «Проверить».`,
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
                                            ? "Подключить"
                                            : "Перелогиниться"
                                          : "Войти"}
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
                                                `Окно выхода ${agent.label} открыто. После выхода нажмите «Проверить».`,
                                              );
                                            } else {
                                              await onRefreshCli();
                                              setNotice(
                                                `Выход из ${agent.label} (${acc.label}) выполнен.`,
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
                                        <span>Выйти</span>
                                      </button>
                                    )}
                                    {!acc.is_default && (
                                      <button
                                        type="button"
                                        className="gem-icon-btn"
                                        title={`Удалить профиль «${acc.label}»`}
                                        aria-label={`Удалить профиль ${acc.label}`}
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
                              placeholder="Название нового профиля (например: Рабочий)"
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
                              <span>Добавить аккаунт</span>
                            </button>
                          </div>
                        ) : (
                          <p className="ct-cli-note">
                            Antigravity CLI (agy) хранит одну глобальную сессию в системном хранилище
                            учётных данных. Чтобы сменить аккаунт, нажмите «Выйти» и затем «Войти».
                          </p>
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
