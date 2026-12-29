use std::collections::HashSet;
use std::sync::Arc;

use chrono::Utc;
use connectome_core::{
    ArchiveStore, CURRENT_ANNOTATION_SCHEMA, ChatAnnotation, ChatDocument, MarkdownExportOptions,
    ManualEdge, export_chat_to_markdown,
};
use connectome_index::{
    CURRENT_PASSPORT_VERSION, ChatPassport, GraphConfig, IndexDb, ProjectLinkRole,
    ProjectLinkSource, SearchQuery, UpdateProjectInput, assign_chat_to_project,
    clear_chat_one_off, export_all_contours_to_archive, export_contours_after_removals, export_chat_passport_and_links_to_archive,
    export_project_to_archive, get_chat_project_context, get_graph, get_project,
    get_related_chats, list_all_chat_passports, list_chats_needing_passport, list_inbox_chats,
    list_project_chats, list_projects, load_active_messages_for_ai, mark_chat_one_off,
    merge_projects, now_unix_secs, pin_chat_to_project, rebuild_graph_edges,
    remove_project_from_archive, search_archive, sync_from_archive, update_project,
    upsert_chat_passport,
};
use serde_json::{Value, json};

use crate::projects_pipeline::{
    ApplySynthesisRequest, apply_project_synthesis, build_compact_transcript,
};
use crate::wiki::{append_wiki_log, generate_wiki_index, read_wiki_log, write_wiki_index_to_archive};

#[derive(Clone)]
pub struct ToolContext {
    pub store: ArchiveStore,
    pub db: Arc<IndexDb>,
    pub allow_write: bool,
    /// When set, every tool strictly operates within this project's chats.
    pub scope_project_id: Option<String>,
}

