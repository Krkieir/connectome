import React, { useMemo, useState } from "react";
import { Plug, RefreshCw } from "lucide-react";
import { BrainField, type BrainFieldChat, type BrainHighlight } from "./BrainField";
import { formatRelativeDay, pluralRu } from "../utils/format";
import { getProviderColor, getProviderLabel } from "../utils/providers";
import "./connectome.css";

export interface HomePageChat extends BrainFieldChat {
  updated_at: string;
}

export interface HomePageProps {
  theme: "dark" | "light";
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
        onSelectChat={onSelectChat}
      />

      <section className="ct-hero" aria-label="Главная страница Connectome">
        {isEmpty ? (
          <>
            <h1 className="ct-title">Здесь вырастет ваша память</h1>
            <p className="ct-stats">
              Каждый разговор с ИИ станет нейроном в этой сети. Архив хранится
              только на вашем компьютере.
            </p>
            <button
              type="button"
              className="ct-cta"
              onClick={onSync}
              disabled={isSyncing}
            >
              {isSyncing ? <RefreshCw size={16} className="spin" /> : <Plug size={16} />}
              {isSyncing ? "Загружаю чаты…" : "Подключить сервис"}
            </button>
          </>
        ) : (
          <>
            <h1 className="ct-title">
              {localChatsCount.toLocaleString("ru-RU")}{" "}
              {pluralRu(localChatsCount, "разговор", "разговора", "разговоров")}.{" "}
              <em>Одна память.</em>
            </h1>
            <p className="ct-stats">
              {messagesCount.toLocaleString("ru-RU")}{" "}
              {pluralRu(messagesCount, "сообщение", "сообщения", "сообщений")}.
              Каждая крупная точка — чат, нажмите на неё, чтобы открыть.
            </p>

            {topTags.length > 0 && (
              <div className="ct-tags">
                {topTags.map((t) => (
                  <button
                    key={t.tag}
                    type="button"
                    className="ct-tag"
                    onClick={() => onSelectTag?.(t.tag)}
                    onMouseEnter={() => setHighlight({ tag: t.tag })}
                    onMouseLeave={clear}
                    onFocus={() => setHighlight({ tag: t.tag })}
                    onBlur={clear}
                    title={`Найти чаты с тегом #${t.tag}`}
                  >
                    {t.tag}
                    <span>{t.count}</span>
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
