import { useEffect, useState } from "react";
import { Copy, Plug, Plus, RefreshCw, Trash2 } from "lucide-react";
import type { ApiClient } from "../api/client";
import type { AppConfig, McpServerConfig, McpToolInfo } from "../api/types";

/** Editable form of a server: lists and maps are kept as raw text while the user types. */
interface Draft {
  key: number;
  id: string;
  enabled: boolean;
  kind: "stdio" | "http";
  command: string;
  args: string;
  cwd: string;
  url: string;
  /** Env variables (stdio) or headers (http), one `NAME=value` per line. */
  secrets: string;
  enabledTools: string[];
  exposeToAgent: boolean;
  timeoutSec: number;
}

let nextKey = 1;

function emptyDraft(kind: Draft["kind"]): Draft {
  return {
    key: nextKey++,
    id: "",
    enabled: true,
    kind,
    command: "",
    args: "",
    cwd: "",
    url: "",
    secrets: "",
    enabledTools: [],
    exposeToAgent: false,
    timeoutSec: 60,
  };
}

function toDraft(s: McpServerConfig, key?: number): Draft {
  const t = s.transport;
  const secrets = t.type === "stdio" ? t.env : t.headers;
  return {
    ...emptyDraft(t.type),
    key: key ?? nextKey++,
    id: s.id,
    enabled: s.enabled,
    command: t.type === "stdio" ? t.command : "",
    args: t.type === "stdio" ? t.args.join("\n") : "",
    cwd: t.type === "stdio" ? (t.cwd ?? "") : "",
    url: t.type === "http" ? t.url : "",
    secrets: Object.entries(secrets)
      .map(([k, v]) => `${k}=${v}`)
      .join("\n"),
    enabledTools: s.enabled_tools,
    exposeToAgent: s.expose_to_agent,
    timeoutSec: s.timeout_sec,
  };
}

function toServer(d: Draft): McpServerConfig {
  const secrets: Record<string, string> = {};
  for (const line of d.secrets.split("\n")) {
    if (!line.trim()) continue;
    const eq = line.indexOf("=");
    if (eq < 1) {
      // The line itself may be a secret, so it is not repeated in the message.
      throw new Error(`Сервер «${d.id}»: каждая переменная или заголовок должны быть вида ИМЯ=значение`);
    }
    secrets[line.slice(0, eq).trim()] = line.slice(eq + 1).trim();
  }
  return {
    id: d.id.trim(),
    enabled: d.enabled,
    transport:
      d.kind === "stdio"
        ? {
            type: "stdio",
            command: d.command.trim(),
            args: d.args.split("\n").filter((a) => a !== ""),
            env: secrets,
            cwd: d.cwd.trim() || null,
          }
        : { type: "http", url: d.url.trim(), headers: secrets },
    enabled_tools: d.enabledTools,
    expose_to_agent: d.exposeToAgent,
    timeout_sec: d.timeoutSec,
  };
}

