use std::collections::{BTreeMap, HashSet};

use chrono::{DateTime, Utc};
use serde_json::{Map, Value};

use crate::{ChatAnnotation, ChatDocument, CoreError, Manifest, ManualEdge, MessageNode, UnknownBlock};

/// Outcome of attempting to merge two diverged versions of an archive file.
#[derive(Debug)]
pub enum MergeOutcome {
    /// Successfully merged into a single payload (also reports a short summary message).
    Merged { bytes: Vec<u8>, note: String },
    /// Could not merge losslessly; caller should keep local and save remote into `.conflicts/`.
    Conflict { reason: String },
}

/// Attempts to automatically merge `local_bytes` and `remote_bytes` according to the Connectome
/// archive file type at `rel_path`.
pub fn try_merge_archive_file(rel_path: &str, local_bytes: &[u8], remote_bytes: &[u8]) -> MergeOutcome {
    if local_bytes == remote_bytes {
        return MergeOutcome::Merged {
            bytes: local_bytes.to_vec(),
            note: "Файлы идентичны".to_string(),
        };
    }

    if rel_path.starts_with("annotations/") && rel_path.ends_with(".json") {
        return merge_annotation_bytes(local_bytes, remote_bytes);
    }
    if rel_path.starts_with("chats/") && rel_path.ends_with(".json") {
        return merge_chat_bytes(local_bytes, remote_bytes);
    }
    if rel_path.starts_with("projects/") && rel_path.ends_with(".json") {
        return merge_project_file_bytes(local_bytes, remote_bytes);
    }
    if rel_path.starts_with("passports/") && rel_path.ends_with(".json") {
        return merge_passport_file_bytes(local_bytes, remote_bytes);
    }
    if rel_path == "manifest.json" {
        return merge_manifest_bytes(local_bytes, remote_bytes);
    }
    if rel_path.ends_with(".md") {
        return merge_markdown_bytes(local_bytes, remote_bytes);
    }

    // Immutable content-addressed blobs or unknown file types cannot be safely merged.
    MergeOutcome::Conflict {
        reason: "Автоматическое объединение для этого типа файла не поддерживается".to_string(),
    }
}

fn merge_annotation_bytes(local_bytes: &[u8], remote_bytes: &[u8]) -> MergeOutcome {
    let (Ok(local), Ok(remote)) = (
        serde_json::from_slice::<ChatAnnotation>(local_bytes),
        serde_json::from_slice::<ChatAnnotation>(remote_bytes),
    ) else {
        return MergeOutcome::Conflict {
            reason: "Не удалось разобрать JSON аннотации".to_string(),
        };
    };

    let merged = merge_annotations(&local, &remote);
    match serde_json::to_vec_pretty(&merged) {
        Ok(bytes) => MergeOutcome::Merged {
            bytes,
            note: "Аннотация объединена с обоих устройств".to_string(),
        },
        Err(e) => MergeOutcome::Conflict {
            reason: format!("Ошибка сериализации аннотации: {e}"),
        },
    }
}

