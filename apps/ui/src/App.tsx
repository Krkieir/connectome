import { Fragment, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { flushSync } from "react-dom";
import {
  AlertTriangle,
  ArrowLeft,
  BarChart3,
  Bookmark,
  Check,
  CheckCircle2,
  ChevronDown,
  Download,
  FileUp,
  House,
  Images,
  Info,
  Menu,
  MessageSquarePlus,
  Mic,
  MicOff,
  Moon,
  Network,
  Palette,
  PanelLeft,
  Pin,
  Plus,
  Quote,
  RefreshCw,
  Save,
  Search,
  SendHorizontal,
  Settings,
  Sparkle,
  Sparkles,
  Square,
  SquarePen,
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
  AccountHealthStatus,
  AppConfig,
  AskScope,
  BatchTagCandidate,
  ChatAnnotation,
  ChatDocument,
  ChatGptAuthStatus,
  ChatSummaryItem,
  CliAgentId,
  CliAgentsView,
  GeminiAuthStatus,
  GeminiPaneRequest,
  GeminiSyncProgress,
  GetChatResponse,
  GoogleAccountSummary,
  ProvidersSnapshot,
  SyncMode,
  SyncSource,
  TagCount,
} from "./api/types";
import { AnnotationPanel } from "./components/AnnotationPanel";
import { AccountSelect } from "./components/AccountSelect";
import { ProviderSelect } from "./components/ProviderSelect";
import {
  AiHomeSessionView,
  type AiSessionTurn,
} from "./components/AiHomeSessionView";
import { ChatInfoPopover } from "./components/ChatInfoPopover";
import { SearchModal } from "./components/SearchModal";
import { SyncProgressPanel } from "./components/SyncProgressPanel";
import { CliAgentBar } from "./components/CliAgentBar";
import { ChatPill } from "./components/ChatPill";
import { ChatView } from "./components/ChatView";
import { GeminiPane } from "./components/GeminiPane";
import { GeminiSparkle } from "./components/GeminiSparkle";
import { GraphView } from "./components/GraphView";
import { HomePage } from "./components/HomePage";
import { MediaView } from "./components/MediaView";
import {
  accountsForProviderFilter,
  buildAccountCatalog,
  extractChatMetadataAccount,
  matchesAccountFilter,
  resolveChatAccountLabel,
} from "./utils/accounts";
import {
  DEFAULT_PROVIDER_DESCRIPTORS,
  getProviderLabel,
} from "./utils/providers";
import { chatAsContext, geminiChatId } from "./utils/geminiChat";
import { SettingsModal } from "./components/SettingsModal";
import { dateGroupLabel } from "./utils/format";
import { AccountsHealthModal } from "./components/AccountsHealthModal";
import { StatsView } from "./components/StatsView";

type ActiveTab = "chats" | "gemini" | "graph" | "media" | "stats";
type ThemeMode = "dark" | "light";

const VIEW_TABS: { id: Exclude<ActiveTab, "chats">; label: string; icon: typeof Network }[] = [
  { id: "gemini", label: "Gemini", icon: Sparkle },
  { id: "graph", label: "Граф связей", icon: Network },
  { id: "media", label: "Медиа", icon: Images },
  { id: "stats", label: "Статистика", icon: BarChart3 },
];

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
  const [showAccountsHealth, setShowAccountsHealth] = useState(false);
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
  const [aiContinueBusy, setAiContinueBusy] = useState(false);
  const [chatComposerMode, setChatComposerMode] = useState<"ai" | "note">("note");
  const [aiHomeMode, setAiHomeMode] = useState<
    "auto" | "rag" | "synthesize" | "batch_tag"
  >("auto");
  /** CLI agent that answers instead of the built-in AI; `null` means the built-in one. */
  const [cliAgent, setCliAgent] = useState<CliAgentId | null>(null);
  const [cliModel, setCliModel] = useState("");
  const [cliView, setCliView] = useState<CliAgentsView | null>(null);
  const [aiScopeTag, setAiScopeTag] = useState("");
  const [aiOnlyUser, setAiOnlyUser] = useState(false);
  const [aiTargetTag, setAiTargetTag] = useState("");
  const [aiTurns, setAiTurns] = useState<AiSessionTurn[]>([]);
  const [aiSessionChatId, setAiSessionChatId] = useState<string | null>(null);
  const [returnToChatId, setReturnToChatId] = useState<string | null>(null);
  const [aiStreaming, setAiStreaming] = useState(false);
  const [aiStatusText, setAiStatusText] = useState<string | null>(null);
  const [aiBatchTag, setAiBatchTag] = useState<{
    topic: string;
    tag: string;
    candidates: BatchTagCandidate[];
  } | null>(null);

  // Sidenav search state handled by SearchModal

  // Bottom Gemini Composer state
  const [composerText, setComposerText] = useState("");
  const [composerPlusOpen, setComposerPlusOpen] = useState(false);
  const [voiceListening, setVoiceListening] = useState(false);
  const [composerToast, setComposerToast] = useState<string | null>(null);
  /** The next chat chosen in search is copied for Gemini instead of opened. */
  const [pickingContext, setPickingContext] = useState(false);
  const [geminiRequest, setGeminiRequest] = useState<GeminiPaneRequest>({});
  const [geminiPage, setGeminiPage] = useState<{ host: string | null; chatId: string | null }>({
    host: null,
    chatId: null,
  });
  /** The archived chat being continued in Gemini, and whether Gemini no longer has it. */
  const [continuedChat, setContinuedChat] = useState<ChatDocument | null>(null);
  const [continuedMissing, setContinuedMissing] = useState(false);
  const [geminiNotice, setGeminiNotice] = useState<string | null>(null);
  const [geminiOriginal, setGeminiOriginal] = useState(false);
  const [geminiNav, setGeminiNav] = useState(false);
  const [geminiSaving, setGeminiSaving] = useState(false);
  const composerRef = useRef<HTMLDivElement>(null);
  const recognitionRef = useRef<{ stop: () => void } | null>(null);

  // Providers Auth, Accounts & Sync state
  const [geminiAuth, setGeminiAuth] = useState<GeminiAuthStatus | null>(null);
  const [chatgptAuth, setChatgptAuth] = useState<ChatGptAuthStatus | null>(null);
  const [providersSnapshot, setProvidersSnapshot] = useState<ProvidersSnapshot>({
    providers: DEFAULT_PROVIDER_DESCRIPTORS,
    accounts: [],
  });
  const [accountsHealth, setAccountsHealth] = useState<AccountHealthStatus[]>([]);
  const [accounts, setAccounts] = useState<GoogleAccountSummary[]>([]);
  const [accountMenuOpen, setAccountMenuOpen] = useState(false);
  const [addAccountMenuOpen, setAddAccountMenuOpen] = useState(false);
  const accountMenuRef = useRef<HTMLDivElement>(null);
  const [syncMenuOpen, setSyncMenuOpen] = useState(false);
  const [syncProviderSubmenu, setSyncProviderSubmenu] = useState<string | null>(
    null,
  );
  const syncMenuRef = useRef<HTMLDivElement>(null);
  const chatgptImportInputRef = useRef<HTMLInputElement>(null);
  const [searchModalOpen, setSearchModalOpen] = useState(false);
  const [searchTag, setSearchTag] = useState<string | null>(null);
  const [chatInfoOpen, setChatInfoOpen] = useState(false);
  const chatInfoRef = useRef<HTMLDivElement>(null);
  const [exportMenuOpen, setExportMenuOpen] = useState(false);
  const exportMenuRef = useRef<HTMLDivElement>(null);
  const [exportThinking, setExportThinking] = useState(true);
  const [exportImages, setExportImages] = useState(true);
  const [syncing, setSyncing] = useState(false);
  const [syncProgress, setSyncProgress] = useState<GeminiSyncProgress | null>(null);
  const [graphRefreshSignal, setGraphRefreshSignal] = useState(0);
  const [sidebarProviderFilter, setSidebarProviderFilter] = useState("");
  const [sidebarAccountFilter, setSidebarAccountFilter] = useState("");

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
      if ((e.metaKey || e.ctrlKey) && (e.code === "KeyK" || e.key.toLowerCase() === "k")) {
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
    void client.setWindowTheme(theme === "light").catch(() => {});
  }, [client, theme]);

  // Новая тема раскрывается кругом от кнопки, если браузер умеет View Transitions
  const toggleTheme = (e: React.MouseEvent<HTMLButtonElement>) => {
    const next: ThemeMode = theme === "dark" ? "light" : "dark";
    const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    if (reduced || typeof document.startViewTransition !== "function") {
      setTheme(next);
      return;
    }
    const rect = e.currentTarget.getBoundingClientRect();
    const root = document.documentElement;
    root.style.setProperty("--reveal-x", `${rect.left + rect.width / 2}px`);
    root.style.setProperty("--reveal-y", `${rect.top + rect.height / 2}px`);
    document.startViewTransition(() => {
      flushSync(() => setTheme(next));
      root.setAttribute("data-theme", next);
    });
  };

  useEffect(() => {
    void client.geminiSetView(geminiOriginal, geminiNav).catch(() => {});
  }, [client, geminiOriginal, geminiNav]);

  useEffect(() => {
    if (!geminiNotice) return;
    const id = window.setTimeout(() => setGeminiNotice(null), 6000);
    return () => window.clearTimeout(id);
  }, [geminiNotice]);

  const refreshLists = useCallback(async () => {
    try {
      const [chatList, tagList, cfg, auth, gptAuth, accs, provSnap, health] = await Promise.all([
        client.listChats(5000, 0),
        client.listTags(),
        client.getAppConfig(),
        client.getGeminiAuthStatus().catch(() => null),
        client.getChatGptAuthStatus().catch(() => null),
        client.listGoogleAccounts().catch(() => [] as GoogleAccountSummary[]),
        client.listProviders().catch(() => null),
        client.checkProvidersHealth().catch(() => [] as AccountHealthStatus[]),
      ]);
      setChats(chatList);
      setTags(tagList);
      setConfig(cfg);
      if (auth) setGeminiAuth(auth);
      setChatgptAuth(gptAuth);
      setAccounts(accs);
      if (provSnap) setProvidersSnapshot(provSnap);
      setAccountsHealth(health);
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
    let unlistenAuth: (() => void) | undefined;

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

    client
      .onAuthUpdated(() => {
        void refreshLists();
      })
      .then((fn) => {
        unlistenAuth = fn;
      })
      .catch(() => {});

    return () => {
      unlistenArchive?.();
      unlistenSync?.();
      unlistenAuth?.();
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

  const refreshCliAgents = useCallback(async () => {
    setCliView(await client.getCliAgents());
  }, [client]);

  useEffect(() => {
    // Without a server token the agents are off, so there is nothing to offer.
    refreshCliAgents().catch(() => setCliView(null));
  }, [refreshCliAgents]);

  const cliStatus = cliView?.agents.find((a) => a.id === cliAgent) ?? null;
  const cliInUse = cliStatus !== null && (!activeChatData || chatComposerMode === "ai");

  const chooseEngine = (value: string) => {
    setCliModel("");
    setCliAgent((cliView?.agents.find((a) => `cli:${a.id}` === value)?.id) ?? null);
  };

  const cliEngineOptions = cliView && (
    <optgroup label="CLI на компьютере">
      {cliView.agents.map((a) => (
        <option key={a.id} value={`cli:${a.id}`}>
          {a.label}
          {!a.installed ? " (не установлен)" : !a.logged_in ? " (нужен вход)" : ""}
        </option>
      ))}
    </optgroup>
  );

  const cliModelSelect = cliStatus && cliStatus.models.length > 0 && (
    <select
      className="gem-composer-pill-select"
      value={cliModel}
      onChange={(e) => setCliModel(e.target.value)}
      title={`Модель ${cliStatus.label}`}
    >
      <option value="">Модель по умолчанию</option>
      {cliStatus.models.map((m) => (
        <option key={m} value={m}>
          {m}
        </option>
      ))}
    </select>
  );

  const handleComposerSubmit = async () => {
    const text = composerText.trim();
    if (!text) return;
    if (cliInUse && !(cliStatus.installed && cliStatus.logged_in)) {
      showComposerNotice(
        cliStatus.installed ? `Сначала войдите в ${cliStatus.label}` : `Сначала установите ${cliStatus.label}`,
      );
      return;
    }

    if (activeChatData) {
      if (chatComposerMode === "ai") {
        if (aiContinueBusy) return;
        setAiContinueBusy(true);
        showComposerNotice(
          cliStatus ? `${cliStatus.label} отвечает...` : "Генерация ответа AI...",
        );
        try {
          if (cliStatus) {
            const res = await client.cliAgentChat({
              agent: cliStatus.id,
              message: text,
              model: cliModel || null,
              chat_id: activeChatData.chat.id,
              target_node_id: currentBranchLeafId,
            });
            setComposerText("");
            void refreshLists();
            await openChat(res.chat_id);
            showComposerNotice(
              res.forked_from
                ? `Чат форкнут в Connectome, ответил ${cliStatus.label}`
                : `Ответ ${cliStatus.label} сохранён в чат`,
            );
            return;
          }
          const isForked =
            typeof activeChatData.chat.metadata === "object" &&
            activeChatData.chat.metadata !== null &&
            "forked_from" in activeChatData.chat.metadata;
          if (activeChatData.chat.provider === "connectome" && !isForked) {
            const branchHistory = Object.values(activeChatData.chat.nodes)
              .filter((n) => n.content_md.trim().length > 0)
              .slice(-12)
              .map((n) => ({
                role: (n.role === "assistant" ? "assistant" : "user") as
                  | "user"
                  | "assistant",
                content: n.content_md,
              }));
            const res = await client.aiAgent({
              message: text,
              chat_id: activeChatData.chat.id,
              persist: true,
              history: branchHistory,
            });
            setComposerText("");
            void refreshLists();
            await openChat(res.saved_chat_id ?? activeChatData.chat.id);
            showComposerNotice("Ответ AI сохранён в чат");
          } else {
            const res = await client.aiContinueChat({
              chat_id: activeChatData.chat.id,
              target_node_id: currentBranchLeafId,
              user_message: text,
            });
            setComposerText("");
            void refreshLists();
            await openChat(res.chat_id);
            showComposerNotice(
              res.forked_from
                ? "Чат форкнут в Connectome и дополнен"
                : "Ответ AI добавлен",
            );
          }
        } catch (err) {
          setErrorMsg(err instanceof Error ? err.message : String(err));
        } finally {
          setAiContinueBusy(false);
        }
        return;
      }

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

    if (aiStreaming) return;
    if (!cliStatus && aiHomeMode === "batch_tag") {
      const tag = aiTargetTag.trim();
      if (!tag) {
        showComposerNotice("Укажите целевой #тег рядом со строкой ввода");
        return;
      }
      setAiStreaming(true);
      setAiTurns([]);
      setAiBatchTag({
        topic: text,
        tag,
        candidates: [],
      });
      setComposerText("");
      try {
        const list = await client.aiBatchTagPreview({
          topic: text,
          target_tag: tag,
          max_candidates: 50,
        });
        setAiBatchTag({
          topic: text,
          tag,
          candidates: list,
        });
      } catch (err) {
        showComposerNotice(err instanceof Error ? err.message : String(err));
        setAiBatchTag(null);
      } finally {
        setAiStreaming(false);
      }
      return;
    }

    const scope: AskScope = aiScopeTag
      ? { type: "filtered", tags: [aiScopeTag] }
      : { type: "all" };
    const userTurnId = `u_${Date.now()}`;
    const assistantTurnId = `a_${Date.now()}`;
    const history = aiTurns.map((t) => ({
      role: t.role,
      content: t.content,
    }));

    setAiBatchTag(null);
    setAiStatusText(cliStatus ? `${cliStatus.label} отвечает...` : null);
    setAiTurns((prev) => [
      ...prev,
      { id: userTurnId, role: "user", content: text },
      { id: assistantTurnId, role: "assistant", content: "" },
    ]);
    setComposerText("");
    setAiStreaming(true);

    try {
      const onDelta = (delta: string) => {
        setAiTurns((prev) =>
          prev.map((t) =>
            t.id === assistantTurnId ? { ...t, content: t.content + delta } : t,
          ),
        );
      };

      if (cliStatus) {
        const res = await client.cliAgentChat(
          {
            agent: cliStatus.id,
            message: text,
            model: cliModel || null,
            chat_id: aiSessionChatId,
          },
          onDelta,
        );
        setAiTurns((prev) =>
          prev.map((t) =>
            t.id === assistantTurnId
              ? { ...t, content: res.assistant_content, model: res.model }
              : t,
          ),
        );
        setAiSessionChatId(res.chat_id);
        void refreshLists();
      } else if (aiHomeMode === "auto") {
        const res = await client.aiAgent(
          {
            message: text,
            chat_id: aiSessionChatId,
            persist: true,
            scope,
            history,
            only_user_messages: aiOnlyUser,
          },
          onDelta,
          (status) => setAiStatusText(status),
        );
        setAiTurns((prev) =>
          prev.map((t) =>
            t.id === assistantTurnId
              ? {
                  ...t,
                  content: res.answer,
                  citations: res.citations,
                  model: res.model,
                }
              : t,
          ),
        );
        if (res.saved_chat_id) {
          setAiSessionChatId(res.saved_chat_id);
          void refreshLists();
        }
        if (res.kind === "batch_tag_preview" && res.batch_tag_name) {
          setAiBatchTag({
            topic: res.batch_tag_topic ?? text,
            tag: res.batch_tag_name,
            candidates: res.batch_tag_candidates,
          });
        } else if (res.kind === "annotation_updated") {
          void refreshLists();
        }
      } else {
        const res =
          aiHomeMode === "rag"
            ? await client.aiAsk(
                {
                  question: text,
                  chat_id: aiSessionChatId,
                  persist: true,
                  scope,
                  history,
                  only_user_messages: aiOnlyUser,
                  max_context_chats: 10,
                },
                onDelta,
              )
            : await client.aiSynthesize(
                {
                  prompt: text,
                  chat_id: aiSessionChatId,
                  persist: true,
                  scope,
                  max_chats: 40,
                },
                onDelta,
              );
        setAiTurns((prev) =>
          prev.map((t) =>
            t.id === assistantTurnId
              ? {
                  ...t,
                  content: res.answer,
                  citations: res.citations,
                  model: res.model,
                }
              : t,
          ),
        );
        if (res.saved_chat_id) {
          setAiSessionChatId(res.saved_chat_id);
          void refreshLists();
        }
      }
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      setAiTurns((prev) =>
        prev.map((t) =>
          t.id === assistantTurnId ? { ...t, content: `Ошибка AI: ${msg}` } : t,
        ),
      );
    } finally {
      setAiStreaming(false);
      setAiStatusText(null);
    }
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

  const handleAddAccount = async (provider = "gemini") => {
    setAccountMenuOpen(false);
    setAddAccountMenuOpen(false);
    if (
      typeof window !== "undefined" &&
      !("__TAURI_INTERNALS__" in window) &&
      !("__TAURI__" in window)
    ) {
      setShowSettings(true);
      return;
    }
    try {
      await client.openProviderLogin(provider);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    }
  };

  const goHome = useCallback(() => {
    setActiveTab("chats");
    setSelectedChatId(null);
    setActiveChatData(null);
    setCurrentBranchLeafId(null);
    setAiTurns([]);
    setAiSessionChatId(null);
    setReturnToChatId(null);
    setAiBatchTag(null);
    setMobileSidebarOpen(false);
  }, []);

  const openChat = useCallback(
    async (chatId: string, returnChatId?: string | null) => {
      setSelectedChatId(chatId);
      setActiveTab("chats");
      setAiTurns([]);
      setAiSessionChatId(null);
      setAiBatchTag(null);
      setReturnToChatId(returnChatId ?? null);
      setMobileSidebarOpen(false);
      setSearchModalOpen(false);
      try {
        const data = await client.getChat(chatId);
        setActiveChatData(data);
        setChatComposerMode(
          data.chat.provider === "connectome" ? "ai" : "note",
        );
        setErrorMsg(null);
      } catch (err) {
        setErrorMsg(err instanceof Error ? err.message : String(err));
      }
    },
    [client],
  );

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    client
      .onGeminiPaneEvent((evt) => {
        if (evt.kind === "state") {
          setGeminiPage({ host: evt.host, chatId: evt.chat_id });
        } else if (evt.kind === "chat_missing") {
          setContinuedMissing(true);
        } else if (evt.kind === "sign_in_needed") {
          setGeminiNotice("Войдите в Google, и чат откроется");
        } else {
          setErrorMsg(evt.message);
        }
      })
      .then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      })
      .catch(() => {});
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [client]);

  const showGemini = (request: GeminiPaneRequest) => {
    if (!client.hasGeminiPane) {
      window.open(
        `https://gemini.google.com/app${request.externalId ? `/${request.externalId}` : ""}`,
        "_blank",
        "noopener",
      );
      return;
    }
    goHome();
    setContinuedChat(null);
    setContinuedMissing(false);
    setGeminiRequest(request);
    setActiveTab("gemini");
  };

  const copyContext = async (chat: ChatDocument) => {
    await navigator.clipboard.writeText(chatAsContext(chat));
    setGeminiNotice("Контекст скопирован: вставьте его через Ctrl+V");
  };

  const newGeminiChatWithContext = async (chat: ChatDocument) => {
    try {
      await copyContext(chat);
      showGemini({ newChat: true });
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    }
  };

  /** Opens the same chat in Gemini. Text already typed here goes along on the clipboard. */
  const continueInGemini = async (chat: ChatDocument) => {
    const draft = composerText.trim();
    try {
      if (draft) {
        await navigator.clipboard.writeText(draft);
        setComposerText("");
        setGeminiNotice("Текст скопирован: вставьте его через Ctrl+V");
      }
      showGemini({
        externalId: geminiChatId(chat),
        accountId: extractChatMetadataAccount(chat.metadata).account_id,
      });
      setContinuedChat(chat);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    }
  };

  const copyContextForGemini = async (chatId: string) => {
    setPickingContext(false);
    setSearchModalOpen(false);
    try {
      await copyContext((await client.getChat(chatId)).chat);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    }
  };

  const saveGeminiChat = async (thenShowGraph: boolean) => {
    setGeminiSaving(true);
    setGeminiNotice("Сохраняю…");
    try {
      const saved = await client.geminiSave();
      setGeminiNotice(saved.changed ? "Сохранено в архив" : "В архиве уже свежая версия");
      if (thenShowGraph) {
        await openChat(saved.chat_id);
        setActiveTab("graph");
      }
    } catch (err) {
      setGeminiNotice(null);
      setErrorMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setGeminiSaving(false);
    }
  };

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

  const handleSyncChatGpt = async (fullResync = false) => {
    setSyncMenuOpen(false);
    setSyncProviderSubmenu(null);
    if (!config?.archive_dir) {
      setShowSettings(true);
      return;
    }
    if (syncing) {
      await client.cancelChatGptSync().catch(() => {});
      return;
    }
    const gpt = await client.getChatGptAuthStatus().catch(() => null);
    setChatgptAuth(gpt);
    if (!gpt?.authenticated) {
      setShowSettings(true);
      return;
    }
    setErrorMsg(null);
    setSyncing(true);
    setSyncProgress({
      phase: "listing",
      current: 0,
      total: 0,
      imported: 0,
      skipped: 0,
      errors: 0,
      chat_title: "Загрузка списка чатов ChatGPT...",
      last_error: null,
      provider: "chatgpt",
    });
    try {
      await client.startChatGptSync(fullResync);
    } catch (err) {
      setSyncing(false);
      setErrorMsg(err instanceof Error ? err.message : String(err));
    }
  };

  const handleImportChatGptJsonFile = async (file: File) => {
    setSyncMenuOpen(false);
    setSyncProviderSubmenu(null);
    setErrorMsg(null);
    try {
      const text = await file.text();
      await client.importChatGptJson(text);
      await refreshLists();
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    }
  };

  /** Sources outside the Gemini pipeline: Antigravity, DeepSeek, Perplexity. */
  const handleSyncProvider = async (provider: string, fullResync = false) => {
    setSyncMenuOpen(false);
    setSyncProviderSubmenu(null);
    if (!config?.archive_dir) {
      setShowSettings(true);
      return;
    }
    if (syncing) {
      await client.cancelProviderSync(provider).catch(() => {});
      return;
    }
    setErrorMsg(null);
    setSyncProgress(null);
    setSyncing(true);
    try {
      // Progress and completion arrive through onSyncProgress.
      await client.startProviderSync(provider, fullResync);
    } catch (err) {
      setSyncing(false);
      setErrorMsg(err instanceof Error ? err.message : String(err));
    }
  };

  const handleSyncButton = async (
    source: SyncSource = "all",
    mode: SyncMode = "smart",
  ) => {
    setSyncMenuOpen(false);
    setSyncProviderSubmenu(null);
    if (!config?.archive_dir) {
      setShowSettings(true);
      return;
    }
    if (syncing) {
      await client.cancelGeminiSync().catch(() => {});
      await client.cancelChatGptSync().catch(() => {});
      return;
    }
    const [auth, gpt] = await Promise.all([
      client.getGeminiAuthStatus().catch(() => null),
      client.getChatGptAuthStatus().catch(() => null),
    ]);
    setGeminiAuth(auth);
    setChatgptAuth(gpt);
    if (source === "all" && !auth?.authenticated && gpt?.authenticated) {
      await handleSyncChatGpt(mode === "full");
      return;
    }
    if (!auth?.authenticated) {
      if (
        source === "all" &&
        providersSnapshot.accounts.some((a) => a.provider === "antigravity")
      ) {
        await handleSyncProvider("antigravity", mode === "full");
        return;
      }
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

  const accountCatalog = useMemo(
    () => buildAccountCatalog(accounts, chats),
    [accounts, chats],
  );

  const sidebarProviders = useMemo(() => {
    const set = new Set<string>();
    for (const c of chats) {
      if (c.provider) set.add(c.provider);
    }
    if (accounts.length > 0) set.add("gemini");
    return Array.from(set).sort();
  }, [chats, accounts]);

  const sidebarAccountGroups = useMemo(
    () => accountsForProviderFilter(accountCatalog, sidebarProviderFilter),
    [accountCatalog, sidebarProviderFilter],
  );

  const filteredSidebarChats = useMemo(() => {
    return chats.filter((c) => {
      if (sidebarProviderFilter && c.provider !== sidebarProviderFilter) {
        return false;
      }
      if (
        sidebarAccountFilter &&
        !matchesAccountFilter(
          sidebarAccountFilter,
          c.account_id,
          c.account_label,
        )
      ) {
        return false;
      }
      return true;
    });
  }, [chats, sidebarProviderFilter, sidebarAccountFilter]);

  const pinnedChats = filteredSidebarChats.filter((c) => c.is_pinned);
  const regularChats = filteredSidebarChats.filter((c) => !c.is_pinned);

  const activeAccountLabel = useMemo(() => {
    if (!activeChatData) return null;
    const metaAcc = extractChatMetadataAccount(activeChatData.chat.metadata);
    return resolveChatAccountLabel(
      accounts,
      activeChatData.chat.provider,
      metaAcc.account_id ?? activeSummary?.account_id,
      metaAcc.account_label ?? activeSummary?.account_label,
    );
  }, [activeChatData, activeSummary, accounts]);

  const isHome =
    activeTab === "chats" &&
    !activeChatData &&
    aiTurns.length === 0 &&
    aiBatchTag === null &&
    !aiStreaming;

  const isGeminiSignIn =
    activeTab === "gemini" &&
    geminiPage.host !== null &&
    geminiPage.host !== "gemini.google.com";

  const activeTitle =
    activeTab !== "chats"
      ? VIEW_TABS.find((t) => t.id === activeTab)?.label ?? ""
      : activeChatData
        ? activeChatData.annotation?.custom_title ?? activeChatData.chat.title
        : isHome
          ? ""
          : "Ответ по архиву";

  const renderChatPill = (c: ChatSummaryItem) => (
    <ChatPill
      key={c.chat_id}
      chat={c}
      accountLabel={resolveChatAccountLabel(
        accounts,
        c.provider,
        c.account_id,
        c.account_label,
      )}
      active={selectedChatId === c.chat_id && activeTab === "chats"}
      onOpen={() => void openChat(c.chat_id)}
    />
  );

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
            className="gem-brand"
            onClick={goHome}
            title="На главную"
          >
            <GeminiSparkle size={26} />
            <span>Connectome</span>
          </button>
          <button
            type="button"
            className="gem-icon-btn gem-sidenav-toggle"
            onClick={() => {
              if (window.innerWidth <= 900) {
                setMobileSidebarOpen(false);
              } else {
                setSidebarCollapsed((c) => !c);
              }
            }}
            title={sidebarCollapsed ? "Развернуть панель" : "Свернуть панель"}
          >
            <PanelLeft size={18} />
          </button>
        </div>

        <button
          type="button"
          className="gem-search-trigger"
          onClick={() => setSearchModalOpen(true)}
          title="Поиск по чатам (Ctrl+K)"
        >
          <Search size={17} />
          {!sidebarCollapsed && (
            <>
              <span>Поиск</span>
              <kbd className="gem-kbd">Ctrl K</kbd>
            </>
          )}
        </button>

        <nav className="gem-nav" aria-label="Разделы">
          <button
            type="button"
            className={`gem-nav-item ${isHome ? "active" : ""}`}
            onClick={goHome}
            title="Главная"
          >
            <House size={18} />
            {!sidebarCollapsed && <span>Главная</span>}
          </button>
          {VIEW_TABS.map(({ id, label, icon: Icon }) => (
            <button
              key={id}
              type="button"
              className={`gem-nav-item ${activeTab === id ? "active" : ""}`}
              onClick={() => {
                if (id === "gemini" && activeTab !== "gemini") showGemini({});
                else setActiveTab((t) => (t === id ? "chats" : id));
                setMobileSidebarOpen(false);
              }}
              title={label}
            >
              <Icon size={18} />
              {!sidebarCollapsed && <span>{label}</span>}
            </button>
          ))}
        </nav>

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
          <input
            ref={chatgptImportInputRef}
            type="file"
            accept=".json,application/json"
            style={{ display: "none" }}
            onChange={(e) => {
              const f = e.target.files?.[0];
              if (f) void handleImportChatGptJsonFile(f);
              e.target.value = "";
            }}
          />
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

              <div className="gem-sync-dropdown-divider" />
              <div className="gem-sync-dropdown-section">Провайдеры</div>

              {providersSnapshot.providers
                .filter((p) => p.id !== "connectome" && p.id !== "other")
                .map((prov) =>
                  prov.coming_soon || !prov.supports_sync ? (
                    <button
                      key={prov.id}
                      type="button"
                      className="gem-sync-dropdown-item gem-sync-dropdown-muted"
                      onClick={() => {
                        setSyncMenuOpen(false);
                        setShowSettings(true);
                      }}
                    >
                      <span>{prov.label} (скоро)</span>
                    </button>
                  ) : (
                    <div key={prov.id} className="gem-sync-provider-group">
                      <button
                        type="button"
                        className={`gem-sync-dropdown-item gem-sync-provider-trigger ${syncProviderSubmenu === prov.id ? "active" : ""}`}
                        onClick={() =>
                          setSyncProviderSubmenu((p) =>
                            p === prov.id ? null : prov.id,
                          )
                        }
                      >
                        <span>{prov.label}</span>
                        <ChevronDown size={13} />
                      </button>
                      {syncProviderSubmenu === prov.id && (
                        <div className="gem-sync-submenu">
                          {prov.sync_sources.map((src) => (
                            <button
                              key={src.id}
                              type="button"
                              className="gem-sync-dropdown-item"
                              onClick={() => {
                                if (prov.id === "chatgpt") {
                                  void handleSyncChatGpt(false);
                                } else if (prov.id !== "gemini") {
                                  void handleSyncProvider(prov.id);
                                } else {
                                  void handleSyncButton(
                                    src.id as SyncSource,
                                    "smart",
                                  );
                                }
                              }}
                            >
                              <span>{src.label}</span>
                            </button>
                          ))}
                          {prov.supports_json_import && prov.id === "chatgpt" && (
                            <button
                              type="button"
                              className="gem-sync-dropdown-item"
                              onClick={() => chatgptImportInputRef.current?.click()}
                            >
                              <span>Импорт из JSON</span>
                            </button>
                          )}
                        </div>
                      )}
                    </div>
                  ),
                )}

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

        {!sidebarCollapsed && (
          <div className="gem-sidenav-recent">
            <>
              {(sidebarProviders.length > 1 ||
                sidebarAccountGroups.connected.length +
                  sidebarAccountGroups.historical.length >
                  0) && (
                <div className="gem-sidebar-filters">
                  <ProviderSelect
                    className="gem-sidebar-select"
                    value={sidebarProviderFilter}
                    availableProviders={sidebarProviders}
                    descriptors={providersSnapshot.providers}
                    onChange={(val) => {
                      setSidebarProviderFilter(val);
                      setSidebarAccountFilter("");
                    }}
                  />
                  <AccountSelect
                    className="gem-sidebar-select gem-sidebar-account-select"
                    value={sidebarAccountFilter}
                    onChange={(val) => {
                      setSidebarAccountFilter(val);
                      if (
                        val &&
                        !sidebarProviderFilter &&
                        sidebarAccountGroups.targetProvider
                      ) {
                        setSidebarProviderFilter(
                          sidebarAccountGroups.targetProvider,
                        );
                      }
                    }}
                    targetProvider={sidebarAccountGroups.targetProvider}
                    connected={sidebarAccountGroups.connected}
                    historical={sidebarAccountGroups.historical}
                    title="Фильтр по аккаунту"
                  />
                </div>
              )}

              <div className="gem-chat-pills">
                {pinnedChats.length > 0 && (
                  <>
                    <div className="gem-section-label">Закреплённые</div>
                    {pinnedChats.map(renderChatPill)}
                  </>
                )}

                {filteredSidebarChats.length === 0 && (
                  <div className="gem-empty-hint">
                    {chats.length === 0
                      ? "Чатов пока нет. Нажмите «Синхронизировать» или откройте настройки."
                      : "Для выбранного фильтра чатов нет."}
                  </div>
                )}

                {regularChats.slice(0, visibleChatsLimit).map((c, i, list) => {
                  const group = dateGroupLabel(c.updated_at);
                  const isFirst =
                    i === 0 || dateGroupLabel(list[i - 1].updated_at) !== group;
                  return (
                    <Fragment key={c.chat_id}>
                      {isFirst && <div className="gem-section-label">{group}</div>}
                      {renderChatPill(c)}
                    </Fragment>
                  );
                })}
                {regularChats.length > visibleChatsLimit && (
                  <button
                    type="button"
                    className="gem-show-more-pill"
                    onClick={() => setVisibleChatsLimit((n) => n + 200)}
                  >
                    Показать ещё {regularChats.length - visibleChatsLimit}
                  </button>
                )}
              </div>
            </>
          </div>
        )}

        <div className="gem-sidenav-footer">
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

          {(() => {
            const hasAnyConnected =
              providersSnapshot.accounts.length > 0 ||
              Boolean(geminiAuth?.authenticated) ||
              Boolean(chatgptAuth?.authenticated);
            const hasError = accountsHealth.some(
              (h) => h.status === "expired" || h.status === "error",
            );
            const hasCaptcha = accountsHealth.some((h) => h.status === "captcha");
            const activeLabels = Array.from(
              new Set(
                providersSnapshot.accounts.map((a) =>
                  getProviderLabel(a.provider, providersSnapshot.providers),
                ),
              ),
            );
            const tooltip = !hasAnyConnected
              ? "Подключить сервисы"
              : hasError
                ? `Есть проблемы с аккаунтами (${activeLabels.join(", ")}) — нажмите для проверки`
                : hasCaptcha
                  ? `Требуется капча / проверка (${activeLabels.join(", ")}) — нажмите для проверки`
                  : `Подключено (${activeLabels.join(", ")}) — нажмите для проверки`;

            return (
              <button
                type="button"
                className="gem-nav-item gem-auth-pill"
                onClick={() => setShowAccountsHealth(true)}
                title={tooltip}
              >
                {!hasAnyConnected ? (
                  <CheckCircle2 size={16} className="gem-status-off" />
                ) : hasError ? (
                  <AlertTriangle size={16} className="gem-status-err" />
                ) : hasCaptcha ? (
                  <AlertTriangle size={16} className="gem-status-warn" />
                ) : (
                  <CheckCircle2 size={16} className="gem-status-ok" />
                )}
                {!sidebarCollapsed && (
                  <span>
                    {hasAnyConnected ? "Подключено" : "Подключить сервисы"}
                  </span>
                )}
              </button>
            );
          })()}
        </div>
      </aside>

      <div className="gem-main-shell">
        <header className={`gem-topbar ${isHome ? "gem-topbar-overlay" : ""}`}>
          <div className="gem-topbar-left">
            <button
              type="button"
              className="gem-icon-btn mobile-only"
              onClick={() => setMobileSidebarOpen(true)}
              title="Открыть меню"
            >
              <Menu size={20} />
            </button>
            {returnToChatId && (
              <button
                type="button"
                className="btn-secondary"
                onClick={() => void openChat(returnToChatId)}
                title="Вернуться к предыдущему AI-чату"
              >
                <ArrowLeft size={14} />
                <span>Назад к AI</span>
              </button>
            )}
            {activeTitle && <span className="gem-topbar-title">{activeTitle}</span>}
            {isGeminiSignIn && (
              <span className="gem-model-badge" title="Адрес открытой страницы">
                {geminiPage.host}
              </span>
            )}
            {activeTab === "gemini" && geminiNotice && (
              <span className="gem-topbar-notice" role="status">
                {geminiNotice}
              </span>
            )}
            {activeTab === "chats" && activeChatData?.chat.model && (
              <span className="gem-model-badge">{activeChatData.chat.model}</span>
            )}
            {activeTab === "chats" && activeAccountLabel && (
              <span className="gem-account-badge" title="Аккаунт чата">
                {activeAccountLabel}
              </span>
            )}
          </div>

          <div className="gem-topbar-right">
            <button
              type="button"
              className="gem-icon-btn mobile-only"
              onClick={() => setSearchModalOpen(true)}
              title="Поиск по чатам (Ctrl+K)"
            >
              <Search size={18} />
            </button>
            {activeTab === "gemini" && (
              <>
                <button
                  type="button"
                  className="gem-icon-btn"
                  onClick={() => showGemini({ newChat: true })}
                  title="Новый чат Gemini"
                >
                  <SquarePen size={18} />
                </button>
                <button
                  type="button"
                  className={`gem-icon-btn ${geminiNav ? "active" : ""}`}
                  onClick={() => setGeminiNav((v) => !v)}
                  title="Меню и список чатов Gemini"
                >
                  <PanelLeft size={18} />
                </button>
                <button
                  type="button"
                  className="gem-icon-btn"
                  onClick={() => {
                    setPickingContext(true);
                    setSearchModalOpen(true);
                  }}
                  title="Взять контекст: скопировать чат из архива"
                >
                  <Quote size={18} />
                </button>
                <button
                  type="button"
                  className="gem-icon-btn"
                  disabled={!geminiPage.chatId || geminiSaving}
                  onClick={() => void saveGeminiChat(false)}
                  title="Сохранить чат в архив"
                >
                  <Save size={18} />
                </button>
                <button
                  type="button"
                  className="gem-icon-btn"
                  disabled={!geminiPage.chatId || geminiSaving}
                  onClick={() => void saveGeminiChat(true)}
                  title="Сохранить и открыть в графе"
                >
                  <Network size={18} />
                </button>
                <button
                  type="button"
                  className={`gem-icon-btn ${geminiOriginal ? "active" : ""}`}
                  onClick={() => setGeminiOriginal((v) => !v)}
                  title={geminiOriginal ? "Вернуть оформление Connectome" : "Оригинальный вид Gemini"}
                >
                  <Palette size={18} />
                </button>
                <span className="gem-topbar-divider" aria-hidden="true" />
              </>
            )}
            {activeTab === "chats" && activeChatData && (
              <>
                <button
                  type="button"
                  className="gem-icon-btn"
                  onClick={() => void newGeminiChatWithContext(activeChatData.chat)}
                  title="Новый чат Gemini с этим контекстом (копируется в буфер)"
                >
                  <MessageSquarePlus size={18} />
                </button>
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
                      accounts={accounts}
                      client={client}
                      onProjectChanged={() => setGraphRefreshSignal((s) => s + 1)}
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
              onClick={toggleTheme}
              title={theme === "dark" ? "Светлая тема" : "Тёмная тема"}
            >
              {theme === "dark" ? <Sun size={18} /> : <Moon size={18} />}
            </button>

            <div className="gem-account-anchor" ref={accountMenuRef}>
              <button
                type="button"
                className={`gem-avatar-btn ${geminiAuth?.authenticated ? "ok" : ""}`}
                onClick={() => setAccountMenuOpen((o) => !o)}
                title="Аккаунты и настройки"
              >
                <GeminiSparkle size={18} />
              </button>

              {accountMenuOpen && (
                <div className="gem-account-popover" role="menu">
                  <div className="gem-account-popover-head">
                    <span>Аккаунты и сервисы</span>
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

                  {providersSnapshot.accounts.length === 0 &&
                  accounts.length === 0 &&
                  !chatgptAuth?.authenticated ? (
                    <div className="gem-empty-hint" style={{ padding: "6px 8px" }}>
                      Нет подключённых аккаунтов
                    </div>
                  ) : (
                    <div className="gem-account-popover-list">
                      {(providersSnapshot.accounts.length > 0
                        ? providersSnapshot.accounts
                        : [
                            ...accounts.map((a) => ({
                              id: a.id,
                              provider: "gemini",
                              label: a.label,
                              source: a.source,
                              authenticated: true,
                              has_myactivity: a.has_myactivity,
                            })),
                            ...(chatgptAuth?.authenticated
                              ? [
                                  {
                                    id: "chatgpt_default",
                                    provider: "chatgpt",
                                    label: "ChatGPT",
                                    source: chatgptAuth.source ?? "сессия",
                                    authenticated: true,
                                    has_myactivity: false,
                                  },
                                ]
                              : []),
                          ]
                      ).map((acc) => {
                        const provLabel = getProviderLabel(
                          acc.provider,
                          providersSnapshot.providers,
                        );
                        return (
                          <div
                            key={`${acc.provider}:${acc.id}`}
                            className="gem-account-menu-item"
                            title={`${provLabel} — синхронизируется в единую базу`}
                          >
                            <span className="gem-account-menu-avatar">
                              {acc.label.slice(0, 1).toUpperCase()}
                            </span>
                            <span className="gem-account-menu-info">
                              <strong>{acc.label}</strong>
                              <small>
                                {provLabel} · {acc.source}
                                {acc.has_myactivity ? " · MyActivity" : ""}
                              </small>
                            </span>
                            <Check size={14} className="gem-status-ok" />
                          </div>
                        );
                      })}
                    </div>
                  )}

                  <div className="gem-account-popover-actions">
                    <button
                      type="button"
                      className="gem-account-menu-item"
                      onClick={() => setAddAccountMenuOpen((v) => !v)}
                    >
                      <UserPlus size={15} />
                      <span>Добавить аккаунт</span>
                      <ChevronDown size={13} style={{ marginLeft: "auto" }} />
                    </button>
                    {addAccountMenuOpen && (
                      <div className="gem-sync-submenu">
                        {providersSnapshot.providers
                          .filter((p) => p.supports_webview_login)
                          .map((prov) => (
                            <button
                              key={prov.id}
                              type="button"
                              className="gem-account-menu-item"
                              onClick={() => void handleAddAccount(prov.id)}
                            >
                              <span>{prov.label}</span>
                            </button>
                          ))}
                        <button
                          type="button"
                          className="gem-account-menu-item"
                          onClick={() => {
                            setAccountMenuOpen(false);
                            setAddAccountMenuOpen(false);
                            setShowSettings(true);
                          }}
                        >
                          <span>Все сервисы в Настройках…</span>
                        </button>
                      </div>
                    )}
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

        {activeTab === "gemini" && continuedMissing && continuedChat && (
          <div className="gem-inline-notice" role="status">
            <span>
              Чат «{continuedChat.title}» не найден в этом аккаунте Gemini. Возможно, он удалён.
              Копия в архиве цела.
            </span>
            <button
              type="button"
              className="btn-secondary"
              onClick={() => void openChat(continuedChat.id)}
            >
              Открыть копию
            </button>
            <button
              type="button"
              className="btn-primary"
              onClick={() => void newGeminiChatWithContext(continuedChat)}
            >
              Новый чат с контекстом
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
              onOpenSettings={() => setShowSettings(true)}
            />
          </div>
        )}

        <main className="gem-workspace">
          {activeTab === "gemini" ? (
            <GeminiPane
              client={client}
              request={geminiRequest}
              light={theme === "light"}
              covered={
                searchModalOpen ||
                showSettings ||
                showAccountsHealth ||
                authPromptOpen ||
                accountMenuOpen ||
                mobileSidebarOpen
              }
              onError={setErrorMsg}
            />
          ) : activeTab === "graph" ? (
            <GraphView
              client={client}
              theme={theme}
              selectedChatId={selectedChatId}
              refreshSignal={graphRefreshSignal}
              accounts={accounts}
              onSelectChat={(chatId) => {
                void openChat(chatId);
              }}
            />
          ) : activeTab === "media" ? (
            <MediaView
              client={client}
              refreshSignal={graphRefreshSignal}
              accounts={accounts}
              onSelectChat={(chatId) => {
                void openChat(chatId);
              }}
            />
          ) : activeTab === "stats" ? (
            <StatsView
              client={client}
              refreshSignal={graphRefreshSignal}
              accounts={accounts}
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
              onOpenChat={(cid) => {
                void openChat(cid, activeChatData.chat.id);
              }}
              onBatchTagApplied={() => {
                void refreshLists();
              }}
            />
          ) : aiTurns.length > 0 || aiBatchTag !== null || aiStreaming ? (
            <AiHomeSessionView
              client={client}
              turns={aiTurns}
              streaming={aiStreaming}
              statusText={aiStatusText}
              batchTag={aiBatchTag}
              onBatchTagApplied={() => {
                void refreshLists();
              }}
              onOpenChat={(chatId) => {
                void openChat(chatId, aiSessionChatId);
              }}
              onClear={() => {
                setAiTurns([]);
                setAiSessionChatId(null);
                setAiBatchTag(null);
              }}
            />
          ) : (
            <HomePage
              theme={theme}
              localChatsCount={config?.total_chats ?? 0}
              messagesCount={config?.total_messages ?? 0}
              isSyncing={syncing}
              chats={chats}
              tags={tags}
              onSync={() => void handleSyncButton("all", "smart")}
              onSelectChat={(chatId) => {
                void openChat(chatId);
              }}
              onSelectTag={(tag) => {
                setSearchTag(tag);
                setSearchModalOpen(true);
              }}
            />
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
                      disabled={aiContinueBusy || !composerText.trim()}
                      onClick={() => {
                        const msg = composerText.trim();
                        if (!msg || aiContinueBusy) return;
                        setComposerPlusOpen(false);
                        setAiContinueBusy(true);
                        showComposerNotice("Генерация ответа AI (с авто-форком)...");
                        void client
                          .aiContinueChat({
                            chat_id: activeChatData.chat.id,
                            target_node_id: currentBranchLeafId,
                            user_message: msg,
                          })
                          .then((res) => {
                            setComposerText("");
                            void refreshLists();
                            void openChat(res.chat_id);
                            showComposerNotice(
                              res.forked_from
                                ? "Чат форкнут в Connectome и дополнен"
                                : "Ответ добавлен",
                            );
                          })
                          .catch((err) => {
                            showComposerNotice(
                              err instanceof Error ? err.message : String(err),
                            );
                          })
                          .finally(() => setAiContinueBusy(false));
                      }}
                    >
                      <Sparkles size={16} />
                      <span>
                        {activeChatData.chat.provider === "connectome"
                          ? "Отправить в AI (продолжить чат)"
                          : "Продолжить с AI (авто-Fork в Connectome)"}
                      </span>
                    </button>
                  )}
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

              {cliInUse && !(cliStatus.installed && cliStatus.logged_in) && cliView && (
                <CliAgentBar
                  key={cliStatus.id}
                  client={client}
                  view={cliView}
                  agent={cliStatus}
                  onRefresh={refreshCliAgents}
                />
              )}

              <div className="gem-composer-capsule">
                <textarea
                  className="gem-composer-textarea"
                  rows={1}
                  value={composerText}
                  placeholder={
                    cliInUse
                      ? `Сообщение для ${cliStatus.label}...`
                      : activeChatData
                      ? chatComposerMode === "ai"
                        ? activeChatData.chat.provider === "connectome"
                          ? "Продолжите переписку с AI..."
                          : "Продолжить ветку с AI (авто-Fork в Connectome)..."
                        : "Добавьте заметку к чату..."
                      : aiHomeMode === "batch_tag"
                        ? "Опишите тему для авто-тегирования (напр. Психологическая рефлексия)..."
                        : aiHomeMode === "synthesize"
                          ? "Запрос для глубокого синтеза по архиву (Map-Reduce)..."
                          : aiHomeMode === "rag"
                            ? "Спросите по локальному архиву..."
                            : "Напишите задачу: «сколько чатов про...», «протегай чаты о...», «составь портрет по...»"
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

                    {activeChatData ? (
                      <>
                        <button
                          type="button"
                          className={`gem-composer-pill-toggle ${chatComposerMode === "ai" ? "active" : ""}`}
                          onClick={() =>
                            setChatComposerMode((m) => (m === "ai" ? "note" : "ai"))
                          }
                          title="Переключить: ответ AI (с авто-форком) или заметка"
                        >
                          <Sparkles size={13} />
                          <span>
                            {chatComposerMode === "ai"
                              ? activeChatData.chat.provider === "connectome"
                                ? "Ответить AI"
                                : "AI (авто-Fork)"
                              : "Заметка"}
                          </span>
                        </button>
                        {chatComposerMode === "ai" && cliView && (
                          <select
                            className="gem-composer-pill-select"
                            value={cliStatus ? `cli:${cliStatus.id}` : ""}
                            onChange={(e) => chooseEngine(e.target.value)}
                            title="Кто отвечает"
                          >
                            <option value="">Модель из настроек</option>
                            {cliEngineOptions}
                          </select>
                        )}
                        {chatComposerMode === "ai" && cliModelSelect}
                        {geminiChatId(activeChatData.chat) && (
                          <button
                            type="button"
                            className="gem-composer-gemini-btn"
                            onClick={() => void continueInGemini(activeChatData.chat)}
                            title={
                              composerText.trim()
                                ? "Открыть этот чат в Gemini; набранный текст скопируется"
                                : "Открыть этот же чат в Gemini"
                            }
                          >
                            <GeminiSparkle size={14} />
                            <span>Продолжить в Gemini</span>
                          </button>
                        )}
                      </>
                    ) : (
                      <>
                        <select
                          className="gem-composer-pill-select"
                          value={cliStatus ? `cli:${cliStatus.id}` : aiHomeMode}
                          onChange={(e) => {
                            chooseEngine(e.target.value);
                            if (e.target.value.startsWith("cli:")) return;
                            setAiHomeMode(
                              e.target.value as
                                | "auto"
                                | "rag"
                                | "synthesize"
                                | "batch_tag",
                            );
                          }}
                        >
                          <option value="auto">Агент (Авто)</option>
                          <option value="rag">Быстрый поиск (RAG)</option>
                          <option value="synthesize">Синтез (Map-Reduce)</option>
                          <option value="batch_tag">Тегировать по теме</option>
                          {cliEngineOptions}
                        </select>

                        {cliStatus ? (
                          cliModelSelect
                        ) : aiHomeMode === "batch_tag" ? (
                          <input
                            className="gem-composer-pill-input"
                            value={aiTargetTag}
                            onChange={(e) => setAiTargetTag(e.target.value)}
                            placeholder="#тег (напр. рефлексия)"
                          />
                        ) : (
                          <>
                            <select
                              className="gem-composer-pill-select"
                              value={aiScopeTag}
                              onChange={(e) => setAiScopeTag(e.target.value)}
                            >
                              <option value="">Весь архив</option>
                              {tags.map((t) => (
                                <option key={t.tag} value={t.tag}>
                                  #{t.tag} ({t.count})
                                </option>
                              ))}
                            </select>

                            {(aiHomeMode === "auto" || aiHomeMode === "rag") && (
                              <button
                                type="button"
                                className={`gem-composer-pill-toggle ${aiOnlyUser ? "active" : ""}`}
                                onClick={() => setAiOnlyUser((v) => !v)}
                                title="Искать только по вашим сообщениям (role: user)"
                              >
                                <span>Мои реплики</span>
                              </button>
                            )}
                          </>
                        )}
                      </>
                    )}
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
                Connectome · Локальная память ваших ИИ-диалогов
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
        accounts={accounts}
        accountCatalog={accountCatalog}
        initialTag={searchTag}
        hint={pickingContext ? "Выберите чат: он скопируется как контекст для Gemini" : undefined}
        onClose={() => {
          setSearchModalOpen(false);
          setSearchTag(null);
          setPickingContext(false);
        }}
        onSelectChat={(chatId) =>
          void (pickingContext ? copyContextForGemini(chatId) : openChat(chatId))
        }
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

      {showAccountsHealth && (
        <AccountsHealthModal
          client={client}
          descriptors={providersSnapshot.providers}
          onClose={() => setShowAccountsHealth(false)}
          onOpenSettings={() => setShowSettings(true)}
          onHealthUpdated={(items) => setAccountsHealth(items)}
        />
      )}

      {authPromptOpen && (
        <div className="gem-modal-backdrop" role="dialog" aria-modal="true">
          <div className="gem-modal">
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
            <p className="gem-modal-text">
              Введите Bearer-токен сервера: он задан в <code>CONNECTOME_TOKEN</code>{" "}
              или записан в <code>config.json</code>.
            </p>
            <form
              className="gem-modal-form"
              onSubmit={(e) => {
                e.preventDefault();
                setStoredApiToken(tokenInput);
                setAuthPromptOpen(false);
                void refreshLists();
              }}
            >
              <input
                type="password"
                className="gem-input"
                placeholder="Bearer token..."
                value={tokenInput}
                onChange={(e) => setTokenInput(e.target.value)}
                autoFocus
              />
              <button type="submit" className="btn-primary">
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
