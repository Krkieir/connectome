import { useCallback, useEffect, useRef, useState, type KeyboardEvent } from "react";
import { ChevronDown, Database, Plus, RefreshCw, Search, Trash2, X } from "lucide-react";
import type { ApiClient } from "../api/client";
import type {
  AiConfig,
  AiProviderKind,
  AiProviderProfile,
  CliAgentsConfig,
  CliAgentsView,
  EmbeddingStatus,
} from "../api/types";
import { plural, useTranslator } from "../i18n";
import { settingsDict } from "../i18n/locales/settings";
import { modelId, modelOf } from "./agents";
import { CliAgentsSettingsSection } from "./CliAgentsSettingsSection";
import { Menu, MenuItem } from "./Menu";
import { Select } from "./Select";

const SAVE_DELAY_MS = 500;

type Translator = ReturnType<typeof useTranslator<typeof settingsDict.ru>>;

function getKinds(t: Translator): Record<AiProviderKind, { label: string; example: string; hint: string }> {
  return {
    open_ai_compatible: {
      label: t("aiKindOpenAi"),
      example: "https://api.example.com/v1",
      hint: t("aiKindOpenAiHint"),
    },
    anthropic: {
      label: t("aiKindAnthropic"),
      example: "https://api.example.com",
      hint: t("aiKindAnthropicHint"),
    },
    gemini: {
      label: t("aiKindGemini"),
      example: "https://api.example.com",
      hint: t("aiKindGeminiHint"),
    },
  };
}

const KIND_IDS: AiProviderKind[] = ["open_ai_compatible", "anthropic", "gemini"];

const LOCAL_SERVERS = [
  { name: "Ollama", base_url: "http://127.0.0.1:11434/v1" },
  { name: "LM Studio", base_url: "http://127.0.0.1:1234/v1" },
];

