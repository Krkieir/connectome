import { Fragment, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  FolderKanban,
  House,
  Library,
  Loader2,
  PanelLeft,
  Plug,
  Plus,
  RefreshCw,
  Search,
  Settings,
  Sparkles,
  Square,
} from "lucide-react";
import type { ChatSummaryItem, ProjectSummary } from "../api/types";
import { useTranslator } from "../i18n";
import { coreDict } from "../i18n/locales/core";
import { dateGroupLabel } from "../utils/format";
import { ChatPill } from "./ChatPill";
import { GeminiSparkle } from "./GeminiSparkle";
import { Menu, MenuItem } from "./Menu";

const PROJECTS_SHOWN = 5;
const RECENT_SHOWN = 30;

export type SidebarSection = "home" | "archive" | "chat";

export interface SourceStatus {
  tone: "ok" | "busy" | "warn" | "off";
  text: string;
  hint?: string;
  /** 0..1 while the number of chats is known. */
  progress?: number;
}

interface SidebarProps {
  section: SidebarSection;
  collapsed: boolean;
  mobileOpen: boolean;
  chats: ChatSummaryItem[];
  projects: ProjectSummary[];
  selectedChatId: string | null;
  busyChatIds?: Set<string>;
  selectedProjectId: string | null;
  status: SourceStatus;
  onToggleCollapsed: () => void;
  onSearch: () => void;
  onHome: () => void;
  onArchive: () => void;
  onOpenChat: (chatId: string) => void;
  onOpenProject: (projectId: string) => void;
  onCreateProject: () => void;
  onSortIntoProjects: () => void;
  onSync: () => void;
  onOpenSources: () => void;
  onOpenSettings: () => void;
  onMenuOpenChange: (open: boolean) => void;
}

