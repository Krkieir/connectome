import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open, save } from "@tauri-apps/plugin-dialog";
import { createTranslator } from "../i18n";
import { coreDict } from "../i18n/locales/core";

const tCore = createTranslator(coreDict);
import type {
  AccountHealthStatus,
  ProviderAccountSummary,
  UpsertProviderAccountInput,
  AgentRequest,
  AgentResponse,
  AiConfig,
  CliAgentId,
  CliAgentStatus,
  CliAgentsView,
  CliChatRequest,
  CloudSyncConfig,
  CloudSyncProgress,
  CloudSyncSnapshot,
  CloudOAuthStartResult,
  McpGatewayConfig,
  McpGatewayView,
  McpToolInfo,
  AiProviderProfile,
  AppConfig,
  AppUpdateInfo,
  AppUpdateProgress,
  AudioPulseFrame,
  ApplySynthesisReport,
  ApplySynthesisRequest,
  ArchiveDoctorReport,
  ArchiveStats,
  AskRequest,
  AskResponse,
  AutoSyncConfig,
  AutoSyncStatus,
  BatchTagApplyRequest,
  BatchTagCandidate,
  BatchTagPreviewRequest,
  ChatActionRequest,
  ChatActionResponse,
  ChatAnnotation,
  ChatDocument,
  ChatGptAuthStatus,
  CdpLoginStatus,
  ChatProjectLink,
  ChatSummaryItem,
  ContinueChatRequest,
  ContinueChatResponse,
  CreateProjectInput,
  DeepSeekAuthStatus,
  EmbeddingStatus,
  ExtractPassportsProgress,
  ExtractPassportsReport,
  GeminiAuthStatus,
  GeminiSyncProgress,
  PerplexityAuthStatus,
  GeminiPaneBounds,
  GeminiPaneDecor,
  GeminiPaneEvent,
  GeminiPaneHole,
  GeminiPaneRequest,
  GeminiSaveResult,
  GetChatResponse,
  GoogleAccountSummary,
  GraphData,
  ImportChatGptJsonResult,
  InboxChatItem,
  IndexUpdateEvent,
  MapRouteGeometry,
  MediaItem,
  Project,
  ProjectChatItem,
  ProjectDetailResponse,
  ProjectSummary,
  ProjectSynthesisPreview,
  ProvidersSnapshot,
  RemoteCloudFolder,
  RouteChatResult,
  SearchHit,
  SearchQuery,
  StartCloudSyncResponse,
  StartSyncOptions,
  StatsQuery,
  SyncReport,
  SynthesizeProjectsRequest,
  SynthesizeRequest,
  TagCount,
  UpdateProjectInput,
} from "./types";

export interface ApiClient {
  getAppConfig(): Promise<AppConfig>;
  setArchiveDir(path: string): Promise<AppConfig>;
  rebuildIndex(): Promise<SyncReport>;
  runArchiveDoctor(): Promise<ArchiveDoctorReport>;
  importGeminiFixture(path: string): Promise<ChatDocument>;
  listChats(limit?: number, offset?: number): Promise<ChatSummaryItem[]>;
  searchArchive(query: SearchQuery): Promise<SearchHit[]>;
  getChat(chatId: string): Promise<GetChatResponse>;
  saveAnnotation(annotation: ChatAnnotation): Promise<ChatAnnotation>;
  listTags(): Promise<TagCount[]>;
  exportChatMarkdown(
    chatId: string,
    targetPath: string,
    branchLeafId?: string | null,
    includeThinking?: boolean,
  ): Promise<string[]>;
  downloadChatExport(
    chatId: string,
    format: "md" | "md-zip" | "html",
    includeThinking?: boolean,
    includeImages?: boolean,
  ): Promise<void>;
  getWidgetSource(sha256: string): Promise<string>;
  reharvestChatWidgets(chatId: string): Promise<{ harvested: number }>;
  refetchChatVideo(
    chatId: string,
    nodeId: string,
    attachmentId?: string | null,
  ): Promise<ChatDocument>;
  getMapRoute(from: string, to: string): Promise<MapRouteGeometry | null>;
  mapTileUrl(z: number, x: number, y: number): string;
  getMapTileDataUrl?(z: number, x: number, y: number): Promise<string>;
  getGraph(minWeight?: number): Promise<GraphData>;
  getStats(query?: StatsQuery): Promise<ArchiveStats>;
  rebuildGraph(): Promise<number>;
  listMedia(): Promise<MediaItem[]>;
  pickDirectory(title?: string): Promise<string | null>;
  pickFile(title?: string, extensions?: string[]): Promise<string | null>;
  pickSaveFile(defaultName: string, extensions?: string[]): Promise<string | null>;
  mediaUrl(relativePath: string): string;
  onArchiveUpdated(handler: (event: IndexUpdateEvent) => void): Promise<() => void>;
  getGeminiAuthStatus(): Promise<GeminiAuthStatus>;
  openGeminiLogin(accountId?: string): Promise<void>;
  /** Whether Gemini can be shown inside the app; a browser can only open it in a new tab. */
  readonly hasGeminiPane: boolean;
  geminiOpen(
    request: GeminiPaneRequest,
    light: boolean,
    bounds: GeminiPaneBounds,
    decor: GeminiPaneDecor,
  ): Promise<void>;
  geminiSetBounds(bounds: GeminiPaneBounds): Promise<void>;
  geminiSetCovered(covered: boolean): Promise<void>;
  /** Parts of the page to cut out, so that menus lying over it are visible. */
  geminiSetHoles(holes: GeminiPaneHole[]): Promise<void>;
  geminiSetView(original: boolean, showNav: boolean): Promise<void>;
  geminiLeave(): Promise<void>;
  geminiSave(): Promise<GeminiSaveResult>;
  onGeminiPaneEvent(handler: (event: GeminiPaneEvent) => void): Promise<() => void>;
  setWindowTheme(light: boolean): Promise<void>;
  setGeminiManualCookies(
    cookieHeader: string,
    label?: string,
    newAccount?: boolean,
  ): Promise<GeminiAuthStatus>;
  listGoogleAccounts(): Promise<GoogleAccountSummary[]>;
  switchGoogleAccount(accountId: string): Promise<GoogleAccountSummary[]>;
  removeGoogleAccount(accountId: string): Promise<GoogleAccountSummary[]>;
  renameGoogleAccount(
    accountId: string,
    label: string,
  ): Promise<GoogleAccountSummary[]>;
  listProviderAccounts(provider: string): Promise<ProviderAccountSummary[]>;
  upsertProviderAccount(
    provider: string,
    input: UpsertProviderAccountInput,
  ): Promise<ProviderAccountSummary>;
  activateProviderAccount(
    provider: string,
    accountId: string,
  ): Promise<ProviderAccountSummary[]>;
  renameProviderAccount(
    provider: string,
    accountId: string,
    label: string,
  ): Promise<ProviderAccountSummary[]>;
  removeProviderAccount(
    provider: string,
    accountId: string,
  ): Promise<ProviderAccountSummary[]>;
  logoutGemini(): Promise<void>;
  startGeminiSync(options?: boolean | StartSyncOptions): Promise<GeminiSyncProgress>;
  startMyActivitySync(): Promise<GeminiSyncProgress>;
  cancelGeminiSync(): Promise<void>;
  getChatGptAuthStatus(): Promise<ChatGptAuthStatus>;
  openChatGptLogin(): Promise<void>;
  setChatGptManualAuth(
    cookieHeader: string,
    accessToken?: string,
    userAgent?: string,
  ): Promise<ChatGptAuthStatus>;
  logoutChatGpt(): Promise<void>;
  startChatGptSync(fullResync?: boolean): Promise<GeminiSyncProgress>;
  cancelChatGptSync(): Promise<void>;
  importChatGptJson(jsonText: string): Promise<ImportChatGptJsonResult>;
  importChatGptZip(file: File): Promise<ImportChatGptJsonResult>;
  importChatGptFile?(filePath: string): Promise<ImportChatGptJsonResult>;
  getDeepSeekAuthStatus(): Promise<DeepSeekAuthStatus>;
  openDeepSeekLogin(): Promise<void>;
  setDeepSeekManualAuth(
    cookieHeader: string,
    bearerToken?: string,
    userAgent?: string,
  ): Promise<DeepSeekAuthStatus>;
  logoutDeepSeek(): Promise<void>;
  startDeepSeekSync(fullResync?: boolean): Promise<GeminiSyncProgress>;
  cancelDeepSeekSync(): Promise<void>;
  getPerplexityAuthStatus(): Promise<PerplexityAuthStatus>;
  openPerplexityLogin(): Promise<void>;
  setPerplexityManualAuth(
    cookieHeader: string,
    userAgent?: string,
  ): Promise<PerplexityAuthStatus>;
  logoutPerplexity(): Promise<void>;
  startPerplexitySync(fullResync?: boolean): Promise<GeminiSyncProgress>;
  cancelPerplexitySync(): Promise<void>;
  importDeepSeekJson(jsonText: string): Promise<ImportChatGptJsonResult>;
  importPerplexityJson(jsonText: string): Promise<ImportChatGptJsonResult>;
  getGrokAuthStatus(): Promise<PerplexityAuthStatus>;
  openGrokLogin(): Promise<void>;
  setGrokManualAuth(cookieHeader: string, userAgent?: string): Promise<PerplexityAuthStatus>;
  logoutGrok(): Promise<void>;
  startGrokSync(fullResync?: boolean): Promise<GeminiSyncProgress>;
  cancelGrokSync(): Promise<void>;
  importGrokJson(jsonText: string): Promise<ImportChatGptJsonResult>;
  importGrokZip(file: File): Promise<ImportChatGptJsonResult>;
  importGrokFile?(filePath: string): Promise<ImportChatGptJsonResult>;
  listProviders(): Promise<ProvidersSnapshot>;
  checkProvidersHealth(): Promise<AccountHealthStatus[]>;
  /** `accountId` refreshes that Gemini account; without it a new one is added. */
  openProviderLogin(provider: string, accountId?: string): Promise<void>;
  startProviderSync(
    provider: string,
    options?: boolean | StartSyncOptions,
  ): Promise<GeminiSyncProgress>;
  cancelProviderSync(provider: string): Promise<void>;
  getAutoSyncStatus(): Promise<AutoSyncStatus>;
  saveAutoSyncConfig(config: AutoSyncConfig): Promise<AutoSyncStatus>;
  triggerAutoSyncNow(): Promise<AutoSyncStatus>;
  getCloudSyncSnapshot(): Promise<CloudSyncSnapshot>;
  saveCloudSyncConfig(config: CloudSyncConfig): Promise<CloudSyncSnapshot>;
  filenSignIn(email: string, password: string, twoFactorCode: string): Promise<CloudSyncSnapshot>;
  webdavSignIn(
    provider: "webdav" | "nextcloud",
    baseUrl: string,
    username: string,
    password: string,
    rootPath: string,
  ): Promise<CloudSyncSnapshot>;
  seafileSignIn(
    serverUrl: string,
    username: string,
    password: string,
    twoFactorCode: string,
  ): Promise<CloudSyncSnapshot>;
  cloudOAuthStart(
    provider: "dropbox" | "gdrive",
    clientId: string,
    clientSecret?: string,
    redirectUri?: string,
  ): Promise<CloudOAuthStartResult>;
  cloudOAuthComplete(
    provider: "dropbox" | "gdrive",
    codeOrUrl: string,
  ): Promise<CloudSyncSnapshot>;
  cloudSignOut(provider: string): Promise<CloudSyncSnapshot>;
  cloudListFolders(provider: string, parentId: string): Promise<RemoteCloudFolder[]>;
  cloudCreateFolder(provider: string, parentId: string, name: string): Promise<string>;
  cloudSyncNow(): Promise<StartCloudSyncResponse>;
  cloudCancelSync(): Promise<CloudSyncSnapshot>;
  onCloudSyncProgress(handler: (progress: CloudSyncProgress) => void): Promise<() => void>;
  togglePinChat(chatId: string, pinned: boolean): Promise<void>;
  onSyncProgress(handler: (progress: GeminiSyncProgress) => void): Promise<() => void>;
  onAuthUpdated(handler: () => void): Promise<() => void>;
  getAiConfig(): Promise<AiConfig>;
  saveAiConfig(config: AiConfig): Promise<AiConfig>;
  getMcpServers(): Promise<McpGatewayView>;
  saveMcpServers(config: McpGatewayConfig): Promise<McpGatewayView>;
  probeMcpServer(id: string): Promise<McpToolInfo[]>;
  listAiModels(profile: AiProviderProfile): Promise<string[]>;
  getCliAgents(): Promise<CliAgentsView>;
  installCliAgent(agent: CliAgentId): Promise<CliAgentStatus>;
  /** Opens the agent's own sign-in in a console window. */
  loginCliAgent(agent: CliAgentId, accountId?: string | null): Promise<void>;
  /** Signs out of the selected account via the agent's own logout command. */
  logoutCliAgent(agent: CliAgentId, accountId?: string | null): Promise<void>;
  /** Deletes an isolated account profile directory (desktop app only). */
  removeCliAccountData(agent: CliAgentId, accountId: string): Promise<void>;
  cliAgentChat(
    req: CliChatRequest,
    onDelta?: (delta: string) => void,
    onStatus?: (status: string) => void,
  ): Promise<ContinueChatResponse>;
  aiAgent(
    req: AgentRequest,
    onDelta?: (delta: string) => void,
    onStatus?: (status: string) => void,
  ): Promise<AgentResponse>;
  aiAsk(req: AskRequest, onDelta?: (delta: string) => void): Promise<AskResponse>;
  aiSynthesize(
    req: SynthesizeRequest,
    onDelta?: (delta: string) => void,
  ): Promise<AskResponse>;
  aiBatchTagPreview(req: BatchTagPreviewRequest): Promise<BatchTagCandidate[]>;
  aiBatchTagApply(req: BatchTagApplyRequest): Promise<number>;
  aiChatAction(req: ChatActionRequest): Promise<ChatActionResponse>;
  forkChat(
    chatId: string,
    targetNodeId?: string | null,
    newTitle?: string | null,
  ): Promise<string>;
  aiContinueChat(
    req: ContinueChatRequest,
    onDelta?: (delta: string) => void,
  ): Promise<ContinueChatResponse>;
  aiEmbeddingStatus(): Promise<EmbeddingStatus>;
  aiRebuildEmbeddings(): Promise<EmbeddingStatus>;
  listProjects(): Promise<ProjectSummary[]>;
  getProject(id: string): Promise<ProjectDetailResponse>;
  listProjectChats(id: string): Promise<ProjectChatItem[]>;
  createProject(input: CreateProjectInput): Promise<Project>;
  updateProject(id: string, input: UpdateProjectInput): Promise<Project>;
  deleteProject(id: string): Promise<boolean>;
  mergeProjects(sourceId: string, targetId: string): Promise<ProjectSummary>;
  pinChatToProject(projectId: string, chatId: string): Promise<ChatProjectLink>;
  unpinChatFromProject(projectId: string, chatId: string): Promise<boolean>;
  exportProjectObsidianZip(
    projectId: string,
    projectName: string,
    includeThinking?: boolean,
    includeImages?: boolean,
  ): Promise<void>;
  listInboxChats(limit?: number, offset?: number): Promise<InboxChatItem[]>;
  aiExtractPassports(
    onProgress?: (progress: ExtractPassportsProgress) => void,
  ): Promise<ExtractPassportsReport>;
  aiSynthesizeProjectsPreview(
    req?: SynthesizeProjectsRequest,
  ): Promise<ProjectSynthesisPreview>;
  aiSynthesizeProjectsApply(req: ApplySynthesisRequest): Promise<ApplySynthesisReport>;
  aiRouteChatToProject(chatId: string): Promise<RouteChatResult>;
  getAppVersion(): Promise<string | null>;
  checkAppUpdate(): Promise<AppUpdateInfo>;
  downloadAndInstallUpdate(apkUrl: string, apkSha256?: string | null): Promise<void>;
  openReleaseUrl(url: string): Promise<void>;
  onAppUpdateProgress(handler: (progress: AppUpdateProgress) => void): Promise<() => void>;
  setAudioPulseEnabled(enabled: boolean): Promise<boolean>;
  onAudioPulse(handler: (frame: AudioPulseFrame) => void): Promise<() => void>;
}