pub fn merge_annotations(local: &ChatAnnotation, remote: &ChatAnnotation) -> ChatAnnotation {
    let remote_newer = remote.updated_at > local.updated_at;

    // Union tags preserving order (exact match deduplication).
    let mut tags = Vec::new();
    let mut seen_tags = HashSet::new();
    for tag in local.tags.iter().chain(remote.tags.iter()) {
        if seen_tags.insert(tag.clone()) {
            tags.push(tag.clone());
        }
    }

    // Union pinned_node_ids preserving order.
    let mut pinned_node_ids = Vec::new();
    let mut seen_nodes = HashSet::new();
    for id in local
        .pinned_node_ids
        .iter()
        .chain(remote.pinned_node_ids.iter())
    {
        if seen_nodes.insert(id.clone()) {
            pinned_node_ids.push(id.clone());
        }
    }

    // Union manual links by target_chat_id; prefer newer or one with label.
    let mut links_map: BTreeMap<String, ManualEdge> = BTreeMap::new();
    for edge in local.manual_links.iter().chain(remote.manual_links.iter()) {
        match links_map.get(&edge.target_chat_id) {
            None => {
                links_map.insert(edge.target_chat_id.clone(), edge.clone());
            }
            Some(existing) => {
                let take_new = edge.created_at > existing.created_at
                    || (existing.label.is_none() && edge.label.is_some());
                if take_new {
                    links_map.insert(edge.target_chat_id.clone(), edge.clone());
                }
            }
        }
    }

    let custom_title = match (&local.custom_title, &remote.custom_title) {
        (Some(a), Some(b)) if a == b => Some(a.clone()),
        (Some(a), Some(b)) if a.trim().is_empty() => Some(b.clone()),
        (Some(a), Some(b)) if b.trim().is_empty() => Some(a.clone()),
        (Some(a), Some(b)) => Some(if remote_newer { b.clone() } else { a.clone() }),
        (Some(a), None) => Some(a.clone()),
        (None, Some(b)) => Some(b.clone()),
        (None, None) => None,
    };

    let notes_md = merge_text_preserving_both(&local.notes_md, &remote.notes_md);

    ChatAnnotation {
        schema_version: local.schema_version.max(remote.schema_version),
        chat_id: local.chat_id.clone(),
        custom_title,
        tags,
        pinned: local.pinned || remote.pinned,
        remote_pinned: local.remote_pinned || remote.remote_pinned,
        pinned_node_ids,
        notes_md,
        manual_links: links_map.into_values().collect(),
        updated_at: local.updated_at.max(remote.updated_at).max(Utc::now()),
    }
}

fn merge_chat_bytes(local_bytes: &[u8], remote_bytes: &[u8]) -> MergeOutcome {
    let (Ok(local), Ok(remote)) = (
        serde_json::from_slice::<ChatDocument>(local_bytes),
        serde_json::from_slice::<ChatDocument>(remote_bytes),
    ) else {
        return MergeOutcome::Conflict {
            reason: "Не удалось разобрать JSON чата".to_string(),
        };
    };

    if !local.content_hash.is_empty() && local.content_hash == remote.content_hash {
        // Same canonical content; keep the one with the newer updated_at.
        let chosen = if remote.updated_at > local.updated_at {
            remote_bytes
        } else {
            local_bytes
        };
        return MergeOutcome::Merged {
            bytes: chosen.to_vec(),
            note: "Чат идентичен по content_hash".to_string(),
        };
    }

    match merge_chats(&local, &remote) {
        Ok(merged) => match serde_json::to_vec_pretty(&merged) {
            Ok(bytes) => MergeOutcome::Merged {
                bytes,
                note: "Узлы чата объединены с обоих устройств".to_string(),
            },
            Err(e) => MergeOutcome::Conflict {
                reason: format!("Ошибка сериализации чата: {e}"),
            },
        },
        Err(reason) => MergeOutcome::Conflict { reason },
    }
}

