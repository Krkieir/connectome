import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Link2, Loader2, Network, Plus, Sparkles, X } from "lucide-react";
import type { ApiClient } from "../api/client";
import type {
  ChatActionKind,
  ChatAnnotation,
  ChatDocument,
  ChatSummaryItem,
  GoogleAccountSummary,
} from "../api/types";
import { ChatDetails, ChatProjectSection } from "./ChatDetails";

export type ChatPanelTab = "notes" | "links" | "details";

const TABS: { id: ChatPanelTab; label: string }[] = [
  { id: "notes", label: "Заметки" },
  { id: "links", label: "Проект и связи" },
  { id: "details", label: "Сведения" },
];

const SAVE_DELAY_MS = 600;

function emptyAnnotation(chatId: string): ChatAnnotation {
  return {
    schema_version: 1,
    chat_id: chatId,
    custom_title: null,
    tags: [],
    pinned_node_ids: [],
    notes_md: "",
    manual_links: [],
    updated_at: new Date().toISOString(),
  };
}

interface ChatPanelProps {
  chat: ChatDocument;
  annotation: ChatAnnotation | null;
  allChats: ChatSummaryItem[];
  accounts: GoogleAccountSummary[];
  client: ApiClient;
  tab: ChatPanelTab;
  onTabChange: (tab: ChatPanelTab) => void;
  onSaved: (ann: ChatAnnotation) => void;
  onProjectChanged: () => void;
  onOpenChat: (chatId: string) => void;
  onShowInGraph: () => void;
  onClose: () => void;
}

