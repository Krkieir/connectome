import { useEffect, useState } from "react";
import { ChevronDown, Copy, Plus, RefreshCw, Trash2 } from "lucide-react";
import type { ApiClient } from "../api/client";
import type { AppConfig, McpServerConfig, McpToolInfo } from "../api/types";
import { Menu, MenuItem } from "./Menu";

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
  const [openKey, setOpenKey] = useState<number | null>(null);
  const [active, setActive] = useState(true);
  const [canEditStdio, setCanEditStdio] = useState(false);
  const [toolsByKey, setToolsByKey] = useState<Record<number, McpToolInfo[]>>({});
  const [loaded, setLoaded] = useState(false);
  const [dirty, setDirty] = useState(false);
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

  const edit = (change: (prev: Draft[]) => Draft[]) => {
    setDirty(true);
    setDrafts(change);
  };
  const patch = (key: number, change: Partial<Draft>) =>
    edit((prev) => prev.map((d) => (d.key === key ? { ...d, ...change } : d)));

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
    setDirty(false);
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

  const add = (kind: Draft["kind"]) => {
    const draft = emptyDraft(kind);
    edit((prev) => [...prev, draft]);
    setOpenKey(draft.key);
  };

  return (
    <>
      {!active && (
        <div className="error-banner">
          Шлюз выключен: сервер запущен без авторизации (--no-auth).
        </div>
      )}
      {error && <div className="error-banner">{error}</div>}
      {status && <div className="status-banner">{status}</div>}

      <section className="ct-setting">
        <div className="ct-setting-head">
          <h3>Внешние серверы</h3>
          {canEditStdio ? (
            <Menu
              title="Добавить сервер"
              buttonClassName="btn-secondary"
              trigger={
                <>
                  <Plus size={15} />
                  <span>Добавить</span>
                </>
              }
            >
              {(close) => (
                <>
                  <MenuItem
                    label="Команда на этом компьютере"
                    hint="stdio, например npx"
                    disabled={locked}
                    onClick={() => {
                      close();
                      add("stdio");
                    }}
                  />
                  <MenuItem
                    label="Сервер по адресу"
                    hint="HTTP"
                    disabled={locked}
                    onClick={() => {
                      close();
                      add("http");
                    }}
                  />
                </>
              )}
            </Menu>
          ) : (
            <button
              type="button"
              className="btn-secondary"
              disabled={locked}
              onClick={() => add("http")}
            >
              <Plus size={15} />
              <span>Добавить</span>
            </button>
          )}
        </div>
        <p>
          Их инструменты доступны через MCP Connectome под именами вида «сервер__инструмент».
          Настройки и ключи хранятся на этом компьютере, не в архиве.
        </p>

        {drafts.length > 0 && (
          <div className="ct-source-list ct-provider-list">
            {drafts.map((d) => {
              const open = openKey === d.key;
              const stdioLocked = d.kind === "stdio" && !canEditStdio;
              const known = toolsByKey[d.key] ?? [];
              const rows: McpToolInfo[] = [
                ...known,
                ...d.enabledTools
                  .filter((name) => !known.some((t) => t.name === name))
                  .map((name) => ({ name, description: "", read_only_hint: false })),
              ];
              return (
                <div key={d.key} className={`ct-source ${open ? "open" : ""}`}>
                  <button
                    type="button"
                    className="ct-provider-head"
                    aria-expanded={open}
                    onClick={() => setOpenKey(open ? null : d.key)}
                  >
                    <span className="ct-menu-item-text">
                      <strong>{d.id || "Новый сервер"}</strong>
                      <small>
                        {[
                          d.kind === "stdio" ? "Команда" : "HTTP",
                          d.enabled ? null : "Выключен",
                          `Разрешено инструментов: ${d.enabledTools.length}`,
                        ]
                          .filter(Boolean)
                          .join(" · ")}
                      </small>
                    </span>
                    <ChevronDown size={16} aria-hidden="true" />
                  </button>

                  {open && (
                    <div className="ct-provider-body">
                      {stdioLocked && (
                        <p>
                          Команды запуска нельзя менять через веб: используйте десктоп или
                          mcp_servers.json.
                        </p>
                      )}
                      <div className="ct-provider-fields">
                        <label className="field-group">
                          <span>Идентификатор</span>
                          <input
                            value={d.id}
                            placeholder="Например, github"
                            spellCheck={false}
                            disabled={locked || stdioLocked}
                            onChange={(e) => patch(d.key, { id: e.target.value })}
                          />
                        </label>
                        {d.kind === "stdio" ? (
                          <>
                            <label className="field-group">
                              <span>Команда</span>
                              <input
                                value={d.command}
                                placeholder="Например, npx"
                                spellCheck={false}
                                disabled={locked || stdioLocked}
                                onChange={(e) => patch(d.key, { command: e.target.value })}
                              />
                            </label>
                            <label className="field-group">
                              <span>Аргументы, по одному на строку</span>
                              <textarea
                                rows={3}
                                value={d.args}
                                spellCheck={false}
                                disabled={locked || stdioLocked}
                                onChange={(e) => patch(d.key, { args: e.target.value })}
                              />
                            </label>
                          </>
                        ) : (
                          <label className="field-group">
                            <span>Адрес</span>
                            <input
                              value={d.url}
                              placeholder="https://example.com/mcp"
                              spellCheck={false}
                              disabled={locked}
                              onChange={(e) => patch(d.key, { url: e.target.value })}
                            />
                          </label>
                        )}
                        <label className={`field-group ${d.kind === "http" ? "wide" : ""}`}>
                          <span>
                            {d.kind === "stdio" ? "Переменные окружения" : "HTTP-заголовки"}
                          </span>
                          <textarea
                            rows={3}
                            value={d.secrets}
                            spellCheck={false}
                            placeholder={
                              d.kind === "stdio" ? "ИМЯ=значение" : "Authorization=Bearer ..."
                            }
                            disabled={locked || stdioLocked}
                            onChange={(e) => patch(d.key, { secrets: e.target.value })}
                          />
                        </label>
                        {d.kind === "stdio" && (
                          <label className="field-group wide">
                            <span>Рабочая папка, необязательно</span>
                            <input
                              value={d.cwd}
                              spellCheck={false}
                              disabled={locked || stdioLocked}
                              onChange={(e) => patch(d.key, { cwd: e.target.value })}
                            />
                          </label>
                        )}
                      </div>

                      <label className="ct-setting-row">
                        <span>Включён</span>
                        <span className="ct-switch">
                          <input
                            type="checkbox"
                            role="switch"
                            checked={d.enabled}
                            disabled={locked}
                            onChange={(e) => patch(d.key, { enabled: e.target.checked })}
                          />
                        </span>
                      </label>
                      <label className="ct-setting-row">
                        <span>
                          Доступен моделям в Connectome
                          <small>
                            Они читают чаты из архива, поэтому не включайте для опасных инструментов
                          </small>
                        </span>
                        <span className="ct-switch">
                          <input
                            type="checkbox"
                            role="switch"
                            checked={d.exposeToAgent}
                            disabled={locked}
                            onChange={(e) => patch(d.key, { exposeToAgent: e.target.checked })}
                          />
                        </span>
                      </label>

                      <div className="field-group">
                        <span>Разрешённые инструменты</span>
                        {rows.length > 0 && (
                          <div className="ct-check-list">
                            {rows.map((t) => (
                              <label key={t.name} title={t.description}>
                                <input
                                  type="checkbox"
                                  checked={d.enabledTools.includes(t.name)}
                                  disabled={locked}
                                  onChange={(e) => toggleTool(d, t.name, e.target.checked)}
                                />
                                <span>
                                  {t.name}
                                  {t.read_only_hint && (
                                    <small>Только чтение, по данным сервера</small>
                                  )}
                                  {t.description && <small>{t.description.slice(0, 140)}</small>}
                                </span>
                              </label>
                            ))}
                          </div>
                        )}
                        <div className="ct-setting-actions">
                          <button
                            type="button"
                            className="btn-secondary"
                            disabled={locked || !d.id.trim()}
                            onClick={() => void handleProbe(d)}
                          >
                            <RefreshCw size={15} className={busy ? "spin" : ""} />
                            <span>Сохранить и загрузить список</span>
                          </button>
                        </div>
                      </div>

                      <div className="ct-setting-actions">
                        <button
                          type="button"
                          className="ct-text-btn ct-remove"
                          disabled={locked}
                          onClick={() => edit((prev) => prev.filter((x) => x.key !== d.key))}
                        >
                          <Trash2 size={14} />
                          Удалить сервер
                        </button>
                      </div>
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        )}
        {dirty && (
          <button
            type="button"
            className="btn-primary"
            disabled={locked}
            onClick={() => void handleSave()}
          >
            <span>Сохранить</span>
          </button>
        )}
      </section>

      <section className="ct-setting">
        <h3>Подключить Connectome к другому агенту</h3>
        <p>Вставьте этот конфиг в agy, Claude или другой клиент MCP, и он сможет искать в архиве.</p>
        <button
          type="button"
          className="btn-secondary"
          disabled={busy}
          onClick={() => void handleCopy()}
        >
          <Copy size={15} />
          <span>Скопировать конфиг</span>
        </button>
      </section>
    </>
  );
}