pub fn merge_chats(local: &ChatDocument, remote: &ChatDocument) -> Result<ChatDocument, String> {
    let remote_newer = remote.updated_at > local.updated_at;

    let mut nodes: BTreeMap<String, MessageNode> = BTreeMap::new();
    let all_ids: Vec<String> = local
        .nodes
        .keys()
        .chain(remote.nodes.keys())
        .cloned()
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();

    for nid in all_ids {
        match (local.nodes.get(&nid), remote.nodes.get(&nid)) {
            (Some(l), None) => {
                nodes.insert(nid, l.clone());
            }
            (None, Some(r)) => {
                nodes.insert(nid, r.clone());
            }
            (Some(l), Some(r)) => {
                let merged_node = merge_message_nodes(l, r, remote_newer)?;
                nodes.insert(nid, merged_node);
            }
            (None, None) => {}
        }
    }

    let mut root_ids = Vec::new();
    let mut seen_roots = HashSet::new();
    for id in local.root_ids.iter().chain(remote.root_ids.iter()) {
        if seen_roots.insert(id.clone()) {
            root_ids.push(id.clone());
        }
    }

    let active_leaf_id = if remote_newer {
        remote.active_leaf_id.clone().or_else(|| local.active_leaf_id.clone())
    } else {
        local.active_leaf_id.clone().or_else(|| remote.active_leaf_id.clone())
    };

    let title = if local.title == remote.title {
        local.title.clone()
    } else if remote_newer && !remote.title.trim().is_empty() {
        remote.title.clone()
    } else if !local.title.trim().is_empty() {
        local.title.clone()
    } else {
        remote.title.clone()
    };

    let model = if remote_newer {
        remote.model.clone().or_else(|| local.model.clone())
    } else {
        local.model.clone().or_else(|| remote.model.clone())
    };

    let source_url = if remote_newer {
        remote.source_url.clone().or_else(|| local.source_url.clone())
    } else {
        local.source_url.clone().or_else(|| remote.source_url.clone())
    };

    let metadata = merge_json_objects(&local.metadata, &remote.metadata, remote_newer);

    let mut unknown_blocks: Vec<UnknownBlock> = local.unknown_blocks.clone();
    let mut seen_unknown: HashSet<String> = local
        .unknown_blocks
        .iter()
        .filter_map(|b| serde_json::to_string(b).ok())
        .collect();
    for block in &remote.unknown_blocks {
        if let Ok(key) = serde_json::to_string(block)
            && seen_unknown.insert(key)
        {
            unknown_blocks.push(block.clone());
        }
    }

    let mut merged = ChatDocument {
        schema_version: local.schema_version.max(remote.schema_version),
        id: local.id.clone(),
        external_id: local.external_id.clone(),
        provider: local.provider,
        title,
        model,
        created_at: local.created_at.min(remote.created_at),
        updated_at: local.updated_at.max(remote.updated_at),
        source_url,
        content_hash: String::new(),
        root_ids,
        active_leaf_id,
        nodes,
        metadata,
        unknown_blocks,
    };
    merged
        .refresh_content_hash()
        .map_err(|e: CoreError| format!("Ошибка пересчёта content_hash: {e}"))?;
    Ok(merged)
}

fn merge_message_nodes(
    local: &MessageNode,
    remote: &MessageNode,
    remote_newer: bool,
) -> Result<MessageNode, String> {
    if local.role != remote.role {
        return Err(format!(
            "Узел {} имеет разные роли на устройствах",
            local.id
        ));
    }

    let content_md = if local.content_md == remote.content_md {
        local.content_md.clone()
    } else if local.content_md.trim().is_empty() {
        remote.content_md.clone()
    } else if remote.content_md.trim().is_empty() {
        local.content_md.clone()
    } else if local.content_md.contains(remote.content_md.trim()) {
        local.content_md.clone()
    } else if remote.content_md.contains(local.content_md.trim()) {
        remote.content_md.clone()
    } else {
        return Err(format!(
            "Текст сообщения {} разошёлся на обоих устройствах",
            local.id
        ));
    };

    let thinking = match (&local.thinking, &remote.thinking) {
        (Some(a), Some(b)) if a == b => Some(a.clone()),
        (Some(a), Some(b)) if a.len() >= b.len() => Some(a.clone()),
        (Some(_), Some(b)) => Some(b.clone()),
        (Some(a), None) => Some(a.clone()),
        (None, Some(b)) => Some(b.clone()),
        (None, None) => None,
    };

    let mut children_ids = Vec::new();
    let mut seen_children = HashSet::new();
    for cid in local.children_ids.iter().chain(remote.children_ids.iter()) {
        if seen_children.insert(cid.clone()) {
            children_ids.push(cid.clone());
        }
    }

    let mut attachments = Vec::new();
    let mut seen_att = HashSet::new();
    for att in local.attachments.iter().chain(remote.attachments.iter()) {
        let key = if !att.sha256.is_empty() {
            format!("sha:{}", att.sha256)
        } else {
            format!("id:{}", att.id)
        };
        if seen_att.insert(key) {
            attachments.push(att.clone());
        }
    }

    let mut widgets = Vec::new();
    let mut seen_widgets = HashSet::new();
    for w in local.widgets.iter().chain(remote.widgets.iter()) {
        let key = if !w.sha256.is_empty() {
            format!("sha:{}", w.sha256)
        } else {
            format!("id:{}", w.id)
        };
        if seen_widgets.insert(key) {
            widgets.push(w.clone());
        }
    }

    let timestamp = match (local.timestamp, remote.timestamp) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    };

    let metadata = merge_json_objects(&local.metadata, &remote.metadata, remote_newer);

    Ok(MessageNode {
        id: local.id.clone(),
        parent_id: local.parent_id.clone().or_else(|| remote.parent_id.clone()),
        children_ids,
        role: local.role,
        timestamp,
        thinking,
        content_md,
        attachments,
        widgets,
        metadata,
    })
}

