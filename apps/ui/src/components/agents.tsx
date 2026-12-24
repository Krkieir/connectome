import type { AiConfig, CliAgentId, CliAgentsView, ModelChoice } from "../api/types";

/** Who answers: a model added in the settings, a CLI agent or the ordinary Gemini page. */
export type AgentId = CliAgentId | "gemini" | `model:${string}`;

export const GEMINI_LIMIT = "Без доступа к архиву";
export const GEMINI_LIMIT_DETAILS =
  "Это обычный чат Gemini. Он не видит ваш архив, проекты и заметки: всё нужное добавьте в сообщение сами.";

export interface AgentChoice {
  id: AgentId;
  label: string;
  hint?: string;
}

export function modelId({ profile_id, model }: ModelChoice): `model:${string}` {
  return `model:${profile_id}:${model}`;
}

/** The model behind an id from `modelId`. Model names may contain colons, profile ids do not. */
export function modelOf(id: string | null): ModelChoice | null {
  const m = id?.match(/^model:([^:]+):(.+)$/);
  return m ? { profile_id: m[1], model: m[2] } : null;
}

/** The only list of agents: the answer options and the header over Gemini both use it. */
export function agentChoices(ai: AiConfig | null, cliView: CliAgentsView | null): AgentChoice[] {
  return [
    ...(ai?.profiles ?? []).flatMap((p) =>
      p.models.map((model) => ({
        id: modelId({ profile_id: p.id, model }),
        label: model,
        hint: p.name,
      })),
    ),
    ...(cliView?.agents ?? []).map((a) => ({
      id: a.id,
      label: a.label,
      hint: !a.installed ? "Не установлен" : !a.logged_in ? "Нужен вход" : undefined,
    })),
    { id: "gemini", label: "Gemini", hint: GEMINI_LIMIT },
  ];
}

/** The main model from the settings; `null` until a model is added. */
export function defaultAgent(ai: AiConfig | null): AgentId | null {
  const usable = ai?.profiles.filter((p) => p.models.length > 0) ?? [];
  const profile = usable.find((p) => p.id === ai?.roles.chat_profile_id) ?? usable[0];
  if (!profile) return null;
  const chosen = profile.id === ai?.roles.chat_profile_id ? ai.roles.chat_model : null;
  return modelId({
    profile_id: profile.id,
    model: chosen || profile.default_model || profile.models[0],
  });
}
