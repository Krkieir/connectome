import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open, save } from "@tauri-apps/plugin-dialog";
import type {
  AppConfig,
  ChatAnnotation,
  ChatDocument,
  ChatSummaryItem,
  GeminiAuthStatus,
  GeminiSyncProgress,
  GetChatResponse,
  GraphData,
  IndexUpdateEvent,
  SearchHit,
  SearchQuery,
  SyncReport,
  TagCount,
} from "./types";

export interface ApiClient {
  getAppConfig(): Promise<AppConfig>;
  setArchiveDir(path: string): Promise<AppConfig>;
  rebuildIndex(): Promise<SyncReport>;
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
  getWidgetSource(sha256: string): Promise<string>;
  getGraph(minWeight?: number): Promise<GraphData>;
  rebuildGraph(): Promise<number>;
  pickDirectory(title?: string): Promise<string | null>;
  pickFile(title?: string, extensions?: string[]): Promise<string | null>;
  pickSaveFile(defaultName: string, extensions?: string[]): Promise<string | null>;
  mediaUrl(relativePath: string): string;
  onArchiveUpdated(handler: (event: IndexUpdateEvent) => void): Promise<() => void>;
  getGeminiAuthStatus(): Promise<GeminiAuthStatus>;
  openGeminiLogin(): Promise<void>;
  setGeminiManualCookies(cookieHeader: string): Promise<GeminiAuthStatus>;
  logoutGemini(): Promise<void>;
  startGeminiSync(fullResync?: boolean): Promise<GeminiSyncProgress>;
  cancelGeminiSync(): Promise<void>;
  togglePinChat(chatId: string, pinned: boolean): Promise<void>;
  onSyncProgress(handler: (progress: GeminiSyncProgress) => void): Promise<() => void>;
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

  getWidgetSource(sha256: string): Promise<string> {
    return invoke<string>("get_widget_source", { sha256 });
  }

  getGraph(minWeight?: number): Promise<GraphData> {
    return invoke<GraphData>("get_graph", { minWeight: minWeight ?? null });
  }

  rebuildGraph(): Promise<number> {
    return invoke<number>("rebuild_graph");
  }

  async pickDirectory(title = "Выберите папку архива"): Promise<string | null> {
    const selected = await open({
      directory: true,
      multiple: false,
      title,
    });
    return typeof selected === "string" ? selected : null;
  }

  async pickFile(
    title = "Выберите файл",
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
    const clean = relativePath.replace(/^\/+/, "");
    const encoded = clean
      .split("/")
      .map((seg) => encodeURIComponent(seg))
      .join("/");
    if (typeof navigator !== "undefined" && navigator.userAgent.includes("Windows")) {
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

  openGeminiLogin(): Promise<void> {
    return invoke<void>("open_gemini_login");
  }

  setGeminiManualCookies(cookieHeader: string): Promise<GeminiAuthStatus> {
    return invoke<GeminiAuthStatus>("set_gemini_manual_cookies", {
      cookieHeader,
    });
  }

  logoutGemini(): Promise<void> {
    return invoke<void>("logout_gemini");
  }

  startGeminiSync(fullResync = false): Promise<GeminiSyncProgress> {
    return invoke<GeminiSyncProgress>("start_gemini_sync", { fullResync });
  }

  cancelGeminiSync(): Promise<void> {
    return invoke<void>("cancel_gemini_sync");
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
}

/**
 * Stub HTTP client for Phase 4 (`crates/server` headless web mode / mobile PWA).
 */
export class HttpApiClient implements ApiClient {
  private readonly baseUrl: string;

  constructor(baseUrl = "") {
    this.baseUrl = baseUrl.replace(/\/+$/, "");
  }

  private async request<T>(path: string, init?: RequestInit): Promise<T> {
    const resp = await fetch(`${this.baseUrl}${path}`, {
      headers: { "Content-Type": "application/json", ...(init?.headers ?? {}) },
      ...init,
    });
    if (!resp.ok) {
      throw new Error(`HTTP ${resp.status}: ${await resp.text()}`);
    }
    return (await resp.json()) as T;
  }

  getAppConfig(): Promise<AppConfig> {
    return this.request<AppConfig>("/api/v1/config");
  }

  setArchiveDir(path: string): Promise<AppConfig> {
    return this.request<AppConfig>("/api/v1/config/archive-dir", {
      method: "POST",
      body: JSON.stringify({ path }),
    });
  }

  rebuildIndex(): Promise<SyncReport> {
    return this.request<SyncReport>("/api/v1/index/rebuild", { method: "POST" });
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
      `/api/v1/annotations/${encodeURIComponent(annotation.chat_id)}`,
      {
        method: "PUT",
        body: JSON.stringify(annotation),
      },
    );
  }

  listTags(): Promise<TagCount[]> {
    return this.request<TagCount[]>("/api/v1/tags");
  }

  exportChatMarkdown(): Promise<string[]> {
    return Promise.reject(
      new Error("Server-side file save dialog is unavailable in web mode"),
    );
  }

  getWidgetSource(sha256: string): Promise<string> {
    return this.request<string>(
      `/api/v1/widgets/${encodeURIComponent(sha256)}/source`,
    );
  }

  getGraph(minWeight?: number): Promise<GraphData> {
    const qs = minWeight !== undefined ? `?min_weight=${minWeight}` : "";
    return this.request<GraphData>(`/api/v1/graph${qs}`);
  }

  rebuildGraph(): Promise<number> {
    return this.request<number>("/api/v1/graph/rebuild", { method: "POST" });
  }

  async pickDirectory(): Promise<string | null> {
    return null;
  }

  async pickFile(): Promise<string | null> {
    return null;
  }

  async pickSaveFile(): Promise<string | null> {
    return null;
  }

  mediaUrl(relativePath: string): string {
    const clean = relativePath.replace(/^\/+/, "");
    return `${this.baseUrl}/api/v1/media/${encodeURI(clean)}`;
  }

  async onArchiveUpdated(): Promise<() => void> {
    return () => {};
  }

  getGeminiAuthStatus(): Promise<GeminiAuthStatus> {
    return Promise.resolve({
      authenticated: false,
      source: null,
      has_webview_cookies: false,
    });
  }

  openGeminiLogin(): Promise<void> {
    return Promise.reject(new Error("WebView login is only available in desktop mode"));
  }

  setGeminiManualCookies(): Promise<GeminiAuthStatus> {
    return Promise.reject(new Error("Not implemented in web mode"));
  }

  logoutGemini(): Promise<void> {
    return Promise.resolve();
  }

  startGeminiSync(): Promise<GeminiSyncProgress> {
    return Promise.reject(new Error("Not implemented in web mode"));
  }

  cancelGeminiSync(): Promise<void> {
    return Promise.resolve();
  }

  togglePinChat(): Promise<void> {
    return Promise.resolve();
  }

  async onSyncProgress(): Promise<() => void> {
    return () => {};
  }
}

export function createApiClient(): ApiClient {
  if (typeof window !== "undefined" && "__TAURI_INTERNALS__" in window) {
    return new TauriApiClient();
  }
  return new HttpApiClient();
}