function errorText(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

function modelCount(n: number, t: Translator): string {
  if (n === 0) return t("aiNoModelsSelected");
  return `${n} ${plural(n, ["модель", "модели", "моделей"], ["model", "models"])}`;
}

const DEFAULT_CLI_CONFIG: CliAgentsConfig = {
  max_tool_rounds: 30,
  max_calls_per_round: 16,
  max_tool_result_chars: 20000,
  max_tool_trace_chars: 96000,
  max_history_chars: 120000,
  timeout_secs: 900,
  stop_on_repeat: true,
  effort: null,
  custom_instructions: "",
  default_use_archive: true,
  default_allow_write: false,
};

function getEffortOptions(t: Translator) {
  return [
    { value: "", label: t("aiEffortDefault") },
    { value: "none", label: t("aiEffortNone") },
    { value: "low", label: t("aiEffortLow") },
    { value: "medium", label: t("aiEffortMedium") },
    { value: "high", label: t("aiEffortHigh") },
    { value: "xhigh", label: t("aiEffortXHigh") },
    { value: "max", label: t("aiEffortMax") },
  ];
}

export function AiSettingsSection({
  client,
  cliView,
  onRefreshCli,
  onSaved,
}: {
  client: ApiClient;
  cliView: CliAgentsView | null;
  onRefreshCli: () => Promise<void>;
  onSaved: (config: AiConfig) => void;
}) {
  const t = useTranslator(settingsDict);
  const kinds = getKinds(t);
  const effortOptions = getEffortOptions(t);
  const [config, setConfig] = useState<AiConfig | null>(null);
  const [embStatus, setEmbStatus] = useState<EmbeddingStatus | null>(null);
  const [openId, setOpenId] = useState<string | null>(null);
  const [indexing, setIndexing] = useState(false);
  const [error, setError] = useState<string | null>(null);

  /** The latest edit that is not saved yet, and the queue that keeps saves in order. */
  const unsaved = useRef<AiConfig | null>(null);
  const saving = useRef<Promise<void>>(Promise.resolve());
  const saved = useRef(onSaved);
  saved.current = onSaved;
  const tRef = useRef(t);
  tRef.current = t;

  useEffect(() => {
    let mounted = true;
    client
      .getAiConfig()
      .then((cfg) => mounted && setConfig(cfg))
      .catch((err) => mounted && setError(errorText(err)));
    client
      .aiEmbeddingStatus()
      .then((s) => mounted && setEmbStatus(s))
      .catch(() => {});
    return () => {
      mounted = false;
    };
  }, [client]);

  const flush = useCallback(() => {
    const next = unsaved.current;
    unsaved.current = null;
    if (next) {
      saving.current = saving.current.then(async () => {
        try {
          // The answer is not put back into the form: the user may be typing already.
          saved.current(await client.saveAiConfig(next));
          setError(null);
        } catch (err) {
          setError(tRef.current("aiSaveFailed", { error: errorText(err) }));
        }
      });
    }
    return saving.current;
  }, [client]);

  useEffect(() => {
    if (!unsaved.current) return;
    const id = window.setTimeout(() => void flush(), SAVE_DELAY_MS);
    return () => window.clearTimeout(id);
  }, [config, flush]);

  // Closing the settings must not lose the last edit.
  useEffect(() => () => void flush(), [flush]);

  if (!config) {
    return error ? <div className="error-banner">{error}</div> : null;
  }

  const update = (change: (prev: AiConfig) => AiConfig) =>
    setConfig((prev) => {
      if (!prev) return prev;
      const next = change(prev);
      unsaved.current = next;
      return next;
    });
  const updateProfile = (id: string, patch: Partial<AiProviderProfile>) =>
    update((prev) => ({
      ...prev,
      profiles: prev.profiles.map((p) => (p.id === id ? { ...p, ...patch } : p)),
    }));
  const updateRoles = (patch: Partial<AiConfig["roles"]>) =>
    update((prev) => ({ ...prev, roles: { ...prev.roles, ...patch } }));
  const saveNow = (change: (prev: AiConfig) => AiConfig): Promise<void> => {
    const base = unsaved.current ?? config;
    const next = change(base);
    setConfig(next);
    unsaved.current = next;
    return flush();
  };

  const add = (kind: AiProviderKind, name: string, base_url: string) => {
    const id = `prof_${Date.now().toString(36)}`;
    update((prev) => ({
      ...prev,
      profiles: [
        ...prev.profiles,
        { id, name, kind, base_url, api_key: null, models: [], default_model: "" },
      ],
    }));
    setOpenId(id);
  };

  const { profiles, roles } = config;
  const withModels = profiles.filter((p) => p.models.length > 0);
  const embeddings = roles.embeddings;
  const embeddingProfiles = profiles.filter((p) => p.kind !== "anthropic");
  const embeddingReady = embeddings.mode === "http" && embeddings.model.trim() !== "";

  /** A role may point to a model that has just been removed: then nothing is chosen. */
  const roleValue = (profileId?: string | null, model?: string | null) => {
    const p = withModels.find((x) => x.id === profileId);
    if (!p) return "";
    const name = model && p.models.includes(model) ? model : p.default_model || p.models[0];
    return modelId({ profile_id: p.id, model: name });
  };
  const modelOptions = withModels.map((p) => (
    <optgroup key={p.id} label={p.name}>
      {p.models.map((m) => (
        <option key={m} value={modelId({ profile_id: p.id, model: m })}>
          {m}
        </option>
      ))}
    </optgroup>
  ));

  const prepareSearch = async () => {
    setIndexing(true);
    setError(null);
    try {
      await flush();
      setEmbStatus(await client.aiRebuildEmbeddings());
    } catch (err) {
      setError(errorText(err));
    } finally {
      setIndexing(false);
    }
  };

  return (
    <>
      {error && <div className="error-banner">{error}</div>}

      <section className="ct-setting">
        <div className="ct-setting-head">
          <h3>{t("aiProvidersTitle")}</h3>
          <Menu
            title={t("aiAddProviderTitle")}
            buttonClassName="btn-secondary"
            trigger={
              <>
                <Plus size={15} />
                <span>{t("add")}</span>
              </>
            }
          >
            {(close) => (
              <>
                <div className="ct-menu-label">{t("aiCustomUrlGroup")}</div>
                {KIND_IDS.map((kind) => (
                  <MenuItem
                    key={kind}
                    label={kinds[kind].label}
                    onClick={() => {
                      close();
                      add(kind, "", "");
                    }}
                  />
                ))}
                <div className="ct-menu-sep" />
                <div className="ct-menu-label">{t("aiLocalServersGroup")}</div>
                {LOCAL_SERVERS.map((s) => (
                  <MenuItem
                    key={s.name}
                    label={s.name}
                    hint={new URL(s.base_url).host}
                    onClick={() => {
                      close();
                      add("open_ai_compatible", s.name, s.base_url);
                    }}
                  />
                ))}
              </>
            )}
          </Menu>
        </div>
        {profiles.length === 0 ? (
          <p>{t("aiProvidersEmpty")}</p>
        ) : (
          <div className="ct-source-list ct-provider-list">
            {profiles.map((p) => (
              <ProviderRow
                key={p.id}
                client={client}
                profile={p}
                open={openId === p.id}
                onToggle={() => setOpenId(openId === p.id ? null : p.id)}
                onChange={(patch) => updateProfile(p.id, patch)}
                onRemove={() =>
                  update((prev) => ({
                    ...prev,
                    profiles: prev.profiles.filter((x) => x.id !== p.id),
                  }))
                }
              />
            ))}
          </div>
        )}
      </section>

      {withModels.length > 0 && (
        <section className="ct-setting">
          <h3>{t("aiRolesTitle")}</h3>
          <div className="ct-setting-rows">
            <label className="ct-setting-row">
              <span>
                {t("aiRolePrimary")}
                <small>{t("aiRolePrimaryDesc")}</small>
              </span>
              <Select
                className="gem-input"
                aria-label={t("aiRolePrimaryAria")}
                value={roleValue(roles.chat_profile_id, roles.chat_model) || roleValue(withModels[0].id)}
                onChange={(value) => {
                  const choice = modelOf(value);
                  updateRoles({ chat_profile_id: choice?.profile_id, chat_model: choice?.model });
                }}
              >
                {modelOptions}
              </Select>
            </label>
            <label className="ct-setting-row">
              <span>
                {t("aiRoleFast")}
                <small>{t("aiRoleFastDesc")}</small>
              </span>
              <Select
                className="gem-input"
                aria-label={t("aiRoleFastAria")}
                value={roleValue(roles.fast_profile_id, roles.fast_model)}
                onChange={(value) => {
                  const choice = modelOf(value);
                  updateRoles({
                    fast_profile_id: choice?.profile_id ?? null,
                    fast_model: choice?.model ?? null,
                  });
                }}
              >
                <option value="">{t("aiRoleFastSame")}</option>
                {modelOptions}
              </Select>
            </label>
          </div>
        </section>
      )}

      {embeddingProfiles.length > 0 && (
        <section className="ct-setting">
          <h3>{t("aiSemanticTitle")}</h3>
          <p>{t("aiSemanticDesc")}</p>
          <div className="ct-setting-rows">
            <label className="ct-setting-row">
              <span>{t("aiSemanticProvider")}</span>
              <Select
                className="gem-input"
                aria-label={t("aiSemanticProviderAria")}
                value={
                  embeddings.mode === "http" &&
                  embeddingProfiles.some((p) => p.id === embeddings.profile_id)
                    ? embeddings.profile_id
                    : ""
                }
                onChange={(id) =>
                  updateRoles({
                    embeddings: id ? { mode: "http", profile_id: id, model: "" } : { mode: "off" },
                  })
                }
              >
                <option value="">{t("disabled")}</option>
                {embeddingProfiles.map((p) => (
                  <option key={p.id} value={p.id}>
                    {p.name || kinds[p.kind].label}
                  </option>
                ))}
              </Select>
            </label>
            {embeddings.mode === "http" && (
              <label className="ct-setting-row">
                <span>{t("aiSemanticModel")}</span>
                <input
                  className="gem-input"
                  value={embeddings.model}
                  placeholder={t("aiSemanticModelPlaceholder")}
                  spellCheck={false}
                  onChange={(e) =>
                    updateRoles({ embeddings: { ...embeddings, model: e.target.value } })
                  }
                />
              </label>
            )}
          </div>
          {embeddingReady && (
            <div className="ct-setting-actions">
              <button
                type="button"
                className="btn-secondary"
                disabled={indexing}
                onClick={() => void prepareSearch()}
              >
                {indexing ? <RefreshCw size={15} className="spin" /> : <Database size={15} />}
                <span>{indexing ? t("aiSemanticPreparing") : t("aiSemanticPrepare")}</span>
              </button>
              {embStatus && !indexing && (
                <small>
                  {t("aiSemanticProgress", {
                    done: embStatus.embedded_chats,
                    total: embStatus.total_chats,
                  })}
                </small>
              )}
            </div>
          )}
        </section>
      )}

      {withModels.length > 0 && (
        <section className="ct-setting">
          <label className="ct-setting-row">
            <span>
              {t("aiAutoProcess")}
              <small>{t("aiAutoProcessDesc")}</small>
            </span>
            <span className="ct-switch">
              <input
                type="checkbox"
                role="switch"
                checked={Boolean(config.auto_process_after_sync)}
                onChange={(e) => {
                  const on = e.target.checked;
                  update((prev) => ({ ...prev, auto_process_after_sync: on }));
                }}
              />
            </span>
          </label>
        </section>
      )}

      {(() => {
        const cli = { ...DEFAULT_CLI_CONFIG, ...(config.cli_agents ?? {}) };
        const updateCli = (patch: Partial<CliAgentsConfig>) =>
          update((prev) => ({
            ...prev,
            cli_agents: { ...DEFAULT_CLI_CONFIG, ...(prev.cli_agents ?? {}), ...patch },
          }));
        const saveCliNow = (patch: Partial<CliAgentsConfig>) =>
          saveNow((prev) => ({
            ...prev,
            cli_agents: { ...DEFAULT_CLI_CONFIG, ...(prev.cli_agents ?? {}), ...patch },
          }));
        const numChange = (
          key: keyof CliAgentsConfig,
          raw: string,
          min: number,
          max: number,
        ) => {
          const n = Number(raw);
          if (!Number.isFinite(n)) return;
          updateCli({ [key]: Math.min(max, Math.max(min, Math.round(n))) } as Partial<CliAgentsConfig>);
        };
        return (
          <>
            <CliAgentsSettingsSection
              client={client}
              cliConfig={cli}
              cliView={cliView}
              onRefreshCli={onRefreshCli}
              onSaveCliPatch={saveCliNow}
            />
            <section className="ct-setting">
              <div className="ct-setting-head">
                <h3>{t("aiCliAdvancedTitle")}</h3>
                <button
                  type="button"
                  className="btn-secondary"
                  onClick={() =>
                    update((prev) => ({
                      ...prev,
                      cli_agents: {
                        ...DEFAULT_CLI_CONFIG,
                        accounts: prev.cli_agents?.accounts,
                        active_accounts: prev.cli_agents?.active_accounts,
                      },
                    }))
                  }
                >
                  <span>{t("reset")}</span>
                </button>
              </div>
            <p>
              {t("aiCliAdvancedDesc")}
              <code>ai_config.json</code>.
            </p>
            <div className="ct-setting-rows">
              <label className="ct-setting-row">
                <span>
                  {t("aiEffort")}
                  <small>{t("aiEffortDesc")}</small>
                </span>
                <Select
                  className="gem-input"
                  aria-label={t("aiEffortAria")}
                  value={cli.effort ?? ""}
                  onChange={(value) => updateCli({ effort: value || null })}
                >
                  {effortOptions.map((opt) => (
                    <option key={opt.value} value={opt.value}>
                      {opt.label}
                    </option>
                  ))}
                </Select>
              </label>

              <label className="ct-setting-row">
                <span>
                  {t("aiMaxToolRounds")}
                  <small>{t("aiMaxToolRoundsDesc")}</small>
                </span>
                <input
                  type="number"
                  className="gem-input"
                  min={0}
                  max={500}
                  value={cli.max_tool_rounds}
                  onChange={(e) => numChange("max_tool_rounds", e.target.value, 0, 500)}
                />
              </label>

              <label className="ct-setting-row">
                <span>
                  {t("aiStopOnRepeat")}
                  <small>{t("aiStopOnRepeatDesc")}</small>
                </span>
                <span className="ct-switch">
                  <input
                    type="checkbox"
                    role="switch"
                    checked={cli.stop_on_repeat}
                    onChange={(e) => updateCli({ stop_on_repeat: e.target.checked })}
                  />
                </span>
              </label>

              <label className="ct-setting-row">
                <span>
                  {t("aiMaxCallsPerRound")}
                  <small>{t("aiMaxCallsPerRoundDesc")}</small>
                </span>
                <input
                  type="number"
                  className="gem-input"
                  min={1}
                  max={64}
                  value={cli.max_calls_per_round}
                  onChange={(e) => numChange("max_calls_per_round", e.target.value, 1, 64)}
                />
              </label>

              <label className="ct-setting-row">
                <span>
                  {t("aiTimeoutSecs")}
                  <small>{t("aiTimeoutSecsDesc")}</small>
                </span>
                <input
                  type="number"
                  className="gem-input"
                  min={30}
                  max={3600}
                  value={cli.timeout_secs}
                  onChange={(e) => numChange("timeout_secs", e.target.value, 30, 3600)}
                />
              </label>

              <label className="ct-setting-row">
                <span>
                  {t("aiMaxToolResultChars")}
                  <small>{t("aiMaxToolResultCharsDesc")}</small>
                </span>
                <input
                  type="number"
                  className="gem-input"
                  min={1000}
                  max={200000}
                  step={1000}
                  value={cli.max_tool_result_chars}
                  onChange={(e) => numChange("max_tool_result_chars", e.target.value, 1000, 200000)}
                />
              </label>

              <label className="ct-setting-row">
                <span>
                  {t("aiMaxToolTraceChars")}
                  <small>{t("aiMaxToolTraceCharsDesc")}</small>
                </span>
                <input
                  type="number"
                  className="gem-input"
                  min={10000}
                  max={400000}
                  step={5000}
                  value={cli.max_tool_trace_chars}
                  onChange={(e) => numChange("max_tool_trace_chars", e.target.value, 10000, 400000)}
                />
              </label>

              <label className="ct-setting-row">
                <span>
                  {t("aiMaxHistoryChars")}
                  <small>{t("aiMaxHistoryCharsDesc")}</small>
                </span>
                <input
                  type="number"
                  className="gem-input"
                  min={10000}
                  max={400000}
                  step={5000}
                  value={cli.max_history_chars}
                  onChange={(e) => numChange("max_history_chars", e.target.value, 10000, 400000)}
                />
              </label>

              <label className="ct-setting-row">
                <span>
                  {t("aiDefaultUseArchive")}
                  <small>{t("aiDefaultUseArchiveDesc")}</small>
                </span>
                <span className="ct-switch">
                  <input
                    type="checkbox"
                    role="switch"
                    checked={cli.default_use_archive}
                    onChange={(e) =>
                      updateCli({
                        default_use_archive: e.target.checked,
                        default_allow_write: e.target.checked ? cli.default_allow_write : false,
                      })
                    }
                  />
                </span>
              </label>

              {cli.default_use_archive && (
                <label className="ct-setting-row">
                  <span>
                    {t("aiDefaultAllowWrite")}
                    <small>{t("aiDefaultAllowWriteDesc")}</small>
                  </span>
                  <span className="ct-switch">
                    <input
                      type="checkbox"
                      role="switch"
                      checked={cli.default_allow_write}
                      onChange={(e) => updateCli({ default_allow_write: e.target.checked })}
                    />
                  </span>
                </label>
              )}

              <label className="field-group" style={{ marginTop: 8 }}>
                <span>{t("aiCustomInstructions")}</span>
                <textarea
                  className="gem-input"
                  rows={3}
                  maxLength={4000}
                  placeholder={t("aiCustomInstructionsPlaceholder")}
                  value={cli.custom_instructions}
                  onChange={(e) => updateCli({ custom_instructions: e.target.value })}
                />
              </label>
            </div>
          </section>
          </>
        );
      })()}
    </>
  );
}

function ProviderRow({
  client,
  profile,
  open,
  onToggle,
  onChange,
  onRemove,
}: {
  client: ApiClient;
  profile: AiProviderProfile;
  open: boolean;
  onToggle: () => void;
  onChange: (patch: Partial<AiProviderProfile>) => void;
  onRemove: () => void;
}) {
  const t = useTranslator(settingsDict);
  const kinds = getKinds(t);
  const [available, setAvailable] = useState<string[] | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [text, setText] = useState("");
  const [removing, setRemoving] = useState(false);

  const kind = kinds[profile.kind];
  /** A saved key arrives masked, so it is shown as a placeholder and typed over, not edited. */
  const maskedKey = profile.api_key?.includes("***") ? profile.api_key : null;
  const addressOk = /^https?:\/\/[^/\s]+/.test(profile.base_url.trim());

  const setModels = (models: string[]) =>
    onChange({
      models,
      default_model: models.includes(profile.default_model)
        ? profile.default_model
        : (models[0] ?? ""),
    });
  const toggleModel = (model: string) =>
    setModels(
      profile.models.includes(model)
        ? profile.models.filter((m) => m !== model)
        : [...profile.models, model],
    );

  const loadModels = async () => {
    setLoading(true);
    setError(null);
    try {
      const models = await client.listAiModels(profile);
      setAvailable(models);
      if (models.length === 0) setError(t("aiProviderEmptyList"));
    } catch (err) {
      setError(t("aiProviderListError", { error: errorText(err) }));
    } finally {
      setLoading(false);
    }
  };

  const query = text.trim();
  const found = (available ?? []).filter((m) => m.toLowerCase().includes(query.toLowerCase()));
  const canAdd = query !== "" && !profile.models.includes(query);
  const addTyped = () => {
    if (!canAdd) return;
    setModels([...profile.models, query]);
    setText("");
  };
  const onModelKey = (e: KeyboardEvent) => {
    if (e.key !== "Enter") return;
    e.preventDefault();
    addTyped();
  };

  return (
    <div className={`ct-source ${open ? "open" : ""}`}>
      <button type="button" className="ct-provider-head" aria-expanded={open} onClick={onToggle}>
        <span className="ct-menu-item-text">
          <strong>{profile.name || kind.label}</strong>
          <small>
            {[profile.name && kind.label, modelCount(profile.models.length, t)]
              .filter(Boolean)
              .join(" · ")}
          </small>
        </span>
        <ChevronDown size={16} aria-hidden="true" />
      </button>

      {open && (
        <div className="ct-provider-body">
          <div className="ct-provider-fields">
            <label className="field-group">
              <span>{t("aiProviderName")}</span>
              <input
                value={profile.name}
                placeholder={t("aiProviderNamePlaceholder")}
                autoFocus={!profile.name}
                onChange={(e) => onChange({ name: e.target.value })}
              />
            </label>
            <label className="field-group">
              <span>{t("aiProviderKind")}</span>
              <Select
                value={profile.kind}
                onChange={(value) => {
                  setAvailable(null);
                  onChange({ kind: value as AiProviderKind });
                }}
              >
                {KIND_IDS.map((k) => (
                  <option key={k} value={k}>
                    {kinds[k].label}
                  </option>
                ))}
              </Select>
            </label>
            <label className="field-group">
              <span>{t("aiProviderUrl")}</span>
              <input
                value={profile.base_url}
                placeholder={kind.example}
                inputMode="url"
                spellCheck={false}
                onChange={(e) => onChange({ base_url: e.target.value })}
              />
              <small>{kind.hint}</small>
            </label>
            <label className="field-group">
              <span>{t("aiProviderKey")}</span>
              <input
                type="password"
                autoComplete="off"
                value={maskedKey ? "" : (profile.api_key ?? "")}
                placeholder={
                  maskedKey ? t("aiProviderKeySaved", { masked: maskedKey }) : t("aiProviderKeyNotSet")
                }
                onChange={(e) => onChange({ api_key: e.target.value || null })}
              />
              <small>
                {maskedKey ? (
                  <button
                    type="button"
                    className="ct-link-btn"
                    onClick={() => onChange({ api_key: null })}
                  >
                    {t("aiProviderKeyRemove")}
                  </button>
                ) : (
                  t("aiProviderKeyLocalHint")
                )}
              </small>
            </label>
          </div>

          <div className="field-group">
            <span>{t("aiProviderModels")}</span>
            <div className="ct-model-add">
              <input
                value={text}
                aria-label={available ? t("aiProviderModelSearchAria") : t("aiProviderModelNameAria")}
                placeholder={
                  available ? t("aiProviderModelSearchPlaceholder") : t("aiProviderModelNamePlaceholder")
                }
                spellCheck={false}
                onChange={(e) => setText(e.target.value)}
                onKeyDown={onModelKey}
              />
              {canAdd && (
                <button type="button" className="btn-secondary" onClick={addTyped}>
                  <Plus size={15} />
                  <span>{t("add")}</span>
                </button>
              )}
              <button
                type="button"
                className="btn-secondary"
                disabled={loading || !addressOk}
                title={addressOk ? undefined : t("aiProviderNeedUrlTitle")}
                onClick={() => void loadModels()}
              >
                {loading ? <RefreshCw size={15} className="spin" /> : <Search size={15} />}
                <span>{available ? t("aiProviderRefreshList") : t("aiProviderLoadList")}</span>
              </button>
            </div>
            {found.length > 0 && (
              <div className="ct-check-list ct-model-list">
                {found.map((m) => (
                  <label key={m}>
                    <input
                      type="checkbox"
                      checked={profile.models.includes(m)}
                      onChange={() => toggleModel(m)}
                    />
                    <span>{m}</span>
                  </label>
                ))}
              </div>
            )}
            {profile.models.length > 0 && (
              <div className="ct-model-chips">
                {profile.models.map((m) => (
                  <span key={m} className="tag-chip">
                    {m}
                    <button
                      type="button"
                      className="tag-remove"
                      title={t("aiProviderRemoveModel", { model: m })}
                      onClick={() => toggleModel(m)}
                    >
                      <X size={12} />
                    </button>
                  </span>
                ))}
              </div>
            )}
            {error && <div className="error-banner">{error}</div>}
          </div>

          <div className="ct-setting-actions">
            {removing ? (
              <>
                <small>{t("aiProviderRemoveConfirm")}</small>
                <button type="button" className="ct-danger-btn" onClick={onRemove}>
                  {t("remove")}
                </button>
                <button type="button" className="ct-text-btn" onClick={() => setRemoving(false)}>
                  {t("cancel")}
                </button>
              </>
            ) : (
              <button type="button" className="ct-text-btn ct-remove" onClick={() => setRemoving(true)}>
                <Trash2 size={14} />
                {t("aiProviderRemoveBtn")}
              </button>
            )}
          </div>
        </div>
      )}
    </div>
  );
}
