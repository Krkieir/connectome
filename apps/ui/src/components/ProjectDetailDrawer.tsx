import { useCallback, useEffect, useState } from "react";
import {
  Check,
  Download,
  GitMerge,
  Loader2,
  Pin,
  Plus,
  Trash2,
  Unlink,
  X,
} from "lucide-react";
import type { ApiClient } from "../api/client";
import type {
  ProjectChatItem,
  ProjectKind,
  ProjectStatus,
  ProjectSummary,
} from "../api/types";
import { PROJECT_KIND_LABELS, PROJECT_STATUS_LABELS } from "./ProjectCard";
import { useI18n, useTranslator } from "../i18n";
import { projectsDict } from "../i18n/locales/projects";
import { getProviderLabel } from "../utils/providers";
import { ProjectPicker } from "./ProjectPicker";
import { Select } from "./Select";

interface ProjectDetailDrawerProps {
  projectId: string | null;
  client: ApiClient;
  allProjects: ProjectSummary[];
  onClose: () => void;
  onOpenChat: (chatId: string) => void;
  onChanged: () => void;
}

export function ProjectDetailDrawer({
  projectId,
  client,
  allProjects,
  onClose,
  onOpenChat,
  onChanged,
}: ProjectDetailDrawerProps) {
  const t = useTranslator(projectsDict);
  const { intlLocale, plural } = useI18n();
  const [project, setProject] = useState<ProjectSummary | null>(null);
  const [chats, setChats] = useState<ProjectChatItem[]>([]);
  const [loading, setLoading] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [statusMsg, setStatusMsg] = useState<string | null>(null);

  // Editable passport fields
  const [name, setName] = useState("");
  const [kind, setKind] = useState<ProjectKind>("project");
  const [status, setStatus] = useState<ProjectStatus>("active");
  const [summary, setSummary] = useState("");
  const [anchors, setAnchors] = useState<string[]>([]);
  const [newAnchor, setNewAnchor] = useState("");

  // Merge UI
  const [mergeOpen, setMergeOpen] = useState(false);
  const [mergeTargetId, setMergeTargetId] = useState("");
  const [merging, setMerging] = useState(false);
  const [deleteArmed, setDeleteArmed] = useState(false);

  const loadDetail = useCallback(async () => {
    if (!projectId) return;
    setLoading(true);
    setError(null);
    try {
      const detail = await client.getProject(projectId);
      setProject(detail.project);
      setChats(detail.chats);
      setName(detail.project.name);
      setKind(detail.project.kind ?? "project");
      setStatus(detail.project.status);
      setSummary(detail.project.summary);
      setAnchors(detail.project.anchors);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setLoading(false);
    }
  }, [projectId, client]);

  useEffect(() => {
    if (!projectId) {
      setProject(null);
      setChats([]);
      setMergeOpen(false);
      setStatusMsg(null);
      return;
    }
    setDeleteArmed(false);
    void loadDetail();
  }, [projectId, loadDetail]);

  if (!projectId) return null;

  const mergeCandidates = allProjects.filter((p) => p.id !== projectId);

  const handleSave = async () => {
    if (!name.trim() || saving) return;
    setSaving(true);
    setError(null);
    setStatusMsg(null);
    try {
      await client.updateProject(projectId, {
        name: name.trim(),
        kind,
        status,
        summary: summary.trim(),
        anchors,
        is_manual: true,
      });
      setStatusMsg(t("drawerSaved"));
      await loadDetail();
      onChanged();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setSaving(false);
    }
  };

  const handleAddAnchor = () => {
    const trimmed = newAnchor.trim();
    if (!trimmed) return;
    if (!anchors.some((a) => a.toLowerCase() === trimmed.toLowerCase())) {
      setAnchors((prev) => [...prev, trimmed]);
    }
    setNewAnchor("");
  };

  const handleRemoveAnchor = (anchor: string) => {
    setAnchors((prev) => prev.filter((a) => a !== anchor));
  };

  const handleUnpinChat = async (chatId: string) => {
    try {
      await client.unpinChatFromProject(projectId, chatId);
      await loadDetail();
      onChanged();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleMerge = async () => {
    if (!mergeTargetId || merging) return;
    setMerging(true);
    setError(null);
    try {
      await client.mergeProjects(projectId, mergeTargetId);
      setMergeOpen(false);
      onChanged();
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setMerging(false);
    }
  };

  const handleDelete = async () => {
    try {
      await client.deleteProject(projectId);
      onChanged();
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleExportZip = async () => {
    if (!project) return;
    setError(null);
    setStatusMsg(null);
    try {
      await client.exportProjectObsidianZip(projectId, project.name, true, true);
      setStatusMsg(t("drawerExportZipDone"));
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  return (
    <aside className="proj-drawer" aria-label={t("drawerAria")}>
      <div className="proj-drawer-head">
        <div className="proj-drawer-title-wrap">
          <span className={`proj-status-dot status-${status}`} />
          <strong>{t("drawerTitle")}</strong>
          {project && (
            <span className="badge">
              {project.chat_count}{" "}
              {plural(project.chat_count, ["чат", "чата", "чатов"], ["chat", "chats"])}
            </span>
          )}
        </div>
        <div style={{ display: "flex", gap: 4 }}>
          {project && (
            <button
              type="button"
              className="gem-icon-btn-xs"
              onClick={() => void handleExportZip()}
              title={t("drawerExportZip")}
              aria-label={t("drawerExportZip")}
            >
              <Download size={14} />
            </button>
          )}
          {deleteArmed ? (
            <button
              type="button"
              className="ct-danger-btn"
              onClick={() => void handleDelete()}
              onBlur={() => setDeleteArmed(false)}
              title={t("drawerDeleteArmedTitle")}
              autoFocus
            >
              {t("drawerDeleteConfirm")}
            </button>
          ) : (
            <button
              type="button"
              className="gem-icon-btn-xs"
              onClick={() => setDeleteArmed(true)}
              title={t("drawerDeleteTitle")}
            >
              <Trash2 size={14} />
            </button>
          )}
          <button
            type="button"
            className="gem-icon-btn-xs"
            onClick={onClose}
            title={t("drawerCloseTitle")}
          >
            <X size={16} />
          </button>
        </div>
      </div>

      {loading && !project ? (
        <div className="proj-drawer-loading">
          <Loader2 size={16} className="spin" /> {t("drawerLoading")}
        </div>
      ) : (
        <div className="proj-drawer-body">
          {error && <div className="gem-graph-error">{error}</div>}
          {statusMsg && <div className="status-banner">{statusMsg}</div>}

          <label className="proj-field">
            <span className="proj-field-label">{t("drawerName")}</span>
            <input
              type="text"
              className="gem-input"
              value={name}
              onChange={(e) => setName(e.target.value)}
            />
          </label>

          <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 8 }}>
            <label className="proj-field">
              <span className="proj-field-label">{t("drawerKind")}</span>
              <Select
                className="gem-chip-select"
                value={kind}
                onChange={(value) => setKind(value as ProjectKind)}
              >
                {(["project", "sphere", "state"] as ProjectKind[]).map((k) => (
                  <option key={k} value={k}>
                    {PROJECT_KIND_LABELS[k]}
                  </option>
                ))}
              </Select>
            </label>

            <label className="proj-field">
              <span className="proj-field-label">{t("drawerStatus")}</span>
              <Select
                className="gem-chip-select"
                value={status}
                onChange={(value) => setStatus(value as ProjectStatus)}
              >
                {(["active", "ongoing", "paused", "done"] as ProjectStatus[]).map((s) => (
                  <option key={s} value={s}>
                    {PROJECT_STATUS_LABELS[s]}
                  </option>
                ))}
              </Select>
            </label>
          </div>

          <label className="proj-field">
            <span className="proj-field-label">{t("drawerSummary")}</span>
            <textarea
              className="proj-textarea"
              rows={4}
              value={summary}
              onChange={(e) => setSummary(e.target.value)}
              placeholder={t("drawerSummaryPlaceholder")}
            />
            <span className="proj-field-hint">{t("drawerSummaryHint")}</span>
          </label>

          <div className="proj-field">
            <span className="proj-field-label">{t("drawerAnchors")}</span>
            <div className="proj-anchors-list">
              {anchors.map((a) => (
                <span key={a} className="proj-anchor-chip editable">
                  <span>{a}</span>
                  <button
                    type="button"
                    className="gem-icon-btn-xs"
                    onClick={() => handleRemoveAnchor(a)}
                    title={t("drawerRemoveAnchorTitle")}
                  >
                    <X size={11} />
                  </button>
                </span>
              ))}
            </div>
            <div className="proj-anchor-add">
              <input
                type="text"
                className="gem-input"
                placeholder={t("drawerAnchorPlaceholder")}
                value={newAnchor}
                onChange={(e) => setNewAnchor(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") {
                    e.preventDefault();
                    handleAddAnchor();
                  }
                }}
              />
              <button
                type="button"
                className="btn-secondary"
                onClick={handleAddAnchor}
                disabled={!newAnchor.trim()}
              >
                <Plus size={14} />
              </button>
            </div>
          </div>

          <div className="proj-drawer-actions">
            <button
              type="button"
              className="btn-primary"
              onClick={() => void handleSave()}
              disabled={saving || !name.trim()}
            >
              {saving ? <Loader2 size={14} className="spin" /> : <Check size={14} />}
              <span>{t("drawerSave")}</span>
            </button>

            {mergeCandidates.length > 0 && (
              <button
                type="button"
                className="btn-secondary"
                onClick={() => {
                  setMergeOpen((o) => !o);
                  if (!mergeTargetId && mergeCandidates[0]) {
                    setMergeTargetId(mergeCandidates[0].id);
                  }
                }}
              >
                <GitMerge size={14} />
                <span>{t("drawerMergeBtn")}</span>
              </button>
            )}
          </div>

          {mergeOpen && mergeCandidates.length > 0 && (
            <div className="proj-merge-box">
              <div className="proj-field-hint">{t("drawerMergeHint")}</div>
              <div style={{ display: "flex", gap: 6, marginTop: 6 }}>
                <Select
                  className="gem-chip-select"
                  style={{ flex: 1 }}
                  value={mergeTargetId}
                  onChange={setMergeTargetId}
                >
                  {mergeCandidates.map((p) => (
                    <option key={p.id} value={p.id}>
                      {p.name} ({p.chat_count})
                    </option>
                  ))}
                </Select>
                <button
                  type="button"
                  className="btn-primary"
                  disabled={!mergeTargetId || merging}
                  onClick={() => void handleMerge()}
                >
                  {merging ? <Loader2 size={14} className="spin" /> : t("drawerMergeAction")}
                </button>
              </div>
            </div>
          )}

          <div className="proj-chats-section">
            <div className="proj-field-label">
              {t("drawerChatsHeading", { count: chats.length })}
            </div>
            {chats.length === 0 ? (
              <div className="proj-field-hint">{t("drawerChatsEmpty")}</div>
            ) : (
              <div className="proj-chats-list">
                {chats.map((c) => (
                  <div key={c.chat_id} className="proj-chat-row">
                    <div className="proj-chat-row-top">
                      <button
                        type="button"
                        className="proj-chat-link"
                        onClick={() => onOpenChat(c.chat_id)}
                      >
                        {c.custom_title ?? c.title}
                      </button>
                      <div className="proj-chat-row-badges">
                        {c.is_manual && (
                          <span className="proj-pin-badge" title={t("drawerPinnedTitle")}>
                            <Pin size={11} />
                          </span>
                        )}
                        <button
                          type="button"
                          className="gem-icon-btn-xs"
                          onClick={() => void handleUnpinChat(c.chat_id)}
                          title={t("drawerUnpinTitle")}
                        >
                          <Unlink size={12} />
                        </button>
                      </div>
                    </div>
                    <div className="proj-chat-row-meta">
                      <span>{new Date(c.created_at).toLocaleDateString(intlLocale)}</span>
                      <span>· {getProviderLabel(c.provider)}</span>
                      <span>
                        ·{" "}
                        {c.source === "manual"
                          ? t("drawerSourceManual")
                          : t("drawerSourceAi")}
                      </span>
                      {c.role === "facet" && <span>· {t("drawerRoleFacet")}</span>}
                    </div>
                    {c.context_note && (
                      <div className="proj-chat-intent" style={{ fontStyle: "italic", opacity: 0.85 }}>
                        {c.context_note}
                      </div>
                    )}
                    {c.intent && <div className="proj-chat-intent">{c.intent}</div>}
                    <div style={{ marginTop: 4 }}>
                      <ProjectPicker
                        client={client}
                        chatId={c.chat_id}
                        currentProjectId={projectId}
                        projects={allProjects}
                        compact
                        label={t("pickerMoveShort")}
                        onAssigned={() => {
                          void loadDetail();
                          onChanged();
                        }}
                      />
                    </div>
                  </div>
                ))}
              </div>
            )}
          </div>
        </div>
      )}
    </aside>
  );
}
