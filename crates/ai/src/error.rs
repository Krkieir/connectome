use thiserror::Error;

#[derive(Debug, Error)]
pub enum AiError {
    #[error("HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),

    #[error("JSON serialization/deserialization failed: {0}")]
    Json(#[from] serde_json::Error),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("AI configuration error: {0}")]
    Config(String),

    #[error("{0}")]
    Agent(String),

    #[error("LLM provider error ({status}): {message}")]
    Provider { status: u16, message: String },

    #[error("Core error: {0}")]
    Core(#[from] connectome_core::CoreError),

    #[error("Index error: {0}")]
    Index(#[from] connectome_index::IndexError),
}
