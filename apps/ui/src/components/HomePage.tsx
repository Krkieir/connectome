import React, { useMemo, useState } from "react";
import { Plug, RefreshCw } from "lucide-react";
import type { ApiClient } from "../api/client";
import { BrainField, type BrainFieldChat, type BrainHighlight } from "./BrainField";
import { useI18n, useTranslator } from "../i18n";
import { coreDict } from "../i18n/locales/core";
import { formatRelativeDay } from "../utils/format";
import { getProviderColor, getProviderLabel } from "../utils/providers";
import "./connectome.css";

export interface HomePageChat extends BrainFieldChat {
  updated_at: string;
}

export interface HomePageProps {
  theme: "dark" | "light";
  client?: ApiClient;
  musicPulse?: boolean;
  localChatsCount?: number;
  messagesCount?: number;
  isSyncing?: boolean;
  paused?: boolean;
  waiting?: boolean;
  chats?: HomePageChat[];
  tags?: { tag: string; count: number }[];
  onSync?: () => void;
  onSelectChat?: (chatId: string) => void;
  onSelectTag?: (tag: string) => void;
}

export const HomePage: React.FC<HomePageProps> = ({
  theme,
  client,
  musicPulse = true,
  localChatsCount = 0,
  messagesCount = 0,
  isSyncing = false,
  paused = false,
  waiting = false,
  chats = [],
  tags = [],
  onSync,
  onSelectChat,
  onSelectTag,
}) => {
  const { intlLocale, plural } = useI18n();
  const t = useTranslator(coreDict);
  const [highlight, setHighlight] = useState<BrainHighlight | null>(null);
  const topTags = useMemo(
    () => [...tags].sort((a, b) => b.count - a.count).slice(0, 7),
    [tags],
  );
  // Список чатов начинается с закреплённых, а здесь нужны последние по дате
  const recent = useMemo(
    () => [...chats].sort((a, b) => b.updated_at.localeCompare(a.updated_at)).slice(0, 3),
    [chats],
  );
  const clear = () => setHighlight(null);
  const isEmpty = localChatsCount === 0;

  return (
    <div className="ct-page">
      <BrainField
        chats={chats}
        theme={theme}
        isSyncing={isSyncing}
        paused={paused}
        waiting={waiting}
        highlight={highlight}
        client={client}
        musicPulse={musicPulse}
        onSelectChat={onSelectChat}
      />

      <section className="ct-hero" aria-label={t("homeAriaLabel")}>
        {isEmpty ? (
          <>
            <h1 className="ct-title">{t("emptyTitle")}</h1>
            <p className="ct-stats">{t("emptyDesc")}</p>
            <button
              type="button"
              className="ct-cta"
              onClick={onSync}
              disabled={isSyncing}
            >
              {isSyncing ? <RefreshCw size={16} className="spin" /> : <Plug size={16} />}
              {isSyncing ? t("loadingChats") : t("connectService")}
            </button>
          </>
        ) : (
          <>
            <h1 className="ct-title">
              {localChatsCount.toLocaleString(intlLocale)}{" "}
              {plural(
                localChatsCount,
                ["разговор", "разговора", "разговоров"],
                ["conversation", "conversations"],
              )}
              . <em>{t("oneMemory")}</em>
            </h1>
            <p className="ct-stats">
              {messagesCount.toLocaleString(intlLocale)}{" "}
              {plural(
                messagesCount,
                ["сообщение", "сообщения", "сообщений"],
                ["message", "messages"],
              )}
              . {t("heroSubtitleSuffix")}
            </p>

            {topTags.length > 0 && (
              <div className="ct-tags">
                {topTags.map((tItem) => (
                  <button
                    key={tItem.tag}
                    type="button"
                    className="ct-tag"
                    onClick={() => onSelectTag?.(tItem.tag)}
                    onMouseEnter={() => setHighlight({ tag: tItem.tag })}
                    onMouseLeave={clear}
                    onFocus={() => setHighlight({ tag: tItem.tag })}
                    onBlur={clear}
                    title={t("findByTagTitle", { tag: tItem.tag })}
                  >
                    {tItem.tag}
                    <span>{tItem.count}</span>
                  </button>
                ))}
              </div>
            )}

            <div className="ct-recent">
              {recent.map((chat) => (
                <button
                  key={chat.chat_id}
                  type="button"
                  className="ct-recent-card"
                  style={
                    { "--provider": getProviderColor(chat.provider) } as React.CSSProperties
                  }
                  onClick={() => onSelectChat?.(chat.chat_id)}
                  onMouseEnter={() => setHighlight({ chatId: chat.chat_id })}
                  onMouseLeave={clear}
                  onFocus={() => setHighlight({ chatId: chat.chat_id })}
                  onBlur={clear}
                  title={chat.custom_title ?? chat.title}
                >
                  <strong>{chat.custom_title ?? chat.title}</strong>
                  <span>
                    {getProviderLabel(chat.provider)}, {formatRelativeDay(chat.updated_at)}
                  </span>
                </button>
              ))}
            </div>
          </>
        )}
      </section>
    </div>
  );
};
