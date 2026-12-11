import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  BarChart3,
  Bookmark,
  Check,
  CheckCircle2,
  ChevronDown,
  Download,
  FileUp,
  Images,
  Info,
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
  SyncMode,
  SyncSource,
  TagCount,
} from "./api/types";
import { AnnotationPanel } from "./components/AnnotationPanel";
import { ChatInfoPopover } from "./components/ChatInfoPopover";
import { SearchModal } from "./components/SearchModal";
import { SyncProgressPanel } from "./components/SyncProgressPanel";
import { ChatView } from "./components/ChatView";
import { GeminiSparkle } from "./components/GeminiSparkle";
import { GraphView } from "./components/GraphView";
import { MediaView } from "./components/MediaView";
import { SettingsModal } from "./components/SettingsModal";
import { StatsView } from "./components/StatsView";

type ActiveTab = "chats" | "graph" | "media" | "stats";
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

  // Sidenav search state handled by SearchModal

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
  const [syncMenuOpen, setSyncMenuOpen] = useState(false);
  const syncMenuRef = useRef<HTMLDivElement>(null);
  const [searchModalOpen, setSearchModalOpen] = useState(false);
  const [chatInfoOpen, setChatInfoOpen] = useState(false);
  const chatInfoRef = useRef<HTMLDivElement>(null);
  const [exportMenuOpen, setExportMenuOpen] = useState(false);
  const exportMenuRef = useRef<HTMLDivElement>(null);
  const [exportThinking, setExportThinking] = useState(true);
  const [exportImages, setExportImages] = useState(true);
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

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setSearchModalOpen((v) => !v);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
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
        if (p.phase === "done" || p.phase === "cancelled" || p.phase === "error") {
          setSyncing(false);
          void refreshLists();
        } else {
          setSyncing(true);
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
      if (
        syncMenuRef.current &&
        !syncMenuRef.current.contains(e.target as Node)
      ) {
        setSyncMenuOpen(false);
      }
      if (
        chatInfoRef.current &&
        !chatInfoRef.current.contains(e.target as Node)
      ) {
        setChatInfoOpen(false);
      }
      if (
        exportMenuRef.current &&
        !exportMenuRef.current.contains(e.target as Node)
      ) {
        setExportMenuOpen(false);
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

    setSearchModalOpen(true);
    setComposerText("");
    showComposerNotice("Открыт поиск по архиву");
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
      setSearchModalOpen(false);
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

  const handleSyncButton = async (
    source: SyncSource = "all",
    mode: SyncMode = "smart",
  ) => {
    setSyncMenuOpen(false);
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
      const res = await client.startGeminiSync({
        sources: [source],
        mode,
        fullResync: mode === "full",
      });
      setSyncProgress(res);
      if (
        res.phase === "done" ||
        res.phase === "cancelled" ||
        res.phase === "error"
      ) {
        setSyncing(false);
        await refreshLists();
        if (selectedChatId) {
          await openChat(selectedChatId);
        }
      }
      if (res.last_error && res.imported === 0 && (res.updated ?? 0) === 0) {
        setErrorMsg(res.last_error);
      }
    } catch (err) {
      setSyncing(false);
      setErrorMsg(err instanceof Error ? err.message : String(err));
    }
  };

  const handleExportFormat = async (format: "md" | "md-zip" | "html") => {
    if (!activeChatData) return;
    setExportMenuOpen(false);
    try {
      await client.downloadChatExport(
        activeChatData.chat.id,
        format,
        exportThinking,
        exportImages,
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

        <div className="gem-sidenav-action gem-sync-anchor" ref={syncMenuRef}>
          <div className="gem-sync-split">
            <button
              type="button"
              className="gem-new-pill gem-sync-main"
              onClick={() => void handleSyncButton("all", "smart")}
              title={
                syncing
                  ? "Остановить синхронизацию"
                  : "Синхронизировать все источники и аккаунты"
              }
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
            {!sidebarCollapsed && !syncing && (
              <button
                type="button"
                className="gem-sync-chevron"
                onClick={() => setSyncMenuOpen((o) => !o)}
                title="Выбрать источник и режим синхронизации"
                aria-expanded={syncMenuOpen}
              >
                <ChevronDown size={15} />
              </button>
            )}
          </div>
          {syncMenuOpen && !sidebarCollapsed && (
            <div className="gem-sync-dropdown" role="menu">
              <div className="gem-sync-dropdown-section">Источники</div>
              <button
                type="button"
                className="gem-sync-dropdown-item"
                onClick={() => void handleSyncButton("all", "smart")}
              >
                <span>Все источники (все аккаунты)</span>
              </button>
              <button
                type="button"
                className="gem-sync-dropdown-item"
                onClick={() => void handleSyncButton("gemini", "smart")}
              >
                <span>Только Gemini</span>
              </button>
              <button
                type="button"
                className="gem-sync-dropdown-item"
                onClick={() => void handleSyncButton("myactivity", "smart")}
              >
                <span>Только MyActivity</span>
              </button>
              <div className="gem-sync-dropdown-divider" />
              <div className="gem-sync-dropdown-section">Режим проверки</div>
              <button
                type="button"
                className="gem-sync-dropdown-item"
                onClick={() => void handleSyncButton("all", "check_updates")}
              >
                <span>Проверить изменения (по хэшу)</span>
              </button>
              <button
                type="button"
                className="gem-sync-dropdown-item"
                onClick={() => void handleSyncButton("all", "full")}
              >
                <span>Полная пересинхронизация</span>
              </button>
            </div>
          )}
        </div>

        <div className="gem-sidenav-action">
          <button
            type="button"
            className="gem-nav-item gem-search-trigger"
            onClick={() => setSearchModalOpen(true)}
            title="Поиск по чатам (Ctrl+K)"
          >
            <Search size={18} />
            {!sidebarCollapsed && (
              <>
                <span>Поиск</span>
                <kbd className="gem-kbd">Ctrl+K</kbd>
              </>
            )}
          </button>
        </div>

        {!sidebarCollapsed && (
          <div className="gem-sidenav-recent">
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
          </div>
        )}

        <div className="gem-sidenav-footer">
          <button
            type="button"
            className={`gem-nav-item ${activeTab === "media" ? "active" : ""}`}
            onClick={() => {
              setActiveTab((t) => (t === "media" ? "chats" : "media"));
              setMobileSidebarOpen(false);
            }}
            title="Медиа"
          >
            <Images size={18} />
            {!sidebarCollapsed && <span>Медиа</span>}
          </button>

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
            className={`gem-nav-item ${activeTab === "stats" ? "active" : ""}`}
            onClick={() => {
              setActiveTab((t) => (t === "stats" ? "chats" : "stats"));
              setMobileSidebarOpen(false);
            }}
            title="Статистика"
          >
            <BarChart3 size={18} />
            {!sidebarCollapsed && <span>Статистика</span>}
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
            <button
              type="button"
              className="gem-icon-btn"
              onClick={() => setSearchModalOpen(true)}
              title="Поиск по чатам (Ctrl+K)"
            >
              <Search size={18} />
            </button>
            {activeChatData && (
              <>
                <div className="gem-info-anchor" ref={chatInfoRef}>
                  <button
                    type="button"
                    className={`gem-icon-btn ${chatInfoOpen ? "active" : ""}`}
                    onClick={() => setChatInfoOpen((o) => !o)}
                    title="Информация о чате"
                  >
                    <Info size={18} />
                  </button>
                  {chatInfoOpen && (
                    <ChatInfoPopover
                      chat={activeChatData.chat}
                      annotation={activeChatData.annotation}
                      isPinned={activeSummary?.is_pinned ?? false}
                      onClose={() => setChatInfoOpen(false)}
                    />
                  )}
                </div>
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
                <div className="gem-export-anchor" ref={exportMenuRef}>
                  <button
                    type="button"
                    className={`gem-icon-btn ${exportMenuOpen ? "active" : ""}`}
                    onClick={() => setExportMenuOpen((o) => !o)}
                    title="Скачать чат (MD / ZIP / HTML)"
                  >
                    <Download size={18} />
                  </button>
                  {exportMenuOpen && (
                    <div className="gem-export-popover" role="menu">
                      <div className="gem-export-popover-head">
                        Экспорт чата
                      </div>
                      <label className="gem-export-opt">
                        <input
                          type="checkbox"
                          checked={exportThinking}
                          onChange={(e) => setExportThinking(e.target.checked)}
                        />
                        <span>Включить Thinking</span>
                      </label>
                      <label className="gem-export-opt">
                        <input
                          type="checkbox"
                          checked={exportImages}
                          onChange={(e) => setExportImages(e.target.checked)}
                        />
                        <span>Прикрепить картинки</span>
                      </label>
                      <div className="gem-export-actions">
                        <button
                          type="button"
                          className="gem-export-btn"
                          onClick={() => void handleExportFormat("md")}
                        >
                          Markdown (.md)
                        </button>
                        <button
                          type="button"
                          className="gem-export-btn"
                          onClick={() => void handleExportFormat("md-zip")}
                        >
                          Markdown + media (.zip для Obsidian)
                        </button>
                        <button
                          type="button"
                          className="gem-export-btn"
                          onClick={() => void handleExportFormat("html")}
                        >
                          HTML (.html)
                        </button>
                      </div>
                    </div>
                  )}
                </div>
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
                        <div
                          key={acc.id}
                          className="gem-account-menu-item"
                          title="Синхронизируется в единую базу"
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
                          <Check size={14} className="gem-status-ok" />
                        </div>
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
            <SyncProgressPanel
              progress={syncProgress}
              syncing={syncing}
              onCancel={() => void client.cancelGeminiSync()}
              onDismiss={() => setSyncProgress(null)}
            />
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
          ) : activeTab === "media" ? (
            <MediaView
              client={client}
              refreshSignal={graphRefreshSignal}
              onSelectChat={(chatId) => {
                void openChat(chatId);
              }}
            />
          ) : activeTab === "stats" ? (
            <StatsView
              client={client}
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
              onQuickExport={() => void handleExportFormat("md")}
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
                  onClick={() => void handleSyncButton("all", "smart")}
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
                      setSearchModalOpen(true);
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
                      setSearchModalOpen(true);
                    }}
                  >
                    <Search size={16} />
                    <span>Открыть окно поиска</span>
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

      <SearchModal
        open={searchModalOpen}
        client={client}
        tags={tags}
        onClose={() => setSearchModalOpen(false)}
        onSelectChat={(chatId) => void openChat(chatId)}
      />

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
