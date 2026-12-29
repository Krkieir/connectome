# Connectome (`aichatparse`) — Архитектура системы

Локальная offline-first и cross-platform система для полной выгрузки, структурированного хранения, AI-анализа, поиска и визуализации истории чатов из веб-интерфейсов нейросетей.

Ключевые возможности:
- автономное десктопное приложение (Tauri v2) и единый React/TypeScript UI в монохромной графитовой теме с интерактивным 3D-полем чатов (`BrainField`);
- сохранение точного хода диалогов (ветвления, блоки рассуждений `Thinking`, вложения, документы, immersive-карточки, интерактивные HTML/SVG/Canvas-виджеты);
- мультипровайдерность и мультиаккаунтность (**Google Gemini**, **MyActivity**, **ChatGPT**);
- быстрый WebGL-граф связей (`sigma.js` + `graphology`), гибридный поиск (FTS5 + векторы) и 4-слойные проекты с паспортами чатов и многослойными контурами (`project` / `sphere` / `state`);
- встроенный AI-слой (`crates/ai`) для RAG, автономного агента, пакетной разметки, синтеза проектов и продолжения диалогов;
- безопасная синхронизация через внешнее E2EE-облако (Filen / Syncthing);
- headless HTTP/SSE/PWA веб-сервер (`crates/server`) для мобильных устройств и локальной сети;
- встроенный MCP-сервер (`crates/mcp`) для доступа к архиву, проектам и паспортам из IDE и CLI-агентов.

---

# Незыблемые архитектурные принципы

1. **File-First источник правды (Cloud-Sync Safe):**
   - В синхронизируемой папке (`<ARCHIVE_DIR>`) хранятся **только** независимые JSON-файлы и неизменяемые content-addressed бинарники (SHA-256).
   - **Запрещено** хранить файл SQLite или WAL-журналы внутри `<ARCHIVE_DIR>`, чтобы исключить конфликты версий и повреждение БД в Filen/Syncthing.
   - Встроенное E2EE в приложении не реализуется — шифрование на диске и при передаче делегируется облаку (Filen), ФС и VPN (WireGuard/Tailscale).
2. **Жёсткое разделение `chats/` и `annotations/`:**
   - Файлы в `chats/` обновляются только сборщиком/импортёром (read-only для UI).
   - Пользовательские теги, заметки, закладки, кастомные названия и ручные рёбра графа сохраняются строго в `annotations/<chat_id>.json`, чтобы повторная выгрузка чата никогда не затирала правки пользователя.
3. **Атомарная запись:**
   - Любая запись в архив или локальный конфиг выполняется через `connectome_core::write_atomic`: временный файл `.<name>.tmp` → `sync_all()` → атомарный `rename()`.
4. **Пересобираемый локальный индекс:**
   - Локальный `cache.sqlite` живёт в системной директории кэша (`<LOCAL_CACHE_DIR>`) и в любой момент может быть полностью удалён и пересобран с нуля из `<ARCHIVE_DIR>`.
5. **Вечный офлайн и жёсткая изоляция виджетов:**
   - Все внешние CDN-зависимости внутри HTML/JS-визуализаций скачиваются локально (**Vendor Harvester**) с дедупликацией по SHA-256.
   - Визуализации рендерятся только через изолированный локальный HTTP-origin (`127.0.0.1:0` + токен сессии) с жёстким CSP (`connect-src 'none'`), без доступа к API приложения и выходу в сеть.

---

# Структура данных на диске

### 1. Синхронизируемая папка данных (`<ARCHIVE_DIR>`, например внутри Filen / Syncthing)
```text
<ARCHIVE_DIR>/
├── manifest.json                         # schema_version, archive_id, created_at, updated_at, app_version
├── chats/
│   └── <provider>_<external_id>.json     # Один чат = один файл (дерево сообщений)
├── annotations/
│   └── <provider>_<external_id>.json     # Теги, заметки, пины, кастомные заголовки, ручные связи графа
├── assets/
│   ├── media/<sha256>.<ext>              # Картинки, PDF, вложения (immutable)
│   └── vendor/<sha256>.<ext>             # Локальный кэш CDN-скриптов/стилей для виджетов (immutable)
└── widgets/
    └── <sha256>.html                     # Автономные HTML/SVG/JS-визуализации (immutable)
```

