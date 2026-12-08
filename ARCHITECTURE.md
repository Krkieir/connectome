# Роль и цель
Выступи в роли Principal Systems Architect и Senior Rust / Full-Stack инженера. Спроектируй и поэтапно реализуй локальную offline-first и cross-platform систему для полной выгрузки, структурированного хранения, поиска и визуализации истории чатов из веб-интерфейсов нейросетей.

Главная задача: создать независимую базу знаний с автономным десктопным приложением, сохранением точного хода диалогов (включая ветвления, блоки рассуждений, вложения и интерактивные визуализации), быстрым WebGL-графом связей, безопасной синхронизацией через внешнее E2EE-облако (Filen / Syncthing), опциональным режимом веб-сервера для мобильных устройств и встроенным MCP-сервером.

---

# Незыблемые архитектурные принципы

1. **File-First источник правды (Cloud-Sync Safe):**
   - В синхронизируемой папке хранятся **только** независимые JSON-файлы и неизменяемые content-addressed бинарники (SHA-256).
   - **Запрещено** хранить файл SQLite внутри синхронизируемой папки облака, чтобы исключить конфликты версий и повреждение WAL-журналов в Filen/Syncthing.
   - Встроенное E2EE в приложении не реализуется — шифрование на диске и при передаче делегируется облаку (Filen), ФС и VPN (WireGuard/Tailscale).
2. **Жёсткое разделение `chats/` и `annotations/`:**
   - Файлы в `chats/` обновляются только сборщиком/импортёром (read-only для UI).
   - Пользовательские теги, заметки, закладки, кастомные названия и ручные рёбра графа сохраняются строго в `annotations/<chat_id>.json`, чтобы повторная выгрузка чата никогда не затирала правки пользователя.
3. **Атомарная запись:**
   - Любая запись в синхронизируемую папку выполняется через временный файл (вне целевой директории или с игнорируемым расширением `.tmp`) → `sync_all()` → атомарный `rename()`.
4. **Пересобираемый локальный индекс:**
   - Локальный `cache.sqlite` живёт в системной директории кэша (`~/.local/share/...` или `%LOCALAPPDATA%`) и в любой момент может быть полностью удалён и пересобран с нуля из папки данных.
5. **Вечный офлайн и жёсткая изоляция виджетов:**
   - Все внешние CDN-зависимости внутри HTML/JS-визуализаций скачиваются локально (**Vendor Harvester**) с дедупликацией по хешу.
   - Визуализации рендерятся только через изолированный локальный HTTP-origin с жёстким CSP, без доступа к API приложения и выходу в сеть.

---

# Структура данных на диске

### 1. Синхронизируемая папка данных (`<ARCHIVE_DIR>`, например внутри Filen / Syncthing)
```text
<ARCHIVE_DIR>/
├── manifest.json                 # schema_version, метаданные архива
├── chats/
│   └── <provider>_<chat_id>.json # Один чат = один файл (дерево сообщений)
├── annotations/
│   └── <provider>_<chat_id>.json # Теги, заметки, пины, ручные связи графа
├── assets/
│   ├── media/<sha256>.<ext>      # Картинки, PDF, файлы (immutable)
│   └── vendor/<sha256>.<ext>     # Локальный кэш CDN-скриптов/стилей для виджетов
└── widgets/
    └── <sha256>.html             # Автономные HTML/SVG/JS-визуализации (immutable)
```

### 2. Строго локальная папка устройства (`<LOCAL_CACHE_DIR>`, вне облака)
```text
<LOCAL_CACHE_DIR>/
├── cache.sqlite                  # FTS5-индекс, метаданные, таблица рёбер графа, векторный индекс
├── raw_archive/                  # Опциональные сырые дампы провайдеров в .raw.json.zst
└── state.json                    # Чекпоинты сборщика, настройки UI
```

---

# Структура монорепозитория (Rust Workspace + UI + Extractors)

