import { useEffect, useMemo, useRef, useState } from "react";
import { Search, SlidersHorizontal, X } from "lucide-react";
import type { ApiClient } from "../api/client";
import type {
  GoogleAccountSummary,
  SearchHit,
  SearchQuery,
  TagCount,
} from "../api/types";
import { AccountSelect } from "./AccountSelect";
import { ProviderSelect } from "./ProviderSelect";
import {
  type AccountOption,
  accountsForProviderFilter,
  resolveChatAccountLabel,
} from "../utils/accounts";
import { getProviderLabel } from "../utils/providers";

interface SearchModalProps {
  open: boolean;
  client: ApiClient;
  tags: TagCount[];
  accounts?: GoogleAccountSummary[];
  accountCatalog?: AccountOption[];
  /** Replaces the input placeholder when search is used to pick a chat for something. */
  hint?: string;
  /** Тег, с которым окно открывается сразу отфильтрованным */
  initialTag?: string | null;
  onClose: () => void;
  onSelectChat: (chatId: string) => void;
}

export function SearchModal({
  open,
  client,
  tags,
  accounts = [],
  accountCatalog = [],
  hint,
  initialTag = null,
  onClose,
  onSelectChat,
}: SearchModalProps) {
  const [queryText, setQueryText] = useState("");
  const [providerFilter, setProviderFilter] = useState("");
  const [accountFilter, setAccountFilter] = useState("");
  const [tagFilter, setTagFilter] = useState("");
  const [onlyActiveBranch, setOnlyActiveBranch] = useState(true);
  const [includeThinking, setIncludeThinking] = useState(true);
  const [filtersOpen, setFiltersOpen] = useState(false);
  const [hits, setHits] = useState<SearchHit[]>([]);
  const [loading, setLoading] = useState(false);
  const [selectedIndex, setSelectedIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!open) return;
    setSelectedIndex(0);
    const id = window.setTimeout(() => {
      inputRef.current?.focus();
    }, 30);
    return () => window.clearTimeout(id);
  }, [open]);

  useEffect(() => {
    if (!open || !initialTag) return;
    setQueryText("");
    setProviderFilter("");
    setAccountFilter("");
    setTagFilter(initialTag);
    setFiltersOpen(true);
  }, [open, initialTag]);

  const accountGroups = useMemo(
    () => accountsForProviderFilter(accountCatalog, providerFilter),
    [accountCatalog, providerFilter],
  );

  useEffect(() => {
    if (!open) return;
    const trimmed = queryText.trim();
    if (!trimmed && !providerFilter && !accountFilter && !tagFilter) {
      setHits([]);
      setLoading(false);
      return;
    }

    let cancelled = false;
    setLoading(true);
    const timer = window.setTimeout(async () => {
      try {
        const q: SearchQuery = {
          query: trimmed,
          provider: providerFilter || null,
          account_id: accountFilter || null,
          tags: tagFilter ? [tagFilter] : [],
          only_active_branch: onlyActiveBranch,
          include_thinking: includeThinking,
          limit: 50,
          offset: 0,
        };
        const res = await client.searchArchive(q);
        if (!cancelled) {
          setHits(res);
          setSelectedIndex(0);
        }
      } catch {
        if (!cancelled) {
          setHits([]);
        }
      } finally {
        if (!cancelled) {
          setLoading(false);
        }
      }
    }, 150);

    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [
    open,
    queryText,
    providerFilter,
    accountFilter,
    tagFilter,
    onlyActiveBranch,
    includeThinking,
    client,
  ]);

  if (!open) return null;

  const hasCriteria = Boolean(
    queryText.trim() || providerFilter || accountFilter || tagFilter,
  );

  const handleKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === "Escape") {
      e.preventDefault();
      onClose();
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      setSelectedIndex((idx) => (hits.length > 0 ? (idx + 1) % hits.length : 0));
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setSelectedIndex((idx) =>
        hits.length > 0 ? (idx - 1 + hits.length) % hits.length : 0,
      );
    } else if (e.key === "Enter" && hits[selectedIndex]) {
      e.preventDefault();
      onSelectChat(hits[selectedIndex].chat_id);
      onClose();
    }
  };

  return (
    <div
      className="gem-search-modal-backdrop"
      onClick={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
      onKeyDown={handleKeyDown}
    >
      <div
        className="gem-search-modal"
        role="dialog"
        aria-modal="true"
        aria-label="Поиск по чатам"
      >
        <div className="gem-search-modal-header">
          <Search size={18} className="gem-search-icon" />
          <input
            ref={inputRef}
            type="text"
            className="gem-search-modal-input"
            value={queryText}
            placeholder={hint ?? "Поиск по сообщениям, заголовкам и заметкам... (ё = е)"}
            onChange={(e) => setQueryText(e.target.value)}
          />
          {(queryText || providerFilter || accountFilter || tagFilter) && (
            <button
              type="button"
              className="gem-icon-btn-xs"
              onClick={() => {
                setQueryText("");
                setProviderFilter("");
                setAccountFilter("");
                setTagFilter("");
                setHits([]);
                inputRef.current?.focus();
              }}
              title="Очистить"
            >
              <X size={15} />
            </button>
          )}
          <button
            type="button"
            className={`gem-icon-btn-xs ${filtersOpen || providerFilter || accountFilter || tagFilter ? "active" : ""}`}
            onClick={() => setFiltersOpen((v) => !v)}
            title="Фильтры"
          >
            <SlidersHorizontal size={15} />
          </button>
          <button
            type="button"
            className="gem-icon-btn-xs"
            onClick={onClose}
            title="Закрыть (Esc)"
          >
            <X size={16} />
          </button>
        </div>

        {filtersOpen && (
          <div className="gem-search-modal-filters">
            <ProviderSelect
              className="gem-chip-select"
              value={providerFilter}
              allLabel="Провайдер: Все"
              onChange={(val) => {
                setProviderFilter(val);
                setAccountFilter("");
              }}
            />

            <AccountSelect
              className="gem-chip-select"
              value={accountFilter}
              onChange={(val) => {
                setAccountFilter(val);
                if (val && !providerFilter && accountGroups.targetProvider) {
                  setProviderFilter(accountGroups.targetProvider);
                }
              }}
              targetProvider={accountGroups.targetProvider}
              connected={accountGroups.connected}
              historical={accountGroups.historical}
            />

            <select
              className="gem-chip-select"
              value={tagFilter}
              onChange={(e) => setTagFilter(e.target.value)}
            >
              <option value="">Тег: Все</option>
              {tags.map((t) => (
                <option key={t.tag} value={t.tag}>
                  #{t.tag} ({t.count})
                </option>
              ))}
            </select>

            <button
              type="button"
              className={`gem-filter-chip ${onlyActiveBranch ? "active" : ""}`}
              onClick={() => setOnlyActiveBranch((v) => !v)}
            >
              Активная ветка
            </button>
            <button
              type="button"
              className={`gem-filter-chip ${includeThinking ? "active" : ""}`}
              onClick={() => setIncludeThinking((v) => !v)}
            >
              Thinking
            </button>
          </div>
        )}

        <div className="gem-search-modal-body">
          {!hasCriteria ? (
            <div className="gem-search-modal-empty">
              Введите запрос или выберите фильтр. Поддерживается полнотекстовый
              поиск FTS5 по всем синхронизированным аккаунтам.
            </div>
          ) : loading ? (
            <div className="gem-search-modal-empty">Поиск...</div>
          ) : hits.length === 0 ? (
            <div className="gem-search-modal-empty">
              Совпадений в локальном индексе не найдено.
            </div>
          ) : (
            <div className="gem-search-modal-results">
              {hits.map((hit, i) => {
                const accLabel = resolveChatAccountLabel(
                  accounts,
                  hit.provider,
                  hit.account_id,
                  hit.account_label,
                );
                return (
                <button
                  key={`${hit.chat_id}_${hit.node_id ?? i}`}
                  type="button"
                  className={`gem-search-hit gem-search-modal-hit ${i === selectedIndex ? "selected" : ""}`}
                  onMouseEnter={() => setSelectedIndex(i)}
                  onClick={() => {
                    onSelectChat(hit.chat_id);
                    onClose();
                  }}
                >
                  <div className="gem-hit-title">
                    <span>{hit.custom_title ?? hit.title}</span>
                    <span className="gem-hit-meta">
                      <span className="gem-hit-provider">{getProviderLabel(hit.provider)}</span>
                      {accLabel && (
                        <span className="gem-hit-account">{accLabel}</span>
                      )}
                      <span className="gem-hit-date">
                        {new Date(hit.updated_at).toLocaleDateString("ru-RU")}
                      </span>
                    </span>
                  </div>
                  <div className="gem-hit-snippet">{hit.snippet}</div>
                </button>
                );
              })}
            </div>
          )}
        </div>

        <div className="gem-search-modal-footer">
          <span>↑↓ навигация · Enter открыть · Esc закрыть</span>
          {hasCriteria && !loading && <span>Найдено: {hits.length}</span>}
        </div>
      </div>
    </div>
  );
}