### 2. Строго локальная папка устройства (`<LOCAL_CACHE_DIR>`, вне облака)
```text
<LOCAL_CACHE_DIR>/
├── cache.sqlite                          # Индекс v7: FTS5, метаданные, граф, проекты, паспорта, эмбеддинги
├── config.json                           # Настройки (archive_dir, bearer_token, auth_enabled)
├── ai_config.json                        # Настройки LLM-провайдеров и эмбеддингов
├── google_accounts.json                  # Профили и куки мультиаккаунтной синхронизации Gemini/MyActivity
├── gemini_list_cursor.json               # Курсор инкрементальной синхронизации списка чатов Gemini
├── connectome-server.log                 # Файловый лог headless-сервера
└── raw_archive/                          # Опциональные сырые дампы провайдеров в .raw.json.zst (bulk-cdp)
```

---

# Структура монорепозитория (Rust Workspace + UI + Extractors)

```text
connectome/
├── Cargo.toml                            # Rust Workspace (edition = "2024", rust-version = "1.85")
├── AGENTS.md                             # Единый справочник команд, границ и инвариантов для агентов
├── ARCHITECTURE.md                       # Архитектура, схема данных и статус модулей
├── crates/
│   ├── core/                             # connectome-core: модели, File-First I/O, парсеры, клиенты синхронизации, экспорт
│   ├── widgets/                          # connectome-widgets: Vendor Harvester, HTML-рерайтер, изолированный Axum
│   ├── index/                            # connectome-index: SQLite v7 (FTS5), File Watcher, граф, проекты, эмбеддинги
│   ├── ai/                               # connectome-ai: LLM-клиент, RAG, агент, пакетная разметка, синтез проектов
│   ├── mcp/                              # connectome-mcp: встроенный MCP-сервер (JSON-RPC 2.0 over stdio)
│   └── server/                           # connectome-server: headless Axum REST/SSE сервер + rust-embed UI/PWA
├── apps/
│   ├── ui/                               # connectome-ui: React 19 + TypeScript + Vite + Sigma.js WebGL-граф
│   └── desktop/                          # connectome-desktop: автономное десктопное приложение на Tauri v2
└── extractors/
    └── bulk-cdp/                         # TypeScript + Playwright (подключение к Chrome через CDP)
```

---

# Техническая спецификация модулей

## 1. `crates/core` — Доменная модель, парсеры и синхронизация
- **Единая древовидная схема чата (`ChatDocument`, `CURRENT_CHAT_SCHEMA = 1`):**
  - Метаданные: `schema_version`, `id` (`"<provider>_<external_id>"`), `external_id`, `provider` (`gemini | chatgpt | claude | deepseek | other`), `title`, `model: Option<String>`, `created_at`, `updated_at`, `source_url: Option<String>`, `content_hash`.
  - Детерминированный `content_hash`: SHA-256 по `CanonicalChatView` без `content_hash` и `updated_at`. Для детерминированной сериализации JSON узлы хранятся в `BTreeMap<NodeId, MessageNode>` (никогда `HashMap`).
  - **Дерево сообщений:** `root_ids: Vec<NodeId>`, `active_leaf_id: Option<NodeId>`, `nodes: BTreeMap<NodeId, MessageNode>`.
  - Узел `MessageNode`: `id`, `parent_id`, `children_ids`, `role` (`user | assistant | system | tool`), `timestamp`, `thinking: Option<String>`, `content_md: String`, `attachments: Vec<AttachmentRef>`, `widgets: Vec<WidgetRef>` (`WidgetKind`: `html | svg | canvas | other`), `metadata: Value`.
  - `unknown_blocks: Vec<UnknownBlock>`: буфер для неожиданных фрагментов ответов провайдеров.
- **Аннотации (`ChatAnnotation`, `CURRENT_ANNOTATION_SCHEMA = 1`):**
  - `schema_version`, `chat_id`, `custom_title`, `tags: Vec<String>`, `pinned_node_ids: Vec<NodeId>`, `notes_md`, `manual_links: Vec<ManualEdge>`, `updated_at`.