/// Merges `projects/<id>.json` (`ArchiveProjectFile`) respecting `is_manual` and `deleted_at`.
fn merge_project_file_bytes(local_bytes: &[u8], remote_bytes: &[u8]) -> MergeOutcome {
    let (Ok(local), Ok(remote)) = (
        serde_json::from_slice::<Value>(local_bytes),
        serde_json::from_slice::<Value>(remote_bytes),
    ) else {
        return MergeOutcome::Conflict {
            reason: "Не удалось разобрать JSON проекта".to_string(),
        };
    };

    let (Some(lp), Some(rp)) = (local.get("project"), remote.get("project")) else {
        return MergeOutcome::Conflict {
            reason: "Некорректная структура файла проекта".to_string(),
        };
    };

    let l_manual = lp.get("is_manual").and_then(Value::as_bool).unwrap_or(false);
    let r_manual = rp.get("is_manual").and_then(Value::as_bool).unwrap_or(false);
    let l_updated = lp.get("updated_at").and_then(Value::as_i64).unwrap_or(0);
    let r_updated = rp.get("updated_at").and_then(Value::as_i64).unwrap_or(0);
    let l_deleted = local.get("deleted_at").and_then(Value::as_i64);
    let r_deleted = remote.get("deleted_at").and_then(Value::as_i64);

    // Choose base winner: manual priority, then newer updated_at.
    let remote_wins = if l_manual != r_manual {
        r_manual
    } else {
        r_updated > l_updated
    };

    let (winner_file, loser_proj) = if remote_wins {
        (&remote, lp)
    } else {
        (&local, rp)
    };
    let mut merged = winner_file.clone();

    if let Some(mp) = merged.get_mut("project").and_then(Value::as_object_mut) {
        for field in ["anchors", "domains"] {
            let merged_arr = union_string_arrays(mp.get(field), loser_proj.get(field));
            if let Some(arr) = merged_arr {
                mp.insert(field.to_string(), arr);
            }
        }
        let l_first = lp.get("first_activity_at").and_then(Value::as_i64);
        let r_first = rp.get("first_activity_at").and_then(Value::as_i64);
        if let Some(v) = opt_min(l_first, r_first) {
            mp.insert("first_activity_at".to_string(), Value::from(v));
        }
        let l_last = lp.get("last_activity_at").and_then(Value::as_i64);
        let r_last = rp.get("last_activity_at").and_then(Value::as_i64);
        if let Some(v) = opt_max(l_last, r_last) {
            mp.insert("last_activity_at".to_string(), Value::from(v));
        }
        mp.insert("updated_at".to_string(), Value::from(l_updated.max(r_updated)));
    }

    // Preserve deletion marker only if it is at least as new as the winning project update.
    let max_deleted = opt_max(l_deleted, r_deleted);
    if let Some(obj) = merged.as_object_mut() {
        let winning_updated = l_updated.max(r_updated);
        if let Some(del_at) = max_deleted
            && del_at >= winning_updated
        {
            obj.insert("deleted_at".to_string(), Value::from(del_at));
        } else {
            obj.remove("deleted_at");
        }
    }

    match serde_json::to_vec_pretty(&merged) {
        Ok(bytes) => MergeOutcome::Merged {
            bytes,
            note: "Проект объединён с учётом ручных правок и маркеров удаления".to_string(),
        },
        Err(e) => MergeOutcome::Conflict {
            reason: format!("Ошибка сериализации проекта: {e}"),
        },
    }
}

