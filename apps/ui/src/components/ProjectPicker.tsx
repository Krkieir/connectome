import { useEffect, useMemo, useRef, useState } from "react";
import { Check, FolderKanban, Loader2, Pin, Plus } from "lucide-react";
import type { ApiClient } from "../api/client";
import type { ProjectKind, ProjectSummary } from "../api/types";
import { PROJECT_KIND_LABELS } from "./ProjectCard";
import { useTranslator } from "../i18n";
import { projectsDict } from "../i18n/locales/projects";
import { fuzzyMatchAny } from "../utils/fuzzy";

interface ProjectPickerProps {
  client: ApiClient;
  chatId: string;
  currentProjectId?: string | null;
  projects?: ProjectSummary[];
  compact?: boolean;
  label?: string;
  onAssigned?: (projectId: string, projectName: string) => void;
}

export function ProjectPicker({
  client,
  chatId,
  currentProjectId = null,
  projects: externalProjects,
  compact = false,
  label,
  onAssigned,
}: ProjectPickerProps) {
  const t = useTranslator(projectsDict);
  const resolvedLabel = label ?? t("pickerDefaultLabel");
  const [open, setOpen] = useState(false);
  const [projects, setProjects] = useState<ProjectSummary[]>(externalProjects ?? []);
  const [loading, setLoading] = useState(false);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [newName, setNewName] = useState("");
  const [creating, setCreating] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const rootRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (externalProjects) {
      setProjects(externalProjects);
    }
  }, [externalProjects]);

  useEffect(() => {
    if (!open || externalProjects) return;
    let cancelled = false;
    setLoading(true);
    client
      .listProjects()
      .then((list) => {
        if (!cancelled) setProjects(list);
      })
      .catch((err) => {
        if (!cancelled) setError(err instanceof Error ? err.message : String(err));
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [open, externalProjects, client]);

  useEffect(() => {
    if (!open) return;
    const handleDown = (e: MouseEvent) => {
      if (rootRef.current && !rootRef.current.contains(e.target as Node)) {
        setOpen(false);
      }
    };
    window.addEventListener("mousedown", handleDown);
    return () => window.removeEventListener("mousedown", handleDown);
  }, [open]);

  const filtered = useMemo(() => {
    const q = query.trim();
    if (!q) return projects;
    return projects
      .map((p) => ({
        project: p,
        score: fuzzyMatchAny([p.name, ...p.anchors], q),
      }))
      .filter((entry) => entry.score > 0)
      .sort((a, b) => b.score - a.score)
      .map((entry) => entry.project);
  }, [projects, query]);

  const handleAssign = async (proj: ProjectSummary) => {
    if (busyId || creating) return;
    setBusyId(proj.id);
    setError(null);
    try {
      await client.pinChatToProject(proj.id, chatId);
      setOpen(false);
      onAssigned?.(proj.id, proj.name);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusyId(null);
    }
  };

  const handleCreateAndAssign = async () => {
    const trimmed = newName.trim();
    if (!trimmed || creating || busyId) return;
    setCreating(true);
    setError(null);
    try {
      const created = await client.createProject({
        name: trimmed,
        summary: "",
        status: "active",
        is_manual: true,
      });
      await client.pinChatToProject(created.id, chatId);
      setNewName("");
      setOpen(false);
      onAssigned?.(created.id, created.name);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setCreating(false);
    }
  };

  return (
    <div className="proj-picker" ref={rootRef}>
      <button
        type="button"
        className={compact ? "btn-secondary proj-picker-btn-sm" : "btn-secondary"}
        onClick={() => setOpen((o) => !o)}
        title={t("pickerTriggerTitle")}
      >
        <FolderKanban size={14} />
        <span>{resolvedLabel}</span>
      </button>

      {open && (
        <div
          className="ct-popover proj-picker-menu"
          role="dialog"
          aria-label={t("pickerDialogAria")}
        >
          <input
            type="text"
            className="gem-search-input proj-picker-search"
            placeholder={t("pickerSearchPlaceholder")}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            autoFocus
          />

          {error && <div className="gem-graph-error">{error}</div>}

          <div className="proj-picker-list">
            {loading ? (
              <div className="proj-picker-empty">
                <Loader2 size={14} className="spin" /> {t("pickerLoading")}
              </div>
            ) : filtered.length === 0 ? (
              <div className="proj-picker-empty">{t("pickerEmpty")}</div>
            ) : (
              filtered.map((p) => {
                const isCurrent = p.id === currentProjectId;
                return (
                  <button
                    key={p.id}
                    type="button"
                    className={`proj-picker-item ${isCurrent ? "active" : ""}`}
                    disabled={busyId === p.id}
                    onClick={() => void handleAssign(p)}
                  >
                    <span className={`proj-status-dot status-${p.status}`} />
                    <span className="proj-picker-item-name">
                      {p.name}
                      {p.kind && p.kind !== "project" && (
                        <span style={{ opacity: 0.6, fontSize: 10, marginLeft: 4 }}>
                          ({PROJECT_KIND_LABELS[p.kind as ProjectKind]})
                        </span>
                      )}
                    </span>
                    <span className="proj-picker-item-count">{p.chat_count}</span>
                    {busyId === p.id ? (
                      <Loader2 size={13} className="spin" />
                    ) : isCurrent ? (
                      <Check size={13} />
                    ) : (
                      <Pin size={12} className="proj-picker-pin-hint" />
                    )}
                  </button>
                );
              })
            )}
          </div>

          <div className="proj-picker-create">
            <input
              type="text"
              className="gem-search-input"
              placeholder={t("pickerCreatePlaceholder")}
              value={newName}
              onChange={(e) => setNewName(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  void handleCreateAndAssign();
                }
              }}
            />
            <button
              type="button"
              className="btn-primary"
              disabled={!newName.trim() || creating}
              onClick={() => void handleCreateAndAssign()}
              title={t("pickerCreateTitle")}
            >
              {creating ? <Loader2 size={13} className="spin" /> : <Plus size={13} />}
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
