# Handoff: Текущий статус проекта (`Connectome` / `aichatparse`)

Этот файл предназначен для бесшовного продолжения разработки в новом чате на ПК или Android.
Полная спецификация проекта находится в [ARCHITECTURE.md](./ARCHITECTURE.md).

---

## Текущий прогресс по фазам

- **Фаза 0 (Проектирование и скелет):** ✅ Выполнена (с учётом детерминизма `BTreeMap`, `external_id`, `WidgetKind`, разделения `messages_fts` / `chats_fts` с `remove_diacritics 0` и `sandbox="allow-scripts allow-same-origin"`).
- **Фаза 1 (`extractors/bulk-cdp`):** ✅ Выполнена и проверена (`npm run typecheck`, `npm run build`, `npm test`).
- **Фаза 2 (`crates/core`, `crates/widgets`, `crates/index`):** ✅ Выполнена и покрыта интеграционными тестами.
- **Фаза 3 (`apps/ui`, `apps/desktop`):** ✅ Выполнена (React + TypeScript + Sigma.js WebGL-граф + Tauri v2).
- **Фаза 4 (`crates/server`, `crates/mcp`, PWA):** ✅ Выполнена и закоммичена (`fdfc639`).
- **Фаза 5 (Расширения — опционально):** ⏭️ Векторный поиск (`fastembed-rs` + `sqlite-vec`), расширение браузера, адаптеры ChatGPT/Claude/DeepSeek.

---

## Что реализовано в Фазе 4 и последних доработках

1. **Headless HTTP/SSE/PWA сервер (`crates/server`):**
   - Bearer-авторизация (`CONNECTOME_TOKEN` или автогенерация в `<cache_dir>/config.json`, флаг `--no-auth`, поддержка `?token=` для `EventSource`, `<img>`, `<iframe>`).
   - Вшитый фронтенд `apps/ui/dist` через `rust-embed` с SPA-фолбэком и кэшированием.
   - REST API `/api/v1/*` (`/status`, `/config`, `/chats`, `/search`, `/chats/{id}`, `/chats/{id}/annotation`, `/chats/{id}/pin`, `/tags`, `/graph`, `/graph/rebuild`, `/media/{*path}`, `/widgets/{sha256}`, `/sync/gemini`, `/sync/myactivity`, `/events` SSE).
   - Подробное файловое логирование в `<cache_dir>/connectome-server.log` (через `TeeWriter` в `crates/server/src/main.rs`).
   - Пауза `ArchiveWatcher` на время синхронизации (`SyncResetGuard`) и скачивание удалённых вложений в `assets/media/<sha256>.<ext>`.

2. **MCP-сервер (`crates/mcp`):**
   - Stdio JSON-RPC 2.0 (`initialize`, `ping`, `tools/list`, `tools/call`) с логированием строго в `stderr` и таймаутом 30с.
   - Инструменты: `search_chats`, `read_chat`, `list_tags`, `get_related_chats`.

3. **Фронтенд и PWA (`apps/ui`):**
   - Оживлён `HttpApiClient` (автовыбор вне Tauri, Bearer-токен из `localStorage`, модалка ввода токена при `401`, подписка на `/api/v1/events` через `EventSource`).
   - Добавлен PWA-манифест (`public/manifest.json`, `public/icon.svg`) и тач-свайпы для бокового меню на мобильных устройствах.

4. **Исследование лимита Gemini `MaZiqc` (~900 чатов) и MyActivity:**
   - В живом API Gemini (`MaZiqc`) на глубине >900 чатов сервер Google превышает внутренний 10-секундный таймаут (`["di", 10090]`) и возвращает `BardErrorInfo(1096)`.
   - Добавлен fallback размера страницы (`100 -> 20 -> 10 -> 5`) в `crates/core/src/sync/gemini_client.rs` и автосброс застрявшего курсора `gemini_list_cursor.json`.
   - Добавлен задел под парсинг `myactivity.google.com/product/gemini` и `MyActivity.json` (`crates/core/src/parsers/myactivity.rs`, `crates/core/src/sync/myactivity_client.rs`) со скачиванием медиа и кнопкой **«MyActivity»** в UI.

---

## Статус тестов

- `apps/ui`: `tsc --noEmit` и `vite build` — ✅ пройдены.
- `cargo test --workspace --exclude connectome-desktop` — ✅ все 17 тестов пройдены (`connectome-core`: 9, `connectome-index`: 4, `connectome-mcp`: 1, `connectome-server`: 1, `connectome-widgets`: 2).
- `connectome-desktop`: сборка требует иконку `apps/desktop/icons/icon.png` (в репозитории сейчас только `icon.ico`).

---

## Следующий шаг (ближайшая задача)

1. **Отреверсить реальный `myactivity.google.com/product/gemini` через Chrome CDP (`--remote-debugging-port=9222`):**
   - Подключиться к открытой авторизованной вкладке `https://myactivity.google.com/product/gemini`.
   - Снять точный формат `AF_initDataCallback` и сетевых RPC (`batchexecute` при подгрузке/скролле и открытии деталей карточки), включая ссылки на медиафайлы.
   - Уточнить эвристику `parse_myactivity_html` и пагинацию в `MyActivityClient` под реальные данные, а также проверить работу с кукой `OSID`.
2. После этого — опционально переходить к **Фазе 5** (`fastembed-rs` + `sqlite-vec`, расширение браузера, новые провайдеры).
