import { lazy, Suspense, useCallback, useEffect, useMemo, useState, type RefObject } from "react";
import {
  BarChart3,
  Images,
  List,
  Network,
  Settings2,
  type LucideIcon,
} from "lucide-react";
import type { ApiClient } from "../api/client";
import type {
  ChatSummaryItem,
  GoogleAccountSummary,
  ProjectSummary,
  TagCount,
} from "../api/types";
import { type AccountOption, resolveChatAccountLabel } from "../utils/accounts";
import {
  type ArchiveFilter,
  EMPTY_FILTER,
  filterChats,
  isFilterActive,
} from "../utils/archiveFilter";
import { useI18n, useTranslator } from "../i18n";
import { coreDict } from "../i18n/locales/core";
import type { ThemeMode } from "../utils/palette";
import { ArchiveList } from "./ArchiveList";
import { FilterBar } from "./FilterBar";
import { PROJECT_KIND_LABELS } from "./ProjectCard";

const GraphView = lazy(() =>
  import("./GraphView").then((m) => ({ default: m.GraphView })),
);
const MediaView = lazy(() =>
  import("./MediaView").then((m) => ({ default: m.MediaView })),
);
const StatsView = lazy(() =>
  import("./StatsView").then((m) => ({ default: m.StatsView })),
);

export type ArchiveMode = "list" | "graph" | "media" | "stats";

const MODE_DEFS: {
  id: ArchiveMode;
  labelKey: "modeList" | "modeGraph" | "modeMedia" | "modeStats";
  icon: LucideIcon;
}[] = [
  { id: "list", labelKey: "modeList", icon: List },
  { id: "graph", labelKey: "modeGraph", icon: Network },
  { id: "media", labelKey: "modeMedia", icon: Images },
  { id: "stats", labelKey: "modeStats", icon: BarChart3 },
];

export function ArchiveModeSwitch({
  mode,
  onChange,
}: {
  mode: ArchiveMode;
  onChange: (mode: ArchiveMode) => void;
}) {
  const t = useTranslator(coreDict);
  return (
    <div className="ct-segmented" role="group" aria-label={t("archiveViewAria")}>
      {MODE_DEFS.map(({ id, labelKey, icon: Icon }) => {
        const label = t(labelKey);
        return (
          <button
            key={id}
            type="button"
            className={mode === id ? "active" : ""}
            aria-pressed={mode === id}
            onClick={() => onChange(id)}
            title={label}
          >
            <Icon size={15} />
            <span>{label}</span>
          </button>
        );
      })}
    </div>
  );
}

interface ArchiveViewProps {
  client: ApiClient;
  theme: ThemeMode;
  mode: ArchiveMode;
  filter: ArchiveFilter;
  onFilterChange: (next: ArchiveFilter) => void;
  chats: ChatSummaryItem[];
  tags: TagCount[];
  projects: ProjectSummary[];
  accounts: GoogleAccountSummary[];
  accountCatalog: AccountOption[];
  selectedChatId: string | null;
  refreshSignal: number;
  scrollMemo: RefObject<number>;
  onSelectChat: (chatId: string) => void;
  onEditProject: (projectId: string) => void;
  onProjectsChanged: () => void;
  onOpenSources: () => void;
}

