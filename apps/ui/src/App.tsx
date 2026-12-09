import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Bookmark,
  Check,
  CheckCircle2,
  Download,
  FileUp,
  Menu,
  Mic,
  MicOff,
  Moon,
  Network,
  Pin,
  Plus,
  RefreshCw,
  Search,
  SendHorizontal,
  Settings,
  SlidersHorizontal,
  Square,
  StickyNote,
  Sun,
  UserPlus,
  X,
} from "lucide-react";
import {
  AUTH_REQUIRED_EVENT,
  createApiClient,
  getStoredApiToken,
  setStoredApiToken,
} from "./api/client";
import type {
  AppConfig,
  ChatAnnotation,
  ChatDocument,
  ChatSummaryItem,
  GeminiAuthStatus,
  GeminiSyncProgress,
  GetChatResponse,
  GoogleAccountSummary,
  SearchHit,
  SearchQuery,
  TagCount,
} from "./api/types";
import { AnnotationPanel } from "./components/AnnotationPanel";
import { ChatView } from "./components/ChatView";
import { GeminiSparkle } from "./components/GeminiSparkle";
import { GraphView } from "./components/GraphView";
import { SettingsModal } from "./components/SettingsModal";

type ActiveTab = "chats" | "graph";
type ThemeMode = "dark" | "light";

function getInitialTheme(): ThemeMode {
  if (typeof window !== "undefined") {
    const saved = window.localStorage.getItem("ai-archive-theme");
    if (saved === "light" || saved === "dark") return saved;
  }
  return "dark";
}

