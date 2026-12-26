const DAY_MS = 86_400_000;
const DAY_MONTH_FMT = new Intl.DateTimeFormat("ru-RU", { day: "numeric", month: "short" });
const DAY_MONTH_YEAR_FMT = new Intl.DateTimeFormat("ru-RU", {
  day: "numeric",
  month: "short",
  year: "numeric",
});
const MONTH_FMT = new Intl.DateTimeFormat("ru-RU", { month: "long" });

/** Русская форма слова для числа: 1 чат, 2 чата, 5 чатов */
export function pluralRu(n: number, one: string, few: string, many: string): string {
  const mod100 = Math.abs(n) % 100;
  const mod10 = mod100 % 10;
  if (mod100 > 10 && mod100 < 20) return many;
  if (mod10 === 1) return one;
  if (mod10 >= 2 && mod10 <= 4) return few;
  return many;
}

/** Сколько календарных дней прошло с даты (0 — сегодня) */
function daysAgo(date: Date, now: Date): number {
  const startOf = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  return Math.round((startOf(now) - startOf(date)) / DAY_MS);
}

export function formatRelativeDay(iso: string, now = new Date()): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "дата неизвестна";
  const days = daysAgo(date, now);
  if (days <= 0) return "сегодня";
  if (days === 1) return "вчера";
  if (days < 7) return `${days} ${pluralRu(days, "день", "дня", "дней")} назад`;
  return date.getFullYear() === now.getFullYear()
    ? DAY_MONTH_FMT.format(date)
    : DAY_MONTH_YEAR_FMT.format(date);
}

/** Заголовок группы в списке чатов */
export function dateGroupLabel(iso: string, now = new Date()): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "Без даты";
  const days = daysAgo(date, now);
  if (days <= 0) return "Сегодня";
  if (days === 1) return "Вчера";
  if (days < 7) return "За неделю";
  if (days < 30) return "За месяц";
  const month = MONTH_FMT.format(date);
  const label = month.charAt(0).toUpperCase() + month.slice(1);
  return date.getFullYear() === now.getFullYear() ? label : `${label} ${date.getFullYear()}`;
}

/** Сколько времени прошло: «только что», «5 мин назад», «3 ч назад», дальше по дням */
export function formatAgo(iso: string, now = new Date()): string {
  const minutes = Math.floor((now.getTime() - new Date(iso).getTime()) / 60_000);
  if (minutes < 1) return "только что";
  if (minutes < 60) return `${minutes} мин назад`;
  if (minutes < 24 * 60) return `${Math.floor(minutes / 60)} ч назад`;
  return formatRelativeDay(iso, now);
}
