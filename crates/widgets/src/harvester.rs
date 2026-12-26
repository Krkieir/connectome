use std::collections::{HashMap, HashSet};
use std::time::Duration;

use connectome_core::{ArchiveStore, ChatDocument, WidgetKind, WidgetRef, write_atomic};
use reqwest::header::CONTENT_TYPE;
use sha2::{Digest, Sha256};
use tracing::warn;

use crate::WidgetError;
use crate::rewriter::{collect_external_urls, normalize_fetch_url, rewrite_widget_html};

pub const DEFAULT_MAX_ASSET_BYTES: u64 = 15 * 1024 * 1024;
pub const DEFAULT_TIMEOUT_SECS: u64 = 30;

#[derive(Debug, Clone)]
pub struct HarvesterConfig {
    pub timeout: Duration,
    pub max_asset_bytes: u64,
}

impl Default for HarvesterConfig {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(DEFAULT_TIMEOUT_SECS),
            max_asset_bytes: DEFAULT_MAX_ASSET_BYTES,
        }
    }
}

#[derive(Debug, Clone)]
pub struct VendorHarvester {
    client: reqwest::Client,
    config: HarvesterConfig,
}

impl VendorHarvester {
    pub fn new(config: HarvesterConfig) -> Result<Self, WidgetError> {
        let client = reqwest::Client::builder()
            .timeout(config.timeout)
            .user_agent("connectome-vendor-harvester/0.1")
            .build()?;
        Ok(Self { client, config })
    }

    pub fn with_defaults() -> Result<Self, WidgetError> {
        Self::new(HarvesterConfig::default())
    }

    /// Harvests external CDN dependencies from `html`, deduplicates them into
    /// `<ARCHIVE_DIR>/assets/vendor/<sha256>.<ext>`, rewrites HTML links to
    /// `../vendor/<sha256>.<ext>`, and atomically writes `widgets/<widget_sha256>.html`.
    pub async fn harvest_and_save(
        &self,
        store: &ArchiveStore,
        html: &str,
        widget_id: &str,
        title: Option<String>,
        kind: WidgetKind,
    ) -> Result<WidgetRef, WidgetError> {
        let external_urls = collect_external_urls(html)?;
        let mut url_to_local = HashMap::with_capacity(external_urls.len());
        let mut vendor_hashes = Vec::new();
        let mut seen_hashes = HashSet::new();

        for raw_url in external_urls {
            let fetch_url = normalize_fetch_url(&raw_url);
            let (sha256, ext) = self.download_and_store_asset(store, &fetch_url).await?;

            url_to_local.insert(raw_url, format!("../vendor/{sha256}.{ext}"));
            if seen_hashes.insert(sha256.clone()) {
                vendor_hashes.push(sha256);
            }
        }

        let rewritten_html = rewrite_widget_html(html, &url_to_local)?;
        let widget_sha256 = sha256_hex(rewritten_html.as_bytes());
        let widget_rel = format!("widgets/{widget_sha256}.html");
        let widget_path = store.resolve_safe(&widget_rel)?;

        if !widget_path.exists() {
            write_atomic(&widget_path, rewritten_html.as_bytes())?;
        }

        Ok(WidgetRef {
            id: widget_id.to_string(),
            sha256: widget_sha256,
            title,
            kind,
            relative_path: widget_rel,
            vendor_hashes,
        })
    }

    /// Best-effort variant used during sync/backfill: skips individual failing secondary
    /// CDN assets (e.g. fonts) while still caching and rewriting reachable ones (e.g. Tailwind).
    async fn harvest_and_save_best_effort(
        &self,
        store: &ArchiveStore,
        html: &str,
        widget_id: &str,
        title: Option<String>,
        kind: WidgetKind,
    ) -> Result<WidgetRef, WidgetError> {
        let external_urls = collect_external_urls(html)?;
        let mut url_to_local = HashMap::with_capacity(external_urls.len());
        let mut vendor_hashes = Vec::new();
        let mut seen_hashes = HashSet::new();

        for raw_url in external_urls {
            let fetch_url = normalize_fetch_url(&raw_url);
            match self.download_and_store_asset(store, &fetch_url).await {
                Ok((sha256, ext)) => {
                    url_to_local.insert(raw_url, format!("../vendor/{sha256}.{ext}"));
                    if seen_hashes.insert(sha256.clone()) {
                        vendor_hashes.push(sha256);
                    }
                }
                Err(err) => {
                    warn!(url = %fetch_url, "Skipping widget vendor asset: {err}");
                }
            }
        }

        let rewritten_html = rewrite_widget_html(html, &url_to_local)?;
        let widget_sha256 = sha256_hex(rewritten_html.as_bytes());
        let widget_rel = format!("widgets/{widget_sha256}.html");
        let widget_path = store.resolve_safe(&widget_rel)?;

        if !widget_path.exists() {
            write_atomic(&widget_path, rewritten_html.as_bytes())?;
        }

        Ok(WidgetRef {
            id: widget_id.to_string(),
            sha256: widget_sha256,
            title,
            kind,
            relative_path: widget_rel,
            vendor_hashes,
        })
    }