type AiStreamEvent =
  | { type: "delta"; text: string }
  | { type: "status"; text: string };

function aiStreamChannel(
  onDelta?: (delta: string) => void,
  onStatus?: (status: string) => void,
): Channel<AiStreamEvent> {
  const ch = new Channel<AiStreamEvent>();
  ch.onmessage = (evt) => {
    if (evt.type === "delta") onDelta?.(evt.text);
    else if (evt.type === "status") onStatus?.(evt.text);
  };
  return ch;
}

export class TauriApiClient implements ApiClient {
  getAppConfig(): Promise<AppConfig> {
    return invoke<AppConfig>("get_app_config");
  }

  setArchiveDir(path: string): Promise<AppConfig> {
    return invoke<AppConfig>("set_archive_dir", { path });
  }

  rebuildIndex(): Promise<SyncReport> {
    return invoke<SyncReport>("rebuild_index");
  }

  runArchiveDoctor(): Promise<ArchiveDoctorReport> {
    return invoke<ArchiveDoctorReport>("run_archive_doctor_cmd");
  }

  importGeminiFixture(path: string): Promise<ChatDocument> {
    return invoke<ChatDocument>("import_gemini_fixture", { path });
  }

  listChats(limit = 200, offset = 0): Promise<ChatSummaryItem[]> {
    return invoke<ChatSummaryItem[]>("list_chats", { limit, offset });
  }

  searchArchive(query: SearchQuery): Promise<SearchHit[]> {
    return invoke<SearchHit[]>("search_archive", { query });
  }

  getChat(chatId: string): Promise<GetChatResponse> {
    return invoke<GetChatResponse>("get_chat", { chatId });
  }

  saveAnnotation(annotation: ChatAnnotation): Promise<ChatAnnotation> {
    return invoke<ChatAnnotation>("save_annotation", { annotation });
  }

  listTags(): Promise<TagCount[]> {
    return invoke<TagCount[]>("list_tags");
  }

  exportChatMarkdown(
    chatId: string,
    targetPath: string,
    branchLeafId: string | null = null,
    includeThinking = true,
  ): Promise<string[]> {
    return invoke<string[]>("export_chat_markdown", {
      chatId,
      targetPath,
      branchLeafId,
      includeThinking,
    });
  }

  async downloadChatExport(
    chatId: string,
    format: "md" | "md-zip" | "html",
    includeThinking = true,
    _includeImages = true,
  ): Promise<void> {
    const ext = format === "html" ? "html" : format === "md-zip" ? "zip" : "md";
    const target = await this.pickSaveFile(`${chatId}.${ext}`, [ext]);
    if (!target) return;
    await this.exportChatMarkdown(chatId, target, null, includeThinking);
  }

  getWidgetSource(sha256: string): Promise<string> {
    return invoke<string>("get_widget_source", { sha256 });
  }

  reharvestChatWidgets(chatId: string): Promise<{ harvested: number }> {
    return invoke<{ harvested: number }>("reharvest_chat_widgets", { chatId });
  }

  refetchChatVideo(
    chatId: string,
    nodeId: string,
    attachmentId?: string | null,
  ): Promise<ChatDocument> {
    return invoke<ChatDocument>("refetch_chat_video", {
      chatId,
      nodeId,
      attachmentId: attachmentId ?? null,
    });
  }

  getMapRoute(from: string, to: string): Promise<MapRouteGeometry | null> {
    return invoke<MapRouteGeometry | null>("get_map_route", { from, to });
  }

  mapTileUrl(z: number, x: number, y: number): string {
    return `https://tile.openstreetmap.org/${z}/${x}/${y}.png`;
  }

  getMapTileDataUrl(z: number, x: number, y: number): Promise<string> {
    return invoke<string>("get_map_tile_data_url", { z, x, y });
  }

  getGraph(minWeight?: number): Promise<GraphData> {
    return invoke<GraphData>("get_graph", { minWeight: minWeight ?? null });
  }

  getStats(query?: StatsQuery): Promise<ArchiveStats> {
    return invoke<ArchiveStats>("get_archive_stats_cmd", {
      query: {
        provider: query?.provider ?? null,
        account_id: query?.account_id ?? null,
        tag: query?.tag ?? null,
        project_id: query?.project_id ?? null,
        date_from: query?.date_from ?? null,
        date_to: query?.date_to ?? null,
      },
    });
  }

  rebuildGraph(): Promise<number> {
    return invoke<number>("rebuild_graph");
  }

  listMedia(): Promise<MediaItem[]> {
    return invoke<MediaItem[]>("list_media");
  }

  async pickDirectory(title = tCore("pickArchiveFolder")): Promise<string | null> {
    const selected = await open({
      directory: true,
      multiple: false,
      title,
    });
    return typeof selected === "string" ? selected : null;
  }

  async pickFile(
    title = tCore("pickFile"),
    extensions: string[] = ["json"],
  ): Promise<string | null> {
    const selected = await open({
      directory: false,
      multiple: false,
      title,
      filters: [{ name: "Files", extensions }],
    });
    return typeof selected === "string" ? selected : null;
  }

  async pickSaveFile(
    defaultName: string,
    extensions: string[] = ["md"],
  ): Promise<string | null> {
    const selected = await save({
      defaultPath: defaultName,
      filters: [{ name: "Markdown", extensions }],
    });
    return typeof selected === "string" ? selected : null;
  }

  mediaUrl(relativePath: string): string {
    if (/^https?:\/\//i.test(relativePath)) {
      return relativePath;
    }
    const clean = relativePath.replace(/^\/+/, "");
    const encoded = clean
      .split("/")
      .map((seg) => encodeURIComponent(seg))
      .join("/");
    if (
      typeof navigator !== "undefined" &&
      (navigator.userAgent.includes("Windows") || navigator.userAgent.includes("Android"))
    ) {
      return `http://archive-media.localhost/${encoded}`;
    }
    return `archive-media://localhost/${encoded}`;
  }

  async onArchiveUpdated(
    handler: (event: IndexUpdateEvent) => void,
  ): Promise<() => void> {
    const unlisten = await listen<IndexUpdateEvent>("archive-updated", (e) => {
      handler(e.payload);
    });
    return unlisten;
  }

  getGeminiAuthStatus(): Promise<GeminiAuthStatus> {
    return invoke<GeminiAuthStatus>("check_gemini_auth");
  }

  openGeminiLogin(accountId?: string): Promise<void> {
    return invoke<void>("open_gemini_login", { accountId: accountId ?? null });
  }

  readonly hasGeminiPane =
    typeof navigator === "undefined" ||
    !/iPhone|iPad|iPod/i.test(navigator.userAgent);

