import { useEffect, useState } from "react";
import { ChevronDown, Database, Pencil, Plus, RefreshCw, Sparkles, Trash2 } from "lucide-react";
import type { ApiClient } from "../api/client";
import type {
  AiConfig,
  AiProviderKind,
  AiProviderProfile,
  EmbeddingStatus,
} from "../api/types";
import { Select } from "./Select";

const PROVIDER_PRESETS: Array<{
  label: string;
  kind: AiProviderKind;
  base_url: string;
  default_model: string;
  embedding_model?: string;
}> = [
  {
    label: "Ollama",
    kind: "open_ai_compatible",
    base_url: "http://127.0.0.1:11434/v1",
    default_model: "qwen2.5:14b",
    embedding_model: "bge-m3",
  },
  {
    label: "LM Studio",
    kind: "open_ai_compatible",
    base_url: "http://127.0.0.1:1234/v1",
    default_model: "local-model",
  },
  {
    label: "OpenCode (zero-retention)",
    kind: "open_ai_compatible",
    base_url: "http://127.0.0.1:4096/v1",
    default_model: "opencode-zero-retention",
  },
  {
    label: "OpenAI",
    kind: "open_ai_compatible",
    base_url: "https://api.openai.com/v1",
    default_model: "gpt-4o-mini",
    embedding_model: "text-embedding-3-small",
  },
  {
    label: "OpenRouter",
    kind: "open_ai_compatible",
    base_url: "https://openrouter.ai/api/v1",
    default_model: "anthropic/claude-3.5-sonnet",
  },
  {
    label: "DeepSeek",
    kind: "open_ai_compatible",
    base_url: "https://api.deepseek.com/v1",
    default_model: "deepseek-chat",
  },
  {
    label: "Anthropic",
    kind: "anthropic",
    base_url: "https://api.anthropic.com/v1",
    default_model: "claude-3-5-sonnet-latest",
  },
  {
    label: "Gemini API",
    kind: "gemini",
    base_url: "https://generativelanguage.googleapis.com/v1beta",
    default_model: "gemini-2.5-flash",
    embedding_model: "text-embedding-004",
  },
];