- **Парсеры (`parsers/`):**
  - `gemini.rs`: разбор сырых позиционных массивов `batchexecute` (`MaZiqc`, `hNvQHb`) и JSON-фикстур через конфигурируемый `GeminiIndexMap` (без жёстко зашитых смещений); поддержка пользовательских документов, immersive-карточек и HTML-виджетов. Неожиданные фрагменты логируются и сохраняются в `unknown_blocks`.
  - `chatgpt.rs`, `deepseek.rs`, `perplexity.rs`, `antigravity.rs`, `claude.rs`, `cli_sessions.rs`: разбор экспортов и сетевых payload'ов провайдеров, read-only импорт Antigravity и локальных CLI-сессий (Claude Code, Codex, OpenCode) в единое дерево `ChatDocument`.
  - `myactivity.rs`: импорт и разбор `myactivity.google.com/product/gemini` и `MyActivity.json`.
- **Клиенты синхронизации и облака (`sync/`):**
  - `gemini_client.rs`: прямой HTTP-клиент синхронизации Gemini (`WizGlobalData`/`SNlM0e`, курсор `gemini_list_cursor.json`, fallback размера страницы `100 -> 20 -> 10 -> 5` для обхода таймаута Google `BardErrorInfo(1096)` на глубине >900 чатов, скачивание вложений в `assets/media/`).
  - `chatgpt_client.rs`, `deepseek_client.rs`, `perplexity_client.rs`: прямые клиенты синхронизации с автоопределением аккаунта.
  - `myactivity_client.rs`: гибридная синхронизация через `myactivity.google.com/product/gemini`.
  - `accounts.rs`, `provider_accounts.rs`, `providers.rs`: профили мультиаккаунтов для Gemini (`google_accounts.json`), ChatGPT, DeepSeek и Perplexity (`<provider>_accounts.json` с ленивой миграцией и зеркалированием активного аккаунта в `<provider>_session.json`), статус здоровья провайдеров и обработка CAPTCHA.
  - `cloud/`: облачная синхронизация **Filen E2EE** и **WebDAV / Nextcloud** (`webdav.rs`).
- **Диагностика (`storage/doctor.rs`):**
  - Read-only проверка `manifest.json`, `chats/*.json` (включая `content_hash`), `annotations/*.json`, `projects/*.json`, `passports/*.json` (проверка ссылок `chat_id` и `project_links`), рекурсивный обход `assets/media/`, `assets/vendor/` и `widgets/`, проверка SHA-256, списки `unreferenced_media`/`unreferenced_vendor` и сводка ключей `unknown_blocks`.
- **Экспортёры (`export/`):**
  - `markdown.rs`: экспорт чата (или ветки) в `.md` с YAML frontmatter.
  - `html.rs`: автономный HTML-экспорт чата с оформлением, унифицированным с основным UI.
  - `project.rs`: экспорт проекта/контура в **Obsidian ZIP** с wiki-ссылками и дедупликацией медиа.

## 2. `crates/widgets` — Vendor Harvester и изолированный рендер
- **Vendor Harvester (`harvester.rs`, `rewriter.rs`):**
  - При импорте HTML/Canvas/SVG-визуализации парсит HTML через `lol_html`, находит внешние `<script src>` и `<link rel="stylesheet" href>`.
  - Скачивает ресурсы один раз в `assets/vendor/<sha256>.<ext>`, переписывает пути на локальные `/<token>/vendor/<sha256>.<ext>` и сохраняет итоговый HTML в `widgets/<sha256>.html`.
- **Изолированный Axum-сервер виджетов (`server.rs`):**
  - Запускается на `127.0.0.1:0` (случайный порт = отдельный Origin) с одноразовым токеном сессии.
  - Отдаёт `/{token}/w/{file}` и `/{token}/vendor/{file}` со строгими заголовками:
    - `Content-Security-Policy: default-src 'self' 'unsafe-inline' 'unsafe-eval' data: blob:; connect-src 'none'; frame-ancestors 'self' http://localhost:* http://127.0.0.1:* tauri://localhost https://tauri.localhost;`
    - `X-Content-Type-Options: nosniff`

## 3. `crates/index` — Локальный индекс v8, File Watcher, граф и проекты
- **SQLite (`db.rs`, `schema.sql`, `INDEX_SCHEMA_VERSION = "8"`, `rusqlite` bundled):**
  - Таблицы: `meta`, `chats`, `messages`, `chat_tags`, `graph_edges`, `embedding_meta`, `ai_chat_summaries`, `projects`, `chat_passports`, `chat_projects`, `project_embeddings`, `chat_passport_embeddings`.
  - External-content **FTS5** таблицы `messages_fts` (`content_md_norm`, `thinking_norm`) и `chats_fts` (`title_norm`, `custom_title_norm`, `notes_md_norm`) с триггерами синхронизации, токенизатором `unicode61 remove_diacritics 0` и Rust-нормализацией `ё/Ё -> е/Е` (`normalize_yo()`).
  - Инкрементальная синхронизация (`sync.rs`): при старте сканирует `chats/` и `annotations/`, сравнивает `(mtime, size, content_hash)` и переиндексирует только дельты.
