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
  Sparkle,
  Sparkles,
  Square,
} from "lucide-react";
import type { ChatSummaryItem, ProjectSummary } from "../api/types";
import { dateGroupLabel } from "../utils/format";
import { ChatPill } from "./ChatPill";
import { GeminiSparkle } from "./GeminiSparkle";
import { Menu, MenuItem } from "./Menu";

const PROJECTS_SHOWN = 5;
const RECENT_SHOWN = 30;

export type SidebarSection = "home" | "archive" | "gemini" | "chat";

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
  selectedProjectId: string | null;
  status: SourceStatus;
  onToggleCollapsed: () => void;
  onSearch: () => void;
  onHome: () => void;
  onArchive: () => void;
  onGemini: () => void;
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
  selectedProjectId,
  status,
  onToggleCollapsed,
  onSearch,
  onHome,
  onArchive,
  onGemini,
  onOpenChat,
  onOpenProject,
  onCreateProject,
  onSortIntoProjects,
  onSync,
  onOpenSources,
  onOpenSettings,
  onMenuOpenChange,
}: SidebarProps) {
  const [allProjects, setAllProjects] = useState(false);

  const pinned = chats.filter((c) => c.is_pinned);
  const recent = chats
    .filter((c) => !c.is_pinned)
    .sort((a, b) => b.updated_at.localeCompare(a.updated_at))
    .slice(0, RECENT_SHOWN);
  const shownProjects = allProjects ? projects : projects.slice(0, PROJECTS_SHOWN);

  const nav = [
    { id: "home", label: "Главная", icon: House, onClick: onHome },
    { id: "archive", label: "Архив", icon: Library, onClick: onArchive },
    { id: "gemini", label: "Gemini", icon: Sparkle, onClick: onGemini },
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
      onOpen={() => onOpenChat(c.chat_id)}
    />
  );

  return (
    <aside
      className={`gem-sidenav ${collapsed ? "collapsed" : ""} ${mobileOpen ? "mobile-open" : ""}`}
    >
      <div className="gem-sidenav-top">
        {!collapsed && (
          <button type="button" className="gem-brand" onClick={onHome} title="На главную">
            <GeminiSparkle size={24} />
            <span>Connectome</span>
          </button>
        )}
        <button
          type="button"
          className="gem-icon-btn"
          onClick={onToggleCollapsed}
          title={collapsed ? "Развернуть панель" : "Свернуть панель"}
        >
          <PanelLeft size={18} />
        </button>
      </div>

      <button
        type="button"
        className="gem-search-trigger"
        onClick={onSearch}
        title="Найти или спросить (Ctrl+K)"
      >
        <Search size={16} />
        {!collapsed && (
          <>
            <span>Найти или спросить</span>
            <kbd className="gem-kbd">Ctrl K</kbd>
          </>
        )}
      </button>

      <nav className="gem-nav" aria-label="Разделы">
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
            <span>Проекты</span>
            <Menu
              trigger={<Plus size={15} />}
              title="Добавить проекты"
              buttonClassName="gem-icon-btn-xs"
              onOpenChange={onMenuOpenChange}
            >
              {(close) => (
                <>
                  <MenuItem
                    icon={<Plus size={16} />}
                    label="Новый проект"
                    onClick={() => {
                      close();
                      onCreateProject();
                    }}
                  />
                  <MenuItem
                    icon={<Sparkles size={16} />}
                    label="Разобрать чаты по проектам"
                    hint="AI предложит, вы подтвердите"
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
            <p className="gem-empty-hint">Соберите чаты об одном деле в проект.</p>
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
              {allProjects ? "Свернуть" : `Ещё ${projects.length - PROJECTS_SHOWN}`}
            </button>
          )}

          {pinned.length > 0 && (
            <>
              <div className="gem-section-label">Закреплённые</div>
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
              Все чаты в архиве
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
            title={status.hint ?? "Источники и обновление"}
          >
            <StatusIcon size={16} className={status.tone === "busy" ? "spin" : ""} />
            {!collapsed && <span role="status">{status.text}</span>}
          </button>
          {!collapsed && status.tone !== "off" && (
            <button
              type="button"
              className="gem-icon-btn-xs"
              onClick={onSync}
              title={status.tone === "busy" ? "Остановить обновление" : "Обновить всё"}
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
        <button type="button" className="gem-nav-item" onClick={onOpenSettings} title="Настройки">
          <Settings size={18} />
          {!collapsed && <span>Настройки</span>}
        </button>
      </div>
    </aside>
  );
}
