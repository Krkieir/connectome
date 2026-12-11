import { useEffect, useRef, useState } from "react";
import { Search, SlidersHorizontal, X } from "lucide-react";
import type { ApiClient } from "../api/client";
import type { SearchHit, SearchQuery, TagCount } from "../api/types";

interface SearchModalProps {
  open: boolean;
  client: ApiClient;
  tags: TagCount[];
  onClose: () => void;
  onSelectChat: (chatId: string) => void;
}

export function SearchModal({
  open,
  client,
  tags,
  onClose,
  onSelectChat,
}: SearchModalProps) {
  const [queryText, setQueryText] = useState("");
  const [providerFilter, setProviderFilter] = useState("");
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
    if (!open) return;
    const trimmed = queryText.trim();
    if (!trimmed && !providerFilter && !tagFilter) {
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
    tagFilter,
    onlyActiveBranch,
    includeThinking,
    client,
  ]);

  if (!open) return null;

  const hasCriteria = Boolean(queryText.trim() || providerFilter || tagFilter);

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
            placeholder="Поиск по сообщениям, заголовкам и заметкам... (ё = е)"
            onChange={(e) => setQueryText(e.target.value)}
          />
          {(queryText || providerFilter || tagFilter) && (
            <button
              type="button"
              className="gem-icon-btn-xs"
              onClick={() => {
                setQueryText("");
                setProviderFilter("");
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
            className={`gem-icon-btn-xs ${filtersOpen || providerFilter || tagFilter ? "active" : ""}`}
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
            <select
              className="gem-chip-select"
              value={providerFilter}
              onChange={(e) => setProviderFilter(e.target.value)}
            >
              <option value="">Провайдер: Все</option>
              <option value="gemini">Gemini</option>
              <option value="chatgpt">ChatGPT</option>
              <option value="claude">Claude</option>
              <option value="deepseek">DeepSeek</option>
            </select>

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
              {hits.map((hit, i) => (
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
                      <span className="gem-hit-provider">{hit.provider}</span>
                      <span className="gem-hit-date">
                        {new Date(hit.updated_at).toLocaleDateString("ru-RU")}
                      </span>
                    </span>
                  </div>
                  <div className="gem-hit-snippet">{hit.snippet}</div>
                </button>
              ))}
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