/// Merges `passports/<chat_id>.json` (`ArchivePassportFile`) respecting `removed_links` and `is_manual`.
fn merge_passport_file_bytes(local_bytes: &[u8], remote_bytes: &[u8]) -> MergeOutcome {
    let (Ok(local), Ok(remote)) = (
        serde_json::from_slice::<Value>(local_bytes),
        serde_json::from_slice::<Value>(remote_bytes),
    ) else {
        return MergeOutcome::Conflict {
            reason: "Не удалось разобрать JSON паспорта".to_string(),
        };
    };

    // Merge removed_links by project_id (keep max removed_at and OR is_manual).
    let mut removed_map: BTreeMap<String, Value> = BTreeMap::new();
    for src in [&local, &remote] {
        if let Some(arr) = src.get("removed_links").and_then(Value::as_array) {
            for item in arr {
                let Some(pid) = item.get("project_id").and_then(Value::as_str) else {
                    continue;
                };
                let rm_at = item.get("removed_at").and_then(Value::as_i64).unwrap_or(0);
                let manual = item.get("is_manual").and_then(Value::as_bool).unwrap_or(false);
                match removed_map.get_mut(pid) {
                    None => {
                        removed_map.insert(pid.to_string(), item.clone());
                    }
                    Some(existing) => {
                        let ex_at = existing.get("removed_at").and_then(Value::as_i64).unwrap_or(0);
                        let ex_m = existing.get("is_manual").and_then(Value::as_bool).unwrap_or(false);
                        if let Some(obj) = existing.as_object_mut() {
                            obj.insert("removed_at".to_string(), Value::from(ex_at.max(rm_at)));
                            obj.insert("is_manual".to_string(), Value::from(ex_m || manual));
                        }
                    }
                }
            }
        }
    }

    // Merge project_links by project_id; manual wins over auto, then newer updated_at/created_at.
    let mut links_map: BTreeMap<String, Value> = BTreeMap::new();
    for src in [&local, &remote] {
        if let Some(arr) = src.get("project_links").and_then(Value::as_array) {
            for item in arr {
                let Some(pid) = item.get("project_id").and_then(Value::as_str) else {
                    continue;
                };
                let is_manual = is_manual_link(item);
                let ts = link_timestamp(item);
                match links_map.get(pid) {
                    None => {
                        links_map.insert(pid.to_string(), item.clone());
                    }
                    Some(existing) => {
                        let ex_manual = is_manual_link(existing);
                        let ex_ts = link_timestamp(existing);
                        let replace = if is_manual != ex_manual {
                            is_manual
                        } else {
                            ts > ex_ts
                        };
                        if replace {
                            links_map.insert(pid.to_string(), item.clone());
                        }
                    }
                }
            }
        }
    }

    // Drop links superseded by a newer removal marker.
    let mut final_links = Vec::new();
    for (pid, link) in links_map {
        if let Some(rm) = removed_map.get(&pid) {
            let rm_at = rm.get("removed_at").and_then(Value::as_i64).unwrap_or(0);
            let rm_manual = rm.get("is_manual").and_then(Value::as_bool).unwrap_or(false);
            let link_manual = is_manual_link(&link);
            let link_ts = link_timestamp(&link);
            let removed_wins = if rm_manual && !link_manual {
                true
            } else if !rm_manual && link_manual {
                false
            } else {
                rm_at >= link_ts
            };
            if removed_wins {
                continue;
            }
        }
        final_links.push(link);
    }

    let kept_pids: HashSet<String> = final_links
        .iter()
        .filter_map(|v| v.get("project_id").and_then(Value::as_str).map(str::to_string))
        .collect();
    let final_removed: Vec<Value> = removed_map
        .into_iter()
        .filter(|(pid, _)| !kept_pids.contains(pid))
        .map(|(_, v)| v)
        .collect();

    let passport = match (local.get("passport"), remote.get("passport")) {
        (Some(lp), Some(rp)) if !lp.is_null() && !rp.is_null() => {
            let lt = lp.get("updated_at").and_then(Value::as_i64).unwrap_or(0);
            let rt = rp.get("updated_at").and_then(Value::as_i64).unwrap_or(0);
            if rt > lt { rp.clone() } else { lp.clone() }
        }
        (Some(lp), _) if !lp.is_null() => lp.clone(),
        (_, Some(rp)) if !rp.is_null() => rp.clone(),
        _ => Value::Null,
    };

    let schema_version = local
        .get("schema_version")
        .and_then(Value::as_u64)
        .unwrap_or(1)
        .max(
            remote
                .get("schema_version")
                .and_then(Value::as_u64)
                .unwrap_or(1),
        );
    let chat_id = local
        .get("chat_id")
        .or_else(|| remote.get("chat_id"))
        .cloned()
        .unwrap_or(Value::Null);

    let mut obj = Map::new();
    obj.insert("schema_version".to_string(), Value::from(schema_version));
    obj.insert("chat_id".to_string(), chat_id);
    obj.insert("passport".to_string(), passport);
    obj.insert("project_links".to_string(), Value::Array(final_links));
    if !final_removed.is_empty() {
        obj.insert("removed_links".to_string(), Value::Array(final_removed));
    }

    match serde_json::to_vec_pretty(&Value::Object(obj)) {
        Ok(bytes) => MergeOutcome::Merged {
            bytes,
            note: "Паспорт и связи с проектами объединены".to_string(),
        },
        Err(e) => MergeOutcome::Conflict {
            reason: format!("Ошибка сериализации паспорта: {e}"),
        },
    }
}