export function App() {
  const client = useMemo(() => createApiClient(), []);

  const [theme, setTheme] = useState<ThemeMode>(getInitialTheme);
  const [config, setConfig] = useState<AppConfig | null>(null);
  const [showSettings, setShowSettings] = useState(false);
  const [activeTab, setActiveTab] = useState<ActiveTab>("chats");

  const [sidebarCollapsed, setSidebarCollapsed] = useState(false);
  const [mobileSidebarOpen, setMobileSidebarOpen] = useState(false);
  const [annotationsOpen, setAnnotationsOpen] = useState(false);

  const [chats, setChats] = useState<ChatSummaryItem[]>([]);
  const [visibleChatsLimit, setVisibleChatsLimit] = useState(150);
  const [tags, setTags] = useState<TagCount[]>([]);
  const [selectedChatId, setSelectedChatId] = useState<string | null>(null);
  const [activeChatData, setActiveChatData] = useState<GetChatResponse | null>(null);
  const [currentBranchLeafId, setCurrentBranchLeafId] = useState<string | null>(null);

  // Sidenav search state
  const [searchText, setSearchText] = useState("");
  const [providerFilter, setProviderFilter] = useState<string>("");
  const [tagFilter, setTagFilter] = useState<string>("");
  const [onlyActiveBranch, setOnlyActiveBranch] = useState(true);
  const [includeThinking, setIncludeThinking] = useState(true);
  const [searchHits, setSearchHits] = useState<SearchHit[] | null>(null);
  const [searchOpen, setSearchOpen] = useState(false);
  const [sidenavFiltersOpen, setSidenavFiltersOpen] = useState(false);
  const sidenavSearchInputRef = useRef<HTMLInputElement>(null);

  // Bottom Gemini Composer state
  const [composerText, setComposerText] = useState("");
  const [composerPlusOpen, setComposerPlusOpen] = useState(false);
  const [voiceListening, setVoiceListening] = useState(false);
  const [composerToast, setComposerToast] = useState<string | null>(null);
  const composerRef = useRef<HTMLDivElement>(null);
  const recognitionRef = useRef<{ stop: () => void } | null>(null);

  // Gemini Auth, Accounts & Sync state
  const [geminiAuth, setGeminiAuth] = useState<GeminiAuthStatus | null>(null);
  const [accounts, setAccounts] = useState<GoogleAccountSummary[]>([]);
  const [accountMenuOpen, setAccountMenuOpen] = useState(false);
  const accountMenuRef = useRef<HTMLDivElement>(null);
  const [syncing, setSyncing] = useState(false);
  const [syncProgress, setSyncProgress] = useState<GeminiSyncProgress | null>(null);
  const [graphRefreshSignal, setGraphRefreshSignal] = useState(0);

  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [authPromptOpen, setAuthPromptOpen] = useState(false);
  const [tokenInput, setTokenInput] = useState(() => getStoredApiToken());
  const touchStartRef = useRef<{ x: number; y: number } | null>(null);

  useEffect(() => {
    const onAuthRequired = () => setAuthPromptOpen(true);
    window.addEventListener(AUTH_REQUIRED_EVENT, onAuthRequired);
    return () => window.removeEventListener(AUTH_REQUIRED_EVENT, onAuthRequired);
  }, []);

  const handleTouchStart = (e: React.TouchEvent<HTMLDivElement>) => {
    const t = e.touches[0];
    if (t) {
      touchStartRef.current = { x: t.clientX, y: t.clientY };
    }
  };

  const handleTouchEnd = (e: React.TouchEvent<HTMLDivElement>) => {
    const start = touchStartRef.current;
    const t = e.changedTouches[0];
    touchStartRef.current = null;
    if (!start || !t || window.innerWidth > 900) return;

    const dx = t.clientX - start.x;
    const dy = Math.abs(t.clientY - start.y);
    if (dy > 60) return;

    if (dx > 64 && start.x < 48 && !mobileSidebarOpen) {
      setMobileSidebarOpen(true);
    } else if (dx < -64 && mobileSidebarOpen) {
      setMobileSidebarOpen(false);
    }
  };

  useEffect(() => {
    document.documentElement.setAttribute("data-theme", theme);
    window.localStorage.setItem("ai-archive-theme", theme);
  }, [theme]);

  const refreshLists = useCallback(async () => {
    try {
      const [chatList, tagList, cfg, auth, accs] = await Promise.all([
        client.listChats(5000, 0),
        client.listTags(),
        client.getAppConfig(),
        client.getGeminiAuthStatus().catch(() => null),
        client.listGoogleAccounts().catch(() => [] as GoogleAccountSummary[]),
      ]);
      setChats(chatList);
      setTags(tagList);
      setConfig(cfg);
      if (auth) setGeminiAuth(auth);
      setAccounts(accs);
      setErrorMsg(null);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    }
  }, [client]);

  useEffect(() => {
    client
      .getAppConfig()
      .then((cfg) => {
        setConfig(cfg);
        if (!cfg.archive_dir) {
          setShowSettings(true);
        } else {
          void refreshLists();
        }
      })
      .catch((err) => {
        setErrorMsg(err instanceof Error ? err.message : String(err));
      });
  }, [client, refreshLists]);

  useEffect(() => {
    let unlistenArchive: (() => void) | undefined;
    let unlistenSync: (() => void) | undefined;

    client
      .onArchiveUpdated((evt) => {
        void refreshLists();
        setGraphRefreshSignal((n) => n + 1);
        if (
          selectedChatId &&
          (evt.updated_chat_ids.includes(selectedChatId) ||
            evt.updated_annotation_chat_ids.includes(selectedChatId))
        ) {
          void client.getChat(selectedChatId).then(setActiveChatData);
        }
        if (selectedChatId && evt.removed_chat_ids.includes(selectedChatId)) {
          setSelectedChatId(null);
          setActiveChatData(null);
        }
      })
      .then((fn) => {
        unlistenArchive = fn;
      })
      .catch(() => {});

    client
      .onSyncProgress((p) => {
        setSyncProgress(p);
        if (p.phase === "done" || p.phase === "cancelled") {
          setSyncing(false);
        }
      })
      .then((fn) => {
        unlistenSync = fn;
      })
      .catch(() => {});

    return () => {
      unlistenArchive?.();
      unlistenSync?.();
    };
  }, [client, refreshLists, selectedChatId]);

  useEffect(() => {
    if (!config?.archive_dir) return;
    const hasFilter =
      searchText.trim().length > 0 ||
      providerFilter.length > 0 ||
      tagFilter.length > 0;
    if (!hasFilter) {
      setSearchHits(null);
      return;
    }

    const timer = setTimeout(async () => {
      const query: SearchQuery = {
        query: searchText,
        provider: providerFilter || null,
        tags: tagFilter ? [tagFilter] : [],
        only_active_branch: onlyActiveBranch,
        include_thinking: includeThinking,
        limit: 80,
        offset: 0,
      };
      try {
        const hits = await client.searchArchive(query);
        setSearchHits(hits);
        setSearchOpen(true);
      } catch (err) {
        setErrorMsg(err instanceof Error ? err.message : String(err));
      }
    }, 180);

    return () => clearTimeout(timer);
  }, [
    client,
    config?.archive_dir,
    searchText,
    providerFilter,
    tagFilter,
    onlyActiveBranch,
    includeThinking,
  ]);

  useEffect(() => {
    const handleOutside = (e: MouseEvent) => {
      if (
        composerRef.current &&
        !composerRef.current.contains(e.target as Node)
      ) {
        setComposerPlusOpen(false);
      }
      if (
        accountMenuRef.current &&
        !accountMenuRef.current.contains(e.target as Node)
      ) {
        setAccountMenuOpen(false);
      }
    };
    document.addEventListener("mousedown", handleOutside);
    return () => document.removeEventListener("mousedown", handleOutside);
  }, []);

  const showComposerNotice = (msg: string) => {
    setComposerToast(msg);
    setTimeout(() => setComposerToast((cur) => (cur === msg ? null : cur)), 2600);
  };

  const handleToggleVoice = () => {
    if (voiceListening) {
      recognitionRef.current?.stop();
      setVoiceListening(false);
      return;
    }
    const w = window as unknown as {
      SpeechRecognition?: new () => {
        lang: string;
        interimResults: boolean;
        continuous: boolean;
        onresult: ((ev: { results: ArrayLike<ArrayLike<{ transcript: string }>> }) => void) | null;
        onerror: (() => void) | null;
        onend: (() => void) | null;
        start: () => void;
        stop: () => void;
      };
      webkitSpeechRecognition?: new () => {
        lang: string;
        interimResults: boolean;
        continuous: boolean;
        onresult: ((ev: { results: ArrayLike<ArrayLike<{ transcript: string }>> }) => void) | null;
        onerror: (() => void) | null;
        onend: (() => void) | null;
        start: () => void;
        stop: () => void;
      };
    };
    const SpeechRec = w.SpeechRecognition ?? w.webkitSpeechRecognition;
    if (!SpeechRec) {
      showComposerNotice("Голосовой ввод не поддерживается в этом WebView");
      return;
    }
    try {
      const rec = new SpeechRec();
      rec.lang = "ru-RU";
      rec.interimResults = true;
      rec.continuous = false;
      rec.onresult = (ev) => {
        let text = "";
        for (let i = 0; i < ev.results.length; i += 1) {
          text += ev.results[i][0]?.transcript ?? "";
        }
        if (text.trim()) {
          setComposerText(text.trim());
        }
      };
      rec.onerror = () => setVoiceListening(false);
      rec.onend = () => setVoiceListening(false);
      recognitionRef.current = rec;
      setVoiceListening(true);
      rec.start();
    } catch {
      setVoiceListening(false);
      showComposerNotice("Не удалось запустить микрофон");
    }
  };

  const handleComposerSubmit = async () => {
    const text = composerText.trim();
    if (!text) return;

    if (activeChatData) {
      const existing = activeChatData.annotation;
      const prevNotes = existing?.notes_md?.trim() ?? "";
      const stamp = new Date().toLocaleString("ru-RU");
      const nextNotes = prevNotes
        ? `${prevNotes}\n\n**[${stamp}]** ${text}`
        : `**[${stamp}]** ${text}`;
      try {
        const saved = await client.saveAnnotation({
          schema_version: existing?.schema_version ?? 1,
          chat_id: activeChatData.chat.id,
          custom_title: existing?.custom_title ?? null,
          tags: existing?.tags ?? [],
          pinned_node_ids: existing?.pinned_node_ids ?? [],
          notes_md: nextNotes,
          manual_links: existing?.manual_links ?? [],
          updated_at: new Date().toISOString(),
        });
        handleAnnotationSaved(saved);
        setComposerText("");
        setAnnotationsOpen(true);
        showComposerNotice("Добавлено в заметки чата");
      } catch (err) {
        setErrorMsg(err instanceof Error ? err.message : String(err));
      }
      return;
    }

    setSearchText(text);
    setSearchOpen(true);
    setSidebarCollapsed(false);
    setComposerText("");
    showComposerNotice("Ищем в архиве...");
  };

  const handleImportFixtureQuick = async () => {
    setComposerPlusOpen(false);
    if (!config?.archive_dir) {
      setShowSettings(true);
      return;
    }
    try {
      const path = await client.pickFile("Импорт фикстуры Gemini", ["json"]);
      if (!path) return;
      const doc = await client.importGeminiFixture(path);
      handleFixtureImported(doc);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    }
  };

  const handleSwitchAccount = async (accountId: string) => {
    try {
      const accs = await client.switchGoogleAccount(accountId);
      setAccounts(accs);
      const auth = await client.getGeminiAuthStatus().catch(() => null);
      if (auth) setGeminiAuth(auth);
      setAccountMenuOpen(false);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    }
  };

  const handleAddAccount = async () => {
    setAccountMenuOpen(false);
    if (
      typeof window !== "undefined" &&
      !("__TAURI_INTERNALS__" in window) &&
      !("__TAURI__" in window)
    ) {
      setShowSettings(true);
      return;
    }
    try {
      await client.openGeminiLogin("new");
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    }
  };

  const openChat = useCallback(
    async (chatId: string) => {
      setSelectedChatId(chatId);
      setActiveTab("chats");
      setMobileSidebarOpen(false);
      setSearchOpen(false);
      try {
        const data = await client.getChat(chatId);
        setActiveChatData(data);
        setErrorMsg(null);
      } catch (err) {
        setErrorMsg(err instanceof Error ? err.message : String(err));
      }
    },
    [client],
  );

  const handleAnnotationSaved = useCallback(
    (ann: ChatAnnotation) => {
      setActiveChatData((prev) => (prev ? { ...prev, annotation: ann } : prev));
      void refreshLists();
    },
    [refreshLists],
  );

  const handleFixtureImported = useCallback(
    (doc: ChatDocument) => {
      setShowSettings(false);
      void refreshLists();
      void openChat(doc.id);
    },
    [openChat, refreshLists],
  );

  const handleSyncButton = async () => {
    if (!config?.archive_dir) {
      setShowSettings(true);
      return;
    }
    if (syncing) {
      await client.cancelGeminiSync().catch(() => {});
      return;
    }
    const auth = await client.getGeminiAuthStatus().catch(() => null);
    setGeminiAuth(auth);
    if (!auth?.authenticated) {
      setShowSettings(true);
      return;
    }
    setErrorMsg(null);
    setSyncing(true);
    setSyncProgress(null);
    try {
      const res = await client.startGeminiSync(false);
      setSyncProgress(res);
      await refreshLists();
      if (selectedChatId) {
        await openChat(selectedChatId);
      }
      if (res.last_error && res.imported === 0) {
        setErrorMsg(res.last_error);
      }
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setSyncing(false);
    }
  };

  const handleQuickExport = async () => {
    if (!activeChatData) return;
    const defaultName = `${activeChatData.chat.id}.md`;
    const targetPath = await client.pickSaveFile(defaultName, ["md"]);
    if (!targetPath) return;
    try {
      await client.exportChatMarkdown(
        activeChatData.chat.id,
        targetPath,
        currentBranchLeafId,
        true,
      );
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    }
  };

  const annotationCount = activeChatData?.annotation
    ? activeChatData.annotation.tags.length +
      activeChatData.annotation.manual_links.length +
      (activeChatData.annotation.notes_md.trim() ? 1 : 0)
    : 0;

  const activeSummary = chats.find((c) => c.chat_id === selectedChatId) ?? null;
  const pinnedChats = chats.filter((c) => c.is_pinned);
  const regularChats = chats.filter((c) => !c.is_pinned);

  const activeTitle = activeChatData
    ? activeChatData.annotation?.custom_title ?? activeChatData.chat.title
    : "Connectome";

  return (
    <div
      className="gem-shell"
      onTouchStart={handleTouchStart}
      onTouchEnd={handleTouchEnd}
    >
      {mobileSidebarOpen && (
        <div
          className="gem-scrim"
          onClick={() => setMobileSidebarOpen(false)}
        />
      )}

      <aside
        className={`gem-sidenav ${sidebarCollapsed ? "collapsed" : ""} ${mobileSidebarOpen ? "mobile-open" : ""}`}
      >
        <div className="gem-sidenav-top">
          <button
            type="button"
            className="gem-icon-btn"
            onClick={() => {
              if (window.innerWidth <= 900) {
                setMobileSidebarOpen((o) => !o);
              } else {
                setSidebarCollapsed((c) => !c);
              }
            }}
            title="Меню"
          >
            <Menu size={20} />
          </button>
        </div>

        <div className="gem-sidenav-action">
          <button
            type="button"
            className="gem-new-pill"
            onClick={handleSyncButton}
            title={syncing ? "Остановить синхронизацию" : "Синхронизировать чаты"}
          >
            {syncing ? <Square size={16} /> : <RefreshCw size={16} />}
            {!sidebarCollapsed && (
              <span>
                {syncing && syncProgress
                  ? syncProgress.phase === "listing"
                    ? `Найдено ${syncProgress.current}...`
                    : `${syncProgress.current}/${syncProgress.total}`
                  : syncing
                    ? "Синхронизация..."
                    : "Синхронизировать"}
              </span>
            )}
          </button>
        </div>

        {sidebarCollapsed ? (
          <div className="gem-sidenav-action">
            <button
              type="button"
              className="gem-icon-btn"
              onClick={() => {
                setSidebarCollapsed(false);
                setTimeout(() => sidenavSearchInputRef.current?.focus(), 60);
              }}
              title="Поиск по чатам"
            >
              <Search size={18} />
            </button>
          </div>
        ) : (
          <div className="gem-sidenav-search">
            <div className="gem-sidenav-search-box">
              <Search size={15} className="gem-search-icon" />
              <input
                ref={sidenavSearchInputRef}
                type="text"
                value={searchText}
                placeholder="Поиск по чатам..."
                onFocus={() => setSearchOpen(true)}
                onChange={(e) => setSearchText(e.target.value)}
              />
              {(searchText || providerFilter || tagFilter) && (
                <button
                  type="button"
                  className="gem-icon-btn-xs"
                  onClick={() => {
                    setSearchText("");
                    setProviderFilter("");
                    setTagFilter("");
                    setSearchHits(null);
                    setSearchOpen(false);
                  }}
                  title="Очистить поиск"
                >
                  <X size={13} />
                </button>
              )}
              <button
                type="button"
                className={`gem-icon-btn-xs ${sidenavFiltersOpen || providerFilter || tagFilter ? "active" : ""}`}
                onClick={() => setSidenavFiltersOpen((v) => !v)}
                title="Фильтры поиска"
              >
                <SlidersHorizontal size={13} />
              </button>
            </div>

            {sidenavFiltersOpen && (
              <div className="gem-sidenav-filters">
                <select
                  className="gem-chip-select"
                  value={providerFilter}
                  onChange={(e) => setProviderFilter(e.target.value)}
                >
                  <option value="">Провайдер: Все</option>
                  <option value="gemini">Gemini</option>
                  <option value="chatgpt">ChatGPT</option>
                  <option value="claude">Claude</option>
                  <option value="deepseek">DeepSeek</option>
                </select>

                <select
                  className="gem-chip-select"
                  value={tagFilter}
                  onChange={(e) => setTagFilter(e.target.value)}
                >
                  <option value="">Тег: Все</option>
                  {tags.map((t) => (
                    <option key={t.tag} value={t.tag}>
                      #{t.tag} ({t.count})
                    </option>
                  ))}
                </select>

                <div className="gem-sidenav-filter-toggles">
                  <button
                    type="button"
                    className={`gem-filter-chip ${onlyActiveBranch ? "active" : ""}`}
                    onClick={() => setOnlyActiveBranch((v) => !v)}
                  >
                    Активная ветка
                  </button>
                  <button
                    type="button"
                    className={`gem-filter-chip ${includeThinking ? "active" : ""}`}
                    onClick={() => setIncludeThinking((v) => !v)}
                  >
                    Thinking
                  </button>
                </div>
              </div>
            )}
          </div>
        )}

        {!sidebarCollapsed && (
          <div className="gem-sidenav-recent">
            {searchHits !== null && (searchText.trim() || providerFilter || tagFilter || searchOpen) ? (
              <>
                <div className="gem-section-label">
                  Найдено ({searchHits.length})
                </div>
                <div className="gem-chat-pills">
                  {searchHits.length === 0 ? (
                    <div className="gem-empty-hint">
                      Совпадений в локальном индексе FTS5 не найдено.
                    </div>
                  ) : (
                    searchHits.map((hit, i) => (
                      <button
                        key={`${hit.chat_id}_${hit.node_id ?? i}`}
                        type="button"
                        className={`gem-search-hit gem-sidenav-hit ${selectedChatId === hit.chat_id ? "active" : ""}`}
                        onClick={() => openChat(hit.chat_id)}
                      >
                        <div className="gem-hit-title">
                          <span>{hit.custom_title ?? hit.title}</span>
                          <span className="gem-hit-provider">{hit.provider}</span>
                        </div>
                        <div className="gem-hit-snippet">{hit.snippet}</div>
                      </button>
                    ))
                  )}
                </div>
              </>
            ) : (
              <>
                {pinnedChats.length > 0 && (
                  <>
                    <div className="gem-section-label">Закреплённые</div>
                    <div className="gem-chat-pills gem-pinned-pills">
                      {pinnedChats.map((c) => (
                        <button
                          key={c.chat_id}
                          type="button"
                          className={`gem-chat-pill gem-chat-pill-pinned ${selectedChatId === c.chat_id && activeTab === "chats" ? "active" : ""}`}
                          onClick={() => openChat(c.chat_id)}
                          title={c.custom_title ?? c.title}
                        >
                          <Pin size={12} className="gem-pin-icon" />
                          <span className="gem-chat-pill-text">
                            {c.custom_title ?? c.title}
                          </span>
                        </button>
                      ))}
                    </div>
                  </>
                )}

                <div className="gem-section-label">Недавние</div>
                <div className="gem-chat-pills">
                  {chats.length === 0 ? (
                    <div className="gem-empty-hint">
                      Нет чатов. Нажмите «Синхронизировать» или откройте Настройки.
                    </div>
                  ) : (
                    <>
                      {regularChats.slice(0, visibleChatsLimit).map((c) => (
                        <button
                          key={c.chat_id}
                          type="button"
                          className={`gem-chat-pill ${selectedChatId === c.chat_id && activeTab === "chats" ? "active" : ""}`}
                          onClick={() => openChat(c.chat_id)}
                          title={c.custom_title ?? c.title}
                        >
                          <span className="gem-chat-pill-text">
                            {c.custom_title ?? c.title}
                          </span>
                        </button>
                      ))}
                      {regularChats.length > visibleChatsLimit && (
                        <button
                          type="button"
                          className="gem-chat-pill gem-show-more-pill"
                          onClick={() => setVisibleChatsLimit((n) => n + 200)}
                        >
                          Показать ещё (+{regularChats.length - visibleChatsLimit})
                        </button>
                      )}
                    </>
                  )}
                </div>
              </>
            )}
          </div>
        )}

        <div className="gem-sidenav-footer">
          <button
            type="button"
            className={`gem-nav-item ${activeTab === "graph" ? "active" : ""}`}
            onClick={() => {
              setActiveTab((t) => (t === "graph" ? "chats" : "graph"));
              setMobileSidebarOpen(false);
            }}
            title="Граф связей"
          >
            <Network size={18} />
            {!sidebarCollapsed && <span>Граф связей</span>}
          </button>

          <button
            type="button"
            className="gem-nav-item"
            onClick={() => {
              setShowSettings(true);
              setMobileSidebarOpen(false);
            }}
            title="Настройки и вход"
          >
            <Settings size={18} />
            {!sidebarCollapsed && <span>Настройки</span>}
          </button>

          <button
            type="button"
            className="gem-nav-item gem-auth-pill"
            onClick={() => setShowSettings(true)}
            title={
              geminiAuth?.authenticated
                ? `Gemini подключён (${geminiAuth.source})`
                : "Войти в Gemini"
            }
          >
            <CheckCircle2
              size={16}
              className={geminiAuth?.authenticated ? "gem-status-ok" : "gem-status-off"}
            />
            {!sidebarCollapsed && (
              <span>
                {geminiAuth?.authenticated ? "Gemini подключён" : "Войти в Gemini"}
              </span>
            )}
          </button>
        </div>
      </aside>

      <div className="gem-main-shell">
        <header className="gem-topbar">
          <div className="gem-topbar-left">
            <button
              type="button"
              className="gem-icon-btn mobile-only"
              onClick={() => setMobileSidebarOpen(true)}
              title="Открыть меню"
            >
              <Menu size={20} />
            </button>
            <span className="gem-topbar-title">{activeTitle}</span>
            {activeChatData?.chat.model && (
              <span className="gem-model-badge">{activeChatData.chat.model}</span>
            )}
          </div>

          <div className="gem-topbar-right">
            {activeChatData && (
              <>
                <button
                  type="button"
                  className={`gem-icon-btn ${activeSummary?.is_pinned ? "active" : ""}`}
                  onClick={() => {
                    void client.togglePinChat(
                      activeChatData.chat.id,
                      !(activeSummary?.is_pinned ?? false),
                    );
                  }}
                  title={
                    activeSummary?.is_pinned ? "Открепить чат" : "Закрепить чат"
                  }
                >
                  <Pin size={18} />
                </button>
                <button
                  type="button"
                  className="gem-icon-btn"
                  onClick={handleQuickExport}
                  title="Экспорт в Markdown (Obsidian)"
                >
                  <Download size={18} />
                </button>
                <button
                  type="button"
                  className={`gem-icon-btn gem-badge-btn ${annotationsOpen ? "active" : ""}`}
                  onClick={() => setAnnotationsOpen((o) => !o)}
                  title="Заметки, теги и связи"
                >
                  <Bookmark size={18} />
                  {annotationCount > 0 && (
                    <span className="gem-dot-badge">{annotationCount}</span>
                  )}
                </button>
              </>
            )}

            <button
              type="button"
              className="gem-icon-btn"
              onClick={() => setTheme((t) => (t === "dark" ? "light" : "dark"))}
              title={theme === "dark" ? "Светлая тема" : "Тёмная тема"}
            >
              {theme === "dark" ? <Sun size={18} /> : <Moon size={18} />}
            </button>

            <div className="gem-account-anchor" ref={accountMenuRef}>
              <button
                type="button"
                className={`gem-avatar-btn ${geminiAuth?.authenticated ? "ok" : ""}`}
                onClick={() => setAccountMenuOpen((o) => !o)}
                title="Аккаунты Google и настройки"
              >
                <GeminiSparkle size={18} spinning={syncing} />
              </button>

              {accountMenuOpen && (
                <div className="gem-account-popover" role="menu">
                  <div className="gem-account-popover-head">
                    <span>Аккаунты Google</span>
                    <button
                      type="button"
                      className="gem-icon-btn-xs"
                      onClick={() => {
                        setAccountMenuOpen(false);
                        setShowSettings(true);
                      }}
                      title="Настройки"
                    >
                      <Settings size={14} />
                    </button>
                  </div>

                  {accounts.length === 0 ? (
                    <div className="gem-empty-hint" style={{ padding: "6px 8px" }}>
                      Нет подключённых аккаунтов
                    </div>
                  ) : (
                    <div className="gem-account-popover-list">
                      {accounts.map((acc) => (
                        <button
                          key={acc.id}
                          type="button"
                          className={`gem-account-menu-item ${acc.is_active ? "active" : ""}`}
                          onClick={() => void handleSwitchAccount(acc.id)}
                        >
                          <span className="gem-account-menu-avatar">
                            {acc.label.slice(0, 1).toUpperCase()}
                          </span>
                          <span className="gem-account-menu-info">
                            <strong>{acc.label}</strong>
                            <small>
                              {acc.source}
                              {acc.has_myactivity ? " · MyActivity" : ""}
                            </small>
                          </span>
                          {acc.is_active && <Check size={14} className="gem-status-ok" />}
                        </button>
                      ))}
                    </div>
                  )}

                  <div className="gem-account-popover-actions">
                    <button
                      type="button"
                      className="gem-account-menu-item"
                      onClick={() => void handleAddAccount()}
                    >
                      <UserPlus size={15} />
                      <span>Добавить аккаунт Google</span>
                    </button>
                  </div>
                </div>
              )}
            </div>
          </div>
        </header>

        {errorMsg && (
          <div className="gem-error-toast">
            <span>{errorMsg}</span>
            <button
              type="button"
              className="gem-icon-btn-xs"
              onClick={() => setErrorMsg(null)}
            >
              <X size={14} />
            </button>
          </div>
        )}

        {(syncing || syncProgress) && (
          <div className="gem-sync-toast">
            <div className="gem-sync-toast-row">
              <span>
                {syncProgress?.phase === "auth"
                  ? "Проверка сессии Gemini..."
                  : syncProgress?.phase === "listing"
                    ? syncProgress.current > 0
                      ? `Получение списка чатов (найдено ${syncProgress.current})...`
                      : "Получение списка чатов..."
                    : syncProgress?.phase === "done"
                      ? `Синхронизация завершена: загружено ${syncProgress.imported}, пропущено ${syncProgress.skipped}, ошибок ${syncProgress.errors}`
                      : syncProgress?.phase === "cancelled"
                        ? "Синхронизация отменена"
                        : syncProgress
                          ? `Синхронизация ${syncProgress.current}/${syncProgress.total} (+${syncProgress.imported}, проп. ${syncProgress.skipped}, ош. ${syncProgress.errors}): ${syncProgress.chat_title ?? ""}`
                          : "Запуск синхронизации..."}
              </span>
              {!syncing && (
                <button
                  type="button"
                  className="gem-icon-btn-xs"
                  onClick={() => setSyncProgress(null)}
                >
                  <X size={14} />
                </button>
              )}
            </div>
            {syncProgress?.last_error && (
              <div className="gem-sync-last-err">{syncProgress.last_error}</div>
            )}
            {syncing && syncProgress && syncProgress.total > 0 && (
              <div className="progress-bar-track">
                <div
                  className="progress-bar-fill"
                  style={{
                    width: `${Math.round((syncProgress.current / syncProgress.total) * 100)}%`,
                  }}
                />
              </div>
            )}
          </div>
        )}

        <main className="gem-workspace">
          {activeTab === "graph" ? (
            <GraphView
              client={client}
              selectedChatId={selectedChatId}
              refreshSignal={graphRefreshSignal}
              onSelectChat={(chatId) => {
                void openChat(chatId);
              }}
            />
          ) : activeChatData ? (
            <ChatView
              chat={activeChatData.chat}
              widgetUrls={activeChatData.widget_urls}
              client={client}
              onActiveLeafChange={setCurrentBranchLeafId}
              onQuickExport={handleQuickExport}
            />
          ) : (
            <div className="gem-empty-stage">
              <div className="lm-glow" aria-hidden="true" />
              <div className="gem-welcome-spark">
                <GeminiSparkle size={44} spinning={syncing} />
              </div>
              <h1 className="gem-greeting">Привет, это Connectome</h1>
              <p className="gem-greeting-sub">
                Локальных чатов: <strong>{config?.total_chats ?? 0}</strong> ·
                Сообщений: <strong>{config?.total_messages ?? 0}</strong>
              </p>
              <div className="gem-quick-chips">
                <button
                  type="button"
                  className="gem-suggestion-chip"
                  onClick={handleSyncButton}
                >
                  <RefreshCw size={14} />
                  <span>Синхронизировать с Gemini</span>
                </button>
                {chats.slice(0, 3).map((c) => (
                  <button
                    key={c.chat_id}
                    type="button"
                    className="gem-suggestion-chip"
                    onClick={() => openChat(c.chat_id)}
                  >
                    <span>{c.custom_title ?? c.title}</span>
                  </button>
                ))}
                {tags.slice(0, 2).map((t) => (
                  <button
                    key={t.tag}
                    type="button"
                    className="gem-suggestion-chip"
                    onClick={() => {
                      setTagFilter(t.tag);
                      setSearchOpen(true);
                      setSidebarCollapsed(false);
                    }}
                  >
                    <span>#{t.tag}</span>
                  </button>
                ))}
              </div>
            </div>
          )}

          {activeTab === "chats" && (
            <div className="gem-bottom-fade" ref={composerRef}>
              {composerToast && (
                <div className="gem-composer-toast">{composerToast}</div>
              )}

              {composerPlusOpen && (
                <div className="gem-plus-popover" role="menu">
                  <button
                    type="button"
                    className="gem-plus-item"
                    onClick={() => void handleImportFixtureQuick()}
                  >
                    <FileUp size={16} />
                    <span>Импортировать фикстуру Gemini (.json)</span>
                  </button>
                  {activeChatData && (
                    <button
                      type="button"
                      className="gem-plus-item"
                      onClick={() => {
                        setComposerPlusOpen(false);
                        setAnnotationsOpen(true);
                      }}
                    >
                      <StickyNote size={16} />
                      <span>Открыть заметки и теги чата</span>
                    </button>
                  )}
                  <button
                    type="button"
                    className="gem-plus-item"
                    onClick={() => {
                      setComposerPlusOpen(false);
                      setSidebarCollapsed(false);
                      setTimeout(() => sidenavSearchInputRef.current?.focus(), 60);
                    }}
                  >
                    <Search size={16} />
                    <span>Поиск по архиву в боковом меню</span>
                  </button>
                </div>
              )}

              <div className="gem-composer-capsule">
                <textarea
                  className="gem-composer-textarea"
                  rows={1}
                  value={composerText}
                  placeholder={
                    activeChatData
                      ? "Спросите Gemini или добавьте заметку к чату..."
                      : "Спросите Gemini..."
                  }
                  onChange={(e) => setComposerText(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" && !e.shiftKey) {
                      e.preventDefault();
                      void handleComposerSubmit();
                    }
                  }}
                />

                <div className="gem-composer-toolbar">
                  <div className="gem-composer-tools-left">
                    <button
                      type="button"
                      className={`gem-composer-circle-btn ${composerPlusOpen ? "active" : ""}`}
                      onClick={() => setComposerPlusOpen((o) => !o)}
                      title="Добавить файл или действие"
                    >
                      <Plus size={18} />
                    </button>
                  </div>

                  <div className="gem-composer-tools-right">
                    {voiceListening && (
                      <div className="gem-voice-wave" aria-hidden="true">
                        <span /><span /><span /><span /><span />
                      </div>
                    )}
                    <button
                      type="button"
                      className={`gem-composer-circle-btn ${voiceListening ? "recording" : ""}`}
                      onClick={handleToggleVoice}
                      title={voiceListening ? "Остановить голосовой ввод" : "Голосовой ввод"}
                    >
                      {voiceListening ? <MicOff size={18} /> : <Mic size={18} />}
                    </button>

                    {composerText.trim().length > 0 && (
                      <button
                        type="button"
                        className="gem-composer-send-btn"
                        onClick={() => void handleComposerSubmit()}
                        title={activeChatData ? "Сохранить в заметки чата" : "Найти в архиве"}
                      >
                        <SendHorizontal size={16} />
                      </button>
                    )}
                  </div>
                </div>
              </div>

              <div className="gem-composer-disclaimer">
                Connectome работает с локальным архивом · Ответы Gemini могут содержать неточности
              </div>
            </div>
          )}
        </main>
      </div>

      {annotationsOpen && activeChatData && (
        <>
          <div
            className="gem-scrim gem-scrim-drawer"
            onClick={() => setAnnotationsOpen(false)}
          />
          <div className="gem-right-drawer">
            <div className="gem-drawer-close-bar">
              <button
                type="button"
                className="gem-icon-btn"
                onClick={() => setAnnotationsOpen(false)}
                title="Закрыть панель"
              >
                <X size={18} />
              </button>
            </div>
            <AnnotationPanel
              chat={activeChatData.chat}
              initialAnnotation={activeChatData.annotation}
              allChats={chats}
              currentBranchLeafId={currentBranchLeafId}
              client={client}
              onSaved={handleAnnotationSaved}
            />
          </div>
        </>
      )}

      {showSettings && (
        <SettingsModal
          config={config}
          client={client}
          canClose={Boolean(config?.archive_dir)}
          onClose={() => setShowSettings(false)}
          onConfigUpdated={(cfg) => {
            setConfig(cfg);
            void refreshLists();
          }}
          onFixtureImported={handleFixtureImported}
        />
      )}

      {authPromptOpen && (
        <div className="gem-modal-backdrop" role="dialog" aria-modal="true">
          <div className="gem-modal" style={{ maxWidth: 420 }}>
            <div className="gem-modal-header">
              <h2>Требуется токен доступа</h2>
              <button
                type="button"
                className="gem-icon-btn"
                onClick={() => setAuthPromptOpen(false)}
                title="Закрыть"
              >
                <X size={18} />
              </button>
            </div>
            <p className="gem-empty-hint" style={{ marginBottom: 12 }}>
              Введите Bearer-токен сервера (`CONNECTOME_TOKEN` или из `config.json`).
            </p>
            <form
              onSubmit={(e) => {
                e.preventDefault();
                setStoredApiToken(tokenInput);
                setAuthPromptOpen(false);
                void refreshLists();
              }}
              style={{ display: "flex", flexDirection: "column", gap: 12 }}
            >
              <input
                type="password"
                className="gem-input"
                placeholder="Bearer token..."
                value={tokenInput}
                onChange={(e) => setTokenInput(e.target.value)}
                autoFocus
              />
              <button type="submit" className="gem-new-pill" style={{ justifyContent: "center" }}>
                Сохранить и подключиться
              </button>
            </form>
          </div>
        </div>
      )}
    </div>
  );
}

export default App;
