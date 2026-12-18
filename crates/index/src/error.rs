use thiserror::Error;

#[derive(Debug, Error)]
pub enum IndexError {
    #[error("Core error: {0}")]
    Core(#[from] connectome_core::CoreError),

    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("File watcher error: {0}")]
    Notify(#[from] notify::Error),

    #[error("Background task join error: {0}")]
    Join(String),

    #[error("Invalid input: {0}")]
    InvalidInput(String),
}