fn is_manual_link(link: &Value) -> bool {
    link.get("source")
        .and_then(Value::as_str)
        .is_some_and(|s| s.eq_ignore_ascii_case("manual"))
        || link.get("is_manual").and_then(Value::as_bool).unwrap_or(false)
}

fn link_timestamp(link: &Value) -> i64 {
    link.get("updated_at")
        .or_else(|| link.get("created_at"))
        .and_then(Value::as_i64)
        .unwrap_or(0)
}

fn merge_manifest_bytes(local_bytes: &[u8], remote_bytes: &[u8]) -> MergeOutcome {
    let (Ok(local), Ok(remote)) = (
        serde_json::from_slice::<Manifest>(local_bytes),
        serde_json::from_slice::<Manifest>(remote_bytes),
    ) else {
        return MergeOutcome::Conflict {
            reason: "Не удалось разобрать manifest.json".to_string(),
        };
    };

    let merged = Manifest {
        schema_version: local.schema_version.max(remote.schema_version),
        archive_id: if local.created_at <= remote.created_at {
            local.archive_id
        } else {
            remote.archive_id
        },
        created_at: local.created_at.min(remote.created_at),
        updated_at: DateTime::max(local.updated_at, remote.updated_at),
        app_version: if remote.updated_at > local.updated_at {
            remote.app_version
        } else {
            local.app_version
        },
    };
    match serde_json::to_vec_pretty(&merged) {
        Ok(bytes) => MergeOutcome::Merged {
            bytes,
            note: "manifest.json объединён".to_string(),
        },
        Err(e) => MergeOutcome::Conflict {
            reason: format!("Ошибка сериализации manifest.json: {e}"),
        },
    }
}

