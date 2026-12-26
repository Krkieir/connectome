const MOBILE_QUERY = "(max-width: 900px), (pointer: coarse)";

/** True on phones, tablets, and narrow touch viewports where GPU/CPU budgets are tighter. */
export function isMobileViewport(): boolean {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
    return false;
  }
  return window.matchMedia(MOBILE_QUERY).matches;
}
