import { useEffect, useMemo, useRef, useState } from "react";
import { ChevronUp, Maximize2, Minimize2, X } from "lucide-react";
import type { ApiClient } from "../api/client";
import type { GetChatResponse, GoogleAccountSummary, MessageNode } from "../api/types";
import { ChatView } from "./ChatView";
import { getIntlLocale, plural, useTranslator } from "../i18n";
import { chatDict } from "../i18n/locales/chat";
import { extractChatMetadataAccount, resolveChatAccountLabel } from "../utils/accounts";
import { ProjectPicker } from "./ProjectPicker";

interface ChatPreviewSheetProps {
  chatId: string | null;
  client: ApiClient;
  accounts?: GoogleAccountSummary[];
  onProjectAssigned?: () => void;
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
  accounts = [],
  onProjectAssigned,
  onClose,
  onOpenFull,
}: ChatPreviewSheetProps) {
  const t = useTranslator(chatDict);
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
    : t("previewLoadingChat");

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
              transform: `translateY(${
                expanded
                  ? Math.max(0, Math.min(260, dragDeltaY))
                  : Math.max(-120, Math.min(220, dragDeltaY))
              }px)`,
              transition: "none",
            }
          : undefined
      }
      aria-label={t("previewAria")}
    >
      <div
        className="gem-sheet-handle-bar"
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onPointerUp={handlePointerUp}
        onPointerCancel={handlePointerUp}
        title={t("previewDragHint")}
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
              {data.chat.provider}
              {(() => {
                const metaAcc = extractChatMetadataAccount(data.chat.metadata);
                const accLabel = resolveChatAccountLabel(
                  accounts,
                  data.chat.provider,
                  metaAcc.account_id,
                  metaAcc.account_label,
                );
                return accLabel ? ` · ${accLabel}` : "";
              })()}
              {" · "}
              {t("previewMsgCount", {
                count: messages.length,
                unit: plural(messages.length, ["сообщ.", "сообщ.", "сообщ."], ["msg", "msgs"]),
              })}{" "}
              · {new Date(data.chat.updated_at).toLocaleDateString(getIntlLocale())}
            </span>
          )}
        </div>
        <div className="gem-preview-sheet-actions">
          <ProjectPicker
            client={client}
            chatId={chatId}
            compact
            label={t("previewMoveToProject")}
            onAssigned={() => onProjectAssigned?.()}
          />
          <button
            type="button"
            className="gem-icon-btn-xs"
            onClick={() => setExpanded((v) => !v)}
            aria-label={expanded ? t("collapse") : t("previewExpand")}
            title={expanded ? t("collapse") : t("previewExpand")}
          >
            {expanded ? <Minimize2 size={17} /> : <ChevronUp size={17} />}
          </button>
          <button
            type="button"
            className="gem-icon-btn-xs"
            onClick={() => onOpenFull(chatId)}
            aria-label={t("previewOpenFull")}
            title={t("previewOpenFull")}
          >
            <Maximize2 size={17} />
          </button>
          <button
            type="button"
            className="gem-icon-btn-xs"
            onClick={onClose}
            aria-label={t("previewClose")}
            title={t("previewClose")}
          >
            <X size={17} />
          </button>
        </div>
      </div>

      <div className="gem-preview-sheet-body">
        {loading ? (
          <div className="gem-preview-sheet-state">{t("previewLoadingMessages")}</div>
        ) : error ? (
          <div className="gem-preview-sheet-state err">{error}</div>
        ) : !data || messages.length === 0 ? (
          <div className="gem-preview-sheet-state">{t("previewEmpty")}</div>
        ) : (
          <ChatView
            key={data.chat.id}
            chat={data.chat}
            widgetUrls={data.widget_urls}
            client={client}
          />
        )}
      </div>
    </aside>
  );
}
