import { useState } from "react";
import { Download, Loader2, LogIn, RefreshCw } from "lucide-react";
import type { ApiClient } from "../api/client";
import type { CliAgentStatus, CliAgentsView } from "../api/types";
import { useTranslator } from "../i18n";
import { settingsDict } from "../i18n/locales/settings";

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
  const t = useTranslator(settingsDict);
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
      ? t("cliBarCheckedMissing", { label: agent.label })
      : checkedFor === "logged_out" && !needsInstall
        ? t("cliBarCheckedLoggedOut", { label: agent.label, account: activeAccountName })
        : null;

  return (
    <div className="cli-agent-bar" role="status">
      <div className="cli-agent-bar-text">
        <span>
          {busy === "install"
            ? t("cliBarInstalling", { label: agent.label })
            : needsInstall
              ? agent.id === "antigravity"
                ? t("cliAntigravityMissing")
                : t("cliOtherMissing", { label: agent.label })
              : t("cliBarSignInPrompt", { label: agent.label, account: activeAccountName })}
        </span>
        {!canRun && (
          <span>
            {needsInstall ? t("cliBarManualInstall") : t("cliBarManualLogin")}
            <code>{manual}</code>
          </span>
        )}
        {needsInstall && canRun && busy !== "install" && (
          <span>{t("cliBarWingetNote")}</span>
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
          <span>{t("install")}</span>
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
          <span>{t("signIn")}</span>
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
        <span>{t("check")}</span>
      </button>
    </div>
  );
}
