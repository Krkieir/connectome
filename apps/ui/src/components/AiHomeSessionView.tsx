import { useState } from "react";
import { ChevronDown, FolderKanban, Loader2, Sparkles, Wrench } from "lucide-react";
import type { ApiClient } from "../api/client";
import type { BatchTagCandidate, VerifiedCitation } from "../api/types";
import { BatchTagPreviewCard } from "./BatchTagPreviewCard";
import { GeminiSparkle } from "./GeminiSparkle";
import { MarkdownView } from "./MarkdownView";
import { getIntlLocale, useTranslator } from "../i18n";
import { chatDict } from "../i18n/locales/chat";

export interface CliToolCallMeta {
  name?: string;
  args?: Record<string, unknown>;
  ok?: boolean;
  result_preview?: string;
}

export interface CliUsageMeta {
  input_tokens?: number;
  output_tokens?: number;
  thinking_tokens?: number;
  cache_read_tokens?: number;
  total_tokens?: number;
}

export interface AiSessionTurn {
  id: string;
  role: "user" | "assistant";
  content: string;
  thinking?: string | null;
  thinkingElapsedSecs?: number | null;
  toolCalls?: CliToolCallMeta[];
  usage?: CliUsageMeta | null;
  durationSecs?: number | null;
  citations?: VerifiedCitation[];
  model?: string;
}

function formatMetaSummary(
  t: ReturnType<typeof useTranslator<typeof chatDict.ru>>,
  usage?: CliUsageMeta | null,
  durationSecs?: number | null,
): string | null {
  const intlLocale = getIntlLocale();
  const parts: string[] = [];
  if (typeof durationSecs === "number" && durationSecs > 0) {
    parts.push(t("metaSeconds", { value: durationSecs.toFixed(1) }));
  }
  if (usage) {
    const total = usage.total_tokens ?? ((usage.input_tokens ?? 0) + (usage.output_tokens ?? 0));
    if (total > 0) parts.push(t("metaTokens", { value: total.toLocaleString(intlLocale) }));
    if (typeof usage.thinking_tokens === "number" && usage.thinking_tokens > 0) {
      parts.push(
        t("metaThinkingTokens", { value: usage.thinking_tokens.toLocaleString(intlLocale) }),
      );
    }
  }
  return parts.length > 0 ? parts.join(" · ") : null;
}

interface AiHomeSessionViewProps {
  client: ApiClient;
  turns: AiSessionTurn[];
  streaming: boolean;
  statusText?: string | null;
  project?: { id: string; name: string } | null;
  batchTag: {
    topic: string;
    tag: string;
    candidates: BatchTagCandidate[];
  } | null;
  onBatchTagApplied: () => void;
  onOpenChat: (chatId: string) => void;
  onOpenProject?: (projectId: string) => void;
}

export function AiHomeSessionView({
  client,
  turns,
  streaming,
  statusText,
  project,
  batchTag,
  onBatchTagApplied,
  onOpenChat,
  onOpenProject,
}: AiHomeSessionViewProps) {
  const t = useTranslator(chatDict);
  const intlLocale = getIntlLocale();
  const [expandedThinking, setExpandedThinking] = useState<Record<string, boolean>>({});
  return (
    <div className="gem-chat-scroll">
      <div className="gem-chat-column">
        {project && (
          <div className="ct-session-project-row">
            <button
              type="button"
              className="ct-session-project-badge"
              onClick={() => onOpenProject?.(project.id)}
              title={t("openProject")}
            >
              <FolderKanban size={13} />
              <span>{t("projectBadge", { name: project.name })}</span>
            </button>
          </div>
        )}
        {turns.map((turn) =>
          turn.role === "user" ? (
            <div key={turn.id} className="gem-turn-user">
              <div className="gem-user-bubble">
                <MarkdownView content={turn.content} />
              </div>
            </div>
          ) : (() => {
            const isThinkingOpen = Boolean(expandedThinking[turn.id]);
            const hasThinkingText = Boolean(turn.thinking && turn.thinking.trim().length > 0);
            const thinkingTokens = turn.usage?.thinking_tokens ?? 0;
            const thinkingLabel =
              typeof turn.thinkingElapsedSecs === "number" && turn.thinkingElapsedSecs > 0
                ? t("thinkingWithDuration", {
                    duration: t("metaSeconds", { value: turn.thinkingElapsedSecs.toFixed(1) }),
                  })
                : t("showThinking");
            const metaLine = formatMetaSummary(t, turn.usage, turn.durationSecs);
            return (
            <div key={turn.id} className="gem-turn-model">
              <div className="gem-model-row">
                <div className="gem-model-avatar">
                  <GeminiSparkle size={22} />
                </div>
                <div className="gem-model-body">
                  {hasThinkingText ? (
                    <div className="gem-thinking-wrap">
                      <button
                        type="button"
                        className={`gem-thinking-pill ${isThinkingOpen ? "open" : ""}`}
                        onClick={() =>
                          setExpandedThinking((prev) => ({
                            ...prev,
                            [turn.id]: !isThinkingOpen,
                          }))
                        }
                      >
                        <Sparkles size={13} />
                        <span>{thinkingLabel}</span>
                        <ChevronDown
                          size={14}
                          className={`gem-thinking-chevron ${isThinkingOpen ? "open" : ""}`}
                        />
                      </button>
                      {isThinkingOpen && (
                        <div className="gem-thinking-content">
                          <MarkdownView content={turn.thinking ?? ""} />
                        </div>
                      )}
                    </div>
                  ) : thinkingTokens > 0 ? (
                    <div className="gem-thinking-wrap">
                      <span
                        className="gem-thinking-pill gem-thinking-tokens-only"
                        title={t("thinkingTokensOnlyTitle")}
                      >
                        <Sparkles size={13} />
                        <span>
                          {t("thoughtTokens", { count: thinkingTokens.toLocaleString(intlLocale) })}
                        </span>
                      </span>
                    </div>
                  ) : null}

                  {turn.toolCalls && turn.toolCalls.length > 0 && (
                    <div className="gem-tool-calls-row">
                      {turn.toolCalls.map((tc, idx) => (
                        <span
                          key={`${tc.name ?? "tool"}_${idx}`}
                          className={`gem-tool-call-badge${tc.ok === false ? " error" : ""}`}
                          title={
                            [
                              tc.args ? JSON.stringify(tc.args, null, 2).slice(0, 400) : "",
                              tc.result_preview ? `→ ${tc.result_preview}` : "",
                            ]
                              .filter(Boolean)
                              .join("\n") || tc.name
                          }
                        >
                          <Wrench size={11} />
                          <span>{tc.name ?? "tool"}</span>
                        </span>
                      ))}
                    </div>
                  )}

                  {turn.content ? (
                    <MarkdownView content={turn.content} />
                  ) : (
                    <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                      <Loader2 size={16} className="spin" />
                      <span className="stat-label">
                        {statusText || t("readingArchive")}
                      </span>
                    </div>
                  )}

                  {metaLine && <div className="gem-response-meta">{metaLine}</div>}

                  {turn.citations && turn.citations.length > 0 && (
                    <div className="ai-citations-wrap">
                      <div className="ai-citations-label">
                        {t("sourcesCountColon", { count: turn.citations.length })}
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
            );
          })(),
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
