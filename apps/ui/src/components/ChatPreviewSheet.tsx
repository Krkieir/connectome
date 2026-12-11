import { useEffect, useMemo, useRef, useState } from "react";
import { ChevronUp, Maximize2, Minimize2, X } from "lucide-react";
import type { ApiClient } from "../api/client";
import type { GetChatResponse, MessageNode } from "../api/types";
import { MarkdownView } from "./MarkdownView";

interface ChatPreviewSheetProps {
  chatId: string | null;
  client: ApiClient;
  onClose: () => void;
  onOpenFull: (chatId: string) => void;
}

function collectLinearBranch(data: GetChatResponse): MessageNode[] {
  const { chat } = data;
  const chain: MessageNode[] = [];
  const visited = new Set<string>();
  let cursor: string | undefined =
    chat.active_leaf_id && chat.nodes[chat.active_leaf_id]
      ? chat.active_leaf_id
      : undefined;

  if (cursor) {
    while (cursor && !visited.has(cursor)) {
      visited.add(cursor);
      const node: MessageNode | undefined = chat.nodes[cursor];
      if (!node) break;
      chain.push(node);
      cursor = node.parent_id ?? undefined;
    }
    chain.reverse();
    return chain;
  }

  return Object.values(chat.nodes);
}

export function ChatPreviewSheet({
  chatId,
  client,
  onClose,
  onOpenFull,
}: ChatPreviewSheetProps) {
  const [data, setData] = useState<GetChatResponse | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [expanded, setExpanded] = useState(false);
  const [dragDeltaY, setDragDeltaY] = useState(0);
  const dragStartYRef = useRef<number | null>(null);

  useEffect(() => {
    if (!chatId) {
      setData(null);
      return;
    }
    let cancelled = false;
    setLoading(true);
    setError(null);
    setExpanded(false);
    setDragDeltaY(0);
    client
      .getChat(chatId)
      .then((res) => {
        if (!cancelled) setData(res);
      })
      .catch((err) => {
        if (!cancelled) {
          setError(err instanceof Error ? err.message : String(err));
        }
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [chatId, client]);

  const messages = useMemo(() => (data ? collectLinearBranch(data) : []), [data]);

  if (!chatId) return null;

  const title = data
    ? data.annotation?.custom_title ?? data.chat.title
    : "Загрузка чата...";

  const handlePointerDown = (e: React.PointerEvent) => {
    dragStartYRef.current = e.clientY;
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  };

  const handlePointerMove = (e: React.PointerEvent) => {
    if (dragStartYRef.current === null) return;
    setDragDeltaY(e.clientY - dragStartYRef.current);
  };

  const handlePointerUp = () => {
    if (dragStartYRef.current === null) return;
    const dy = dragDeltaY;
    dragStartYRef.current = null;
    setDragDeltaY(0);

    if (dy < -60) {
      setExpanded(true);
    } else if (dy > 70) {
      if (expanded) {
        setExpanded(false);
      } else {
        onClose();
      }
    }
  };

  return (
    <aside
      className={`gem-preview-sheet ${expanded ? "expanded" : "peek"}`}
      style={
        dragDeltaY !== 0
          ? {
              transform: `translateY(${Math.max(-120, Math.min(220, dragDeltaY))}px)`,
              transition: "none",
            }
          : undefined
      }
      aria-label="Превью чата"
    >
      <div
        className="gem-sheet-handle-bar"
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onPointerUp={handlePointerUp}
        onPointerCancel={handlePointerUp}
        title="Потяните вверх для полного экрана или вниз чтобы закрыть"
      >
        <div className="gem-sheet-handle" />
      </div>

      <div className="gem-preview-sheet-head">
        <div className="gem-preview-sheet-title-wrap">
          <h3 className="gem-preview-sheet-title" title={title}>
            {title}
          </h3>
          {data && (
            <span className="gem-preview-sheet-meta">
              {data.chat.provider} · {messages.length} сообщ. ·{" "}
              {new Date(data.chat.updated_at).toLocaleDateString("ru-RU")}
            </span>
          )}
        </div>
        <div className="gem-preview-sheet-actions">
          <button
            type="button"
            className="gem-icon-btn-xs"
            onClick={() => setExpanded((v) => !v)}
            title={expanded ? "Свернуть" : "Развернуть на весь экран"}
          >
            {expanded ? <Minimize2 size={15} /> : <ChevronUp size={15} />}
          </button>
          <button
            type="button"
            className="gem-icon-btn-xs"
            onClick={() => onOpenFull(chatId)}
            title="Открыть чат полностью"
          >
            <Maximize2 size={15} />
          </button>
          <button
            type="button"
            className="gem-icon-btn-xs"
            onClick={onClose}
            title="Закрыть превью"
          >
            <X size={15} />
          </button>
        </div>
      </div>

      <div className="gem-preview-sheet-body">
        {loading ? (
          <div className="gem-preview-sheet-state">Загрузка сообщений...</div>
        ) : error ? (
          <div className="gem-preview-sheet-state err">{error}</div>
        ) : messages.length === 0 ? (
          <div className="gem-preview-sheet-state">В чате нет сообщений.</div>
        ) : (
          <div className="gem-preview-messages">
            {messages.map((msg) => (
              <div key={msg.id} className={`gem-preview-msg ${msg.role}`}>
                <div className="gem-preview-msg-role">
                  {msg.role === "user"
                    ? "Вы"
                    : msg.role === "assistant"
                      ? "Ассистент"
                      : msg.role}
                </div>
                <div className="gem-preview-msg-content">
                  <MarkdownView content={msg.content_md} />
                </div>
              </div>
            ))}
          </div>
        )}
      </div>
    </aside>
  );
}
