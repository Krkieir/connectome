import type { ProjectNode, ProjectStatus } from "../api/types";

export const PROJECT_STATUS_LABELS: Record<ProjectStatus, string> = {
  active: "Активен",
  paused: "Пауза",
  done: "Завершён",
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
  return (
    <button
      type="button"
      className={`proj-card ${selected ? "selected" : ""}`}
      onClick={onClick}
    >
      <div className="proj-card-head">
        <span className="proj-card-title">{project.name}</span>
        <span className={`proj-status-badge status-${project.status}`}>
          {PROJECT_STATUS_LABELS[project.status]}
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
