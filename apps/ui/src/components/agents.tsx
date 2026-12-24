import type { CliAgentId, CliAgentsView } from "../api/types";

/** Who answers: a CLI agent, the ordinary Gemini page, or (`null`) the model from the settings. */
export type AgentId = CliAgentId | "gemini" | null;

export const GEMINI_LIMIT = "Без доступа к архиву";
export const GEMINI_LIMIT_DETAILS =
  "Это обычный чат Gemini. Он не видит ваш архив, проекты и заметки: всё нужное добавьте в сообщение сами.";

interface AgentChoice {
  id: AgentId;
  label: string;
  hint?: string;
}

/** The only list of agents: the answer options and the header over Gemini both use it. */
export function agentChoices(cliView: CliAgentsView | null): AgentChoice[] {
  return [
    { id: null, label: "Модель из настроек", hint: "Ищет ответы в вашем архиве" },
    ...(cliView?.agents ?? []).map((a) => ({
      id: a.id,
      label: a.label,
      hint: !a.installed ? "Не установлен" : !a.logged_in ? "Нужен вход" : undefined,
    })),
    { id: "gemini", label: "Gemini", hint: GEMINI_LIMIT },
  ];
}
