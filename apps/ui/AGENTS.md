# apps/ui

React 19 + Vite + Sigma.js. `api/client.ts` has two clients: `TauriApiClient` and `HttpApiClient`.

- **One place per job, do not add a second:**
  - archive filters: `FilterBar.tsx`
  - chat notes, links, details: `ChatPanel.tsx`
  - AI input, including the Connectome/Gemini switch in its bottom row: `Composer.tsx`
  - who answers (models from `ai_config.json`, CLI agents): `agents.tsx`
  - dropdowns: `Select.tsx` (no native `<select>`)
  - search: `SearchModal.tsx`
  - accounts and sync: `SourcesModal.tsx`
- `Sidebar.tsx` has two sections, home and archive. Gemini is not a section: it is a backend whose page opens over the home page.
- **On desktop the Gemini webview is above all HTML.** Add any new dialog over the workspace to `covered` in `App.tsx`; give a menu `trackMenu` as `Menu`'s `onOpenChange`, so it is cut out of the webview.
- The Gemini skin in `apps/desktop/src/gemini_pane.css` repeats the chat (`ChatView.tsx`, `styles.css`): change both together. `.ct-gemini-pane` and `--ct-below` must match the height of `.ct-tray`, the row with the switch below the webview.
