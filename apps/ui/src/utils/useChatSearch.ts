import { useEffect, useState } from "react";
import type { ApiClient } from "../api/client";
import type { ChatSummaryItem } from "../api/types";
import {
  type ArchiveFilter,
  EMPTY_FILTER,
  filterChats,
  isFilterActive,
  periodStart,
} from "./archiveFilter";
import { fuzzyMatchAny } from "./fuzzy";

export type ChatSearchRow = Pick<
  ChatSummaryItem,
  "chat_id" | "title" | "custom_title" | "provider" | "account_id" | "account_label" | "updated_at"
> & { snippet: string | null };

export interface ChatSearchOptions {
  filter?: ArchiveFilter;
  onlyActiveBranch?: boolean;
  includeThinking?: boolean;
  limit?: number;
}

/**
 * Debounced typo-tolerant search, one row per chat. Matches titles/tags locally
 * with fuzzy tolerance and merges with backend archive search (FTS5 + fuzzy).
 * Without a query and a filter it finds nothing.
 */
export function useChatSearch(
  client: ApiClient,
  chats: ChatSummaryItem[],
  query: string,
  {
    filter = EMPTY_FILTER,
    onlyActiveBranch = true,
    includeThinking = true,
    limit = 50,
  }: ChatSearchOptions = {},
): { hits: ChatSearchRow[]; loading: boolean; error: string | null } {
  const text = query.trim();
  const enabled = text !== "" || isFilterActive(filter);
  const [state, setState] = useState<{
    hits: ChatSearchRow[];
    loading: boolean;
    error: string | null;
  }>({ hits: [], loading: false, error: null });

  useEffect(() => {
    if (!enabled) {
      setState({ hits: [], loading: false, error: null });
      return;
    }
    let cancelled = false;
    setState((s) => ({ ...s, loading: true }));
    const timer = window.setTimeout(async () => {
      try {
        const [found, inProject] = await Promise.all([
          client.searchArchive({
            query: text,
            provider: filter.provider || null,
            account_id: filter.account || null,
            tags: filter.tag ? [filter.tag] : [],
            date_from: periodStart(filter.period),
            only_active_branch: onlyActiveBranch,
            include_thinking: includeThinking,
            // The backend cannot search inside a project, so more hits are taken to choose from.
            limit: filter.project ? 1000 : limit * 3,
            offset: 0,
          }),
          filter.project ? client.listProjectChats(filter.project) : null,
        ]);
        if (cancelled) return;
        const allowed = inProject && new Set(inProject.map((c) => c.chat_id));
        const byTitle = text
          ? filterChats(chats, filter, allowed)
              .map((c) => ({
                chat: c,
                score: fuzzyMatchAny([c.custom_title, c.title, ...(c.tags ?? [])], text),
              }))
              .filter((entry) => entry.score > 0)
              .sort(
                (a, b) =>
                  b.score - a.score || b.chat.updated_at.localeCompare(a.chat.updated_at),
              )
              .map(({ chat: c }) => ({
                ...c,
                snippet: found.find((h) => h.chat_id === c.chat_id)?.snippet ?? null,
              }))
          : [];
        const seen = new Set<string>();
        const hits = [...byTitle, ...found].filter((h) => {
          if (seen.has(h.chat_id) || (allowed && !allowed.has(h.chat_id))) return false;
          seen.add(h.chat_id);
          return true;
        });
        setState({ hits: hits.slice(0, limit), loading: false, error: null });
      } catch (err) {
        if (!cancelled) {
          setState({
            hits: [],
            loading: false,
            error: err instanceof Error ? err.message : String(err),
          });
        }
      }
    }, 150);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [client, chats, enabled, text, filter, onlyActiveBranch, includeThinking, limit]);

  return state;
}
