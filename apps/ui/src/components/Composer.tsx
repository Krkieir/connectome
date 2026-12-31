import { useRef, useState, type ReactNode, type RefObject } from "react";
import { ArrowUp, Check, ChevronDown, FolderKanban, Layers, Loader2, Mic, MicOff, Monitor, Plus, Search, SlidersHorizontal, Sparkles, Tag, X } from "lucide-react";
import { ModelMark, shortModelLabel } from "./ModelMark";
import type { ApiClient } from "../api/client";
import type { CliAgentStatus, CliAgentsView, ProjectSummary, TagCount } from "../api/types";
import { fuzzyMatchAny } from "../utils/fuzzy";
import { useDictation } from "../utils/useDictation";
import {
  type AgentChoice,
  type AgentId,
  type Backend,
  getGeminiLimit,
  getGeminiLimitDetails,
  modelOf,
} from "./agents";
import { CliAgentBar } from "./CliAgentBar";
import { Menu } from "./Menu";
import { Select } from "./Select";
import { createTranslator, plural, useTranslator } from "../i18n";
import { chatDict } from "../i18n/locales/chat";

const tStatic = createTranslator(chatDict);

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
  scopeProjectId: string;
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
  scopeProjectId: "",
  scopeTag: "",
  onlyUser: false,
  targetTag: "",
};

function getModes(): { id: AiMode; label: string; hint: string }[] {
  return [
    { id: "auto", label: tStatic("modeAutoLabel"), hint: tStatic("modeAutoHint") },
    { id: "rag", label: tStatic("modeRagLabel"), hint: tStatic("modeRagHint") },
    { id: "synthesize", label: tStatic("modeSynthesizeLabel"), hint: tStatic("modeSynthesizeHint") },
    { id: "batch_tag", label: tStatic("modeBatchTagLabel"), hint: tStatic("modeBatchTagHint") },
  ];
}

export function findCliAgent(options: AiOptions, view: CliAgentsView | null): CliAgentStatus | null {
  return view?.agents.find((a) => a.id === options.agent) ?? null;
}

/** What differs from the defaults, in a few words. */
function summary(
  options: AiOptions,
  agent: CliAgentStatus | null,
  inChat: boolean,
  projects: ProjectSummary[],
): string {
  const project =
    !inChat && options.scopeProjectId
      ? projects.find((p) => p.id === options.scopeProjectId)
      : undefined;
  if (agent) {
    const parts = [agent.label];
    if (options.cliModel) parts.push(options.cliModel);
    if (project) parts.push(`«${project.name}»`);
    if (options.cliArchive) {
      parts.push(options.cliAllowWrite ? tStatic("summaryArchiveWrite") : tStatic("summaryArchive"));
    }
    if (options.cliMcp && agent.supports_mcp) parts.push("MCP");
    return parts.join(", ");
  }
  const model = modelOf(options.agent)?.model;
  if (!model) return tStatic("selectModel");
  if (inChat) return model;
  const parts: string[] = [model];
  if (options.mode !== "auto") {
    parts.push(getModes().find((m) => m.id === options.mode)?.label ?? "");
  }
  if (options.mode === "batch_tag") {
    if (options.targetTag) parts.push(`#${options.targetTag}`);
  } else {
    if (project) parts.push(`«${project.name}»`);
    if (options.scopeTag) parts.push(`#${options.scopeTag}`);
    if (options.onlyUser && options.mode !== "synthesize") parts.push(tStatic("summaryMyMessages"));
  }
  return parts.join(", ");
}

