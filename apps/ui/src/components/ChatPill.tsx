import { Pin } from "lucide-react";
import type { ChatSummaryItem } from "../api/types";
import { getProviderColor, getProviderLabel } from "../utils/providers";

interface ChatPillProps {
  chat: ChatSummaryItem;
  accountLabel?: string | null;
  active: boolean;
  onOpen: () => void;
}

/** Строка чата в боковой панели; тон точки — провайдер */
export function ChatPill({ chat, accountLabel, active, onOpen }: ChatPillProps) {
  const title = chat.custom_title ?? chat.title;
  const hint = [title, getProviderLabel(chat.provider), accountLabel]
    .filter(Boolean)
    .join(" · ");

  return (
    <button
      type="button"
      className={`gem-chat-pill ${active ? "active" : ""}`}
      onClick={onOpen}
      title={hint}
    >
      <span
        className="gem-chat-dot"
        style={{ background: getProviderColor(chat.provider) }}
      />
      <span className="gem-chat-pill-main">
        <span className="gem-chat-pill-text">{title}</span>
        {accountLabel && (
          <span className="gem-chat-pill-account">{accountLabel}</span>
        )}
      </span>
      {chat.is_pinned && <Pin size={12} className="gem-pin-icon" />}
    </button>
  );
}