export function McpGatewaySection({
  client,
  config,
}: {
  client: ApiClient;
  config: AppConfig | null;
}) {
  const [drafts, setDrafts] = useState<Draft[]>([]);
  const [active, setActive] = useState(true);
  const [canEditStdio, setCanEditStdio] = useState(false);
  const [toolsByKey, setToolsByKey] = useState<Record<number, McpToolInfo[]>>({});
  const [loaded, setLoaded] = useState(false);
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let mounted = true;
    client
      .getMcpServers()
      .then((view) => {
        if (!mounted) return;
        setDrafts(view.config.servers.map((s) => toDraft(s)));
        setActive(view.active);
        setCanEditStdio(view.can_edit_stdio);
        setLoaded(true);
      })
      .catch((err) => {
        if (mounted) setError(err instanceof Error ? err.message : String(err));
      });
    return () => {
      mounted = false;
    };
  }, [client]);

  const patch = (key: number, change: Partial<Draft>) =>
    setDrafts((prev) => prev.map((d) => (d.key === key ? { ...d, ...change } : d)));

  const run = async (job: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    setStatus(null);
    try {
      await job();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const save = async () => {
    const view = await client.saveMcpServers({ servers: drafts.map(toServer) });
    setDrafts(view.config.servers.map((s, i) => toDraft(s, drafts[i]?.key)));
  };

  const handleSave = () =>
    run(async () => {
      await save();
      setStatus("MCP-серверы сохранены. Чтобы внешний агент увидел изменения, переподключите его.");
    });

  const handleProbe = (d: Draft) =>
    run(async () => {
      await save();
      setStatus(`Подключаюсь к «${d.id}»...`);
      const tools = await client.probeMcpServer(d.id.trim());
      setToolsByKey((prev) => ({ ...prev, [d.key]: tools }));
      setStatus(`«${d.id}»: инструментов – ${tools.length}. Отметьте нужные и сохраните.`);
    });

  const handleCopy = () =>
    run(async () => {
      const snippet = {
        mcpServers: {
          connectome: {
            command: "connectome-mcp",
            args: [
              "--archive-dir",
              config?.archive_dir ?? "<ARCHIVE_DIR>",
              "--cache-dir",
              config?.local_cache_dir ?? "<CACHE_DIR>",
            ],
          },
        },
      };
      await navigator.clipboard.writeText(JSON.stringify(snippet, null, 2));
      setStatus("Конфиг скопирован. При необходимости укажите полный путь к connectome-mcp.");
    });

  const toggleTool = (d: Draft, name: string, on: boolean) =>
    patch(d.key, {
      enabledTools: on ? [...d.enabledTools, name] : d.enabledTools.filter((t) => t !== name),
    });

  const locked = busy || !active || !loaded;

  return (
    <div className="gemini-sync-card">
      <div className="gemini-sync-header">
        <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
          <Plug size={16} />
          <strong>Внешние MCP-серверы (шлюз)</strong>
        </div>
      </div>
      <p className="stat-label">
        Разрешённые инструменты доступны через MCP Connectome (agy, Claude и другие клиенты) под
        именами вида «сервер__инструмент». Настройки и ключи хранятся в локальном кэше, не в архиве.
      </p>
      {!active && (
        <div className="error-banner">
          Шлюз выключен: сервер запущен без авторизации (--no-auth).
        </div>
      )}

      {drafts.map((d) => {
        const stdioLocked = d.kind === "stdio" && !canEditStdio;
        const known = toolsByKey[d.key] ?? [];
        const rows: McpToolInfo[] = [
          ...known,
          ...d.enabledTools
            .filter((name) => !known.some((t) => t.name === name))
            .map((name) => ({ name, description: "", read_only_hint: false })),
        ];
        return (
          <div key={d.key} className="ai-profile-card">
            <div className="ai-profile-head">
              <input
                className="ai-profile-name"
                value={d.id}
                placeholder="id, например github"
                aria-label="Идентификатор сервера"
                disabled={locked || stdioLocked}
                onChange={(e) => patch(d.key, { id: e.target.value })}
              />
              <button
                type="button"
                className="btn-secondary"
                disabled={locked || !d.id.trim()}
                onClick={() => void handleProbe(d)}
              >
                <RefreshCw size={13} />
                <span>Инструменты</span>
              </button>
              <button
                type="button"
                className="icon-btn"
                title="Удалить сервер"
                disabled={locked}
                onClick={() => setDrafts((prev) => prev.filter((x) => x.key !== d.key))}
              >
                <Trash2 size={14} />
              </button>
            </div>

            <div className="mcp-server-fields">
              {d.kind === "stdio" ? (
                <>
                  <input
                    className="ai-input"
                    value={d.command}
                    placeholder="Команда, например npx"
                    aria-label="Команда"
                    disabled={locked || stdioLocked}
                    onChange={(e) => patch(d.key, { command: e.target.value })}
                  />
                  <input
                    className="ai-input"
                    value={d.cwd}
                    placeholder="Рабочая папка (опц.)"
                    aria-label="Рабочая папка"
                    disabled={locked || stdioLocked}
                    onChange={(e) => patch(d.key, { cwd: e.target.value })}
                  />
                  <textarea
                    className="ai-input"
                    rows={3}
                    value={d.args}
                    placeholder="Аргументы, по одному на строку"
                    aria-label="Аргументы"
                    disabled={locked || stdioLocked}
                    onChange={(e) => patch(d.key, { args: e.target.value })}
                  />
                </>
              ) : (
                <input
                  className="ai-input"
                  value={d.url}
                  placeholder="https://example.com/mcp"
                  aria-label="URL"
                  disabled={locked}
                  onChange={(e) => patch(d.key, { url: e.target.value })}
                />
              )}
              <textarea
                className="ai-input"
                rows={3}
                value={d.secrets}
                spellCheck={false}
                placeholder={
                  d.kind === "stdio"
                    ? "Переменные окружения: ИМЯ=значение"
                    : "HTTP-заголовки: Authorization=Bearer ..."
                }
                aria-label={d.kind === "stdio" ? "Переменные окружения" : "HTTP-заголовки"}
                disabled={locked || stdioLocked}
                onChange={(e) => patch(d.key, { secrets: e.target.value })}
              />
            </div>
            {stdioLocked && (
              <span className="stat-label">
                Команды запуска нельзя менять через веб: используйте десктоп или mcp_servers.json.
              </span>
            )}

            <div className="mcp-check-list">
              <label>
                <input
                  type="checkbox"
                  checked={d.enabled}
                  disabled={locked}
                  onChange={(e) => patch(d.key, { enabled: e.target.checked })}
                />
                <span>Включён</span>
              </label>
              <label>
                <input
                  type="checkbox"
                  checked={d.exposeToAgent}
                  disabled={locked}
                  onChange={(e) => patch(d.key, { exposeToAgent: e.target.checked })}
                />
                <span>
                  Доступен встроенному агенту Connectome (он читает чаты из архива, поэтому не
                  включайте для опасных инструментов)
                </span>
              </label>
            </div>

            {rows.length > 0 && (
              <div className="mcp-check-list mcp-tool-list">
                {rows.map((t) => (
                  <label key={t.name} title={t.description}>
                    <input
                      type="checkbox"
                      checked={d.enabledTools.includes(t.name)}
                      disabled={locked}
                      onChange={(e) => toggleTool(d, t.name, e.target.checked)}
                    />
                    <span>
                      <code>{t.name}</code>
                      {t.read_only_hint && <small> только чтение (по данным сервера)</small>}
                      {t.description && <small> {t.description.slice(0, 140)}</small>}
                    </span>
                  </label>
                ))}
              </div>
            )}
          </div>
        );
      })}

      <div className="settings-actions">
        <button
          type="button"
          className="btn-primary"
          disabled={locked}
          onClick={() => void handleSave()}
        >
          <span>Сохранить MCP</span>
        </button>
        {canEditStdio && (
          <button
            type="button"
            className="btn-secondary"
            disabled={locked}
            onClick={() => setDrafts((prev) => [...prev, emptyDraft("stdio")])}
          >
            <Plus size={14} />
            <span>Команда (stdio)</span>
          </button>
        )}
        <button
          type="button"
          className="btn-secondary"
          disabled={locked}
          onClick={() => setDrafts((prev) => [...prev, emptyDraft("http")])}
        >
          <Plus size={14} />
          <span>HTTP-сервер</span>
        </button>
        <button type="button" className="btn-secondary" disabled={busy} onClick={() => void handleCopy()}>
          <Copy size={14} />
          <span>Конфиг для agy</span>
        </button>
      </div>

      {status && <div className="status-banner">{status}</div>}
      {error && <div className="error-banner">{error}</div>}
    </div>
  );
}