- **Живое отслеживание (`watcher.rs` — `ArchiveWatcher`):**
  - Фоновый File Watcher (`notify`) следит за `<ARCHIVE_DIR>` (debounce `500 ms`), подхватывает файлы из Filen/Syncthing, обновляет `cache.sqlite` и рассылает `IndexUpdateEvent` в UI. На время массовой синхронизации ставится на паузу.
- **Построение графа и векторы (`graph.rs`, `embeddings.rs`, `search.rs`):**
  - Расчёт многофакторных рёбер графа в `rayon`: улучшенный TF-IDF с косинусным сходством (фильтрация стоп-слов RU/EN, порог и топ-K соседей), общие теги, `manual_links` из `annotations/`, а также первичные и фасетные связи между чатами/контурами.
  - Канонический порядок неориентированных рёбер в `graph_edges`: `CHECK (edge_type NOT IN ('semantic', 'tag') OR source_chat_id < target_chat_id)`.
  - Гибридный поиск (FTS5 + векторные эмбеддинги с `reciprocal_rank_fusion()`).
- **Проекты, статистика и медиа (`projects.rs`, `stats.rs`, `media.rs`):**
  - Хранение и запросы для 4-слойных проектов, паспортов чатов, Inbox, слияния проектов, многослойных контуров (`project` / `sphere` / `state`) и фасетов.
  - Агрегированная статистика архива (`stats.rs`) и индекс медиафайлов (`media.rs`).

## 4. `crates/ai` — LLM-слой и пайплайн проектов
- `client.rs`: универсальный `LlmClient` (OpenAI-compatible / Anthropic / Gemini с поддержкой SSE-стриминга).
- `config.rs`: провайдеры, которых добавил пользователь (совместимые с OpenAI, Anthropic или Gemini), их модели и роли моделей (`ai_config.json`). Встроенных моделей нет; модель для одного запроса задаёт `ModelChoice`.
- `pipelines.rs`: RAG-поиск и ответы (`/ai/ask`), автономный агент (`/ai/agent`), пакетная разметка тегами (preview/apply), синтез по выборке (Scoped Map-Reduce), действия над чатом, форки и продолжение диалога (`continue_connectome_chat`).
- `projects_pipeline.rs`: пайплайн извлечения паспортов чатов, маршрутизации и синтеза многослойных проектов/контуров v7 (`project` / `sphere` / `state`).

## 5. `apps/desktop` (Tauri v2) + `apps/ui` (Единый фронтенд)
- **Автономный десктоп на Tauri v2 (`apps/desktop`):**
  - Работает напрямую с `<ARCHIVE_DIR>` без внешнего сервера.
  - Поднимает `WidgetServer` внутри процесса и пробрасывает его порт/токен в UI через Tauri IPC (`commands.rs`, `projects_commands.rs`).
  - Регистрирует кастомный протокол `archive-media://` для безопасной отдачи вложений из `assets/media/` с проверкой `ArchiveStore::resolve_safe`.
  - Встроенное окно авторизации Google/Gemini с извлечением `OSID`/кук и поддержкой мультиаккаунтов.