function ProjectScopeButton({
  projects,
  value,
  onChange,
  buttonClassName = "ct-project-scope-btn",
}: {
  projects: ProjectSummary[];
  value: string;
  onChange: (projectId: string) => void;
  buttonClassName?: string;
}) {
  const t = useTranslator(chatDict);
  const [query, setQuery] = useState("");
  const active = value ? projects.find((p) => p.id === value) ?? null : null;
  const filtered = (() => {
    const q = query.trim();
    if (!q) return projects;
    return projects
      .map((p) => ({
        project: p,
        score: fuzzyMatchAny([p.name, ...p.anchors], q),
      }))
      .filter((entry) => entry.score > 0)
      .sort((a, b) => b.score - a.score)
      .map((entry) => entry.project);
  })();

  if (projects.length === 0) return null;

  return (
    <Menu
      up
      align="left"
      role="dialog"
      title={
        active
          ? t("projectScopeTitleActive", { name: active.name })
          : t("projectScopeTitleEmpty")
      }
      buttonClassName={`${buttonClassName}${active ? " is-scoped" : ""}`}
      onOpenChange={(open) => {
        if (!open) setQuery("");
      }}
      trigger={
        <>
          <FolderKanban size={14} />
          <span>{active ? active.name : t("entireArchive")}</span>
          {active ? (
            <X
              size={13}
              className="ct-pill-chev"
              aria-label={t("clearProject")}
              onClick={(e) => {
                e.stopPropagation();
                onChange("");
              }}
            />
          ) : (
            <ChevronDown size={13} className="ct-pill-chev" />
          )}
        </>
      }
    >
      {(close) => (
        <div className="ct-project-scope-menu">
          {projects.length > 6 && (
            <input
              type="text"
              className="gem-search-input proj-picker-search"
              placeholder={t("findProjectPlaceholder")}
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              autoFocus
            />
          )}
          <div className="proj-picker-list ct-project-scope-list">
            <button
              type="button"
              role="menuitemradio"
              aria-checked={!active}
              className={`proj-picker-item ${!active ? "active" : ""}`}
              onClick={() => {
                onChange("");
                close();
              }}
            >
              <Search size={13} />
              <span className="proj-picker-item-name">{t("entireArchive")}</span>
              {!active && <Check size={13} />}
            </button>
            {filtered.length === 0 ? (
              <div className="proj-picker-empty">{t("noProjectsFound")}</div>
            ) : (
              filtered.map((p) => {
                const isCurrent = p.id === value;
                return (
                  <button
                    key={p.id}
                    type="button"
                    role="menuitemradio"
                    aria-checked={isCurrent}
                    className={`proj-picker-item ${isCurrent ? "active" : ""}`}
                    onClick={() => {
                      onChange(p.id);
                      close();
                    }}
                  >
                    <span className={`proj-status-dot status-${p.status}`} />
                    <span className="proj-picker-item-name">{p.name}</span>
                    <span className="proj-picker-item-count">{p.chat_count}</span>
                    {isCurrent && <Check size={13} />}
                  </button>
                );
              })
            )}
          </div>
          <div className="ct-project-scope-hint">
            {t("projectScopeHint")}
          </div>
        </div>
      )}
    </Menu>
  );
}

