import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { flushSync } from "react-dom";
import {
  ArrowLeft,
  ChevronDown,
  Download,
  Menu as MenuIcon,
  MessageSquarePlus,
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
  Sparkle,
  Sparkles,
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
  GEMINI_LIMIT,
  GEMINI_LIMIT_DETAILS,
  modelOf,
} from "./components/agents";
import { AiHomeSessionView, type AiSessionTurn } from "./components/AiHomeSessionView";
import { type ArchiveMode, ArchiveModeSwitch, ArchiveView } from "./components/ArchiveView";
import { ChatPanel, type ChatPanelTab } from "./components/ChatPanel";
import { ChatView } from "./components/ChatView";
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
import { Sidebar, type SourceStatus } from "./components/Sidebar";
import { SourcesModal } from "./components/SourcesModal";
import { SyncProgressPanel } from "./components/SyncProgressPanel";
import {
  buildAccountCatalog,
  extractChatMetadataAccount,
  resolveChatAccountLabel,
} from "./utils/accounts";
import { type ArchiveFilter, EMPTY_FILTER } from "./utils/archiveFilter";
import { formatAgo } from "./utils/format";
import { chatAsContext, geminiChatId } from "./utils/geminiChat";
import type { ThemeMode } from "./utils/palette";
import { DEFAULT_PROVIDER_DESCRIPTORS, getProviderLabel } from "./utils/providers";

type Section = "main" | "archive" | "gemini";

/** Where the "back" button of an open chat leads. */
type BackTarget = { kind: "archive" } | { kind: "chat"; id: string };

const LAST_SYNC_KEY = "connectome.last-sync";
const PANEL_KEY = "connectome.chat-panel";

function isFinalPhase(phase: string): boolean {
  return phase === "done" || phase === "cancelled" || phase === "error";
}

function errorText(err: unknown): string {
  const text = err instanceof Error ? err.message : String(err);
  return text.includes("No AI provider profiles configured")
    ? "Модель AI ещё не подключена. Добавьте её в «Настройки», раздел «Модели AI»."
    : text;
}

function getInitialTheme(): ThemeMode {
  const saved = window.localStorage.getItem("ai-archive-theme");
  return saved === "light" ? "light" : "dark";
}

