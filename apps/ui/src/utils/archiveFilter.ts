import type { ChatSummaryItem } from "../api/types";
import { matchesAccountFilter } from "./accounts";

export type PeriodPreset = "7d" | "30d" | "90d" | "1y" | "all";

/** One filter for every view of the archive: list, graph, media and statistics. */
export interface ArchiveFilter {
  provider: string;
  account: string;
  tag: string;
  project: string;
  period: PeriodPreset;
}

export const EMPTY_FILTER: ArchiveFilter = {
  provider: "",
  account: "",
  tag: "",
  project: "",
  period: "all",
};

export const PERIOD_LABELS: Record<PeriodPreset, string> = {
  all: "Всё время",
  "7d": "7 дней",
  "30d": "30 дней",
  "90d": "90 дней",
  "1y": "Год",
};

const PERIOD_DAYS: Record<Exclude<PeriodPreset, "all">, number> = {
  "7d": 7,
  "30d": 30,
  "90d": 90,
  "1y": 365,
};

/** First UTC day of the period as `YYYY-MM-DD`; the backend compares days the same way. */
export function periodStart(period: PeriodPreset): string | null {
  if (period === "all") return null;
  const d = new Date();
  d.setUTCDate(d.getUTCDate() - PERIOD_DAYS[period]);
  return d.toISOString().slice(0, 10);
}

/** Whether anything besides the project narrows the archive. */
export function isNarrowed(f: ArchiveFilter): boolean {
  return Boolean(f.provider || f.account || f.tag || f.period !== "all");
}

export function isFilterActive(f: ArchiveFilter): boolean {
  return isNarrowed(f) || Boolean(f.project);
}

/** `projectChats` holds the chats of `filter.project`; `null` while they are loading. */
export function filterChats(
  chats: ChatSummaryItem[],
  filter: ArchiveFilter,
  projectChats: ReadonlySet<string> | null,
): ChatSummaryItem[] {
  const from = periodStart(filter.period);
  return chats.filter(
    (c) =>
      (!filter.provider || c.provider === filter.provider) &&
      matchesAccountFilter(filter.account, c.account_id, c.account_label) &&
      (!filter.tag || c.tags.includes(filter.tag)) &&
      (!from || c.updated_at.slice(0, 10) >= from) &&
      (!filter.project || (projectChats?.has(c.chat_id) ?? false)),
  );
}
