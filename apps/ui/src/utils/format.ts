import { getIntlLocale, getLocale, plural, pluralRu } from "../i18n";

export { pluralRu };

const DAY_MS = 86_400_000;

function formatDayMonth(date: Date): string {
  return new Intl.DateTimeFormat(getIntlLocale(), { day: "numeric", month: "short" }).format(date);
}

function formatDayMonthYear(date: Date): string {
  return new Intl.DateTimeFormat(getIntlLocale(), {
    day: "numeric",
    month: "short",
    year: "numeric",
  }).format(date);
}

function formatMonth(date: Date): string {
  return new Intl.DateTimeFormat(getIntlLocale(), { month: "long" }).format(date);
}

/** Сколько календарных дней прошло с даты (0 — сегодня) */
function daysAgo(date: Date, now: Date): number {
  const startOf = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  return Math.round((startOf(now) - startOf(date)) / DAY_MS);
}

export function formatRelativeDay(iso: string, now = new Date()): string {
  const date = new Date(iso);
  const ru = getLocale() === "ru";
  if (Number.isNaN(date.getTime())) return ru ? "дата неизвестна" : "unknown date";
  const days = daysAgo(date, now);
  if (days <= 0) return ru ? "сегодня" : "today";
  if (days === 1) return ru ? "вчера" : "yesterday";
  if (days < 7) {
    return `${days} ${plural(days, ["день", "дня", "дней"], ["day", "days"])} ${ru ? "назад" : "ago"}`;
  }
  return date.getFullYear() === now.getFullYear()
    ? formatDayMonth(date)
    : formatDayMonthYear(date);
}

/** Заголовок группы в списке чатов */
export function dateGroupLabel(iso: string, now = new Date()): string {
  const date = new Date(iso);
  const ru = getLocale() === "ru";
  if (Number.isNaN(date.getTime())) return ru ? "Без даты" : "No date";
  const days = daysAgo(date, now);
  if (days <= 0) return ru ? "Сегодня" : "Today";
  if (days === 1) return ru ? "Вчера" : "Yesterday";
  if (days < 7) return ru ? "За неделю" : "Past week";
  if (days < 30) return ru ? "За месяц" : "Past month";
  const month = formatMonth(date);
  const label = month.charAt(0).toUpperCase() + month.slice(1);
  return date.getFullYear() === now.getFullYear() ? label : `${label} ${date.getFullYear()}`;
}

/** Сколько времени прошло: «только что», «5 мин назад», «3 ч назад», дальше по дням */
export function formatAgo(iso: string, now = new Date()): string {
  const ru = getLocale() === "ru";
  const minutes = Math.floor((now.getTime() - new Date(iso).getTime()) / 60_000);
  if (minutes < 1) return ru ? "только что" : "just now";
  if (minutes < 60) return ru ? `${minutes} мин назад` : `${minutes}m ago`;
  if (minutes < 24 * 60) {
    const hours = Math.floor(minutes / 60);
    return ru ? `${hours} ч назад` : `${hours}h ago`;
  }
  return formatRelativeDay(iso, now);
}