/** Everything the user adds to a chat or can look up about it. Mount with `key={chat.id}`. */
export function ChatPanel({
  chat,
  annotation,
  allChats,
  accounts,
  client,
  tab,
  onTabChange,
  onSaved,
  onProjectChanged,
  onOpenChat,
  onShowInGraph,
  onClose,
}: ChatPanelProps) {
  const [draft, setDraft] = useState<ChatAnnotation>(annotation ?? emptyAnnotation(chat.id));
  const [saveState, setSaveState] = useState<"idle" | "saving" | "saved" | "error">("idle");
  const [newTag, setNewTag] = useState("");
  const [linkQuery, setLinkQuery] = useState("");
  const [linkLabel, setLinkLabel] = useState("");
  const [aiBusy, setAiBusy] = useState<ChatActionKind | null>(null);
  const [aiMessage, setAiMessage] = useState<string | null>(null);

  /** Edits that are not on disk yet. */
  const pending = useRef<ChatAnnotation | null>(null);
  const timer = useRef<number | undefined>(undefined);
  const mounted = useRef(true);
  const latest = useRef({ annotation, onSaved });
  latest.current = { annotation, onSaved };

  const flush = useCallback(async () => {
    window.clearTimeout(timer.current);
    const edits = pending.current;
    if (!edits) return;
    if (mounted.current) setSaveState("saving");
    try {
      const saved = await client.saveAnnotation({
        ...edits,
        // Pinning happens outside this panel, so the draft may hold an old state.
        pinned: latest.current.annotation?.pinned ?? edits.pinned,
        remote_pinned: latest.current.annotation?.remote_pinned ?? edits.remote_pinned,
        updated_at: new Date().toISOString(),
      });
      // Anything typed during the request stays pending for the next save.
      if (pending.current === edits) pending.current = null;
      latest.current.onSaved(saved);
      if (mounted.current && !pending.current) setSaveState("saved");
    } catch {
      if (mounted.current) setSaveState("error");
    }
  }, [client]);

  const edit = (patch: Partial<ChatAnnotation>) => {
    const next = { ...(pending.current ?? draft), ...patch };
    pending.current = next;
    setDraft(next);
    setSaveState("saving");
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => void flush(), SAVE_DELAY_MS);
  };

  useEffect(() => {
    if (!pending.current) setDraft(annotation ?? emptyAnnotation(chat.id));
  }, [annotation, chat.id]);

  // Closing the panel or switching chats must not lose the last edit.
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      void flush();
    };
  }, [flush]);

  const runAi = async (action: ChatActionKind) => {
    if (aiBusy) return;
    setAiBusy(action);
    setAiMessage(null);
    try {
      await flush();
      const res = await client.aiChatAction({ chat_id: chat.id, action, apply: true });
      const refreshed = await client.getChat(chat.id);
      if (refreshed.annotation) onSaved(refreshed.annotation);
      setAiMessage(
        action === "summarize_to_notes"
          ? "Краткое содержание добавлено в заметки"
          : action === "suggest_tags"
            ? res.suggested_tags.length > 0
              ? `Добавлены теги: ${res.suggested_tags.join(", ")}`
              : "Новых тегов не нашлось"
            : res.suggested_links.length > 0
              ? `Добавлено связей: ${res.suggested_links.length}`
              : "Похожих чатов не нашлось",
      );
    } catch (err) {
      setAiMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setAiBusy(null);
    }
  };

  const aiButton = (action: ChatActionKind, label: string) => (
    <button
      type="button"
      className="ct-ai-btn"
      disabled={aiBusy !== null}
      onClick={() => void runAi(action)}
    >
      {aiBusy === action ? <Loader2 size={13} className="spin" /> : <Sparkles size={13} />}
      <span>{label}</span>
    </button>
  );

  const addTag = () => {
    const tag = newTag.trim().replace(/^#/, "");
    if (tag && !draft.tags.includes(tag)) edit({ tags: [...draft.tags, tag] });
    setNewTag("");
  };

  const addLink = (targetId: string) => {
    edit({
      manual_links: [
        ...draft.manual_links,
        {
          target_chat_id: targetId,
          label: linkLabel.trim() || null,
          created_at: new Date().toISOString(),
        },
      ],
    });
    setLinkQuery("");
    setLinkLabel("");
  };

  const linkMatches = useMemo(() => {
    const q = linkQuery.trim().toLowerCase();
    if (!q) return [];
    const taken = new Set([chat.id, ...draft.manual_links.map((l) => l.target_chat_id)]);
    return allChats
      .filter((c) => !taken.has(c.chat_id) && (c.custom_title ?? c.title).toLowerCase().includes(q))
      .slice(0, 6);
  }, [allChats, chat.id, draft.manual_links, linkQuery]);

  return (
    <aside className="ct-panel" aria-label="Заметки и сведения о чате">
      <div className="ct-panel-head">
        <div className="ct-tabs" role="tablist">
          {TABS.map((t) => (
            <button
              key={t.id}
              type="button"
              role="tab"
              aria-selected={tab === t.id}
              className={tab === t.id ? "active" : ""}
              onClick={() => onTabChange(t.id)}
            >
              {t.label}
            </button>
          ))}
        </div>
        <button type="button" className="gem-icon-btn-xs" onClick={onClose} title="Закрыть панель">
          <X size={16} />
        </button>
      </div>

      <div className="ct-panel-body" role="tabpanel">
        {tab === "notes" && (
          <>
            <div className="field-group">
              <label htmlFor="ct-title">Название</label>
              <input
                id="ct-title"
                type="text"
                value={draft.custom_title ?? ""}
                placeholder={chat.title}
                onChange={(e) =>
                  edit({ custom_title: e.target.value.trim() ? e.target.value : null })
                }
              />
            </div>

            <div className="field-group">
              <div className="ct-field-head">
                <label htmlFor="ct-tag">Теги</label>
                {aiButton("suggest_tags", "Подобрать")}
              </div>
              <div className="ct-tag-input">
                {draft.tags.map((tag) => (
                  <span key={tag} className="tag-chip">
                    {tag}
                    <button
                      type="button"
                      className="tag-remove"
                      title={`Убрать тег ${tag}`}
                      onClick={() => edit({ tags: draft.tags.filter((t) => t !== tag) })}
                    >
                      <X size={12} />
                    </button>
                  </span>
                ))}
                <input
                  id="ct-tag"
                  type="text"
                  value={newTag}
                  placeholder={draft.tags.length ? "Ещё тег" : "Добавить тег"}
                  onChange={(e) => setNewTag(e.target.value)}
                  onBlur={addTag}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" || e.key === ",") {
                      e.preventDefault();
                      addTag();
                    }
                  }}
                />
              </div>
            </div>

            <div className="field-group ct-notes">
              <div className="ct-field-head">
                <label htmlFor="ct-notes">Заметки</label>
                {aiButton("summarize_to_notes", "Кратко пересказать")}
              </div>
              <textarea
                id="ct-notes"
                value={draft.notes_md}
                placeholder="Мысли, выводы, что сделать дальше…"
                onChange={(e) => edit({ notes_md: e.target.value })}
              />
            </div>
          </>
        )}

        {tab === "links" && (
          <>
            <ChatProjectSection chat={chat} client={client} onChanged={onProjectChanged} />

            <div className="field-group">
              <div className="ct-field-head">
                <label htmlFor="ct-link">Связанные чаты</label>
                {aiButton("suggest_links", "Найти похожие")}
              </div>
              {draft.manual_links.map((link) => {
                const target = allChats.find((c) => c.chat_id === link.target_chat_id);
                const title = target?.custom_title ?? target?.title ?? link.target_chat_id;
                return (
                  <div key={link.target_chat_id} className="ct-link-row">
                    <Link2 size={14} />
                    <button
                      type="button"
                      className="ct-link-open"
                      disabled={!target}
                      onClick={() => onOpenChat(link.target_chat_id)}
                    >
                      <span>{title}</span>
                      {link.label && <small>{link.label}</small>}
                    </button>
                    <button
                      type="button"
                      className="gem-icon-btn-xs"
                      title={`Убрать связь с «${title}»`}
                      onClick={() =>
                        edit({
                          manual_links: draft.manual_links.filter(
                            (l) => l.target_chat_id !== link.target_chat_id,
                          ),
                        })
                      }
                    >
                      <X size={13} />
                    </button>
                  </div>
                );
              })}
              <input
                id="ct-link"
                type="text"
                value={linkQuery}
                placeholder="Название чата, который нужно связать"
                onChange={(e) => setLinkQuery(e.target.value)}
              />
              {linkQuery.trim() && (
                <>
                  <input
                    type="text"
                    value={linkLabel}
                    placeholder="Подпись связи, если нужна"
                    aria-label="Подпись связи"
                    onChange={(e) => setLinkLabel(e.target.value)}
                  />
                  <div className="ct-link-matches">
                    {linkMatches.map((c) => (
                      <button key={c.chat_id} type="button" onClick={() => addLink(c.chat_id)}>
                        <Plus size={13} />
                        <span>{c.custom_title ?? c.title}</span>
                      </button>
                    ))}
                    {linkMatches.length === 0 && <p>Такого чата нет</p>}
                  </div>
                </>
              )}
            </div>

            <button type="button" className="btn-secondary" onClick={onShowInGraph}>
              <Network size={14} />
              <span>Показать в графе</span>
            </button>
          </>
        )}

        {tab === "details" && <ChatDetails chat={chat} accounts={accounts} />}
      </div>

      <div className="ct-panel-foot" role="status">
        {aiMessage ??
          (saveState === "saving"
            ? "Сохраняю…"
            : saveState === "saved"
              ? "Сохранено"
              : saveState === "error"
                ? "Не удалось сохранить. Измените текст, чтобы повторить."
                : "Изменения сохраняются сами")}
      </div>
    </aside>
  );
}