interface AiOptionsMenuProps {
  options: AiOptions;
  onChange: (next: AiOptions) => void;
  choices: AgentChoice[];
  onAddModel: () => void;
  cliView: CliAgentsView | null;
  tags: TagCount[];
  projects: ProjectSummary[];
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
  projects,
  inChat = false,
  buttonClassName = "ct-options-btn",
  showChevron = false,
}: AiOptionsMenuProps & { buttonClassName?: string; showChevron?: boolean }) {
  const t = useTranslator(chatDict);
  const agent = findCliAgent(options, cliView);
  const text = summary(options, agent, inChat, projects);
  const set = (patch: Partial<AiOptions>) => onChange({ ...options, ...patch });

  return (
    <Menu
      up
      align="right"
      role="dialog"
      title={t("optionsTitle")}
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
            <span>{t("responderLabel")}</span>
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
                  {t("notSelected")}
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
              <span>{t("addCustomModel")}</span>
            </button>
          )}
          {agent && (
            <div className="field-group">
              <span>{t("modelLabel")}</span>
              {agent.models.length > 0 ? (
                <Select value={options.cliModel} onChange={(value) => set({ cliModel: value })}>
                  <option value="">{t("defaultLabel")}</option>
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
                    ? t("cliModelPlaceholderWithList")
                    : t("cliModelPlaceholderEmpty")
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
                title={t("cliArchiveTitle")}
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
                <span>{t("cliArchiveLabel")}</span>
              </label>
              {options.cliArchive && (
                <label
                  className="checkbox-inline"
                  title={t("cliWriteTitle")}
                >
                  <input
                    type="checkbox"
                    checked={options.cliAllowWrite}
                    onChange={(e) => set({ cliAllowWrite: e.target.checked })}
                  />
                  <span>{t("cliWriteLabel")}</span>
                </label>
              )}
            </>
          )}
          {agent?.supports_mcp && (
            <label
              className="checkbox-inline"
              title={t("cliMcpTitle")}
            >
              <input
                type="checkbox"
                checked={options.cliMcp}
                onChange={(e) => set({ cliMcp: e.target.checked })}
              />
              <span>{t("cliMcpLabel")}</span>
            </label>
          )}
          {!inChat && projects.length > 0 && (agent || options.mode !== "batch_tag") && (
            <label className="field-group">
              <span>{t("projectWillAddLabel")}</span>
              <Select
                value={options.scopeProjectId}
                onChange={(value) => set({ scopeProjectId: value })}
              >
                <option value="">{t("entireArchive")}</option>
                {projects.map((p) => (
                  <option key={p.id} value={p.id}>
                    {p.name} ({p.chat_count})
                  </option>
                ))}
              </Select>
            </label>
          )}
          {!inChat && modelOf(options.agent) && (
            <>
              <div className="ct-option-list" role="radiogroup" aria-label={t("responseModeAria")}>
                {getModes().map((m) => (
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
                  <span>{t("targetTagLabel")}</span>
                  <input
                    value={options.targetTag}
                    placeholder={t("targetTagPlaceholder")}
                    onChange={(e) => set({ targetTag: e.target.value.replace(/^#/, "") })}
                  />
                </label>
              ) : (
                <>
                  {tags.length > 0 && (
                    <label className="field-group">
                      <span>{t("searchScopeLabel")}</span>
                      <Select
                        value={options.scopeTag}
                        onChange={(value) => set({ scopeTag: value })}
                      >
                        <option value="">{t("inEntireArchive")}</option>
                        {tags.map((tItem) => (
                          <option key={tItem.tag} value={tItem.tag}>
                            #{tItem.tag} ({tItem.count})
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
                      <span>{t("onlyMyMessages")}</span>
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
  projects: ProjectSummary[];
  notice: string | null;
  onNotice: (message: string) => void;
}

function getBackends(): { id: Backend; label: string; hint: string }[] {
  return [
    { id: "connectome", label: "Connectome", hint: tStatic("backendConnectomeHint") },
    { id: "gemini", label: "Gemini", hint: getGeminiLimitDetails() },
  ];
}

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

/** Floating Antigravity-style pill bubbles above the mobile composer (backend + provider + project). */
function ComposerPills({
  inChat = false,
  ...dock
}: DockProps & { inChat?: boolean }) {
  const t = useTranslator(chatDict);
  const backends = getBackends();
  const activeBackend = backends.find((b) => b.id === dock.backend) ?? backends[0];
  const groups = buildProviderGroups(dock.choices, dock.cliView);
  const current = activeProviderGroup(dock.options, groups);

  return (
    <div className="ct-composer-pills">
      <Menu
        up
        align="left"
        title={t("chatBackendAria")}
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
          backends.map((b) => (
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
        <span className="ct-composer-pill is-static" title={getGeminiLimitDetails()}>
          <span>{getGeminiLimit()}</span>
        </span>
      ) : (
        <Menu
          up
          align="right"
          title={t("providerLabel")}
          buttonClassName="ct-composer-pill"
          trigger={
            <>
              <ModelMark
                provider={current?.label}
                isCli={current?.kind === "cli"}
                size={14}
              />
              <span>{current?.label ?? t("providerLabel")}</span>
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
                    ? t("providerModelCount", {
                        count: g.models.length,
                        unit: plural(g.models.length, ["мод.", "мод.", "мод."], ["model", "models"]),
                      })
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
                    <span>{t("addProvider")}</span>
                  </span>
                </button>
              )}
            </>
          )}
        </Menu>
      )}
      {!inChat && dock.backend === "connectome" && dock.projects.length > 0 && (Boolean(findCliAgent(dock.options, dock.cliView)) || dock.options.mode !== "batch_tag") && (
        <ProjectScopeButton
          projects={dock.projects}
          value={dock.options.scopeProjectId}
          onChange={(projectId) => dock.onOptionsChange({ ...dock.options, scopeProjectId: projectId })}
          buttonClassName="ct-composer-pill"
        />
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
  projects,
  inChat = false,
}: AiOptionsMenuProps) {
  const t = useTranslator(chatDict);
  const groups = buildProviderGroups(choices, cliView);
  const current = activeProviderGroup(options, groups);
  const cli = findCliAgent(options, cliView);
  const apiModel = modelOf(options.agent)?.model;
  const fullLabel = cli ? options.cliModel || t("defaultLabel") : apiModel || t("selectModel");
  const label =
    cli && !options.cliModel
      ? t("defaultLabel")
      : !cli && !apiModel
        ? t("selectModel")
        : shortModelLabel(fullLabel, current?.label);
  const set = (patch: Partial<AiOptions>) => onChange({ ...options, ...patch });

  return (
    <div className="ct-composer-model-wrap">
      <Menu
        up
        align="left"
        role="dialog"
        title={t("selectModel")}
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
                        <span>{t("defaultLabel")}</span>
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
                  <span>{t("customModelLabel")}</span>
                  <input
                    value={options.cliModel}
                    placeholder={t("enterModelNamePlaceholder")}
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
                  <span>{t("cliArchiveLabel")}</span>
                </label>
                {options.cliArchive && (
                  <label className="checkbox-inline">
                    <input
                      type="checkbox"
                      checked={options.cliAllowWrite}
                      onChange={(e) => set({ cliAllowWrite: e.target.checked })}
                    />
                    <span>{t("cliWriteLabel")}</span>
                  </label>
                )}
                {cli.supports_mcp && (
                  <label className="checkbox-inline">
                    <input
                      type="checkbox"
                      checked={options.cliMcp}
                      onChange={(e) => set({ cliMcp: e.target.checked })}
                    />
                    <span>{t("cliMcpLabel")}</span>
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
                <span>{t("addCustomModel")}</span>
              </button>
            )}

            {!inChat && projects.length > 0 && (cli || options.mode !== "batch_tag") && (
              <label className="field-group">
                <span>{t("projectWillAddLabel")}</span>
                <Select
                  value={options.scopeProjectId}
                  onChange={(value) => set({ scopeProjectId: value })}
                >
                  <option value="">{t("entireArchive")}</option>
                  {projects.map((p) => (
                    <option key={p.id} value={p.id}>
                      {p.name} ({p.chat_count})
                    </option>
                  ))}
                </Select>
              </label>
            )}

            {!inChat && apiModel && (
              <>
                {options.mode === "batch_tag" ? (
                  <label className="field-group">
                    <span>{t("targetTagLabel")}</span>
                    <input
                      value={options.targetTag}
                      placeholder={t("targetTagPlaceholder")}
                      onChange={(e) => set({ targetTag: e.target.value.replace(/^#/, "") })}
                    />
                  </label>
                ) : (
                  <>
                    {tags.length > 0 && (
                      <label className="field-group">
                        <span>{t("searchScopeLabel")}</span>
                        <Select
                          value={options.scopeTag}
                          onChange={(value) => set({ scopeTag: value })}
                        >
                          <option value="">{t("inEntireArchive")}</option>
                          {tags.map((tItem) => (
                            <option key={tItem.tag} value={tItem.tag}>
                              #{tItem.tag} ({tItem.count})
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
                        <span>{t("onlyMyMessages")}</span>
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
  const t = useTranslator(chatDict);
  const backends = getBackends();
  return (
    <div className="ct-tray">
      <div className="ct-backend" role="group" aria-label={t("chatBackendAria")}>
        {backends.map((b) => (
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
        <span className="ct-backend-limit" title={getGeminiLimitDetails()}>
          {getGeminiLimit()}
        </span>
      ) : (
        <AiOptionsMenu
          options={dock.options}
          onChange={dock.onOptionsChange}
          choices={dock.choices}
          onAddModel={dock.onAddModel}
          cliView={dock.cliView}
          tags={dock.tags}
          projects={dock.projects}
          inChat={inChat}
        />
      )}
      {!inChat && dock.backend === "connectome" && dock.projects.length > 0 && (Boolean(findCliAgent(dock.options, dock.cliView)) || dock.options.mode !== "batch_tag") && (
        <ProjectScopeButton
          projects={dock.projects}
          value={dock.options.scopeProjectId}
          onChange={(projectId) => dock.onOptionsChange({ ...dock.options, scopeProjectId: projectId })}
          buttonClassName="ct-composer-pill"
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
  isComposer = false,
  children,
}: DockProps & { isComposer?: boolean; children: ReactNode }) {
  const agent = findCliAgent(options, cliView);
  return (
    <div className={isComposer ? "gem-bottom-fade is-composer" : "gem-bottom-fade"}>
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
  const t = useTranslator(chatDict);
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

  const activeProject = dock.options.scopeProjectId
    ? dock.projects.find((p) => p.id === dock.options.scopeProjectId) ?? null
    : null;
  const placeholder = dictation.listening
    ? t("listening")
    : cliAgent
      ? activeProject
        ? t("phAskCliProject", { agent: cliAgent.label, project: activeProject.name })
        : t("phAskCli", { agent: cliAgent.label })
      : dock.options.mode === "synthesize"
        ? activeProject
          ? t("phSynthProject", { project: activeProject.name })
          : t("phSynth")
        : dock.options.mode === "batch_tag"
          ? t("phBatchTag")
          : activeProject
            ? t("phAskAiProject", { project: activeProject.name })
            : t("phAskAi");

  const isSimpleAsk =
    homeMode === "ask" && (!hasModel || dock.options.mode === "auto" || dock.options.mode === "rag");
  const showProjectScope =
    askActive && dock.projects.length > 0 && (Boolean(cliAgent) || dock.options.mode !== "batch_tag");

  return (
    <Dock {...dockForMenu}>
      <div className={`ct-composer ${rowOnly ? "ct-row-only" : isConnectome ? "ct-pills-mode" : ""}`}>
        {!rowOnly && <ComposerPills {...dockForMenu} inChat={false} />}
        {!rowOnly && isConnectome && (
          <div className="ct-home-top-row">
            <div className="ct-home-modes" role="group" aria-label={t("homeModeAria")}>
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
              <span>{t("homeAskAi")}</span>
            </button>
            {hasModel && (
              <>
                <button
                  type="button"
                  className={homeMode === "ask" && dock.options.mode === "synthesize" ? "active" : ""}
                  aria-pressed={homeMode === "ask" && dock.options.mode === "synthesize"}
                  onClick={() => chooseMode("ask", "synthesize")}
                  title={t("homeSynthesizeHint")}
                >
                  <Layers size={14} />
                  <span>{t("homeSynthesize")}</span>
                </button>
                <button
                  type="button"
                  className={homeMode === "ask" && dock.options.mode === "batch_tag" ? "active" : ""}
                  aria-pressed={homeMode === "ask" && dock.options.mode === "batch_tag"}
                  onClick={() => chooseMode("ask", "batch_tag")}
                  title={t("homeTagsHint")}
                >
                  <Tag size={14} />
                  <span>{t("homeTags")}</span>
                </button>
              </>
            )}
            <button
              type="button"
              className={homeMode === "search" ? "active" : ""}
              aria-pressed={homeMode === "search"}
              onClick={() => chooseMode("search")}
              title={t("homeSearchHint")}
            >
              <Search size={14} />
              <span>{t("homeSearch")}</span>
            </button>
          </div>
          {showProjectScope && (
            <ProjectScopeButton
              projects={dock.projects}
              value={dock.options.scopeProjectId}
              onChange={(projectId) =>
                dockForMenu.onOptionsChange({ ...dockForMenu.options, scopeProjectId: projectId })
              }
            />
          )}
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
                  aria-label={t("homeQuestionAria")}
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
                      title={t("modeTitle")}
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
                              <span>{t("homeAskAi")}</span>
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
                                  <span>{t("homeSynthesize")}</span>
                                  <small>{t("homeSynthesizeHint")}</small>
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
                                  <span>{t("homeTags")}</span>
                                  <small>{t("homeTagsHint")}</small>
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
                              <span>{t("homeSearch")}</span>
                              <small>{t("homeSearchMenuHint")}</small>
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
                      projects={dockForMenu.projects}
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
                      title={t("send")}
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
                      ? t("listening")
                      : !isConnectome
                        ? t("askGeminiPlaceholder")
                        : t("searchArchivePlaceholder")}
                  </span>
                </button>
                <div className="gem-composer-actions-right">
                  {isConnectome && (
                    <button
                      type="button"
                      className="gem-composer-circle-btn ct-composer-mode-btn"
                      onClick={() => chooseMode("ask")}
                      title={t("backToAskAi")}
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
  const t = useTranslator(chatDict);
  const dictation = useDictation({ onText: onValueChange, onError: dock.onNotice });
  return (
    <Dock {...dock} isComposer>
      <div className="ct-composer ct-pills-mode">
        <ComposerPills {...dock} inChat={inChat} />
        <div className="gem-composer-capsule is-ask">
          <textarea
            ref={inputRef}
            className="gem-composer-textarea"
            rows={1}
            value={value}
            placeholder={placeholder}
            aria-label={t("messageForAiAria")}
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
                  projects={dock.projects}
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
                title={t("send")}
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
  const t = useTranslator(chatDict);
  const label = listening ? t("stopDictation") : t("dictate");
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