export function Sidebar({
  section,
  collapsed,
  mobileOpen,
  chats,
  projects,
  selectedChatId,
  busyChatIds,
  selectedProjectId,
  status,
  onToggleCollapsed,
  onSearch,
  onHome,
  onArchive,
  onOpenChat,
  onOpenProject,
  onCreateProject,
  onSortIntoProjects,
  onSync,
  onOpenSources,
  onOpenSettings,
  onMenuOpenChange,
}: SidebarProps) {
  const t = useTranslator(coreDict);
  const [allProjects, setAllProjects] = useState(false);

  const pinned = chats.filter((c) => c.is_pinned);
  const recent = chats
    .filter((c) => !c.is_pinned)
    .sort((a, b) => b.updated_at.localeCompare(a.updated_at))
    .slice(0, RECENT_SHOWN);
  const shownProjects = allProjects ? projects : projects.slice(0, PROJECTS_SHOWN);

  const nav = [
    { id: "home", label: t("home"), icon: House, onClick: onHome },
    { id: "archive", label: t("archive"), icon: Library, onClick: onArchive },
  ] as const;

  const StatusIcon =
    status.tone === "busy"
      ? Loader2
      : status.tone === "warn"
        ? AlertTriangle
        : status.tone === "off"
          ? Plug
          : CheckCircle2;

  const pill = (c: ChatSummaryItem) => (
    <ChatPill
      key={c.chat_id}
      chat={c}
      active={section === "chat" && c.chat_id === selectedChatId}
      busy={busyChatIds?.has(c.chat_id)}
      onOpen={() => onOpenChat(c.chat_id)}
    />
  );

  return (
    <aside
      className={`gem-sidenav ${collapsed ? "collapsed" : ""} ${mobileOpen ? "mobile-open" : ""}`}
    >
      <div className="gem-sidenav-top">
        {!collapsed && (
          <button type="button" className="gem-brand" onClick={onHome} title={t("goHome")}>
            <GeminiSparkle size={24} />
            <span>Connectome</span>
          </button>
        )}
        <button
          type="button"
          className="gem-icon-btn"
          onClick={onToggleCollapsed}
          title={collapsed ? t("expandSidebar") : t("collapseSidebar")}
        >
          <PanelLeft size={18} />
        </button>
      </div>

      <button
        type="button"
        className="gem-search-trigger"
        onClick={onSearch}
        title={t("searchOrAskCtrlK")}
      >
        <Search size={16} />
        {!collapsed && (
          <>
            <span>{t("searchOrAsk")}</span>
            <kbd className="gem-kbd">Ctrl K</kbd>
          </>
        )}
      </button>

      <nav className="gem-nav" aria-label={t("sections")}>
        {nav.map(({ id, label, icon: Icon, onClick }) => {
          // An open project is highlighted in its own list below.
          const active = section === id && !(id === "archive" && selectedProjectId && !collapsed);
          return (
            <button
              key={id}
              type="button"
              className={`gem-nav-item ${active ? "active" : ""}`}
              aria-current={active ? "page" : undefined}
              onClick={onClick}
              title={label}
            >
              <Icon size={18} />
              {!collapsed && <span>{label}</span>}
            </button>
          );
        })}
      </nav>

      {!collapsed && (
        <div className="gem-chat-pills">
          <div className="ct-side-head">
            <span>{t("projects")}</span>
            <Menu
              trigger={<Plus size={15} />}
              title={t("addProjects")}
              buttonClassName="gem-icon-btn-xs"
              onOpenChange={onMenuOpenChange}
            >
              {(close) => (
                <>
                  <MenuItem
                    icon={<Plus size={16} />}
                    label={t("newProject")}
                    onClick={() => {
                      close();
                      onCreateProject();
                    }}
                  />
                  <MenuItem
                    icon={<Sparkles size={16} />}
                    label={t("sortIntoProjects")}
                    hint={t("sortIntoProjectsHint")}
                    onClick={() => {
                      close();
                      onSortIntoProjects();
                    }}
                  />
                </>
              )}
            </Menu>
          </div>
          {projects.length === 0 && (
            <p className="gem-empty-hint">{t("projectsEmptyHint")}</p>
          )}
          {shownProjects.map((p) => {
            const active = section === "archive" && p.id === selectedProjectId;
            return (
              <button
                key={p.id}
                type="button"
                className={`gem-chat-pill ${active ? "active" : ""}`}
                aria-current={active ? "page" : undefined}
                onClick={() => onOpenProject(p.id)}
                title={p.summary || p.name}
              >
                <FolderKanban size={15} className="ct-project-icon" />
                <span className="gem-chat-pill-main">
                  <span className="gem-chat-pill-text">{p.name}</span>
                </span>
                <span className="ct-side-count">{p.chat_count}</span>
              </button>
            );
          })}
          {projects.length > PROJECTS_SHOWN && (
            <button
              type="button"
              className="ct-text-btn ct-side-more"
              onClick={() => setAllProjects((v) => !v)}
            >
              {allProjects
                ? t("collapse")
                : t("moreCount", { count: projects.length - PROJECTS_SHOWN })}
            </button>
          )}

          {pinned.length > 0 && (
            <>
              <div className="gem-section-label">{t("pinned")}</div>
              {pinned.map(pill)}
            </>
          )}
          {recent.map((c, i) => {
            const group = dateGroupLabel(c.updated_at);
            return (
              <Fragment key={c.chat_id}>
                {(i === 0 || dateGroupLabel(recent[i - 1].updated_at) !== group) && (
                  <div className="gem-section-label">{group}</div>
                )}
                {pill(c)}
              </Fragment>
            );
          })}
          {chats.length > pinned.length + recent.length && (
            <button type="button" className="ct-text-btn ct-side-more" onClick={onArchive}>
              {t("allChatsInArchive")}
            </button>
          )}
        </div>
      )}

      <div className="gem-sidenav-footer">
        <div className={`ct-status tone-${status.tone}`}>
          <button
            type="button"
            className="ct-status-main"
            onClick={onOpenSources}
            title={status.hint ?? t("sourcesAndSync")}
          >
            <StatusIcon size={16} className={status.tone === "busy" ? "spin" : ""} />
            {!collapsed && <span role="status">{status.text}</span>}
          </button>
          {!collapsed && status.tone !== "off" && (
            <button
              type="button"
              className="gem-icon-btn-xs"
              onClick={onSync}
              title={status.tone === "busy" ? t("stopSync") : t("syncAll")}
            >
              {status.tone === "busy" ? <Square size={13} /> : <RefreshCw size={14} />}
            </button>
          )}
          {status.progress !== undefined && (
            <span
              className="ct-status-bar"
              style={{ transform: `scaleX(${status.progress})` }}
              aria-hidden="true"
            />
          )}
        </div>
        <button type="button" className="gem-nav-item" onClick={onOpenSettings} title={t("settings")}>
          <Settings size={18} />
          {!collapsed && <span>{t("settings")}</span>}
        </button>
      </div>
    </aside>
  );
}
