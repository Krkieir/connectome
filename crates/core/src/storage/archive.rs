use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::{ChatAnnotation, ChatDocument, CoreError, Manifest};

use super::write_atomic;

/// Validates that `relative_path` is a safe relative path inside `<ARCHIVE_DIR>`
/// without path traversal (`..`), root prefixes, or null bytes.
pub fn validate_relative_path(relative_path: &str) -> Result<PathBuf, CoreError> {
    if relative_path.is_empty()
        || relative_path.contains('\0')
        || relative_path.contains('\\')
    {
        return Err(CoreError::InvalidPath(relative_path.to_string()));
    }

    let path = Path::new(relative_path);
    let mut clean = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(CoreError::InvalidPath(relative_path.to_string()));
            }
        }
    }

    if clean.as_os_str().is_empty() {
        return Err(CoreError::InvalidPath(relative_path.to_string()));
    }

    Ok(clean)
}

#[derive(Debug, Clone)]
pub struct ArchiveStore {
    root: PathBuf,
}

impl ArchiveStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn ensure_layout(&self) -> Result<(), CoreError> {
        fs::create_dir_all(self.root.join("chats"))?;
        fs::create_dir_all(self.root.join("annotations"))?;
        fs::create_dir_all(self.root.join("projects"))?;
        fs::create_dir_all(self.root.join("passports"))?;
        fs::create_dir_all(self.root.join("assets/media"))?;
        fs::create_dir_all(self.root.join("assets/vendor"))?;
        fs::create_dir_all(self.root.join("widgets"))?;
        Ok(())
    }

    pub fn resolve_safe(&self, relative_path: &str) -> Result<PathBuf, CoreError> {
        let clean = validate_relative_path(relative_path)?;
        Ok(self.root.join(clean))
    }

    pub fn write_manifest(&self, manifest: &Manifest) -> Result<(), CoreError> {
        let bytes = serde_json::to_vec_pretty(manifest)?;
        write_atomic(&self.root.join("manifest.json"), &bytes)
    }

    pub fn read_chat(&self, chat_id: &str) -> Result<Option<ChatDocument>, CoreError> {
        let rel = format!("chats/{chat_id}.json");
        let path = self.resolve_safe(&rel)?;
        if !path.exists() {
            return Ok(None);
        }
        let bytes = std::fs::read(&path)?;
        let chat = serde_json::from_slice(&bytes)?;
        Ok(Some(chat))
    }

    pub fn write_chat(&self, chat: &ChatDocument) -> Result<(), CoreError> {
        let rel = format!("chats/{}.json", chat.id);
        let path = self.resolve_safe(&rel)?;
        let bytes = serde_json::to_vec_pretty(chat)?;
        write_atomic(&path, &bytes)
    }

    pub fn read_annotation(&self, chat_id: &str) -> Result<Option<ChatAnnotation>, CoreError> {
        let rel = format!("annotations/{chat_id}.json");
        let path = self.resolve_safe(&rel)?;
        if !path.exists() {
            return Ok(None);
        }
        let bytes = std::fs::read(&path)?;
        let ann = serde_json::from_slice(&bytes)?;
        Ok(Some(ann))
    }

    pub fn write_annotation(&self, ann: &ChatAnnotation) -> Result<(), CoreError> {
        let rel = format!("annotations/{}.json", ann.chat_id);
        let path = self.resolve_safe(&rel)?;
        let bytes = serde_json::to_vec_pretty(ann)?;
        write_atomic(&path, &bytes)
    }
}
