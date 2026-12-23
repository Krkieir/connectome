// Injected by gemini_pane.rs into the Gemini page (top frame only). Adds a stylesheet and nothing
// else: it never reads, types into or submits the conversation.
(() => {
  "use strict";
  if (window.top !== window || location.hostname !== "gemini.google.com") return;
  const sheet = new CSSStyleSheet();
  sheet.replaceSync(__CONNECTOME_PAGE_CSS__);
  const attach = () => {
    if (!document.adoptedStyleSheets.includes(sheet)) {
      document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
    }
  };
  attach();
  document.addEventListener("DOMContentLoaded", attach, { once: true });
})();
