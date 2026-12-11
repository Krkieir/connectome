use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::{ChatId, NodeId};

pub const CURRENT_ANNOTATION_SCHEMA: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ManualEdge {
    pub target_chat_id: ChatId,
    pub label: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ChatAnnotation {
    pub schema_version: u32,
    pub chat_id: ChatId,
    pub custom_title: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub remote_pinned: bool,
    #[serde(default)]
    pub pinned_node_ids: Vec<NodeId>,
    #[serde(default)]
    pub notes_md: String,
    #[serde(default)]
    pub manual_links: Vec<ManualEdge>,
    pub updated_at: DateTime<Utc>,
}

impl ChatAnnotation {
    /// Effective pin state: local user pin merged with remote source pin.
    pub fn is_pinned(&self) -> bool {
        self.pinned || self.remote_pinned
    }
}