  geminiOpen(
    request: GeminiPaneRequest,
    light: boolean,
    bounds: GeminiPaneBounds,
    decor: GeminiPaneDecor,
  ): Promise<void> {
    return invoke<void>("gemini_open", {
      externalId: request.externalId ?? null,
      newChat: request.newChat ?? false,
      accountId: request.accountId ?? null,
      light,
      bounds,
      decor,
    });
  }

  geminiSetBounds(bounds: GeminiPaneBounds): Promise<void> {
    return invoke<void>("gemini_set_bounds", { bounds });
  }

  geminiSetCovered(covered: boolean): Promise<void> {
    return invoke<void>("gemini_set_covered", { covered });
  }

  geminiSetHoles(holes: GeminiPaneHole[]): Promise<void> {
    return invoke<void>("gemini_set_holes", { holes });
  }

  geminiSetView(original: boolean, showNav: boolean): Promise<void> {
    return invoke<void>("gemini_set_view", { original, showNav });
  }

  geminiLeave(): Promise<void> {
    return invoke<void>("gemini_leave");
  }

  geminiSave(): Promise<GeminiSaveResult> {
    return invoke<GeminiSaveResult>("gemini_save");
  }

  onGeminiPaneEvent(handler: (event: GeminiPaneEvent) => void): Promise<() => void> {
    return listen<GeminiPaneEvent>("gemini-pane", (e) => handler(e.payload));
  }

  setWindowTheme(light: boolean): Promise<void> {
    return invoke<void>("set_window_theme", { light });
  }

  setGeminiManualCookies(
    cookieHeader: string,
    label?: string,
    newAccount?: boolean,
  ): Promise<GeminiAuthStatus> {
    return invoke<GeminiAuthStatus>("set_gemini_manual_cookies", {
      cookieHeader,
      label: label ?? null,
      newAccount: newAccount ?? false,
    });
  }

  listGoogleAccounts(): Promise<GoogleAccountSummary[]> {
    return invoke<GoogleAccountSummary[]>("list_google_accounts");
  }

  switchGoogleAccount(accountId: string): Promise<GoogleAccountSummary[]> {
    return invoke<GoogleAccountSummary[]>("switch_google_account", { accountId });
  }

  removeGoogleAccount(accountId: string): Promise<GoogleAccountSummary[]> {
    return invoke<GoogleAccountSummary[]>("remove_google_account", { accountId });
  }

  renameGoogleAccount(
    accountId: string,
    label: string,
  ): Promise<GoogleAccountSummary[]> {
    return invoke<GoogleAccountSummary[]>("rename_google_account", {
      accountId,
      label,
    });
  }

  listProviderAccounts(provider: string): Promise<ProviderAccountSummary[]> {
    return invoke<ProviderAccountSummary[]>("list_provider_accounts_cmd", {
      provider,
    });
  }

  upsertProviderAccount(
    provider: string,
    input: UpsertProviderAccountInput,
  ): Promise<ProviderAccountSummary> {
    return invoke<ProviderAccountSummary>("upsert_provider_account_cmd", {
      provider,
      accountId: input.account_id,
      label: input.label,
      cookieHeader: input.cookie_header,
      token: input.token,
      userAgent: input.user_agent,
      setActive: input.set_active ?? true,
    });
  }

  activateProviderAccount(
    provider: string,
    accountId: string,
  ): Promise<ProviderAccountSummary[]> {
    return invoke<ProviderAccountSummary[]>("set_active_provider_account_cmd", {
      provider,
      accountId,
    });
  }

  renameProviderAccount(
    provider: string,
    accountId: string,
    label: string,
  ): Promise<ProviderAccountSummary[]> {
    return invoke<ProviderAccountSummary[]>("rename_provider_account_cmd", {
      provider,
      accountId,
      label,
    });
  }

  removeProviderAccount(
    provider: string,
    accountId: string,
  ): Promise<ProviderAccountSummary[]> {
    return invoke<ProviderAccountSummary[]>("remove_provider_account_cmd", {
      provider,
      accountId,
    });
  }

  logoutGemini(): Promise<void> {
    return invoke<void>("logout_gemini");
  }

  getChatGptAuthStatus(): Promise<ChatGptAuthStatus> {
    return invoke<ChatGptAuthStatus>("check_chatgpt_auth");
  }

  openChatGptLogin(): Promise<void> {
    return invoke<void>("open_chatgpt_login");
  }

  setChatGptManualAuth(
    cookieHeader: string,
    accessToken?: string,
    userAgent?: string,
  ): Promise<ChatGptAuthStatus> {
    return invoke<ChatGptAuthStatus>("set_chatgpt_manual_auth", {
      cookieHeader,
      accessToken: accessToken ?? null,
      userAgent: userAgent ?? null,
    });
  }

  logoutChatGpt(): Promise<void> {
    return invoke<void>("logout_chatgpt");
  }

  startChatGptSync(fullResync = false): Promise<GeminiSyncProgress> {
    return invoke<GeminiSyncProgress>("start_chatgpt_sync", { fullResync }).then(
      () => ({
        phase: "done",
        current: 0,
        total: 0,
        imported: 0,
        skipped: 0,
        errors: 0,
        chat_title: null,
        last_error: null,
        provider: "chatgpt",
      }),
    );
  }

  cancelChatGptSync(): Promise<void> {
    return invoke<void>("cancel_chatgpt_sync");
  }

  importChatGptJson(jsonText: string): Promise<ImportChatGptJsonResult> {
    return invoke<ImportChatGptJsonResult>("import_chatgpt_json", { jsonText });
  }

  async importChatGptZip(file: File): Promise<ImportChatGptJsonResult> {
    throw new Error(`ZIP import requires a native file path on desktop (${file.name})`);
  }

  importChatGptFile(filePath: string): Promise<ImportChatGptJsonResult> {
    return invoke<ImportChatGptJsonResult>("import_chatgpt_file", { filePath });
  }

  getDeepSeekAuthStatus(): Promise<DeepSeekAuthStatus> {
    return invoke<DeepSeekAuthStatus>("check_deepseek_auth");
  }

  openDeepSeekLogin(): Promise<void> {
    return invoke<void>("open_deepseek_login");
  }

  setDeepSeekManualAuth(
    cookieHeader: string,
    bearerToken?: string,
    userAgent?: string,
  ): Promise<DeepSeekAuthStatus> {
    return invoke<DeepSeekAuthStatus>("set_deepseek_manual_auth", {
      cookieHeader,
      bearerToken: bearerToken ?? null,
      userAgent: userAgent ?? null,
    });
  }

  logoutDeepSeek(): Promise<void> {
    return invoke<void>("logout_deepseek");
  }

  startDeepSeekSync(fullResync = false): Promise<GeminiSyncProgress> {
    return invoke<void>("start_deepseek_sync", { fullResync }).then(() => ({
      phase: "done",
      current: 0,
      total: 0,
      imported: 0,
      skipped: 0,
      errors: 0,
      chat_title: null,
      last_error: null,
      provider: "deepseek",
    }));
  }

  cancelDeepSeekSync(): Promise<void> {
    return invoke<void>("cancel_deepseek_sync");
  }

  getPerplexityAuthStatus(): Promise<PerplexityAuthStatus> {
    return invoke<PerplexityAuthStatus>("check_perplexity_auth");
  }

  openPerplexityLogin(): Promise<void> {
    return invoke<void>("open_perplexity_login");
  }

  setPerplexityManualAuth(
    cookieHeader: string,
    userAgent?: string,
  ): Promise<PerplexityAuthStatus> {
    return invoke<PerplexityAuthStatus>("set_perplexity_manual_auth", {
      cookieHeader,
      userAgent: userAgent ?? null,
    });
  }

  logoutPerplexity(): Promise<void> {
    return invoke<void>("logout_perplexity");
  }

  startPerplexitySync(fullResync = false): Promise<GeminiSyncProgress> {
    return invoke<void>("start_perplexity_sync", { fullResync }).then(() => ({
      phase: "done",
      current: 0,
      total: 0,
      imported: 0,
      skipped: 0,
      errors: 0,
      chat_title: null,
      last_error: null,
      provider: "perplexity",
    }));
  }

  cancelPerplexitySync(): Promise<void> {
    return invoke<void>("cancel_perplexity_sync");
  }

  importDeepSeekJson(jsonText: string): Promise<ImportChatGptJsonResult> {
    return invoke<ImportChatGptJsonResult>("import_deepseek_json", { jsonText });
  }

  importPerplexityJson(jsonText: string): Promise<ImportChatGptJsonResult> {
    return invoke<ImportChatGptJsonResult>("import_perplexity_json", { jsonText });
  }

  getGrokAuthStatus(): Promise<PerplexityAuthStatus> {
    return invoke<PerplexityAuthStatus>("check_grok_auth");
  }

  openGrokLogin(): Promise<void> {
    return invoke<void>("open_grok_login");
  }

  setGrokManualAuth(cookieHeader: string, userAgent?: string): Promise<PerplexityAuthStatus> {
    return invoke<PerplexityAuthStatus>("set_grok_manual_auth", {
      cookieHeader,
      userAgent: userAgent ?? null,
    });
  }

  logoutGrok(): Promise<void> {
    return invoke<void>("logout_grok");
  }

  startGrokSync(fullResync = false): Promise<GeminiSyncProgress> {
    return invoke<void>("start_grok_sync", { fullResync }).then(() => ({
      phase: "listing",
      current: 0,
      total: 0,
      imported: 0,
      skipped: 0,
      errors: 0,
      chat_title: null,
      last_error: null,
      provider: "grok",
    }));
  }

  cancelGrokSync(): Promise<void> {
    return invoke<void>("cancel_grok_sync");
  }

  importGrokJson(jsonText: string): Promise<ImportChatGptJsonResult> {
    return invoke<ImportChatGptJsonResult>("import_grok_json", { jsonText });
  }

  async importGrokZip(file: File): Promise<ImportChatGptJsonResult> {
    throw new Error(`ZIP import requires a native file path on desktop (${file.name})`);
  }

  importGrokFile(filePath: string): Promise<ImportChatGptJsonResult> {
    return invoke<ImportChatGptJsonResult>("import_grok_file", { filePath });
  }

  listProviders(): Promise<ProvidersSnapshot> {
    return invoke<ProvidersSnapshot>("list_providers");
  }

  checkProvidersHealth(): Promise<AccountHealthStatus[]> {
    return invoke<AccountHealthStatus[]>("check_providers_health");
  }

  openProviderLogin(provider: string, accountId?: string): Promise<void> {
    return invoke<void>("open_provider_login", { provider, accountId: accountId ?? null });
  }

  startProviderSync(
    provider: string,
    options: boolean | StartSyncOptions = false,
  ): Promise<GeminiSyncProgress> {
    const fullResync =
      typeof options === "boolean"
        ? options
        : Boolean(options.fullResync || options.mode === "full");
    const mode =
      typeof options === "boolean"
        ? options
          ? "full"
          : "smart"
        : (options.mode ?? (options.fullResync ? "full" : "smart"));
    const sources =
      typeof options === "boolean" ? undefined : options.sources;
    return invoke<void>("start_provider_sync", {
      provider,
      fullResync,
      mode,
      sources: sources ?? null,
    }).then(() => ({
      phase: "done",
      current: 0,
      total: 0,
      imported: 0,
      skipped: 0,
      errors: 0,
      chat_title: null,
      last_error: null,
      provider,
    }));
  }

  cancelProviderSync(_provider: string): Promise<void> {
    return invoke<void>("cancel_provider_sync");
  }

