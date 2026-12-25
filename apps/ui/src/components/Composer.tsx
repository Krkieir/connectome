import type { ReactNode, RefObject } from "react";
import { ArrowUp, Loader2, Mic, MicOff, Plus, Search, SlidersHorizontal } from "lucide-react";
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
  scopeTag: string;
  onlyUser: boolean;
  targetTag: string;
}

export const DEFAULT_AI_OPTIONS: AiOptions = {
  mode: "auto",
  agent: null,
  cliModel: "",
  cliMcp: false,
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
}: AiOptionsMenuProps) {
  const agent = findCliAgent(options, cliView);
  const text = summary(options, agent, inChat);
  const set = (patch: Partial<AiOptions>) => onChange({ ...options, ...patch });

  return (
    <Menu
      up
      align="right"
      role="dialog"
      title="Как отвечать"
      buttonClassName="ct-options-btn"
      trigger={
        <>
          <SlidersHorizontal size={14} />
          <span>{text}</span>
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
                set({ agent: choices.find((c) => c.id === value)?.id ?? null, cliModel: "", cliMcp: false })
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
          {agent && agent.models.length > 0 && (
            <label className="field-group">
              <span>Модель</span>
              <Select value={options.cliModel} onChange={(value) => set({ cliModel: value })}>
                <option value="">По умолчанию</option>
                {agent.models.map((m) => (
                  <option key={m} value={m}>
                    {m}
                  </option>
                ))}
              </Select>
            </label>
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

/** On the home page: a doorway to the search that Ctrl+K opens. Under the Gemini page: the recess
 *  below its input. The page covers the field above with Google's own input. With `rowOnly` there
 *  is no such input to join (a sign-in page, the original look). */
export function HomeBar({
  onOpen,
  rowOnly = false,
  ...dock
}: DockProps & { onOpen: (text: string) => void; rowOnly?: boolean }) {
  const dictation = useDictation({ onEnd: onOpen, onError: dock.onNotice });
  return (
    <Dock {...dock}>
      <div className={`ct-composer ${rowOnly ? "ct-row-only" : ""}`}>
        {!rowOnly && (
          <div className="gem-composer-capsule">
            <button
              type="button"
              className={`ct-home-field ${dock.backend === "gemini" ? "ct-for-gemini" : ""}`}
              disabled={dock.backend === "gemini"}
              onClick={() => onOpen("")}
            >
              {dock.backend === "connectome" ? <Search size={17} /> : <Plus size={18} />}
              <span>
                {dictation.listening
                  ? "Слушаю…"
                  : dock.backend === "gemini"
                    ? "Спросите Gemini…"
                    : "Найти чат или спросить архив…"}
              </span>
            </button>
            <MicButton {...dictation} disabled={dock.backend === "gemini"} />
          </div>
        )}
        <BackendTray {...dock} inChat={false} />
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
        <div className="gem-composer-capsule">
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
          <MicButton {...dictation} />
          <button
            type="button"
            className="gem-composer-send-btn"
            onClick={onSubmit}
            disabled={busy || !value.trim()}
            title="Отправить"
          >
            {busy ? <Loader2 size={16} className="spin" /> : <ArrowUp size={17} />}
          </button>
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