- **Единый фронтенд (`apps/ui`, React 19 + TypeScript + Vite):**
  - **Двойной транспорт (`api/client.ts`):** `TauriApiClient` (IPC `invoke()` + Tauri events) в десктопе и `HttpApiClient` (REST + SSE `/api/v1/events`) в браузере/PWA.
  - **Дизайн-система и навигация (`theme/{shell,app}.css`, `utils/palette.ts`):** монохромная графитовая палитра (`--tone-*`), светлая/тёмная темы с View Transitions, мобильная адаптация со свайпами и PWA-манифест.
  - **Модель интерфейса:** два раздела в `Sidebar.tsx` (Главная, Архив), Gemini выбирается переключателем «Connectome | Gemini» в нижнем ряду строки ввода (`Composer.tsx`) и открывается поверх главной, одна строка «Найти или спросить» (`SearchModal.tsx`, Ctrl+K) и одно место для каждой задачи: фильтры, панель чата, источники, настройки. `App.tsx` хранит навигацию и общее состояние.
  - **Архив (`ArchiveView.tsx`):** список (`ArchiveList.tsx`), граф, медиа и статистика под одним фильтром (`FilterBar.tsx`, `utils/archiveFilter.ts`); проект — это тот же архив с фильтром по проекту.
  - **Панель чата (`ChatPanel.tsx`, `ChatDetails.tsx`):** заметки и теги, проект и связи, сведения. Правки сохраняются сами, в том числе при закрытии панели.
  - **Главная (`HomePage.tsx`, `BrainField.tsx`):** интерактивное 3D-поле чатов на canvas, где каждый чат — кликабельный узел, а чаты с общими тегами группируются вместе.
  - **Просмотр чата (`ChatView.tsx`, `MarkdownView.tsx`, `ChatPreviewSheet.tsx`):** лента сообщений, переключение веток, сворачиваемые блоки рассуждений (`Thinking`), Markdown (`react-markdown`, `remark-gfm`, `remark-math`, `rehype-katex`, `rehype-highlight`, `mermaid`), медиа-лайтбокс, HTML/Markdown-экспорт.
  - **Блоки визуализации (`WidgetFrame.tsx`):** `<iframe sandbox="allow-scripts allow-same-origin">` (чтобы `'self'` в CSP соответствовал origin `WidgetServer`), переключение высоты, перезагрузка, полноэкранный режим, просмотр исходного HTML.
  - **WebGL-граф связей (`GraphView.tsx`):** `sigma` + `graphology` (`graphology-layout-forceatlas2`), семантический зум, адаптивный размер узлов, раскраска с учётом текущей темы, порог и типы связей в настройках графа, остальные фильтры — общие для архива.
  - **Проекты, статистика, медиа, поиск:** карточки и детали проектов (`ProjectCard.tsx`, `ProjectDetailDrawer.tsx`, `ProjectPicker.tsx`, `ProjectSynthesisPreviewModal.tsx`), дашборд статистики (`StatsView.tsx`), медиа-галерея (`MediaView.tsx`), палитра поиска (`SearchModal.tsx`, `utils/useChatSearch.ts`: полнотекстовый поиск плюс совпадения в названиях).
  - **AI и синхронизация:** ввод вопросов и параметры ответа (`Composer.tsx`), AI-сессии и настройки (`AiHomeSessionView.tsx`, `AiSettingsSection.tsx`, `ArchiveDoctorPanel.tsx`, `BatchTagPreviewCard.tsx`, `CloudSyncSection.tsx`), экран «Источники» с аккаунтами, мультиаккаунт-панелью `ProviderAccountsBar.tsx`, состоянием входа и автообновлением (`SourcesModal.tsx`, `GeminiSyncWidget.tsx`, `ChatGptSyncWidget.tsx`, `DeepSeekSyncWidget.tsx`, `PerplexitySyncWidget.tsx`, `SyncProgressPanel.tsx`).

## 6. `crates/server` и `crates/mcp` — Кроссплатформенность и ИИ-интеграция
- **Headless Web Server (`crates/server`):**
  - Один нативный бинарник (`axum` + `rust-embed` со встроенным `apps/ui/dist`), поднимаемый поверх `<ARCHIVE_DIR>`.
  - Авторизация по Bearer-токену (`CONNECTOME_TOKEN`, автогенерация в `<LOCAL_CACHE_DIR>/config.json`, флаг `--no-auth`, поддержка `?token=` для `EventSource`, `<img>`, `<iframe>`).
  - REST/SSE API `/api/v1/*`:
    - Архив и индекс: `/status`, `/config`, `/config/archive-dir`, `/archive/doctor`, `/index/rebuild`, `/chats`, `/search`, `/chats/{id}`, `/chats/{id}/export`, `/chats/{id}/annotation`, `/chats/{id}/pin`, `/annotations/{id}`, `/tags`, `/graph`, `/graph/rebuild`, `/stats`, `/media`, `/media/{*path}`, `/widgets/{sha256}`, `/widgets/{sha256}/source`, `/events`.
    - Синхронизация и провайдеры: `/sync`, `/sync/gemini*` (включая `/accounts*` и `/login`), `/sync/chatgpt*`, `/sync/deepseek*`, `/sync/perplexity*`, `/sync/antigravity`, `/sync/myactivity`, `/sync/providers/{provider}/accounts*`, `/sync/provider/{provider}*` (включая `/login` и `/login/status` через Node/Playwright CDP-хелпер с уважением `CONNECTOME_CDP_URL`), `/sync/auto*`, `/import/{chatgpt,deepseek,perplexity}`, `/providers`, `/providers/health`, `/sync/status`, облачный синк Filen E2EE / WebDAV / Nextcloud.
    - AI: `/ai/config`, `/ai/models`, `/ai/agent`, `/ai/ask`, `/ai/synthesize`, `/ai/batch-tag/{preview,apply}`, `/ai/chat/{id}/{action,fork,continue}`, `/ai/embeddings/{status,rebuild}`.
    - Проекты: `/projects`, `/projects/inbox`, `/projects/merge`, `/projects/{id}/chats` и сопутствующие маршруты синтеза и назначения чатов.
