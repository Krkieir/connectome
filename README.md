<div align="center">

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./docs/logo-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="./docs/logo-light.png" />
    <img src="./docs/logo-dark.png" alt="Connectome logo" width="120" height="120" />
  </picture>
</p>

# Connectome

**Локальная offline-first система для выгрузки, хранения, AI-анализа и визуализации истории диалогов с нейросетями**

[![Version 0.3.1-rc.4](https://img.shields.io/badge/Version-0.3.1--rc.4-0a0a0a?style=flat-square)](./Cargo.toml)
[![Rust 1.85+](https://img.shields.io/badge/Rust-1.85%2B-111111?style=flat-square&logo=rust&logoColor=white)](./Cargo.toml)
[![Tauri v2](https://img.shields.io/badge/Tauri-v2%20Desktop%20%2B%20Android-1f1f1f?style=flat-square&logo=tauri&logoColor=white)](./apps/desktop/tauri.conf.json)
[![React 19](https://img.shields.io/badge/React-19-2b2b2b?style=flat-square&logo=react&logoColor=white)](./apps/ui/package.json)
[![SQLite FTS5](https://img.shields.io/badge/SQLite-FTS5%20%2B%20v8-383838?style=flat-square&logo=sqlite&logoColor=white)](./crates/index/schema.sql)
[![MCP](https://img.shields.io/badge/MCP-stdio%20%7C%20HTTP-454545?style=flat-square)](./crates/mcp/src/lib.rs)
[![License: MIT](https://img.shields.io/badge/License-MIT-555555?style=flat-square)](./Cargo.toml)

<p>
  <a href="#интерфейс">Интерфейс</a> •
  <a href="#возможности">Возможности</a> •
  <a href="#android">Android</a> •
  <a href="#провайдеры">Провайдеры</a> •
  <a href="#архитектура">Архитектура</a> •
  <a href="#быстрый-старт">Быстрый старт</a> •
  <a href="#mcp-сервер">MCP</a> •
  <a href="#документация">Документация</a>
</p>

</div>

---

**Connectome** (`aichatparse`) собирает ваши чаты из веб-интерфейсов ИИ в единый долговечный **File-First** архив, строит пересобираемый локальный индекс с гибридным поиском, графом связей и аналитикой токенов, изолированно рендерит интерактивные HTML/SVG/Canvas-виджеты и работает на **Windows/Linux/macOS**, в браузере (**PWA**) и на **Android** — со встроенным **MCP-сервером** и облачной синхронизацией **Filen E2EE / WebDAV / Nextcloud**.

> **Главный принцип:** `<ARCHIVE_DIR>` содержит только независимые JSON-файлы, Markdown-файлы LLM Wiki и неизменяемые бинарники с именами по SHA-256. База данных `cache.sqlite` и её WAL-журналы живут строго вне архива, поэтому папку можно безопасно синхронизировать через **Filen E2EE**, **WebDAV / Nextcloud** или **Syncthing**.

<p align="center">
  <img src="./docs/screenshots/multi-device.png" alt="Connectome v0.3 — мультидевайс-превью: Desktop (Tauri v2), Tablet (PWA) и Android (Native APK)" width="100%" />
</p>

<p align="center">
  <sub><b>Мультидевайс-превью:</b> единая монохромная OLED-тема на десктопе, планшете и Android-смартфоне.</sub>
</p>

---

## Интерфейс

<table>
  <tr>
    <td width="50%" align="center">
      <img src="./docs/screenshots/chat.png" alt="Просмотр диалога: Thinking, формулы KaTeX и таблицы с экспортом" />
      <br /><sub><b>Диалог</b> — рассуждения <code>Thinking</code>, формулы KaTeX и таблицы (экспорт MD/CSV)</sub>
    </td>
    <td width="50%" align="center">
      <img src="./docs/screenshots/chat-widget.png" alt="Изолированный офлайн Canvas-виджет и вложения" />
      <br /><sub><b>Виджеты и медиа</b> — изолированный офлайн Canvas (<code>connect-src 'none'</code>)</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <img src="./docs/screenshots/stats.png" alt="Статистика архива v8: Wrapped, оценка API и тепловая карта активности" />
      <br /><sub><b>Статистика и Wrapped</b> — оценка стоимости токенов, тепловая карта за 53 недели и ритм</sub>
    </td>
    <td width="50%" align="center">
      <img src="./docs/screenshots/media.png" alt="Медиа-галерея архива" />
      <br /><sub><b>Медиа-галерея</b> — все вложения архива с поиском и фильтрацией</sub>
    </td>
  </tr>
</table>

<details>
<summary><b>Главная страница (тёмная OLED и светлая темы)</b></summary>
<p align="center">
  <img src="./docs/screenshots/home.png" alt="Connectome — главная страница с 3D-полем BrainField в тёмной OLED-теме" width="100%" />
</p>
<p align="center">
  <img src="./docs/screenshots/home-light.png" alt="Connectome — главная страница в светлой теме" width="100%" />
</p>
</details>

<details>
<summary><b>Мобильный интерфейс (Android / PWA)</b></summary>
<p align="center">
  <img src="./docs/screenshots/mobile-home.png" alt="Connectome Mobile — главная страница с 3D BrainField и плавающими пилюлями композера" width="280" />
</p>
<p align="center">
  <sub><i>Адаптивная вёрстка в стиле Material 3 / OLED: плавающие пилюли провайдера и модели, динамические монохромные значки моделей и тактильный жест long-press scrub на <code>BrainField</code>.</i></sub>
</p>
</details>

<p align="center">
  <sub><i>Все скриншоты сняты на демонстрационном архиве с синтетическими данными — без персональной информации.</i></sub>
</p>

---

## Возможности

| Направление | Что умеет система |
| --- | --- |
| **Полная сохранность диалогов** | Деревья сообщений и ветвления (`BTreeMap`), блоки рассуждений `Thinking`, вложения, документы, immersive-карточки и интерактивные виджеты. Неожиданные поля провайдера не отбрасываются, а сохраняются в `unknown_blocks`. |
| **Безопасные правки пользователя** | Жёсткое разделение `chats/` (владеет импортёр) и `annotations/` (теги, заметки, пины, кастомные названия, ручные рёбра графа). Повторная синхронизация никогда не перезаписывает ваши заметки. |
| **Вечный офлайн для виджетов** | `Vendor Harvester` выкачивает внешние CDN-скрипты и стили в `assets/vendor/<sha256>`, переписывает ссылки через `lol_html` и рендерит HTML/SVG/Canvas в изолированном HTTP-origin (`127.0.0.1:0` + токен + `connect-src 'none'`). |
| **Поиск, граф и 3D-поле** | Гибридный поиск (SQLite FTS5 с нормализацией `ё → е` + векторные эмбеддинги с RRF), WebGL-граф связей (`sigma.js` + `graphology` + ForceAtlas2) с обзором проектов, сообществами и мостами, а также интерактивное 3D-поле чатов `BrainField` (с жестом long-press scrub на сенсорных экранах). |
| **Аналитика v8 и Wrapped** | Точный учёт токенов (`input` / `output` / `cache_read`), оценка стоимости в API по тарифам моделей (с учётом кириллицы), тепловая карта за 53 недели, ритм по часам, интерактивные графики и карточка **Connectome Wrapped** (экспорт в PNG и Markdown). |
| **Контуры и LLM Wiki** | 4-слойные проекты, паспорта чатов, многослойные контуры (`project` / `sphere` / `state`), Inbox и компактный индекс `wiki/{INDEX,LOG}.md`. Ручные привязки (`is_manual=1`) имеют приоритет при конфликтах. |
| **Встроенный AI и CLI-агенты** | Универсальный `LlmClient` (OpenAI-compatible / Anthropic / Gemini + SSE, Ollama / LM Studio), RAG-ответы, автономный агент, Scoped Map-Reduce и работа через локальные CLI (**Antigravity**, **Codex**, **Claude Code**, **OpenCode**) с мультиаккаунтами, выбором модели и динамическими значками моделей. |
| **Диагностика и экспорт** | Read-only **Archive Doctor** (проверка SHA-256, `content_hash`, рекурсивный обход медиа/vendor/виджетов, ссылки `passports/*.json`, сводка `unknown_blocks` с ключами, экспорт JSON-отчёта) и экспорт проектов в **Obsidian ZIP**. |
| **Синхронизация и обновления** | Встроенные клиенты **Filen E2EE** и **WebDAV / Nextcloud** (вкладка «Облако» в настройках, дебаунс-автосинк при изменениях и при возврате в приложение), поддержка **Syncthing**, **мультиаккаунты** для Gemini, ChatGPT, DeepSeek и Perplexity, а также автообновление через GitHub Releases. |
| **Мультиплатформенность** | Автономный десктоп и **Android APK** на **Tauri v2**, единый **React 19** UI в монохромной OLED-теме (светлая/тёмная, split-бандлы, ленивый Mermaid, мемоизированный Markdown) и нативный `connectome-server` со встроенным PWA (`rust-embed`). |
| **Интеграция с агентами** | Встроенный **MCP-сервер** (`stdio` и Bearer-защищённый Streamable HTTP `POST /mcp`) и шлюз к внешним MCP-серверам с гранулярным выбором инструментов. По умолчанию — только чтение. |

---

## Android

Connectome поставляется как нативное **Android-приложение** на базе **Tauri v2 Mobile** — с тем же Rust-ядром (`connectome-core`, `connectome-index`, `connectome-ai`, `connectome-widgets`) и общим React UI:

- **Мобильный интерфейс:** адаптивные иконки лаунчера, OLED-палитра, плавающие пилюли провайдера/модели в композере, свайп-меню, оптимизированные списки и быстрый просмотр чатов.
- **Локальная среда и WebView:** локальный `cache.sqlite` во внутреннем хранилище приложения, медиа через `archive-media.localhost` (с поддержкой Range 206), изолированный `WidgetServer`, встроенная панель Gemini и нативные окна входа `WebView`.
- **CLI-агенты без `proot`:** нативный **Termux Bionic** рантайм (`targetSdk = 28`, встроенный Rust `.deb`-установщик) для `antigravity`, `codex`, `claude_code`, `opencode` и локальных `stdio` MCP-серверов.
- **Облако и обновления:** встроенная синхронизация **Filen E2EE** (с автосинком при возврате из фона) и установка обновлений APK прямо из настроек.

Инструкция по сборке, подписи, отладке и известным ограничениям — в [docs/android.md](./docs/android.md).

---

## Провайдеры

| Провайдер | Прямой клиент / Импорт | CDP-адаптер (`bulk-cdp`) | Авторизация |
| --- | --- | --- | --- |
| **Google Gemini** | HTTP-синхронизация (`batchexecute`, курсор, fallback страниц, вложения), Fast Delta Sync | Да (RPC + DOM-fallback для Canvas/виджетов) | Встроенный WebView, серверный CDP-логин, мультиаккаунты (`email`) |
| **ChatGPT** | Прямой клиент + импорт JSON-экспорта | Да | WebView, серверный CDP-логин, мультиаккаунты, автоопределение email |
| **DeepSeek** | Прямой клиент + импорт JSON-экспорта | Да | WebView, серверный CDP-логин, мультиаккаунты, автоопределение аккаунта |
| **Perplexity** | Прямой клиент + импорт JSON-экспорта | Да | WebView, серверный CDP-логин, мультиаккаунты, автоопределение аккаунта |
| **Claude** | Парсер JSON-экспорта (`core`, база без синка) | Парсер (`claude.ts`) | В планах |
| **MyActivity** | Гибридная синхронизация и импорт `MyActivity.json` | — | Через профили Google-аккаунтов |
| **Antigravity** | Read-only импорт из `transcript_full.jsonl` и `conversation_summaries.db` | — | Локальное чтение (без сети) |
| **CLI-сессии** | Read-only парсеры JSONL/JSON для Claude Code, Codex, OpenCode (`core`, база) | — | Локальное чтение |

> Для провайдеров с защитой Cloudflare/CAPTCHA реализована честная детекция и автоматическая пауза синхронизации — пароли не хранятся, обход капч не выполняется.

---

## Архитектура

```mermaid
flowchart LR
    subgraph Sources["Источники данных"]
        P["Gemini / ChatGPT / DeepSeek / Perplexity"]
        CDP["bulk-cdp (Playwright CDP)"]
        AG["MyActivity / Antigravity"]
        CLD["Filen E2EE / WebDAV / Syncthing"]
    end

    subgraph Core["Хранение и обработка"]
        ARC["ARCHIVE_DIR (File-First JSON + SHA-256)"]
        IDX["LOCAL_CACHE_DIR (cache.sqlite v8 + FTS5 + векторы)"]
        WGT["WidgetServer (127.0.0.1:0 + CSP)"]
        AI["connectome-ai (LLM, CLI, Wiki, инструменты)"]
    end

    subgraph Clients["Интерфейсы"]
        DT["connectome-desktop (Windows / Linux / Android)"]
        SRV["connectome-server (REST / SSE / PWA)"]
        MCP["connectome-mcp (stdio / POST /mcp)"]
    end

    P --> ARC
    CDP --> ARC
    AG --> ARC
    CLD <--> ARC
    ARC <-->|"ArchiveWatcher (500 мс) + sync"| IDX
    ARC --> WGT
    IDX <--> AI
    ARC <--> AI
    IDX --> DT
    WGT --> DT
    IDX --> SRV
    WGT --> SRV
    AI --> SRV
    AI --> MCP
    IDX --> MCP
```

<details>
<summary><b>Структура данных на диске (<code>&lt;ARCHIVE_DIR&gt;</code> vs <code>&lt;LOCAL_CACHE_DIR&gt;</code>)</b></summary>

```text
<ARCHIVE_DIR>/                        # Синхронизируется через Filen E2EE / Syncthing
├── manifest.json                     # Метаданные и версия схемы архива
├── chats/<provider>_<id>.json        # Дерево сообщений (обновляет только импортёр)
├── annotations/<provider>_<id>.json  # Теги, заметки, пины, ручные связи графа
├── projects/<id>.json                # File-First контуры (project / sphere / state)
├── passports/<chat_id>.json          # Структурированные паспорта чатов
├── wiki/
│   ├── INDEX.md                      # Компактная карта контуров, кластеров и мостов
│   └── LOG.md                        # Журнал решений и правок
├── assets/
│   ├── media/<sha256>.<ext>          # Вложения и сгенерированные файлы (immutable)
│   └── vendor/<sha256>.<ext>         # Локальный кэш CDN-зависимостей (immutable)
└── widgets/<sha256>.html             # Автономные HTML/SVG/JS-виджеты (immutable)

<LOCAL_CACHE_DIR>/                    # Строго локально (НЕ класть в облако)
├── cache.sqlite                      # Индекс v8 (пересобирается с нуля из ARCHIVE_DIR)
├── config.json                       # archive_dir, Bearer-токен, auth_enabled
├── ai_config.json                    # Провайдеры LLM, эмбеддингов и CLI-агентов
├── mcp_servers.json                  # Настройки внешних MCP-серверов шлюза
├── google_accounts.json              # Профили и сессии аккаунтов Google
├── {chatgpt,deepseek,perplexity}_accounts.json # Мультиаккаунты провайдеров (с миграцией из *_session.json)
├── gemini_list_cursor.json           # Курсор инкрементальной синхронизации
├── connectome-server.log             # Лог headless-сервера
└── raw_archive/                      # Опциональные дампы .raw.json.zst
```

</details>

---

## Быстрый старт

### Требования

- **Rust** `1.85+` (edition `2024`)
- **Node.js** + `npm` (для сборки UI и `bulk-cdp`)
- Опционально: системный **Google Chrome / Chromium** для `bulk-cdp` и серверного CDP-логина
- Для сборки **Linux desktop** (`connectome-desktop`): `libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`, `libssl-dev`, `pkg-config` (Debian/Ubuntu)
- Для сборки **Android APK**: Android SDK, NDK `27.x`, JDK 21 и target `aarch64-linux-android` (подробнее в [docs/android.md](./docs/android.md))

### 1. Установка зависимостей и сборка UI

> [!IMPORTANT]
> Собирайте `apps/ui` **до** компиляции `connectome-server` и `connectome-desktop` — бинарники встраивают `apps/ui/dist` через `rust-embed`.

```bash
npm --prefix apps/ui install
npm --prefix apps/ui run build
```

### 2. Headless веб-сервер (REST / SSE / PWA)

```bash
cargo run -p connectome-server -- \
  --archive-dir ./.archive \
  --cache-dir ./.local_cache
```

По умолчанию сервер слушает `http://127.0.0.1:8080` и автоматически включает авторизацию по Bearer-токену (токен генерируется и выводится в лог при запуске, сохраняется в `<LOCAL_CACHE_DIR>/config.json`). Для доверенной локальной среды можно передать `--no-auth`.

### 3. Десктопное приложение (Tauri v2)

```bash
# Проверка компиляции
cargo check -p connectome-desktop

# Релизная сборка со встроенным UI
cargo build --release -p connectome-desktop --features tauri/custom-protocol
```

### 4. Сборщик истории `bulk-cdp` (Playwright + Chrome CDP)

```bash
npm --prefix extractors/bulk-cdp install
npm --prefix extractors/bulk-cdp run build

# Инкрементальный сбор из открытого Chrome (--remote-debugging-port=9222)
node extractors/bulk-cdp/dist/index.js \
  --cdp-url http://127.0.0.1:9222 \
  --provider gemini \
  --out ./.archive \
  --cache ./.local_cache

# Интерактивный вход для серверного режима (gemini | chatgpt | deepseek | perplexity)
node extractors/bulk-cdp/dist/index.js --login --provider gemini
```

Подробнее о режимах, чекпоинтах и дампе фикстур — в [extractors/bulk-cdp/README.md](./extractors/bulk-cdp/README.md).

---

## MCP-сервер

Connectome работает как MCP-сервер (JSON-RPC 2.0) в двух режимах:

- **Локально (`stdio`)** — бинарник `connectome-mcp` (логи строго в `stderr`, `stdout` — только протокол).
- **Удалённо (`Streamable HTTP`)** — эндпоинт `POST /mcp` в `connectome-server` за Bearer-авторизацией.

Оба режима по умолчанию запущены в **read-only**. Для включения инструментов записи передайте `--allow-write` (для `connectome-mcp`) или `--mcp-allow-write` / `CONNECTOME_MCP_ALLOW_WRITE=1` (для `connectome-server`).

```json
{
  "mcpServers": {
    "connectome": {
      "command": "connectome-mcp",
      "args": [
        "--archive-dir", "/path/to/archive",
        "--cache-dir", "/path/to/cache"
      ]
    }
  }
}
```

<details>
<summary><b>Доступные инструменты (30), ресурсы (5) и промпты (3)</b></summary>

**Чтение и поиск (16, включены всегда):**
`search_chats`, `read_chat`, `list_tags`, `list_recent_chats`, `get_archive_stats`, `get_related_chats`, `get_graph_overview`, `list_projects`, `get_project`, `list_project_chats`, `list_inbox_chats`, `get_chat_project_context`, `list_all_passports`, `list_chats_needing_passport`, `get_wiki_index`, `sync_index`.

**Запись и пересборка (14, только с `--allow-write`):**
`add_tags`, `remove_tags`, `set_custom_title`, `append_note`, `add_manual_link`, `remove_manual_link`, `upsert_chat_passports`, `apply_project_plan`, `assign_chat_to_project`, `update_project`, `merge_projects`, `mark_chat_one_off`, `rebuild_graph`, `append_wiki_log`.

**Ресурсы:**
- `connectome://stats` — сводная статистика архива (`application/json`)
- `connectome://projects` — все контуры (`project` / `sphere` / `state`)
- `connectome://passports` — паспорта и фасеты чатов
- `connectome://wiki/index` — индекс LLM Wiki (`text/markdown`)
- `connectome://wiki/log` — журнал решений и правок (`text/markdown`)

**Промпты:** `inbox_triage`, `project_synthesis`, `weekly_digest`.

</details>

### Antigravity, Codex, Claude Code и OpenCode в чате

В меню рядом со строкой ввода можно выбрать, кто отвечает: встроенный AI или локальный CLI на вашем устройстве (включая **OpenCode**, где бесплатные модели работают без логина). Используется ваш вход в этот CLI, API-ключ в Connectome не нужен.

- Поддерживаются **мультиаккаунты CLI**, выбор модели прямо в композере и настройках (`default_models` + ANSI-безопасное определение доступных моделей), а также динамические монохромные значки семейств моделей.
- Если CLI не установлен, на Windows приложение предложит установку через `winget`, на Android — через встроенный нативный **Termux Bionic** рантайм, а в веб-версии и на других ОС покажет команду.
- Ответы сохраняются в архив. Чат другого провайдера при продолжении копируется в новый чат Connectome.
- CLI не получает доступ к оболочке и файлам компьютера, но при включённой опции «Доступ к архиву» (по умолчанию, только чтение) работает с чатами, тегами и проектами Connectome через универсальный текстовый протокол вызовов инструментов. Изменение тегов, заметок и проектов включается отдельной галочкой «Менять теги и проекты».
- **Claude Code** на десктопе можно дать внешние MCP-серверы: включите «Инструменты MCP» в меню выбора модели. Доступны только отмеченные инструменты серверов с настройкой «Доступен моделям в Connectome». Подключение действует на один ответ, глобальный конфиг Claude Code не читается и не меняется.
- При `--no-auth` эта функция в `connectome-server` выключена.

### Шлюз к внешним MCP-серверам

Connectome может сам подключаться к другим MCP-серверам и отдавать их инструменты своим клиентам (`agy`, Claude Code и др.). В клиенте достаточно прописать один сервер `connectome`.

1. В настройках, в разделе «Внешние MCP-серверы (шлюз)», добавьте команду (`stdio`) или адрес (Streamable HTTP).
2. Нажмите «Инструменты», отметьте нужные и сохраните. Неотмеченные инструменты скрыты, их вызов отклоняется.
3. Запустите `connectome-mcp` с тем же `--cache-dir`, что и у приложения: там лежит `mcp_servers.json`. После изменений переподключите клиент.

Инструменты видны под именами `<сервер>__<инструмент>`, например `github__create_issue`.

- `--allow-write` касается только архива. Внешние инструменты разрешаются поштучно.
- Встроенному агенту и Claude Code в чате они доступны только после отдельного разрешения для сервера.
- Ключи хранятся открытым текстом в локальном кэше и не попадают в архив. В журнал `mcp_calls.jsonl` не пишутся аргументы и ответы.
- Через веб-интерфейс нельзя добавить или изменить команду `stdio`, если не задано `CONNECTOME_MCP_ALLOW_STDIO_CONFIG=1`. При `--no-auth` шлюз в `connectome-server` выключен.
- Не поддерживаются OAuth, старый транспорт HTTP+SSE, а также ресурсы и промпты внешних серверов.

---

## Конфигурация

| Переменная / флаг | Где используется | Назначение |
| --- | --- | --- |
| `CONNECTOME_ARCHIVE_DIR` / `--archive-dir` | `server`, `mcp` | Путь к File-First архиву (`<ARCHIVE_DIR>`) |
| `CONNECTOME_CACHE_DIR` / `--cache-dir` | `server`, `mcp` | Путь к локальному кэшу (`<LOCAL_CACHE_DIR>`) |
| `CONNECTOME_HOST` / `--host` | `server` | Адрес прослушивания (по умолчанию `127.0.0.1`) |
| `CONNECTOME_PORT` / `--port` | `server` | Порт HTTP-сервера (по умолчанию `8080`) |
| `CONNECTOME_TOKEN` | `server` | Фиксированный Bearer-токен (иначе генерируется автоматически) |
| `--no-auth` | `server` | Отключить Bearer-авторизацию |
| `CONNECTOME_MCP_ALLOW_WRITE` / `--mcp-allow-write` | `server` | Разрешить write-инструменты в `POST /mcp` (`1`, `true`, `yes`) |
| `CONNECTOME_MCP_ALLOW_STDIO_CONFIG` | `server` | Разрешить добавлять и менять команды `stdio` шлюза через REST (`1`, `true`, `yes`) |
| `--allow-write` | `mcp` | Разрешить write-инструменты в `stdio`-режиме |
| `CONNECTOME_CDP_URL` | `server`, `bulk-cdp` | URL запущенного Chrome DevTools Protocol |
| `CONNECTOME_CHROME_PATH` | `server`, `bulk-cdp` | Явный путь к исполняемому файлу Chrome/Chromium |
| `CONNECTOME_CDP_PROFILE_DIR` | `server`, `bulk-cdp` | Директория профиля браузера для CDP-логина |
| `CONNECTOME_CDP_HELPER` | `server` | Явный путь к скрипту CDP-хелпера (`login.ts` → `dist/index.js`) |

---

## Структура репозитория

| Путь | Пакет | Описание |
| --- | --- | --- |
| [`crates/core`](./crates/core) | `connectome-core` | Доменная модель (`ChatDocument`, `ChatAnnotation`, `Manifest`), атомарный I/O (`write_atomic`), **Archive Doctor** (`doctor.rs`), парсеры (вкл. Claude и CLI-сессии), клиенты синхронизации и мультиаккаунты (`provider_accounts.rs`), **Filen E2EE / WebDAV / Nextcloud** (`cloud/`), `AutoSync`, экспорт в Markdown, HTML и **Obsidian ZIP** |
| [`crates/widgets`](./crates/widgets) | `connectome-widgets` | Vendor Harvester, HTML-рерайтер (`lol_html`), изолированный Axum-сервер виджетов (`127.0.0.1:0` + токен + CSP) |
| [`crates/index`](./crates/index) | `connectome-index` | `cache.sqlite` **v8**, FTS5 (`ё → е`), `ArchiveWatcher` (debounce 500 мс), File-First синхронизация контуров, граф на `rayon`, векторные эмбеддинги, расчёт стоимости токенов (`pricing.rs`), расширенная аналитика и медиа |
| [`crates/ai`](./crates/ai) | `connectome-ai` | Универсальный `LlmClient`, CLI-агенты (`antigravity`, `codex`, `claude_code`, `opencode`) с мультиаккаунтами и нативным Android Bionic рантаймом, общий реестр инструментов и MCP-шлюз, LLM Wiki, RAG и пайплайн контуров |
| [`crates/mcp`](./crates/mcp) | `connectome-mcp` | JSON-RPC 2.0 MCP-сервер (`stdio` и общий обработчик для `POST /mcp`) |
| [`crates/server`](./crates/server) | `connectome-server` | Headless Axum REST/SSE сервер, `AutoSyncScheduler`, Filen Cloud API, Bearer-авторизация, серверный CDP-логин, встроенный UI (`rust-embed`) |
| [`apps/ui`](./apps/ui) | `connectome-ui` | React 19 + TypeScript + Vite + Sigma.js WebGL-граф, `BrainField`, **Connectome Wrapped**, `ArchiveDoctorPanel`, `ProviderAccountsBar`, `ModelMark`, `ru`/`en` i18n, двойной транспорт (`TauriApiClient` / `HttpApiClient`), адаптивный OLED/Material 3 UI, PWA |
| [`apps/desktop`](./apps/desktop) | `connectome-desktop` | Оболочка Tauri v2 (**Windows / Linux / Android**, единый кроссплатформенный набор функций; macOS в плане паритета), протокол `archive-media://`, встроенное окно Gemini, нативные WebView-логины и Bionic-терминал на Android, автоапдейтер |
| [`extractors/bulk-cdp`](./extractors/bulk-cdp) | `@ai-archive/bulk-cdp` | TypeScript + Playwright сборщик истории по CDP с адаптерами Gemini, ChatGPT, DeepSeek, Perplexity, парсером Claude и хелпером `--login` |

---

## Безопасность и надёжность

- **Никакой телеметрии** — внешний трафик возникает только при явной синхронизации, скачивании вложений, работе Vendor Harvester, проверке обновлений и запросах к настроенным вами LLM/облачным API.
- **Атомарная запись** — все изменения в архиве и конфигах выполняются через `.<name>.tmp` → `sync_all()` → `rename()`.
- **Валидация путей** — относительные пути архива проверяются через `ArchiveStore::resolve_safe`.
- **Изоляция виджетов** — `<iframe sandbox="allow-scripts allow-same-origin">` на отдельном локальном origin с `connect-src 'none'` и `X-Content-Type-Options: nosniff`.
- **Детерминированное хеширование** — `content_hash` считается по каноническому представлению с `BTreeMap` без `updated_at`.
- **Bearer-авторизация** — включена по умолчанию в `connectome-server` (с поддержкой `?token=` для `EventSource`, `<img>` и `<iframe>`).

---

## Разработка и проверка

<details>
<summary><b>Команды верификации перед завершением изменений</b></summary>

```bash
# UI
npm --prefix apps/ui run check:i18n && npm --prefix apps/ui run typecheck && npm --prefix apps/ui run build

# CDP-экстрактор
npm --prefix extractors/bulk-cdp run typecheck
npm --prefix extractors/bulk-cdp run build
npm --prefix extractors/bulk-cdp test

# Rust workspace (headless)
cargo test --workspace --exclude connectome-desktop

# Desktop (при изменениях в apps/desktop или общих крейтах)
cargo check -p connectome-desktop
```

</details>

---

## Документация

- [ARCHITECTURE.md](./ARCHITECTURE.md) — подробная архитектура, спецификация модулей и статус реализации по фазам.
- [docs/android.md](./docs/android.md) — сборка, подпись, отладка и особенности Android-версии (Tauri v2 Mobile + Termux Bionic).
- [docs/releasing.md](./docs/releasing.md) — релизы и пререлизы (подпись Android v3/v3.1 key rotation, Windows zip, GitHub Releases).
- [docs/service-chat-cards-catalog.md](./docs/service-chat-cards-catalog.md) — каталог rich-карточек и встроенных блоков провайдеров.
- [AGENTS.md](./AGENTS.md) — команды, карта кода, инварианты и границы для разработчиков и AI-агентов.
- [crates/index/schema.sql](./crates/index/schema.sql) — SQL-схема индекса `cache.sqlite` v8 (FTS5, граф, проекты, паспорта, векторы, токены).
- [extractors/bulk-cdp/README.md](./extractors/bulk-cdp/README.md) — документация по CDP-экстрактору и выгрузке тест-фикстур.

---

<div align="center">
  <sub>Распространяется под лицензией MIT • Сделано для локального владения своими знаниями</sub>
</div>
