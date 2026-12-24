import { Fragment, useLayoutEffect, useRef, useState, type RefObject } from "react";
import { Image as ImageIcon, Pin } from "lucide-react";
import type { ChatSummaryItem } from "../api/types";
import { dateGroupLabel, formatRelativeDay, pluralRu } from "../utils/format";
import { getProviderColor, getProviderLabel } from "../utils/providers";

const PAGE = 200;

interface ArchiveListProps {
  chats: ChatSummaryItem[];
  accountLabel: (chat: ChatSummaryItem) => string | null;
  /** Kept by the parent so that coming back from a chat returns to the same place. */
  scrollMemo: RefObject<number>;
  onSelectChat: (chatId: string) => void;
  onSelectTag: (tag: string) => void;
}

/** Every chat of the archive, newest first, grouped by date. */
export function ArchiveList({
  chats,
  accountLabel,
  scrollMemo,
  onSelectChat,
  onSelectTag,
}: ArchiveListProps) {
  const ref = useRef<HTMLDivElement>(null);
  // Enough rows for the remembered position, 45 px being the shortest row.
  const [limit, setLimit] = useState(() => PAGE + Math.ceil((scrollMemo.current ?? 0) / 45));

  useLayoutEffect(() => {
    if (ref.current) ref.current.scrollTop = scrollMemo.current ?? 0;
  }, [scrollMemo]);

  return (
    <div
      className="ct-list"
      ref={ref}
      onScroll={(e) => {
        scrollMemo.current = e.currentTarget.scrollTop;
      }}
    >
      <div className="ct-list-inner">
        {chats.slice(0, limit).map((c, i) => {
          const group = dateGroupLabel(c.updated_at);
          const isFirst = i === 0 || dateGroupLabel(chats[i - 1].updated_at) !== group;
          const account = accountLabel(c);
          return (
            <Fragment key={c.chat_id}>
              {isFirst && <h3 className="ct-list-group">{group}</h3>}
              <div className="ct-row">
                <span
                  className="gem-chat-dot"
                  style={{ background: getProviderColor(c.provider) }}
                  aria-hidden="true"
                />
                <button
                  type="button"
                  className="ct-row-main"
                  onClick={() => onSelectChat(c.chat_id)}
                >
                  <span className="ct-row-title">
                    {c.custom_title ?? c.title}
                    {c.is_pinned && <Pin size={12} aria-label="Закреплён" />}
                  </span>
                  <span className="ct-row-meta">
                    {[
                      getProviderLabel(c.provider),
                      account,
                      `${c.message_count} ${pluralRu(c.message_count, "сообщение", "сообщения", "сообщений")}`,
                    ]
                      .filter(Boolean)
                      .join(" · ")}
                    {c.attachment_count > 0 && (
                      <span className="ct-row-media">
                        <ImageIcon size={11} aria-label="Вложения" />
                        {c.attachment_count}
                      </span>
                    )}
                  </span>
                </button>
                <span className="ct-row-tags">
                  {c.tags.slice(0, 3).map((t) => (
                    <button key={t} type="button" onClick={() => onSelectTag(t)}>
                      {t}
                    </button>
                  ))}
                </span>
                <time className="ct-row-date" dateTime={c.updated_at}>
                  {formatRelativeDay(c.updated_at)}
                </time>
              </div>
            </Fragment>
          );
        })}
        {chats.length > limit && (
          <button
            type="button"
            className="btn-secondary ct-list-more"
            onClick={() => setLimit((n) => n + PAGE)}
          >
            Показать ещё {Math.min(PAGE, chats.length - limit)}
          </button>
        )}
      </div>
    </div>
  );
}
