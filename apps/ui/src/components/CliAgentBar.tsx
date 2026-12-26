import { useState } from "react";
import { Download, Loader2, LogIn, RefreshCw } from "lucide-react";
import type { ApiClient } from "../api/client";
import type { CliAgentStatus, CliAgentsView } from "../api/types";

/** Shown above the composer while the chosen agent still has to be installed or signed in. */
export function CliAgentBar({
  client,
  view,
  agent,
  onRefresh,
}: {
  client: ApiClient;
  view: CliAgentsView;
  agent: CliAgentStatus;
  onRefresh: () => Promise<void>;
}) {
  const [busy, setBusy] = useState<"install" | "login" | "check" | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [checkedFor, setCheckedFor] = useState<"missing" | "logged_out" | null>(null);

  const run = async (kind: "install" | "login" | "check", action: () => Promise<unknown>) => {
    setBusy(kind);
    setError(null);
    setCheckedFor(null);
    try {
      await action();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(null);
    }
  };

  const needsInstall = !agent.installed;
  const canRun = needsInstall ? view.can_install : view.can_manage;
  const manual = needsInstall ? agent.install_command : agent.login_command;
  const activeAccount = agent.accounts?.find((a) => a.active);
  const activeAccountName =
    activeAccount && !activeAccount.is_default ? ` (${activeAccount.label})` : "";
  const checkNote =
    checkedFor === "missing" && needsInstall
      ? `Проверено: ${agent.label} CLI по-прежнему не найден.`
      : checkedFor === "logged_out" && !needsInstall
        ? `Проверено: вход в ${agent.label}${activeAccountName} пока не выполнен.`
        : null;

  return (
    <div className="cli-agent-bar" role="status">
      <div className="cli-agent-bar-text">
        <span>
          {busy === "install"
            ? `Устанавливаю ${agent.label} CLI, это может занять несколько минут...`
            : needsInstall
              ? agent.id === "antigravity"
                ? "Antigravity CLI (agy) не установлен. Нужен отдельный CLI, а не десктопный Antigravity или IDE."
                : `${agent.label} CLI не установлен.`
              : `Войдите в ${agent.label}${activeAccountName}, затем нажмите «Проверить».`}
        </span>
        {!canRun && (
          <span>
            {needsInstall ? "Установите на компьютере с Connectome: " : "Выполните там же в терминале: "}
            <code>{manual}</code>
          </span>
        )}
        {needsInstall && canRun && busy !== "install" && (
          <span>
            Будет скачан официальный пакет через winget. Нажимая «Установить», вы принимаете его лицензию.
          </span>
        )}
        {checkNote && <span>{checkNote}</span>}
        {error && <span className="cli-agent-bar-error">{error}</span>}
      </div>
      {canRun && needsInstall && (
        <button
          type="button"
          className="btn-secondary"
          disabled={busy !== null}
          onClick={() =>
            void run("install", async () => {
              await client.installCliAgent(agent.id);
              await onRefresh();
            })
          }
        >
          {busy === "install" ? <Loader2 size={14} className="spin" /> : <Download size={14} />}
          <span>Установить</span>
        </button>
      )}
      {canRun && !needsInstall && (
        <button
          type="button"
          className="btn-secondary"
          disabled={busy !== null}
          onClick={() =>
            void run("login", () => client.loginCliAgent(agent.id, agent.active_account_id))
          }
        >
          <LogIn size={14} />
          <span>Войти</span>
        </button>
      )}
      <button
        type="button"
        className="btn-secondary"
        disabled={busy !== null}
        onClick={() => {
          const state = needsInstall ? "missing" : "logged_out";
          void run("check", async () => {
            await onRefresh();
            setCheckedFor(state);
          });
        }}
      >
        <RefreshCw size={14} className={busy === "check" ? "spin" : ""} />
        <span>Проверить</span>
      </button>
    </div>
  );
}
