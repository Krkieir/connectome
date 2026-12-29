import { useSyncExternalStore } from "react";

export type Locale = "ru" | "en";
export type LocaleSetting = "auto" | Locale;

export const LOCALE_STORAGE_KEY = "connectome.locale";

export const SUPPORTED_LOCALES: { id: Locale; label: string }[] = [
  { id: "ru", label: "Русский" },
  { id: "en", label: "English" },
];

export const INTL_LOCALES: Record<Locale, string> = {
  ru: "ru-RU",
  en: "en-US",
};

type Vars = Record<string, string | number>;

const listeners = new Set<() => void>();

function detectBrowserLocale(): Locale {
  if (typeof navigator === "undefined") return "en";
  const langs = navigator.languages?.length ? navigator.languages : [navigator.language];
  for (const raw of langs) {
    const code = (raw ?? "").toLowerCase();
    if (code.startsWith("ru") || code.startsWith("uk") || code.startsWith("be")) {
      return "ru";
    }
    if (code) return "en";
  }
  return "en";
}

function readStoredSetting(): LocaleSetting {
  if (typeof window === "undefined") return "auto";
  try {
    const raw = window.localStorage.getItem(LOCALE_STORAGE_KEY);
    if (raw === "ru" || raw === "en" || raw === "auto") return raw;
  } catch {
    // ignore storage errors
  }
  return "auto";
}

function resolveLocale(setting: LocaleSetting): Locale {
  return setting === "auto" ? detectBrowserLocale() : setting;
}

let currentSetting: LocaleSetting = readStoredSetting();
let currentLocale: Locale = resolveLocale(currentSetting);

function syncDocumentLang(locale: Locale): void {
  if (typeof document !== "undefined") {
    document.documentElement.lang = locale;
  }
}

syncDocumentLang(currentLocale);

export function getLocaleSetting(): LocaleSetting {
  return currentSetting;
}

export function getLocale(): Locale {
  return currentLocale;
}

export function getIntlLocale(): string {
  return INTL_LOCALES[currentLocale];
}

export function setLocaleSetting(next: LocaleSetting): void {
  currentSetting = next;
  currentLocale = resolveLocale(next);
  if (typeof window !== "undefined") {
    try {
      window.localStorage.setItem(LOCALE_STORAGE_KEY, next);
    } catch {
      // ignore storage errors
    }
  }
  syncDocumentLang(currentLocale);
  for (const listener of listeners) {
    listener();
  }
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function getSnapshot(): string {
  return `${currentSetting}:${currentLocale}`;
}

export function interpolate(template: string, vars?: Vars): string {
  if (!vars) return template;
  return template.replace(/\{(\w+)\}/g, (match, key: string) =>
    Object.prototype.hasOwnProperty.call(vars, key) ? String(vars[key]) : match,
  );
}

/** Inline bilingual helper that stays compile-time checked for both locales. */
export function tr(ruText: string, enText: string, vars?: Vars): string {
  return interpolate(currentLocale === "ru" ? ruText : enText, vars);
}

/** Russian plural form: 1 чат, 2 чата, 5 чатов. */
export function pluralRu(n: number, one: string, few: string, many: string): string {
  const mod100 = Math.abs(n) % 100;
  const mod10 = mod100 % 10;
  if (mod100 > 10 && mod100 < 20) return many;
  if (mod10 === 1) return one;
  if (mod10 >= 2 && mod10 <= 4) return few;
  return many;
}

/** Locale-aware plural helper: Russian (one, few, many) or English (one, other). */
export function plural(
  n: number,
  ru: readonly [string, string, string],
  en: readonly [string, string],
): string {
  if (currentLocale === "ru") {
    return pluralRu(n, ru[0], ru[1], ru[2]);
  }
  return Math.abs(n) === 1 ? en[0] : en[1];
}

export type LocaleDict<T extends Record<string, string>> = {
  ru: T;
  en: Record<keyof T, string>;
};

/** Builds a strongly-typed translator bound to a domain dictionary (`locales/*.ts`). */
export function createTranslator<T extends Record<string, string>>(dict: LocaleDict<T>) {
  return (key: keyof T, vars?: Vars): string => {
    const table = currentLocale === "ru" ? dict.ru : dict.en;
    return interpolate(table[key] ?? dict.ru[key], vars);
  };
}

export function useI18n() {
  useSyncExternalStore(subscribe, getSnapshot, getSnapshot);
  return {
    locale: currentLocale,
    setting: currentSetting,
    intlLocale: INTL_LOCALES[currentLocale],
    setLocaleSetting,
    tr,
    plural,
  };
}

/** Hook version of `createTranslator` that re-renders when the active locale changes. */
export function useTranslator<T extends Record<string, string>>(dict: LocaleDict<T>) {
  useSyncExternalStore(subscribe, getSnapshot, getSnapshot);
  return (key: keyof T, vars?: Vars): string => {
    const table = currentLocale === "ru" ? dict.ru : dict.en;
    return interpolate(table[key] ?? dict.ru[key], vars);
  };
}
