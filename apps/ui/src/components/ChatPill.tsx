import { Loader2 } from "lucide-react";
import type { ChatSummaryItem } from "../api/types";
import { useTranslator } from "../i18n";
import { chatDict } from "../i18n/locales/chat";
import { getProviderColor, getProviderLabel } from "../utils/providers";

interface ChatPillProps {
  chat: ChatSummaryItem;
  active: boolean;
  busy?: boolean;
  onOpen: () => void;
}

/** Строка чата в боковой панели; тон точки — провайдер */
export function ChatPill({ chat, active, busy = false, onOpen }: ChatPillProps) {
  const t = useTranslator(chatDict);
  const title = chat.custom_title ?? chat.title;
  const hint = `${title} · ${getProviderLabel(chat.provider)}${busy ? ` · ${t("chatReplying")}` : ""}`;

  return (
    <button
      type="button"
      className={`gem-chat-pill ${active ? "active" : ""}`}
      aria-busy={busy || undefined}
      onClick={onOpen}
      title={hint}
    >
      {busy ? (
        <Loader2 size={12} className="spin gem-chat-spinner" aria-hidden="true" />
      ) : (
        <span
          className="gem-chat-dot"
          style={{ background: getProviderColor(chat.provider) }}
        />
      )}
      <span className="gem-chat-pill-main">
        <span className="gem-chat-pill-text">{title}</span>
      </span>
    </button>
  );
}
