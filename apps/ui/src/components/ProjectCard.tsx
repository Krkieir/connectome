import type { ProjectKind, ProjectNode, ProjectStatus } from "../api/types";

export const PROJECT_STATUS_LABELS: Record<ProjectStatus, string> = {
  active: "Активен",
  paused: "Пауза",
  done: "Завершён",
  ongoing: "Идёт",
};

export const PROJECT_KIND_LABELS: Record<ProjectKind, string> = {
  project: "Проект",
  sphere: "Сфера",
  state: "Состояние",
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
        <span>{project.chat_count} чатов</span>
        {project.anchors.slice(0, 3).map((a) => (
          <span key={a} className="proj-anchor-chip">
            {a}
          </span>
        ))}
      </div>
    </button>
  );
}
