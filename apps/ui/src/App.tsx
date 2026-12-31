import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { flushSync } from "react-dom";
import {
  ArrowLeft,
  Download,
  Menu as MenuIcon,
  MoreHorizontal,
  Network,
  Palette,
  PanelLeft,
  PanelRight,
  Pin,
  PinOff,
  Quote,
  Save,
  Search,
  SquarePen,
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
  AiConfig,
  AppConfig,
  AskScope,
  AutoSyncStatus,
  BatchTagCandidate,
  ChatAnnotation,
  ChatDocument,
  ChatSummaryItem,
  CliAgentsView,
  GeminiPaneRequest,
  GeminiSyncProgress,
  GetChatResponse,
  GoogleAccountSummary,
  ProjectSummary,
  ProvidersSnapshot,
  TagCount,
} from "./api/types";
import {
  agentChoices,
  defaultAgent,
  type Backend,
  modelOf,
} from "./components/agents";
import { AiHomeSessionView, type AiSessionTurn } from "./components/AiHomeSessionView";
import { type ArchiveMode, ArchiveModeSwitch, ArchiveView } from "./components/ArchiveView";
import { ChatPanel, type ChatPanelTab } from "./components/ChatPanel";
import { ChatView, type ActiveImmersivePanel } from "./components/ChatView";
import { GeminiDeepResearchPanel, GeminiWidgetSidePanel } from "./components/GeminiRichCards";
import {
  type AiOptions,
  Composer,
  DEFAULT_AI_OPTIONS,
  findCliAgent,
  HomeBar,
} from "./components/Composer";
import { GeminiPane } from "./components/GeminiPane";
import { HomePage } from "./components/HomePage";
import { Menu, MenuItem } from "./components/Menu";
import { ProjectDetailDrawer } from "./components/ProjectDetailDrawer";
import { ProjectSynthesisPreviewModal } from "./components/ProjectSynthesisPreviewModal";
import { SearchModal } from "./components/SearchModal";
import { SettingsModal, type SettingsTab } from "./components/SettingsModal";
import { AppUpdatePrompt } from "./components/AppUpdate";
import { Sidebar, type SourceStatus } from "./components/Sidebar";
import { SourcesModal } from "./components/SourcesModal";
import { clearSyncTimer, recordSyncProgress, SyncProgressPanel } from "./components/SyncProgressPanel";
import {
  buildAccountCatalog,
  extractChatMetadataAccount,
  resolveChatAccountLabel,
} from "./utils/accounts";
import { type ArchiveFilter, EMPTY_FILTER } from "./utils/archiveFilter";
import { createTranslator, useI18n, useTranslator } from "./i18n";
import { coreDict } from "./i18n/locales/core";
import { formatAgo } from "./utils/format";

const tCore = createTranslator(coreDict);
import { archivedGeminiChat, chatAsContext, geminiChatId } from "./utils/geminiChat";
import type { ThemeMode } from "./utils/palette";
import { DEFAULT_PROVIDER_DESCRIPTORS, getProviderLabel } from "./utils/providers";

type Section = "main" | "archive" | "gemini";

/** Where the "back" button of an open chat leads. */
type BackTarget = { kind: "archive" } | { kind: "chat"; id: string };

interface LiveAiSession {
  id: string;
  savedChatId: string | null;
  projectId: string | null;
  title: string;
  model: string | null;
  updatedAt: string;
  turns: AiSessionTurn[];
  streaming: boolean;
  statusText: string | null;
  batchTag: {
    topic: string;
    tag: string;
    candidates: BatchTagCandidate[];
  } | null;
}

function deriveDraftTitle(message: string): string {
  const firstLine =
    message
      .split(/\r?\n/)
      .find((line) => line.trim().length > 0)
      ?.trim() ?? tCore("newChat");
  const chars = [...firstLine];
  if (chars.length > 60) return `${chars.slice(0, 57).join("")}...`;
  return firstLine || tCore("newChat");
}

const LAST_SYNC_KEY = "connectome.last-sync";
const PANEL_KEY = "connectome.chat-panel";

function isFinalPhase(phase: string): boolean {
  return phase === "done" || phase === "cancelled" || phase === "error";
}

function errorText(err: unknown): string {
  const text = err instanceof Error ? err.message : String(err);
  return text.includes("No AI provider profiles configured")
    ? tCore("noAiModelConfigured")
    : text;
}

function getInitialTheme(): ThemeMode {
  const saved = window.localStorage.getItem("ai-archive-theme");
  return saved === "light" ? "light" : "dark";
}

function getInitialBrainMusicPulse(): boolean {
  try {
    return window.localStorage.getItem("ai-archive-brain-music-pulse") !== "false";
  } catch {
    return true;
  }
}