- **CLI-агенты (`crates/ai/src/cli_agents.rs`):** ответы в чате через установленные `agy`, `codex` и `claude`. Каждый ход – отдельный headless-процесс, история передаётся из архива через stdin. По запросу (`use_mcp`) Claude Code получает MCP-сервер на один процесс: `connectome-server` или десктопное приложение, запущенные с аргументом `mcp-agent-gateway`, отдают только инструменты с `expose_to_agent`. REST: `GET /api/v1/ai/cli`, `POST /api/v1/ai/cli/chat`; установка через winget и вход – только в десктопном приложении.
- **MCP-шлюз (`crates/ai/src/gateway`):** клиент внешних MCP-серверов (`stdio` и Streamable HTTP). Разрешённые пользователем инструменты публикуются как `<сервер>__<инструмент>` через `connectome-mcp`, `POST /mcp` и, при отдельном разрешении, встроенному агенту. Настройки – `<LOCAL_CACHE_DIR>/mcp_servers.json`, журнал вызовов без аргументов – `mcp_calls.jsonl`. REST: `/api/v1/mcp/servers`, `/api/v1/mcp/servers/{id}/probe`.
- **Встроенный MCP-сервер (`crates/mcp`):**
  - JSON-RPC 2.0 по `stdio` (`initialize`, `ping`, `tools/list`, `tools/call`) с логированием строго в `stderr` и таймаутом 30с. Режим записи управляется флагом `--allow-write`.
  - Инструменты:
    - Чтение и поиск: `search_chats`, `read_chat`, `list_tags`, `get_related_chats`.
    - Проекты и паспорта: `list_projects`, `get_project`, `list_inbox_chats`, `list_all_passports`, `list_chats_needing_passport`, `get_chat_project_context`.
    - Запись и пересборка (с `--allow-write`): `upsert_chat_passports`, `apply_project_plan`, `assign_chat_to_project`, `rebuild_graph`, `add_tags`, `append_note`.

## 7. `extractors/bulk-cdp` — Сборщик истории (TypeScript + Playwright)
- Подключение к уже открытому Chrome по CDP (`--remote-debugging-port=9222`) для работы в живой сессии пользователя без капч и хранения паролей.
- Абстракция `ProviderAdapter` (`src/adapters/adapter.ts`) с реализациями для **Google Gemini** (`gemini.ts`), **ChatGPT** (`chatgpt.ts`), **DeepSeek** (`deepseek.ts`) и **Perplexity** (`perplexity.ts`).
- **Гибридный сбор для Gemini:**
  - Перехват сетевых RPC `batchexecute` (`MaZiqc` для списка чатов, `hNvQHb` для веток и сырого Markdown).
  - DOM-fallback для извлечения интерактивных блоков Canvas, динамических SVG/HTML-виджетов и их исходного кода.
  - Аутентифицированное скачивание прикреплённых и сгенерированных файлов.
- **Режимы работы:** инкрементальная синхронизация по `updated_at`, чекпоинты с resume после сбоя, экспоненциальный backoff, флаг `--save-fixture <chat_id>` для выгрузки тест-фикстур и сохранение сырых дампов в `.raw.json.zst`.

---

