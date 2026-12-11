import React from "react";
import { ConnectomeBackground } from "./ConnectomeBackground";
import "./connectome.css";

export interface HomePageRecentChat {
  chat_id: string;
  title: string;
  custom_title?: string | null;
}

export interface HomePageTag {
  tag: string;
}

export interface HomePageProps {
  localChatsCount?: number;
  messagesCount?: number;
  isSyncing?: boolean;
  recentChats?: HomePageRecentChat[];
  tags?: HomePageTag[];
  /** URL логотипа (по умолчанию /icon.png) */
  logoSrc?: string;
  onSyncGemini?: () => void;
  onSelectChat?: (chatId: string) => void;
  onOpenSearch?: () => void;
}

export const HomePage: React.FC<HomePageProps> = ({
  localChatsCount = 0,
  messagesCount = 0,
  isSyncing = false,
  recentChats = [],
  tags = [],
  logoSrc = "/icon.png",
  onSyncGemini,
  onSelectChat,
  onOpenSearch,
}) => {
  return (
    <div className="ct-page">
      <ConnectomeBackground isSyncing={isSyncing} />

      <section className="ct-hero" aria-label="Главная страница Connectome">
        <div className="ct-logo">
          <img src={logoSrc} alt="Connectome" />
        </div>

        <h1 className="ct-title">Привет, это Connectome</h1>

        <p className="ct-stats">
          Локальных чатов: <strong>{localChatsCount}</strong>
          <span className="ct-stats-sep">·</span>
          Сообщений: <strong>{messagesCount}</strong>
        </p>

        <div className="ct-actions">
          <div className="ct-actions-row">
            <button
              type="button"
              className="ct-pill-btn"
              onClick={onSyncGemini}
              disabled={isSyncing}
            >
              <svg
                className={`ct-sync-icon ${
                  isSyncing ? "ct-sync-icon--spinning" : ""
                }`}
                viewBox="0 0 24 24"
                aria-hidden="true"
              >
                <path d="M21 12a9 9 0 0 0-9-9 9.75 9.75 0 0 0-6.74 2.74L3 8" />
                <path d="M3 3v5h5" />
                <path d="M3 12a9 9 0 0 0 9 9 9.75 9.75 0 0 0 6.74-2.74L21 16" />
                <path d="M16 16h5v5" />
              </svg>
              <span className="ct-pill-label">
                {isSyncing ? "Синхронизация..." : "Синхронизировать с Gemini"}
              </span>
            </button>

            {recentChats.slice(0, 3).map((chat) => (
              <button
                key={chat.chat_id}
                type="button"
                className="ct-pill-btn"
                onClick={() => onSelectChat?.(chat.chat_id)}
                title={chat.custom_title ?? chat.title}
              >
                <span className="ct-pill-label">
                  {chat.custom_title ?? chat.title}
                </span>
              </button>
            ))}
          </div>

          {tags.length > 0 && (
            <div className="ct-actions-row">
              {tags.slice(0, 2).map((t) => (
                <button
                  key={t.tag}
                  type="button"
                  className="ct-pill-btn"
                  onClick={onOpenSearch}
                >
                  <span className="ct-pill-label">#{t.tag}</span>
                </button>
              ))}
            </div>
          )}
        </div>
      </section>
    </div>
  );
};