export function App() {
  const { locale } = useI18n();
  const t = useTranslator(coreDict);
  const client = useMemo(() => createApiClient(), []);

  const [theme, setTheme] = useState<ThemeMode>(getInitialTheme);
  const [brainMusicPulse, setBrainMusicPulse] = useState<boolean>(getInitialBrainMusicPulse);
  const [config, setConfig] = useState<AppConfig | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  // Navigation
  const [section, setSection] = useState<Section>("main");
  const [archiveMode, setArchiveMode] = useState<ArchiveMode>("list");
  const [archiveFilter, setArchiveFilter] = useState<ArchiveFilter>(EMPTY_FILTER);
  const archiveScroll = useRef(0);
  const [backTo, setBackTo] = useState<BackTarget | null>(null);
  const [sidebarCollapsed, setSidebarCollapsed] = useState(false);
  const [mobileSidebarOpen, setMobileSidebarOpen] = useState(false);
  const touchStartRef = useRef<{ x: number; y: number } | null>(null);

  // Dialogs
  /** The open settings section; `null` while the settings are closed. */
  const [settingsTab, setSettingsTab] = useState<SettingsTab | null>(null);
  const [showSources, setShowSources] = useState(false);
  /** `pick` copies the chosen chat as context for Gemini instead of opening it. */
  const [palette, setPalette] = useState<{ text: string; pick: boolean } | null>(null);
  const [editedProjectId, setEditedProjectId] = useState<string | null>(null);
  const [showSynthesis, setShowSynthesis] = useState(false);
  const [newProjectName, setNewProjectName] = useState<string | null>(null);
  const [authPromptOpen, setAuthPromptOpen] = useState(false);
  const [updatePromptOpen, setUpdatePromptOpen] = useState(false);
  const [tokenInput, setTokenInput] = useState(() => getStoredApiToken());
  /** Menus that can hang over the workspace, which the native Gemini page would cover. */
  const [openMenus, setOpenMenus] = useState(0);
  const trackMenu = useCallback((open: boolean) => setOpenMenus((n) => n + (open ? 1 : -1)), []);

  // Archive data
  const [chats, setChats] = useState<ChatSummaryItem[]>([]);
  const [chatsLoaded, setChatsLoaded] = useState(false);
  const [tags, setTags] = useState<TagCount[]>([]);
  const [projects, setProjects] = useState<ProjectSummary[]>([]);
  const [refreshSignal, setRefreshSignal] = useState(0);

  // Open chat
  const [selectedChatId, setSelectedChatId] = useState<string | null>(null);
  const [activeChatData, setActiveChatData] = useState<GetChatResponse | null>(null);
  const [currentBranchLeafId, setCurrentBranchLeafId] = useState<string | null>(null);
  const [panelOpen, setPanelOpen] = useState(
    () => window.innerWidth > 1200 && window.localStorage.getItem(PANEL_KEY) === "1",
  );
  const [panelTab, setPanelTab] = useState<ChatPanelTab>("notes");
  const [activeReport, setActiveReport] = useState<ActiveImmersivePanel | null>(null);
  const [exportThinking, setExportThinking] = useState(true);
  const [exportImages, setExportImages] = useState(true);
  const openSeq = useRef(0);
  const selectedChatIdRef = useRef<string | null>(null);
  const chatCacheRef = useRef<Map<string, GetChatResponse>>(new Map());
  const CHAT_CACHE_LIMIT = 12;

  const cacheChat = useCallback((id: string, data: GetChatResponse) => {
    const cache = chatCacheRef.current;
    cache.delete(id);
    cache.set(id, data);
    while (cache.size > CHAT_CACHE_LIMIT) {
      const oldest = cache.keys().next().value;
      if (oldest === undefined) break;
      cache.delete(oldest);
    }
  }, []);

  // AI
  const [composerText, setComposerText] = useState("");
  const [composerNotice, setComposerNotice] = useState<string | null>(null);
  const [chosenOptions, setAiOptions] = useState<AiOptions>(DEFAULT_AI_OPTIONS);
  const [aiConfig, setAiConfig] = useState<AiConfig | null>(null);
  const [cliView, setCliView] = useState<CliAgentsView | null>(null);
  const [replyBusyChatIds, setReplyBusyChatIds] = useState<Record<string, boolean>>({});
  const [aiSessions, setAiSessions] = useState<LiveAiSession[]>([]);
  const [activeAiSessionId, setActiveAiSessionId] = useState<string | null>(null);
  const aiSessionSeq = useRef(0);
  const aiSessionsRef = useRef<LiveAiSession[]>([]);
  const chatsRef = useRef<ChatSummaryItem[]>([]);
  const composerRef = useRef<HTMLTextAreaElement>(null);

  useEffect(() => {
    setActiveReport(null);
  }, [activeChatData?.chat.id]);

  useEffect(() => {
    chatCacheRef.current.clear();
  }, [config?.archive_dir]);

  useEffect(() => {
    chatsRef.current = chats;
  }, [chats]);

  useEffect(() => {
    selectedChatIdRef.current = selectedChatId;
  }, [selectedChatId]);

  // Embedded Gemini
  const [geminiRequest, setGeminiRequest] = useState<GeminiPaneRequest>({});
  /** On its start screen only Gemini's input is shown, and the rest is our home page. */
  const [geminiWhole, setGeminiWhole] = useState(false);
  const [geminiPage, setGeminiPage] = useState<{ host: string | null; chatId: string | null }>({
    host: null,
    chatId: null,
  });
  /** The archived chat being continued in Gemini, and whether Gemini no longer has it. */
  const [continuedChat, setContinuedChat] = useState<GetChatResponse | null>(null);
  const [continuedMissing, setContinuedMissing] = useState(false);
  const [geminiNotice, setGeminiNotice] = useState<string | null>(null);
  const [geminiOriginal, setGeminiOriginal] = useState(false);
  const [geminiNav, setGeminiNav] = useState(false);
  const [geminiSaving, setGeminiSaving] = useState(false);

  // Sources
  const [providersSnapshot, setProvidersSnapshot] = useState<ProvidersSnapshot>({
    providers: DEFAULT_PROVIDER_DESCRIPTORS,
    accounts: [],
  });
  const [accounts, setAccounts] = useState<GoogleAccountSummary[]>([]);
  const [accountsHealth, setAccountsHealth] = useState<AccountHealthStatus[]>([]);
  const [autoSync, setAutoSync] = useState<AutoSyncStatus | null>(null);
  const [syncing, setSyncing] = useState(false);
  /** An update of all sources is running; it reports a separate "done" for each of them. */
  const [syncingAll, setSyncingAll] = useState(false);
  const [syncProgress, setSyncProgress] = useState<GeminiSyncProgress | null>(null);
  const [lastSyncAt, setLastSyncAt] = useState(() => window.localStorage.getItem(LAST_SYNC_KEY));
  const [now, setNow] = useState(() => new Date());
  const syncBusy = syncing || syncingAll;

  // ---------- Loading ----------

  const refreshLists = useCallback(async () => {
    try {
      const [chatList, tagList, cfg, projectList] = await Promise.all([
        client.listChats(5000, 0),
        client.listTags(),
        client.getAppConfig(),
        client.listProjects().catch(() => [] as ProjectSummary[]),
      ]);
      setChats(chatList);
      setTags(tagList);
      setConfig(cfg);
      setProjects(
        projectList.sort((a, b) => (b.last_activity_at ?? 0) - (a.last_activity_at ?? 0)),
      );
      setErrorMsg(null);
    } catch (err) {
      setErrorMsg(errorText(err));
    } finally {
      setChatsLoaded(true);
    }
  }, [client]);

  const refreshSources = useCallback(async () => {
    const [accs, snapshot, auto] = await Promise.all([
      client.listGoogleAccounts().catch(() => null),
      client.listProviders().catch(() => null),
      client.getAutoSyncStatus().catch(() => null),
    ]);
    if (accs) setAccounts(accs);
    if (snapshot) setProvidersSnapshot(snapshot);
    if (auto) setAutoSync(auto);
    const health = await client.checkProvidersHealth().catch(() => null);
    if (health) setAccountsHealth(health);
  }, [client]);

  const refreshCliAgents = useCallback(async () => {
    setCliView(await client.getCliAgents());
  }, [client]);

  const cliDefaultsApplied = useRef(false);
  const refreshAiConfig = useCallback(async () => {
    const cfg = await client.getAiConfig();
    setAiConfig(cfg);
    if (!cliDefaultsApplied.current && cfg.cli_agents) {
      cliDefaultsApplied.current = true;
      setAiOptions((prev) => ({
        ...prev,
        cliArchive: cfg.cli_agents?.default_use_archive ?? prev.cliArchive,
        cliAllowWrite:
          (cfg.cli_agents?.default_use_archive ?? prev.cliArchive) &&
          Boolean(cfg.cli_agents?.default_allow_write),
      }));
    }
  }, [client]);

  useEffect(() => {
    refreshAiConfig().catch(() => setAiConfig(null));
  }, [refreshAiConfig]);

  useEffect(() => {
    // Without a server token the agents are off, so there is nothing to offer.
    refreshCliAgents().catch(() => setCliView(null));
  }, [refreshCliAgents]);

  useEffect(() => {
    client
      .getAppConfig()
      .then((cfg) => {
        setConfig(cfg);
        if (!cfg.archive_dir) {
          setChatsLoaded(true);
          setSettingsTab("general");
          return;
        }
        void refreshLists();
        void refreshSources();
      })
      .catch((err) => {
        setChatsLoaded(true);
        setErrorMsg(errorText(err));
      });
  }, [client, refreshLists, refreshSources]);

  useEffect(() => {
    const offs: (() => void)[] = [];
    let disposed = false;
    const keep = (subscription: Promise<() => void>) => {
      subscription
        .then((off) => {
          if (disposed) off();
          else offs.push(off);
        })
        .catch(() => {});
    };

    keep(
      client.onArchiveUpdated((evt) => {
        const cache = chatCacheRef.current;
        for (const id of evt.removed_chat_ids) cache.delete(id);
        for (const id of evt.updated_chat_ids) cache.delete(id);
        for (const id of evt.updated_annotation_chat_ids) cache.delete(id);
        void refreshLists();
        setRefreshSignal((n) => n + 1);
        const curId = selectedChatIdRef.current;
        if (!curId) return;
        if (evt.removed_chat_ids.includes(curId)) {
          setSelectedChatId(null);
          setActiveChatData(null);
        } else if (
          evt.updated_chat_ids.includes(curId) ||
          evt.updated_annotation_chat_ids.includes(curId)
        ) {
          client
            .getChat(curId)
            .then((data) => {
              cacheChat(data.chat.id, data);
              setActiveChatData((prev) => (prev?.chat.id === data.chat.id ? data : prev));
            })
            .catch(() => {});
        }
      }),
    );
    keep(
      client.onSyncProgress((p) => {
        recordSyncProgress(p, "global");
        if (p.provider) {
          recordSyncProgress(p, p.provider);
        }
        setSyncProgress(p);
        setSyncing(!isFinalPhase(p.phase));
        if (!isFinalPhase(p.phase)) return;
        if (p.phase === "done") {
          const at = new Date().toISOString();
          window.localStorage.setItem(LAST_SYNC_KEY, at);
          setLastSyncAt(at);
          setNow(new Date());
        }
        void refreshLists();
        void refreshSources();
      }),
    );
    keep(client.onAuthUpdated(() => void refreshSources()));
    return () => {
      disposed = true;
      offs.forEach((off) => off());
    };
  }, [client, refreshLists, refreshSources, cacheChat]);

  useEffect(() => {
    const id = window.setInterval(() => {
      setNow(new Date());
      client.getAutoSyncStatus().then(setAutoSync).catch(() => {});
    }, 60_000);
    return () => window.clearInterval(id);
  }, [client]);

  // ---------- Window ----------

  useEffect(() => {
    const onAuthRequired = () => setAuthPromptOpen(true);
    window.addEventListener(AUTH_REQUIRED_EVENT, onAuthRequired);
    return () => window.removeEventListener(AUTH_REQUIRED_EVENT, onAuthRequired);
  }, []);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && (e.code === "KeyK" || e.key.toLowerCase() === "k")) {
        e.preventDefault();
        setPalette((p) => (p ? null : { text: "", pick: false }));
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  useEffect(() => {
    document.documentElement.setAttribute("data-theme", theme);
    window.localStorage.setItem("ai-archive-theme", theme);
    void client.setWindowTheme(theme === "light").catch(() => {});
  }, [client, theme]);

  // Новая тема раскрывается кругом от кнопки, если браузер умеет View Transitions
  const changeTheme = (next: ThemeMode, origin: HTMLElement) => {
    if (next === theme) return;
    const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    if (reduced || typeof document.startViewTransition !== "function") {
      setTheme(next);
      return;
    }
    const rect = origin.getBoundingClientRect();
    const root = document.documentElement;
    root.style.setProperty("--reveal-x", `${rect.left + rect.width / 2}px`);
    root.style.setProperty("--reveal-y", `${rect.top + rect.height / 2}px`);
    document.startViewTransition(() => {
      flushSync(() => setTheme(next));
      root.setAttribute("data-theme", next);
    });
  };

  const handleTouchStart = (e: React.TouchEvent<HTMLDivElement>) => {
    const t = e.touches[0];
    if (t) touchStartRef.current = { x: t.clientX, y: t.clientY };
  };

  const handleTouchEnd = (e: React.TouchEvent<HTMLDivElement>) => {
    const start = touchStartRef.current;
    const t = e.changedTouches[0];
    touchStartRef.current = null;
    if (!start || !t || window.innerWidth > 900) return;
    const dx = t.clientX - start.x;
    if (Math.abs(t.clientY - start.y) > 60) return;
    if (dx > 64 && start.x < 48 && !mobileSidebarOpen) setMobileSidebarOpen(true);
    else if (dx < -64 && mobileSidebarOpen) setMobileSidebarOpen(false);
  };

  // ---------- Navigation ----------

  const pruneSavedSessions = useCallback((keepSessionId: string | null = null) => {
    const saved = new Set(chatsRef.current.map((c) => c.chat_id));
    setAiSessions((prev) => {
      const next = prev.filter(
        (s) => s.id === keepSessionId || s.streaming || !s.savedChatId || !saved.has(s.savedChatId),
      );
      aiSessionsRef.current = next;
      return next.length === prev.length ? prev : next;
    });
  }, []);

  const updateAiSession = useCallback(
    (sessionId: string, updater: (session: LiveAiSession) => LiveAiSession) => {
      setAiSessions((prev) => {
        const next = prev.map((s) => (s.id === sessionId ? updater(s) : s));
        aiSessionsRef.current = next;
        return next;
      });
    },
    [],
  );

  const removeAiSession = useCallback((sessionId: string) => {
    setAiSessions((prev) => {
      const next = prev.filter((s) => s.id !== sessionId);
      aiSessionsRef.current = next;
      return next;
    });
    setActiveAiSessionId((cur) => (cur === sessionId ? null : cur));
  }, []);

  const goHome = useCallback(() => {
    openSeq.current += 1;
    setSection("main");
    setSelectedChatId(null);
    setActiveChatData(null);
    setCurrentBranchLeafId(null);
    setBackTo(null);
    setComposerText("");
    setActiveAiSessionId(null);
    pruneSavedSessions(null);
    setEditedProjectId(null);
    setMobileSidebarOpen(false);
  }, [pruneSavedSessions]);

  const openChat = useCallback(
    async (chatId: string, back: BackTarget | null = null) => {
      const live = aiSessionsRef.current.find(
        (s) => s.id === chatId || s.savedChatId === chatId,
      );
      const isPersisted =
        live?.savedChatId != null && chatsRef.current.some((c) => c.chat_id === live.savedChatId);
      if (live && (live.streaming || !isPersisted)) {
        openSeq.current += 1;
        setMobileSidebarOpen(false);
        setSelectedChatId(null);
        setActiveChatData(null);
        setCurrentBranchLeafId(null);
        setBackTo(back);
        setSection("main");
        setEditedProjectId(null);
        setComposerText("");
        setActiveAiSessionId(live.id);
        pruneSavedSessions(live.id);
        setErrorMsg(null);
        return;
      }

      const seq = ++openSeq.current;
      setMobileSidebarOpen(false);
      const targetId = live?.savedChatId ?? chatId;
      const applyOpened = (data: GetChatResponse) => {
        if (live) removeAiSession(live.id);
        setSelectedChatId(targetId);
        setActiveChatData((prev) => {
          if (prev?.chat.id !== targetId) setComposerText("");
          return data;
        });
        setBackTo(back);
        setSection("main");
        setEditedProjectId(null);
        setActiveAiSessionId(null);
        pruneSavedSessions(null);
        setErrorMsg(null);
      };
      const cached = chatCacheRef.current.get(targetId);
      if (cached) {
        // Move to most-recently-used and show instantly with zero IPC wait.
        cacheChat(targetId, cached);
        applyOpened(cached);
        return;
      }
      try {
        const data = await client.getChat(targetId);
        if (seq !== openSeq.current) return;
        cacheChat(targetId, data);
        applyOpened(data);
      } catch (err) {
        if (seq === openSeq.current) setErrorMsg(errorText(err));
      }
    },
    [client, pruneSavedSessions, removeAiSession, cacheChat],
  );

  const openArchive = useCallback(
    (patch: { mode?: ArchiveMode; filter?: ArchiveFilter } = {}) => {
      openSeq.current += 1;
      setSection("archive");
      setEditedProjectId(null);
      if (patch.mode) setArchiveMode(patch.mode);
      if (patch.filter) {
        archiveScroll.current = 0;
        setArchiveFilter(patch.filter);
      }
      setMobileSidebarOpen(false);
    },
    [],
  );

  const goBack = () => {
    if (backTo?.kind === "chat") void openChat(backTo.id);
    else openArchive();
  };

  const backHandlerRef = useRef<() => boolean>(() => false);
  backHandlerRef.current = () => {
    const dispatchEscape = () => {
      const target = document.activeElement instanceof HTMLElement ? document.activeElement : document;
      target.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
    };

    // 1. Floating menus, dropdowns, and media/chat lightboxes.
    if (document.querySelector(".ct-select-list, .ct-menu-popover")) {
      dispatchEscape();
      return true;
    }
    if (document.querySelector(".media-lightbox-backdrop")) {
      dispatchEscape();
      return true;
    }
    const chatLightboxClose = document.querySelector<HTMLButtonElement>(".lightbox-wrap .lightbox-close");
    if (chatLightboxClose) {
      chatLightboxClose.click();
      return true;
    }
    const previewClose = document.querySelector<HTMLButtonElement>(
      '.gem-preview-sheet button[aria-label="Закрыть превью"], .gem-preview-sheet button[aria-label="Close preview"]',
    );
    if (previewClose) {
      previewClose.click();
      return true;
    }

    // 2. Sidebar, dialogs, report viewer, and side panel.
    if (mobileSidebarOpen) {
      setMobileSidebarOpen(false);
      return true;
    }
    if (palette !== null) {
      setPalette(null);
      return true;
    }
    if (settingsTab !== null) {
      setSettingsTab(null);
      return true;
    }
    if (showSources) {
      setShowSources(false);
      return true;
    }
    if (showSynthesis) {
      setShowSynthesis(false);
      return true;
    }
    if (newProjectName !== null) {
      setNewProjectName(null);
      return true;
    }
    if (editedProjectId !== null) {
      setEditedProjectId(null);
      return true;
    }
    if (authPromptOpen) {
      setAuthPromptOpen(false);
      return true;
    }
    if (updatePromptOpen) {
      setUpdatePromptOpen(false);
      return true;
    }
    if (activeReport !== null) {
      setActiveReport(null);
      return true;
    }
    if (document.querySelector(".gem-modal-backdrop")) {
      dispatchEscape();
      return true;
    }
    if (panelOpen) {
      setPanelOpen(false);
      return true;
    }

    // 3. Section and view navigation back toward Home.
    if (section === "gemini") {
      goHome();
      return true;
    }
    if (section === "archive") {
      if (archiveMode !== "list") {
        setArchiveMode("list");
        return true;
      }
      if (
        archiveFilter.provider ||
        archiveFilter.account ||
        archiveFilter.tag ||
        archiveFilter.project ||
        archiveFilter.period !== "all"
      ) {
        archiveScroll.current = 0;
        setArchiveFilter(EMPTY_FILTER);
        return true;
      }
      goHome();
      return true;
    }
    if (activeChatData?.chat) {
      if (backTo) goBack();
      else goHome();
      return true;
    }
    if (activeAiSessionId !== null) {
      goHome();
      return true;
    }
    return false;
  };

  useEffect(() => {
    const win = window as unknown as { __connectomeHandleBack?: () => boolean };
    win.__connectomeHandleBack = () => backHandlerRef.current();
    const onMouseBack = (e: MouseEvent) => {
      if (e.button === 3 && backHandlerRef.current()) {
        e.preventDefault();
      }
    };
    window.addEventListener("mouseup", onMouseBack);
    return () => {
      window.removeEventListener("mouseup", onMouseBack);
      delete win.__connectomeHandleBack;
    };
  }, []);

  const togglePanel = (open: boolean, tab?: ChatPanelTab) => {
    setPanelOpen(open);
    if (tab) setPanelTab(tab);
    window.localStorage.setItem(PANEL_KEY, open ? "1" : "0");
  };

  // ---------- AI ----------

  const notify = useCallback((message: string) => setComposerNotice(message), []);
  useEffect(() => {
    if (!composerNotice) return;
    const id = window.setTimeout(() => setComposerNotice(null), 3500);
    return () => window.clearTimeout(id);
  }, [composerNotice]);

  const choices = useMemo(() => agentChoices(aiConfig, cliView), [aiConfig, cliView]);
  /** A model removed from the settings gives way to the main one. */
  const aiOptions = useMemo<AiOptions>(
    () =>
      choices.some((c) => c.id === chosenOptions.agent)
        ? chosenOptions
        : { ...chosenOptions, agent: defaultAgent(aiConfig), cliModel: "" },
    [choices, chosenOptions, aiConfig],
  );
  const model = modelOf(aiOptions.agent);
  const cliAgent = findCliAgent(aiOptions, cliView);
  const backend: Backend = section === "gemini" ? "gemini" : "connectome";
  /** A CLI agent that still has to be set up cannot answer; the bar above the input says how. */
  const agentReady = () => {
    if (aiOptions.agent === null) {
      notify(t("pickResponder"));
      return false;
    }
    if (!cliAgent || (cliAgent.installed && cliAgent.logged_in)) return true;
    notify(
      cliAgent.installed
        ? t("signInFirst", { label: cliAgent.label })
        : t("installFirst", { label: cliAgent.label }),
    );
    return false;
  };

  const replyInChat = async () => {
    const text = composerText.trim();
    if (!text || !activeChatData || !agentReady()) return;
    const { chat } = activeChatData;
    const targetChatId = chat.id;
    if (replyBusyChatIds[targetChatId]) return;
    const seq = openSeq.current;
    const forked =
      typeof chat.metadata === "object" &&
      chat.metadata !== null &&
      "forked_from" in chat.metadata;
    setReplyBusyChatIds((prev) => ({ ...prev, [targetChatId]: true }));
    notify(t("agentReplying", { label: cliAgent?.label ?? "AI" }));
    try {
      let answeredIn: string;
      let copied = false;
      if (cliAgent) {
        const res = await client.cliAgentChat(
          {
            agent: cliAgent.id,
            message: text,
            model: aiOptions.cliModel || null,
            use_mcp: aiOptions.cliMcp && cliAgent.supports_mcp,
            use_archive: aiOptions.cliArchive,
            allow_write: aiOptions.cliArchive && aiOptions.cliAllowWrite,
            chat_id: chat.id,
            target_node_id: currentBranchLeafId,
          },
          undefined,
          (status) => notify(status),
        );
        if (aiOptions.cliArchive && aiOptions.cliAllowWrite) {
          void refreshLists();
        }
        answeredIn = res.chat_id;
        copied = Boolean(res.forked_from);
      } else if (chat.provider === "connectome" && !forked) {
        const res = await client.aiAgent({
          message: text,
          chat_id: chat.id,
          persist: true,
          model,
          history: Object.values(chat.nodes)
            .filter((n) => n.content_md.trim().length > 0)
            .slice(-12)
            .map((n) => ({
              role: n.role === "assistant" ? "assistant" : "user",
              content: n.content_md,
            })),
        });
        answeredIn = res.saved_chat_id ?? chat.id;
      } else {
        const res = await client.aiContinueChat({
          chat_id: chat.id,
          target_node_id: currentBranchLeafId,
          user_message: text,
          model,
        });
        answeredIn = res.chat_id;
        copied = Boolean(res.forked_from);
      }
      void refreshLists();
      // The user may have moved on while the answer was being written.
      if (seq !== openSeq.current) return;
      await openChat(answeredIn, backTo);
      setComposerText("");
      notify(copied ? t("replySavedInCopy") : t("replyAdded"));
    } catch (err) {
      setErrorMsg(errorText(err));
    } finally {
      setReplyBusyChatIds((prev) => {
        if (!prev[targetChatId]) return prev;
        const next = { ...prev };
        delete next[targetChatId];
        return next;
      });
    }
  };

  /** `fresh` starts a new conversation about the archive instead of continuing the open one. */
  const askArchive = async (question: string, fresh: boolean, onStarted?: () => void) => {
    const text = question.trim();
    if (!text) return;
    if (backend === "gemini") {
      await askGemini(text);
      return;
    }

    const existing = fresh
      ? null
      : (aiSessionsRef.current.find((s) => s.id === activeAiSessionId) ?? null);
    if (!fresh && (!existing || existing.streaming)) return;
    if (!agentReady()) return;

    const nowIso = new Date().toISOString();
    const isBatchTag = !cliAgent && aiOptions.mode === "batch_tag";
    if (isBatchTag && !aiOptions.targetTag.trim()) {
      notify(t("specifyTagInOptions"));
      return;
    }

    const sessionId = existing ? existing.id : `pending_${Date.now()}_${++aiSessionSeq.current}`;
    const turns = existing ? existing.turns : [];
    const sessionChatId = existing ? existing.savedChatId : null;
    const rawProjectId = fresh ? aiOptions.scopeProjectId.trim() : (existing?.projectId ?? "");
    const activeProjectId =
      rawProjectId && (projects.length === 0 || projects.some((p) => p.id === rawProjectId))
        ? rawProjectId
        : null;

    if (fresh) goHome();

    const ensureSession = (next: LiveAiSession) => {
      if (existing) {
        updateAiSession(sessionId, () => next);
      } else {
        setAiSessions((prev) => {
          const updated = [next, ...prev];
          aiSessionsRef.current = updated;
          return updated;
        });
      }
      setActiveAiSessionId(sessionId);
      setComposerText("");
      onStarted?.();
    };

    if (isBatchTag) {
      const tag = aiOptions.targetTag.trim();
      ensureSession({
        id: sessionId,
        savedChatId: sessionChatId,
        projectId: null,
        title: existing?.title ?? deriveDraftTitle(text),
        model: model?.model ?? null,
        updatedAt: nowIso,
        turns: [],
        streaming: true,
        statusText: null,
        batchTag: { topic: text, tag, candidates: [] },
      });
      try {
        const candidates = await client.aiBatchTagPreview({
          topic: text,
          target_tag: tag,
          max_candidates: 50,
          model,
        });
        updateAiSession(sessionId, (s) => ({
          ...s,
          batchTag: { topic: text, tag, candidates },
          streaming: false,
        }));
      } catch (err) {
        setErrorMsg(errorText(err));
        if (turns.length === 0) removeAiSession(sessionId);
        else updateAiSession(sessionId, (s) => ({ ...s, batchTag: null, streaming: false }));
      }
      return;
    }

    const scope: AskScope =
      activeProjectId || aiOptions.scopeTag
        ? {
            type: "filtered",
            project_id: activeProjectId,
            tags: aiOptions.scopeTag ? [aiOptions.scopeTag] : [],
          }
        : { type: "all" };
    const history = turns.map((t) => ({ role: t.role, content: t.content }));
    const answerId = `a_${Date.now()}_${aiSessionSeq.current}`;
    const updateAnswer = (change: (turn: AiSessionTurn) => AiSessionTurn) => {
      updateAiSession(sessionId, (s) => ({
        ...s,
        turns: s.turns.map((t) => (t.id === answerId ? change(t) : t)),
      }));
    };
    const onDelta = (delta: string) =>
      updateAnswer((t) => ({ ...t, content: t.content + delta }));

    ensureSession({
      id: sessionId,
      savedChatId: sessionChatId,
      projectId: activeProjectId,
      title: existing?.title ?? deriveDraftTitle(text),
      model: cliAgent ? cliAgent.label : (model?.model ?? null),
      updatedAt: nowIso,
      turns: [
        ...turns,
        { id: `u_${Date.now()}_${aiSessionSeq.current}`, role: "user", content: text },
        { id: answerId, role: "assistant", content: "" },
      ],
      streaming: true,
      statusText: cliAgent ? t("agentReplying", { label: cliAgent.label }) : null,
      batchTag: null,
    });

    try {
      let savedChatId: string | null | undefined;
      if (cliAgent) {
        const res = await client.cliAgentChat(
          {
            agent: cliAgent.id,
            message: text,
            model: aiOptions.cliModel || null,
            use_mcp: aiOptions.cliMcp && cliAgent.supports_mcp,
            use_archive: aiOptions.cliArchive || Boolean(activeProjectId),
            allow_write: aiOptions.cliArchive && aiOptions.cliAllowWrite,
            chat_id: sessionChatId,
            project_id: activeProjectId,
          },
          onDelta,
          (status) => updateAiSession(sessionId, (s) => ({ ...s, statusText: status })),
        );
        const meta = res.metadata ?? null;
        const toolCalls = Array.isArray(meta?.tool_calls)
          ? (meta.tool_calls as AiSessionTurn["toolCalls"])
          : undefined;
        const usage =
          meta?.usage && typeof meta.usage === "object"
            ? (meta.usage as AiSessionTurn["usage"])
            : null;
        const durationSecs =
          typeof meta?.duration_seconds === "number" ? meta.duration_seconds : null;
        const thinkingElapsedSecs =
          typeof meta?.thinking_elapsed_secs === "number" ? meta.thinking_elapsed_secs : null;
        updateAnswer((t) => ({
          ...t,
          content: res.assistant_content,
          model: res.model,
          thinking: res.thinking ?? null,
          thinkingElapsedSecs,
          toolCalls,
          usage,
          durationSecs,
        }));
        if (aiOptions.cliArchive && aiOptions.cliAllowWrite) {
          void refreshLists();
        }
        savedChatId = res.chat_id;
      } else if (aiOptions.mode === "auto") {
        const res = await client.aiAgent(
          {
            message: text,
            chat_id: sessionChatId,
            persist: true,
            scope,
            history,
            only_user_messages: aiOptions.onlyUser,
            model,
          },
          onDelta,
          (status) => updateAiSession(sessionId, (s) => ({ ...s, statusText: status })),
        );
        updateAiSession(sessionId, (s) => ({
          ...s,
          turns: s.turns.map((t) =>
            t.id === answerId
              ? { ...t, content: res.answer, citations: res.citations, model: res.model }
              : t,
          ),
          batchTag:
            res.kind === "batch_tag_preview" && res.batch_tag_name
              ? {
                  topic: res.batch_tag_topic ?? text,
                  tag: res.batch_tag_name,
                  candidates: res.batch_tag_candidates,
                }
              : s.batchTag,
        }));
        savedChatId = res.saved_chat_id;
      } else {
        const res =
          aiOptions.mode === "rag"
            ? await client.aiAsk(
                {
                  question: text,
                  chat_id: sessionChatId,
                  persist: true,
                  scope,
                  history,
                  only_user_messages: aiOptions.onlyUser,
                  max_context_chats: 10,
                  model,
                },
                onDelta,
              )
            : await client.aiSynthesize(
                {
                  prompt: text,
                  chat_id: sessionChatId,
                  persist: true,
                  scope,
                  max_chats: 40,
                  model,
                },
                onDelta,
              );
        updateAnswer((t) => ({
          ...t,
          content: res.answer,
          citations: res.citations,
          model: res.model,
        }));
        savedChatId = res.saved_chat_id;
      }
      updateAiSession(sessionId, (s) => ({
        ...s,
        savedChatId: savedChatId ?? s.savedChatId,
        streaming: false,
        statusText: null,
      }));
      void refreshLists();
    } catch (err) {
      updateAiSession(sessionId, (s) => ({
        ...s,
        turns: s.turns.map((tItem) =>
          tItem.id === answerId
            ? { ...tItem, content: tCore("failedToGetReply", { error: errorText(err) }) }
            : tItem,
        ),
        streaming: false,
        statusText: null,
      }));
    }
  };

  // ---------- Gemini ----------

  useEffect(() => {
    void client.geminiSetView(geminiOriginal, geminiNav).catch(() => {});
  }, [client, geminiOriginal, geminiNav]);

  useEffect(() => {
    if (!geminiNotice) return;
    const id = window.setTimeout(() => setGeminiNotice(null), 6000);
    return () => window.clearTimeout(id);
  }, [geminiNotice]);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    client
      .onGeminiPaneEvent((evt) => {
        if (evt.kind === "state") {
          setGeminiPage({ host: evt.host, chatId: evt.chat_id });
        } else if (evt.kind === "layout") {
          setGeminiWhole(evt.whole);
        } else if (evt.kind === "chat_missing") {
          setContinuedMissing(true);
        } else if (evt.kind === "sign_in_needed") {
          setGeminiNotice(tCore("signInGoogleToOpen"));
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
    setGeminiPage({ host: null, chatId: request.externalId ?? null });
    setGeminiWhole(false);
    setGeminiRequest(request);
    setSection("gemini");
  };

  /** Shown over Gemini in the desktop app and next to the input in a browser. */
  const tellCopied = (message: string) => {
    if (client.hasGeminiPane) setGeminiNotice(message);
    else notify(message);
  };

  /** The page is Google's and is never typed into, so a question goes there on the clipboard. */
  const askGemini = async (question: string) => {
    try {
      if (question) {
        await navigator.clipboard.writeText(question);
        tellCopied(t("questionCopied"));
      }
      showGemini({ newChat: true });
    } catch (err) {
      setErrorMsg(errorText(err));
    }
  };

  const copyContext = async (chat: ChatDocument, question = "") => {
    await navigator.clipboard.writeText([chatAsContext(chat), question].filter(Boolean).join("\n"));
    tellCopied(t("contextCopied"));
  };

  const newGeminiChatWithContext = async (chat: ChatDocument, question = "") => {
    try {
      await copyContext(chat, question);
      showGemini({ newChat: true });
    } catch (err) {
      setErrorMsg(errorText(err));
    }
  };

  /** Opens the same chat in Gemini. Text already typed here goes along on the clipboard. */
  const continueInGemini = async (chat: ChatDocument) => {
    const draft = composerText.trim();
    try {
      if (draft) {
        await navigator.clipboard.writeText(draft);
        setComposerText("");
        tellCopied(t("textCopied"));
      }
      showGemini({
        externalId: geminiChatId(chat),
        accountId: extractChatMetadataAccount(chat.metadata).account_id,
      });
      setContinuedChat(activeChatData);
    } catch (err) {
      setErrorMsg(errorText(err));
    }
  };

  const copyContextById = async (chatId: string) => {
    try {
      await copyContext((await client.getChat(chatId)).chat);
    } catch (err) {
      setErrorMsg(errorText(err));
    }
  };

  const saveGeminiChat = async (thenShowGraph: boolean) => {
    setGeminiSaving(true);
    setGeminiNotice(t("saving"));
    try {
      const saved = await client.geminiSave();
      setGeminiNotice(saved.changed ? t("savedToArchive") : t("archiveAlreadyFresh"));
      if (thenShowGraph) {
        await openChat(saved.chat_id);
        openArchive({ mode: "graph", filter: EMPTY_FILTER });
      }
    } catch (err) {
      setGeminiNotice(null);
      setErrorMsg(errorText(err));
    } finally {
      setGeminiSaving(false);
    }
  };

  // ---------- Sources ----------

  const cancelSync = () => {
    // All syncs share one cancellation flag, whichever source is running.
    client.cancelGeminiSync().catch((err) => setErrorMsg(errorText(err)));
  };

  const syncAll = async () => {
    if (!config?.archive_dir) {
      setSettingsTab("general");
      return;
    }
    if (syncBusy) {
      cancelSync();
      return;
    }
    if (providersSnapshot.accounts.length === 0) {
      setShowSources(true);
      return;
    }
    setErrorMsg(null);
    clearSyncTimer("global");
    setSyncProgress(null);
    setSyncingAll(true);
    try {
      await client.triggerAutoSyncNow();
    } catch (err) {
      setSyncingAll(false);
      setErrorMsg(errorText(err));
    }
  };

  useEffect(() => {
    if (!syncingAll) return;
    const id = window.setInterval(async () => {
      const status = await client.getAutoSyncStatus().catch(() => null);
      if (!status) return;
      setAutoSync(status);
      if (status.running) return;
      setSyncingAll(false);
      setSyncing(false);
      setNow(new Date());
      if (status.last_result?.startsWith("Ошибка")) setErrorMsg(status.last_result);
      else void refreshLists();
    }, 1500);
    return () => window.clearInterval(id);
  }, [client, refreshLists, syncingAll]);

  const syncFinished = syncProgress !== null && !syncBusy;
  useEffect(() => {
    if (!syncFinished || syncProgress?.phase === "error") return;
    const id = window.setTimeout(() => setSyncProgress(null), 6000);
    return () => window.clearTimeout(id);
  }, [syncFinished, syncProgress]);

  const sourceStatus = useMemo((): SourceStatus => {
    if (!config?.archive_dir) return { tone: "off", text: tCore("selectArchiveFolder") };
    if (syncBusy) {
      const p = syncProgress;
      if (p && p.total > 0 && !isFinalPhase(p.phase)) {
        return {
          tone: "busy",
          text: tCore("syncProgress", { current: p.current, total: p.total }),
          hint: p.chat_title ?? undefined,
          progress: Math.min(1, p.current / p.total),
        };
      }
      return { tone: "busy", text: tCore("searchingNewChats") };
    }
    const label = (id: string) => getProviderLabel(id, providersSnapshot.providers);
    const signIn = accountsHealth.find((h) => h.status === "expired" || h.status === "captcha");
    if (signIn) {
      return {
        tone: "warn",
        text: tCore("signInNeeded", { provider: label(signIn.provider) }),
        hint: signIn.message,
      };
    }
    if (autoSync?.paused_reason) {
      return { tone: "warn", text: tCore("syncPaused"), hint: autoSync.paused_reason };
    }
    const failed = accountsHealth.find((h) => h.status === "error");
    if (failed) {
      return {
        tone: "warn",
        text: tCore("checkProvider", { provider: label(failed.provider) }),
        hint: failed.message,
      };
    }
    if (providersSnapshot.accounts.length === 0) {
      return { tone: "off", text: tCore("connectService") };
    }
    const last = [autoSync?.last_run_at, lastSyncAt]
      .filter((t): t is string => Boolean(t))
      .sort((a, b) => Date.parse(b) - Date.parse(a))[0];
    return {
      tone: "ok",
      text: last
        ? tCore("updatedAgo", { ago: formatAgo(last, now) })
        : tCore("servicesConnected"),
      hint: autoSync?.last_result ?? undefined,
    };
  }, [
    config,
    syncBusy,
    syncProgress,
    accountsHealth,
    autoSync,
    providersSnapshot,
    lastSyncAt,
    now,
    locale,
  ]);

  // ---------- Projects and annotations ----------

  const handleProjectsChanged = useCallback(() => {
    void refreshLists();
    setRefreshSignal((n) => n + 1);
  }, [refreshLists]);

  const createProject = async () => {
    const name = newProjectName?.trim();
    if (!name) return;
    try {
      const created = await client.createProject({ name, status: "active", is_manual: true });
      setNewProjectName(null);
      await refreshLists();
      openArchive({ mode: "list", filter: { ...EMPTY_FILTER, project: created.id } });
      setEditedProjectId(created.id);
    } catch (err) {
      setErrorMsg(errorText(err));
    }
  };

  // The open project may be deleted or merged, here or on another device.
  useEffect(() => {
    if (archiveFilter.project && !projects.some((p) => p.id === archiveFilter.project)) {
      setArchiveFilter((f) => ({ ...f, project: "" }));
    }
  }, [archiveFilter.project, projects]);

  const handleAnnotationSaved = useCallback(
    (ann: ChatAnnotation) => {
      // The last edit of a chat may be saved after another one is opened.
      const cached = chatCacheRef.current.get(ann.chat_id);
      if (cached) cacheChat(ann.chat_id, { ...cached, annotation: ann });
      setActiveChatData((prev) =>
        prev?.chat.id === ann.chat_id ? { ...prev, annotation: ann } : prev,
      );
      void refreshLists();
    },
    [refreshLists, cacheChat],
  );

  const handleFixtureImported = useCallback(
    (doc: ChatDocument) => {
      setSettingsTab(null);
      void refreshLists();
      void openChat(doc.id);
    },
    [openChat, refreshLists],
  );

  const exportChat = async (format: "md" | "md-zip" | "html") => {
    if (!activeChatData) return;
    try {
      await client.downloadChatExport(
        activeChatData.chat.id,
        format,
        exportThinking,
        exportImages,
      );
    } catch (err) {
      setErrorMsg(errorText(err));
    }
  };

  /** Moves what is open to the other backend, from the switch in the input. */
  const switchBackend = async (next: Backend) => {
    if (next === "gemini") {
      const draft = composerText.trim();
      if (chat) {
        await (geminiChatId(chat) ? continueInGemini(chat) : newGeminiChatWithContext(chat, draft));
      } else if (activeAiSession?.savedChatId) {
        try {
          await newGeminiChatWithContext((await client.getChat(activeAiSession.savedChatId)).chat, draft);
        } catch (err) {
          setErrorMsg(errorText(err));
        }
      } else {
        await askGemini(draft);
      }
      return;
    }
    if (!geminiPage.chatId || geminiSignInHost) {
      goHome();
      return;
    }
    const seq = openSeq.current;
    setGeminiSaving(true);
    setGeminiNotice(t("saving"));
    try {
      const saved = await client.geminiSave();
      if (seq === openSeq.current) await openChat(saved.chat_id);
    } catch (err) {
      if (seq !== openSeq.current) return;
      const reason = errorText(err);
      if (geminiCopy) {
        await openChat(geminiCopy.chat_id);
        setErrorMsg(t("openedOldCopy", { reason }));
      } else {
        goHome();
        setErrorMsg(t("geminiNotArchived", { reason }));
      }
    } finally {
      setGeminiSaving(false);
      setGeminiNotice(null);
    }
  };

  // ---------- Derived state ----------

  const chat = section === "main" ? (activeChatData?.chat ?? null) : null;
  const activeAiSession = useMemo(
    () => (activeAiSessionId ? (aiSessions.find((s) => s.id === activeAiSessionId) ?? null) : null),
    [aiSessions, activeAiSessionId],
  );
  const inAiSession = section === "main" && !chat && activeAiSession !== null;
  const isHome = section === "main" && !chat && !inAiSession;
  const replyBusy = chat ? Boolean(replyBusyChatIds[chat.id]) : false;

  const savedChatIdSet = useMemo(() => new Set(chats.map((c) => c.chat_id)), [chats]);
  const sidebarChats = useMemo(() => {
    const pending: ChatSummaryItem[] = aiSessions
      .filter((s) => !s.savedChatId || !savedChatIdSet.has(s.savedChatId))
      .map((s) => ({
        chat_id: s.id,
        external_id: s.id,
        provider: "connectome",
        title: s.title,
        custom_title: null,
        model: s.model,
        updated_at: s.updatedAt,
        message_count: s.turns.filter((t) => t.content.trim().length > 0).length,
        attachment_count: 0,
        widget_count: 0,
        is_pinned: false,
        tags: [],
      }));
    return pending.length > 0 ? [...pending, ...chats] : chats;
  }, [aiSessions, chats, savedChatIdSet]);

  const busyChatIds = useMemo(() => {
    const ids = new Set<string>();
    for (const s of aiSessions) {
      if (!s.streaming) continue;
      ids.add(s.savedChatId && savedChatIdSet.has(s.savedChatId) ? s.savedChatId : s.id);
    }
    for (const [id, busy] of Object.entries(replyBusyChatIds)) {
      if (busy) ids.add(id);
    }
    return ids;
  }, [aiSessions, savedChatIdSet, replyBusyChatIds]);

  const activeSidebarChatId = chat
    ? chat.id
    : activeAiSession
      ? activeAiSession.savedChatId && savedChatIdSet.has(activeAiSession.savedChatId)
        ? activeAiSession.savedChatId
        : activeAiSession.id
      : null;
  const activeSummary = chats.find((c) => c.chat_id === chat?.id) ?? null;
  const isPinned = activeSummary?.is_pinned ?? false;
  const annotation = activeChatData?.annotation ?? null;
  const annotationCount = annotation
    ? annotation.tags.length +
      annotation.manual_links.length +
      (annotation.notes_md.trim() ? 1 : 0)
    : 0;

  const accountCatalog = useMemo(() => buildAccountCatalog(accounts, chats), [accounts, chats]);
  const providers = useMemo(() => [...new Set(chats.map((c) => c.provider))], [chats]);

  const chatSubtitle = useMemo(() => {
    if (!chat) return null;
    const meta = extractChatMetadataAccount(chat.metadata);
    return [
      chat.model ?? getProviderLabel(chat.provider),
      resolveChatAccountLabel(
        accounts,
        chat.provider,
        meta.account_id ?? activeSummary?.account_id,
        meta.account_label ?? activeSummary?.account_label,
      ),
    ]
      .filter(Boolean)
      .join(" · ");
  }, [accounts, activeSummary, chat]);

  const geminiSignInHost =
    section === "gemini" && geminiPage.host !== null && geminiPage.host !== "gemini.google.com"
      ? geminiPage.host
      : null;
  const geminiCopy = section === "gemini" ? archivedGeminiChat(chats, geminiPage.chatId) : null;
  /** Without our look there is no input of Google's to put our bottom row under. */
  const geminiRowOnly = geminiSignInHost !== null || geminiOriginal;

  /** The chat to show: in Gemini, its archived copy lies under the page until that is ready. */
  const continuedHere =
    section === "gemini" &&
    !geminiSignInHost &&
    continuedChat !== null &&
    geminiPage.chatId === geminiChatId(continuedChat.chat);
  const shownChat = section === "gemini" ? (continuedHere ? continuedChat : null) : activeChatData;

  const title =
    section === "archive"
      ? t("archive")
      : section === "gemini"
        ? geminiPage.chatId && !geminiSignInHost
          ? (geminiCopy?.custom_title ?? geminiCopy?.title ?? t("newChat"))
          : ""
        : chat
          ? (annotation?.custom_title ?? chat.title)
          : activeAiSession
            ? activeAiSession.title
            : "";

  const subtitle =
    section === "gemini"
      ? [
          "Gemini",
          geminiCopy &&
            resolveChatAccountLabel(
              accounts,
              "gemini",
              geminiCopy.account_id,
              geminiCopy.account_label,
            ),
        ]
          .filter(Boolean)
          .join(" · ")
      : chatSubtitle;

  const dock = {
    client,
    backend,
    onBackendChange: (next: Backend) => void switchBackend(next),
    switching: geminiSaving,
    options: aiOptions,
    onOptionsChange: setAiOptions,
    choices,
    onAddModel: () => setSettingsTab("ai"),
    cliView,
    onRefreshCli: refreshCliAgents,
    tags,
    projects,
    notice: composerNotice,
    onNotice: notify,
  };

  const covered =
    palette !== null ||
    settingsTab !== null ||
    showSources ||
    showSynthesis ||
    newProjectName !== null ||
    editedProjectId !== null ||
    authPromptOpen ||
    updatePromptOpen ||
    mobileSidebarOpen;

  const changeBrainMusicPulse = (enabled: boolean) => {
    setBrainMusicPulse(enabled);
    try {
      window.localStorage.setItem("ai-archive-brain-music-pulse", enabled ? "true" : "false");
    } catch {
      // ignore storage errors
    }
  };

  const home = (
    <HomePage
      theme={theme}
      client={client}
      musicPulse={brainMusicPulse}
      localChatsCount={config?.total_chats ?? 0}
      messagesCount={config?.total_messages ?? 0}
      isSyncing={syncBusy}
      paused={covered}
      waiting={!chatsLoaded && chats.length === 0}
      chats={chats}
      tags={tags}
      onSync={() => void syncAll()}
      onSelectChat={(id) => void openChat(id)}
      onSelectTag={(tag) => openArchive({ mode: "list", filter: { ...EMPTY_FILTER, tag } })}
    />
  );

  return (
    <div className="gem-shell" onTouchStart={handleTouchStart} onTouchEnd={handleTouchEnd}>
      {mobileSidebarOpen && (
        <div className="gem-scrim" onClick={() => setMobileSidebarOpen(false)} />
      )}

      <Sidebar
        section={section === "archive" ? "archive" : activeSidebarChatId ? "chat" : "home"}
        collapsed={sidebarCollapsed && !mobileSidebarOpen}
        mobileOpen={mobileSidebarOpen}
        chats={sidebarChats}
        projects={projects}
        selectedChatId={activeSidebarChatId}
        busyChatIds={busyChatIds}
        selectedProjectId={archiveFilter.project || null}
        status={sourceStatus}
        onToggleCollapsed={() => {
          if (window.innerWidth <= 900) setMobileSidebarOpen(false);
          else setSidebarCollapsed((c) => !c);
        }}
        onSearch={() => {
          setMobileSidebarOpen(false);
          setPalette({ text: "", pick: false });
        }}
        onHome={goHome}
        onArchive={() =>
          // From an open project this leads to the whole archive.
          openArchive(archiveFilter.project ? { filter: EMPTY_FILTER } : {})
        }
        onOpenChat={(id) => void openChat(id)}
        onOpenProject={(id) => openArchive({ filter: { ...EMPTY_FILTER, project: id } })}
        onCreateProject={() => setNewProjectName("")}
        onSortIntoProjects={() => setShowSynthesis(true)}
        onSync={() => void syncAll()}
        onOpenSources={() =>
          config?.archive_dir ? setShowSources(true) : setSettingsTab("general")
        }
        onOpenSettings={() => setSettingsTab("general")}
        onMenuOpenChange={trackMenu}
      />

      <div className="gem-main-shell">
        <header className={`gem-topbar ${isHome || section === "gemini" ? "gem-topbar-overlay" : ""}`}>
          <div className="gem-topbar-left">
            <button
              type="button"
              className="gem-icon-btn mobile-only"
              onClick={() => setMobileSidebarOpen(true)}
              title={t("openMenu")}
            >
              <MenuIcon size={20} />
            </button>
            {chat && backTo && (
              <button
                type="button"
                className="gem-icon-btn"
                onClick={goBack}
                title={backTo.kind === "archive" ? t("backToArchive") : t("backToPrevChat")}
              >
                <ArrowLeft size={18} />
              </button>
            )}
            {title && (
              <h1 className="ct-topbar-title">
                <span title={title}>{title}</span>
                {subtitle && <small>{subtitle}</small>}
              </h1>
            )}
            {geminiSignInHost && (
              <span className="gem-topbar-notice" title={t("pageUrl")}>
                {geminiSignInHost}
              </span>
            )}
            {section === "gemini" && geminiNotice && (
              <span className="gem-topbar-notice" role="status">
                {geminiNotice}
              </span>
            )}
          </div>

          <div className="gem-topbar-right">
            {section === "archive" && (
              <ArchiveModeSwitch
                mode={archiveMode}
                onChange={(mode) => {
                  if (mode !== archiveMode) archiveScroll.current = 0;
                  setArchiveMode(mode);
                }}
              />
            )}
            {section !== "archive" && (
              <button
                type="button"
                className="gem-icon-btn mobile-only"
                onClick={() => setPalette({ text: "", pick: false })}
                title={t("searchOrAsk")}
              >
                <Search size={18} />
              </button>
            )}

            {section === "gemini" && (
              <>
                <button
                  type="button"
                  className="btn-secondary"
                  disabled={!geminiPage.chatId || geminiSaving}
                  onClick={() => void saveGeminiChat(false)}
                  title={t("saveChatToArchive")}
                >
                  <Save size={15} />
                  <span className="hide-sm">{t("save")}</span>
                </button>
                <button
                  type="button"
                  className="gem-icon-btn"
                  onClick={() => showGemini({ newChat: true })}
                  title={t("newGeminiChat")}
                >
                  <SquarePen size={18} />
                </button>
                <Menu
                  trigger={<MoreHorizontal size={18} />}
                  title={t("more")}
                  onOpenChange={trackMenu}
                >
                  {(close) => (
                    <>
                      <MenuItem
                        icon={<Quote size={16} />}
                        label={t("contextFromArchive")}
                        hint={t("contextFromArchiveHint")}
                        onClick={() => {
                          close();
                          setPalette({ text: "", pick: true });
                        }}
                      />
                      <MenuItem
                        icon={<Network size={16} />}
                        label={t("saveAndShowInGraph")}
                        disabled={!geminiPage.chatId || geminiSaving}
                        onClick={() => {
                          close();
                          void saveGeminiChat(true);
                        }}
                      />
                      <div className="ct-menu-sep" />
                      <MenuItem
                        icon={<PanelLeft size={16} />}
                        label={t("geminiChatsList")}
                        checked={geminiNav}
                        onClick={() => {
                          close();
                          setGeminiNav((v) => !v);
                        }}
                      />
                      <MenuItem
                        icon={<Palette size={16} />}
                        label={t("geminiOriginalView")}
                        checked={geminiOriginal}
                        onClick={() => {
                          close();
                          setGeminiOriginal((v) => !v);
                        }}
                      />
                    </>
                  )}
                </Menu>
              </>
            )}

            {chat && (
              <>
                <Menu trigger={<MoreHorizontal size={18} />} title={t("more")}>
                  {(close) => (
                    <>
                      <MenuItem
                        icon={isPinned ? <PinOff size={16} /> : <Pin size={16} />}
                        label={isPinned ? t("unpin") : t("pin")}
                        onClick={() => {
                          close();
                          client
                            .togglePinChat(chat.id, !isPinned)
                            .then(refreshLists)
                            .catch((err) => setErrorMsg(errorText(err)));
                        }}
                      />
                      <MenuItem
                        icon={<Quote size={16} />}
                        label={t("continueInNewGeminiChat")}
                        hint={t("continueInNewGeminiChatHint")}
                        onClick={() => {
                          close();
                          void newGeminiChatWithContext(chat);
                        }}
                      />
                      <div className="ct-menu-sep" />
                      <div className="ct-menu-label">{t("download")}</div>
                      {(
                        [
                          ["md", "Markdown", undefined],
                          ["md-zip", t("markdownWithMedia"), t("markdownWithMediaHint")],
                          ["html", t("webPage"), undefined],
                        ] as const
                      ).map(([format, label, hint]) => (
                        <MenuItem
                          key={format}
                          icon={<Download size={16} />}
                          label={label}
                          hint={hint}
                          onClick={() => {
                            close();
                            void exportChat(format);
                          }}
                        />
                      ))}
                      <label className="checkbox-inline ct-menu-check">
                        <input
                          type="checkbox"
                          checked={exportThinking}
                          onChange={(e) => setExportThinking(e.target.checked)}
                        />
                        <span>{t("includeThinking")}</span>
                      </label>
                      <label className="checkbox-inline ct-menu-check">
                        <input
                          type="checkbox"
                          checked={exportImages}
                          onChange={(e) => setExportImages(e.target.checked)}
                        />
                        <span>{t("includeImages")}</span>
                      </label>
                    </>
                  )}
                </Menu>
                <button
                  type="button"
                  className={`gem-icon-btn ${panelOpen ? "active" : ""}`}
                  onClick={() => togglePanel(!panelOpen)}
                  aria-pressed={panelOpen}
                  title={t("notesLinksDetails")}
                >
                  <PanelRight size={18} />
                  {annotationCount > 0 && !panelOpen && (
                    <span className="gem-dot-badge">{annotationCount}</span>
                  )}
                </button>
              </>
            )}
          </div>
        </header>

        {errorMsg && (
          <div className="gem-error-toast" role="alert">
            <span>{errorMsg}</span>
            <button
              type="button"
              className="gem-icon-btn-xs"
              onClick={() => setErrorMsg(null)}
              title={t("hide")}
            >
              <X size={14} />
            </button>
          </div>
        )}

        {section === "gemini" && continuedMissing && continuedChat && (
          <div className="gem-inline-notice" role="status">
            <span>
              {t("chatMissingInGemini", { title: continuedChat.chat.title })}
            </span>
            <button
              type="button"
              className="btn-secondary"
              onClick={() => void openChat(continuedChat.chat.id)}
            >
              {t("openCopy")}
            </button>
            <button
              type="button"
              className="btn-primary"
              onClick={() => void newGeminiChatWithContext(continuedChat.chat)}
            >
              {t("newChatWithContext")}
            </button>
          </div>
        )}

        {syncFinished && !showSources && (
          <div className="gem-sync-toast">
            <SyncProgressPanel
              compact
              scope="global"
              progress={syncProgress}
              syncing={false}
              onDismiss={() => {
                clearSyncTimer("global");
                setSyncProgress(null);
              }}
              onOpenSettings={() => setShowSources(true)}
            />
          </div>
        )}

        <main className="gem-workspace">
          {/* Stays mounted under Gemini, so choosing it changes nothing until its page is ready. */}
          {(isHome || (section === "gemini" && !geminiPage.chatId && !geminiSignInHost && !geminiWhole)) &&
            home}
          {(isHome || section === "gemini") && (
            <HomeBar
              {...dock}
              rowOnly={section === "gemini" && geminiRowOnly}
              onOpen={(text) => setPalette({ text, pick: false })}
              onAsk={(text, onStarted) => void askArchive(text, true, onStarted)}
            />
          )}
          {section === "gemini" && (
            <GeminiPane
              client={client}
              request={geminiRequest}
              rowOnly={geminiRowOnly}
              light={theme === "light"}
              covered={covered}
              openMenus={openMenus}
              onError={setErrorMsg}
            />
          )}
          {section === "archive" ? (
            <ArchiveView
              client={client}
              theme={theme}
              mode={archiveMode}
              filter={archiveFilter}
              onFilterChange={setArchiveFilter}
              chats={chats}
              tags={tags}
              projects={projects}
              accounts={accounts}
              accountCatalog={accountCatalog}
              selectedChatId={selectedChatId}
              refreshSignal={refreshSignal}
              scrollMemo={archiveScroll}
              onSelectChat={(id) => void openChat(id, { kind: "archive" })}
              onEditProject={setEditedProjectId}
              onProjectsChanged={handleProjectsChanged}
              onOpenSources={() => setShowSources(true)}
            />
          ) : shownChat ? (
            <div className={`ct-chat ${continuedHere ? "ct-under-gemini" : ""}`}>
              <div className="ct-chat-main">
                <ChatView
                  key={shownChat.chat.id}
                  chat={shownChat.chat}
                  widgetUrls={shownChat.widget_urls}
                  client={client}
                  onActiveLeafChange={setCurrentBranchLeafId}
                  onOpenChat={(id) => void openChat(id, { kind: "chat", id: shownChat.chat.id })}
                  onBatchTagApplied={() => void refreshLists()}
                  onMenuOpenChange={trackMenu}
                  activeReportId={
                    activeReport
                      ? activeReport.kind === "report"
                        ? activeReport.report.id
                        : activeReport.card.id
                      : null
                  }
                  onToggleReport={setActiveReport}
                />
                {chat && (
                  <Composer
                    {...dock}
                    inChat
                    inputRef={composerRef}
                    value={composerText}
                    onValueChange={setComposerText}
                    busy={replyBusy}
                    placeholder={
                      cliAgent
                        ? t("messageForAgent", { label: cliAgent.label })
                        : chat.provider === "connectome"
                          ? t("continueConversation")
                          : t("continueInCopy")
                    }
                    onSubmit={() => void replyInChat()}
                  />
                )}
              </div>
              {activeReport && activeReport.kind === "report" && (
                <GeminiDeepResearchPanel
                  report={activeReport.report}
                  widgets={activeReport.widgets}
                  widgetUrls={shownChat.widget_urls}
                  client={client}
                  sourceUrl={shownChat.chat.source_url}
                  chatId={shownChat.chat.id}
                  onReharvested={() => {
                    const targetId = shownChat.chat.id;
                    chatCacheRef.current.delete(targetId);
                    void client.getChat(targetId).then((res) => {
                      cacheChat(res.chat.id, res);
                      setActiveChatData(res);
                      setActiveReport((prev) =>
                        prev && prev.kind === "report"
                          ? {
                              ...prev,
                              widgets: Object.values(res.chat.nodes).flatMap((n) => n.widgets),
                            }
                          : prev,
                      );
                    });
                  }}
                  hasAudioOverview={Object.values(shownChat.chat.nodes).some((n) => {
                    const meta = n.metadata as Record<string, unknown> | null | undefined;
                    const aos = meta?.audio_overviews;
                    return Array.isArray(aos) && aos.length > 0;
                  })}
                  onScrollToAudio={() => {
                    document
                      .querySelector(".gem-audio-card")
                      ?.scrollIntoView({ behavior: "smooth", block: "center" });
                  }}
                  onOpenFirstCanvas={(() => {
                    const firstW = Object.values(shownChat.chat.nodes)
                      .flatMap((n) => n.widgets)
                      .find((w) => !w.id.startsWith("visual_element_"));
                    if (!firstW) return undefined;
                    return () =>
                      setActiveReport({
                        kind: "widget",
                        card: {
                          id: firstW.id,
                          title: firstW.title ?? t("webPage"),
                          kind: "code",
                          widget_id: firstW.id,
                        },
                        widget: firstW,
                      });
                  })()}
                  onClose={() => setActiveReport(null)}
                  onMenuOpenChange={trackMenu}
                />
              )}
              {activeReport && activeReport.kind === "widget" && (
                <GeminiWidgetSidePanel
                  title={activeReport.card.title}
                  kind={activeReport.card.kind}
                  widget={activeReport.widget}
                  widgetUrl={shownChat.widget_urls[activeReport.widget.sha256]}
                  client={client}
                  chatId={shownChat.chat.id}
                  sourceUrl={shownChat.chat.source_url}
                  onMenuOpenChange={trackMenu}
                  onReharvested={() => {
                    const targetId = shownChat.chat.id;
                    const widgetId = activeReport.widget.id;
                    chatCacheRef.current.delete(targetId);
                    void client.getChat(targetId).then((res) => {
                      cacheChat(res.chat.id, res);
                      setActiveChatData(res);
                      const updated = Object.values(res.chat.nodes)
                        .flatMap((n) => n.widgets)
                        .find((w) => w.id === widgetId);
                      if (updated) {
                        setActiveReport((prev) =>
                          prev && prev.kind === "widget"
                            ? { ...prev, widget: updated }
                            : prev,
                        );
                      }
                    });
                  }}
                  onClose={() => setActiveReport(null)}
                />
              )}
              {chat && panelOpen && !activeReport && (
                <ChatPanel
                  key={chat.id}
                  chat={chat}
                  annotation={annotation}
                  allChats={chats}
                  accounts={accounts}
                  client={client}
                  tab={panelTab}
                  onTabChange={setPanelTab}
                  onSaved={handleAnnotationSaved}
                  onProjectChanged={handleProjectsChanged}
                  onOpenChat={(id) => void openChat(id, { kind: "chat", id: chat.id })}
                  onShowInGraph={() => openArchive({ mode: "graph", filter: EMPTY_FILTER })}
                  onClose={() => togglePanel(false)}
                />
              )}
            </div>
          ) : inAiSession && activeAiSession ? (
            <>
              <AiHomeSessionView
                client={client}
                turns={activeAiSession.turns}
                streaming={activeAiSession.streaming}
                statusText={activeAiSession.statusText}
                project={
                  activeAiSession.projectId
                    ? (() => {
                        const found = projects.find((p) => p.id === activeAiSession.projectId);
                        return found ? { id: found.id, name: found.name } : null;
                      })()
                    : null
                }
                batchTag={activeAiSession.batchTag}
                onBatchTagApplied={() => void refreshLists()}
                onOpenChat={(id) =>
                  void openChat(id, {
                    kind: "chat",
                    id: activeAiSession.savedChatId ?? activeAiSession.id,
                  })
                }
                onOpenProject={(pid) => setEditedProjectId(pid)}
              />
              <Composer
                {...dock}
                inChat={false}
                inputRef={composerRef}
                value={composerText}
                onValueChange={setComposerText}
                busy={activeAiSession.streaming}
                placeholder={t("askFollowUp")}
                onSubmit={() => void askArchive(composerText, false)}
              />
            </>
          ) : null}

          <ProjectDetailDrawer
            projectId={editedProjectId}
            client={client}
            allProjects={projects}
            onClose={() => setEditedProjectId(null)}
            onOpenChat={(id) => void openChat(id, { kind: "archive" })}
            onChanged={handleProjectsChanged}
          />
        </main>
      </div>

      {palette && (
        <SearchModal
          client={client}
          chats={chats}
          providers={providers}
          tags={tags}
          projects={projects}
          accounts={accounts}
          accountCatalog={accountCatalog}
          initialQuery={palette.text}
          hint={palette.pick ? t("pickContextChatHint") : undefined}
          onClose={() => setPalette(null)}
          onSelectChat={(id) => void (palette.pick ? copyContextById(id) : openChat(id))}
          onAsk={palette.pick ? undefined : (question) => void askArchive(question, true)}
          asksGemini={backend === "gemini"}
        />
      )}

      {showSources && (
        <SourcesModal
          client={client}
          archiveReady={Boolean(config?.archive_dir)}
          snapshot={providersSnapshot}
          health={accountsHealth}
          autoSync={autoSync}
          syncing={syncBusy}
          progress={syncProgress}
          onHealthUpdated={setAccountsHealth}
          onAutoSyncUpdated={setAutoSync}
          onSyncAll={() => void syncAll()}
          onCancelSync={cancelSync}
          onDismissProgress={() => {
            clearSyncTimer("global");
            setSyncProgress(null);
          }}
          onChanged={() => {
            void refreshLists();
            void refreshSources();
          }}
          onOpenSettings={() => {
            setShowSources(false);
            setSettingsTab("general");
          }}
          onClose={() => setShowSources(false)}
        />
      )}

      {settingsTab && (
        <SettingsModal
          initialTab={settingsTab}
          cliView={cliView}
          onRefreshCli={refreshCliAgents}
          onAiConfigSaved={setAiConfig}
          config={config}
          client={client}
          theme={theme}
          brainMusicPulse={brainMusicPulse}
          canClose={Boolean(config?.archive_dir)}
          onThemeChange={changeTheme}
          onBrainMusicPulseChange={changeBrainMusicPulse}
          onClose={() => setSettingsTab(null)}
          onConfigUpdated={(cfg) => {
            setConfig(cfg);
            void refreshLists();
            void refreshSources();
          }}
          onFixtureImported={handleFixtureImported}
        />
      )}

      <ProjectSynthesisPreviewModal
        open={showSynthesis}
        client={client}
        existingProjects={projects}
        chatNodes={chats}
        onClose={() => setShowSynthesis(false)}
        onApplied={handleProjectsChanged}
      />

      {newProjectName !== null && (
        <SmallDialog title={t("newProject")} onClose={() => setNewProjectName(null)}>
          <form
            className="gem-modal-form"
            onSubmit={(e) => {
              e.preventDefault();
              void createProject();
            }}
          >
            <input
              className="gem-input"
              placeholder={t("namePlaceholder")}
              aria-label={t("projectNameLabel")}
              value={newProjectName}
              onChange={(e) => setNewProjectName(e.target.value)}
              autoFocus
            />
            <button type="submit" className="btn-primary" disabled={!newProjectName.trim()}>
              {t("create")}
            </button>
          </form>
        </SmallDialog>
      )}

      {authPromptOpen && (
        <SmallDialog title={t("authTokenRequired")} onClose={() => setAuthPromptOpen(false)}>
          <p className="gem-modal-text">
            {t("authTokenHelpBefore")}
            <code>CONNECTOME_TOKEN</code>
            {t("authTokenHelpMiddle")}
            <code>config.json</code>
            {t("authTokenHelpAfter")}
          </p>
          <form
            className="gem-modal-form"
            onSubmit={(e) => {
              e.preventDefault();
              setStoredApiToken(tokenInput);
              setAuthPromptOpen(false);
              void refreshLists();
              void refreshSources();
              refreshCliAgents().catch(() => setCliView(null));
              refreshAiConfig().catch(() => setAiConfig(null));
            }}
          >
            <input
              type="password"
              className="gem-input"
              placeholder={t("tokenPlaceholder")}
              aria-label={t("tokenPlaceholder")}
              value={tokenInput}
              onChange={(e) => setTokenInput(e.target.value)}
              autoFocus
            />
            <button type="submit" className="btn-primary">
              {t("saveAndConnect")}
            </button>
          </form>
        </SmallDialog>
      )}
      <AppUpdatePrompt client={client} onOpenChange={setUpdatePromptOpen} />
    </div>
  );
}

function SmallDialog({
  title,
  onClose,
  children,
}: {
  title: string;
  onClose: () => void;
  children: React.ReactNode;
}) {
  return (
    <div
      className="gem-modal-backdrop"
      role="dialog"
      aria-modal="true"
      aria-label={title}
      onKeyDown={(e) => {
        if (e.key === "Escape") onClose();
      }}
    >
      <div className="gem-modal">
        <div className="gem-modal-header">
          <h2>{title}</h2>
          <button type="button" className="gem-icon-btn" onClick={onClose} title={tCore("close")}>
            <X size={18} />
          </button>
        </div>
        {children}
      </div>
    </div>
  );
}

export default App;
