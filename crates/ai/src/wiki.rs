use std::fs;

use chrono::{DateTime, Utc};
use connectome_core::{ArchiveStore, write_atomic};
use connectome_index::{
    IndexDb, ProjectKind, get_graph, list_inbox_chats, list_projects,
};

use crate::AiError;

fn fmt_unix(ts: Option<i64>) -> String {
    ts.and_then(|s| DateTime::<Utc>::from_timestamp(s, 0))
        .map(|d| d.format("%Y-%m-%d").to_string())
        .unwrap_or_else(|| "—".to_string())
}

/// Generates a compact LLM Wiki knowledge map (`INDEX.md`) grouped by `project`, `sphere`, and `state`,
/// including anchors, date spans, concise summaries, cluster/bridge overview, and Inbox count.
pub fn generate_wiki_index(db: &IndexDb) -> Result<String, AiError> {
    let stats = db.get_stats()?;
    let projects = list_projects(db)?;
    let inbox_count = list_inbox_chats(db, 5000, 0)?.len();
    let graph = get_graph(db, None)?;

    let mut out = String::new();
    out.push_str("# Connectome Wiki Index\n\n");
    out.push_str(&format!(
        "- Updated: {}\n- Chats: {} | Messages: {} | Inbox: {} | Contours: {}\n\n",
        Utc::now().format("%Y-%m-%d %H:%M UTC"),
        stats.total_chats,
        stats.total_messages,
        inbox_count,
        projects.len()
    ));

    for (kind, heading) in [
        (ProjectKind::Project, "## Projects"),
        (ProjectKind::Sphere, "## Spheres"),
        (ProjectKind::State, "## States"),
    ] {
        let group: Vec<_> = projects.iter().filter(|p| p.kind == kind).collect();
        if group.is_empty() {
            continue;
        }
        out.push_str(heading);
        out.push_str(&format!(" ({})\n\n", group.len()));
        for p in group {
            let anchors = if p.anchors.is_empty() {
                String::new()
            } else {
                format!(" | anchors: `{}`", p.anchors.iter().take(5).cloned().collect::<Vec<_>>().join("`, `"))
            };
            let summary_line = p
                .summary
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            let short_summary: String = summary_line.chars().take(180).collect();
            out.push_str(&format!(
                "- **{}** (`{}` · {} · {} chats · {}..{}){}",
                p.name,
                p.id,
                p.status.as_str(),
                p.chat_count,
                fmt_unix(p.first_activity_at),
                fmt_unix(p.last_activity_at),
                anchors
            ));
            if !short_summary.is_empty() {
                out.push_str(&format!("\n  - {short_summary}"));
            }
            out.push('\n');
        }
        out.push('\n');
    }

    if !graph.clusters.is_empty() {
        out.push_str("## Top Communities\n\n");
        for c in graph.clusters.iter().take(10) {
            out.push_str(&format!(
                "- **{}** ({} chats, {} bridges)\n",
                c.label, c.size, c.bridge_count
            ));
        }
        out.push('\n');
    }

    let bridges: Vec<_> = graph.nodes.iter().filter(|n| n.is_bridge).take(10).collect();
    if !bridges.is_empty() {
        out.push_str("## Bridge Chats\n\n");
        for b in bridges {
            out.push_str(&format!(
                "- `{}` — {}\n",
                b.chat_id,
                b.custom_title.as_deref().unwrap_or(&b.title)
            ));
        }
        out.push('\n');
    }

    Ok(out)
}

/// Writes `<ARCHIVE_DIR>/wiki/INDEX.md` atomically using `write_atomic` and `resolve_safe`.
pub fn write_wiki_index_to_archive(db: &IndexDb, store: &ArchiveStore) -> Result<String, AiError> {
    let md = generate_wiki_index(db)?;
    let wiki_dir = store.root().join("wiki");
    fs::create_dir_all(&wiki_dir)?;
    let path = store.resolve_safe("wiki/INDEX.md")?;
    write_atomic(&path, md.as_bytes())?;
    Ok(md)
}

/// Appends a timestamped decision/correction entry to `<ARCHIVE_DIR>/wiki/LOG.md` atomically.
pub fn append_wiki_log(
    store: &ArchiveStore,
    category: &str,
    entry: &str,
) -> Result<String, AiError> {
    let wiki_dir = store.root().join("wiki");
    fs::create_dir_all(&wiki_dir)?;
    let path = store.resolve_safe("wiki/LOG.md")?;
    let mut existing = if path.exists() {
        fs::read_to_string(&path).unwrap_or_default()
    } else {
        "# Connectome Wiki Log\n\n".to_string()
    };
    let cat = category.trim();
    let cat_label = if cat.is_empty() { "note" } else { cat };
    let line = format!(
        "- [{}] **{}**: {}\n",
        Utc::now().format("%Y-%m-%d %H:%M UTC"),
        cat_label,
        entry.trim()
    );
    existing.push_str(&line);
    write_atomic(&path, existing.as_bytes())?;
    Ok(line)
}

/// Reads `<ARCHIVE_DIR>/wiki/LOG.md` if present.
pub fn read_wiki_log(store: &ArchiveStore) -> String {
    let Ok(path) = store.resolve_safe("wiki/LOG.md") else {
        return String::new();
    };
    fs::read_to_string(path).unwrap_or_default()
}
