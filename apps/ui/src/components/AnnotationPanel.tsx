import { useEffect, useRef, useState } from "react";
import { Download, Link2, Loader2, Plus, Sparkles, Trash2, X } from "lucide-react";
import type { ApiClient } from "../api/client";
import type {
  ChatActionKind,
  ChatAnnotation,
  ChatDocument,
  ChatSummaryItem,
} from "../api/types";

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

export function AnnotationPanel({
  chat,
  initialAnnotation,
  allChats,
  currentBranchLeafId,
  client,
  onSaved,
}: {
  chat: ChatDocument;
  initialAnnotation: ChatAnnotation | null;
  allChats: ChatSummaryItem[];
  currentBranchLeafId: string | null;
  client: ApiClient;
  onSaved: (ann: ChatAnnotation) => void;
}) {
  const [draft, setDraft] = useState<ChatAnnotation>(
    initialAnnotation ?? emptyAnnotation(chat.id),
  );
  const [newTag, setNewTag] = useState("");
  const [linkTarget, setLinkTarget] = useState("");
  const [linkLabel, setLinkLabel] = useState("");
  const [saveState, setSaveState] = useState<"idle" | "saving" | "saved" | "error">("idle");
  const [exportMsg, setExportMsg] = useState<string | null>(null);
  const [aiBusy, setAiBusy] = useState(false);
  const skipNextAutoSave = useRef(true);

  async function runAiAction(action: ChatActionKind) {
    if (aiBusy) return;
    setAiBusy(true);
    setExportMsg(null);
    try {
      const res = await client.aiChatAction({
        chat_id: chat.id,
        action,
        apply: true,
      });
      const refreshed = await client.getChat(chat.id);
      if (refreshed.annotation) {
        skipNextAutoSave.current = true;
        setDraft(refreshed.annotation);
        onSaved(refreshed.annotation);
      }
      setExportMsg(
        action === "summarize_to_notes"
          ? "Выжимка добавлена в заметки"
          : action === "suggest_tags"
            ? `Добавлены теги: ${res.suggested_tags.join(", ") || "нет новых"}`
            : `Найдено связей: ${res.suggested_links.length}`,
      );
    } catch (err) {
      setExportMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setAiBusy(false);
    }
  }

  useEffect(() => {
    skipNextAutoSave.current = true;
    setDraft(initialAnnotation ?? emptyAnnotation(chat.id));
    setSaveState("idle");
    setExportMsg(null);
  }, [chat.id, initialAnnotation]);

  useEffect(() => {
    if (skipNextAutoSave.current) {
      skipNextAutoSave.current = false;
      return;
    }
    setSaveState("saving");
    const timer = setTimeout(async () => {
      try {
        const saved = await client.saveAnnotation({
          ...draft,
          updated_at: new Date().toISOString(),
        });
        setSaveState("saved");
        onSaved(saved);
      } catch {
        setSaveState("error");
      }
    }, 600);
    return () => clearTimeout(timer);
  }, [draft, client, onSaved]);

  const addTag = () => {
    const clean = newTag.trim();
    if (!clean || draft.tags.includes(clean)) return;
    setDraft((prev) => ({ ...prev, tags: [...prev.tags, clean] }));
    setNewTag("");
  };

  const removeTag = (tag: string) => {
    setDraft((prev) => ({ ...prev, tags: prev.tags.filter((t) => t !== tag) }));
  };

  const addManualLink = () => {
    if (!linkTarget || linkTarget === chat.id) return;
    if (draft.manual_links.some((l) => l.target_chat_id === linkTarget)) return;
    setDraft((prev) => ({
      ...prev,
      manual_links: [
        ...prev.manual_links,
        {
          target_chat_id: linkTarget,
          label: linkLabel.trim() || null,
          created_at: new Date().toISOString(),
        },
      ],
    }));
    setLinkTarget("");
    setLinkLabel("");
  };

  const removeManualLink = (targetId: string) => {
    setDraft((prev) => ({
      ...prev,
      manual_links: prev.manual_links.filter((l) => l.target_chat_id !== targetId),
    }));
  };

  const handleExport = async () => {
    setExportMsg(null);
    const defaultName = `${chat.id}.md`;
    const targetPath = await client.pickSaveFile(defaultName, ["md"]);
    if (!targetPath) return;
    try {
      const copied = await client.exportChatMarkdown(
        chat.id,
        targetPath,
        currentBranchLeafId,
        true,
      );
      setExportMsg(
        `Экспортировано (${copied.length} медиафайлов скопировано).`,
      );
    } catch (err) {
      setExportMsg(err instanceof Error ? err.message : String(err));
    }
  };

  const availableTargets = allChats.filter((c) => c.chat_id !== chat.id);

  return (
    <aside className="annotation-panel">
      <div className="panel-header">
        <h3>Аннотации</h3>
        <span className={`save-indicator state-${saveState}`}>
          {saveState === "saving"
            ? "Сохранение..."
            : saveState === "saved"
              ? "Сохранено"
              : saveState === "error"
                ? "Ошибка"
                : ""}
        </span>
      </div>

      <div className="ai-annotation-actions">
        <button
          type="button"
          className="btn-secondary"
          disabled={aiBusy}
          onClick={() => void runAiAction("summarize_to_notes")}
        >
          {aiBusy ? <Loader2 size={12} className="spin" /> : <Sparkles size={12} />}
          <span>Выжимка</span>
        </button>
        <button
          type="button"
          className="btn-secondary"
          disabled={aiBusy}
          onClick={() => void runAiAction("suggest_tags")}
        >
          <Sparkles size={12} />
          <span>Авто-теги</span>
        </button>
        <button
          type="button"
          className="btn-secondary"
          disabled={aiBusy}
          onClick={() => void runAiAction("suggest_links")}
        >
          <Sparkles size={12} />
          <span>Найти связи</span>
        </button>
      </div>

      <div className="field-group">
        <label>Своё название</label>
        <input
          type="text"
          value={draft.custom_title ?? ""}
          placeholder={chat.title}
          onChange={(e) =>
            setDraft((prev) => ({
              ...prev,
              custom_title: e.target.value.trim() ? e.target.value : null,
            }))
          }
        />
      </div>

      <div className="field-group">
        <label>Теги</label>
        <div className="tags-list">
          {draft.tags.map((tag) => (
            <span key={tag} className="tag-chip">
              #{tag}
              <button
                type="button"
                className="tag-remove"
                onClick={() => removeTag(tag)}
              >
                <X size={12} />
              </button>
            </span>
          ))}
        </div>
        <div className="inline-add">
          <input
            type="text"
            value={newTag}
            placeholder="Новый тег..."
            onChange={(e) => setNewTag(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                addTag();
              }
            }}
          />
          <button type="button" className="icon-btn" onClick={addTag}>
            <Plus size={16} />
          </button>
        </div>
      </div>

      <div className="field-group">
        <label>Заметки (Markdown)</label>
        <textarea
          rows={6}
          value={draft.notes_md}
          placeholder="Личные заметки по диалогу..."
          onChange={(e) =>
            setDraft((prev) => ({ ...prev, notes_md: e.target.value }))
          }
        />
      </div>

      <div className="field-group">
        <label>Ручные связи в графе</label>
        <div className="manual-links-list">
          {draft.manual_links.map((link) => {
            const targetChat = allChats.find((c) => c.chat_id === link.target_chat_id);
            return (
              <div key={link.target_chat_id} className="manual-link-item">
                <Link2 size={13} />
                <div className="manual-link-text">
                  <span>{targetChat?.custom_title ?? targetChat?.title ?? link.target_chat_id}</span>
                  {link.label && <small>{link.label}</small>}
                </div>
                <button
                  type="button"
                  className="icon-btn-sm"
                  onClick={() => removeManualLink(link.target_chat_id)}
                >
                  <Trash2 size={13} />
                </button>
              </div>
            );
          })}
        </div>
        <select
          value={linkTarget}
          onChange={(e) => setLinkTarget(e.target.value)}
        >
          <option value="">Выбрать чат для связи...</option>
          {availableTargets.map((c) => (
            <option key={c.chat_id} value={c.chat_id}>
              {c.custom_title ?? c.title}
            </option>
          ))}
        </select>
        <div className="inline-add">
          <input
            type="text"
            value={linkLabel}
            placeholder="Подпись связи (опц.)"
            onChange={(e) => setLinkLabel(e.target.value)}
          />
          <button
            type="button"
            className="icon-btn"
            onClick={addManualLink}
            disabled={!linkTarget}
          >
            <Plus size={16} />
          </button>
        </div>
      </div>

      <div className="export-section">
        <button type="button" className="btn-primary w-full" onClick={handleExport}>
          <Download size={16} />
          <span>Экспорт в Markdown (Obsidian)</span>
        </button>
        {exportMsg && <p className="hint-text">{exportMsg}</p>}
      </div>
    </aside>
  );
}
