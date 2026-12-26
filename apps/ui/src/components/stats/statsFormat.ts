export type CostMode = "direct" | "cached" | "context";
export type Currency = "USD" | "RUB";

export const COST_MODE_LABELS: Record<CostMode, string> = {
  direct: "1× прямые",
  cached: "С кэшем",
  context: "Полный API",
};

export const COST_MODE_HINTS: Record<CostMode, string> = {
  direct: "Каждый символ учтён 1 раз (вход + выход + thinking)",
  cached: "История пересылается на каждый ответ с prompt cache",
  context: "Вся история пересылается без кэша (верхняя граница)",
};

export function pickCost(
  mode: CostMode,
  direct = 0,
  cached = 0,
  context = 0,
): number {
  return mode === "direct" ? direct : mode === "cached" ? cached : context;
}

export function formatNum(n: number): string {
  return n.toLocaleString("ru-RU");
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
    return `${Math.round(rub).toLocaleString("ru-RU")} ₽`;
  }
  return formatUsd(usd);
}

export function formatDuration(secs: number): string {
  if (!Number.isFinite(secs) || secs <= 0) return "—";
  const total = Math.round(secs);
  if (total < 60) return `${total}с`;
  const mins = Math.floor(total / 60);
  if (mins < 60) return `${mins}м`;
  const hours = Math.floor(mins / 60);
  const remMins = mins % 60;
  if (hours < 48) return remMins > 0 ? `${hours}ч ${remMins}м` : `${hours}ч`;
  const days = Math.floor(hours / 24);
  const remHours = hours % 24;
  return remHours > 0 ? `${days}д ${remHours}ч` : `${days}д`;
}

export function formatDateRu(isoDay: string): string {
  const parts = isoDay.slice(0, 10).split("-");
  if (parts.length !== 3) return isoDay;
  return `${parts[2]}.${parts[1]}.${parts[0]}`;
}

export function formatDeltaPct(cur: number, prev: number): string | null {
  if (!Number.isFinite(prev) || prev <= 0) return null;
  const pct = Math.round(((cur - prev) / prev) * 100);
  return pct > 0 ? `+${pct}%` : `${pct}%`;
}