/** The archive under one filter, shown as a list, a graph, media or statistics. */
export function ArchiveView({
  client,
  theme,
  mode,
  filter,
  onFilterChange,
  chats,
  tags,
  projects,
  accounts,
  accountCatalog,
  selectedChatId,
  refreshSignal,
  scrollMemo,
  onSelectChat,
  onEditProject,
  onProjectsChanged,
  onOpenSources,
}: ArchiveViewProps) {
  const { intlLocale, plural } = useI18n();
  const t = useTranslator(coreDict);
  const [projectChats, setProjectChats] = useState<{
    id: string;
    chats: ReadonlySet<string>;
  } | null>(null);
  const [projectError, setProjectError] = useState<string | null>(null);

  useEffect(() => {
    if (!filter.project) return;
    let cancelled = false;
    setProjectError(null);
    client
      .listProjectChats(filter.project)
      .then((items) => {
        if (!cancelled) {
          setProjectChats({
            id: filter.project,
            chats: new Set(items.map((i) => i.chat_id)),
          });
        }
      })
      .catch((err) => {
        if (!cancelled) setProjectError(err instanceof Error ? err.message : String(err));
      });
    return () => {
      cancelled = true;
    };
  }, [client, filter.project, refreshSignal]);

  const projectSet = projectChats?.id === filter.project ? projectChats.chats : null;
  const projectLoading = Boolean(filter.project) && projectSet === null && !projectError;

  const visible = useMemo(
    () =>
      filterChats(chats, filter, projectSet).sort((a, b) =>
        b.updated_at.localeCompare(a.updated_at),
      ),
    [chats, filter, projectSet],
  );
  const visibleIds = useMemo(
    () => (isFilterActive(filter) ? new Set(visible.map((c) => c.chat_id)) : null),
    [filter, visible],
  );
  const providers = useMemo(() => [...new Set(chats.map((c) => c.provider))], [chats]);
  const project = projects.find((p) => p.id === filter.project) ?? null;

  const changeFilter = useCallback(
    (next: ArchiveFilter) => {
      scrollMemo.current = 0;
      onFilterChange(next);
    },
    [onFilterChange, scrollMemo],
  );
  const selectProject = useCallback(
    (id: string) => changeFilter({ ...filter, project: id }),
    [changeFilter, filter],
  );

  return (
    <div className="ct-archive">
      <div className="ct-archive-head">
        {project && (
          <div className="ct-project-head">
            <div>
              <h2>{project.name}</h2>
              <p>
                {project.summary ||
                  t("projectNoDescription", {
                    kind: PROJECT_KIND_LABELS[project.kind ?? "project"],
                  })}
              </p>
            </div>
            <button
              type="button"
              className="btn-secondary"
              onClick={() => onEditProject(project.id)}
            >
              <Settings2 size={14} />
              <span>{t("configure")}</span>
            </button>
          </div>
        )}
        <FilterBar
          filter={filter}
          onChange={changeFilter}
          providers={providers}
          accountCatalog={accountCatalog}
          tags={tags}
          projects={projects}
        >
          <span className="ct-filter-count" role="status">
            {projectLoading
              ? t("loading")
              : `${visible.length.toLocaleString(intlLocale)} ${plural(visible.length, ["чат", "чата", "чатов"], ["chat", "chats"])}`}
          </span>
        </FilterBar>
        {projectError && <div className="error-banner">{projectError}</div>}
      </div>

      {mode === "graph" ? (
        <Suspense fallback={<div className="ct-empty">{t("loadingGraph")}</div>}>
          <GraphView
            client={client}
            theme={theme}
            selectedChatId={selectedChatId}
            refreshSignal={refreshSignal}
            accounts={accounts}
            filter={filter}
            visibleChatIds={visibleIds}
            onProjectChange={selectProject}
            onProjectsChanged={onProjectsChanged}
            onSelectChat={onSelectChat}
          />
        </Suspense>
      ) : mode === "media" ? (
        <Suspense fallback={<div className="ct-empty">{t("loadingMedia")}</div>}>
          <MediaView
            client={client}
            refreshSignal={refreshSignal}
            accounts={accounts}
            visibleChatIds={visibleIds}
            onSelectChat={onSelectChat}
          />
        </Suspense>
      ) : mode === "stats" ? (
        <Suspense fallback={<div className="ct-empty">{t("loadingStats")}</div>}>
          <StatsView
            client={client}
            refreshSignal={refreshSignal}
            filter={filter}
            onFilterChange={changeFilter}
            onSelectChat={onSelectChat}
          />
        </Suspense>
      ) : visible.length > 0 ? (
        <ArchiveList
          // A new filter is a new list: start from its first page.
          key={JSON.stringify(filter)}
          chats={visible}
          accountLabel={(c) =>
            resolveChatAccountLabel(accounts, c.provider, c.account_id, c.account_label)
          }
          scrollMemo={scrollMemo}
          onSelectChat={onSelectChat}
          onSelectTag={(tag) => changeFilter({ ...filter, tag })}
        />
      ) : projectLoading ? null : (
        <div className="ct-empty">
          <strong>{chats.length === 0 ? t("archiveEmptyTitle") : t("noMatchingChatsTitle")}</strong>
          <p>
            {chats.length === 0 ? t("archiveEmptyDesc") : t("noMatchingChatsDesc")}
          </p>
          <button
            type="button"
            className="btn-secondary"
            onClick={() => (chats.length === 0 ? onOpenSources() : changeFilter(EMPTY_FILTER))}
          >
            {chats.length === 0 ? t("connectService") : t("resetFilters")}
          </button>
        </div>
      )}
    </div>
  );
}
