// Injected by gemini_pane.rs into the Gemini page (top frame only), next to the skin. Loads
// Connectome's fonts and tells the shell which parts of the page to show: on the start screen only
// the input and open menus, because the screen around them is Connectome's own home page.
// It never reads, types into or submits the conversation. The page has no IPC, so the answer
// travels in the document title, which the shell hides.
(() => {
  "use strict";
  if (window.top !== window || location.hostname !== "gemini.google.com") return;

  const hexByte = (code) =>
    code >= 48 && code <= 57 ? code - 48 : (code | 32) - 87;
  for (const [family, weight, hex] of __CONNECTOME_FONTS__) {
    const len = hex.length >> 1;
    const bytes = new Uint8Array(len);
    for (let i = 0; i < len; i++) {
      const j = i << 1;
      bytes[i] = (hexByte(hex.charCodeAt(j)) << 4) | hexByte(hex.charCodeAt(j + 1));
    }
    document.fonts.add(new FontFace(family, bytes, { weight: String(weight) }));
  }

  const MARK = "ct-shape ";
  const all = (selector) => [...document.querySelectorAll(selector)];

  const isModalOpen = () =>
    document.querySelector("dialog[open]") !== null ||
    all(".cdk-overlay-backdrop").some(
      (el) => !/^(transparent|rgba\(.*, 0\))$/.test(getComputedStyle(el).backgroundColor),
    );

  /** Physical pixels: left, top, right, bottom, corner radius. */
  const box = (el) => {
    const r = el.getBoundingClientRect();
    if (r.width < 2 || r.height < 2) return null;
    const k = devicePixelRatio;
    const radius = parseFloat(getComputedStyle(el).borderTopLeftRadius) || 0;
    return [r.left, r.top, r.right, r.bottom, radius].map((v) => Math.round(v * k)).join(",");
  };

  /** `null` while the page is not worth showing yet. */
  const shape = () => {
    const onChatPage = /^\/(u\/\d+\/)?app(\/|$)/.test(location.pathname);
    if (!onChatPage) return "full";
    const input = document.querySelector("input-area-v2");
    if (!input || !document.body) return null;
    if (!document.body.classList.contains("zero-state-theme")) {
      return document.querySelector(".conversation-container") ? "full" : null;
    }
    // Read here, not above: the script runs before the document has an element.
    const root = document.documentElement;
    const wholePage =
      root.hasAttribute("data-connectome-original") || root.hasAttribute("data-connectome-nav");
    if (wholePage || isModalOpen()) return "full";
    const parts = [
      input,
      ...all("auto-suggest"),
      ...all(".cdk-overlay-pane > *"),
      // Only signed-out visitors have these.
      ...all(".signed-out-buttons .gem-button-type-accent button, sign-in-nudge"),
      ...all("body.viewer-signed-out hallucination-disclaimer"),
    ];
    return parts.map(box).filter(Boolean).join(";") || null;
  };

  let last = null;
  let timer = 0;
  const report = () => {
    timer = 0;
    const next = shape();
    if (next === null || next === last) return;
    last = next;
    document.title = MARK + next;
  };
  // Timers, not animation frames: the page is hidden until its first report.
  const soon = () => {
    if (timer) return;
    timer = setTimeout(report, last === null ? 16 : 60);
  };
  const onScroll = () => {
    if (
      last === "full" &&
      document.body &&
      !document.body.classList.contains("zero-state-theme")
    ) {
      return;
    }
    soon();
  };

  new MutationObserver(soon).observe(document, {
    subtree: true,
    childList: true,
    attributes: true,
    attributeFilter: ["class", "style", "data-connectome-original", "data-connectome-nav"],
  });
  for (const type of ["resize", "transitionend", "animationend"]) {
    window.addEventListener(type, soon, true);
  }
  window.addEventListener("scroll", onScroll, { capture: true, passive: true });
  // A click outside the page does not reach it, so its menu would stay open.
  window.addEventListener("blur", () => {
    if (!document.querySelector(".cdk-overlay-pane") || isModalOpen()) return;
    document.body.dispatchEvent(
      new KeyboardEvent("keydown", { key: "Escape", code: "Escape", keyCode: 27, bubbles: true }),
    );
  });
})();
