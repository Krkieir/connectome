# Handoff: Текущий статус проекта (`Connectome` / `aichatparse`)

Этот файл предназначен для бесшовного продолжения разработки в новом чате на ПК.
Полная спецификация проекта находится в [ARCHITECTURE.md](./ARCHITECTURE.md).

---

## Текущий прогресс по фазам

- **Фаза 0 (Проектирование и скелет):** ✅ Выполнена (с учётом принятых правок ниже).
- **Фаза 1 (`extractors/bulk-cdp`):** ✅ Выполнена и проверена (`npm run typecheck`, `npm run build`, `npm test` — 3/3 теста пройдены).
- **Фаза 2 (Ядро Rust: `crates/core`, `crates/widgets`, `crates/index`):** ⏭️ **Следующий шаг** (на базе реальной фикстуры Gemini, снятой на ПК).

> **Примечание:** Фаза 0 и Фаза 1 разрабатывались на Android, где не был установлен `cargo`/`rustc`, поэтому Rust-крейты написаны, но ещё не компилировались через `cargo check` / `cargo test`.

---

## Принятые архитектурные правки к Фазе 0 (обязательно сохранять)

1. **Детерминизм JSON (`crates/core`):**
   - В `ChatDocument` используется `BTreeMap<NodeId, MessageNode>` (вместо `HashMap`) для детерминированной сериализации ключей.
   - `content_hash` считается функцией `ChatDocument::compute_content_hash()` по каноническому представлению чата **без** полей `content_hash` и `updated_at`.
   - Разделены `id` (`<provider>_<external_id>`) и `external_id: String`.
   - В `ChatDocument` и `MessageNode` добавлено `#[serde(default, skip_serializing_if = "Value::is_null")] pub metadata: Value`.
   - В `WidgetRef` поле `kind` строго типизировано как `enum WidgetKind { Html, Svg, Canvas, Other }`.
   - В `ArchiveStore` добавлена валидация `validate_relative_path()` против path traversal (`..`, абсолютные пути, `\`, `\0`).

2. **Схема `cache.sqlite` (`crates/index/schema.sql`):**
   - Используются две external-content FTS5 таблицы: `messages_fts` (`content='messages', content_rowid='id'`) и `chats_fts` (`content='chats', content_rowid='rowid'`) с триггерами `AFTER INSERT/DELETE/UPDATE` для O(1)-обновления.
   - Токенизатор: `tokenize = 'unicode61 remove_diacritics 0'` (чтобы не склеивать `й` и `и`). Нормализация `ё -> е` должна выполняться на стороне Rust при индексации и поиске.
   - В `chats` добавлены `message_count`, `attachment_count`, `widget_count`; в `messages` — `is_active_branch INTEGER NOT NULL DEFAULT 1`.
   - В `graph_edges` для неориентированных рёбер (`semantic`, `tag`) действует ограничение `CHECK (edge_type NOT IN ('semantic', 'tag') OR source_chat_id < target_chat_id)`.

3. **Рендер виджетов (`crates/widgets`):**
   - Виджет-сервер всегда работает на **отдельном HTTP-origin** (отдельный порт и в десктопе, и в `crates/server`).
   - В UI для `<iframe>` используется `sandbox="allow-scripts allow-same-origin"` (чтобы `'self'` в CSP не ломался об opaque `null` origin и подгружал `/vendor/...`) в связке с жёстким `connect-src 'none'`.

---

## Что уже реализовано в репозитории

- `Cargo.toml` — Rust workspace (`crates/core`, `crates/widgets`, `crates/index`, `crates/mcp`, `crates/server`).
- `crates/core/src/` — доменные структуры (`Manifest`, `ChatDocument`, `MessageNode`, `ChatAnnotation`), `CoreError`, `write_atomic`, `ArchiveStore`.
- `crates/index/schema.sql` — полная схема `cache.sqlite` + stub в `crates/index/src/lib.rs`.
- `crates/widgets/src/lib.rs`, `crates/mcp/src/lib.rs`, `crates/server/src/main.rs` — каркасы крейтов.
- `extractors/bulk-cdp/` — сборщик на TypeScript + Playwright (CDP):
  - `src/adapters/gemini.ts` (`MaZiqc` / `hNvQHb` + DOM fallback для Canvas/SVG + скачивание медиа).
  - `src/utils/batchexecute.ts` (парсер `)]}'` + `wrb.fr` с `unknown_blocks`).
  - `src/utils/io.ts` (`writeAtomic`, `computeCanonicalChatHash`, `compressZstd`, `withBackoff`).
  - `src/index.ts` (инкрементальный синк, чекпоинты, `.raw.json.zst`, `--save-fixture <chat_id>`).

---

## Инструкция для продолжения (Фаза 2)

1. Убедись, что снятая фикстура Gemini лежит в `extractors/bulk-cdp/fixtures/` (или в `crates/core/tests/fixtures/`).
2. Сначала прогони `cargo check --workspace` и исправь возможные мелкие расхождения версий крейтов (включая `edition = "2024"` / `rusqlite`).
3. Переходи к **Фазе 2**:
   - `crates/core`: парсер Gemini (`parsers/gemini.rs`) с конфигурируемым маппингом индексов и юнит-тестами на реальной фикстуре, а также экспортёр в Markdown (`export/markdown.rs`).
   - `crates/widgets`: Vendor Harvester, HTML-рерайтер (`lol_html`), изолированный Axum-сервер виджетов.
   - `crates/index`: SQLite-обёртка над `schema.sql`, нормализация `ё -> е`, инкрементальная синхронизация, `notify` watcher (debounce 500ms), расчёт графа (`rayon`, TF-IDF/BM25 + `manual_links` + теги), трейт `EmbeddingEngine`.
4. После Фазы 2 остановись и дождись подтверждения перед Фазой 3 (согласно [ARCHITECTURE.md](./ARCHITECTURE.md)).
