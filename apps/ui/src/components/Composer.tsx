import { useRef, useState, type ReactNode, type RefObject } from "react";
import { ArrowUp, Check, ChevronDown, Layers, Loader2, Mic, MicOff, Monitor, Plus, Search, SlidersHorizontal, Sparkles, Tag } from "lucide-react";
import { ModelMark, shortModelLabel } from "./ModelMark";
import type { ApiClient } from "../api/client";
import type { CliAgentStatus, CliAgentsView, TagCount } from "../api/types";
import { useDictation } from "../utils/useDictation";
import {
  type AgentChoice,
  type AgentId,
  type Backend,
  GEMINI_LIMIT,
  GEMINI_LIMIT_DETAILS,
  modelOf,
} from "./agents";
import { CliAgentBar } from "./CliAgentBar";
import { Menu } from "./Menu";
import { Select } from "./Select";

export type AiMode = "auto" | "rag" | "synthesize" | "batch_tag";

export interface AiOptions {
  mode: AiMode;
  /** `null` until the user picks one: then the main model answers. */
  agent: AgentId | null;
  cliModel: string;
  /** Let the CLI agent use external MCP tools. Off by default: archived chats are untrusted. */
  cliMcp: boolean;
  /** Offer Connectome archive read tools universally via stdin/stdout for any CLI version. */
  cliArchive: boolean;
  /** Also allow archive write tools (tags, notes, links, projects). Off by default. */
  cliAllowWrite: boolean;
  scopeTag: string;
  onlyUser: boolean;
  targetTag: string;
}

export const DEFAULT_AI_OPTIONS: AiOptions = {
  mode: "auto",
  agent: null,
  cliModel: "",
  cliMcp: false,
  cliArchive: true,
  cliAllowWrite: false,
  scopeTag: "",
  onlyUser: false,
  targetTag: "",
};

const MODES: { id: AiMode; label: string; hint: string }[] = [
  { id: "auto", label: "Автоматически", hint: "AI сам решает, как искать" },
  { id: "rag", label: "Быстрый ответ", hint: "По нескольким подходящим чатам" },
  { id: "synthesize", label: "Подробный разбор", hint: "Читает много чатов, отвечает дольше" },
  { id: "batch_tag", label: "Расставить тег", hint: "Подберёт чаты по теме, вы подтвердите" },
];

export function findCliAgent(options: AiOptions, view: CliAgentsView | null): CliAgentStatus | null {
  return view?.agents.find((a) => a.id === options.agent) ?? null;
}

/** What differs from the defaults, in a few words. */
function summary(options: AiOptions, agent: CliAgentStatus | null, inChat: boolean): string {
  if (agent) {
    const parts = [agent.label];
    if (options.cliModel) parts.push(options.cliModel);
    if (options.cliArchive) parts.push(options.cliAllowWrite ? "архив+правка" : "архив");
    if (options.cliMcp && agent.supports_mcp) parts.push("MCP");
    return parts.join(", ");
  }
  const model = modelOf(options.agent)?.model;
  if (!model) return "Выбрать модель";
  if (inChat) return model;
  const parts: string[] = [model];
  if (options.mode !== "auto") {
    parts.push(MODES.find((m) => m.id === options.mode)?.label ?? "");
  }
  if (options.mode === "batch_tag") {
    if (options.targetTag) parts.push(`#${options.targetTag}`);
  } else {
    if (options.scopeTag) parts.push(`#${options.scopeTag}`);
    if (options.onlyUser && options.mode !== "synthesize") parts.push("мои сообщения");
  }
  return parts.join(", ");
}

interface AiOptionsMenuProps {
  options: AiOptions;
  onChange: (next: AiOptions) => void;
  choices: AgentChoice[];
  onAddModel: () => void;
  cliView: CliAgentsView | null;
  tags: TagCount[];
  /** In a chat only the choice of who answers makes sense. */
  inChat?: boolean;
}

