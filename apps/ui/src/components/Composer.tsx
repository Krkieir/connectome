import type { ReactNode, RefObject } from "react";
import { Info, Loader2, Mic, MicOff, Plus, Search, SendHorizontal, SlidersHorizontal } from "lucide-react";
import type { ApiClient } from "../api/client";
import type { CliAgentStatus, CliAgentsView, TagCount } from "../api/types";
import { useDictation } from "../utils/useDictation";
import { type AgentChoice, type AgentId, GEMINI_LIMIT_DETAILS, modelOf } from "./agents";
import { CliAgentBar } from "./CliAgentBar";
import { Menu } from "./Menu";
import { Select } from "./Select";

export type AiMode = "auto" | "rag" | "synthesize" | "batch_tag";

export interface AiOptions {
  mode: AiMode;
  /** `null` until the user picks one: then the main model answers. */
  agent: AgentId | null;
  cliModel: string;
  scopeTag: string;
  onlyUser: boolean;
  targetTag: string;
}

export const DEFAULT_AI_OPTIONS: AiOptions = {
  mode: "auto",
  agent: null,
  cliModel: "",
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
  if (options.agent === "gemini") return "Gemini";
  if (agent) return options.cliModel ? `${agent.label}, ${options.cliModel}` : agent.label;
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
      align="left"
      role="dialog"
      title="Как отвечать"
      buttonClassName="ct-options-btn"
      trigger={
        <>
          <SlidersHorizontal size={16} />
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
                set({ agent: choices.find((c) => c.id === value)?.id ?? null, cliModel: "" })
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
          {options.agent === "gemini" && (
            <p className="ct-agent-note">
              <Info size={15} aria-hidden="true" />
              {GEMINI_LIMIT_DETAILS}
            </p>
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

function Dock({
  client,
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
      {cliView && agent && !(agent.installed && agent.logged_in) && (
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

/** On the home page: a doorway to the search that Ctrl+K opens, or to Gemini when it is chosen. */
export function HomeBar({ onOpen, ...dock }: DockProps & { onOpen: (text: string) => void }) {
  const dictation = useDictation({ onEnd: onOpen, onError: dock.onNotice });
  return (
    <Dock {...dock}>
      <div className="gem-composer-capsule ct-home-bar">
        <button type="button" className="ct-home-field" onClick={() => onOpen("")}>
          <Search size={18} />
          <span>
            {dictation.listening
              ? "Слушаю…"
              : dock.options.agent === "gemini"
                ? "Спросить Gemini, без доступа к архиву…"
                : "Найти чат или спросить архив…"}
          </span>
        </button>
        <AiOptionsMenu
          options={dock.options}
          onChange={dock.onOptionsChange}
          choices={dock.choices}
          onAddModel={dock.onAddModel}
          cliView={dock.cliView}
          tags={dock.tags}
        />
        <MicButton {...dictation} />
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
        <div className="gem-composer-toolbar">
          <AiOptionsMenu
            options={dock.options}
            onChange={dock.onOptionsChange}
            choices={dock.choices}
            onAddModel={dock.onAddModel}
            cliView={dock.cliView}
            tags={dock.tags}
            inChat={inChat}
          />
          <div className="gem-composer-tools-right">
            <MicButton {...dictation} />
            <button
              type="button"
              className="gem-composer-send-btn"
              onClick={onSubmit}
              disabled={busy || !value.trim()}
              title="Отправить"
            >
              {busy ? <Loader2 size={16} className="spin" /> : <SendHorizontal size={16} />}
            </button>
          </div>
        </div>
      </div>
    </Dock>
  );
}

function MicButton({ listening, toggle }: { listening: boolean; toggle: () => void }) {
  const label = listening ? "Остановить запись" : "Продиктовать";
  return (
    <button
      type="button"
      className={`gem-composer-circle-btn ${listening ? "recording" : ""}`}
      onClick={toggle}
      title={label}
      aria-pressed={listening}
    >
      {listening ? <MicOff size={18} /> : <Mic size={18} />}
    </button>
  );
}
