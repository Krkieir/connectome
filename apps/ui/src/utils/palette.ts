export type ThemeMode = "dark" | "light";

/**
 * Графитовая шкала данных: от самого заметного тона к самому тихому.
 * Canvas и WebGL не понимают CSS-переменные, поэтому значения продублированы
 * в styles.css как --tone-0…--tone-6. Меняйте их вместе.
 */
export const TONES: Record<ThemeMode, readonly string[]> = {
  dark: ["#ffffff", "#dcdddf", "#bdbfc2", "#9fa1a5", "#838589", "#696b6f", "#525458"],
  light: ["#0f1011", "#2f3032", "#4b4d50", "#66686b", "#808286", "#999b9f", "#b0b2b5"],
};

/** Тон для DOM: сам меняется вместе с темой */
export function toneVar(index: number): string {
  return `var(--tone-${index % TONES.dark.length})`;
}