fn merge_markdown_bytes(local_bytes: &[u8], remote_bytes: &[u8]) -> MergeOutcome {
    let (Ok(local), Ok(remote)) = (
        std::str::from_utf8(local_bytes),
        std::str::from_utf8(remote_bytes),
    ) else {
        return MergeOutcome::Conflict {
            reason: "Markdown-файл содержит невалидный UTF-8".to_string(),
        };
    };
    if local == remote {
        return MergeOutcome::Merged {
            bytes: local_bytes.to_vec(),
            note: "Файлы идентичны".to_string(),
        };
    }
    if local.trim().is_empty() {
        return MergeOutcome::Merged {
            bytes: remote_bytes.to_vec(),
            note: "Взята непустая удалённая версия".to_string(),
        };
    }
    if remote.trim().is_empty() {
        return MergeOutcome::Merged {
            bytes: local_bytes.to_vec(),
            note: "Сохранена локальная версия".to_string(),
        };
    }
    if local.contains(remote.trim()) {
        return MergeOutcome::Merged {
            bytes: local_bytes.to_vec(),
            note: "Локальная версия уже содержит удалённые правки".to_string(),
        };
    }
    if remote.contains(local.trim()) {
        return MergeOutcome::Merged {
            bytes: remote_bytes.to_vec(),
            note: "Удалённая версия уже содержит локальные правки".to_string(),
        };
    }
    MergeOutcome::Conflict {
        reason: "Markdown-документ изменён по-разному на обоих устройствах".to_string(),
    }
}

fn merge_text_preserving_both(local: &str, remote: &str) -> String {
    let l = local.trim();
    let r = remote.trim();
    if l.is_empty() {
        return remote.to_string();
    }
    if r.is_empty() || l == r || l.contains(r) {
        return local.to_string();
    }
    if r.contains(l) {
        return remote.to_string();
    }
    format!("{}\n\n---\n\n{}", local.trim_end(), remote.trim_start())
}

fn merge_json_objects(local: &Value, remote: &Value, remote_newer: bool) -> Value {
    match (local, remote) {
        (Value::Null, v) | (v, Value::Null) => v.clone(),
        (Value::Object(lo), Value::Object(ro)) => {
            let mut out = lo.clone();
            for (k, rv) in ro {
                match out.get(k) {
                    None => {
                        out.insert(k.clone(), rv.clone());
                    }
                    Some(lv) if lv == rv => {}
                    Some(lv) => {
                        if remote_newer {
                            out.insert(k.clone(), rv.clone());
                        } else if lv.is_null() {
                            out.insert(k.clone(), rv.clone());
                        }
                    }
                }
            }
            Value::Object(out)
        }
        (lv, rv) => {
            if remote_newer {
                rv.clone()
            } else {
                lv.clone()
            }
        }
    }
}

fn union_string_arrays(a: Option<&Value>, b: Option<&Value>) -> Option<Value> {
    if a.is_none() && b.is_none() {
        return None;
    }
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for src in [a, b].into_iter().flatten() {
        if let Some(arr) = src.as_array() {
            for item in arr {
                if let Some(s) = item.as_str() {
                    if seen.insert(s.to_string()) {
                        out.push(Value::String(s.to_string()));
                    }
                }
            }
        }
    }
    Some(Value::Array(out))
}

fn opt_min(a: Option<i64>, b: Option<i64>) -> Option<i64> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (Some(x), None) | (None, Some(x)) => Some(x),
        (None, None) => None,
    }
}

fn opt_max(a: Option<i64>, b: Option<i64>) -> Option<i64> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.max(y)),
        (Some(x), None) | (None, Some(x)) => Some(x),
        (None, None) => None,
    }
}
