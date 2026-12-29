import type { ProjectKind, ProjectNode, ProjectStatus } from "../api/types";
import { createTranslator, useI18n, useTranslator } from "../i18n";
import { projectsDict } from "../i18n/locales/projects";

const tProjects = createTranslator(projectsDict);

export const PROJECT_STATUS_LABELS: Record<ProjectStatus, string> = {
  get active() {
    return tProjects("statusActive");
  },
  get paused() {
    return tProjects("statusPaused");
  },
  get done() {
    return tProjects("statusDone");
  },
  get ongoing() {
    return tProjects("statusOngoing");
  },
};

export const PROJECT_KIND_LABELS: Record<ProjectKind, string> = {
  get project() {
    return tProjects("kindProject");
  },
  get sphere() {
    return tProjects("kindSphere");
  },
  get state() {
    return tProjects("kindState");
  },
};

export function ProjectCard({
  project,
  selected = false,
  onClick,
}: {
  project: ProjectNode;
  selected?: boolean;
  onClick?: () => void;
}) {
  useTranslator(projectsDict);
  const { plural } = useI18n();
  const kind: ProjectKind = project.kind ?? "project";
  return (
    <button
      type="button"
      className={`proj-card kind-${kind} ${selected ? "selected" : ""}`}
      onClick={onClick}
    >
      <div className="proj-card-head">
        <span className="proj-card-title">{project.name}</span>
        <span style={{ display: "inline-flex", gap: 4, alignItems: "center" }}>
          <span className={`proj-kind-badge kind-${kind}`}>
            {PROJECT_KIND_LABELS[kind]}
          </span>
          {kind === "project" && (
            <span className={`proj-status-badge status-${project.status}`}>
              {PROJECT_STATUS_LABELS[project.status]}
            </span>
          )}
        </span>
      </div>
      {project.summary && <p className="proj-card-summary">{project.summary}</p>}
      <div className="proj-card-meta">
        <span>
          {project.chat_count}{" "}
          {plural(project.chat_count, ["чат", "чата", "чатов"], ["chat", "chats"])}
        </span>
        {project.anchors.slice(0, 3).map((a) => (
          <span key={a} className="proj-anchor-chip">
            {a}
          </span>
        ))}
      </div>
    </button>
  );
}
