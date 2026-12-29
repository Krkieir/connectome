import { useEffect, useState } from "react";
import { Check, Loader2, Tag } from "lucide-react";
import type { ApiClient } from "../api/client";
import type { BatchTagCandidate } from "../api/types";
import { plural, useTranslator } from "../i18n";
import { chatDict } from "../i18n/locales/chat";

export interface BatchTagMetadataPayload {
  topic: string;
  tag: string;
  candidates: BatchTagCandidate[];
}

export function BatchTagPreviewCard({
  client,
  topic,
  tag,
  candidates,
  onOpenChat,
  onApplied,
}: {
  client: ApiClient;
  topic: string;
  tag: string;
  candidates: BatchTagCandidate[];
  onOpenChat?: (chatId: string) => void;
  onApplied?: () => void;
}) {
  const t = useTranslator(chatDict);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(
    () => new Set(candidates.filter((c) => c.matched).map((c) => c.chat_id)),
  );
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState<string | null>(null);

  useEffect(() => {
    setSelectedIds(
      new Set(candidates.filter((c) => c.matched).map((c) => c.chat_id)),
    );
    setStatus(null);
  }, [topic, tag, candidates]);

  const toggle = (chatId: string) => {
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (next.has(chatId)) next.delete(chatId);
      else next.add(chatId);
      return next;
    });
  };

  const handleApply = async () => {
    if (busy || selectedIds.size === 0) return;
    setBusy(true);
    setStatus(null);
    try {
      const updated = await client.aiBatchTagApply({
        chat_ids: Array.from(selectedIds),
        tag,
      });
      setStatus(
        t("batchTagApplied", {
          tag,
          count: updated,
          unit: plural(updated, ["чату", "чатам", "чатам"], ["chat", "chats"]),
        }),
      );
      onApplied?.();
    } catch (err) {
      setStatus(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="ai-batch-card">
      <div className="gemini-sync-header">
        <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
          <Tag size={16} />
          <strong>
            {t("batchTagTopic", { topic, tag })}
          </strong>
        </div>
        <button
          type="button"
          className="btn-primary"
          disabled={busy || selectedIds.size === 0}
          onClick={() => void handleApply()}
        >
          {busy ? <Loader2 size={14} className="spin" /> : <Check size={14} />}
          <span>
            {t("batchTagApply", {
              count: selectedIds.size,
              unit: plural(selectedIds.size, ["чату", "чатам", "чатам"], ["chat", "chats"]),
            })}
          </span>
        </button>
      </div>

      {status && <div className="status-banner">{status}</div>}

      {candidates.map((c) => (
        <label key={c.chat_id} className="ai-batch-row">
          <input
            type="checkbox"
            checked={selectedIds.has(c.chat_id)}
            onChange={() => toggle(c.chat_id)}
          />
          <div style={{ flex: 1, minWidth: 0 }}>
            <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
              <button
                type="button"
                className="ai-batch-row-title"
                onClick={(e) => {
                  e.preventDefault();
                  onOpenChat?.(c.chat_id);
                }}
              >
                {c.title}
              </button>
              <span className="stat-label">
                {c.matched ? t("batchTagMatched") : t("batchTagUncertain")} ({c.confidence})
              </span>
            </div>
            <div className="ai-batch-reason">{c.reason}</div>
          </div>
        </label>
      ))}
    </div>
  );
}
