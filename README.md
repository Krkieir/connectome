# Connectome (`aichatparse`)

Локальная offline-first и cross-platform система для полной выгрузки, структурированного хранения, поиска и визуализации истории чатов из веб-интерфейсов нейросетей.

Архитектурная спецификация: [ARCHITECTURE.md](./ARCHITECTURE.md).

## Структура

- `crates/core` (`connectome-core`) — доменная модель (`ChatDocument`, `MessageNode`, `ChatAnnotation`, `Manifest`), атомарный File-First I/O, парсеры, синхронизация и экспорт в Markdown.
- `crates/widgets` (`connectome-widgets`) — Vendor Harvester, HTML-рерайтер, изолированный Axum-сервер виджетов (отдельный origin + `sandbox="allow-scripts allow-same-origin"` + `connect-src 'none'`).
- `crates/index` (`connectome-index`) — локальный индекс `cache.sqlite` (external-content FTS5 `unicode61 remove_diacritics 0`, File Watcher, расчёт графа, трейт `EmbeddingEngine`).
- `crates/mcp` (`connectome-mcp`) — встроенный MCP-сервер (`stdio` и `HTTP/SSE`).
- `crates/server` (`connectome-server`) — опциональный headless Axum веб-сервер (`rust-embed` UI + `/api/v1/ingest`).
- `apps/ui` (`connectome-ui`) + `apps/desktop` (`connectome-desktop`) — десктопное приложение на Tauri v2.
- `extractors/bulk-cdp` — сборщик истории через Chrome DevTools Protocol (TypeScript + Playwright).
