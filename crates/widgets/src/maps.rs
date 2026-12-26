use std::path::Path;
use std::time::Duration;

use connectome_core::write_atomic;
use serde::{Deserialize, Serialize};
use tracing::debug;

const MAP_HTTP_TIMEOUT_SECS: u64 = 6;
const MAX_TILE_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MapRouteGeometry {
    /// Polyline vertices as `[lat, lng]` pairs.
    pub points: Vec<[f64; 2]>,
    pub distance_m: f64,
    pub duration_s: f64,
}

/// Validates a `(z, x, y)` slippy-map tile coordinate.
pub fn is_valid_tile_coord(z: u32, x: u32, y: u32) -> bool {
    if z > 19 {
        return false;
    }
    let limit = 1u32.checked_shl(z).unwrap_or(0);
    x < limit && y < limit
}

/// Parses `"lat,lng"` into validated coordinates.
pub fn parse_lat_lng_pair(raw: &str) -> Option<(f64, f64)> {
    let (lat_s, lng_s) = raw.trim().split_once(',')?;
    let lat: f64 = lat_s.trim().parse().ok()?;
    let lng: f64 = lng_s.trim().parse().ok()?;
    if !lat.is_finite() || !lng.is_finite() || lat.abs() > 85.0511 || lng.abs() > 180.0 {
        return None;
    }
    Some((lat, lng))
}

/// Fetches a driving route polyline from the public OSRM API (with short timeout).
/// Returns `Ok(None)` if no route was found; callers should fall back to a straight line.
pub async fn fetch_osrm_route(
    from: (f64, f64),
    to: (f64, f64),
) -> Result<Option<MapRouteGeometry>, String> {
    let url = format!(
        "https://router.project-osrm.org/route/v1/driving/{},{};{},{}?overview=full&geometries=geojson",
        from.1, from.0, to.1, to.0
    );
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(MAP_HTTP_TIMEOUT_SECS))
        .user_agent("connectome-maps/0.2")
        .build()
        .map_err(|e| e.to_string())?;

    let resp = client.get(&url).send().await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Ok(None);
    }
    let json: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    Ok(parse_osrm_geojson_response(&json))
}

/// Parses an OSRM `/route/v1/...` JSON response into `[lat, lng]` polyline points.
pub fn parse_osrm_geojson_response(json: &serde_json::Value) -> Option<MapRouteGeometry> {
    let route = json.get("routes")?.as_array()?.first()?;
    let coords = route.get("geometry")?.get("coordinates")?.as_array()?;
    let mut points = Vec::with_capacity(coords.len());
    for pair in coords {
        let arr = pair.as_array()?;
        let lng = arr.first()?.as_f64()?;
        let lat = arr.get(1)?.as_f64()?;
        if lat.is_finite() && lng.is_finite() {
            points.push([lat, lng]);
        }
    }
    if points.len() < 2 {
        return None;
    }
    let distance_m = route
        .get("distance")
        .and_then(serde_json::Value::as_f64)
        .unwrap_or(0.0);
    let duration_s = route
        .get("duration")
        .and_then(serde_json::Value::as_f64)
        .unwrap_or(0.0);
    Some(MapRouteGeometry {
        points,
        distance_m,
        duration_s,
    })
}

/// Serves an OpenStreetMap PNG tile cached strictly under `local_cache_dir/map_tiles/{z}/{x}/{y}.png`.
/// Never writes into `<ARCHIVE_DIR>`.
pub async fn fetch_and_cache_osm_tile(
    local_cache_dir: &Path,
    z: u32,
    x: u32,
    y: u32,
) -> Result<Vec<u8>, String> {
    if !is_valid_tile_coord(z, x, y) {
        return Err("Invalid tile coordinates".to_string());
    }

    let tile_path = local_cache_dir
        .join("map_tiles")
        .join(z.to_string())
        .join(x.to_string())
        .join(format!("{y}.png"));

    if tile_path.exists()
        && let Ok(bytes) = std::fs::read(&tile_path)
        && !bytes.is_empty()
    {
        return Ok(bytes);
    }

    let url = format!("https://tile.openstreetmap.org/{z}/{x}/{y}.png");
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(MAP_HTTP_TIMEOUT_SECS))
        .user_agent("Connectome/0.2 (local desktop chat archive)")
        .build()
        .map_err(|e| e.to_string())?;

    let resp = client.get(&url).send().await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("OSM tile HTTP {}", resp.status()));
    }
    let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
    if bytes.is_empty() || bytes.len() > MAX_TILE_BYTES {
        return Err("Invalid tile payload size".to_string());
    }

    if let Err(err) = write_atomic(&tile_path, &bytes) {
        debug!("Failed to cache map tile {}: {err}", tile_path.display());
    }
    Ok(bytes.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_tile_coords_and_lat_lng() {
        assert!(is_valid_tile_coord(0, 0, 0));
        assert!(is_valid_tile_coord(13, 4951, 2557));
        assert!(!is_valid_tile_coord(20, 0, 0));
        assert!(!is_valid_tile_coord(2, 4, 0));
        assert!(!is_valid_tile_coord(2, 0, 4));

        assert_eq!(parse_lat_lng_pair("55.7534, 37.6219"), Some((55.7534, 37.6219)));
        assert_eq!(parse_lat_lng_pair("91.0, 0.0"), None);
        assert_eq!(parse_lat_lng_pair("bad"), None);
    }

    #[test]
    fn parses_osrm_geojson_swapping_lng_lat_to_lat_lng() {
        let json = serde_json::json!({
            "code": "Ok",
            "routes": [{
                "distance": 13542.5,
                "duration": 1480.0,
                "geometry": {
                    "type": "LineString",
                    "coordinates": [[37.6219, 55.7534], [37.6300, 55.7900], [37.6398, 55.8230]]
                }
            }]
        });
        let route = parse_osrm_geojson_response(&json).expect("parsed route");
        assert_eq!(route.points.len(), 3);
        assert_eq!(route.points[0], [55.7534, 37.6219]);
        assert_eq!(route.points[2], [55.8230, 37.6398]);
        assert!((route.distance_m - 13542.5).abs() < 0.1);
        assert!((route.duration_s - 1480.0).abs() < 0.1);
    }
}