```text
connectome/
├── Cargo.toml                    # Rust Workspace
├── crates/
│   ├── core/                     # connectome-core: схемы данных, File-First I/O, парсеры, экспорт
│   ├── widgets/                  # connectome-widgets: Vendor Harvester, HTML-рерайтер, Axum-сервер
│   ├── index/                    # connectome-index: SQLite (FTS5), File Watcher, граф, EmbeddingEngine
│   ├── mcp/                      # connectome-mcp: встроенный Model Context Protocol сервер
│   └── server/                   # connectome-server: headless Axum веб-сервер (API + rust-embed UI)
├── apps/
│   ├── ui/                       # connectome-ui: единый фронтенд (React + TypeScript + WebGL-граф)
│   └── desktop/                  # connectome-desktop: автономное десктопное приложение на Tauri v2
└── extractors/
    └── bulk-cdp/                 # TypeScript + Playwright (подключение к Chrome через CDP)
```

---

# Техническая спецификация модулей

## 1. `crates/core` — Доменная модель и парсеры
- **Единая древовидная схема чата (`ChatDocument`):**
  - Обязательное поле `schema_version: u32` и механика миграций.
  - Метаданные: `id`, `provider` (`gemini | chatgpt | claude | deepseek | other`), `title`, `model`, `created_at`, `updated_at`, `source_url`, `content_hash`.
  - **Дерево сообщений:** `root_ids: Vec<String>`, `active_leaf_id: String`, `nodes: HashMap<NodeId, MessageNode>`.
  - Узел `MessageNode`: `id`, `parent_id: Option<NodeId>`, `children_ids: Vec<NodeId>`, `role` (`user | assistant | system | tool`), `timestamp`, `thinking: Option<String>`, `content_md: String`, `attachments: Vec<AttachmentRef>`, `widgets: Vec<WidgetRef>`, `metadata: Value`.
- **Аннотации (`ChatAnnotation`):** `chat_id`, `custom_title`, `tags: Vec<String>`, `pinned_node_ids`, `notes_md`, `manual_links: Vec<ManualEdge>`.
- **Парсер Gemini (`parsers/gemini.rs`):**
  - Разбор сырых позиционных массивов `batchexecute` (`MaZiqc`, `hNvQHb`) в `ChatDocument`.
  - Изоляция индексов в конфигурируемый маппинг + обязательные юнит-тесты на реальных анонимизированных JSON-фикстурах. При неожиданном изменении схемы Google логировать предупреждение и сохранять фрагмент в `unknown_blocks`, не падая и не теряя данные.
- **Экспортёр в Markdown (`export/markdown.rs`):**
  - Экспорт выбранного чата (или ветки) в аккуратный `.md` с YAML frontmatter и копированием медиа — для точечного переноса нужных диалогов в Obsidian без зависимости от него.

## 2. `crates/widgets` — Vendor Harvester и изолированный рендер
- **Vendor Harvester:**
  - При импорте HTML/Canvas/SVG-визуализации парсит DOM (`lol_html` или `scraper`), находит внешние `<script src>`, `<link rel="stylesheet" href>`, шрифты/модули с CDN (Chart.js, D3, Three.js, Tailwind, KaTeX и т.д.).
  - Скачивает ресурсы один раз в `assets/vendor/<sha256>.<ext>`, переписывает пути на локальные `/vendor/<sha256>.<ext>` и сохраняет итоговый HTML в `widgets/<sha256>.html`.
- **Изолированный Axum-сервер виджетов:**
  - Запускается на `127.0.0.1:0` (случайный порт = отдельный Origin) с одноразовым токеном сессии.
  - Отдаёт `/w/<hash>.html` и `/vendor/<hash>.<ext>` со строгими заголовками:
    `Content-Security-Policy: default-src 'self' 'unsafe-inline' 'unsafe-eval' data: blob:; connect-src 'none'; frame-ancestors 'self' http://localhost:* http://127.0.0.1:* tauri://localhost https://tauri.localhost;`
  - Исключает любые конфликты `tauri://` с ES-модулями и не позволяет коду виджета обращаться к интернету или API приложения.