fn scoped_project_id(ctx: &ToolContext) -> Option<&str> {
    ctx.scope_project_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn scoped_project_chat_ids(ctx: &ToolContext) -> Result<Option<HashSet<String>>, String> {
    let Some(pid) = scoped_project_id(ctx) else {
        return Ok(None);
    };
    let chats = list_project_chats(&ctx.db, pid).map_err(|e| e.to_string())?;
    Ok(Some(chats.into_iter().map(|c| c.chat_id).collect()))
}

fn ensure_chat_in_scope(ctx: &ToolContext, chat_id: &str) -> Result<(), String> {
    if let Some(allowed) = scoped_project_chat_ids(ctx)? {
        if !allowed.contains(chat_id) {
            return Err(format!(
                "Chat '{chat_id}' is outside the selected project scope"
            ));
        }
    }
    Ok(())
}

fn ensure_project_in_scope<'a>(ctx: &'a ToolContext, requested: &'a str) -> Result<&'a str, String> {
    if let Some(scoped) = scoped_project_id(ctx) {
        if requested.is_empty() {
            return Ok(scoped);
        }
        if requested != scoped {
            return Err(format!(
                "Project '{requested}' is outside the selected project scope"
            ));
        }
        return Ok(scoped);
    }
    Ok(requested)
}

pub fn shared_tool_definitions(allow_write: bool) -> Value {
    let mut tools = vec![
        json!({
            "name": "search_chats",
            "description": "Search chats (FTS5) with optional provider, account_id, tags, project_id, and date filters.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Search query text" },
                    "provider": { "type": "string", "description": "Optional provider filter (gemini, chatgpt, antigravity, ...)" },
                    "account_id": { "type": "string", "description": "Optional account_id filter" },
                    "tags": { "type": "array", "items": { "type": "string" }, "description": "Optional tag filters" },
                    "project_id": { "type": "string", "description": "Optional project_id filter" },
                    "date_from": { "type": "string", "description": "Optional ISO date lower bound (YYYY-MM-DD)" },
                    "date_to": { "type": "string", "description": "Optional ISO date upper bound (YYYY-MM-DD)" },
                    "limit": { "type": "integer", "default": 20 }
                },
                "required": ["query"]
            }
        }),
        json!({
            "name": "read_chat",
            "description": "Read a chat dialogue in Markdown with optional pagination, thinking blocks, and max_chars.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "chat_id": { "type": "string" },
                    "include_thinking": { "type": "boolean", "default": false },
                    "max_chars": { "type": "integer", "default": 16000 },
                    "offset": { "type": "integer", "default": 0 },
                    "limit": { "type": "integer", "default": 80 }
                },
                "required": ["chat_id"]
            }
        }),
        json!({
            "name": "list_tags",
            "description": "List all tags in the archive with usage counts.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "list_recent_chats",
            "description": "List the most recently updated chats.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "limit": { "type": "integer", "default": 20 },
                    "provider": { "type": "string" },
                    "account_id": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "get_archive_stats",
            "description": "Return high-level counts of chats, messages, projects, and inbox items.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "get_related_chats",
            "description": "Find related chats from the semantic/manual/tag/contour knowledge graph.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "chat_id": { "type": "string" },
                    "limit": { "type": "integer", "default": 20 }
                },
                "required": ["chat_id"]
            }
        }),
        json!({
            "name": "get_graph_overview",
            "description": "Return knowledge graph overview: detected communities/clusters, bridge chats, and top edges.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "max_edges": { "type": "integer", "default": 30 }
                }
            }
        }),
        json!({
            "name": "list_projects",
            "description": "List all contours (project / sphere / state) with anchors, domains, status, and chat counts.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "get_project",
            "description": "Get full contour passport and attached chats by project_id.",
            "inputSchema": {
                "type": "object",
                "properties": { "project_id": { "type": "string" } },
                "required": ["project_id"]
            }
        }),
        json!({
            "name": "list_project_chats",
            "description": "List chats attached to a project with role, context_note, confidence, and intent.",
            "inputSchema": {
                "type": "object",
                "properties": { "project_id": { "type": "string" } },
                "required": ["project_id"]
            }
        }),
        json!({
            "name": "list_inbox_chats",
            "description": "List chats not yet assigned to any project and not marked one-off.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "limit": { "type": "integer", "default": 100 },
                    "offset": { "type": "integer", "default": 0 }
                }
            }
        }),
        json!({
            "name": "get_chat_project_context",
            "description": "Return a chat's passport (including facets) and all contour links.",
            "inputSchema": {
                "type": "object",
                "properties": { "chat_id": { "type": "string" } },
                "required": ["chat_id"]
            }
        }),
        json!({
            "name": "list_all_passports",
            "description": "List extracted chat passports with pagination.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "limit": { "type": "integer", "default": 100 },
                    "offset": { "type": "integer", "default": 0 }
                }
            }
        }),
        json!({
            "name": "list_chats_needing_passport",
            "description": "List chats missing a passport or with a changed content_hash, plus compact transcripts.",
            "inputSchema": {
                "type": "object",
                "properties": { "limit": { "type": "integer", "default": 20 } }
            }
        }),
        json!({
            "name": "get_wiki_index",
            "description": "Return the compact LLM Wiki index across project/sphere/state contours, communities, and bridges.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "include_log": { "type": "boolean", "default": false }
                }
            }
        }),
        json!({
            "name": "sync_index",
            "description": "Run a lightweight incremental delta sync from <ARCHIVE_DIR> into cache.sqlite.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
    ];

    if allow_write {
        tools.extend([
            json!({
                "name": "add_tags",
                "description": "Add user tags to a chat annotation.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "chat_id": { "type": "string" },
                        "tags": { "type": "array", "items": { "type": "string" } }
                    },
                    "required": ["chat_id", "tags"]
                }
            }),
            json!({
                "name": "remove_tags",
                "description": "Remove user tags from a chat annotation.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "chat_id": { "type": "string" },
                        "tags": { "type": "array", "items": { "type": "string" } }
                    },
                    "required": ["chat_id", "tags"]
                }
            }),
            json!({
                "name": "set_custom_title",
                "description": "Set or clear a custom title in a chat annotation.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "chat_id": { "type": "string" },
                        "custom_title": { "type": ["string", "null"] }
                    },
                    "required": ["chat_id"]
                }
            }),
            json!({
                "name": "append_note",
                "description": "Append Markdown text to a chat's user notes_md.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "chat_id": { "type": "string" },
                        "note_md": { "type": "string" }
                    },
                    "required": ["chat_id", "note_md"]
                }
            }),
            json!({
                "name": "add_manual_link",
                "description": "Add a manual graph link from source_chat_id to target_chat_id in annotations/.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "source_chat_id": { "type": "string" },
                        "target_chat_id": { "type": "string" },
                        "label": { "type": "string" }
                    },
                    "required": ["source_chat_id", "target_chat_id"]
                }
            }),
            json!({
                "name": "remove_manual_link",
                "description": "Remove a manual graph link between source_chat_id and target_chat_id.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "source_chat_id": { "type": "string" },
                        "target_chat_id": { "type": "string" }
                    },
                    "required": ["source_chat_id", "target_chat_id"]
                }
            }),
            json!({
                "name": "upsert_chat_passports",
                "description": "Persist extracted chat passports (preserving File-First passports/*.json).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "passports": { "type": "array", "items": { "type": "object" } }
                    },
                    "required": ["passports"]
                }
            }),
            json!({
                "name": "apply_project_plan",
                "description": "Apply a contour synthesis plan with quality validation warnings while protecting manual pins.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "plan": { "type": "object" },
                        "apply_merges": { "type": "boolean", "default": false },
                        "replace_auto_assignments": { "type": "boolean", "default": true }
                    },
                    "required": ["plan"]
                }
            }),
            json!({
                "name": "assign_chat_to_project",
                "description": "Attach a chat to a contour (project/sphere/state) with optional role, context_note, and is_manual pin.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "project_id": { "type": "string" },
                        "chat_id": { "type": "string" },
                        "role": { "type": "string", "enum": ["primary", "facet"], "default": "primary" },
                        "context_note": { "type": "string" },
                        "confidence": { "type": "number", "default": 1.0 },
                        "is_manual": { "type": "boolean", "default": false },
                        "replace_primary": { "type": "boolean", "default": true }
                    },
                    "required": ["project_id", "chat_id"]
                }
            }),
            json!({
                "name": "update_project",
                "description": "Update a contour's name, kind, summary, status, anchors, or domains.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "project_id": { "type": "string" },
                        "name": { "type": "string" },
                        "kind": { "type": "string", "enum": ["project", "sphere", "state"] },
                        "summary": { "type": "string" },
                        "status": { "type": "string", "enum": ["active", "paused", "done", "ongoing"] },
                        "anchors": { "type": "array", "items": { "type": "string" } },
                        "domains": { "type": "array", "items": { "type": "string" } }
                    },
                    "required": ["project_id"]
                }
            }),
            json!({
                "name": "merge_projects",
                "description": "Merge source_id contour into target_id contour.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "source_id": { "type": "string" },
                        "target_id": { "type": "string" }
                    },
                    "required": ["source_id", "target_id"]
                }
            }),
            json!({
                "name": "mark_chat_one_off",
                "description": "Mark or unmark a chat as one-off so it leaves the Inbox.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "chat_id": { "type": "string" },
                        "is_one_off": { "type": "boolean", "default": true }
                    },
                    "required": ["chat_id"]
                }
            }),
            json!({
                "name": "rebuild_graph",
                "description": "Recompute knowledge graph edges and update <ARCHIVE_DIR>/wiki/INDEX.md.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "min_similarity": { "type": "number" },
                        "top_k": { "type": "integer" }
                    }
                }
            }),
            json!({
                "name": "append_wiki_log",
                "description": "Append a decision or correction entry to <ARCHIVE_DIR>/wiki/LOG.md.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "category": { "type": "string", "default": "decision" },
                        "entry": { "type": "string" }
                    },
                    "required": ["entry"]
                }
            }),
        ]);
    }

    Value::Array(tools)
}