  getAutoSyncStatus(): Promise<AutoSyncStatus> {
    return invoke<AutoSyncStatus>("get_auto_sync_status");
  }

  saveAutoSyncConfig(config: AutoSyncConfig): Promise<AutoSyncStatus> {
    return invoke<AutoSyncStatus>("save_auto_sync_config_cmd", { config });
  }

  triggerAutoSyncNow(): Promise<AutoSyncStatus> {
    return invoke<AutoSyncStatus>("trigger_auto_sync_now");
  }

  startGeminiSync(
    options: boolean | StartSyncOptions = false,
  ): Promise<GeminiSyncProgress> {
    const fullResync =
      typeof options === "boolean"
        ? options
        : Boolean(options.fullResync || options.mode === "full");
    const mode =
      typeof options === "boolean"
        ? (options ? "full" : "smart")
        : (options.mode ?? (options.fullResync ? "full" : "smart"));
    const sources =
      typeof options === "boolean"
        ? ["all"]
        : (options.sources ?? ["all"]);
    return invoke<GeminiSyncProgress>("start_gemini_sync", {
      fullResync,
      mode,
      sources,
    });
  }

  startMyActivitySync(): Promise<GeminiSyncProgress> {
    return invoke<GeminiSyncProgress>("start_myactivity_sync");
  }

  cancelGeminiSync(): Promise<void> {
    return invoke<void>("cancel_gemini_sync");
  }

  getCloudSyncSnapshot(): Promise<CloudSyncSnapshot> {
    return invoke<CloudSyncSnapshot>("get_cloud_sync_snapshot");
  }

  saveCloudSyncConfig(config: CloudSyncConfig): Promise<CloudSyncSnapshot> {
    return invoke<CloudSyncSnapshot>("save_cloud_sync_config_cmd", { config });
  }

  filenSignIn(email: string, password: string, twoFactorCode: string): Promise<CloudSyncSnapshot> {
    return invoke<CloudSyncSnapshot>("filen_sign_in_cmd", { email, password, twoFactorCode });
  }

  webdavSignIn(
    provider: "webdav" | "nextcloud",
    baseUrl: string,
    username: string,
    password: string,
    rootPath: string,
  ): Promise<CloudSyncSnapshot> {
    return invoke<CloudSyncSnapshot>("webdav_sign_in_cmd", {
      provider,
      baseUrl,
      username,
      password,
      rootPath,
    });
  }

  seafileSignIn(
    serverUrl: string,
    username: string,
    password: string,
    twoFactorCode: string,
  ): Promise<CloudSyncSnapshot> {
    return invoke<CloudSyncSnapshot>("seafile_sign_in_cmd", {
      serverUrl,
      username,
      password,
      twoFactorCode,
    });
  }

  cloudOAuthStart(
    provider: "dropbox" | "gdrive",
    clientId: string,
    clientSecret?: string,
    redirectUri?: string,
  ): Promise<CloudOAuthStartResult> {
    return invoke<CloudOAuthStartResult>("cloud_oauth_start_cmd", {
      provider,
      clientId,
      clientSecret: clientSecret || null,
      redirectUri: redirectUri || null,
    });
  }

  cloudOAuthComplete(
    provider: "dropbox" | "gdrive",
    codeOrUrl: string,
  ): Promise<CloudSyncSnapshot> {
    return invoke<CloudSyncSnapshot>("cloud_oauth_complete_cmd", {
      provider,
      codeOrUrl,
    });
  }

  cloudSignOut(provider: string): Promise<CloudSyncSnapshot> {
    return invoke<CloudSyncSnapshot>("cloud_sign_out_cmd", { provider });
  }

  cloudListFolders(provider: string, parentId: string): Promise<RemoteCloudFolder[]> {
    return invoke<RemoteCloudFolder[]>("cloud_list_folders_cmd", { provider, parentId });
  }

  cloudCreateFolder(provider: string, parentId: string, name: string): Promise<string> {
    return invoke<string>("cloud_create_folder_cmd", { provider, parentId, name });
  }

  cloudSyncNow(): Promise<StartCloudSyncResponse> {
    return invoke<StartCloudSyncResponse>("cloud_sync_now_cmd");
  }

  cloudCancelSync(): Promise<CloudSyncSnapshot> {
    return invoke<CloudSyncSnapshot>("cloud_cancel_sync_cmd");
  }

  async onCloudSyncProgress(
    handler: (progress: CloudSyncProgress) => void,
  ): Promise<() => void> {
    const unlisten = await listen<CloudSyncProgress>(
      "cloud-sync-progress",
      (e) => {
        handler(e.payload);
      },
    );
    return unlisten;
  }

  togglePinChat(chatId: string, pinned: boolean): Promise<void> {
    return invoke<void>("toggle_pin_chat", { chatId, pinned });
  }

  async onSyncProgress(
    handler: (progress: GeminiSyncProgress) => void,
  ): Promise<() => void> {
    const unlisten = await listen<GeminiSyncProgress>(
      "gemini-sync-progress",
      (e) => {
        handler(e.payload);
      },
    );
    return unlisten;
  }

  async onAuthUpdated(handler: () => void): Promise<() => void> {
    const unlisten = await listen("gemini-auth-updated", () => {
      handler();
    });
    return unlisten;
  }

  getAiConfig(): Promise<AiConfig> {
    return invoke<AiConfig>("get_ai_config");
  }

  saveAiConfig(config: AiConfig): Promise<AiConfig> {
    return invoke<AiConfig>("save_ai_config", { config });
  }

  getMcpServers(): Promise<McpGatewayView> {
    return invoke<McpGatewayView>("get_mcp_servers");
  }

  saveMcpServers(config: McpGatewayConfig): Promise<McpGatewayView> {
    return invoke<McpGatewayView>("save_mcp_servers", { config });
  }

  probeMcpServer(id: string): Promise<McpToolInfo[]> {
    return invoke<McpToolInfo[]>("probe_mcp_server", { id });
  }

  listAiModels(profile: AiProviderProfile): Promise<string[]> {
    return invoke<string[]>("list_ai_models", { profile });
  }

  getCliAgents(): Promise<CliAgentsView> {
    return invoke<CliAgentsView>("get_cli_agents");
  }

  installCliAgent(agent: CliAgentId): Promise<CliAgentStatus> {
    return invoke<CliAgentStatus>("install_cli_agent", { agent });
  }

  loginCliAgent(agent: CliAgentId, accountId?: string | null): Promise<void> {
    return invoke<void>("login_cli_agent", { agent, accountId: accountId ?? null });
  }

  logoutCliAgent(agent: CliAgentId, accountId?: string | null): Promise<void> {
    return invoke<void>("logout_cli_agent", { agent, accountId: accountId ?? null });
  }

  removeCliAccountData(agent: CliAgentId, accountId: string): Promise<void> {
    return invoke<void>("remove_cli_account_data", { agent, accountId });
  }

  cliAgentChat(
    req: CliChatRequest,
    onDelta?: (delta: string) => void,
    onStatus?: (status: string) => void,
  ): Promise<ContinueChatResponse> {
    return invoke<ContinueChatResponse>("cli_agent_chat", {
      req,
      onEvent: aiStreamChannel(onDelta, onStatus),
    });
  }

  aiAgent(
    req: AgentRequest,
    onDelta?: (delta: string) => void,
    onStatus?: (status: string) => void,
  ): Promise<AgentResponse> {
    return invoke<AgentResponse>("ai_agent", {
      req,
      onEvent: aiStreamChannel(onDelta, onStatus),
    });
  }

  aiAsk(
    req: AskRequest,
    onDelta?: (delta: string) => void,
  ): Promise<AskResponse> {
    return invoke<AskResponse>("ai_ask", {
      req,
      onEvent: aiStreamChannel(onDelta),
    });
  }

  aiSynthesize(
    req: SynthesizeRequest,
    onDelta?: (delta: string) => void,
  ): Promise<AskResponse> {
    return invoke<AskResponse>("ai_synthesize", {
      req,
      onEvent: aiStreamChannel(onDelta),
    });
  }

  aiBatchTagPreview(req: BatchTagPreviewRequest): Promise<BatchTagCandidate[]> {
    return invoke<BatchTagCandidate[]>("ai_batch_tag_preview", { req });
  }

  aiBatchTagApply(req: BatchTagApplyRequest): Promise<number> {
    return invoke<number>("ai_batch_tag_apply", { req });
  }

  aiChatAction(req: ChatActionRequest): Promise<ChatActionResponse> {
    return invoke<ChatActionResponse>("ai_chat_action", { req });
  }

  forkChat(
    chatId: string,
    targetNodeId?: string | null,
    newTitle?: string | null,
  ): Promise<string> {
    return invoke<string>("fork_chat_cmd", {
      chatId,
      targetNodeId: targetNodeId ?? null,
      newTitle: newTitle ?? null,
    });
  }

  aiContinueChat(
    req: ContinueChatRequest,
    onDelta?: (delta: string) => void,
  ): Promise<ContinueChatResponse> {
    return invoke<ContinueChatResponse>("ai_continue_chat", {
      req,
      onEvent: aiStreamChannel(onDelta),
    });
  }

  aiEmbeddingStatus(): Promise<EmbeddingStatus> {
    return invoke<EmbeddingStatus>("ai_embedding_status");
  }

  aiRebuildEmbeddings(): Promise<EmbeddingStatus> {
    return invoke<EmbeddingStatus>("ai_rebuild_embeddings");
  }

  listProjects(): Promise<ProjectSummary[]> {
    return invoke<ProjectSummary[]>("list_projects_cmd");
  }

  getProject(id: string): Promise<ProjectDetailResponse> {
    return invoke<ProjectDetailResponse>("get_project_cmd", { id });
  }

  listProjectChats(id: string): Promise<ProjectChatItem[]> {
    return invoke<ProjectChatItem[]>("list_project_chats_cmd", { id });
  }

  createProject(input: CreateProjectInput): Promise<Project> {
    return invoke<Project>("create_project_cmd", { input });
  }

  updateProject(id: string, input: UpdateProjectInput): Promise<Project> {
    return invoke<Project>("update_project_cmd", { id, input });
  }

  deleteProject(id: string): Promise<boolean> {
    return invoke<boolean>("delete_project_cmd", { id });
  }

  mergeProjects(sourceId: string, targetId: string): Promise<ProjectSummary> {
    return invoke<ProjectSummary>("merge_projects_cmd", { sourceId, targetId });
  }

  pinChatToProject(projectId: string, chatId: string): Promise<ChatProjectLink> {
    return invoke<ChatProjectLink>("pin_chat_to_project_cmd", { projectId, chatId });
  }

  unpinChatFromProject(projectId: string, chatId: string): Promise<boolean> {
    return invoke<boolean>("unpin_chat_from_project_cmd", { projectId, chatId });
  }

  async exportProjectObsidianZip(
    projectId: string,
    projectName: string,
    includeThinking = true,
    includeImages = true,
  ): Promise<void> {
    const safeName = projectName.replace(/[^\p{L}\p{N}_-]+/gu, "_").slice(0, 48) || projectId;
    const target = await save({
      defaultPath: `${safeName}.zip`,
      filters: [{ name: "Obsidian ZIP", extensions: ["zip"] }],
    });
    if (!target) return;
    await invoke("export_project_obsidian_zip_cmd", {
      id: projectId,
      targetPath: target,
      includeThinking,
      includeImages,
    });
  }

