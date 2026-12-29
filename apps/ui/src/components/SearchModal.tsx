import { useEffect, useMemo, useRef, useState } from "react";
import { Search, SlidersHorizontal, Sparkles, X } from "lucide-react";
import type { ApiClient } from "../api/client";
import type {
  ChatSummaryItem,
  GoogleAccountSummary,
  ProjectSummary,
  TagCount,
} from "../api/types";
import { type AccountOption, resolveChatAccountLabel } from "../utils/accounts";
import { useTranslator } from "../i18n";
import { coreDict } from "../i18n/locales/core";
import { type ArchiveFilter, EMPTY_FILTER, isFilterActive } from "../utils/archiveFilter";
import { formatRelativeDay } from "../utils/format";
import { getProviderColor, getProviderLabel } from "../utils/providers";
import { useChatSearch } from "../utils/useChatSearch";
import { FilterBar } from "./FilterBar";

interface SearchModalProps {
  client: ApiClient;
  chats: ChatSummaryItem[];
  providers: string[];
  tags: TagCount[];
  projects: ProjectSummary[];
  accounts: GoogleAccountSummary[];
  accountCatalog: AccountOption[];
  /** Replaces the placeholder when a chat is being picked for something. */
  hint?: string;
  initialQuery?: string;
  onClose: () => void;
  onSelectChat: (chatId: string) => void;
  /** Missing when a chat is being picked: there is nothing to ask then. */
  onAsk?: (question: string) => void;
  /** The question goes to Gemini, which does not see the archive. */
  asksGemini?: boolean;
}

