import type { ProviderDescriptor } from "../api/types";
import { createTranslator } from "../i18n";
import { coreDict } from "../i18n/locales/core";
import { TONES, toneVar, type ThemeMode } from "./palette";

const tCore = createTranslator(coreDict);

export const DEFAULT_PROVIDER_DESCRIPTORS: ProviderDescriptor[] = [
  {
    id: "gemini",
    label: "Gemini",
    color: toneVar(0),
    supports_sync: true,
    supports_webview_login: true,
    supports_manual_auth: true,
    supports_json_import: false,
    supports_multi_account: true,
    coming_soon: false,
    sync_sources: [
      { id: "gemini", label: "DOM / API (Gemini)" },
      {
        id: "myactivity",
        get label() {
          return tCore("sourceMyActivityOnly");
        },
      },
    ],
  },
  {
    id: "chatgpt",
    label: "ChatGPT",
    color: toneVar(4),
    supports_sync: true,
    supports_webview_login: true,
    supports_manual_auth: true,
    supports_json_import: true,
    supports_multi_account: true,
    coming_soon: false,
    sync_sources: [
      {
        id: "chatgpt",
        get label() {
          return tCore("sourceSessionSync");
        },
      },
    ],
  },
  {
    id: "perplexity",
    label: "Perplexity",
    color: toneVar(3),
    supports_sync: true,
    supports_webview_login: true,
    supports_manual_auth: true,
    supports_json_import: true,
    supports_multi_account: true,
    coming_soon: false,
    sync_sources: [
      {
        id: "perplexity",
        get label() {
          return tCore("sourceSessionSync");
        },
      },
    ],
  },
  {
    id: "deepseek",
    label: "DeepSeek",
    color: toneVar(5),
    supports_sync: true,
    supports_webview_login: true,
    supports_manual_auth: true,
    supports_json_import: true,
    supports_multi_account: true,
    coming_soon: false,
    sync_sources: [
      {
        id: "deepseek",
        get label() {
          return tCore("sourceSessionSync");
        },
      },
    ],
  },
  {
    id: "grok",
    label: "Grok",
    color: toneVar(2),
    supports_sync: true,
    supports_webview_login: true,
    supports_manual_auth: true,
    supports_json_import: true,
    supports_multi_account: true,
    coming_soon: false,
    sync_sources: [
      {
        id: "grok",
        get label() {
          return tCore("sourceSessionSync");
        },
      },
    ],
  },
  {
    id: "claude",
    label: "Claude",
    color: toneVar(2),
    supports_sync: false,
    supports_webview_login: false,
    supports_manual_auth: false,
    supports_json_import: false,
    supports_multi_account: false,
    coming_soon: true,
    sync_sources: [],
  },
  {
    id: "antigravity",
    label: "Antigravity",
    color: toneVar(2),
    supports_sync: true,
    supports_webview_login: false,
    supports_manual_auth: false,
    supports_json_import: false,
    supports_multi_account: false,
    coming_soon: false,
    sync_sources: [
      {
        id: "antigravity",
        get label() {
          return tCore("sourceLocalArchiveReadOnly");
        },
      },
    ],
  },
  {
    id: "connectome",
    label: "Connectome",
    color: toneVar(1),
    supports_sync: false,
    supports_webview_login: false,
    supports_manual_auth: false,
    supports_json_import: false,
    supports_multi_account: false,
    coming_soon: false,
    sync_sources: [],
  },
  {
    id: "other",
    get label() {
      return tCore("providerOther");
    },
    color: toneVar(6),
    supports_sync: false,
    supports_webview_login: false,
    supports_manual_auth: false,
    supports_json_import: false,
    supports_multi_account: false,
    coming_soon: false,
    sync_sources: [],
  },
];

export function getProviderDescriptor(
  id: string,
  descriptors: ProviderDescriptor[] = DEFAULT_PROVIDER_DESCRIPTORS,
): ProviderDescriptor | undefined {
  const lower = id.toLowerCase();
  return (
    descriptors.find((d) => d.id === lower) ??
    DEFAULT_PROVIDER_DESCRIPTORS.find((d) => d.id === lower)
  );
}

export function getProviderLabel(
  id: string,
  descriptors: ProviderDescriptor[] = DEFAULT_PROVIDER_DESCRIPTORS,
): string {
  const desc = getProviderDescriptor(id, descriptors);
  if (id.toLowerCase() === "other" && (!desc || desc.label === "Другое" || desc.label === "Other")) {
    return tCore("providerOther");
  }
  return desc?.label ?? id;
}

/** Место провайдера на графитовой шкале; соседние по частоте провайдеры разнесены */
const PROVIDER_TONES: Record<string, number> = {
  gemini: 0,
  connectome: 1,
  claude: 2,
  perplexity: 3,
  chatgpt: 4,
  deepseek: 5,
  grok: 2,
  antigravity: 6,
  other: 6,
};

export function getProviderToneIndex(id: string): number {
  return PROVIDER_TONES[id.toLowerCase()] ?? PROVIDER_TONES.other;
}

/** Тон провайдера для DOM */
export function getProviderColor(id: string): string {
  return toneVar(getProviderToneIndex(id));
}

/** Тон провайдера для canvas и WebGL */
export function getProviderTone(id: string, theme: ThemeMode): string {
  return TONES[theme][getProviderToneIndex(id)];
}

export function getFilterableProviderIds(
  availableProviders?: string[],
  descriptors: ProviderDescriptor[] = DEFAULT_PROVIDER_DESCRIPTORS,
): string[] {
  if (availableProviders && availableProviders.length > 0) {
    const order = new Map(descriptors.map((d, i) => [d.id, i]));
    return Array.from(new Set(availableProviders)).sort((a, b) => {
      const ia = order.get(a) ?? Number.MAX_SAFE_INTEGER;
      const ib = order.get(b) ?? Number.MAX_SAFE_INTEGER;
      return ia !== ib ? ia - ib : a.localeCompare(b);
    });
  }
  return descriptors.map((d) => d.id);
}
