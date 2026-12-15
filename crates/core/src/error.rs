use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("Invalid relative path (path traversal rejected): {0}")]
    InvalidPath(String),

    #[error("Invalid node reference: {0}")]
    InvalidNode(String),

    #[error("Unsupported schema version {found} for {entity} (max supported: {max_supported})")]
    UnsupportedSchemaVersion {
        entity: &'static str,
        found: u32,
        max_supported: u32,
    },

    #[error("HTTP error: {0}")]
    Http(#[from] reqwest::Error),

    #[error("Auth error: {0}")]
    Auth(String),

    #[error("Sync error: {0}")]
    Sync(String),
}
