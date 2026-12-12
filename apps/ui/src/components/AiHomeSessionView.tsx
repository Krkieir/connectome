import { ArrowLeft, Loader2 } from "lucide-react";
import type { ApiClient } from "../api/client";
import type { BatchTagCandidate, VerifiedCitation } from "../api/types";
import { BatchTagPreviewCard } from "./BatchTagPreviewCard";
import { GeminiSparkle } from "./GeminiSparkle";
import { MarkdownView } from "./MarkdownView";

export interface AiSessionTurn {
  id: string;
  role: "user" | "assistant";
  content: string;
  citations?: VerifiedCitation[];
  model?: string;
}

interface AiHomeSessionViewProps {
  client: ApiClient;
  turns: AiSessionTurn[];
  streaming: boolean;
  statusText?: string | null;
  batchTag: {
    topic: string;
    tag: string;
    candidates: BatchTagCandidate[];
  } | null;
  onBatchTagApplied: () => void;
  onOpenChat: (chatId: string) => void;
  onClear: () => void;
}

export function AiHomeSessionView({
  client,
  turns,
  streaming,
  statusText,
  batchTag,
  onBatchTagApplied,
  onOpenChat,
  onClear,
}: AiHomeSessionViewProps) {
  return (
    <div className="gem-chat-scroll">
      <div className="ai-session-topbar">
        <button type="button" className="btn-secondary" onClick={onClear}>
          <ArrowLeft size={14} />
          <span>На главную</span>
        </button>
        <span className="stat-label">
          {batchTag
            ? `Подбор чатов для тега #${batchTag.tag}`
            : "Локальный ассистент по архиву"}
        </span>
      </div>

      <div className="gem-chat-column">
        {turns.map((turn) =>
          turn.role === "user" ? (
            <div key={turn.id} className="gem-turn-user">
              <div className="gem-user-bubble">
                <MarkdownView content={turn.content} />
              </div>
            </div>
          ) : (
            <div key={turn.id} className="gem-turn-model">
              <div className="gem-model-row">
                <div className="gem-model-avatar">
                  <GeminiSparkle size={22} />
                </div>
                <div className="gem-model-body">
                  {turn.content ? (
                    <MarkdownView content={turn.content} />
                  ) : (
                    <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                      <Loader2 size={16} className="spin" />
                      <span className="stat-label">
                        {statusText || "Анализ архива..."}
                      </span>
                    </div>
                  )}

                  {turn.citations && turn.citations.length > 0 && (
                    <div className="ai-citations-wrap">
                      <div className="ai-citations-label">
                        Проверенные источники ({turn.citations.length}):
                      </div>
                      <div className="ai-citations-grid">
                        {turn.citations.map((c, idx) => (
                          <button
                            key={`${c.chat_id}_${c.node_id ?? idx}`}
                            type="button"
                            className="ai-citation-card"
                            onClick={() => onOpenChat(c.chat_id)}
                          >
                            <span className="ai-citation-title">{c.title}</span>
                            <span className="ai-citation-snippet">{c.snippet}</span>
                          </button>
                        ))}
                      </div>
                    </div>
                  )}
                </div>
              </div>
            </div>
          ),
        )}

        {batchTag && (
          <BatchTagPreviewCard
            client={client}
            topic={batchTag.topic}
            tag={batchTag.tag}
            candidates={batchTag.candidates}
            onOpenChat={onOpenChat}
            onApplied={onBatchTagApplied}
          />
        )}

        {streaming && turns.length === 0 && (
          <div className="gem-turn-model">
            <div className="gem-model-row">
              <div className="gem-model-avatar">
                <GeminiSparkle size={22} />
              </div>
              <div className="gem-model-body">
                <Loader2 size={16} className="spin" />
              </div>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