fn require_write(ctx: &ToolContext, name: &str) -> Result<(), String> {
    if ctx.allow_write {
        Ok(())
    } else {
        Err(format!("Write tool '{name}' is disabled (read-only mode)"))
    }
}

fn load_or_default_annotation(store: &ArchiveStore, chat_id: &str) -> Result<ChatAnnotation, String> {
    Ok(store
        .read_annotation(chat_id)
        .map_err(|e| e.to_string())?
        .unwrap_or_else(|| ChatAnnotation {
            schema_version: CURRENT_ANNOTATION_SCHEMA,
            chat_id: chat_id.to_string(),
            custom_title: None,
            tags: Vec::new(),
            pinned: false,
            remote_pinned: false,
            pinned_node_ids: Vec::new(),
            notes_md: String::new(),
            manual_links: Vec::new(),
            updated_at: Utc::now(),
        }))
}

fn save_and_sync_annotation(
    ctx: &ToolContext,
    ann: &ChatAnnotation,
) -> Result<(), String> {
    ctx.store.write_annotation(ann).map_err(|e| e.to_string())?;
    sync_from_archive(&ctx.db, &ctx.store).map_err(|e| e.to_string())?;
    Ok(())
}

/// Shared executor used by both built-in `agent_turn` and `connectome-mcp` (stdio + Streamable HTTP).
pub fn execute_shared_tool(ctx: &ToolContext, name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "search_chats" => {
            let query = args.get("query").and_then(Value::as_str).unwrap_or("").trim();
            if query.is_empty() {
                return Err("Missing 'query' parameter".to_string());
            }
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(20).clamp(1, 200) as usize;
            let provider = args.get("provider").and_then(Value::as_str).map(ToString::to_string);
            let account_id = args.get("account_id").and_then(Value::as_str).map(ToString::to_string);
            let date_from = args.get("date_from").and_then(Value::as_str).map(ToString::to_string);
            let date_to = args.get("date_to").and_then(Value::as_str).map(ToString::to_string);
            let project_id = scoped_project_id(ctx)
                .map(ToString::to_string)
                .or_else(|| args.get("project_id").and_then(Value::as_str).map(ToString::to_string));
            let tags: Vec<String> = args
                .get("tags")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(|s| s.trim().trim_start_matches('#').to_string()))
                .filter(|s| !s.is_empty())
                .collect();

            let hits = search_archive(
                &ctx.db,
                &SearchQuery {
                    query: query.to_string(),
                    provider,
                    account_id,
                    project_id,
                    tags,
                    date_from,
                    date_to,
                    only_active_branch: false,
                    include_thinking: false,
                    limit,
                    offset: 0,
                },
            )
            .map_err(|e| e.to_string())?;
            serde_json::to_value(hits).map_err(|e| e.to_string())
        }
        "read_chat" => {
            let chat_id = args.get("chat_id").and_then(Value::as_str).unwrap_or("").trim();
            if chat_id.is_empty() {
                return Err("Missing 'chat_id' parameter".to_string());
            }
            ensure_chat_in_scope(ctx, chat_id)?;
            let include_thinking = args.get("include_thinking").and_then(Value::as_bool).unwrap_or(false);
            let max_chars = args.get("max_chars").and_then(Value::as_u64).unwrap_or(16000).clamp(500, 200_000) as usize;
            let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(80).clamp(1, 500) as usize;

            let doc: ChatDocument = ctx
                .store
                .read_chat(chat_id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("Chat not found: {chat_id}"))?;
            let ann = ctx.store.read_annotation(chat_id).map_err(|e| e.to_string())?;

            if offset > 0 || args.get("limit").is_some() {
                let rows = load_active_messages_for_ai(&ctx.db, chat_id).map_err(|e| e.to_string())?;
                let total_messages = rows.len();
                let mut md = format!("# {}\n\n", ann.as_ref().and_then(|a| a.custom_title.as_deref()).unwrap_or(&doc.title));
                for r in rows.into_iter().skip(offset).take(limit) {
                    md.push_str(&format!("### {}\n\n{}\n\n", r.role.to_uppercase(), r.content_md));
                    if md.chars().count() >= max_chars {
                        break;
                    }
                }
                let truncated = md.chars().count() > max_chars;
                let text: String = md.chars().take(max_chars).collect();
                Ok(json!({
                    "chat_id": chat_id,
                    "title": doc.title,
                    "total_messages": total_messages,
                    "offset": offset,
                    "truncated": truncated,
                    "markdown": text,
                }))
            } else {
                let full_md = export_chat_to_markdown(
                    &doc,
                    ann.as_ref(),
                    &MarkdownExportOptions {
                        branch_leaf_id: None,
                        include_thinking,
                        include_frontmatter: true,
                        include_notes: true,
                        media_link_prefix: None,
                    },
                )
                .map_err(|e| e.to_string())?;
                let truncated = full_md.chars().count() > max_chars;
                let markdown: String = full_md.chars().take(max_chars).collect();
                Ok(json!({
                    "chat_id": chat_id,
                    "title": doc.title,
                    "truncated": truncated,
                    "markdown": markdown,
                }))
            }
        }
        "list_tags" => {
            if let Some(allowed) = scoped_project_chat_ids(ctx)? {
                let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
                for chat in ctx.db.list_chats(5000, 0).map_err(|e| e.to_string())? {
                    if allowed.contains(&chat.chat_id) {
                        for tag in chat.tags {
                            *counts.entry(tag).or_insert(0) += 1;
                        }
                    }
                }
                let mut items: Vec<_> = counts
                    .into_iter()
                    .map(|(tag, count)| json!({ "tag": tag, "count": count }))
                    .collect();
                items.sort_by(|a, b| b["count"].as_u64().cmp(&a["count"].as_u64()));
                Ok(Value::Array(items))
            } else {
                serde_json::to_value(ctx.db.list_tags().map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())
            }
        }
        "list_recent_chats" => {
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(20).clamp(1, 200) as usize;
            let provider = args.get("provider").and_then(Value::as_str);
            let account_id = args.get("account_id").and_then(Value::as_str);
            let allowed = scoped_project_chat_ids(ctx)?;
            let fetch_limit = if allowed.is_some() { 5000 } else { limit };
            let mut chats = ctx
                .db
                .list_chats_filtered(provider, account_id, fetch_limit, 0)
                .map_err(|e| e.to_string())?;
            if let Some(ref allowed) = allowed {
                chats.retain(|c| allowed.contains(&c.chat_id));
                chats.truncate(limit);
            }
            serde_json::to_value(chats).map_err(|e| e.to_string())
        }
        "get_archive_stats" => {
            if let Some(pid) = scoped_project_id(ctx) {
                let proj_chats = list_project_chats(&ctx.db, pid).map_err(|e| e.to_string())?;
                let total_messages: i64 = proj_chats.iter().map(|c| c.message_count).sum();
                Ok(json!({
                    "scoped_project_id": pid,
                    "total_chats": proj_chats.len(),
                    "total_messages": total_messages,
                    "total_projects": 1,
                    "inbox_count": 0,
                }))
            } else {
                let stats = ctx.db.get_stats().map_err(|e| e.to_string())?;
                let projects = list_projects(&ctx.db).map_err(|e| e.to_string())?;
                let inbox = list_inbox_chats(&ctx.db, 5000, 0).map_err(|e| e.to_string())?;
                Ok(json!({
                    "total_chats": stats.total_chats,
                    "total_messages": stats.total_messages,
                    "total_projects": projects.len(),
                    "inbox_count": inbox.len(),
                }))
            }
        }
        "get_related_chats" => {
            let chat_id = args.get("chat_id").and_then(Value::as_str).unwrap_or("").trim();
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(20).clamp(1, 100) as usize;
            ensure_chat_in_scope(ctx, chat_id)?;
            let mut related = get_related_chats(&ctx.db, chat_id, if scoped_project_id(ctx).is_some() { 100 } else { limit })
                .map_err(|e| e.to_string())?;
            if let Some(allowed) = scoped_project_chat_ids(ctx)? {
                related.retain(|r| allowed.contains(&r.chat_id));
                related.truncate(limit);
            }
            serde_json::to_value(related).map_err(|e| e.to_string())
        }
        "get_graph_overview" => {
            let max_edges = args.get("max_edges").and_then(Value::as_u64).unwrap_or(30).clamp(1, 200) as usize;
            let mut graph = get_graph(&ctx.db, None).map_err(|e| e.to_string())?;
            if let Some(pid) = scoped_project_id(ctx) {
                let allowed = scoped_project_chat_ids(ctx)?.unwrap_or_default();
                graph.nodes.retain(|n| allowed.contains(&n.chat_id));
                graph.edges.retain(|e| {
                    allowed.contains(&e.source_chat_id) && allowed.contains(&e.target_chat_id)
                });
                graph.projects.retain(|p| p.id == pid);
            }
            let bridges: Vec<_> = graph
                .nodes
                .iter()
                .filter(|n| n.is_bridge)
                .take(30)
                .map(|n| {
                    json!({
                        "chat_id": n.chat_id,
                        "title": n.custom_title.as_deref().unwrap_or(&n.title),
                        "cluster_label": n.cluster_label,
                        "project_ids": n.project_ids,
                    })
                })
                .collect();
            let top_edges: Vec<_> = graph.edges.into_iter().take(max_edges).collect();
            Ok(json!({
                "node_count": graph.nodes.len(),
                "project_count": graph.projects.len(),
                "clusters": graph.clusters,
                "bridges": bridges,
                "top_edges": top_edges,
            }))
        }
        "list_projects" => {
            let mut projects = list_projects(&ctx.db).map_err(|e| e.to_string())?;
            if let Some(pid) = scoped_project_id(ctx) {
                projects.retain(|p| p.id == pid);
            }
            serde_json::to_value(projects).map_err(|e| e.to_string())
        }
        "get_project" => {
            let raw_pid = args.get("project_id").and_then(Value::as_str).unwrap_or("").trim();
            let pid = ensure_project_in_scope(ctx, raw_pid)?;
            let project = get_project(&ctx.db, pid)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("Project not found: {pid}"))?;
            let chats = list_project_chats(&ctx.db, pid).map_err(|e| e.to_string())?;
            Ok(json!({ "project": project, "chats": chats }))
        }
        "list_project_chats" => {
            let raw_pid = args.get("project_id").and_then(Value::as_str).unwrap_or("").trim();
            let pid = ensure_project_in_scope(ctx, raw_pid)?;
            let chats = list_project_chats(&ctx.db, pid).map_err(|e| e.to_string())?;
            serde_json::to_value(chats).map_err(|e| e.to_string())
        }
        "list_inbox_chats" => {
            if scoped_project_id(ctx).is_some() {
                return Ok(json!([]));
            }
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(100).clamp(1, 5000) as usize;
            let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
            let items = list_inbox_chats(&ctx.db, limit, offset).map_err(|e| e.to_string())?;
            serde_json::to_value(items).map_err(|e| e.to_string())
        }
        "get_chat_project_context" => {
            let cid = args.get("chat_id").and_then(Value::as_str).unwrap_or("").trim();
            ensure_chat_in_scope(ctx, cid)?;
            let context = get_chat_project_context(&ctx.db, cid).map_err(|e| e.to_string())?;
            serde_json::to_value(context).map_err(|e| e.to_string())
        }
        "list_all_passports" => {
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(100).clamp(1, 5000) as usize;
            let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
            let mut all = list_all_chat_passports(&ctx.db).map_err(|e| e.to_string())?;
            if let Some(allowed) = scoped_project_chat_ids(ctx)? {
                all.retain(|p| allowed.contains(&p.chat_id));
            }
            let page: Vec<_> = all.into_iter().skip(offset).take(limit).collect();
            serde_json::to_value(page).map_err(|e| e.to_string())
        }
        "list_chats_needing_passport" => {
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(20).clamp(1, 200) as usize;
            let force = args.get("force").and_then(Value::as_bool).unwrap_or(false);
            let allowed = scoped_project_chat_ids(ctx)?;
            let fetch_limit = if allowed.is_some() { 200 } else { limit };
            let mut pending = list_chats_needing_passport(&ctx.db, fetch_limit, force).map_err(|e| e.to_string())?;
            if let Some(ref allowed) = allowed {
                pending.retain(|(cid, _, _, _)| allowed.contains(cid));
                pending.truncate(limit);
            }
            let mut items = Vec::with_capacity(pending.len());
            for (chat_id, content_hash, title, updated_at) in pending {
                let msgs = load_active_messages_for_ai(&ctx.db, &chat_id).unwrap_or_default();
                let transcript = build_compact_transcript(&title, &msgs);
                items.push(json!({
                    "chat_id": chat_id,
                    "content_hash": content_hash,
                    "title": title,
                    "updated_at": updated_at,
                    "transcript": transcript,
                }));
            }
            Ok(json!(items))
        }
        "get_wiki_index" => {
            let include_log = args.get("include_log").and_then(Value::as_bool).unwrap_or(false);
            let index = generate_wiki_index(&ctx.db).map_err(|e| e.to_string())?;
            let log = if include_log {
                Some(read_wiki_log(&ctx.store))
            } else {
                None
            };
            Ok(json!({ "index_md": index, "log_md": log }))
        }
        "sync_index" => {
            let report = sync_from_archive(&ctx.db, &ctx.store).map_err(|e| e.to_string())?;
            serde_json::to_value(report).map_err(|e| e.to_string())
        }
        "add_tags" => {
            require_write(ctx, name)?;
            let chat_id = args.get("chat_id").and_then(Value::as_str).unwrap_or("").trim();
            let mut ann = load_or_default_annotation(&ctx.store, chat_id)?;
            if let Some(tags) = args.get("tags").and_then(Value::as_array) {
                for t in tags.iter().filter_map(Value::as_str) {
                    let clean = t.trim().trim_start_matches('#');
                    if !clean.is_empty() && !ann.tags.iter().any(|x| x.eq_ignore_ascii_case(clean)) {
                        ann.tags.push(clean.to_string());
                    }
                }
            }
            ann.updated_at = Utc::now();
            save_and_sync_annotation(ctx, &ann)?;
            serde_json::to_value(ann).map_err(|e| e.to_string())
        }
        "remove_tags" => {
            require_write(ctx, name)?;
            let chat_id = args.get("chat_id").and_then(Value::as_str).unwrap_or("").trim();
            let mut ann = load_or_default_annotation(&ctx.store, chat_id)?;
            if let Some(tags) = args.get("tags").and_then(Value::as_array) {
                let to_rm: HashSet<String> = tags
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|s| s.trim().trim_start_matches('#').to_lowercase())
                    .collect();
                ann.tags.retain(|t| !to_rm.contains(&t.to_lowercase()));
            }
            ann.updated_at = Utc::now();
            save_and_sync_annotation(ctx, &ann)?;
            serde_json::to_value(ann).map_err(|e| e.to_string())
        }
        "set_custom_title" => {
            require_write(ctx, name)?;
            let chat_id = args.get("chat_id").and_then(Value::as_str).unwrap_or("").trim();
            let mut ann = load_or_default_annotation(&ctx.store, chat_id)?;
            ann.custom_title = args
                .get("custom_title")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);
            ann.updated_at = Utc::now();
            save_and_sync_annotation(ctx, &ann)?;
            serde_json::to_value(ann).map_err(|e| e.to_string())
        }
        "append_note" => {
            require_write(ctx, name)?;
            let chat_id = args.get("chat_id").and_then(Value::as_str).unwrap_or("").trim();
            let note = args.get("note_md").and_then(Value::as_str).unwrap_or("").trim();
            if note.is_empty() {
                return Err("Missing 'note_md' parameter".to_string());
            }
            let mut ann = load_or_default_annotation(&ctx.store, chat_id)?;
            if !ann.notes_md.is_empty() {
                ann.notes_md.push_str("\n\n");
            }
            ann.notes_md.push_str(note);
            ann.updated_at = Utc::now();
            save_and_sync_annotation(ctx, &ann)?;
            serde_json::to_value(ann).map_err(|e| e.to_string())
        }
        "add_manual_link" => {
            require_write(ctx, name)?;
            let src = args.get("source_chat_id").and_then(Value::as_str).unwrap_or("").trim();
            let dst = args.get("target_chat_id").and_then(Value::as_str).unwrap_or("").trim();
            if src.is_empty() || dst.is_empty() || src == dst {
                return Err("Invalid source_chat_id / target_chat_id".to_string());
            }
            let label = args.get("label").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(ToString::to_string);
            let mut ann = load_or_default_annotation(&ctx.store, src)?;
            if !ann.manual_links.iter().any(|l| l.target_chat_id == dst) {
                ann.manual_links.push(ManualEdge {
                    target_chat_id: dst.to_string(),
                    label,
                    created_at: Utc::now(),
                });
            }
            ann.updated_at = Utc::now();
            save_and_sync_annotation(ctx, &ann)?;
            serde_json::to_value(ann).map_err(|e| e.to_string())
        }
        "remove_manual_link" => {
            require_write(ctx, name)?;
            let src = args.get("source_chat_id").and_then(Value::as_str).unwrap_or("").trim();
            let dst = args.get("target_chat_id").and_then(Value::as_str).unwrap_or("").trim();
            let mut ann = load_or_default_annotation(&ctx.store, src)?;
            ann.manual_links.retain(|l| l.target_chat_id != dst);
            ann.updated_at = Utc::now();
            save_and_sync_annotation(ctx, &ann)?;
            serde_json::to_value(ann).map_err(|e| e.to_string())
        }
        "upsert_chat_passports" => {
            require_write(ctx, name)?;
            let arr = args
                .get("passports")
                .and_then(Value::as_array)
                .ok_or_else(|| "Missing 'passports' array".to_string())?;
            let mut saved = 0usize;
            for item in arr {
                let mut p: ChatPassport =
                    serde_json::from_value(item.clone()).map_err(|e| e.to_string())?;
                if p.passport_version == 0 {
                    p.passport_version = CURRENT_PASSPORT_VERSION;
                }
                if p.updated_at == 0 {
                    p.updated_at = now_unix_secs();
                }
                upsert_chat_passport(&ctx.db, &p).map_err(|e| e.to_string())?;
                let _ = export_chat_passport_and_links_to_archive(&ctx.db, &ctx.store, &p.chat_id);
                saved += 1;
            }
            Ok(json!({ "saved": saved }))
        }
        "apply_project_plan" => {
            require_write(ctx, name)?;
            let req: ApplySynthesisRequest =
                serde_json::from_value(args.clone()).map_err(|e| e.to_string())?;
            let report = apply_project_synthesis(&ctx.db, &req).map_err(|e| e.to_string())?;
            let _ = export_contours_after_removals(&ctx.db, &ctx.store, &report.removed_project_ids);
            let _ = write_wiki_index_to_archive(&ctx.db, &ctx.store);
            serde_json::to_value(report).map_err(|e| e.to_string())
        }
        "assign_chat_to_project" => {
            require_write(ctx, name)?;
            let pid = args.get("project_id").and_then(Value::as_str).unwrap_or("").trim();
            let cid = args.get("chat_id").and_then(Value::as_str).unwrap_or("").trim();
            let role = args
                .get("role")
                .and_then(Value::as_str)
                .map(ProjectLinkRole::from_db)
                .unwrap_or(ProjectLinkRole::Primary);
            let note = args.get("context_note").and_then(Value::as_str);
            let confidence = args.get("confidence").and_then(Value::as_f64).unwrap_or(1.0);
            let is_manual = args.get("is_manual").and_then(Value::as_bool).unwrap_or(false);
            let replace_primary = args.get("replace_primary").and_then(Value::as_bool).unwrap_or(true);
            let result = if is_manual {
                let link = pin_chat_to_project(&ctx.db, pid, cid, role, note, replace_primary)
                    .map_err(|e| e.to_string())?;
                serde_json::to_value(link).map_err(|e| e.to_string())?
            } else {
                let assigned = assign_chat_to_project(
                    &ctx.db,
                    cid,
                    pid,
                    confidence,
                    ProjectLinkSource::Incremental,
                    role,
                    note,
                )
                .map_err(|e| e.to_string())?;
                json!({ "assigned": assigned, "project_id": pid, "chat_id": cid })
            };
            let _ = export_project_to_archive(&ctx.db, &ctx.store, pid);
            let _ = export_chat_passport_and_links_to_archive(&ctx.db, &ctx.store, cid);
            Ok(result)
        }
        "update_project" => {
            require_write(ctx, name)?;
            let pid = args.get("project_id").and_then(Value::as_str).unwrap_or("").trim();
            let mut input: UpdateProjectInput =
                serde_json::from_value(args.clone()).map_err(|e| e.to_string())?;
            input.is_manual = Some(true);
            let proj = update_project(&ctx.db, pid, &input).map_err(|e| e.to_string())?;
            let _ = export_project_to_archive(&ctx.db, &ctx.store, &proj.id);
            let _ = write_wiki_index_to_archive(&ctx.db, &ctx.store);
            serde_json::to_value(proj).map_err(|e| e.to_string())
        }
        "merge_projects" => {
            require_write(ctx, name)?;
            let src = args.get("source_id").and_then(Value::as_str).unwrap_or("").trim();
            let dst = args.get("target_id").and_then(Value::as_str).unwrap_or("").trim();
            let merged = merge_projects(&ctx.db, src, dst).map_err(|e| e.to_string())?;
            let _ = remove_project_from_archive(&ctx.store, src);
            let _ = export_all_contours_to_archive(&ctx.db, &ctx.store);
            let _ = write_wiki_index_to_archive(&ctx.db, &ctx.store);
            serde_json::to_value(merged).map_err(|e| e.to_string())
        }
        "mark_chat_one_off" => {
            require_write(ctx, name)?;
            let cid = args.get("chat_id").and_then(Value::as_str).unwrap_or("").trim();
            let is_one_off = args.get("is_one_off").and_then(Value::as_bool).unwrap_or(true);
            let changed = if is_one_off {
                mark_chat_one_off(&ctx.db, cid)
            } else {
                clear_chat_one_off(&ctx.db, cid)
            }
            .map_err(|e| e.to_string())?;
            let _ = export_chat_passport_and_links_to_archive(&ctx.db, &ctx.store, cid);
            Ok(json!({
                "chat_id": cid,
                "is_one_off": is_one_off,
                "marked": is_one_off && changed,
                "changed": changed,
            }))
        }
        "rebuild_graph" => {
            require_write(ctx, name)?;
            let mut cfg = GraphConfig::default();
            if let Some(ms) = args.get("min_similarity").and_then(Value::as_f64) {
                cfg.min_similarity = ms;
            }
            if let Some(tk) = args.get("top_k").and_then(Value::as_u64) {
                cfg.top_k = tk as usize;
            }
            let edge_count = rebuild_graph_edges(&ctx.db, &ctx.store, &cfg).map_err(|e| e.to_string())?;
            let _ = write_wiki_index_to_archive(&ctx.db, &ctx.store);
            Ok(json!({ "edge_count": edge_count }))
        }
        "append_wiki_log" => {
            require_write(ctx, name)?;
            let category = args.get("category").and_then(Value::as_str).unwrap_or("decision");
            let entry = args.get("entry").and_then(Value::as_str).unwrap_or("").trim();
            if entry.is_empty() {
                return Err("Missing 'entry' parameter".to_string());
            }
            let appended = append_wiki_log(&ctx.store, category, entry).map_err(|e| e.to_string())?;
            Ok(json!({ "appended": appended }))
        }
        other => Err(format!("Unknown tool: {other}")),
    }
}
