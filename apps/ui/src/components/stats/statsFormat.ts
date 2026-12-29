import { createTranslator, getIntlLocale, getLocale } from "../../i18n";
import { statsDict } from "../../i18n/locales/stats";

const tStats = createTranslator(statsDict);

export type CostMode = "direct" | "cached" | "context";
export type Currency = "USD" | "RUB";

export function getCostModeLabel(mode: CostMode): string {
  return mode === "direct"
    ? tStats("costDirectLabel")
    : mode === "cached"
      ? tStats("costCachedLabel")
      : tStats("costContextLabel");
}

export function getCostModeHint(mode: CostMode): string {
  return mode === "direct"
    ? tStats("costDirectHint")
    : mode === "cached"
      ? tStats("costCachedHint")
      : tStats("costContextHint");
}

export function pickCost(
  mode: CostMode,
  direct = 0,
  cached = 0,
  context = 0,
): number {
  return mode === "direct" ? direct : mode === "cached" ? cached : context;
}

export function formatNum(n: number): string {
  return n.toLocaleString(getIntlLocale());
}

export function formatCompact(n: number): string {
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(1)}M`;
  if (n >= 1_000) return `${(n / 1_000).toFixed(1)}K`;
  return String(Math.round(n));
}

export function formatUsd(n: number): string {
  if (!Number.isFinite(n) || n <= 0) return "$0.00";
  if (n < 0.001) return "<$0.001";
  if (n < 0.01) return `$${n.toFixed(3)}`;
  if (n < 100) return `$${n.toFixed(2)}`;
  return `$${Math.round(n).toLocaleString("en-US")}`;
}

export function formatMoney(usd: number, currency: Currency, rubRate: number): string {
  if (!Number.isFinite(usd) || usd <= 0) {
    return currency === "RUB" ? "0 ₽" : "$0.00";
  }
  if (currency === "RUB") {
    const rub = usd * rubRate;
    if (rub < 1) return `${rub.toFixed(2)} ₽`;
    if (rub < 100) return `${rub.toFixed(1)} ₽`;
    return `${Math.round(rub).toLocaleString(getIntlLocale())} ₽`;
  }
  return formatUsd(usd);
}

export function formatDuration(secs: number): string {
  if (!Number.isFinite(secs) || secs <= 0) return "—";
  const total = Math.round(secs);
  const sU = tStats("unitSec");
  const mU = tStats("unitMin");
  const hU = tStats("unitHour");
  const dU = tStats("unitDay");
  if (total < 60) return `${total}${sU}`;
  const mins = Math.floor(total / 60);
  if (mins < 60) return `${mins}${mU}`;
  const hours = Math.floor(mins / 60);
  const remMins = mins % 60;
  if (hours < 48) return remMins > 0 ? `${hours}${hU} ${remMins}${mU}` : `${hours}${hU}`;
  const days = Math.floor(hours / 24);
  const remHours = hours % 24;
  return remHours > 0 ? `${days}${dU} ${remHours}${hU}` : `${days}${dU}`;
}

export function formatDateRu(isoDay: string): string {
  const parts = isoDay.slice(0, 10).split("-");
  if (parts.length !== 3) return isoDay;
  return getLocale() === "ru"
    ? `${parts[2]}.${parts[1]}.${parts[0]}`
    : `${parts[0]}-${parts[1]}-${parts[2]}`;
}

export function formatDeltaPct(cur: number, prev: number): string | null {
  if (!Number.isFinite(prev) || prev <= 0) return null;
  const pct = Math.round(((cur - prev) / prev) * 100);
  return pct > 0 ? `+${pct}%` : `${pct}%`;
}
