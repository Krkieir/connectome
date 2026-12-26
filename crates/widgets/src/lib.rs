//! Vendor Harvester, HTML rewriter, and isolated Axum widget server.
//!
//! Security model:
//! - Always runs on a separate HTTP origin (dedicated port on `127.0.0.1:0` in desktop
//!   and dedicated port in `crates/server`).
//! - The UI renders widgets inside `<iframe sandbox="allow-scripts allow-same-origin">`
//!   with `Content-Security-Policy: default-src 'self' 'unsafe-inline' 'unsafe-eval' data: blob:; connect-src 'none'; ...`.
//!   `allow-same-origin` is required so `'self'` resolves to the isolated widget server
//!   origin (allowing `/<token>/vendor/...` loads) rather than an opaque `null` origin, while
//!   `connect-src 'none'` and the separate port isolate it from both the network and the app API.

pub mod error;
pub mod harvester;
pub mod maps;
pub mod rewriter;
pub mod server;

pub use error::WidgetError;
pub use harvester::{
    DEFAULT_MAX_ASSET_BYTES, DEFAULT_TIMEOUT_SECS, HarvesterConfig, VendorHarvester,
};
pub use maps::{
    MapRouteGeometry, fetch_and_cache_osm_tile, fetch_osrm_route, is_valid_tile_coord,
    parse_lat_lng_pair, parse_osrm_geojson_response,
};
pub use rewriter::{
    collect_external_urls, is_external_vendor_url, normalize_fetch_url, rewrite_widget_html,
};
pub use server::{WIDGET_CSP, WidgetServer, WidgetServerHandle};