export function AiSettingsSection({ client }: { client: ApiClient }) {
  const [aiConfig, setAiConfig] = useState<AiConfig>({
    profiles: [],
    roles: { embeddings: { mode: "off" } },
  });
  const [embStatus, setEmbStatus] = useState<EmbeddingStatus | null>(null);
  const [modelsByProfile, setModelsByProfile] = useState<Record<string, string[]>>({});
  const [providerMenuOpen, setProviderMenuOpen] = useState(false);
  const [manualModelIds, setManualModelIds] = useState<Record<string, boolean>>({});
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let mounted = true;
    Promise.all([client.getAiConfig(), client.aiEmbeddingStatus()])
      .then(([cfg, emb]) => {
        if (!mounted) return;
        setAiConfig(cfg);
        setEmbStatus(emb);
      })
      .catch(() => {});
    return () => {
      mounted = false;
    };
  }, [client]);

  const addPresetProfile = (idx: number) => {
    const p = PROVIDER_PRESETS[idx];
    const id = `prof_${Date.now().toString(36)}`;
    const next: AiProviderProfile = {
      id,
      name: p.label,
      kind: p.kind,
      base_url: p.base_url,
      api_key: null,
      default_model: p.default_model,
      embedding_model: p.embedding_model ?? null,
    };
    setAiConfig((prev) => ({
      ...prev,
      profiles: [...prev.profiles, next],
      roles: {
        ...prev.roles,
        chat_profile_id: prev.roles.chat_profile_id ?? id,
      },
    }));
  };

  const handleFetchModels = async (profile: AiProviderProfile) => {
    setBusy(true);
    setError(null);
    setStatus(null);
    try {
      const models = await client.listAiModels(profile);
      setModelsByProfile((prev) => ({ ...prev, [profile.id]: models }));
      setManualModelIds((prev) => ({ ...prev, [profile.id]: false }));
      setStatus(`Загружено моделей (${profile.name}): ${models.length}`);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleDetectLocalServers = async () => {
    setBusy(true);
    setError(null);
    setStatus("Поиск локальных серверов Ollama / LM Studio...");
    const candidates = [
      { label: "Ollama", base_url: "http://127.0.0.1:11434/v1", embedding_model: "bge-m3" },
      { label: "LM Studio", base_url: "http://127.0.0.1:1234/v1", embedding_model: null },
    ];
    const found: string[] = [];
    for (const c of candidates) {
      try {
        const probeProfile: AiProviderProfile = {
          id: `probe_${c.label.toLowerCase()}`,
          name: c.label,
          kind: "open_ai_compatible",
          base_url: c.base_url,
          api_key: null,
          default_model: "local-model",
          embedding_model: c.embedding_model,
        };
        const models = await client.listAiModels(probeProfile);
        if (models.length > 0) {
          found.push(`${c.label} (${models.length} мод.)`);
          setAiConfig((prev) => {
            if (prev.profiles.some((p) => p.base_url === c.base_url)) return prev;
            const id = `prof_${Date.now().toString(36)}_${c.label.replace(/\s+/g, "").toLowerCase()}`;
            return {
              ...prev,
              profiles: [
                ...prev.profiles,
                {
                  ...probeProfile,
                  id,
                  default_model: models[0],
                },
              ],
              roles: {
                ...prev.roles,
                chat_profile_id: prev.roles.chat_profile_id ?? id,
              },
            };
          });
        }
      } catch {
        // Server not running locally
      }
    }
    setBusy(false);
    if (found.length > 0) {
      setStatus(`Обнаружены локальные серверы: ${found.join(", ")}`);
    } else {
      setStatus(
        "Локальные Ollama (11434) и LM Studio (1234) не найдены. Запустите сервер или подключите облачный профиль (для OpenCode CLI: opencode serve).",
      );
    }
  };

  const handleSave = async () => {
    setBusy(true);
    setError(null);
    setStatus(null);
    try {
      const saved = await client.saveAiConfig(aiConfig);
      setAiConfig(saved);
      const emb = await client.aiEmbeddingStatus();
      setEmbStatus(emb);
      setStatus("Настройки AI сохранены в локальный кэш.");
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleRebuildEmbeddings = async () => {
    setBusy(true);
    setError(null);
    setStatus("Индексация векторных эмбеддингов...");
    try {
      await client.saveAiConfig(aiConfig);
      const next = await client.aiRebuildEmbeddings();
      setEmbStatus(next);
      setStatus(
        `Векторы обновлены: ${next.embedded_chats}/${next.total_chats} чатов (${next.embedded_chunks} чанков).`,
      );
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="gemini-sync-card">
      <div className="gemini-sync-header">
        <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
          <Sparkles size={16} />
          <strong>Подключённые модели</strong>
        </div>
        {embStatus && (
          <span className="stat-label">
            Поиск по смыслу, обработано: {embStatus.embedded_chats}/{embStatus.total_chats}
          </span>
        )}
      </div>

      <div className="ai-add-service-wrap">
        <button
          type="button"
          className="btn-secondary ai-add-service-btn"
          onClick={() => setProviderMenuOpen((v) => !v)}
        >
          <Plus size={14} />
          <span>Добавить модель</span>
          <ChevronDown size={14} />
        </button>

        {providerMenuOpen && (
          <div className="ai-provider-submenu">
            <div className="ai-provider-submenu-group">Локальные</div>
            {PROVIDER_PRESETS.map((p, idx) =>
              p.label === "Ollama" || p.label === "LM Studio" ? (
                <button
                  key={p.label}
                  type="button"
                  className="ai-provider-submenu-item"
                  onClick={() => {
                    addPresetProfile(idx);
                    setProviderMenuOpen(false);
                  }}
                >
                  <span>{p.label}</span>
                  <small>{p.default_model}</small>
                </button>
              ) : null,
            )}
            <div className="ai-provider-submenu-divider" />
            <div className="ai-provider-submenu-group">Облачные API</div>
            {PROVIDER_PRESETS.map((p, idx) =>
              p.label !== "Ollama" && p.label !== "LM Studio" ? (
                <button
                  key={p.label}
                  type="button"
                  className="ai-provider-submenu-item"
                  onClick={() => {
                    addPresetProfile(idx);
                    setProviderMenuOpen(false);
                  }}
                >
                  <span>{p.label}</span>
                  <small>{p.default_model}</small>
                </button>
              ) : null,
            )}
          </div>
        )}
      </div>

      {aiConfig.profiles.map((prof, idx) => (
        <div key={prof.id} className="ai-profile-card">
          <div className="ai-profile-head">
            <input
              className="ai-profile-name"
              value={prof.name}
              onChange={(e) => {
                const next = [...aiConfig.profiles];
                next[idx] = { ...prof, name: e.target.value };
                setAiConfig({ ...aiConfig, profiles: next });
              }}
            />
            <button
              type="button"
              className="btn-secondary"
              disabled={busy}
              onClick={() => void handleFetchModels(prof)}
            >
              <RefreshCw size={13} />
              <span>Модели</span>
            </button>
            <button
              type="button"
              className="icon-btn"
              title="Удалить"
              onClick={() =>
                setAiConfig({
                  ...aiConfig,
                  profiles: aiConfig.profiles.filter((p) => p.id !== prof.id),
                })
              }
            >
              <Trash2 size={14} />
            </button>
          </div>

          <div className="ai-profile-grid">
            <input
              className="ai-input"
              value={prof.base_url}
              placeholder="Base URL"
              onChange={(e) => {
                const next = [...aiConfig.profiles];
                next[idx] = { ...prof, base_url: e.target.value };
                setAiConfig({ ...aiConfig, profiles: next });
              }}
            />
            <input
              className="ai-input"
              type="password"
              value={prof.api_key ?? ""}
              placeholder="API Key (опц. для локальных)"
              onChange={(e) => {
                const next = [...aiConfig.profiles];
                next[idx] = { ...prof, api_key: e.target.value || null };
                setAiConfig({ ...aiConfig, profiles: next });
              }}
            />
            <div style={{ display: "flex", gap: 4, alignItems: "center" }}>
              {modelsByProfile[prof.id]?.length && !manualModelIds[prof.id] ? (
                <Select
                  className="ai-select"
                  value={prof.default_model}
                  onChange={(value) => {
                    const next = [...aiConfig.profiles];
                    next[idx] = { ...prof, default_model: value };
                    setAiConfig({ ...aiConfig, profiles: next });
                  }}
                >
                  {!modelsByProfile[prof.id].includes(prof.default_model) &&
                    prof.default_model && (
                      <option value={prof.default_model}>
                        {prof.default_model}
                      </option>
                    )}
                  {modelsByProfile[prof.id].map((m) => (
                    <option key={m} value={m}>
                      {m}
                    </option>
                  ))}
                </Select>
              ) : (
                <input
                  className="ai-input"
                  value={prof.default_model}
                  placeholder="Модель"
                  onChange={(e) => {
                    const next = [...aiConfig.profiles];
                    next[idx] = { ...prof, default_model: e.target.value };
                    setAiConfig({ ...aiConfig, profiles: next });
                  }}
                />
              )}
              {modelsByProfile[prof.id]?.length ? (
                <button
                  type="button"
                  className="icon-btn"
                  title={
                    manualModelIds[prof.id]
                      ? "Выбрать из списка"
                      : "Ввести вручную"
                  }
                  onClick={() =>
                    setManualModelIds((prev) => ({
                      ...prev,
                      [prof.id]: !prev[prof.id],
                    }))
                  }
                >
                  <Pencil size={13} />
                </button>
              ) : null}
            </div>
          </div>
        </div>
      ))}

      {aiConfig.profiles.length > 0 && (
        <div className="ai-profile-grid">
          <div>
            <span className="stat-label">Основная модель</span>
            <Select
              className="ai-select"
              value={aiConfig.roles.chat_profile_id ?? ""}
              onChange={(value) =>
                setAiConfig({
                  ...aiConfig,
                  roles: { ...aiConfig.roles, chat_profile_id: value || null },
                })
              }
            >
              <option value="">Первая в списке</option>
              {aiConfig.profiles.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name} ({p.default_model})
                </option>
              ))}
            </Select>
          </div>

          <div>
            <span className="stat-label">Быстрая, для тегов и отбора чатов</span>
            <Select
              className="ai-select"
              value={aiConfig.roles.fast_profile_id ?? ""}
              onChange={(value) =>
                setAiConfig({
                  ...aiConfig,
                  roles: { ...aiConfig.roles, fast_profile_id: value || null },
                })
              }
            >
              <option value="">Как основная</option>
              {aiConfig.profiles.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name} ({p.default_model})
                </option>
              ))}
            </Select>
          </div>

          <div>
            <span className="stat-label">Поиск по смыслу</span>
            <div style={{ display: "flex", gap: 6 }}>
              <Select
                className="ai-select"
                value={
                  aiConfig.roles.embeddings.mode === "http"
                    ? aiConfig.roles.embeddings.profile_id
                    : ""
                }
                onChange={(value) => {
                  const pid = value;
                  if (!pid) {
                    setAiConfig({
                      ...aiConfig,
                      roles: { ...aiConfig.roles, embeddings: { mode: "off" } },
                    });
                  } else {
                    const prof = aiConfig.profiles.find((p) => p.id === pid);
                    setAiConfig({
                      ...aiConfig,
                      roles: {
                        ...aiConfig.roles,
                        embeddings: {
                          mode: "http",
                          profile_id: pid,
                          model: prof?.embedding_model || "bge-m3",
                        },
                      },
                    });
                  }
                }}
              >
                <option value="">Выключен, только по словам</option>
                {aiConfig.profiles.map((p) => (
                  <option key={p.id} value={p.id}>
                    {p.name}
                  </option>
                ))}
              </Select>
              {aiConfig.roles.embeddings.mode === "http" && (
                <input
                  className="ai-input"
                  style={{ width: 105 }}
                  value={aiConfig.roles.embeddings.model}
                  onChange={(e) =>
                    setAiConfig({
                      ...aiConfig,
                      roles: {
                        ...aiConfig.roles,
                        embeddings: {
                          mode: "http",
                          profile_id:
                            aiConfig.roles.embeddings.mode === "http"
                              ? aiConfig.roles.embeddings.profile_id
                              : "",
                          model: e.target.value,
                        },
                      },
                    })
                  }
                  placeholder="bge-m3"
                />
              )}
            </div>
          </div>
        </div>
      )}

      <div style={{ display: "flex", flexDirection: "column", gap: 6, marginBottom: 10 }}>
        <label style={{ display: "inline-flex", alignItems: "center", gap: 6, fontSize: 12, cursor: "pointer" }}>
          <input
            type="checkbox"
            checked={Boolean(aiConfig.auto_process_after_sync)}
            onChange={(e) =>
              setAiConfig((prev) => ({
                ...prev,
                auto_process_after_sync: e.target.checked,
              }))
            }
          />
          <span>После обновления разбирать новые чаты: готовить к поиску по смыслу и предлагать проект. Проекты, выбранные вами, не меняются</span>
        </label>
        {aiConfig.profiles.some((p) => p.name.toLowerCase().includes("opencode")) && (
          <div style={{ fontSize: 11, color: "#f59e0b", padding: "6px 8px", borderRadius: 6, border: "1px solid rgba(245,158,11,0.3)" }}>
            Приватность OpenCode: используйте только zero-retention модели. Перед отправкой личных чатов убедитесь, что провайдер не сохраняет историю. Если локальный OpenCode CLI недоступен, запустите <code>opencode serve</code>.
          </div>
        )}
      </div>

      <div className="settings-actions">
        <button
          type="button"
          className="btn-primary"
          disabled={busy}
          onClick={() => void handleSave()}
        >
          <span>Сохранить</span>
        </button>
        <button
          type="button"
          className="btn-secondary"
          disabled={busy}
          onClick={() => void handleDetectLocalServers()}
        >
          <Sparkles size={14} />
          <span>Найти Ollama / LM Studio</span>
        </button>
        <button
          type="button"
          className="btn-secondary"
          disabled={busy || aiConfig.roles.embeddings.mode === "off"}
          onClick={() => void handleRebuildEmbeddings()}
        >
          <Database size={14} />
          <span>Подготовить чаты к поиску по смыслу</span>
        </button>
      </div>

      {status && <div className="status-banner">{status}</div>}
      {error && <div className="error-banner">{error}</div>}
    </div>
  );
}
