PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;
PRAGMA synchronous = NORMAL;
PRAGMA busy_timeout = 5000;

CREATE TABLE IF NOT EXISTS meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

-- Метаданные чатов + кэш файлового состояния для инкрементальной синхронизации.
-- *_norm колонки хранят текст с нормализацией "ё/Ё -> е/Е" для полной согласованности
-- с external-content FTS5 (включая snippet() и integrity-check).
CREATE TABLE IF NOT EXISTS chats (
    chat_id            TEXT PRIMARY KEY,
    external_id        TEXT NOT NULL,
    provider           TEXT NOT NULL,
    account_id         TEXT,
    account_label      TEXT,
    title              TEXT NOT NULL,
    title_norm         TEXT NOT NULL,
    custom_title       TEXT,
    custom_title_norm  TEXT NOT NULL DEFAULT '',
    model              TEXT,
    created_at         TEXT NOT NULL,
    updated_at         TEXT NOT NULL,
    source_url         TEXT,
    content_hash       TEXT NOT NULL,
    is_pinned          INTEGER NOT NULL DEFAULT 0,
    message_count      INTEGER NOT NULL DEFAULT 0,
    attachment_count   INTEGER NOT NULL DEFAULT 0,
    widget_count       INTEGER NOT NULL DEFAULT 0,
    chat_mtime_ns      INTEGER NOT NULL,
    chat_size_bytes    INTEGER NOT NULL,
    ann_mtime_ns       INTEGER,
    ann_size_bytes     INTEGER,
    notes_md           TEXT NOT NULL DEFAULT '',
    notes_md_norm      TEXT NOT NULL DEFAULT ''
);

CREATE INDEX IF NOT EXISTS idx_chats_provider ON chats(provider);
CREATE INDEX IF NOT EXISTS idx_chats_account ON chats(provider, account_id);
CREATE INDEX IF NOT EXISTS idx_chats_updated_at ON chats(updated_at DESC);

-- Сообщения для быстрого доступа и external-content FTS5
CREATE TABLE IF NOT EXISTS messages (
    id                 INTEGER PRIMARY KEY AUTOINCREMENT,
    chat_id            TEXT NOT NULL REFERENCES chats(chat_id) ON DELETE CASCADE,
    node_id            TEXT NOT NULL,
    role               TEXT NOT NULL,
    is_active_branch   INTEGER NOT NULL DEFAULT 1,
    timestamp          TEXT,
    thinking           TEXT NOT NULL DEFAULT '',
    thinking_norm      TEXT NOT NULL DEFAULT '',
    content_md         TEXT NOT NULL DEFAULT '',
    content_md_norm    TEXT NOT NULL DEFAULT '',
    input_tokens       INTEGER,
    output_tokens      INTEGER,
    cache_read_tokens  INTEGER,
    UNIQUE(chat_id, node_id)
);

CREATE INDEX IF NOT EXISTS idx_messages_chat_id ON messages(chat_id);

-- External-content FTS5 по сообщениям (O(1) обновление по rowid, без дублирования текста)
CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
    content_md_norm,
    thinking_norm,
    content = 'messages',
    content_rowid = 'id',
    tokenize = 'unicode61 remove_diacritics 0'
);

CREATE TRIGGER IF NOT EXISTS messages_ai AFTER INSERT ON messages BEGIN
    INSERT INTO messages_fts(rowid, content_md_norm, thinking_norm)
    VALUES (new.id, new.content_md_norm, new.thinking_norm);
END;

CREATE TRIGGER IF NOT EXISTS messages_ad AFTER DELETE ON messages BEGIN
    INSERT INTO messages_fts(messages_fts, rowid, content_md_norm, thinking_norm)
    VALUES ('delete', old.id, old.content_md_norm, old.thinking_norm);
END;

CREATE TRIGGER IF NOT EXISTS messages_au AFTER UPDATE ON messages BEGIN
    INSERT INTO messages_fts(messages_fts, rowid, content_md_norm, thinking_norm)
    VALUES ('delete', old.id, old.content_md_norm, old.thinking_norm);
    INSERT INTO messages_fts(rowid, content_md_norm, thinking_norm)
    VALUES (new.id, new.content_md_norm, new.thinking_norm);