## 3. `crates/index` — Локальный индекс, File Watcher и граф
- **SQLite (`rusqlite` / `sqlx`):**
  - Таблицы метаданных чатов, аннотаций, полнотекстовый индекс **FTS5** (`unicode61` с нормализацией для RU/EN) по заголовкам, репликам, блокам рассуждений и пользовательским заметкам.
  - Инкрементальная синхронизация: при старте сканирует `chats/` и `annotations/`, сравнивает `(mtime, size, content_hash)` и переиндексирует только дельты.
- **Живое отслеживание (`notify`):**
  - Фоновый File Watcher следит за `<ARCHIVE_DIR>` (с debounce 500 ms), подхватывает новые файлы, прилетевшие из Filen/Syncthing, обновляет `cache.sqlite` и шлёт событие в UI.
- **Построение графа и задел под векторы:**
  - Базовый расчёт семантических рёбер графа в `rayon`: TF-IDF / BM25 с косинусным сходством (фильтрация стоп-слов RU/EN, настраиваемый порог и топ-K соседей) + объединение с `manual_links` из `annotations/` и общими тегами.
  - Заложить чистый трейт `EmbeddingEngine` и таблицу/интерфейс под локальные векторы (`sqlite-vec` + `fastembed-rs` в Фазе 5), чтобы гибридный поиск (RRF: FTS5 + Vector) подключался без переписывания архитектуры.

## 4. `apps/desktop` (Tauri v2) + `apps/ui` (Единый фронтенд)
- **Автономный десктоп на Tauri v2:**
  - Работает напрямую с локальной папкой `<ARCHIVE_DIR>` без внешнего сервера.
  - Внутри процесса поднимает локальный `crates/widgets` Axum-сервер и пробрасывает его порт/токен в UI через Tauri IPC.
  - Единый слой транспорта на фронтенде (`ApiClient` интерфейс): в десктопе вызывает Tauri `invoke()`, в браузере/мобилке — REST/WebSocket к `crates/server`.
- **Интерфейс (`apps/ui`):**
  - **Просмотр чата:** точная лента сообщение за сообщением, переключение веток (`< 1 / 3 >`), сворачиваемые блоки рассуждений (`Thinking`), полноценный Markdown, подсветка кода с кнопкой копирования, таблицы, LaTeX (KaTeX), Mermaid, лайтбокс для медиа.
  - **Блоки визуализации:** рендер через `<iframe sandbox="allow-scripts">` с URL локального Axum-сервера виджетов, панель управления (авто-высота / ресайз, перезагрузка, полноэкранный режим, просмотр исходного кода).
  - **WebGL-граф связей (`sigma.js` или `force-graph`):** плавная работа на 5 000+ узлах (60 FPS), раскраска по провайдерам/тегам/кластерам, фильтрация по дате и порогу связи, мгновенный переход в чат по клику.
  - **Боковая панель аннотаций:** редактирование тегов, заметок, добавление ручных связей в граф и кнопка «Экспорт в Markdown (Obsidian)».

## 5. `crates/server` и `crates/mcp` — Кроссплатформенность и ИИ-интеграция
- **Опциональный Headless Web Server (`crates/server`):**
  - Один нативный бинарник (`axum` + `rust-embed` со встроенным `apps/ui`), поднимаемый поверх той же папки `<ARCHIVE_DIR>` (на домашнем ПК, Raspberry Pi или сервере за WireGuard/Tailscale).
  - Авторизация по Bearer-токену (для доступа с телефона/планшета как PWA).
  - Эндпоинт `POST /api/v1/ingest` для приёма новых сообщений от будущего пассивного расширения браузера (Manifest V3).
