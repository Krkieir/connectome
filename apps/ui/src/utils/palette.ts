export type ThemeMode = "dark" | "light";

/**
 * Графитовая шкала данных: от самого заметного тона к самому тихому.
 * Canvas и WebGL не понимают CSS-переменные, поэтому значения продублированы
 * в styles.css как --tone-0…--tone-6. Меняйте их вместе.
 */
export const TONES: Record<ThemeMode, readonly string[]> = {
  dark: ["#fafafa", "#bcbdc6", "#8e8e95", "#87888f", "#6d6d76", "#636470", "#3f3f46"],
  light: ["#0a0a0c", "#3f3f46", "#606066", "#6d6d76", "#8e8e95", "#a1a1a8", "#bcbdc6"],
};

/** Тон для DOM: сам меняется вместе с темой */
export function toneVar(index: number): string {
  return `var(--tone-${index % TONES.dark.length})`;
}