END;

-- External-content FTS5 по метаданным и заметкам чата
CREATE VIRTUAL TABLE IF NOT EXISTS chats_fts USING fts5(
    title_norm,
    custom_title_norm,
    notes_md_norm,
    content = 'chats',
    content_rowid = 'rowid',
    tokenize = 'unicode61 remove_diacritics 0'
);

CREATE TRIGGER IF NOT EXISTS chats_ai AFTER INSERT ON chats BEGIN
    INSERT INTO chats_fts(rowid, title_norm, custom_title_norm, notes_md_norm)
    VALUES (new.rowid, new.title_norm, new.custom_title_norm, new.notes_md_norm);
END;

CREATE TRIGGER IF NOT EXISTS chats_ad AFTER DELETE ON chats BEGIN
    INSERT INTO chats_fts(chats_fts, rowid, title_norm, custom_title_norm, notes_md_norm)
    VALUES ('delete', old.rowid, old.title_norm, old.custom_title_norm, old.notes_md_norm);
END;

CREATE TRIGGER IF NOT EXISTS chats_au AFTER UPDATE ON chats BEGIN
    INSERT INTO chats_fts(chats_fts, rowid, title_norm, custom_title_norm, notes_md_norm)
    VALUES ('delete', old.rowid, old.title_norm, old.custom_title_norm, old.notes_md_norm);
    INSERT INTO chats_fts(rowid, title_norm, custom_title_norm, notes_md_norm)
    VALUES (new.rowid, new.title_norm, new.custom_title_norm, new.notes_md_norm);
END;

-- Теги из annotations/
CREATE TABLE IF NOT EXISTS chat_tags (
    chat_id TEXT NOT NULL REFERENCES chats(chat_id) ON DELETE CASCADE,
    tag     TEXT NOT NULL,
    PRIMARY KEY (chat_id, tag)
);

CREATE INDEX IF NOT EXISTS idx_chat_tags_tag ON chat_tags(tag);

-- Рёбра графа связей.
-- Для неориентированных рёбер (все кроме 'manual') канонический порядок: source_chat_id < target_chat_id.
CREATE TABLE IF NOT EXISTS graph_edges (
    source_chat_id TEXT NOT NULL REFERENCES chats(chat_id) ON DELETE CASCADE,
    target_chat_id TEXT NOT NULL REFERENCES chats(chat_id) ON DELETE CASCADE,
    edge_type      TEXT NOT NULL, -- 'semantic' | 'manual' | 'tag' | 'same_project' | 'shared_facet' | 'shared_entity' | 'shared_topic' | 'continuation'
    weight         REAL NOT NULL,
    label          TEXT,
    PRIMARY KEY (source_chat_id, target_chat_id, edge_type),
    CHECK (edge_type = 'manual' OR source_chat_id < target_chat_id)
);

CREATE INDEX IF NOT EXISTS idx_graph_edges_target ON graph_edges(target_chat_id);

-- Локальные векторы сообщений (для гибридного поиска и семантического отбора)
CREATE TABLE IF NOT EXISTS embedding_meta (
    chat_id      TEXT NOT NULL REFERENCES chats(chat_id) ON DELETE CASCADE,
    node_id      TEXT NOT NULL,
    chunk_idx    INTEGER NOT NULL DEFAULT 0,
    role         TEXT NOT NULL DEFAULT '',
    model_name   TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    dim          INTEGER NOT NULL,
    vector_blob  BLOB NOT NULL,
    PRIMARY KEY (chat_id, node_id, chunk_idx, model_name)
);

CREATE INDEX IF NOT EXISTS idx_embedding_meta_model ON embedding_meta(model_name);