/** Finds a chat or hands the text over to the AI. Mounted only while open. */
export function SearchModal({
  client,
  chats,
  providers,
  tags,
  projects,
  accounts,
  accountCatalog,
  hint,
  initialQuery = "",
  onClose,
  onSelectChat,
  onAsk,
  asksGemini = false,
}: SearchModalProps) {
  const t = useTranslator(coreDict);
  const [query, setQuery] = useState(initialQuery);
  /** Enter was pressed before the results for the current text arrived. */
  const [enterQueued, setEnterQueued] = useState(false);
  const [filter, setFilter] = useState<ArchiveFilter>(EMPTY_FILTER);
  const [onlyActiveBranch, setOnlyActiveBranch] = useState(true);
  const [includeThinking, setIncludeThinking] = useState(true);
  const [filtersOpen, setFiltersOpen] = useState(false);
  /** Row chosen with the keyboard or mouse; `null` keeps the default one. */
  const [picked, setPicked] = useState<number | null>(null);
  const listRef = useRef<HTMLDivElement>(null);

  const { hits, loading, error } = useChatSearch(client, chats, query, {
    filter,
    onlyActiveBranch,
    includeThinking,
  });
  const text = query.trim();
  const recent = useMemo(
    () => [...chats].sort((a, b) => b.updated_at.localeCompare(a.updated_at)).slice(0, 8),
    [chats],
  );
  const searching = text !== "" || isFilterActive(filter);
  const canAsk = Boolean(onAsk) && text !== "";

  const rows = searching
    ? hits.map((h) => ({ ...h, meta: h.snippet }))
    : recent.map((c) => ({ ...c, meta: null }));
  const askIndex = canAsk ? rows.length : -1;
  const total = rows.length + (canAsk ? 1 : 0);
  const selected = Math.min(picked ?? 0, Math.max(0, total - 1));

  useEffect(() => {
    setPicked(null);
    setEnterQueued(false);
  }, [query, filter]);

  useEffect(() => {
    if (picked === null) return;
    listRef.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest" });
  }, [picked]);

  const ask = () => {
    if (!canAsk) return;
    onAsk?.(text);
    onClose();
  };
  const activate = (index: number) => {
    if (index === askIndex) {
      ask();
      return;
    }
    const row = rows[index];
    if (!row) return;
    onSelectChat(row.chat_id);
    onClose();
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === "Escape") {
      e.preventDefault();
      onClose();
    } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      if (total === 0) return;
      e.preventDefault();
      setPicked((selected + (e.key === "ArrowDown" ? 1 : total - 1)) % total);
    } else if (e.key === "Enter" && e.target instanceof HTMLInputElement) {
      e.preventDefault();
      if (e.ctrlKey || e.metaKey) ask();
      // While results are loading the rows still belong to the previous text.
      else if (loading) setEnterQueued(true);
      else activate(selected);
    }
  };

  useEffect(() => {
    if (!enterQueued || loading) return;
    setEnterQueued(false);
    activate(selected);
  });

  return (
    <div
      className="gem-search-modal-backdrop"
      onClick={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
      onKeyDown={onKeyDown}
    >
      <div
        className="gem-search-modal"
        role="dialog"
        aria-modal="true"
        aria-label={onAsk ? t("searchOrAsk") : t("pickChatTitle")}
      >
        <div className="gem-search-modal-header">
          <Search size={18} className="gem-search-icon" />
          <input
            type="text"
            className="gem-search-modal-input"
            value={query}
            placeholder={hint ?? t("searchPlaceholder")}
            aria-label={hint ?? t("searchOrAsk")}
            onChange={(e) => setQuery(e.target.value)}
            autoFocus
          />
          <button
            type="button"
            className={`gem-icon-btn-xs ${filtersOpen || isFilterActive(filter) ? "active" : ""}`}
            onClick={() => setFiltersOpen((v) => !v)}
            aria-expanded={filtersOpen}
            title={t("filters")}
          >
            <SlidersHorizontal size={15} />
          </button>
          <button type="button" className="gem-icon-btn-xs" onClick={onClose} title={t("close")}>
            <X size={16} />
          </button>
        </div>

        {filtersOpen && (
          <div className="ct-palette-filters">
            <FilterBar
              filter={filter}
              onChange={setFilter}
              providers={providers}
              accountCatalog={accountCatalog}
              tags={tags}
              projects={projects}
            />
            <label className="checkbox-inline">
              <input
                type="checkbox"
                checked={!onlyActiveBranch}
                onChange={(e) => setOnlyActiveBranch(!e.target.checked)}
              />
              <span>{t("searchInOtherBranches")}</span>
            </label>
            <label className="checkbox-inline">
              <input
                type="checkbox"
                checked={includeThinking}
                onChange={(e) => setIncludeThinking(e.target.checked)}
              />
              <span>{t("searchInThinking")}</span>
            </label>
          </div>
        )}

        <div className="gem-search-modal-body" ref={listRef} role="listbox" aria-label={t("chatsLabel")}>
          {rows.length > 0 && (
            <div className="ct-palette-label">
              {searching ? t("chatsLabel") : t("recentLabel")}
            </div>
          )}
          {rows.map((row, i) => (
            <button
              key={row.chat_id}
              type="button"
              role="option"
              aria-selected={i === selected}
              className={`ct-palette-row ${i === selected ? "selected" : ""}`}
              onMouseMove={() => i !== selected && setPicked(i)}
              onClick={() => activate(i)}
            >
              <span
                className="gem-chat-dot"
                style={{ background: getProviderColor(row.provider) }}
              />
              <span className="ct-palette-text">
                <strong>{row.custom_title ?? row.title}</strong>
                {row.meta && <small>{row.meta}</small>}
              </span>
              <span className="ct-palette-meta">
                {[
                  getProviderLabel(row.provider),
                  resolveChatAccountLabel(
                    accounts,
                    row.provider,
                    row.account_id,
                    row.account_label,
                  ),
                  formatRelativeDay(row.updated_at),
                ]
                  .filter(Boolean)
                  .join(" · ")}
              </span>
            </button>
          ))}
          {error && <div className="error-banner">{error}</div>}
          {searching && rows.length === 0 && !error && (
            <div className="gem-search-modal-empty">
              {loading ? t("searching") : t("noChatsFound")}
            </div>
          )}
          {canAsk && (
            <button
              type="button"
              role="option"
              aria-selected={selected === askIndex}
              className={`ct-palette-row ask ${selected === askIndex ? "selected" : ""}`}
              onMouseMove={() => selected !== askIndex && setPicked(askIndex)}
              onClick={ask}
            >
              <Sparkles size={16} />
              <span className="ct-palette-text">
                <strong>
                  {t("askTargetTitle", { target: asksGemini ? "Gemini" : "AI", text })}
                </strong>
                <small>
                  {asksGemini ? t("askGeminiHint") : t("askAiHint")}
                </small>
              </span>
              <kbd className="gem-kbd">Ctrl Enter</kbd>
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