# Инженерные требования к коду
- Строгая типизация в Rust (`serde`, `thiserror`, `tracing`), без `.unwrap()` в рабочем коде (`crates/*` и `apps/desktop/src/`).
- Полное разделение бизнес-логики (`crates/*`) от оболочек (`apps/desktop` и `crates/server`).
- Проверка всех относительных путей архива через `ArchiveStore::resolve_safe`.
- Никакой телеметрии и скрытых внешних сетевых запросов (внешний трафик — только явная синхронизация, скачивание вложений, Vendor Harvester и настроенные пользователем LLM API).
- Все изменения схемы и парсеров покрываются тестами; актуальный список команд проверки — в [AGENTS.md](./AGENTS.md).

---

# Статус реализации по фазам

- **Фаза 0 (Проектирование и скелет):** ✅ Выполнена.
- **Фаза 1 (`extractors/bulk-cdp`):** ✅ Выполнена (адаптеры Gemini и ChatGPT).
- **Фаза 2 (`crates/core`, `crates/widgets`, `crates/index`):** ✅ Выполнена (включая парсеры Gemini/ChatGPT/MyActivity, схему индекса v7, проекты, паспорта, контуры и фасеты).
- **Фаза 3 (`apps/ui`, `apps/desktop`):** ✅ Выполнена (монохромный графитовый UI с 3D `BrainField`, WebGL-граф с семантическим зумом, проекты, статистика, медиа-галерея, мультиаккаунты и мультипровайдеры).
- **Фаза 4 (`crates/server`, `crates/mcp`, PWA):** ✅ Выполнена (включая AI- и project-маршруты и 16 MCP-инструментов).
- **Фаза 5 (AI-слой, гибридный поиск и ChatGPT):** ✅ Выполнена (`crates/ai`, общий реестр инструментов для `agent_turn` и MCP, LLM Wiki `wiki/{INDEX,LOG}.md`, валидация качества планов контуров, авто-обнаружение Ollama/LM Studio и профиль OpenCode zero-retention).
- **Фаза 6 (Авто-синхронизация, Antigravity, File-First контуры, Умный граф, Remote MCP, DeepSeek/Perplexity):** ✅ Выполнена (Fast Delta Sync с early-stop + `AutoSyncScheduler` + тихий авто-подхват в `gemini_pane.rs`; read-only импорт Antigravity из `transcript_full.jsonl` и `conversation_summaries.db` для старых `.pb`; File-First синхронизация `projects/<id>.json` и `passports/<chat_id>.json` с приоритетом `is_manual=1`; взвешенное обнаружение сообществ/мостов и `shared_facet` в графе; `POST /mcp` Streamable HTTP с Bearer-авторизацией и read-only по умолчанию; **полный паритет синхронизации DeepSeek и Perplexity** с Gemini/ChatGPT: клиенты, автоопределение email/логина в ChatGPT/DeepSeek/Perplexity + отдельное поле `email` в Gemini, WebView-вход в десктопе, **серверный CDP-логин** для всех 4 провайдеров через `extractors/bulk-cdp/src/login.ts` без новых Rust-зависимостей, честная детекция Cloudflare/CAPTCHA и авто-пауза).
- **Фаза 7 (Индекс v8, WebDAV/Nextcloud, Мультиаккаунты, Archive Doctor, Obsidian ZIP, Rich-карточки, CI):** ✅ Выполнена (схема индекса v8 с аналитикой токенов и Wrapped; бэкенд и UI для **WebDAV / Nextcloud**; `ru`/`en` i18n и project scope; **мультиаккаунты** для ChatGPT, DeepSeek и Perplexity с обходом всех аккаунтов в авто-синке и health-check; расширенный read-only **Archive Doctor** с проверкой `content_hash`, рекурсивным сканом, ссылками `passports`, списками orphan-блобов и полным UI-отчётом; экспорт проектов в **Obsidian ZIP**; rich-карточки для Perplexity/DeepSeek/Antigravity и безопасный предпросмотр HTML/SVG; парсеры Claude и read-only CLI-сессий; **GitHub Actions CI** с `check:i18n` и Playwright smoke-тестом; подпись Android APK v3/v3.1 key rotation; пререлиз `v0.3.1-rc.4`).
- **В планах (опционально):** ⏭️ Полный синк и UI-карточки Claude, авто-импорт локальных CLI-сессий, Android Share Intent ([docs/android-share-intent-design.md](./docs/android-share-intent-design.md)), проверка DeepSeek/Perplexity на долговременной ротации Cloudflare `cf_clearance`, уточнение `MyActivity`.