-- Кэш Map-выжимок и извлечённых цитат для Scoped Map-Reduce (привязан к content_hash)
CREATE TABLE IF NOT EXISTS ai_chat_summaries (
    chat_id      TEXT NOT NULL REFERENCES chats(chat_id) ON DELETE CASCADE,
    content_hash TEXT NOT NULL,
    model_name   TEXT NOT NULL,
    summary_json TEXT NOT NULL,
    updated_at   TEXT NOT NULL,
    PRIMARY KEY (chat_id, content_hash, model_name)
);

-- Проекты / Сферы / Состояния верхнего уровня
CREATE TABLE IF NOT EXISTS projects (
    id                TEXT PRIMARY KEY,
    name              TEXT NOT NULL,
    kind              TEXT NOT NULL DEFAULT 'project' CHECK (kind IN ('project', 'sphere', 'state')),
    summary           TEXT NOT NULL DEFAULT '',
    status            TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'paused', 'done', 'ongoing')),
    anchors_json      TEXT NOT NULL DEFAULT '[]',
    domains_json      TEXT NOT NULL DEFAULT '[]',
    is_manual         INTEGER NOT NULL DEFAULT 0,
    first_activity_at INTEGER,
    last_activity_at  INTEGER,
    created_at        INTEGER NOT NULL,
    updated_at        INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_projects_kind ON projects(kind);
CREATE INDEX IF NOT EXISTS idx_projects_status ON projects(status);
CREATE INDEX IF NOT EXISTS idx_projects_last_activity ON projects(last_activity_at DESC);

-- Кэш Map-паспортов чатов (привязан к content_hash и passport_version)
CREATE TABLE IF NOT EXISTS chat_passports (
    chat_id            TEXT PRIMARY KEY REFERENCES chats(chat_id) ON DELETE CASCADE,
    content_hash       TEXT NOT NULL,
    passport_version   INTEGER NOT NULL DEFAULT 1,
    intent             TEXT NOT NULL,
    project_hint       TEXT,
    artifacts_json     TEXT NOT NULL DEFAULT '[]',
    domains_json       TEXT NOT NULL DEFAULT '[]',
    continuations_json TEXT NOT NULL DEFAULT '[]',
    facets_json        TEXT NOT NULL DEFAULT '[]',
    is_one_off         INTEGER NOT NULL DEFAULT 0,
    updated_at         INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_chat_passports_one_off ON chat_passports(is_one_off);

-- Связь чат <-> контур (1 primary + несколько facet)
CREATE TABLE IF NOT EXISTS chat_projects (
    chat_id      TEXT NOT NULL REFERENCES chats(chat_id) ON DELETE CASCADE,
    project_id   TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    role         TEXT NOT NULL DEFAULT 'primary' CHECK (role IN ('primary', 'facet')),
    context_note TEXT,
    confidence   REAL NOT NULL DEFAULT 1.0,
    is_manual    INTEGER NOT NULL DEFAULT 0,
    source       TEXT NOT NULL CHECK (source IN ('reduce', 'incremental', 'manual')),
    updated_at   INTEGER NOT NULL,
    PRIMARY KEY (chat_id, project_id)
);

CREATE INDEX IF NOT EXISTS idx_chat_projects_project ON chat_projects(project_id);
CREATE INDEX IF NOT EXISTS idx_chat_projects_role ON chat_projects(role);

-- Эмбеддинги паспортов проектов (name + summary + anchors)
CREATE TABLE IF NOT EXISTS project_embeddings (
    project_id    TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    model_name    TEXT NOT NULL,
    passport_hash TEXT NOT NULL,
    dim           INTEGER NOT NULL,
    vector_blob   BLOB NOT NULL,
    updated_at    INTEGER NOT NULL,
    PRIMARY KEY (project_id, model_name)
);

-- Эмбеддинги паспортов чатов (intent + project_hint + artifacts)
CREATE TABLE IF NOT EXISTS chat_passport_embeddings (
    chat_id      TEXT NOT NULL REFERENCES chats(chat_id) ON DELETE CASCADE,
    model_name   TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    dim          INTEGER NOT NULL,
    vector_blob  BLOB NOT NULL,
    updated_at   INTEGER NOT NULL,
    PRIMARY KEY (chat_id, model_name)
);
