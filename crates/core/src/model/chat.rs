use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

use crate::CoreError;

pub type ChatId = String;
pub type NodeId = String;
pub type Sha256Hex = String;

pub const CURRENT_CHAT_SCHEMA: u32 = 1;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Gemini,
    ChatGpt,
    Claude,
    DeepSeek,
    Perplexity,
    Grok,
    Antigravity,
    Connectome,
    Other,
}

impl Provider {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Gemini => "gemini",
            Self::ChatGpt => "chatgpt",
            Self::Claude => "claude",
            Self::DeepSeek => "deepseek",
            Self::Perplexity => "perplexity",
            Self::Grok => "grok",
            Self::Antigravity => "antigravity",
            Self::Connectome => "connectome",
            Self::Other => "other",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
    System,
    Tool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum WidgetKind {
    Html,
    Svg,
    Canvas,
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AttachmentRef {
    pub id: String,
    pub sha256: Sha256Hex,
    pub filename: String,
    pub mime_type: String,
    pub size_bytes: u64,
    /// Relative path inside <ARCHIVE_DIR>, e.g. "assets/media/<sha256>.png"
    pub relative_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WidgetRef {
    pub id: String,
    pub sha256: Sha256Hex,
    pub title: Option<String>,
    pub kind: WidgetKind,
    /// Relative path inside <ARCHIVE_DIR>, e.g. "widgets/<sha256>.html"
    pub relative_path: String,
    #[serde(default)]
    pub vendor_hashes: Vec<Sha256Hex>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UnknownBlock {
    pub context: String,
    pub raw: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MessageNode {
    pub id: NodeId,
    pub parent_id: Option<NodeId>,
    pub children_ids: Vec<NodeId>,
    pub role: Role,
    pub timestamp: Option<DateTime<Utc>>,
    pub thinking: Option<String>,
    pub content_md: String,
    #[serde(default)]
    pub attachments: Vec<AttachmentRef>,
    #[serde(default)]
    pub widgets: Vec<WidgetRef>,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub metadata: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ChatDocument {
    pub schema_version: u32,
    /// Composite identifier: "<provider>_<external_id>"
    pub id: ChatId,
    /// Provider-native chat identifier
    pub external_id: String,
    pub provider: Provider,
    pub title: String,
    pub model: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub source_url: Option<String>,
    /// SHA-256 over canonical chat payload excluding `content_hash` and `updated_at`
    pub content_hash: Sha256Hex,
    pub root_ids: Vec<NodeId>,
    pub active_leaf_id: Option<NodeId>,
    /// BTreeMap guarantees deterministic key ordering in JSON serialization
    pub nodes: BTreeMap<NodeId, MessageNode>,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub metadata: Value,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unknown_blocks: Vec<UnknownBlock>,
}

/// Canonical projection of `ChatDocument` excluding `content_hash` and `updated_at`.
#[derive(Serialize)]
struct CanonicalChatView<'a> {
    schema_version: u32,
    id: &'a ChatId,
    external_id: &'a str,
    provider: Provider,
    title: &'a str,
    model: &'a Option<String>,
    created_at: &'a DateTime<Utc>,
    source_url: &'a Option<String>,
    root_ids: &'a Vec<NodeId>,
    active_leaf_id: &'a Option<NodeId>,
    nodes: &'a BTreeMap<NodeId, MessageNode>,
    #[serde(skip_serializing_if = "Value::is_null")]
    metadata: &'a Value,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    unknown_blocks: &'a Vec<UnknownBlock>,
}

impl ChatDocument {
    /// Computes deterministic SHA-256 over canonical chat content without `content_hash` and `updated_at`.
    pub fn compute_content_hash(&self) -> Result<Sha256Hex, CoreError> {
        let view = CanonicalChatView {
            schema_version: self.schema_version,
            id: &self.id,
            external_id: &self.external_id,
            provider: self.provider,
            title: &self.title,
            model: &self.model,
            created_at: &self.created_at,
            source_url: &self.source_url,
            root_ids: &self.root_ids,
            active_leaf_id: &self.active_leaf_id,
            nodes: &self.nodes,
            metadata: &self.metadata,
            unknown_blocks: &self.unknown_blocks,
        };
        let canonical_json = serde_json::to_vec(&view)?;
        let digest = Sha256::digest(&canonical_json);
        Ok(hex::encode(digest))
    }

    pub fn refresh_content_hash(&mut self) -> Result<(), CoreError> {
        self.content_hash = self.compute_content_hash()?;
        Ok(())
    }

    /// Creates a new empty local chat owned by Connectome (`provider: "connectome"`).
    pub fn new_connectome(
        title: impl Into<String>,
        model: Option<String>,
    ) -> Result<Self, CoreError> {
        let now = Utc::now();
        let external_id = generate_unique_id("c");
        let id = format!("connectome_{external_id}");
        let mut doc = Self {
            schema_version: CURRENT_CHAT_SCHEMA,
            id,
            external_id,
            provider: Provider::Connectome,
            title: title.into(),
            model,
            created_at: now,
            updated_at: now,
            source_url: None,
            content_hash: String::new(),
            root_ids: Vec::new(),
            active_leaf_id: None,
            nodes: BTreeMap::new(),
            metadata: Value::Null,
            unknown_blocks: Vec::new(),
        };
        doc.refresh_content_hash()?;
        Ok(doc)
    }

    /// Appends a new message node to this chat, updating parent links, `active_leaf_id`, and `content_hash`.
    pub fn append_message(
        &mut self,
        parent_id: Option<&str>,
        role: Role,
        content_md: String,
        thinking: Option<String>,
        metadata: Value,
    ) -> Result<NodeId, CoreError> {
        let now = Utc::now();
        let node_id = generate_unique_id("n");
        let resolved_parent = parent_id
            .map(str::to_string)
            .or_else(|| self.active_leaf_id.clone());

        if let Some(pid) = &resolved_parent {
            let parent = self.nodes.get_mut(pid).ok_or_else(|| {
                CoreError::InvalidNode(format!("Parent node not found: {pid}"))
            })?;
            parent.children_ids.push(node_id.clone());
        } else {
            self.root_ids.push(node_id.clone());
        }

        let node = MessageNode {
            id: node_id.clone(),
            parent_id: resolved_parent,
            children_ids: Vec::new(),
            role,
            timestamp: Some(now),
            thinking,
            content_md,
            attachments: Vec::new(),
            widgets: Vec::new(),
            metadata,
        };
        self.nodes.insert(node_id.clone(), node);
        self.active_leaf_id = Some(node_id.clone());
        self.updated_at = now;
        self.refresh_content_hash()?;
        Ok(node_id)
    }
}

/// Generates a collision-resistant short hex ID using timestamp, atomic counter, and process ID.
fn generate_unique_id(prefix: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(1);

    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = Utc::now().timestamp_nanos_opt().unwrap_or_default();
    let pid = std::process::id();
    let mut hasher = Sha256::new();
    hasher.update(nanos.to_le_bytes());
    hasher.update(seq.to_le_bytes());
    hasher.update(pid.to_le_bytes());
    let digest = hex::encode(hasher.finalize());
    format!("{prefix}_{}", &digest[..16])
}

/// Forks an existing chat (e.g. a synced Gemini chat) up to `target_node_id` into an
/// independent `Provider::Connectome` chat so continuing the conversation never conflicts
/// with provider re-sync.
pub fn fork_chat(
    source: &ChatDocument,
    target_node_id: Option<&str>,
    new_title: Option<String>,
) -> Result<(ChatDocument, super::ManualEdge), CoreError> {
    let branch = crate::export::collect_branch_nodes(source, target_node_id);
    let now = Utc::now();
    let external_id = generate_unique_id("fork");
    let new_id = format!("connectome_{external_id}");

    let mut nodes: BTreeMap<NodeId, MessageNode> = BTreeMap::new();
    let mut root_ids = Vec::new();
    let mut active_leaf_id = None;

    for (idx, src_node) in branch.iter().enumerate() {
        let mut cloned = (*src_node).clone();
        cloned.parent_id = if idx == 0 {
            None
        } else {
            Some(branch[idx - 1].id.clone())
        };
        cloned.children_ids = if idx + 1 < branch.len() {
            vec![branch[idx + 1].id.clone()]
        } else {
            Vec::new()
        };
        if idx == 0 {
            root_ids.push(cloned.id.clone());
        }
        active_leaf_id = Some(cloned.id.clone());
        nodes.insert(cloned.id.clone(), cloned);
    }

    let fork_point_node = active_leaf_id.clone();
    let title = new_title
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| format!("{} (Fork)", source.title));

    let metadata = serde_json::json!({
        "forked_from": {
            "chat_id": source.id,
            "provider": source.provider.as_str(),
            "node_id": fork_point_node,
        }
    });

    let mut doc = ChatDocument {
        schema_version: CURRENT_CHAT_SCHEMA,
        id: new_id,
        external_id,
        provider: Provider::Connectome,
        title,
        model: source.model.clone(),
        created_at: now,
        updated_at: now,
        source_url: None,
        content_hash: String::new(),
        root_ids,
        active_leaf_id,
        nodes,
        metadata,
        unknown_blocks: Vec::new(),
    };
    doc.refresh_content_hash()?;

    let edge = super::ManualEdge {
        target_chat_id: source.id.clone(),
        label: Some("forked from".to_string()),
        created_at: now,
    };

    Ok((doc, edge))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fork_chat_copies_selected_branch_into_connectome_provider() {
        let now = Utc::now();
        let mut nodes = BTreeMap::new();
        nodes.insert(
            "n1".into(),
            MessageNode {
                id: "n1".into(),
                parent_id: None,
                children_ids: vec!["n2".into(), "n3".into()],
                role: Role::User,
                timestamp: Some(now),
                thinking: None,
                content_md: "Hello".into(),
                attachments: vec![],
                widgets: vec![],
                metadata: Value::Null,
            },
        );
        nodes.insert(
            "n2".into(),
            MessageNode {
                id: "n2".into(),
                parent_id: Some("n1".into()),
                children_ids: vec![],
                role: Role::Assistant,
                timestamp: Some(now),
                thinking: None,
                content_md: "Branch A".into(),
                attachments: vec![],
                widgets: vec![],
                metadata: Value::Null,
            },
        );
        nodes.insert(
            "n3".into(),
            MessageNode {
                id: "n3".into(),
                parent_id: Some("n1".into()),
                children_ids: vec![],
                role: Role::Assistant,
                timestamp: Some(now),
                thinking: None,
                content_md: "Branch B".into(),
                attachments: vec![],
                widgets: vec![],
                metadata: Value::Null,
            },
        );

        let mut source = ChatDocument {
            schema_version: CURRENT_CHAT_SCHEMA,
            id: "gemini_c_1".into(),
            external_id: "c_1".into(),
            provider: Provider::Gemini,
            title: "Original".into(),
            model: Some("gemini-2.5-pro".into()),
            created_at: now,
            updated_at: now,
            source_url: None,
            content_hash: String::new(),
            root_ids: vec!["n1".into()],
            active_leaf_id: Some("n3".into()),
            nodes,
            metadata: Value::Null,
            unknown_blocks: vec![],
        };
        source.refresh_content_hash().unwrap();

        let (mut forked, edge) = fork_chat(&source, Some("n2"), None).unwrap();
        assert_eq!(forked.provider, Provider::Connectome);
        assert!(forked.id.starts_with("connectome_fork_"));
        assert_eq!(forked.nodes.len(), 2);
        assert!(forked.nodes.contains_key("n1"));
        assert!(forked.nodes.contains_key("n2"));
        assert!(!forked.nodes.contains_key("n3"));
        assert_eq!(forked.nodes["n1"].children_ids, vec!["n2".to_string()]);
        assert_eq!(forked.active_leaf_id.as_deref(), Some("n2"));
        assert_eq!(edge.target_chat_id, "gemini_c_1");

        let new_id = forked
            .append_message(None, Role::User, "Follow up".into(), None, Value::Null)
            .unwrap();
        assert_eq!(forked.nodes.len(), 3);
        assert_eq!(forked.active_leaf_id.as_deref(), Some(new_id.as_str()));
    }
}