export function App() {
  const client = useMemo(() => createApiClient(), []);

  const [theme, setTheme] = useState<ThemeMode>(getInitialTheme);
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
  const [tokenInput, setTokenInput] = useState(() => getStoredApiToken());
  /** Menus that can hang over the workspace, which the native Gemini page would cover. */
  const [openMenus, setOpenMenus] = useState(0);
  const trackMenu = useCallback((open: boolean) => setOpenMenus((n) => n + (open ? 1 : -1)), []);

  // Archive data
  const [chats, setChats] = useState<ChatSummaryItem[]>([]);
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
  const [exportThinking, setExportThinking] = useState(true);
  const [exportImages, setExportImages] = useState(true);
  const openSeq = useRef(0);

  // AI
  const [composerText, setComposerText] = useState("");
  const [composerNotice, setComposerNotice] = useState<string | null>(null);
  const [chosenOptions, setAiOptions] = useState<AiOptions>(DEFAULT_AI_OPTIONS);
  const [aiConfig, setAiConfig] = useState<AiConfig | null>(null);
  const [cliView, setCliView] = useState<CliAgentsView | null>(null);
  const [replyBusy, setReplyBusy] = useState(false);
  const [aiTurns, setAiTurns] = useState<AiSessionTurn[]>([]);
  const [aiSessionChatId, setAiSessionChatId] = useState<string | null>(null);
  const [aiStreaming, setAiStreaming] = useState(false);
  const [aiStatusText, setAiStatusText] = useState<string | null>(null);
  const [aiBatchTag, setAiBatchTag] = useState<{
    topic: string;
    tag: string;
    candidates: BatchTagCandidate[];
  } | null>(null);
  /** Changes when the conversation is left, so that a late answer does not come back to it. */
  const aiRun = useRef(0);
  const composerRef = useRef<HTMLTextAreaElement>(null);

  // Embedded Gemini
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

  const refreshAiConfig = useCallback(async () => {
    setAiConfig(await client.getAiConfig());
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
          setSettingsTab("general");
          return;
        }
        void refreshLists();
        void refreshSources();
      })
      .catch((err) => setErrorMsg(errorText(err)));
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
        void refreshLists();
        setRefreshSignal((n) => n + 1);
        if (!selectedChatId) return;
        if (evt.removed_chat_ids.includes(selectedChatId)) {
          setSelectedChatId(null);
          setActiveChatData(null);
        } else if (
          evt.updated_chat_ids.includes(selectedChatId) ||
          evt.updated_annotation_chat_ids.includes(selectedChatId)
        ) {
          client
            .getChat(selectedChatId)
            .then((data) =>
              setActiveChatData((prev) => (prev?.chat.id === data.chat.id ? data : prev)),
            )
            .catch(() => {});
        }
      }),
    );
    keep(
      client.onSyncProgress((p) => {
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
  }, [client, refreshLists, refreshSources, selectedChatId]);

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

  const resetAiSession = useCallback(() => {
    aiRun.current += 1;
    setAiTurns([]);
    setAiSessionChatId(null);
    setAiBatchTag(null);
    setAiStreaming(false);
    setAiStatusText(null);
  }, []);

  const goHome = useCallback(() => {
    openSeq.current += 1;
    setSection("main");
    setSelectedChatId(null);
    setActiveChatData(null);
    setCurrentBranchLeafId(null);
    setBackTo(null);
    setComposerText("");
    resetAiSession();
    setEditedProjectId(null);
    setMobileSidebarOpen(false);
  }, [resetAiSession]);

  const openChat = useCallback(
    async (chatId: string, back: BackTarget | null = null) => {
      const seq = ++openSeq.current;
      setMobileSidebarOpen(false);
      try {
        const data = await client.getChat(chatId);
        if (seq !== openSeq.current) return;
        setSelectedChatId(chatId);
        setActiveChatData((prev) => {
          if (prev?.chat.id !== chatId) setComposerText("");
          return data;
        });
        setBackTo(back);
        setSection("main");
        setEditedProjectId(null);
        resetAiSession();
        setErrorMsg(null);
      } catch (err) {
        if (seq === openSeq.current) setErrorMsg(errorText(err));
      }
    },
    [client, resetAiSession],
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
  const asksGemini = aiOptions.agent === "gemini";
  /** A CLI agent that still has to be set up cannot answer; the bar above the input says how. */
  const agentReady = () => {
    if (aiOptions.agent === null) {
      notify("Выберите, кто отвечает, или добавьте модель в настройках");
      return false;
    }
    if (!cliAgent || (cliAgent.installed && cliAgent.logged_in)) return true;
    notify(
      cliAgent.installed ? `Сначала войдите в ${cliAgent.label}` : `Сначала установите ${cliAgent.label}`,
    );
    return false;
  };

  const replyInChat = async () => {
    const text = composerText.trim();
    if (!text || !activeChatData || replyBusy || !agentReady()) return;
    const { chat } = activeChatData;
    if (asksGemini) {
      await (geminiChatId(chat) ? continueInGemini(chat) : newGeminiChatWithContext(chat, text));
      return;
    }
    const seq = openSeq.current;
    const forked =
      typeof chat.metadata === "object" &&
      chat.metadata !== null &&
      "forked_from" in chat.metadata;
    setReplyBusy(true);
    notify(`${cliAgent?.label ?? "AI"} отвечает…`);
    try {
      let answeredIn: string;
      let copied = false;
      if (cliAgent) {
        const res = await client.cliAgentChat({
          agent: cliAgent.id,
          message: text,
          model: aiOptions.cliModel || null,
          chat_id: chat.id,
          target_node_id: currentBranchLeafId,
        });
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
      notify(copied ? "Ответ сохранён в копии чата, исходный не изменён" : "Ответ добавлен в чат");
    } catch (err) {
      setErrorMsg(errorText(err));
    } finally {
      setReplyBusy(false);
    }
  };

  /** `fresh` starts a new conversation about the archive instead of continuing the open one. */
  const askArchive = async (question: string, fresh: boolean) => {
    const text = question.trim();
    if (!text || (!fresh && aiStreaming)) return;
    if (asksGemini) {
      await askGemini(text);
      return;
    }
    if (fresh) goHome();
    if (!agentReady()) return;
    const run = fresh ? aiRun.current : ++aiRun.current;
    const current = () => run === aiRun.current;
    const turns = fresh ? [] : aiTurns;
    const sessionChatId = fresh ? null : aiSessionChatId;

    if (!cliAgent && aiOptions.mode === "batch_tag") {
      const tag = aiOptions.targetTag.trim();
      if (!tag) {
        notify("Укажите в параметрах ответа, какой тег поставить");
        return;
      }
      setAiStreaming(true);
      setAiTurns([]);
      setAiBatchTag({ topic: text, tag, candidates: [] });
      setComposerText("");
      try {
        const candidates = await client.aiBatchTagPreview({
          topic: text,
          target_tag: tag,
          max_candidates: 50,
          model,
        });
        if (current()) setAiBatchTag({ topic: text, tag, candidates });
      } catch (err) {
        if (current()) {
          setErrorMsg(errorText(err));
          setAiBatchTag(null);
        }
      } finally {
        if (current()) setAiStreaming(false);
      }
      return;
    }

    const scope: AskScope = aiOptions.scopeTag
      ? { type: "filtered", tags: [aiOptions.scopeTag] }
      : { type: "all" };
    const history = turns.map((t) => ({ role: t.role, content: t.content }));
    const answerId = `a_${Date.now()}`;
    const updateAnswer = (change: (turn: AiSessionTurn) => AiSessionTurn) => {
      if (current()) setAiTurns((prev) => prev.map((t) => (t.id === answerId ? change(t) : t)));
    };
    const onDelta = (delta: string) =>
      updateAnswer((t) => ({ ...t, content: t.content + delta }));

    setAiBatchTag(null);
    setAiStatusText(cliAgent ? `${cliAgent.label} отвечает…` : null);
    setAiTurns([
      ...turns,
      { id: `u_${Date.now()}`, role: "user", content: text },
      { id: answerId, role: "assistant", content: "" },
    ]);
    setComposerText("");
    setAiStreaming(true);

    try {
      let savedChatId: string | null | undefined;
      if (cliAgent) {
        const res = await client.cliAgentChat(
          {
            agent: cliAgent.id,
            message: text,
            model: aiOptions.cliModel || null,
            chat_id: sessionChatId,
          },
          onDelta,
        );
        updateAnswer((t) => ({ ...t, content: res.assistant_content, model: res.model }));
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
          (status) => current() && setAiStatusText(status),
        );
        updateAnswer((t) => ({
          ...t,
          content: res.answer,
          citations: res.citations,
          model: res.model,
        }));
        savedChatId = res.saved_chat_id;
        if (current() && res.kind === "batch_tag_preview" && res.batch_tag_name) {
          setAiBatchTag({
            topic: res.batch_tag_topic ?? text,
            tag: res.batch_tag_name,
            candidates: res.batch_tag_candidates,
          });
        }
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
      if (current() && savedChatId) setAiSessionChatId(savedChatId);
      void refreshLists();
    } catch (err) {
      updateAnswer((t) => ({ ...t, content: `Не удалось получить ответ. ${errorText(err)}` }));
    } finally {
      if (current()) {
        setAiStreaming(false);
        setAiStatusText(null);
      }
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
    setGeminiPage({ host: null, chatId: request.externalId ?? null });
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
        tellCopied("Вопрос скопирован: вставьте его через Ctrl+V");
      }
      showGemini({ newChat: true });
    } catch (err) {
      setErrorMsg(errorText(err));
    }
  };

  const copyContext = async (chat: ChatDocument, question = "") => {
    await navigator.clipboard.writeText([chatAsContext(chat), question].filter(Boolean).join("\n"));
    tellCopied("Контекст скопирован: вставьте его через Ctrl+V");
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
        tellCopied("Текст скопирован: вставьте его через Ctrl+V");
      }
      showGemini({
        externalId: geminiChatId(chat),
        accountId: extractChatMetadataAccount(chat.metadata).account_id,
      });
      setContinuedChat(chat);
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
    setGeminiNotice("Сохраняю…");
    try {
      const saved = await client.geminiSave();
      setGeminiNotice(saved.changed ? "Сохранено в архив" : "В архиве уже свежая версия");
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
    if (!config?.archive_dir) return { tone: "off", text: "Выберите папку архива" };
    if (syncBusy) {
      const p = syncProgress;
      if (p && p.total > 0 && !isFinalPhase(p.phase)) {
        return {
          tone: "busy",
          text: `Обновляю: ${p.current} из ${p.total}`,
          hint: p.chat_title ?? undefined,
          progress: Math.min(1, p.current / p.total),
        };
      }
      return { tone: "busy", text: "Ищу новые чаты…" };
    }
    const label = (id: string) => getProviderLabel(id, providersSnapshot.providers);
    const signIn = accountsHealth.find((h) => h.status === "expired" || h.status === "captcha");
    if (signIn) {
      return { tone: "warn", text: `Нужен вход: ${label(signIn.provider)}`, hint: signIn.message };
    }
    if (autoSync?.paused_reason) {
      return { tone: "warn", text: "Обновление остановлено", hint: autoSync.paused_reason };
    }
    const failed = accountsHealth.find((h) => h.status === "error");
    if (failed) {
      return { tone: "warn", text: `Проверьте ${label(failed.provider)}`, hint: failed.message };
    }
    if (providersSnapshot.accounts.length === 0) return { tone: "off", text: "Подключить сервис" };
    const last = [autoSync?.last_run_at, lastSyncAt]
      .filter((t): t is string => Boolean(t))
      .sort((a, b) => Date.parse(b) - Date.parse(a))[0];
    return {
      tone: "ok",
      text: last ? `Обновлено ${formatAgo(last, now)}` : "Сервисы подключены",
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
      setActiveChatData((prev) =>
        prev?.chat.id === ann.chat_id ? { ...prev, annotation: ann } : prev,
      );
      void refreshLists();
    },
    [refreshLists],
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

  // ---------- Derived state ----------

  const chat = section === "main" ? (activeChatData?.chat ?? null) : null;
  const inAiSession = aiTurns.length > 0 || aiBatchTag !== null || aiStreaming;
  const isHome = section === "main" && !chat && !inAiSession;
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

  const title =
    section === "archive"
      ? "Архив"
      : section === "gemini"
        ? ""
        : chat
          ? (annotation?.custom_title ?? chat.title)
          : isHome
            ? ""
            : "Ответ по архиву";

  const dock = {
    client,
    options: aiOptions,
    onOptionsChange: setAiOptions,
    choices,
    onAddModel: () => setSettingsTab("ai"),
    cliView,
    onRefreshCli: refreshCliAgents,
    tags,
    notice: composerNotice,
    onNotice: notify,
  };

  const home = (
    <>
      <HomePage
        theme={theme}
        localChatsCount={config?.total_chats ?? 0}
        messagesCount={config?.total_messages ?? 0}
        isSyncing={syncBusy}
        chats={chats}
        tags={tags}
        onSync={() => void syncAll()}
        onSelectChat={(id) => void openChat(id)}
        onSelectTag={(tag) => openArchive({ mode: "list", filter: { ...EMPTY_FILTER, tag } })}
      />
      {(chats.length > 0 || asksGemini) && (
        <HomeBar
          {...dock}
          onOpen={(text) =>
            asksGemini ? void askGemini(text.trim()) : setPalette({ text, pick: false })
          }
        />
      )}
    </>
  );

  return (
    <div className="gem-shell" onTouchStart={handleTouchStart} onTouchEnd={handleTouchEnd}>
      {mobileSidebarOpen && (
        <div className="gem-scrim" onClick={() => setMobileSidebarOpen(false)} />
      )}

      <Sidebar
        section={section === "archive" ? "archive" : chat ? "chat" : "home"}
        collapsed={sidebarCollapsed && !mobileSidebarOpen}
        mobileOpen={mobileSidebarOpen}
        chats={chats}
        projects={projects}
        selectedChatId={selectedChatId}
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
              title="Открыть меню"
            >
              <MenuIcon size={20} />
            </button>
            {chat && backTo && (
              <button
                type="button"
                className="gem-icon-btn"
                onClick={goBack}
                title={backTo.kind === "archive" ? "Назад в архив" : "Назад к предыдущему чату"}
              >
                <ArrowLeft size={18} />
              </button>
            )}
            {title && (
              <h1 className="ct-topbar-title">
                <span title={title}>{title}</span>
                {chatSubtitle && <small>{chatSubtitle}</small>}
              </h1>
            )}
            {section === "gemini" && (
              <>
                <Menu
                  align="left"
                  title="Кто отвечает"
                  buttonClassName="ct-agent-btn"
                  onOpenChange={trackMenu}
                  trigger={
                    <>
                      Gemini
                      <ChevronDown size={14} />
                    </>
                  }
                >
                  {(close) =>
                    choices.map((c) => (
                      <MenuItem
                        key={c.id}
                        label={c.label}
                        hint={c.hint}
                        checked={c.id === "gemini"}
                        onClick={() => {
                          close();
                          if (c.id === "gemini") return;
                          setAiOptions((o) => ({ ...o, agent: c.id, cliModel: "" }));
                          goHome();
                        }}
                      />
                    ))
                  }
                </Menu>
                <span className="ct-agent-limit" title={GEMINI_LIMIT_DETAILS}>
                  {GEMINI_LIMIT}
                </span>
                {geminiSignInHost && (
                  <span className="gem-topbar-notice" title="Адрес открытой страницы">
                    {geminiSignInHost}
                  </span>
                )}
              </>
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
                title="Найти или спросить"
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
                  title="Сохранить чат в архив"
                >
                  <Save size={15} />
                  <span className="hide-sm">Сохранить</span>
                </button>
                <button
                  type="button"
                  className="gem-icon-btn"
                  onClick={() => showGemini({ newChat: true })}
                  title="Новый чат Gemini"
                >
                  <SquarePen size={18} />
                </button>
                <Menu
                  trigger={<MoreHorizontal size={18} />}
                  title="Ещё"
                  onOpenChange={trackMenu}
                >
                  {(close) => (
                    <>
                      <MenuItem
                        icon={<Quote size={16} />}
                        label="Взять контекст из архива"
                        hint="Скопирует выбранный чат"
                        onClick={() => {
                          close();
                          setPalette({ text: "", pick: true });
                        }}
                      />
                      <MenuItem
                        icon={<Network size={16} />}
                        label="Сохранить и показать в графе"
                        disabled={!geminiPage.chatId || geminiSaving}
                        onClick={() => {
                          close();
                          void saveGeminiChat(true);
                        }}
                      />
                      <div className="ct-menu-sep" />
                      <MenuItem
                        icon={<PanelLeft size={16} />}
                        label="Список чатов Gemini"
                        checked={geminiNav}
                        onClick={() => {
                          close();
                          setGeminiNav((v) => !v);
                        }}
                      />
                      <MenuItem
                        icon={<Palette size={16} />}
                        label="Оригинальный вид Gemini"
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
                <Menu
                  title="Продолжить чат"
                  buttonClassName="btn-secondary"
                  trigger={
                    <>
                      <MessageSquarePlus size={15} />
                      <span className="hide-sm">Продолжить</span>
                    </>
                  }
                >
                  {(close) => (
                    <>
                      <MenuItem
                        icon={<Sparkles size={16} />}
                        label="Здесь, с AI"
                        hint={
                          chat.provider === "connectome"
                            ? "Ответ добавится в этот чат"
                            : "Создаст копию, исходный чат не изменится"
                        }
                        onClick={() => {
                          close();
                          composerRef.current?.focus();
                        }}
                      />
                      {geminiChatId(chat) && (
                        <MenuItem
                          icon={<Sparkle size={16} />}
                          label="В Gemini"
                          hint={
                            composerText.trim()
                              ? "Откроет этот чат, набранный текст скопируется"
                              : "Откроет этот же чат"
                          }
                          onClick={() => {
                            close();
                            void continueInGemini(chat);
                          }}
                        />
                      )}
                      <MenuItem
                        icon={<Quote size={16} />}
                        label="В новом чате Gemini"
                        hint="Переписка скопируется, её нужно вставить"
                        onClick={() => {
                          close();
                          void newGeminiChatWithContext(chat);
                        }}
                      />
                    </>
                  )}
                </Menu>
                <Menu trigger={<MoreHorizontal size={18} />} title="Ещё">
                  {(close) => (
                    <>
                      <MenuItem
                        icon={isPinned ? <PinOff size={16} /> : <Pin size={16} />}
                        label={isPinned ? "Открепить" : "Закрепить"}
                        onClick={() => {
                          close();
                          client
                            .togglePinChat(chat.id, !isPinned)
                            .then(refreshLists)
                            .catch((err) => setErrorMsg(errorText(err)));
                        }}
                      />
                      <div className="ct-menu-sep" />
                      <div className="ct-menu-label">Скачать</div>
                      {(
                        [
                          ["md", "Markdown", undefined],
                          ["md-zip", "Markdown с медиа", "Архив .zip, подходит для Obsidian"],
                          ["html", "Веб-страница", undefined],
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
                        <span>С рассуждениями модели</span>
                      </label>
                      <label className="checkbox-inline ct-menu-check">
                        <input
                          type="checkbox"
                          checked={exportImages}
                          onChange={(e) => setExportImages(e.target.checked)}
                        />
                        <span>С картинками</span>
                      </label>
                    </>
                  )}
                </Menu>
                <button
                  type="button"
                  className={`gem-icon-btn ${panelOpen ? "active" : ""}`}
                  onClick={() => togglePanel(!panelOpen)}
                  aria-pressed={panelOpen}
                  title="Заметки, связи и сведения"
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
              title="Скрыть"
            >
              <X size={14} />
            </button>
          </div>
        )}

        {section === "gemini" && continuedMissing && continuedChat && (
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

        {syncFinished && !showSources && (
          <div className="gem-sync-toast">
            <SyncProgressPanel
              compact
              progress={syncProgress}
              syncing={false}
              onDismiss={() => setSyncProgress(null)}
              onOpenSettings={() => setShowSources(true)}
            />
          </div>
        )}

        <main className="gem-workspace">
          {/* Stays mounted under Gemini, so choosing it changes nothing until its page is ready. */}
          {(isHome || (section === "gemini" && !geminiPage.chatId && !geminiSignInHost)) && home}
          {section === "gemini" ? (
            <GeminiPane
              client={client}
              request={geminiRequest}
              light={theme === "light"}
              covered={
                palette !== null ||
                settingsTab !== null ||
                showSources ||
                showSynthesis ||
                newProjectName !== null ||
                editedProjectId !== null ||
                authPromptOpen ||
                openMenus > 0 ||
                mobileSidebarOpen
              }
              onError={setErrorMsg}
            />
          ) : section === "archive" ? (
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
          ) : chat && activeChatData ? (
            <div className="ct-chat">
              <div className="ct-chat-main">
                <ChatView
                  chat={chat}
                  widgetUrls={activeChatData.widget_urls}
                  client={client}
                  onActiveLeafChange={setCurrentBranchLeafId}
                  onOpenChat={(id) => void openChat(id, { kind: "chat", id: chat.id })}
                  onBatchTagApplied={() => void refreshLists()}
                />
                <Composer
                  {...dock}
                  inChat
                  inputRef={composerRef}
                  value={composerText}
                  onValueChange={setComposerText}
                  busy={replyBusy}
                  placeholder={
                    asksGemini
                      ? "Продолжить в Gemini, текст скопируется…"
                      : cliAgent
                        ? `Сообщение для ${cliAgent.label}…`
                        : chat.provider === "connectome"
                          ? "Продолжите разговор…"
                          : "Продолжить с AI в копии этого чата…"
                  }
                  onSubmit={() => void replyInChat()}
                />
              </div>
              {panelOpen && (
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
          ) : inAiSession ? (
            <>
              <AiHomeSessionView
                client={client}
                turns={aiTurns}
                streaming={aiStreaming}
                statusText={aiStatusText}
                batchTag={aiBatchTag}
                onBatchTagApplied={() => void refreshLists()}
                onOpenChat={(id) =>
                  void openChat(id, aiSessionChatId ? { kind: "chat", id: aiSessionChatId } : null)
                }
              />
              <Composer
                {...dock}
                inChat={false}
                inputRef={composerRef}
                value={composerText}
                onValueChange={setComposerText}
                busy={aiStreaming}
                placeholder="Уточните или спросите ещё…"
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
          hint={palette.pick ? "Какой чат взять как контекст?" : undefined}
          onClose={() => setPalette(null)}
          onSelectChat={(id) => void (palette.pick ? copyContextById(id) : openChat(id))}
          onAsk={palette.pick ? undefined : (question) => void askArchive(question, true)}
          asksGemini={asksGemini}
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
          onDismissProgress={() => setSyncProgress(null)}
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
          onAiConfigSaved={setAiConfig}
          config={config}
          client={client}
          theme={theme}
          canClose={Boolean(config?.archive_dir)}
          onThemeChange={changeTheme}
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
        <SmallDialog title="Новый проект" onClose={() => setNewProjectName(null)}>
          <form
            className="gem-modal-form"
            onSubmit={(e) => {
              e.preventDefault();
              void createProject();
            }}
          >
            <input
              className="gem-input"
              placeholder="Название"
              aria-label="Название проекта"
              value={newProjectName}
              onChange={(e) => setNewProjectName(e.target.value)}
              autoFocus
            />
            <button type="submit" className="btn-primary" disabled={!newProjectName.trim()}>
              Создать
            </button>
          </form>
        </SmallDialog>
      )}

      {authPromptOpen && (
        <SmallDialog title="Требуется токен доступа" onClose={() => setAuthPromptOpen(false)}>
          <p className="gem-modal-text">
            Введите Bearer-токен сервера: он задан в <code>CONNECTOME_TOKEN</code> или записан в{" "}
            <code>config.json</code>.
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
              placeholder="Токен"
              aria-label="Токен"
              value={tokenInput}
              onChange={(e) => setTokenInput(e.target.value)}
              autoFocus
            />
            <button type="submit" className="btn-primary">
              Сохранить и подключиться
            </button>
          </form>
        </SmallDialog>
      )}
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
          <button type="button" className="gem-icon-btn" onClick={onClose} title="Закрыть">
            <X size={18} />
          </button>
        </div>
        {children}
      </div>
    </div>
  );
}

export default App;
