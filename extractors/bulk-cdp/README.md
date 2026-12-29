# `@ai-archive/bulk-cdp`

Сборщик истории чатов через подключение к открытому Chrome по CDP (`--remote-debugging-port=9222`).

## Возможности
- Подключение к живой сессии браузера без хранения паролей и обхода капч.
- Абстракция `ProviderAdapter` (`src/adapters/adapter.ts`): **Google Gemini** (`gemini.ts`), **ChatGPT** (`chatgpt.ts`), **DeepSeek** (`deepseek.ts`), **Perplexity** (`perplexity.ts`) и парсер диалогов **Claude** (`claude.ts`, с каноническим `content_hash`).
- Гибридный сбор для Gemini:
  - Перехват RPC `batchexecute` (`MaZiqc` для списка чатов, `hNvQHb` для веток и сырого Markdown).
  - DOM-fallback для извлечения Canvas, динамических SVG/HTML-виджетов.
  - Аутентифицированное скачивание вложений с дедупликацией по SHA-256.
- Инкрементальная синхронизация, чекпоинты с resume, экспоненциальный backoff, сохранение сырых дампов в `.raw.json.zst`.
- Режим `--save-fixture <chat_id>` для выгрузки анонимизируемой тест-фикстуры в `fixtures/`.

## Использование

```bash
npm install
npm run build

# Обычный инкрементальный сбор:
node dist/index.js --cdp-url http://127.0.0.1:9222 --provider gemini --out ../../.archive --cache ../../.local_cache

# Выгрузка тест-фикстуры конкретного чата:
node dist/index.js --cdp-url http://127.0.0.1:9222 --provider gemini --save-fixture <chat_id>

# Вход через CDP, который использует connectome-server
# (учитывает CONNECTOME_CDP_URL, CONNECTOME_CHROME_PATH, CONNECTOME_CDP_PROFILE_DIR):
node dist/index.js --login --provider <gemini|chatgpt|deepseek|perplexity>
```

## Один тест

```bash
npm run build && node --test dist/test/batchexecute.test.js
```