function AiOptionsMenu({
  options,
  onChange,
  choices,
  onAddModel,
  cliView,
  tags,
  inChat = false,
  buttonClassName = "ct-options-btn",
  showChevron = false,
}: AiOptionsMenuProps & { buttonClassName?: string; showChevron?: boolean }) {
  const agent = findCliAgent(options, cliView);
  const text = summary(options, agent, inChat);
  const set = (patch: Partial<AiOptions>) => onChange({ ...options, ...patch });

  return (
    <Menu
      up
      align="right"
      role="dialog"
      title="Как отвечать"
      buttonClassName={buttonClassName}
      trigger={
        <>
          <SlidersHorizontal size={14} />
          <span>{text}</span>
          {showChevron && <ChevronDown size={14} className="ct-pill-chev" />}
        </>
      }
    >
      {(close) => (
        <div className="ct-options">
          <label className="field-group">
            <span>Кто отвечает</span>
            <Select
              value={options.agent ?? ""}
              onChange={(value) =>
                set({
                  agent: choices.find((c) => c.id === value)?.id ?? null,
                  cliModel: "",
                  cliMcp: false,
                  cliAllowWrite: false,
                })
              }
            >
              {options.agent === null && (
                <option value="" disabled>
                  Не выбран
                </option>
              )}
              {choices.map((c) => (
                <option key={c.id} value={c.id} title={c.hint}>
                  {c.label}
                </option>
              ))}
            </Select>
          </label>
          {!choices.some((c) => modelOf(c.id)) && (
            <button
              type="button"
              className="btn-secondary"
              onClick={() => {
                close();
                onAddModel();
              }}
            >
              <Plus size={15} />
              <span>Добавить свою модель</span>
            </button>
          )}
          {agent && (
            <div className="field-group">
              <span>Модель</span>
              {agent.models.length > 0 ? (
                <Select value={options.cliModel} onChange={(value) => set({ cliModel: value })}>
                  <option value="">По умолчанию</option>
                  {options.cliModel && !agent.models.includes(options.cliModel) && (
                    <option value={options.cliModel}>{options.cliModel}</option>
                  )}
                  {agent.models.map((m) => (
                    <option key={m} value={m}>
                      {m}
                    </option>
                  ))}
                </Select>
              ) : null}
              <input
                value={options.cliModel}
                placeholder={
                  agent.models.length > 0
                    ? "Или введите имя модели вручную"
                    : "По умолчанию (или введите имя модели)"
                }
                maxLength={100}
                onChange={(e) => set({ cliModel: e.target.value.replace(/\s+/g, "") })}
              />
            </div>
          )}
          {agent && (
            <>
              <label
                className="checkbox-inline"
                title="Универсальный поиск и чтение чатов, тегов и проектов Connectome через текстовый протокол (работает с любой версией CLI)"
              >
                <input
                  type="checkbox"
                  checked={options.cliArchive}
                  onChange={(e) =>
                    set({
                      cliArchive: e.target.checked,
                      cliAllowWrite: e.target.checked ? options.cliAllowWrite : false,
                    })
                  }
                />
                <span>Доступ к архиву</span>
              </label>
              {options.cliArchive && (
                <label
                  className="checkbox-inline"
                  title="Разрешить агенту добавлять теги, заметки, связи и объединять чаты в проекты Connectome"
                >
                  <input
                    type="checkbox"
                    checked={options.cliAllowWrite}
                    onChange={(e) => set({ cliAllowWrite: e.target.checked })}
                  />
                  <span>Менять теги и проекты</span>
                </label>
              )}
            </>
          )}
          {agent?.supports_mcp && (
            <label
              className="checkbox-inline"
              title="Внешние MCP-серверы, у которых в настройках включено «Доступен моделям в Connectome»"
            >
              <input
                type="checkbox"
                checked={options.cliMcp}
                onChange={(e) => set({ cliMcp: e.target.checked })}
              />
              <span>Инструменты MCP</span>
            </label>
          )}
          {!inChat && modelOf(options.agent) && (
            <>
              <div className="ct-option-list" role="radiogroup" aria-label="Способ ответа">
                {MODES.map((m) => (
                  <label key={m.id} className={options.mode === m.id ? "active" : ""}>
                    <input
                      type="radio"
                      name="ai-mode"
                      checked={options.mode === m.id}
                      onChange={() => set({ mode: m.id })}
                    />
                    <span>
                      {m.label}
                      <small>{m.hint}</small>
                    </span>
                  </label>
                ))}
              </div>
              {options.mode === "batch_tag" ? (
                <label className="field-group">
                  <span>Какой тег поставить</span>
                  <input
                    value={options.targetTag}
                    placeholder="например, рефлексия"
                    onChange={(e) => set({ targetTag: e.target.value.replace(/^#/, "") })}
                  />
                </label>
              ) : (
                <>
                  {tags.length > 0 && (
                    <label className="field-group">
                      <span>Где искать</span>
                      <Select
                        value={options.scopeTag}
                        onChange={(value) => set({ scopeTag: value })}
                      >
                        <option value="">Во всём архиве</option>
                        {tags.map((t) => (
                          <option key={t.tag} value={t.tag}>
                            #{t.tag} ({t.count})
                          </option>
                        ))}
                      </Select>
                    </label>
                  )}
                  {options.mode !== "synthesize" && (
                    <label className="checkbox-inline">
                      <input
                        type="checkbox"
                        checked={options.onlyUser}
                        onChange={(e) => set({ onlyUser: e.target.checked })}
                      />
                      <span>Только по моим сообщениям</span>
                    </label>
                  )}
                </>
              )}
            </>
          )}
        </div>
      )}
    </Menu>
  );
}

interface DockProps {
  client: ApiClient;
  backend: Backend;
  onBackendChange: (next: Backend) => void;
  /** The open chat is being saved on its way to the other backend. */
  switching: boolean;
  options: AiOptions;
  onOptionsChange: (next: AiOptions) => void;
  choices: AgentChoice[];
  onAddModel: () => void;
  cliView: CliAgentsView | null;
  onRefreshCli: () => Promise<void>;
  tags: TagCount[];
  notice: string | null;
  onNotice: (message: string) => void;
}

const BACKENDS: { id: Backend; label: string; hint: string }[] = [
  { id: "connectome", label: "Connectome", hint: "Модели и агенты, которые видят архив" },
  { id: "gemini", label: "Gemini", hint: GEMINI_LIMIT_DETAILS },
];

interface ProviderGroup {
  key: string;
  label: string;
  hint?: string;
  kind: "api" | "cli";
  models: AgentChoice[];
  cliAgent?: CliAgentStatus;
}

function buildProviderGroups(choices: AgentChoice[], cliView: CliAgentsView | null): ProviderGroup[] {
  const apiMap = new Map<string, ProviderGroup>();
  const groups: ProviderGroup[] = [];

  for (const c of choices) {
    const m = modelOf(c.id);
    if (m) {
      const key = `api:${m.profile_id}`;
      let group = apiMap.get(key);
      if (!group) {
        group = {
          key,
          label: c.hint || m.profile_id,
          kind: "api",
          models: [],
        };
        apiMap.set(key, group);
        groups.push(group);
      }
      group.models.push(c);
    } else {
      const cli = cliView?.agents.find((a) => a.id === c.id);
      groups.push({
        key: `cli:${c.id}`,
        label: cli?.label ?? c.label,
        hint: c.hint,
        kind: "cli",
        models: [c],
        cliAgent: cli,
      });
    }
  }

  return groups;
}

function activeProviderGroup(options: AiOptions, groups: ProviderGroup[]): ProviderGroup | null {
  const m = modelOf(options.agent);
  if (m) return groups.find((g) => g.key === `api:${m.profile_id}`) ?? null;
  if (options.agent) return groups.find((g) => g.key === `cli:${options.agent}`) ?? null;
  return null;
}

/** Floating Antigravity-style pill bubbles above the mobile composer (backend + provider). */
function ComposerPills({ ...dock }: DockProps) {
  const activeBackend = BACKENDS.find((b) => b.id === dock.backend) ?? BACKENDS[0];
  const groups = buildProviderGroups(dock.choices, dock.cliView);
  const current = activeProviderGroup(dock.options, groups);

  return (
    <div className="ct-composer-pills">
      <Menu
        up
        align="left"
        title="Где вести чат"
        buttonClassName="ct-composer-pill"
        trigger={
          <>
            {dock.backend === "gemini" ? (
              <ModelMark provider="gemini" size={14} />
            ) : (
              <Monitor size={14} />
            )}
            <span>{activeBackend.label}</span>
            <ChevronDown size={14} className="ct-pill-chev" />
          </>
        }
      >
        {(close) =>
          BACKENDS.map((b) => (
            <button
              key={b.id}
              type="button"
              role="menuitemradio"
              aria-checked={dock.backend === b.id}
              className={`ct-menu-item ${dock.backend === b.id ? "checked" : ""}`}
              disabled={dock.switching}
              onClick={() => {
                if (dock.backend !== b.id) dock.onBackendChange(b.id);
                close();
              }}
            >
              {b.id === "gemini" ? (
                <ModelMark provider="gemini" size={15} />
              ) : (
                <Monitor size={15} />
              )}
              <span className="ct-menu-item-text">
                <span>{b.label}</span>
                <small>{b.hint}</small>
              </span>
              {dock.backend === b.id && <Check size={15} className="ct-menu-tick" aria-hidden="true" />}
            </button>
          ))
        }
      </Menu>

      {dock.backend === "gemini" ? (
        <span className="ct-composer-pill is-static" title={GEMINI_LIMIT_DETAILS}>
          <span>{GEMINI_LIMIT}</span>
        </span>
      ) : (
        <Menu
          up
          align="right"
          title="Провайдер"
          buttonClassName="ct-composer-pill"
          trigger={
            <>
              <ModelMark
                provider={current?.label}
                isCli={current?.kind === "cli"}
                size={14}
              />
              <span>{current?.label ?? "Провайдер"}</span>
              <ChevronDown size={14} className="ct-pill-chev" />
            </>
          }
        >
          {(close) => (
            <>
              {groups.map((g) => {
                const isActive = current?.key === g.key;
                const countHint =
                  g.kind === "api"
                    ? `${g.models.length} мод.`
                    : g.hint;
                return (
                  <button
                    key={g.key}
                    type="button"
                    role="menuitemradio"
                    aria-checked={isActive}
                    className={`ct-menu-item ${isActive ? "checked" : ""}`}
                    onClick={() => {
                      const first = g.models[0];
                      if (first) {
                        dock.onOptionsChange({
                          ...dock.options,
                          agent: first.id,
                          cliModel: "",
                          cliMcp: false,
                          cliAllowWrite: false,
                        });
                      }
                      close();
                    }}
                  >
                    <ModelMark
                      provider={g.label}
                      isCli={g.kind === "cli"}
                      size={15}
                    />
                    <span className="ct-menu-item-text">
                      <span>{g.label}</span>
                      {countHint && <small>{countHint}</small>}
                    </span>
                    {isActive && <Check size={15} className="ct-menu-tick" aria-hidden="true" />}
                  </button>
                );
              })}
              {!groups.some((g) => g.kind === "api") && (
                <button
                  type="button"
                  className="ct-menu-item"
                  onClick={() => {
                    close();
                    dock.onAddModel();
                  }}
                >
                  <Plus size={15} />
                  <span className="ct-menu-item-text">
                    <span>Добавить провайдера</span>
                  </span>
                </button>
              )}
            </>
          )}
        </Menu>
      )}
    </div>
  );
}

/** Inline model picker placed inside the composer bottom bar, like Antigravity's "Helium High". */
function ModelPill({
  options,
  onChange,
  choices,
  onAddModel,
  cliView,
  tags,
  inChat = false,
}: AiOptionsMenuProps) {
  const groups = buildProviderGroups(choices, cliView);
  const current = activeProviderGroup(options, groups);
  const cli = findCliAgent(options, cliView);
  const apiModel = modelOf(options.agent)?.model;
  const fullLabel = cli ? options.cliModel || "По умолчанию" : apiModel || "Выбрать модель";
  const label =
    cli && !options.cliModel
      ? "По умолчанию"
      : !cli && !apiModel
        ? "Выбрать модель"
        : shortModelLabel(fullLabel, current?.label);
  const set = (patch: Partial<AiOptions>) => onChange({ ...options, ...patch });

  return (
    <div className="ct-composer-model-wrap">
      <Menu
        up
        align="left"
        role="dialog"
        title="Выбрать модель"
        buttonClassName="ct-composer-model-pill"
        trigger={
          <>
            <ModelMark
              model={cli ? options.cliModel || cli.id : apiModel}
              provider={current?.label}
              isCli={Boolean(cli)}
              size={14}
            />
            <span>{label}</span>
            <ChevronDown size={13} className="ct-pill-chev" />
          </>
        }
      >
        {(close) => (
          <div className="ct-options">
            {current?.kind === "api" && (
              <div className="ct-model-list">
                {current.models.map((c) => {
                  const mName = modelOf(c.id)?.model ?? c.label;
                  const active = options.agent === c.id;
                  return (
                    <button
                      key={c.id}
                      type="button"
                      role="menuitemradio"
                      aria-checked={active}
                      className={`ct-menu-item ${active ? "checked" : ""}`}
                      onClick={() => {
                        set({ agent: c.id });
                        close();
                      }}
                    >
                      <ModelMark
                        model={mName}
                        provider={current?.label}
                        size={14}
                      />
                      <span className="ct-menu-item-text">
                        <span title={mName}>{shortModelLabel(mName, current?.label)}</span>
                      </span>
                      {active && <Check size={15} className="ct-menu-tick" aria-hidden="true" />}
                    </button>
                  );
                })}
              </div>
            )}

            {cli && (
              <>
                {cli.models.length > 0 && (
                  <div className="ct-model-list">
                    <button
                      type="button"
                      className={`ct-menu-item ${options.cliModel === "" ? "checked" : ""}`}
                      onClick={() => {
                        set({ cliModel: "" });
                        close();
                      }}
                    >
                      <ModelMark
                        model={cli.id}
                        provider={cli.label}
                        isCli
                        size={14}
                      />
                      <span className="ct-menu-item-text">
                        <span>По умолчанию</span>
                      </span>
                      {options.cliModel === "" && <Check size={15} className="ct-menu-tick" aria-hidden="true" />}
                    </button>
                    {cli.models.map((m) => (
                      <button
                        key={m}
                        type="button"
                        className={`ct-menu-item ${options.cliModel === m ? "checked" : ""}`}
                        onClick={() => {
                          set({ cliModel: m });
                          close();
                        }}
                      >
                        <ModelMark
                          model={m}
                          provider={cli.label}
                          isCli
                          size={14}
                        />
                        <span className="ct-menu-item-text">
                          <span title={m}>{shortModelLabel(m, cli.label)}</span>
                        </span>
                        {options.cliModel === m && <Check size={15} className="ct-menu-tick" aria-hidden="true" />}
                      </button>
                    ))}
                  </div>
                )}
                <label className="field-group">
                  <span>Своя модель</span>
                  <input
                    value={options.cliModel}
                    placeholder="Введите имя модели"
                    maxLength={100}
                    onChange={(e) => set({ cliModel: e.target.value.replace(/\s+/g, "") })}
                  />
                </label>
                <label className="checkbox-inline">
                  <input
                    type="checkbox"
                    checked={options.cliArchive}
                    onChange={(e) =>
                      set({
                        cliArchive: e.target.checked,
                        cliAllowWrite: e.target.checked ? options.cliAllowWrite : false,
                      })
                    }
                  />
                  <span>Доступ к архиву</span>
                </label>
                {options.cliArchive && (
                  <label className="checkbox-inline">
                    <input
                      type="checkbox"
                      checked={options.cliAllowWrite}
                      onChange={(e) => set({ cliAllowWrite: e.target.checked })}
                    />
                    <span>Менять теги и проекты</span>
                  </label>
                )}
                {cli.supports_mcp && (
                  <label className="checkbox-inline">
                    <input
                      type="checkbox"
                      checked={options.cliMcp}
                      onChange={(e) => set({ cliMcp: e.target.checked })}
                    />
                    <span>Инструменты MCP</span>
                  </label>
                )}
              </>
            )}

            {!current && (
              <button
                type="button"
                className="btn-secondary"
                onClick={() => {
                  close();
                  onAddModel();
                }}
              >
                <Plus size={15} />
                <span>Добавить свою модель</span>
              </button>
            )}

            {!inChat && apiModel && (
              <>
                {options.mode === "batch_tag" ? (
                  <label className="field-group">
                    <span>Какой тег поставить</span>
                    <input
                      value={options.targetTag}
                      placeholder="например, рефлексия"
                      onChange={(e) => set({ targetTag: e.target.value.replace(/^#/, "") })}
                    />
                  </label>
                ) : (
                  <>
                    {tags.length > 0 && (
                      <label className="field-group">
                        <span>Где искать</span>
                        <Select
                          value={options.scopeTag}
                          onChange={(value) => set({ scopeTag: value })}
                        >
                          <option value="">Во всём архиве</option>
                          {tags.map((t) => (
                            <option key={t.tag} value={t.tag}>
                              #{t.tag} ({t.count})
                            </option>
                          ))}
                        </Select>
                      </label>
                    )}
                    {options.mode !== "synthesize" && (
                      <label className="checkbox-inline">
                        <input
                          type="checkbox"
                          checked={options.onlyUser}
                          onChange={(e) => set({ onlyUser: e.target.checked })}
                        />
                        <span>Только по моим сообщениям</span>
                      </label>
                    )}
                  </>
                )}
              </>
            )}
          </div>
        )}
      </Menu>
    </div>
  );
}

/** The recess under the input, in the same place on the home page, in a chat and in Gemini. */
function BackendTray({ inChat, ...dock }: DockProps & { inChat: boolean }) {
  return (
    <div className="ct-tray">
      <div className="ct-backend" role="group" aria-label="Где вести чат">
        {BACKENDS.map((b) => (
          <button
            key={b.id}
            type="button"
            className={dock.backend === b.id ? "active" : ""}
            aria-pressed={dock.backend === b.id}
            disabled={dock.switching}
            title={b.hint}
            onClick={() => dock.backend !== b.id && dock.onBackendChange(b.id)}
          >
            {b.label}
          </button>
        ))}
      </div>
      {dock.backend === "gemini" ? (
        <span className="ct-backend-limit" title={GEMINI_LIMIT_DETAILS}>
          {GEMINI_LIMIT}
        </span>
      ) : (
        <AiOptionsMenu
          options={dock.options}
          onChange={dock.onOptionsChange}
          choices={dock.choices}
          onAddModel={dock.onAddModel}
          cliView={dock.cliView}
          tags={dock.tags}
          inChat={inChat}
        />
      )}
    </div>
  );
}

function Dock({
  client,
  backend,
  options,
  cliView,
  onRefreshCli,
  notice,
  children,
}: DockProps & { children: ReactNode }) {
  const agent = findCliAgent(options, cliView);
  return (
    <div className="gem-bottom-fade">
      {notice && (
        <div className="gem-composer-toast" role="status">
          {notice}
        </div>
      )}
      {backend === "connectome" && cliView && agent && !(agent.installed && agent.logged_in) && (
        <CliAgentBar
          key={agent.id}
          client={client}
          view={cliView}
          agent={agent}
          onRefresh={onRefreshCli}
        />
      )}
      {children}
    </div>
  );
}

type HomeBarMode = "ask" | "search";

const HOME_MODE_KEY = "connectome_home_mode";

function loadHomeMode(): HomeBarMode {
  try {
    return window.localStorage.getItem(HOME_MODE_KEY) === "search" ? "search" : "ask";
  } catch {
    return "ask";
  }
}

function saveHomeMode(mode: HomeBarMode): void {
  try {
    window.localStorage.setItem(HOME_MODE_KEY, mode);
  } catch {
    // ignore storage errors
  }
}

/** On the home page: separate modes for asking the AI directly (or starting a synthesis/tag pass)
 *  and opening the full search palette (also Ctrl+K). Under the Gemini page: the recess below its
 *  input. The page covers the field above with Google's own input. With `rowOnly` there is no such
 *  input to join (a sign-in page, the original look). */
export function HomeBar({
  onOpen,
  onAsk,
  rowOnly = false,
  ...dock
}: DockProps & {
  onOpen: (text: string) => void;
  onAsk: (text: string, onStarted: () => void) => void;
  rowOnly?: boolean;
}) {
  const [homeMode, setHomeMode] = useState<HomeBarMode>(loadHomeMode);
  const [draft, setDraft] = useState("");
  const inputRef = useRef<HTMLTextAreaElement>(null);
  const cliAgent = findCliAgent(dock.options, dock.cliView);
  const hasModel = !cliAgent && Boolean(modelOf(dock.options.agent));
  const isConnectome = dock.backend === "connectome";
  const askActive = isConnectome && homeMode === "ask";

  const dictation = useDictation({
    onText: askActive ? setDraft : undefined,
    onEnd: !askActive && isConnectome ? onOpen : undefined,
    onError: dock.onNotice,
  });

  const chooseMode = (next: HomeBarMode, aiMode?: AiMode) => {
    setHomeMode(next);
    saveHomeMode(next);
    if (aiMode && aiMode !== dock.options.mode) {
      dock.onOptionsChange({ ...dock.options, mode: aiMode });
    }
    if (next === "ask") {
      window.setTimeout(() => inputRef.current?.focus(), 0);
    }
  };

  const dockForMenu: DockProps = {
    ...dock,
    onOptionsChange: (next) => {
      dock.onOptionsChange(next);
      if (homeMode === "search" && (next.mode !== dock.options.mode || next.agent !== dock.options.agent)) {
        setHomeMode("ask");
        saveHomeMode("ask");
      }
    },
  };

  const submit = () => {
    const text = draft.trim();
    if (!text) return;
    onAsk(text, () => setDraft(""));
  };

  const placeholder = dictation.listening
    ? "Слушаю…"
    : cliAgent
      ? `Сообщение для ${cliAgent.label}…`
      : dock.options.mode === "synthesize"
        ? "О чём сделать подробный разбор по архиву…"
        : dock.options.mode === "batch_tag"
          ? "Для какой темы подобрать чаты под тег…"
          : "Спросить AI по архиву…";

  const isSimpleAsk =
    homeMode === "ask" && (!hasModel || dock.options.mode === "auto" || dock.options.mode === "rag");

  return (
    <Dock {...dockForMenu}>
      <div className={`ct-composer ${rowOnly ? "ct-row-only" : ""}`}>
        {!rowOnly && <ComposerPills {...dockForMenu} />}
        {!rowOnly && isConnectome && (
          <div className="ct-home-modes" role="group" aria-label="Режим строки на главной">
            <button
              type="button"
              className={isSimpleAsk ? "active" : ""}
              aria-pressed={isSimpleAsk}
              onClick={() =>
                chooseMode(
                  "ask",
                  hasModel && (dock.options.mode === "synthesize" || dock.options.mode === "batch_tag")
                    ? "auto"
                    : undefined,
                )
              }
            >
              <Sparkles size={14} />
              <span>Спросить AI</span>
            </button>
            {hasModel && (
              <>
                <button
                  type="button"
                  className={homeMode === "ask" && dock.options.mode === "synthesize" ? "active" : ""}
                  aria-pressed={homeMode === "ask" && dock.options.mode === "synthesize"}
                  onClick={() => chooseMode("ask", "synthesize")}
                  title="Подробный разбор по множеству чатов"
                >
                  <Layers size={14} />
                  <span>Разбор</span>
                </button>
                <button
                  type="button"
                  className={homeMode === "ask" && dock.options.mode === "batch_tag" ? "active" : ""}
                  aria-pressed={homeMode === "ask" && dock.options.mode === "batch_tag"}
                  onClick={() => chooseMode("ask", "batch_tag")}
                  title="Подобрать чаты по теме для тега"
                >
                  <Tag size={14} />
                  <span>Теги</span>
                </button>
              </>
            )}
            <button
              type="button"
              className={homeMode === "search" ? "active" : ""}
              aria-pressed={homeMode === "search"}
              onClick={() => chooseMode("search")}
              title="Открывает поиск по чатам (Ctrl+K)"
            >
              <Search size={14} />
              <span>Поиск</span>
            </button>
          </div>
        )}
        {!rowOnly && (
          <div className={`gem-composer-capsule ${askActive ? "is-ask" : "is-search"}`}>
            {askActive ? (
              <>
                <textarea
                  ref={inputRef}
                  className="gem-composer-textarea"
                  rows={1}
                  value={draft}
                  placeholder={placeholder}
                  aria-label="Вопрос для AI"
                  onChange={(e) => setDraft(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
                      e.preventDefault();
                      submit();
                    }
                  }}
                />
                <div className="gem-composer-actions">
                  <div className="gem-composer-actions-left">
                    <Menu
                      up
                      align="left"
                      title="Режим"
                      buttonClassName="gem-composer-circle-btn ct-composer-mode-btn"
                      trigger={
                        dock.options.mode === "synthesize" ? (
                          <Layers size={17} />
                        ) : dock.options.mode === "batch_tag" ? (
                          <Tag size={17} />
                        ) : (
                          <Plus size={19} />
                        )
                      }
                    >
                      {(close) => (
                        <>
                          <button
                            type="button"
                            className={`ct-menu-item ${isSimpleAsk ? "checked" : ""}`}
                            onClick={() => {
                              chooseMode(
                                "ask",
                                hasModel && (dock.options.mode === "synthesize" || dock.options.mode === "batch_tag")
                                  ? "auto"
                                  : undefined,
                              );
                              close();
                            }}
                          >
                            <Sparkles size={15} />
                            <span className="ct-menu-item-text">
                              <span>Спросить AI</span>
                            </span>
                          </button>
                          {hasModel && (
                            <>
                              <button
                                type="button"
                                className={`ct-menu-item ${dock.options.mode === "synthesize" ? "checked" : ""}`}
                                onClick={() => {
                                  chooseMode("ask", "synthesize");
                                  close();
                                }}
                              >
                                <Layers size={15} />
                                <span className="ct-menu-item-text">
                                  <span>Разбор</span>
                                  <small>Подробный разбор по множеству чатов</small>
                                </span>
                              </button>
                              <button
                                type="button"
                                className={`ct-menu-item ${dock.options.mode === "batch_tag" ? "checked" : ""}`}
                                onClick={() => {
                                  chooseMode("ask", "batch_tag");
                                  close();
                                }}
                              >
                                <Tag size={15} />
                                <span className="ct-menu-item-text">
                                  <span>Теги</span>
                                  <small>Подобрать чаты по теме для тега</small>
                                </span>
                              </button>
                            </>
                          )}
                          <button
                            type="button"
                            className="ct-menu-item"
                            onClick={() => {
                              chooseMode("search");
                              close();
                            }}
                          >
                            <Search size={15} />
                            <span className="ct-menu-item-text">
                              <span>Поиск</span>
                              <small>Открыть поиск по чатам</small>
                            </span>
                          </button>
                        </>
                      )}
                    </Menu>
                    <ModelPill
                      options={dockForMenu.options}
                      onChange={dockForMenu.onOptionsChange}
                      choices={dockForMenu.choices}
                      onAddModel={dockForMenu.onAddModel}
                      cliView={dockForMenu.cliView}
                      tags={dockForMenu.tags}
                      inChat={false}
                    />
                  </div>
                  <div className="gem-composer-actions-right">
                    <MicButton {...dictation} />
                    <button
                      type="button"
                      className="gem-composer-send-btn"
                      onClick={submit}
                      disabled={!draft.trim()}
                      title="Отправить"
                    >
                      <ArrowUp size={17} />
                    </button>
                  </div>
                </div>
              </>
            ) : (
              <>
                <button
                  type="button"
                  className={`ct-home-field ${!isConnectome ? "ct-for-gemini" : ""}`}
                  disabled={!isConnectome}
                  onClick={() => onOpen("")}
                >
                  {isConnectome ? <Search size={17} /> : <Plus size={18} />}
                  <span>
                    {dictation.listening
                      ? "Слушаю…"
                      : !isConnectome
                        ? "Спросите Gemini…"
                        : "Найти чат в архиве… (Ctrl+K)"}
                  </span>
                </button>
                <div className="gem-composer-actions-right">
                  {isConnectome && (
                    <button
                      type="button"
                      className="gem-composer-circle-btn ct-composer-mode-btn"
                      onClick={() => chooseMode("ask")}
                      title="Вернуться к вопросу AI"
                    >
                      <Sparkles size={16} />
                    </button>
                  )}
                  <MicButton {...dictation} disabled={!isConnectome} />
                </div>
              </>
            )}
          </div>
        )}
        <BackendTray {...dockForMenu} inChat={false} />
      </div>
    </Dock>
  );
}

interface ComposerProps extends DockProps {
  value: string;
  onValueChange: (value: string) => void;
  placeholder: string;
  inputRef: RefObject<HTMLTextAreaElement | null>;
  busy: boolean;
  inChat: boolean;
  onSubmit: () => void;
}

/** Writes to the AI, in an open chat or in a conversation about the archive. */
export function Composer({
  value,
  onValueChange,
  placeholder,
  inputRef,
  busy,
  inChat,
  onSubmit,
  ...dock
}: ComposerProps) {
  const dictation = useDictation({ onText: onValueChange, onError: dock.onNotice });
  return (
    <Dock {...dock}>
      <div className="ct-composer">
        <ComposerPills {...dock} />
        <div className="gem-composer-capsule is-ask">
          <textarea
            ref={inputRef}
            className="gem-composer-textarea"
            rows={1}
            value={value}
            placeholder={placeholder}
            aria-label="Сообщение для AI"
            onChange={(e) => onValueChange(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
                e.preventDefault();
                onSubmit();
              }
            }}
          />
          <div className="gem-composer-actions">
            <div className="gem-composer-actions-left">
              {dock.backend === "connectome" && (
                <ModelPill
                  options={dock.options}
                  onChange={dock.onOptionsChange}
                  choices={dock.choices}
                  onAddModel={dock.onAddModel}
                  cliView={dock.cliView}
                  tags={dock.tags}
                  inChat={inChat}
                />
              )}
            </div>
            <div className="gem-composer-actions-right">
              <MicButton {...dictation} />
              <button
                type="button"
                className="gem-composer-send-btn"
                onClick={onSubmit}
                disabled={busy || !value.trim()}
                title="Отправить"
              >
                {busy ? <Loader2 size={17} className="spin" /> : <ArrowUp size={17} />}
              </button>
            </div>
          </div>
        </div>
        <BackendTray {...dock} inChat={inChat} />
      </div>
    </Dock>
  );
}

function MicButton({
  listening,
  toggle,
  disabled = false,
}: {
  listening: boolean;
  toggle: () => void;
  disabled?: boolean;
}) {
  const label = listening ? "Остановить запись" : "Продиктовать";
  return (
    <button
      type="button"
      className={`gem-composer-circle-btn ${listening ? "recording" : ""}`}
      onClick={toggle}
      disabled={disabled}
      title={label}
      aria-pressed={listening}
    >
      {listening ? <MicOff size={18} /> : <Mic size={18} />}
    </button>
  );
}