  listInboxChats(limit = 200, offset = 0): Promise<InboxChatItem[]> {
    return invoke<InboxChatItem[]>("list_inbox_chats_cmd", { limit, offset });
  }

  async aiExtractPassports(
    onProgress?: (progress: ExtractPassportsProgress) => void,
  ): Promise<ExtractPassportsReport> {
    const unlisten = onProgress
      ? await listen<ExtractPassportsProgress>("ai-passports-progress", (e) =>
          onProgress(e.payload),
        )
      : null;
    try {
      return await invoke<ExtractPassportsReport>("ai_extract_passports_cmd");
    } finally {
      unlisten?.();
    }
  }

  aiSynthesizeProjectsPreview(
    req?: SynthesizeProjectsRequest,
  ): Promise<ProjectSynthesisPreview> {
    return invoke<ProjectSynthesisPreview>("ai_synthesize_projects_preview_cmd", {
      req: req ?? null,
    });
  }

  aiSynthesizeProjectsApply(req: ApplySynthesisRequest): Promise<ApplySynthesisReport> {
    return invoke<ApplySynthesisReport>("ai_synthesize_projects_apply_cmd", { req });
  }

  aiRouteChatToProject(chatId: string): Promise<RouteChatResult> {
    return invoke<RouteChatResult>("ai_route_chat_to_project_cmd", { chatId });
  }

  getAppVersion(): Promise<string | null> {
    return invoke<string>("get_app_version");
  }

  checkAppUpdate(): Promise<AppUpdateInfo> {
    return invoke<AppUpdateInfo>("check_app_update");
  }

  downloadAndInstallUpdate(apkUrl: string, apkSha256?: string | null): Promise<void> {
    return invoke<void>("download_and_install_update", {
      apkUrl,
      apkSha256: apkSha256 ?? null,
    });
  }

  openReleaseUrl(url: string): Promise<void> {
    return invoke<void>("open_release_url", { url });
  }

  async onAppUpdateProgress(
    handler: (progress: AppUpdateProgress) => void,
  ): Promise<() => void> {
    const unlisten = await listen<AppUpdateProgress>("app-update-progress", (e) => {
      handler(e.payload);
    });
    return unlisten;
  }

  setAudioPulseEnabled(enabled: boolean): Promise<boolean> {
    return invoke<boolean>("set_audio_pulse_enabled", { enabled }).catch(() => false);
  }

  async onAudioPulse(handler: (frame: AudioPulseFrame) => void): Promise<() => void> {
    const onDom = (e: Event) => {
      const detail = (e as CustomEvent<AudioPulseFrame>).detail;
      if (detail) handler(detail);
    };
    window.addEventListener("connectome-audio-pulse", onDom);
    const unlisten = await listen<AudioPulseFrame>("audio-pulse", (e) => {
      handler(e.payload);
    });
    return () => {
      window.removeEventListener("connectome-audio-pulse", onDom);
      unlisten();
    };
  }
}

export const API_TOKEN_STORAGE_KEY = "connectome_api_token";
export const AUTH_REQUIRED_EVENT = "connectome-auth-required";

export function getStoredApiToken(): string {
  if (typeof window === "undefined") return "";
  return window.localStorage.getItem(API_TOKEN_STORAGE_KEY) ?? "";
}

export function setStoredApiToken(token: string): void {
  if (typeof window === "undefined") return;
  const trimmed = token.trim();
  if (trimmed) {
    window.localStorage.setItem(API_TOKEN_STORAGE_KEY, trimmed);
  } else {
    window.localStorage.removeItem(API_TOKEN_STORAGE_KEY);
  }
}

/**
 * HTTP/SSE client for `crates/server` (headless web mode & mobile PWA).
 */
export class HttpApiClient implements ApiClient {
  private readonly baseUrl: string;
  private eventSource: EventSource | null = null;
  private eventSourceToken = "";
  private archiveListeners = new Set<(event: IndexUpdateEvent) => void>();
  private syncListeners = new Set<(progress: GeminiSyncProgress) => void>();
  private cloudSyncListeners = new Set<(progress: CloudSyncProgress) => void>();

  constructor(baseUrl = "") {
    this.baseUrl = baseUrl.replace(/\/+$/, "");
  }

  private async request<T>(path: string, init?: RequestInit): Promise<T> {
    const token = getStoredApiToken();
    const headers: Record<string, string> = {
      "Content-Type": "application/json",
      ...((init?.headers as Record<string, string> | undefined) ?? {}),
    };
    if (token) {
      headers.Authorization = `Bearer ${token}`;
    }

    const resp = await fetch(`${this.baseUrl}${path}`, {
      ...init,
      headers,
    });

    if (resp.status === 401 && typeof window !== "undefined") {
      window.dispatchEvent(new CustomEvent(AUTH_REQUIRED_EVENT));
    }
    if (!resp.ok) {
      throw new Error(`HTTP ${resp.status}: ${await resp.text()}`);
    }
    return (await resp.json()) as T;
  }

  private ensureEventSource(): void {
    if (typeof window === "undefined" || typeof EventSource === "undefined") return;
    const token = getStoredApiToken();
    if (this.eventSource && this.eventSourceToken === token) {
      return;
    }
    if (this.eventSource) {
      this.eventSource.close();
      this.eventSource = null;
    }

    const qs = token ? `?token=${encodeURIComponent(token)}` : "";
    const es = new EventSource(`${this.baseUrl}/api/v1/events${qs}`);
    es.addEventListener("archive-updated", (e: MessageEvent) => {
      try {
        const payload = JSON.parse(e.data) as IndexUpdateEvent;
        this.archiveListeners.forEach((cb) => cb(payload));
      } catch {
        // ignore malformed SSE payload
      }
    });
    es.addEventListener("gemini-sync-progress", (e: MessageEvent) => {
      try {
        const payload = JSON.parse(e.data) as GeminiSyncProgress;
        this.syncListeners.forEach((cb) => cb(payload));
      } catch {
        // ignore malformed SSE payload
      }
    });
    es.addEventListener("cloud-sync-progress", (e: MessageEvent) => {
      try {
        const payload = JSON.parse(e.data) as CloudSyncProgress;
        this.cloudSyncListeners.forEach((cb) => cb(payload));
      } catch {
        // ignore malformed SSE payload
      }
    });
    this.eventSource = es;
    this.eventSourceToken = token;
  }

  private cleanupEventSourceIfIdle(): void {
    if (
      this.archiveListeners.size === 0 &&
      this.syncListeners.size === 0 &&
      this.cloudSyncListeners.size === 0 &&
      this.eventSource
    ) {
      this.eventSource.close();
      this.eventSource = null;
    }
  }

  getAppConfig(): Promise<AppConfig> {
    return this.request<AppConfig>("/api/v1/config");
  }

  setArchiveDir(path: string): Promise<AppConfig> {
    return this.request<AppConfig>("/api/v1/config", {
      method: "POST",
      body: JSON.stringify({ archive_dir: path }),
    });
  }

  rebuildIndex(): Promise<SyncReport> {
    return this.request<SyncReport>("/api/v1/index/rebuild", { method: "POST" });
  }

  runArchiveDoctor(): Promise<ArchiveDoctorReport> {
    return this.request<ArchiveDoctorReport>("/api/v1/archive/doctor");
  }

  importGeminiFixture(path: string): Promise<ChatDocument> {
    return this.request<ChatDocument>("/api/v1/import/gemini-fixture", {
      method: "POST",
      body: JSON.stringify({ path }),
    });
  }

  listChats(limit = 200, offset = 0): Promise<ChatSummaryItem[]> {
    return this.request<ChatSummaryItem[]>(
      `/api/v1/chats?limit=${limit}&offset=${offset}`,
    );
  }

  searchArchive(query: SearchQuery): Promise<SearchHit[]> {
    return this.request<SearchHit[]>("/api/v1/search", {
      method: "POST",
      body: JSON.stringify(query),
    });
  }

  getChat(chatId: string): Promise<GetChatResponse> {
    return this.request<GetChatResponse>(
      `/api/v1/chats/${encodeURIComponent(chatId)}`,
    );
  }

  saveAnnotation(annotation: ChatAnnotation): Promise<ChatAnnotation> {
    return this.request<ChatAnnotation>(
      `/api/v1/chats/${encodeURIComponent(annotation.chat_id)}/annotation`,
      {
        method: "POST",
        body: JSON.stringify(annotation),
      },
    );
  }

  listTags(): Promise<TagCount[]> {
    return this.request<TagCount[]>("/api/v1/tags");
  }

  async exportChatMarkdown(
    chatId: string,
    _targetPath: string,
    _branchLeafId: string | null = null,
    includeThinking = true,
  ): Promise<string[]> {
    await this.downloadChatExport(chatId, "md", includeThinking, true);
    return [`${chatId}.md`];
  }

