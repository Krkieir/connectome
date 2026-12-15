import type { GoogleAccountSummary } from "../api/types";

export interface AccountSourceItem {
  provider: string;
  account_id?: string | null;
  account_label?: string | null;
  chat_count?: number;
}

export interface AccountOption {
  key: string;
  provider: string;
  label: string;
  connected: boolean;
  chatCount: number;
}

export function resolveChatAccountLabel(
  connectedAccounts: GoogleAccountSummary[],
  provider: string,
  accountId?: string | null,
  accountLabel?: string | null,
): string | null {
  const cleanId = accountId?.trim() || "";
  const cleanLabel = accountLabel?.trim() || "";
  if (provider === "gemini" && cleanId) {
    const live = connectedAccounts.find((a) => a.id === cleanId);
    if (live?.label?.trim()) {
      return live.label.trim();
    }
  }
  return cleanLabel || cleanId || null;
}

export function extractChatMetadataAccount(
  metadata: unknown,
): { account_id: string | null; account_label: string | null } {
  if (!metadata || typeof metadata !== "object") {
    return { account_id: null, account_label: null };
  }
  const rec = metadata as Record<string, unknown>;
  const account_id =
    typeof rec.account_id === "string" && rec.account_id.trim()
      ? rec.account_id.trim()
      : null;
  const account_label =
    typeof rec.account_label === "string" && rec.account_label.trim()
      ? rec.account_label.trim()
      : null;
  return { account_id, account_label };
}

export function matchesAccountFilter(
  filterKey: string,
  accountId?: string | null,
  accountLabel?: string | null,
): boolean {
  if (!filterKey) return true;
  if (filterKey.startsWith("label:")) {
    return (accountLabel?.trim() || "") === filterKey.slice(6);
  }
  return (accountId?.trim() || "") === filterKey;
}

export function buildAccountCatalog(
  connectedAccounts: GoogleAccountSummary[],
  sources: AccountSourceItem[],
): AccountOption[] {
  const map = new Map<string, AccountOption>();

  for (const acc of connectedAccounts) {
    const mapKey = `gemini:${acc.id}`;
    map.set(mapKey, {
      key: acc.id,
      provider: "gemini",
      label: acc.label,
      connected: true,
      chatCount: 0,
    });
  }

  for (const src of sources) {
    const prov = src.provider?.trim();
    if (!prov) continue;
    const cleanId = src.account_id?.trim() || "";
    const cleanLabel = src.account_label?.trim() || "";
    const key = cleanId || (cleanLabel ? `label:${cleanLabel}` : "");
    if (!key) continue;

    const mapKey = `${prov}:${key}`;
    const existing = map.get(mapKey);
    const addCount = src.chat_count ?? 1;
    if (existing) {
      existing.chatCount += addCount;
      if (!existing.connected && cleanLabel && existing.label === existing.key) {
        existing.label = cleanLabel;
      }
    } else {
      map.set(mapKey, {
        key,
        provider: prov,
        label: cleanLabel || cleanId,
        connected: false,
        chatCount: addCount,
      });
    }
  }

  return Array.from(map.values()).sort((a, b) => {
    if (a.provider !== b.provider) return a.provider.localeCompare(b.provider);
    if (a.connected !== b.connected) return a.connected ? -1 : 1;
    if (b.chatCount !== a.chatCount) return b.chatCount - a.chatCount;
    return a.label.localeCompare(b.label);
  });
}

export function accountsForProviderFilter(
  catalog: AccountOption[],
  providerFilter: string,
): {
  targetProvider: string | null;
  connected: AccountOption[];
  historical: AccountOption[];
} {
  const normalized =
    providerFilter && providerFilter !== "all" ? providerFilter : "";

  let targetProvider: string | null = normalized || null;
  if (!targetProvider) {
    const distinctProviders = new Set(catalog.map((o) => o.provider));
    if (distinctProviders.size === 1) {
      targetProvider = Array.from(distinctProviders)[0] ?? null;
    }
  }

  if (!targetProvider) {
    return { targetProvider: null, connected: [], historical: [] };
  }

  const matching = catalog.filter((o) => o.provider === targetProvider);
  return {
    targetProvider,
    connected: matching.filter((o) => o.connected),
    historical: matching.filter((o) => !o.connected),
  };
}

export function providerDisplayName(provider: string): string {
  switch (provider.toLowerCase()) {
    case "gemini":
      return "Gemini";
    case "chatgpt":
      return "ChatGPT";
    case "claude":
      return "Claude";
    case "deepseek":
      return "DeepSeek";
    case "connectome":
      return "Connectome";
    default:
      return provider;
  }
}