- **Встроенный MCP-сервер (`crates/mcp`):**
  - Работает в режиме `stdio` (для локальных IDE/CLI-агентов) или `HTTP/SSE` (в составе `crates/server`).
  - Предоставляет инструменты:
    - `search_archive(query, provider?, tags?, date_from?, limit?)` — поиск по FTS5 (в будущем гибридный);
    - `get_chat(chat_id, include_thinking?, branch_leaf_id?)` — чтение нужного диалога;
    - `get_related_chats(chat_id, limit?)` — обход графа связей;
    - `list_tags_and_stats()` — обзор тем архива.

## 6. `extractors/bulk-cdp` — Сборщик истории (TypeScript + Playwright)
- Подключение к уже открытому Chrome по CDP (`--remote-debugging-port=9222`) для работы в живой сессии пользователя без капч и хранения паролей.
- Абстракция `ProviderAdapter` (первая реализация — **Google Gemini**; задел под ChatGPT, Claude, DeepSeek).
- **Гибридный сбор для Gemini:**
  - Перехват сетевых RPC `batchexecute` (`MaZiqc` для списка чатов, `hNvQHb` для веток и сырого Markdown).
  - DOM-fallback для извлечения интерактивных блоков Canvas, динамических SVG/HTML-виджетов и их исходного кода.
  - Аутентифицированное скачивание всех прикреплённых и сгенерированных файлов.
- **Режимы работы:** инкрементальная синхронизация (по `updated_at`), чекпоинты с resume после сбоя, экспоненциальный backoff, флаг `--save-fixture <chat_id>` для выгрузки сырого ответа в тест-фикстуру и сохранение сырых дампов в `.raw.json.zst`.

---

# Инженерные требования к коду
- Строгая типизация в Rust (`serde`, `thiserror`, `tracing`), без `.unwrap()` в рабочем коде.
- Полное разделение бизнес-логики (`crates/*`) от оболочки (`apps/desktop` и `crates/server`).
- Никакой телеметрии и скрытых внешних сетевых запросов (единственный внешний трафик — скачивание ресурсов в Vendor Harvester по явной команде импорта и работа CDP-сборщика).
- Все изменения схемы и парсеров покрываются юнит-тестами.

---

# Порядок выполнения (СТРОГО по фазам — не пиши код следующей фазы без моего подтверждения)

- **Фаза 0 (Проектирование и скелет):** Предложи финальное дерево файлов, `Cargo.toml` workspace, точные Rust-структуры (`ChatDocument`, `MessageNode`, `ChatAnnotation`, `Manifest`) и схему таблиц `cache.sqlite`. Остановись и дождись подтверждения.
- **Фаза 1 (Сборщик Gemini + фикстуры):** Реализуй `extractors/bulk-cdp` с подключением по CDP, адаптером для Gemini и режимом `--save-fixture`, чтобы мы сняли реальный дамп чата с формулами, вложениями и визуализацией.
- **Фаза 2 (Ядро Rust: хранилище, парсер, виджеты, индекс):** Реализуй `crates/core`, `crates/widgets` (Vendor Harvester + изолированный Axum) и `crates/index` (SQLite FTS5, File Watcher, базовый расчёт графа + юнит-тесты на реальной фикстуре из Фазы 1).
- **Фаза 3 (Десктопное приложение):** Реализуй `apps/ui` и `apps/desktop` (Tauri v2): просмотр чатов с ветками, рендер виджетов через локальный Axum, WebGL-граф, панель аннотаций и экспорт в Markdown.
- **Фаза 4 (Сервер и MCP):** Реализуй `crates/server` (headless Axum + `rust-embed` UI + `/api/v1/ingest`) и `crates/mcp`.
- **Фаза 5 (Расширения — опционально):** Подключение `fastembed-rs` + `sqlite-vec` для векторного поиска/графа, пассивное расширение браузера (Manifest V3) и адаптеры для ChatGPT/Claude/DeepSeek.

Начни строго с **Фазы 0**.
