import { useEffect, useState } from "react";
import { Check, Copy, ExternalLink, X } from "lucide-react";
import type { ApiClient } from "../api/client";
import type {
  ChatAnnotation,
  ChatDocument,
  ChatPassportFacet,
  ChatProjectContextLink,
  GoogleAccountSummary,
  ProjectSummary,
} from "../api/types";
import { extractChatMetadataAccount, resolveChatAccountLabel } from "../utils/accounts";
import { PROJECT_KIND_LABELS } from "./ProjectCard";
import { ProjectPicker } from "./ProjectPicker";

interface ChatInfoPopoverProps {
  chat: ChatDocument;
  annotation: ChatAnnotation | null;
  isPinned: boolean;
  accounts?: GoogleAccountSummary[];
  client?: ApiClient;
  onProjectChanged?: () => void;
  onClose: () => void;
}

export function ChatInfoPopover({
  chat,
  annotation,
  isPinned,
  accounts = [],
  client,
  onProjectChanged,
  onClose,
}: ChatInfoPopoverProps) {
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const [projects, setProjects] = useState<ProjectSummary[]>([]);
  const [currentProject, setCurrentProject] = useState<ProjectSummary | null>(null);
  const [passportIntent, setPassportIntent] = useState<string | null>(null);
  const [passportArtifacts, setPassportArtifacts] = useState<string[]>([]);
  const [passportFacets, setPassportFacets] = useState<ChatPassportFacet[]>([]);
  const [contextLinks, setContextLinks] = useState<ChatProjectContextLink[]>([]);
  const [isInbox, setIsInbox] = useState(false);

  const loadProjectContext = async () => {
    if (!client) return;
    try {
      const [projList, graph, inbox] = await Promise.all([
        client.listProjects(),
        client.getGraph(),
        client.listInboxChats(500, 0),
      ]);
      setProjects(projList);
      const node = graph.nodes.find((n) => n.chat_id === chat.id);
      const linkedIds = node?.project_ids ?? [];
      const pid = linkedIds[0] ?? null;
      if (pid) {
        const matched = projList.find((p) => p.id === pid) ?? null;
        setCurrentProject(matched);
        setIsInbox(false);
        const pChats = await client.listProjectChats(pid);
        const item = pChats.find((c) => c.chat_id === chat.id);
        setPassportIntent(item?.intent ?? null);
        setPassportArtifacts(item?.artifacts ?? []);
        setContextLinks(
          linkedIds
            .map((lid) => {
              const p = projList.find((x) => x.id === lid);
              if (!p) return null;
              return {
                project_id: p.id,
                project_name: p.name,
                project_kind: p.kind ?? "project",
                project_status: p.status,
                role: lid === pid ? (item?.role ?? "primary") : "facet",
                context_note: lid === pid ? item?.context_note : null,
                confidence: item?.confidence ?? 1,
                is_manual: Boolean(item?.is_manual),
                source: item?.source ?? "reduce",
              } as ChatProjectContextLink;
            })
            .filter((x): x is ChatProjectContextLink => x !== null),
        );
        setPassportFacets([]);
      } else {
        setCurrentProject(null);
        setContextLinks([]);
        const inboxItem = inbox.find((i) => i.chat_id === chat.id);
        setIsInbox(Boolean(inboxItem));
        setPassportIntent(inboxItem?.intent ?? null);
        setPassportArtifacts(inboxItem?.artifacts ?? []);
        setPassportFacets(inboxItem?.facets ?? []);
      }
    } catch {
      // Ignore if backend unavailable
    }
  };

  useEffect(() => {
    void loadProjectContext();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [chat.id, client]);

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
        {client && (
          <div className="gem-info-row proj-info-section">
            <span className="gem-info-label">Проект</span>
            <div className="proj-info-val">
              <div style={{ display: "flex", alignItems: "center", gap: 6, flexWrap: "wrap" }}>
                {currentProject ? (
                  <span className="badge">{currentProject.name}</span>
                ) : isInbox ? (
                  <span className="badge">Inbox</span>
                ) : (
                  <span className="badge">Разовый / без проекта</span>
                )}
                <ProjectPicker
                  client={client}
                  chatId={chat.id}
                  currentProjectId={currentProject?.id ?? null}
                  projects={projects}
                  compact
                  label="Сменить проект"
                  onAssigned={() => {
                    void loadProjectContext();
                    onProjectChanged?.();
                  }}
                />
              </div>
              {passportIntent && (
                <div className="proj-chat-intent" style={{ marginTop: 4 }}>
                  {passportIntent}
                </div>
              )}
              {contextLinks.length > 0 && (
                <div style={{ display: "flex", flexWrap: "wrap", gap: 4, marginTop: 4 }}>
                  {contextLinks.map((lk) => (
                    <span
                      key={lk.project_id}
                      className="proj-anchor-chip"
                      title={lk.context_note ?? lk.role}
                    >
                      {PROJECT_KIND_LABELS[lk.project_kind]}: {lk.project_name}
                      {lk.role === "facet" ? " (грань)" : ""}
                    </span>
                  ))}
                </div>
              )}
              {passportFacets.length > 0 && (
                <div style={{ display: "flex", flexWrap: "wrap", gap: 4, marginTop: 4 }}>
                  {passportFacets.map((f, idx) => (
                    <span
                      key={`${f.topic}-${idx}`}
                      className="proj-anchor-chip"
                      title={f.summary}
                    >
                      {f.topic}
                      {f.emotional_tone ? ` · ${f.emotional_tone}` : ""}
                    </span>
                  ))}
                </div>
              )}
              {passportArtifacts.length > 0 && (
                <div className="proj-anchors-list" style={{ marginTop: 4 }}>
                  {passportArtifacts.slice(0, 6).map((a) => (
                    <span key={a} className="proj-anchor-chip">
                      {a}
                    </span>
                  ))}
                </div>
              )}
            </div>
          </div>
        )}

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