    /// Harvests external CDN dependencies for every saved widget in `doc` that still
    /// references external URLs. Keeps `widget.id` intact so `immersive_cards` remain linked.
    /// Returns the number of widgets whose HTML or `vendor_hashes` were updated.
    pub async fn harvest_chat_widgets(
        &self,
        store: &ArchiveStore,
        doc: &mut ChatDocument,
    ) -> usize {
        let mut updated = 0usize;
        for node in doc.nodes.values_mut() {
            for w in &mut node.widgets {
                if w.relative_path.is_empty() {
                    continue;
                }
                let Ok(path) = store.resolve_safe(&w.relative_path) else {
                    continue;
                };
                let Ok(html) = std::fs::read_to_string(&path) else {
                    continue;
                };
                let Ok(ext_urls) = collect_external_urls(&html) else {
                    continue;
                };
                if ext_urls.is_empty() {
                    continue;
                }
                match self
                    .harvest_and_save_best_effort(store, &html, &w.id, w.title.clone(), w.kind)
                    .await
                {
                    Ok(new_ref) => {
                        if new_ref.sha256 != w.sha256 || new_ref.vendor_hashes != w.vendor_hashes {
                            *w = new_ref;
                            updated += 1;
                        }
                    }
                    Err(err) => {
                        warn!(widget_id = %w.id, "Failed to harvest widget vendors: {err}");
                    }
                }
            }
        }
        updated
    }

    async fn download_and_store_asset(
        &self,
        store: &ArchiveStore,
        url: &str,
    ) -> Result<(String, String), WidgetError> {
        let resp = self.client.get(url).send().await?;
        let status = resp.status();
        if !status.is_success() {
            return Err(WidgetError::HttpStatus {
                url: url.to_string(),
                status: status.as_u16(),
            });
        }

        if let Some(len) = resp.content_length()
            && len > self.config.max_asset_bytes
        {
            return Err(WidgetError::AssetTooLarge {
                url: url.to_string(),
                size_bytes: len,
                max_bytes: self.config.max_asset_bytes,
            });
        }

        let content_type = resp
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(ToString::to_string);

        let bytes = resp.bytes().await?;
        let size_bytes = bytes.len() as u64;
        if size_bytes > self.config.max_asset_bytes {
            return Err(WidgetError::AssetTooLarge {
                url: url.to_string(),
                size_bytes,
                max_bytes: self.config.max_asset_bytes,
            });
        }

        let sha256 = sha256_hex(&bytes);
        let ext = infer_vendor_extension(url, content_type.as_deref());
        let rel = format!("assets/vendor/{sha256}.{ext}");
        let dest = store.resolve_safe(&rel)?;

        if !dest.exists() {
            write_atomic(&dest, &bytes)?;
        }

        Ok((sha256, ext))
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    hex::encode(digest)
}

fn infer_vendor_extension(url: &str, content_type: Option<&str>) -> String {
    let without_query = url.split(['?', '#']).next().unwrap_or(url);
    if let Some(ext) = without_query
        .rsplit('/')
        .next()
        .and_then(|seg| seg.rsplit_once('.'))
        .map(|(_, ext)| ext.to_ascii_lowercase())
        && is_allowed_vendor_ext(&ext)
    {
        return ext;
    }

    if let Some(ct) = content_type {
        let mime = ct.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
        let mapped = match mime.as_str() {
            "application/javascript" | "text/javascript" | "application/x-javascript" => Some("js"),
            "text/css" => Some("css"),
            "image/svg+xml" => Some("svg"),
            "image/png" => Some("png"),
            "image/jpeg" => Some("jpg"),
            "image/webp" => Some("webp"),
            "font/woff2" => Some("woff2"),
            "font/woff" => Some("woff"),
            "font/ttf" => Some("ttf"),
            "font/otf" => Some("otf"),
            "application/json" => Some("json"),
            "application/wasm" => Some("wasm"),
            _ => None,
        };
        if let Some(ext) = mapped {
            return ext.to_string();
        }
    }

    "js".to_string()
}

pub(crate) fn is_allowed_vendor_ext(ext: &str) -> bool {
    matches!(
        ext,
        "js" | "mjs"
            | "css"
            | "svg"
            | "png"
            | "jpg"
            | "jpeg"
            | "webp"
            | "woff"
            | "woff2"
            | "ttf"
            | "otf"
            | "json"
            | "wasm"
            | "map"
    )
}
