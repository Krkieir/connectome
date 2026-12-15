import { useState } from "react";
import { Check, Copy, ExternalLink, X } from "lucide-react";
import type { ChatAnnotation, ChatDocument, GoogleAccountSummary } from "../api/types";
import { extractChatMetadataAccount, resolveChatAccountLabel } from "../utils/accounts";

interface ChatInfoPopoverProps {
  chat: ChatDocument;
  annotation: ChatAnnotation | null;
  isPinned: boolean;
  accounts?: GoogleAccountSummary[];
  onClose: () => void;
}

export function ChatInfoPopover({
  chat,
  annotation,
  isPinned,
  accounts = [],
  onClose,
}: ChatInfoPopoverProps) {
  const [copiedKey, setCopiedKey] = useState<string | null>(null);

  const nodes = Object.values(chat.nodes);
  const userMsgs = nodes.filter((n) => n.role === "user").length;
  const assistantMsgs = nodes.filter((n) => n.role === "assistant").length;
  const attachmentCount = nodes.reduce((sum, n) => sum + n.attachments.length, 0);
  const widgetCount = nodes.reduce((sum, n) => sum + n.widgets.length, 0);
  const branchesCount = nodes.filter((n) => n.children_ids.length > 1).length + 1;

  const metaAcc = extractChatMetadataAccount(chat.metadata);
  const accountLabel = resolveChatAccountLabel(
    accounts,
    chat.provider,
    metaAcc.account_id,
    metaAcc.account_label,
  );

  const copyText = (key: string, val: string) => {
    void navigator.clipboard.writeText(val);
    setCopiedKey(key);
    window.setTimeout(() => setCopiedKey(null), 1500);
  };

  return (
    <div className="gem-info-popover" role="dialog" aria-label="Информация о чате">
      <div className="gem-info-popover-head">
        <span>Информация о чате</span>
        <button
          type="button"
          className="gem-icon-btn-xs"
          onClick={onClose}
          title="Закрыть"
        >
          <X size={14} />
        </button>
      </div>

      <div className="gem-info-grid">
        <div className="gem-info-row">
          <span className="gem-info-label">ID в архиве</span>
          <span className="gem-info-val mono">
            {chat.id}
            <button
              type="button"
              className="gem-icon-btn-xs"
              onClick={() => copyText("id", chat.id)}
              title="Копировать ID"
            >
              {copiedKey === "id" ? <Check size={12} /> : <Copy size={12} />}
            </button>
          </span>
        </div>

        <div className="gem-info-row">
          <span className="gem-info-label">Внешний ID</span>
          <span className="gem-info-val mono">
            {chat.external_id}
            <button
              type="button"
              className="gem-icon-btn-xs"
              onClick={() => copyText("ext", chat.external_id)}
              title="Копировать внешний ID"
            >
              {copiedKey === "ext" ? <Check size={12} /> : <Copy size={12} />}
            </button>
          </span>
        </div>

        <div className="gem-info-row">
          <span className="gem-info-label">Создан</span>
          <span className="gem-info-val">
            {new Date(chat.created_at).toLocaleString("ru-RU")}
          </span>
        </div>

        <div className="gem-info-row">
          <span className="gem-info-label">Обновлён</span>
          <span className="gem-info-val">
            {new Date(chat.updated_at).toLocaleString("ru-RU")}
          </span>
        </div>

        <div className="gem-info-row">
          <span className="gem-info-label">Провайдер</span>
          <span className="gem-info-val">
            {chat.provider}
            {accountLabel ? ` · ${accountLabel}` : ""}
          </span>
        </div>

        {chat.model && (
          <div className="gem-info-row">
            <span className="gem-info-label">Модель</span>
            <span className="gem-info-val">{chat.model}</span>
          </div>
        )}

        <div className="gem-info-row">
          <span className="gem-info-label">Сообщений</span>
          <span className="gem-info-val">
            {nodes.length} ({userMsgs} польз. / {assistantMsgs} ИИ)
          </span>
        </div>

        <div className="gem-info-row">
          <span className="gem-info-label">Веток / Медиа / Виджеты</span>
          <span className="gem-info-val">
            {branchesCount} / {attachmentCount} / {widgetCount}
          </span>
        </div>

        <div className="gem-info-row">
          <span className="gem-info-label">Закреплён</span>
          <span className="gem-info-val">
            {isPinned
              ? annotation?.remote_pinned && !annotation?.pinned
                ? "Да (из Gemini)"
                : "Да"
              : "Нет"}
          </span>
        </div>

        <div className="gem-info-row">
          <span className="gem-info-label">Content Hash</span>
          <span className="gem-info-val mono">
            {chat.content_hash.slice(0, 12)}…
            <button
              type="button"
              className="gem-icon-btn-xs"
              onClick={() => copyText("hash", chat.content_hash)}
              title="Копировать полный SHA-256"
            >
              {copiedKey === "hash" ? <Check size={12} /> : <Copy size={12} />}
            </button>
          </span>
        </div>

        {chat.source_url && (
          <div className="gem-info-row">
            <span className="gem-info-label">Оригинал</span>
            <a
              className="gem-info-link"
              href={chat.source_url}
              target="_blank"
              rel="noreferrer"
            >
              Открыть в {chat.provider}
              <ExternalLink size={12} />
            </a>
          </div>
        )}
      </div>
    </div>
  );
}
