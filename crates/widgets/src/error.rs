use thiserror::Error;

#[derive(Debug, Error)]
pub enum WidgetError {
    #[error("Core storage error: {0}")]
    Core(#[from] connectome_core::CoreError),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("HTTP client error: {0}")]
    Http(#[from] reqwest::Error),

    #[error("HTML rewrite error: {0}")]
    HtmlRewrite(String),

    #[error("Failed to download vendor asset {url}: HTTP {status}")]
    HttpStatus { url: String, status: u16 },

    #[error("Vendor asset {url} exceeds max size ({size_bytes} > {max_bytes} bytes)")]
    AssetTooLarge {
        url: String,
        size_bytes: u64,
        max_bytes: u64,
    },

    #[error("Failed to generate session token: {0}")]
    RandomToken(String),
}