  async downloadChatExport(
    chatId: string,
    format: "md" | "md-zip" | "html",
    includeThinking = true,
    includeImages = true,
  ): Promise<void> {
    const token = getStoredApiToken();
    const headers: Record<string, string> = {};
    if (token) {
      headers.Authorization = `Bearer ${token}`;
    }
    const url = `/api/v1/chats/${encodeURIComponent(chatId)}/export?format=${format}&thinking=${includeThinking}&images=${includeImages}`;
    const res = await fetch(url, { headers });
    if (res.status === 401) {
      window.dispatchEvent(new CustomEvent(AUTH_REQUIRED_EVENT));
      throw new Error(tCore("authTokenRequired"));
    }
    if (!res.ok) {
      throw new Error(tCore("exportError", { status: res.status }));
    }
    const blob = await res.blob();
    const ext = format === "html" ? "html" : format === "md-zip" ? "zip" : "md";
    const disp = res.headers.get("Content-Disposition");
    const match = disp?.match(/filename="([^"]+)"/);
    const filename = match?.[1] ?? `${chatId}.${ext}`;
    const objUrl = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = objUrl;
    a.download = filename;
    a.click();
    URL.revokeObjectURL(objUrl);
  }

  getWidgetSource(sha256: string): Promise<string> {
    return this.request<string>(
      `/api/v1/widgets/${encodeURIComponent(sha256)}/source`,
    );
  }

  reharvestChatWidgets(chatId: string): Promise<{ harvested: number }> {
    return this.request<{ harvested: number }>(
      `/api/v1/chats/${encodeURIComponent(chatId)}/reharvest-widgets`,
      { method: "POST" },
    );
  }

  refetchChatVideo(
    chatId: string,
    nodeId: string,
    attachmentId?: string | null,
  ): Promise<ChatDocument> {
    return this.request<ChatDocument>(
      `/api/v1/chats/${encodeURIComponent(chatId)}/refetch-video`,
      {
        method: "POST",
        body: JSON.stringify({
          node_id: nodeId,
          attachment_id: attachmentId ?? null,
        }),
      },
    );
  }

  getMapRoute(from: string, to: string): Promise<MapRouteGeometry | null> {
    const qs = new URLSearchParams({ from, to }).toString();
    return this.request<MapRouteGeometry | null>(`/api/v1/maps/route?${qs}`);
  }

  mapTileUrl(z: number, x: number, y: number): string {
    const token = getStoredApiToken();
    const qs = token ? `?token=${encodeURIComponent(token)}` : "";
    return `${this.baseUrl}/api/v1/maps/tile/${z}/${x}/${y}.png${qs}`;
  }

  getGraph(minWeight?: number): Promise<GraphData> {
    const qs = minWeight !== undefined ? `?min_weight=${minWeight}` : "";
    return this.request<GraphData>(`/api/v1/graph${qs}`);
  }

  getStats(query?: StatsQuery): Promise<ArchiveStats> {
    const params = new URLSearchParams();
    if (query?.provider) params.set("provider", query.provider);
    if (query?.account_id) params.set("account_id", query.account_id);
    if (query?.tag) params.set("tag", query.tag);
    if (query?.project_id) params.set("project_id", query.project_id);
    if (query?.date_from) params.set("date_from", query.date_from);
    if (query?.date_to) params.set("date_to", query.date_to);
    const qs = params.toString();
    return this.request<ArchiveStats>(`/api/v1/stats${qs ? `?${qs}` : ""}`);
  }

  rebuildGraph(): Promise<number> {
    return this.request<number>("/api/v1/graph/rebuild", { method: "POST" });
  }

  listMedia(): Promise<MediaItem[]> {
    return this.request<MediaItem[]>("/api/v1/media");
  }

  async pickDirectory(): Promise<string | null> {
    return null;
  }

  async pickFile(): Promise<string | null> {
    return null;
  }

  async pickSaveFile(defaultName: string): Promise<string | null> {
    return defaultName;
  }

  mediaUrl(relativePath: string): string {
    if (/^https?:\/\//i.test(relativePath)) {
      return relativePath;
    }
    const clean = relativePath.replace(/^\/+/, "");
    const token = getStoredApiToken();
    const qs = token ? `?token=${encodeURIComponent(token)}` : "";
    return `${this.baseUrl}/api/v1/media/${encodeURI(clean)}${qs}`;
  }

  async onArchiveUpdated(
    handler: (event: IndexUpdateEvent) => void,
  ): Promise<() => void> {
    this.archiveListeners.add(handler);
    this.ensureEventSource();
    return () => {
      this.archiveListeners.delete(handler);
      this.cleanupEventSourceIfIdle();
    };
  }

  getGeminiAuthStatus(): Promise<GeminiAuthStatus> {
    return this.request<GeminiAuthStatus>("/api/v1/sync/gemini/auth");
  }

  readonly hasGeminiPane = false;

  geminiOpen(): Promise<void> {
    return Promise.reject(new Error(tCore("geminiEmbeddedDesktopOnly")));
  }

  async geminiSetBounds(): Promise<void> {}
  async geminiSetCovered(): Promise<void> {}
  async geminiSetHoles(): Promise<void> {}
  async geminiSetView(): Promise<void> {}
  async geminiLeave(): Promise<void> {}
  async setWindowTheme(): Promise<void> {}

  geminiSave(): Promise<GeminiSaveResult> {
    return Promise.reject(new Error(tCore("geminiSaveDesktopOnly")));
  }

  async onGeminiPaneEvent(): Promise<() => void> {
    return () => {};
  }

  private async runServerCdpLogin(provider: string, accountId?: string): Promise<void> {
    const start = await this.request<CdpLoginStatus>(
      `/api/v1/sync/provider/${encodeURIComponent(provider)}/login`,
      {
        method: "POST",
        body: JSON.stringify({ account_id: accountId ?? null }),
      },
    );
    if (start.state === "success") return;
    if (start.state === "error") {
      throw new Error(start.message || tCore("loginError", { provider }));
    }
    const deadline = Date.now() + 210_000;
    while (Date.now() < deadline) {
      await new Promise((r) => setTimeout(r, 1500));
      const status = await this.request<CdpLoginStatus>(
        `/api/v1/sync/provider/${encodeURIComponent(provider)}/login/status`,
      );
      if (status.state === "success") return;
      if (status.state === "error") {
        throw new Error(status.message || tCore("loginError", { provider }));
      }
    }
    throw new Error(tCore("loginTimeoutCdp", { provider }));
  }

  openGeminiLogin(accountId?: string): Promise<void> {
    return this.runServerCdpLogin("gemini", accountId);
  }

  setGeminiManualCookies(
    cookieHeader: string,
    label?: string,
    newAccount?: boolean,
  ): Promise<GeminiAuthStatus> {
    return this.request<GeminiAuthStatus>("/api/v1/sync/gemini/cookies", {
      method: "POST",
      body: JSON.stringify({
        cookie_header: cookieHeader,
        label: label ?? null,
        new_account: newAccount ?? false,
      }),
    });
  }

  listGoogleAccounts(): Promise<GoogleAccountSummary[]> {
    return this.request<GoogleAccountSummary[]>("/api/v1/sync/gemini/accounts");
  }

  switchGoogleAccount(accountId: string): Promise<GoogleAccountSummary[]> {
    return this.request<GoogleAccountSummary[]>(
      "/api/v1/sync/gemini/accounts/switch",
      {
        method: "POST",
        body: JSON.stringify({ account_id: accountId }),
      },
    );
  }

  removeGoogleAccount(accountId: string): Promise<GoogleAccountSummary[]> {
    return this.request<GoogleAccountSummary[]>(
      "/api/v1/sync/gemini/accounts/remove",
      {
        method: "POST",
        body: JSON.stringify({ account_id: accountId }),
      },
    );
  }

  renameGoogleAccount(
    accountId: string,
    label: string,
  ): Promise<GoogleAccountSummary[]> {
    return this.request<GoogleAccountSummary[]>(
      "/api/v1/sync/gemini/accounts/rename",
      {
        method: "POST",
        body: JSON.stringify({ account_id: accountId, label }),
      },
    );
  }

  listProviderAccounts(provider: string): Promise<ProviderAccountSummary[]> {
    return this.request<ProviderAccountSummary[]>(
      `/api/v1/sync/providers/${encodeURIComponent(provider)}/accounts`,
    );
  }

  upsertProviderAccount(
    provider: string,
    input: UpsertProviderAccountInput,
  ): Promise<ProviderAccountSummary> {
    return this.request<ProviderAccountSummary>(
      `/api/v1/sync/providers/${encodeURIComponent(provider)}/accounts`,
      {
        method: "POST",
        body: JSON.stringify(input),
      },
    );
  }

  activateProviderAccount(
    provider: string,
    accountId: string,
  ): Promise<ProviderAccountSummary[]> {
    return this.request<ProviderAccountSummary[]>(
      `/api/v1/sync/providers/${encodeURIComponent(provider)}/accounts/${encodeURIComponent(accountId)}/activate`,
      { method: "POST" },
    );
  }

  renameProviderAccount(
    provider: string,
    accountId: string,
    label: string,
  ): Promise<ProviderAccountSummary[]> {
    return this.request<ProviderAccountSummary[]>(
      `/api/v1/sync/providers/${encodeURIComponent(provider)}/accounts/${encodeURIComponent(accountId)}`,
      {
        method: "PATCH",
        body: JSON.stringify({ label }),
      },
    );
  }

  removeProviderAccount(
    provider: string,
    accountId: string,
  ): Promise<ProviderAccountSummary[]> {
    return this.request<ProviderAccountSummary[]>(
      `/api/v1/sync/providers/${encodeURIComponent(provider)}/accounts/${encodeURIComponent(accountId)}`,
      { method: "DELETE" },
    );
  }

  logoutGemini(): Promise<void> {
    return this.request<void>("/api/v1/sync/gemini/logout", { method: "POST" });
  }

  getChatGptAuthStatus(): Promise<ChatGptAuthStatus> {
    return this.request<ChatGptAuthStatus>("/api/v1/sync/chatgpt/auth");
  }

  openChatGptLogin(): Promise<void> {
    return this.runServerCdpLogin("chatgpt");
  }

  setChatGptManualAuth(
    cookieHeader: string,
    accessToken?: string,
    userAgent?: string,
  ): Promise<ChatGptAuthStatus> {
    return this.request<ChatGptAuthStatus>("/api/v1/sync/chatgpt/auth", {
      method: "POST",
      body: JSON.stringify({
        cookie_header: cookieHeader,
        access_token: accessToken ?? null,
        user_agent: userAgent ?? null,
      }),
    });
  }

  logoutChatGpt(): Promise<void> {
    return this.request<void>("/api/v1/sync/chatgpt/logout", { method: "POST" });
  }

  startChatGptSync(fullResync = false): Promise<GeminiSyncProgress> {
    return this.request<GeminiSyncProgress>("/api/v1/sync/chatgpt", {
      method: "POST",
      body: JSON.stringify({ full_resync: fullResync }),
    });
  }

  cancelChatGptSync(): Promise<void> {
    return this.request<void>("/api/v1/sync/chatgpt/cancel", { method: "POST" });
  }

  importChatGptJson(jsonText: string): Promise<ImportChatGptJsonResult> {
    return this.request<ImportChatGptJsonResult>("/api/v1/import/chatgpt", {
      method: "POST",
      body: JSON.stringify({ json_text: jsonText }),
    });
  }

  importChatGptZip(file: File): Promise<ImportChatGptJsonResult> {
    return this.request<ImportChatGptJsonResult>("/api/v1/import/chatgpt/zip", {
      method: "POST",
      headers: { "Content-Type": file.type || "application/zip" },
      body: file,
    });
  }

  getDeepSeekAuthStatus(): Promise<DeepSeekAuthStatus> {
    return this.request<DeepSeekAuthStatus>("/api/v1/sync/deepseek/auth");
  }

  openDeepSeekLogin(): Promise<void> {
    return this.runServerCdpLogin("deepseek");
  }

  setDeepSeekManualAuth(
    cookieHeader: string,
    bearerToken?: string,
    userAgent?: string,
  ): Promise<DeepSeekAuthStatus> {
    return this.request<DeepSeekAuthStatus>("/api/v1/sync/deepseek/auth", {
      method: "POST",
      body: JSON.stringify({
        cookie_header: cookieHeader,
        bearer_token: bearerToken ?? null,
        user_agent: userAgent ?? null,
      }),
    });
  }

  logoutDeepSeek(): Promise<void> {
    return this.request<void>("/api/v1/sync/deepseek/logout", { method: "POST" });
  }

  startDeepSeekSync(fullResync = false): Promise<GeminiSyncProgress> {
    return this.request<GeminiSyncProgress>("/api/v1/sync/deepseek", {
      method: "POST",
      body: JSON.stringify({ full_resync: fullResync }),
    });
  }

  cancelDeepSeekSync(): Promise<void> {
    return this.request<void>("/api/v1/sync/deepseek/cancel", { method: "POST" });
  }

  getPerplexityAuthStatus(): Promise<PerplexityAuthStatus> {
    return this.request<PerplexityAuthStatus>("/api/v1/sync/perplexity/auth");
  }

  openPerplexityLogin(): Promise<void> {
    return this.runServerCdpLogin("perplexity");
  }

  setPerplexityManualAuth(
    cookieHeader: string,
    userAgent?: string,
  ): Promise<PerplexityAuthStatus> {
    return this.request<PerplexityAuthStatus>("/api/v1/sync/perplexity/auth", {
      method: "POST",
      body: JSON.stringify({
        cookie_header: cookieHeader,
        user_agent: userAgent ?? null,
      }),
    });
  }

  logoutPerplexity(): Promise<void> {
    return this.request<void>("/api/v1/sync/perplexity/logout", { method: "POST" });
  }

  startPerplexitySync(fullResync = false): Promise<GeminiSyncProgress> {
    return this.request<GeminiSyncProgress>("/api/v1/sync/perplexity", {
      method: "POST",
      body: JSON.stringify({ full_resync: fullResync }),
    });
  }

  cancelPerplexitySync(): Promise<void> {
    return this.request<void>("/api/v1/sync/perplexity/cancel", { method: "POST" });
  }

  importDeepSeekJson(jsonText: string): Promise<ImportChatGptJsonResult> {
    return this.request<ImportChatGptJsonResult>("/api/v1/import/deepseek", {
      method: "POST",
      body: JSON.stringify({ json_text: jsonText }),
    });
  }

  importPerplexityJson(jsonText: string): Promise<ImportChatGptJsonResult> {
    return this.request<ImportChatGptJsonResult>("/api/v1/import/perplexity", {
      method: "POST",
      body: JSON.stringify({ json_text: jsonText }),
    });
  }

  getGrokAuthStatus(): Promise<PerplexityAuthStatus> {
    return this.request<PerplexityAuthStatus>("/api/v1/sync/grok/auth");
  }

  openGrokLogin(): Promise<void> {
    return this.runServerCdpLogin("grok");
  }

  setGrokManualAuth(cookieHeader: string, userAgent?: string): Promise<PerplexityAuthStatus> {
    return this.request<PerplexityAuthStatus>("/api/v1/sync/grok/auth", {
      method: "POST",
      body: JSON.stringify({
        cookie_header: cookieHeader,
        user_agent: userAgent ?? null,
      }),
    });
  }

  logoutGrok(): Promise<void> {
    return this.request<void>("/api/v1/sync/grok/logout", { method: "POST" });
  }

  startGrokSync(fullResync = false): Promise<GeminiSyncProgress> {
    return this.request<GeminiSyncProgress>("/api/v1/sync/grok", {
      method: "POST",
      body: JSON.stringify({ full_resync: fullResync }),
    });
  }

  cancelGrokSync(): Promise<void> {
    return this.request<void>("/api/v1/sync/grok/cancel", { method: "POST" });
  }

  importGrokJson(jsonText: string): Promise<ImportChatGptJsonResult> {
    return this.request<ImportChatGptJsonResult>("/api/v1/import/grok", {
      method: "POST",
      body: JSON.stringify({ json_text: jsonText }),
    });
  }

  importGrokZip(file: File): Promise<ImportChatGptJsonResult> {
    return this.request<ImportChatGptJsonResult>("/api/v1/import/grok/zip", {
      method: "POST",
      headers: { "Content-Type": file.type || "application/zip" },
      body: file,
    });
  }

  listProviders(): Promise<ProvidersSnapshot> {
    return this.request<ProvidersSnapshot>("/api/v1/providers");
  }

  checkProvidersHealth(): Promise<AccountHealthStatus[]> {
    return this.request<AccountHealthStatus[]>("/api/v1/providers/health");
  }

  openProviderLogin(provider: string, accountId?: string): Promise<void> {
    return this.runServerCdpLogin(provider, accountId);
  }

  startProviderSync(
    provider: string,
    options: boolean | StartSyncOptions = false,
  ): Promise<GeminiSyncProgress> {
    const body =
      typeof options === "boolean"
        ? { full_resync: options, mode: options ? "full" : "smart", sources: [provider] }
        : {
            full_resync: Boolean(options.fullResync || options.mode === "full"),
            mode: options.mode ?? (options.fullResync ? "full" : "smart"),
            sources: options.sources ?? [provider],
          };
    return this.request<GeminiSyncProgress>(
      `/api/v1/sync/provider/${encodeURIComponent(provider)}`,
      {
        method: "POST",
        body: JSON.stringify(body),
      },
    );
  }

  cancelProviderSync(provider: string): Promise<void> {
    return this.request<void>(
      `/api/v1/sync/provider/${encodeURIComponent(provider)}/cancel`,
      { method: "POST" },
    );
  }

  getAutoSyncStatus(): Promise<AutoSyncStatus> {
    return this.request<AutoSyncStatus>("/api/v1/sync/auto");
  }

  saveAutoSyncConfig(config: AutoSyncConfig): Promise<AutoSyncStatus> {
    return this.request<AutoSyncStatus>("/api/v1/sync/auto", {
      method: "POST",
      body: JSON.stringify(config),
    });
  }

  triggerAutoSyncNow(): Promise<AutoSyncStatus> {
    return this.request<AutoSyncStatus>("/api/v1/sync/auto/run-now", {
      method: "POST",
    });
  }

  startGeminiSync(
    options: boolean | StartSyncOptions = false,
  ): Promise<GeminiSyncProgress> {
    const body =
      typeof options === "boolean"
        ? { full_resync: options, mode: options ? "full" : "smart", sources: ["all"] }
        : {
            full_resync: Boolean(options.fullResync || options.mode === "full"),
            mode: options.mode ?? (options.fullResync ? "full" : "smart"),
            sources: options.sources ?? ["all"],
          };
    return this.request<GeminiSyncProgress>("/api/v1/sync", {
      method: "POST",
      body: JSON.stringify(body),
    });
  }

  startMyActivitySync(): Promise<GeminiSyncProgress> {
    return this.request<GeminiSyncProgress>("/api/v1/sync/myactivity", {
      method: "POST",
    });
  }

  cancelGeminiSync(): Promise<void> {
    return this.request<void>("/api/v1/sync/gemini/cancel", { method: "POST" });
  }

  getCloudSyncSnapshot(): Promise<CloudSyncSnapshot> {
    return this.request<CloudSyncSnapshot>("/api/v1/cloud/status");
  }

  saveCloudSyncConfig(config: CloudSyncConfig): Promise<CloudSyncSnapshot> {
    return this.request<CloudSyncSnapshot>("/api/v1/cloud/config", {
      method: "PUT",
      body: JSON.stringify(config),
    });
  }

  filenSignIn(email: string, password: string, twoFactorCode: string): Promise<CloudSyncSnapshot> {
    return this.request<CloudSyncSnapshot>("/api/v1/cloud/filen/login", {
      method: "POST",
      body: JSON.stringify({
        email,
        password,
        two_factor_code: twoFactorCode,
      }),
    });
  }

  webdavSignIn(
    provider: "webdav" | "nextcloud",
    baseUrl: string,
    username: string,
    password: string,
    rootPath: string,
  ): Promise<CloudSyncSnapshot> {
    return this.request<CloudSyncSnapshot>("/api/v1/cloud/webdav/login", {
      method: "POST",
      body: JSON.stringify({
        provider,
        base_url: baseUrl,
        username,
        password,
        root_path: rootPath,
      }),
    });
  }

  seafileSignIn(
    serverUrl: string,
    username: string,
    password: string,
    twoFactorCode: string,
  ): Promise<CloudSyncSnapshot> {
    return this.request<CloudSyncSnapshot>("/api/v1/cloud/seafile/login", {
      method: "POST",
      body: JSON.stringify({
        server_url: serverUrl,
        username,
        password,
        two_factor_code: twoFactorCode,
      }),
    });
  }

  cloudOAuthStart(
    provider: "dropbox" | "gdrive",
    clientId: string,
    clientSecret?: string,
    redirectUri?: string,
  ): Promise<CloudOAuthStartResult> {
    return this.request<CloudOAuthStartResult>("/api/v1/cloud/oauth/start", {
      method: "POST",
      body: JSON.stringify({
        provider,
        client_id: clientId,
        client_secret: clientSecret || null,
        redirect_uri: redirectUri || null,
      }),
    });
  }

  cloudOAuthComplete(
    provider: "dropbox" | "gdrive",
    codeOrUrl: string,
  ): Promise<CloudSyncSnapshot> {
    return this.request<CloudSyncSnapshot>("/api/v1/cloud/oauth/complete", {
      method: "POST",
      body: JSON.stringify({
        provider,
        code_or_url: codeOrUrl,
      }),
    });
  }

  cloudSignOut(provider: string): Promise<CloudSyncSnapshot> {
    return this.request<CloudSyncSnapshot>(
      `/api/v1/cloud/${encodeURIComponent(provider)}/logout`,
      { method: "POST" },
    );
  }

  cloudListFolders(provider: string, parentId: string): Promise<RemoteCloudFolder[]> {
    return this.request<RemoteCloudFolder[]>(
      `/api/v1/cloud/${encodeURIComponent(provider)}/folders/list`,
      {
        method: "POST",
        body: JSON.stringify({ parent_id: parentId }),
      },
    );
  }

  async cloudCreateFolder(provider: string, parentId: string, name: string): Promise<string> {
    const res = await this.request<{ id: string }>(
      `/api/v1/cloud/${encodeURIComponent(provider)}/folders/create`,
      {
        method: "POST",
        body: JSON.stringify({ parent_id: parentId, name }),
      },
    );
    return res.id;
  }

  cloudSyncNow(): Promise<StartCloudSyncResponse> {
    return this.request<StartCloudSyncResponse>("/api/v1/cloud/sync", {
      method: "POST",
    });
  }

  cloudCancelSync(): Promise<CloudSyncSnapshot> {
    return this.request<CloudSyncSnapshot>("/api/v1/cloud/cancel", {
      method: "POST",
    });
  }

  async onCloudSyncProgress(
    handler: (progress: CloudSyncProgress) => void,
  ): Promise<() => void> {
    this.cloudSyncListeners.add(handler);
    this.ensureEventSource();
    return () => {
      this.cloudSyncListeners.delete(handler);
      this.cleanupEventSourceIfIdle();
    };
  }

  async togglePinChat(chatId: string, pinned: boolean): Promise<void> {
    await this.request(`/api/v1/chats/${encodeURIComponent(chatId)}/pin`, {
      method: "POST",
      body: JSON.stringify({ pinned }),
    });
  }

  async onSyncProgress(
    handler: (progress: GeminiSyncProgress) => void,
  ): Promise<() => void> {
    this.syncListeners.add(handler);
    this.ensureEventSource();
    return () => {
      this.syncListeners.delete(handler);
      this.cleanupEventSourceIfIdle();
    };
  }

  async onAuthUpdated(_handler: () => void): Promise<() => void> {
    return () => {};
  }

  private async postSse<T>(
    path: string,
    body: unknown,
    onDelta?: (delta: string) => void,
    onStatus?: (status: string) => void,
    onProgress?: (payload: unknown) => void,
  ): Promise<T> {
    const token = getStoredApiToken();
    const headers = new Headers({ "Content-Type": "application/json" });
    if (token) {
      headers.set("Authorization", `Bearer ${token}`);
    }
    const resp = await fetch(`${this.baseUrl}${path}`, {
      method: "POST",
      headers,
      body: JSON.stringify(body),
    });
    if (resp.status === 401 && typeof window !== "undefined") {
      window.dispatchEvent(new CustomEvent(AUTH_REQUIRED_EVENT));
    }
    if (!resp.ok || !resp.body) {
      const text = await resp.text().catch(() => "");
      throw new Error(text || `HTTP ${resp.status}`);
    }
    const reader = resp.body.getReader();
    const decoder = new TextDecoder();
    let buffer = "";
    let currentEvent = "message";
    let finalResult: T | null = null;

    while (true) {
      const { value, done } = await reader.read();
      if (done) break;
      buffer += decoder.decode(value, { stream: true });
      let nl = buffer.indexOf("\n");
      while (nl !== -1) {
        const line = buffer.slice(0, nl).trimEnd();
        buffer = buffer.slice(nl + 1);
        if (line.startsWith("event:")) {
          currentEvent = line.slice(6).trim();
        } else if (line.startsWith("data:")) {
          const dataStr = line.slice(5).trim();
          if (dataStr) {
            const parsed = JSON.parse(dataStr);
            if (currentEvent === "delta" && parsed.delta && onDelta) {
              onDelta(parsed.delta as string);
            } else if (currentEvent === "status" && parsed.status && onStatus) {
              onStatus(parsed.status as string);
            } else if (currentEvent === "progress" && onProgress) {
              onProgress(parsed);
            } else if (currentEvent === "done") {
              finalResult = parsed as T;
            } else if (currentEvent === "error") {
              throw new Error((parsed.error as string) || "AI stream error");
            }
          }
        } else if (line === "") {
          currentEvent = "message";
        }
        nl = buffer.indexOf("\n");
      }
    }

    if (finalResult === null) {
      throw new Error("Stream ended without final response");
    }
    return finalResult;
  }

  getAiConfig(): Promise<AiConfig> {
    return this.request<AiConfig>("/api/v1/ai/config");
  }

  saveAiConfig(config: AiConfig): Promise<AiConfig> {
    return this.request<AiConfig>("/api/v1/ai/config", {
      method: "POST",
      body: JSON.stringify(config),
    });
  }

  getMcpServers(): Promise<McpGatewayView> {
    return this.request<McpGatewayView>("/api/v1/mcp/servers");
  }

  saveMcpServers(config: McpGatewayConfig): Promise<McpGatewayView> {
    return this.request<McpGatewayView>("/api/v1/mcp/servers", {
      method: "POST",
      body: JSON.stringify(config),
    });
  }

  probeMcpServer(id: string): Promise<McpToolInfo[]> {
    return this.request<McpToolInfo[]>(
      `/api/v1/mcp/servers/${encodeURIComponent(id)}/probe`,
      { method: "POST" },
    );
  }

  listAiModels(profile: AiProviderProfile): Promise<string[]> {
    return this.request<string[]>("/api/v1/ai/models", {
      method: "POST",
      body: JSON.stringify({ profile }),
    });
  }

  getCliAgents(): Promise<CliAgentsView> {
    return this.request<CliAgentsView>("/api/v1/ai/cli");
  }

  installCliAgent(): Promise<CliAgentStatus> {
    return Promise.reject(new Error(tCore("installDesktopOnly")));
  }

  loginCliAgent(): Promise<void> {
    return Promise.reject(new Error(tCore("cliLoginDesktopOnly")));
  }

  logoutCliAgent(): Promise<void> {
    return Promise.reject(new Error(tCore("cliLogoutDesktopOnly")));
  }

  removeCliAccountData(): Promise<void> {
    return Promise.reject(new Error(tCore("removeAccountDesktopOnly")));
  }

  cliAgentChat(
    req: CliChatRequest,
    onDelta?: (delta: string) => void,
    onStatus?: (status: string) => void,
  ): Promise<ContinueChatResponse> {
    return this.postSse<ContinueChatResponse>("/api/v1/ai/cli/chat", req, onDelta, onStatus);
  }

  aiAgent(
    req: AgentRequest,
    onDelta?: (delta: string) => void,
    onStatus?: (status: string) => void,
  ): Promise<AgentResponse> {
    return this.postSse<AgentResponse>(
      "/api/v1/ai/agent",
      req,
      onDelta,
      onStatus,
    );
  }

  aiAsk(req: AskRequest, onDelta?: (delta: string) => void): Promise<AskResponse> {
    return this.postSse<AskResponse>("/api/v1/ai/ask", req, onDelta);
  }

  aiSynthesize(
    req: SynthesizeRequest,
    onDelta?: (delta: string) => void,
  ): Promise<AskResponse> {
    return this.postSse<AskResponse>("/api/v1/ai/synthesize", req, onDelta);
  }

  aiBatchTagPreview(req: BatchTagPreviewRequest): Promise<BatchTagCandidate[]> {
    return this.request<BatchTagCandidate[]>("/api/v1/ai/batch-tag/preview", {
      method: "POST",
      body: JSON.stringify(req),
    });
  }

  async aiBatchTagApply(req: BatchTagApplyRequest): Promise<number> {
    const res = await this.request<{ updated: number }>("/api/v1/ai/batch-tag/apply", {
      method: "POST",
      body: JSON.stringify(req),
    });
    return res.updated;
  }

  aiChatAction(req: ChatActionRequest): Promise<ChatActionResponse> {
    return this.request<ChatActionResponse>(
      `/api/v1/ai/chat/${encodeURIComponent(req.chat_id)}/action`,
      {
        method: "POST",
        body: JSON.stringify(req),
      },
    );
  }

  async forkChat(
    chatId: string,
    targetNodeId?: string | null,
    newTitle?: string | null,
  ): Promise<string> {
    const res = await this.request<{ chat_id: string }>(
      `/api/v1/ai/chat/${encodeURIComponent(chatId)}/fork`,
      {
        method: "POST",
        body: JSON.stringify({
          target_node_id: targetNodeId ?? null,
          new_title: newTitle ?? null,
        }),
      },
    );
    return res.chat_id;
  }

  aiContinueChat(
    req: ContinueChatRequest,
    onDelta?: (delta: string) => void,
  ): Promise<ContinueChatResponse> {
    return this.postSse<ContinueChatResponse>(
      `/api/v1/ai/chat/${encodeURIComponent(req.chat_id)}/continue`,
      req,
      onDelta,
    );
  }

  aiEmbeddingStatus(): Promise<EmbeddingStatus> {
    return this.request<EmbeddingStatus>("/api/v1/ai/embeddings/status");
  }

  aiRebuildEmbeddings(): Promise<EmbeddingStatus> {
    return this.request<EmbeddingStatus>("/api/v1/ai/embeddings/rebuild", {
      method: "POST",
    });
  }

  listProjects(): Promise<ProjectSummary[]> {
    return this.request<ProjectSummary[]>("/api/v1/projects");
  }

  getProject(id: string): Promise<ProjectDetailResponse> {
    return this.request<ProjectDetailResponse>(
      `/api/v1/projects/${encodeURIComponent(id)}`,
    );
  }

  listProjectChats(id: string): Promise<ProjectChatItem[]> {
    return this.request<ProjectChatItem[]>(
      `/api/v1/projects/${encodeURIComponent(id)}/chats`,
    );
  }

  createProject(input: CreateProjectInput): Promise<Project> {
    return this.request<Project>("/api/v1/projects", {
      method: "POST",
      body: JSON.stringify(input),
    });
  }

  updateProject(id: string, input: UpdateProjectInput): Promise<Project> {
    return this.request<Project>(`/api/v1/projects/${encodeURIComponent(id)}`, {
      method: "PATCH",
      body: JSON.stringify(input),
    });
  }

  async deleteProject(id: string): Promise<boolean> {
    const res = await this.request<{ deleted: boolean }>(
      `/api/v1/projects/${encodeURIComponent(id)}`,
      { method: "DELETE" },
    );
    return res.deleted;
  }

  mergeProjects(sourceId: string, targetId: string): Promise<ProjectSummary> {
    return this.request<ProjectSummary>("/api/v1/projects/merge", {
      method: "POST",
      body: JSON.stringify({ source_id: sourceId, target_id: targetId }),
    });
  }

  pinChatToProject(projectId: string, chatId: string): Promise<ChatProjectLink> {
    return this.request<ChatProjectLink>(
      `/api/v1/projects/${encodeURIComponent(projectId)}/chats/${encodeURIComponent(chatId)}`,
      { method: "POST" },
    );
  }

  async unpinChatFromProject(projectId: string, chatId: string): Promise<boolean> {
    const res = await this.request<{ deleted: boolean }>(
      `/api/v1/projects/${encodeURIComponent(projectId)}/chats/${encodeURIComponent(chatId)}`,
      { method: "DELETE" },
    );
    return res.deleted;
  }

  async exportProjectObsidianZip(
    projectId: string,
    projectName: string,
    includeThinking = true,
    includeImages = true,
  ): Promise<void> {
    const token = getStoredApiToken();
    const headers: Record<string, string> = {};
    if (token) {
      headers.Authorization = `Bearer ${token}`;
    }
    const url = `/api/v1/projects/${encodeURIComponent(projectId)}/export?thinking=${includeThinking}&images=${includeImages}`;
    const res = await fetch(url, { headers });
    if (res.status === 401) {
      window.dispatchEvent(new CustomEvent(AUTH_REQUIRED_EVENT));
      throw new Error(tCore("authTokenRequired"));
    }
    if (!res.ok) {
      throw new Error(tCore("exportError", { status: res.status }));
    }
    const blob = await res.blob();
    const disp = res.headers.get("Content-Disposition");
    const match = disp?.match(/filename="([^"]+)"/);
    const safeName = projectName.replace(/[^\p{L}\p{N}_-]+/gu, "_").slice(0, 48) || projectId;
    const filename = match?.[1] ?? `${safeName}.zip`;
    const objUrl = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = objUrl;
    a.download = filename;
    a.click();
    URL.revokeObjectURL(objUrl);
  }

  listInboxChats(limit = 200, offset = 0): Promise<InboxChatItem[]> {
    const params = new URLSearchParams({
      limit: String(limit),
      offset: String(offset),
    });
    return this.request<InboxChatItem[]>(`/api/v1/projects/inbox?${params}`);
  }

  aiExtractPassports(
    onProgress?: (progress: ExtractPassportsProgress) => void,
  ): Promise<ExtractPassportsReport> {
    return this.postSse<ExtractPassportsReport>(
      "/api/v1/ai/projects/extract-passports",
      {},
      undefined,
      undefined,
      onProgress ? (p) => onProgress(p as ExtractPassportsProgress) : undefined,
    );
  }

  aiSynthesizeProjectsPreview(
    req?: SynthesizeProjectsRequest,
  ): Promise<ProjectSynthesisPreview> {
    return this.request<ProjectSynthesisPreview>("/api/v1/ai/projects/synthesize/preview", {
      method: "POST",
      body: JSON.stringify(req ?? {}),
    });
  }

  aiSynthesizeProjectsApply(req: ApplySynthesisRequest): Promise<ApplySynthesisReport> {
    return this.request<ApplySynthesisReport>("/api/v1/ai/projects/synthesize/apply", {
      method: "POST",
      body: JSON.stringify(req),
    });
  }

  aiRouteChatToProject(chatId: string): Promise<RouteChatResult> {
    return this.request<RouteChatResult>(
      `/api/v1/ai/projects/route/${encodeURIComponent(chatId)}`,
      { method: "POST" },
    );
  }

  async getAppVersion(): Promise<string | null> {
    return null;
  }

  async checkAppUpdate(): Promise<AppUpdateInfo> {
    return {
      current_version: "",
      latest_version: null,
      update_available: false,
      is_prerelease: false,
      release_url: "https://github.com/Krkieir/connectome/releases",
      release_notes: "",
      apk_url: null,
      apk_name: null,
      apk_size_bytes: null,
      apk_sha256: null,
      can_install: false,
      install_kind: null,
      supported: false,
    };
  }

  downloadAndInstallUpdate(): Promise<void> {
    return Promise.reject(new Error(tCore("androidUpdateOnly")));
  }

  async openReleaseUrl(url: string): Promise<void> {
    window.open(url, "_blank", "noopener,noreferrer");
  }

  async onAppUpdateProgress(): Promise<() => void> {
    return () => {};
  }

  async setAudioPulseEnabled(): Promise<boolean> {
    return false;
  }

  async onAudioPulse(): Promise<() => void> {
    return () => {};
  }
}

export function createApiClient(): ApiClient {
  if (
    typeof window !== "undefined" &&
    ("__TAURI_INTERNALS__" in window || "__TAURI__" in window)
  ) {
    return new TauriApiClient();
  }
  return new HttpApiClient();
}
