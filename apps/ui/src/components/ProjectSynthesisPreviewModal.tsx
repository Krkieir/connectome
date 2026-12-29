import { useEffect, useMemo, useState } from "react";
import { Check, Loader2, Sparkles, X } from "lucide-react";
import type { ApiClient } from "../api/client";
import type {
  ApplySynthesisReport,
  ExtractPassportsProgress,
  ExtractPassportsReport,
  GraphNode,
  ProjectNode,
  ProjectSynthesisPreview,
} from "../api/types";
import { useTranslator } from "../i18n";
import { projectsDict } from "../i18n/locales/projects";

interface ProjectSynthesisPreviewModalProps {
  open: boolean;
  client: ApiClient;
  existingProjects: ProjectNode[];
  chatNodes: Pick<GraphNode, "chat_id" | "title" | "custom_title">[];
  onClose: () => void;
  onApplied: () => void;
}

export function ProjectSynthesisPreviewModal({
  open,
  client,
  existingProjects,
  chatNodes,
  onClose,
  onApplied,
}: ProjectSynthesisPreviewModalProps) {
  const t = useTranslator(projectsDict);
  const [extracting, setExtracting] = useState(false);
  const [extractProg, setExtractProg] = useState<ExtractPassportsProgress | null>(null);
  const [extractReport, setExtractReport] = useState<ExtractPassportsReport | null>(null);

  const [synthesizing, setSynthesizing] = useState(false);
  const [preview, setPreview] = useState<ProjectSynthesisPreview | null>(null);

  // Editable & selectable state for preview
  const [selectedNewTempIds, setSelectedNewTempIds] = useState<Set<string>>(new Set());
  const [editedNewProjects, setEditedNewProjects] = useState<
    Record<string, { name: string; summary: string }>
  >({});
  const [selectedAssignIdx, setSelectedAssignIdx] = useState<Set<number>>(new Set());
  const [selectedOneOffIds, setSelectedOneOffIds] = useState<Set<string>>(new Set());
  const [applyMerges, setApplyMerges] = useState(false);

  const [applying, setApplying] = useState(false);
  const [applyReport, setApplyReport] = useState<ApplySynthesisReport | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    setError(null);
    setApplyReport(null);
  }, [open]);

  const chatTitleMap = useMemo(() => {
    const map = new Map<string, string>();
    for (const n of chatNodes) {
      map.set(n.chat_id, n.custom_title ?? n.title);
    }
    return map;
  }, [chatNodes]);

  const existingProjNameMap = useMemo(() => {
    const map = new Map<string, string>();
    for (const p of existingProjects) {
      map.set(p.id, p.name);
    }
    return map;
  }, [existingProjects]);

  if (!open) return null;

  const handleExtractPassports = async () => {
    if (extracting || synthesizing || applying) return;
    setExtracting(true);
    setError(null);
    setExtractReport(null);
    setExtractProg({ processed: 0, total: 0 });
    try {
      const report = await client.aiExtractPassports((p) => setExtractProg(p));
      setExtractReport(report);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setExtracting(false);
    }
  };

  const handleSynthesizePreview = async () => {
    if (extracting || synthesizing || applying) return;
    setSynthesizing(true);
    setError(null);
    setApplyReport(null);
    try {
      const plan = await client.aiSynthesizeProjectsPreview();
      setPreview(plan);
      setSelectedNewTempIds(new Set(plan.new_projects.map((p) => p.temp_id)));
      const edits: Record<string, { name: string; summary: string }> = {};
      for (const p of plan.new_projects) {
        edits[p.temp_id] = { name: p.name, summary: p.summary };
      }
      setEditedNewProjects(edits);
      setSelectedAssignIdx(new Set(plan.chat_assignments.map((_, idx) => idx)));
      setSelectedOneOffIds(new Set(plan.one_off_chat_ids));
      setApplyMerges(plan.merge_suggestions.length > 0);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setSynthesizing(false);
    }
  };

  const handleApply = async () => {
    if (!preview || applying) return;
    setApplying(true);
    setError(null);
    try {
      const filteredPlan: ProjectSynthesisPreview = {
        ...preview,
        new_projects: preview.new_projects
          .filter((p) => selectedNewTempIds.has(p.temp_id))
          .map((p) => ({
            ...p,
            name: editedNewProjects[p.temp_id]?.name ?? p.name,
            summary: editedNewProjects[p.temp_id]?.summary ?? p.summary,
          })),
        chat_assignments: preview.chat_assignments.filter((a, idx) => {
          if (!selectedAssignIdx.has(idx)) return false;
          const isNewRef = preview.new_projects.some((p) => p.temp_id === a.project_ref);
          if (isNewRef && !selectedNewTempIds.has(a.project_ref)) return false;
          return true;
        }),
        one_off_chat_ids: preview.one_off_chat_ids.filter((id) =>
          selectedOneOffIds.has(id),
        ),
      };
      const report = await client.aiSynthesizeProjectsApply({
        plan: filteredPlan,
        apply_merges: applyMerges,
      });
      setApplyReport(report);
      onApplied();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setApplying(false);
    }
  };

  const existingAssignments = preview
    ? preview.chat_assignments
        .map((a, idx) => ({ a, idx }))
        .filter(({ a }) => !preview.new_projects.some((p) => p.temp_id === a.project_ref))
    : [];

  return (
    <div
      className="modal-backdrop"
      onClick={(e) => {
        // A click outside must not throw away a proposal that took minutes to make.
        if (e.target === e.currentTarget && !preview) onClose();
      }}
    >
      <div
        className="proj-synth-modal"
        role="dialog"
        aria-label={t("synthAria")}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="proj-synth-head">
          <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
            <Sparkles size={18} />
            <strong>{t("synthTitle")}</strong>
          </div>
          <button type="button" className="gem-icon-btn-xs" onClick={onClose}>
            <X size={16} />
          </button>
        </div>

        <div className="proj-synth-body">
          <div className="proj-synth-steps">
            <button
              type="button"
              className="btn-secondary"
              disabled={extracting || synthesizing || applying}
              onClick={() => void handleExtractPassports()}
            >
              {extracting ? <Loader2 size={14} className="spin" /> : null}
              <span>{t("synthStep1")}</span>
            </button>

            <button
              type="button"
              className="btn-primary"
              disabled={extracting || synthesizing || applying}
              onClick={() => void handleSynthesizePreview()}
            >
              {synthesizing ? <Loader2 size={14} className="spin" /> : <Sparkles size={14} />}
              <span>{t("synthStep2")}</span>
            </button>
          </div>

          {extracting && extractProg && (
            <div className="proj-synth-progress">
              <div className="proj-field-hint">
                {t("synthProgress", {
                  processed: extractProg.processed,
                  total: extractProg.total,
                })}
              </div>
              <div className="proj-progress-bar">
                <div
                  className="proj-progress-fill"
                  style={{
                    width:
                      extractProg.total > 0
                        ? `${Math.min(100, (extractProg.processed / extractProg.total) * 100)}%`
                        : "15%",
                  }}
                />
              </div>
            </div>
          )}

          {extractReport && (
            <div className="status-banner">
              {t("synthExtractReport", {
                processed: extractReport.processed,
                skipped: extractReport.skipped,
                errors: extractReport.errors,
              })}
            </div>
          )}

          {error && <div className="gem-graph-error">{error}</div>}

          {applyReport && (
            <div className="status-banner">
              {t("synthApplyReport", {
                created: applyReport.created_projects.length,
                assigned: applyReport.assigned_chats,
                oneOff: applyReport.marked_one_off,
                skippedManual: applyReport.skipped_manual_chats,
              })}
              {applyReport.warnings && applyReport.warnings.length > 0 && (
                <ul style={{ margin: "6px 0 0 16px", color: "#f59e0b", fontSize: 12 }}>
                  {applyReport.warnings.map((w, i) => (
                    <li key={i}>{w}</li>
                  ))}
                </ul>
              )}
            </div>
          )}

          <div className="proj-field-hint">{t("synthManualHint")}</div>

          {preview && (
            <div className="proj-synth-preview">
              {preview.new_projects.length > 0 && (
                <section className="proj-synth-section">
                  <h4>{t("synthNewProjects", { count: preview.new_projects.length })}</h4>
                  {preview.new_projects.map((np) => {
                    const checked = selectedNewTempIds.has(np.temp_id);
                    const edited = editedNewProjects[np.temp_id] ?? {
                      name: np.name,
                      summary: np.summary,
                    };
                    const assignedHere = preview.chat_assignments.filter(
                      (a) => a.project_ref === np.temp_id,
                    );
                    return (
                      <div key={np.temp_id} className="proj-synth-card">
                        <label className="proj-synth-check-row">
                          <input
                            type="checkbox"
                            checked={checked}
                            onChange={() =>
                              setSelectedNewTempIds((prev) => {
                                const next = new Set(prev);
                                if (next.has(np.temp_id)) next.delete(np.temp_id);
                                else next.add(np.temp_id);
                                return next;
                              })
                            }
                          />
                          <input
                            type="text"
                            className="gem-search-input"
                            value={edited.name}
                            onChange={(e) =>
                              setEditedNewProjects((prev) => ({
                                ...prev,
                                [np.temp_id]: { ...edited, name: e.target.value },
                              }))
                            }
                          />
                          {(np as { kind?: string }).kind && (
                            <span className="badge" style={{ flexShrink: 0 }}>
                              {(np as { kind?: string }).kind === "sphere"
                                ? t("kindSphere")
                                : (np as { kind?: string }).kind === "state"
                                  ? t("kindState")
                                  : t("kindProject")}
                            </span>
                          )}
                        </label>
                        <textarea
                          className="proj-textarea"
                          rows={2}
                          value={edited.summary}
                          onChange={(e) =>
                            setEditedNewProjects((prev) => ({
                              ...prev,
                              [np.temp_id]: { ...edited, summary: e.target.value },
                            }))
                          }
                        />
                        {np.anchors.length > 0 && (
                          <div className="proj-anchors-list">
                            {np.anchors.map((a) => (
                              <span key={a} className="proj-anchor-chip">
                                {a}
                              </span>
                            ))}
                          </div>
                        )}
                        {assignedHere.length > 0 && (
                          <div className="proj-synth-subchats">
                            {t("synthChatsCount", { count: assignedHere.length })}
                            {assignedHere
                              .map((a) => chatTitleMap.get(a.chat_id) ?? a.chat_id)
                              .join(" · ")}
                          </div>
                        )}
                      </div>
                    );
                  })}
                </section>
              )}

              {existingAssignments.length > 0 && (
                <section className="proj-synth-section">
                  <h4>{t("synthExistingAssignments", { count: existingAssignments.length })}</h4>
                  {existingAssignments.map(({ a, idx }) => (
                    <label key={`${a.chat_id}_${idx}`} className="ai-batch-row">
                      <input
                        type="checkbox"
                        checked={selectedAssignIdx.has(idx)}
                        onChange={() =>
                          setSelectedAssignIdx((prev) => {
                            const next = new Set(prev);
                            if (next.has(idx)) next.delete(idx);
                            else next.add(idx);
                            return next;
                          })
                        }
                      />
                      <div style={{ flex: 1 }}>
                        <div>
                          <strong>{chatTitleMap.get(a.chat_id) ?? a.chat_id}</strong> →{" "}
                          <span>
                            {existingProjNameMap.get(a.project_ref) ?? a.project_ref}
                          </span>
                        </div>
                        {a.reason && <div className="ai-batch-reason">{a.reason}</div>}
                      </div>
                    </label>
                  ))}
                </section>
              )}

              {preview.merge_suggestions.length > 0 && (
                <section className="proj-synth-section">
                  <label className="proj-synth-check-row">
                    <input
                      type="checkbox"
                      checked={applyMerges}
                      onChange={(e) => setApplyMerges(e.target.checked)}
                    />
                    <strong>
                      {t("synthMergeSuggestions", { count: preview.merge_suggestions.length })}
                    </strong>
                  </label>
                  {preview.merge_suggestions.map((m, i) => (
                    <div key={i} className="ai-batch-reason">
                      {existingProjNameMap.get(m.source_project_id) ?? m.source_project_id} →{" "}
                      {existingProjNameMap.get(m.target_project_id) ?? m.target_project_id}
                      {m.reason ? ` (${m.reason})` : ""}
                    </div>
                  ))}
                </section>
              )}

              {preview.one_off_chat_ids.length > 0 && (
                <section className="proj-synth-section">
                  <h4>{t("synthOneOff", { count: preview.one_off_chat_ids.length })}</h4>
                  {preview.one_off_chat_ids.map((cid) => (
                    <label key={cid} className="ai-batch-row">
                      <input
                        type="checkbox"
                        checked={selectedOneOffIds.has(cid)}
                        onChange={() =>
                          setSelectedOneOffIds((prev) => {
                            const next = new Set(prev);
                            if (next.has(cid)) next.delete(cid);
                            else next.add(cid);
                            return next;
                          })
                        }
                      />
                      <span>{chatTitleMap.get(cid) ?? cid}</span>
                    </label>
                  ))}
                </section>
              )}
            </div>
          )}
        </div>

        {preview && (
          <div className="proj-synth-foot">
            <button type="button" className="btn-secondary" onClick={onClose}>
              {t("synthClose")}
            </button>
            <button
              type="button"
              className="btn-primary"
              disabled={applying}
              onClick={() => void handleApply()}
            >
              {applying ? <Loader2 size={14} className="spin" /> : <Check size={14} />}
              <span>{t("synthApply")}</span>
            </button>
          </div>
        )}
      </div>
    </div>
  );
}
