import type { AiConfig, CliAgentId, CliAgentsView, ModelChoice } from "../api/types";
import { createTranslator } from "../i18n";
import { chatDict } from "../i18n/locales/chat";

const t = createTranslator(chatDict);

/** Where a conversation goes: to our own backend with the archive, or to the ordinary Gemini page. */
export type Backend = "connectome" | "gemini";

/** Who answers in Connectome: a model added in the settings or a CLI agent. */
export type AgentId = CliAgentId | `model:${string}`;

export function getGeminiLimit(): string {
  return t("geminiLimit");
}

export function getGeminiLimitDetails(): string {
  return t("geminiLimitDetails");
}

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

/** The only list of agents. Gemini is not one of them: it is a `Backend`. */
export function agentChoices(ai: AiConfig | null, cliView: CliAgentsView | null): AgentChoice[] {
  return [
    ...(ai?.profiles ?? []).flatMap((p) =>
      p.models.map((model) => ({
        id: modelId({ profile_id: p.id, model }),
        label: model,
        hint: p.name,
      })),
    ),
    ...(cliView?.agents ?? []).map((a) => {
      const activeAcc = a.accounts?.find((acc) => acc.active && !acc.is_default);
      return {
        id: a.id,
        label: a.label,
        get hint(): string | undefined {
          return !a.installed
            ? t("agentNotInstalled")
            : !a.logged_in
              ? t("agentLoginRequired")
              : activeAcc
                ? activeAcc.label
                : undefined;
        },
      };
    }),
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
