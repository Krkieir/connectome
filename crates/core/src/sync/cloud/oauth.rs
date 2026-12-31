use std::fs;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::Utc;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{CoreError, write_atomic};

/// Pending PKCE OAuth 2.0 authorization flow persisted in local cache between start & complete.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingOAuthFlow {
    pub provider: String,
    pub client_id: String,
    #[serde(default)]
    pub client_secret: Option<String>,
    #[serde(default)]
    pub redirect_uri: Option<String>,
    pub code_verifier: String,
    pub state: String,
    pub created_at_ms: i64,
}

/// Returned to the UI when starting an OAuth 2.0 PKCE authorization flow.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OAuthStartResult {
    pub provider: String,
    pub auth_url: String,
    pub redirect_uri: Option<String>,
    pub state: String,
}

pub fn generate_pkce_pair() -> (String, String) {
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    let verifier = URL_SAFE_NO_PAD.encode(bytes);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}

pub fn generate_state() -> String {
    let mut bytes = [0u8; 18];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn url_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn form_encode(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(k, v)| format!("{}={}", url_encode(k), url_encode(v)))
        .collect::<Vec<_>>()
        .join("&")
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hex_pair = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
                if let Some(val) = hex_pair.and_then(|s| u8::from_str_radix(s, 16).ok()) {
                    out.push(val);
                    i += 3;
                } else {
                    out.push(bytes[i]);
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn parse_query_params(query: &str) -> Vec<(String, String)> {
    query
        .trim_start_matches('?')
        .split('&')
        .filter(|part| !part.is_empty())
        .map(|part| {
            if let Some((k, v)) = part.split_once('=') {
                (percent_decode(k), percent_decode(v))
            } else {
                (percent_decode(part), String::new())
            }
        })
        .collect()
}

/// Accepts either a raw OAuth authorization code or a full redirect URL containing `?code=...`.
/// Verifies `state` when present in the pasted URL/query string.
pub fn extract_code_and_verify_state(input: &str, expected_state: &str) -> Result<String, CoreError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(CoreError::Sync(
            "Paste the authorization code or redirect URL".to_string(),
        ));
    }

    let query_opt = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        let without_fragment = trimmed.split('#').next().unwrap_or(trimmed);
        without_fragment.split_once('?').map(|(_, q)| q)
    } else if trimmed.starts_with('?')
        || trimmed.contains("code=")
        || trimmed.contains("error=")
    {
        Some(trimmed.split('#').next().unwrap_or(trimmed))
    } else {
        None
    };

    if let Some(query) = query_opt {
        let params = parse_query_params(query);
        if let Some((_, err)) = params.iter().find(|(k, _)| k == "error") {
            let desc = params
                .iter()
                .find(|(k, _)| k == "error_description")
                .map(|(_, v)| v.as_str())
                .unwrap_or("");
            let msg = if desc.is_empty() {
                format!("OAuth authorization denied: {err}")
            } else {
                format!("OAuth authorization denied: {err} ({desc})")
            };
            return Err(CoreError::Sync(msg));
        }
        if let Some((_, state)) = params.iter().find(|(k, _)| k == "state")
            && !expected_state.is_empty()
            && state != expected_state
        {
            return Err(CoreError::Sync(
                "OAuth state mismatch. Restart the sign-in flow and try again.".to_string(),
            ));
        }
        if let Some((_, code)) = params.iter().find(|(k, _)| k == "code") {
            let code = code.trim();
            if !code.is_empty() {
                return Ok(code.to_string());
            }
        }
        return Err(CoreError::Sync(
            "Authorization code not found in the pasted URL".to_string(),
        ));
    }

    Ok(trimmed.to_string())
}

pub fn pending_flow_path(cache_dir: &Path, provider: &str) -> PathBuf {
    cache_dir.join(format!("oauth_pending_{provider}.json"))
}

pub fn save_pending_flow(cache_dir: &Path, flow: &PendingOAuthFlow) -> Result<(), CoreError> {
    let path = pending_flow_path(cache_dir, &flow.provider);
    let bytes = serde_json::to_vec_pretty(flow)?;
    write_atomic(&path, &bytes)
}

pub fn load_pending_flow(cache_dir: &Path, provider: &str) -> Result<PendingOAuthFlow, CoreError> {
    let path = pending_flow_path(cache_dir, provider);
    let bytes = fs::read(&path).map_err(|_| {
        CoreError::Sync(format!(
            "No pending {provider} sign-in flow. Open the authorization URL first."
        ))
    })?;
    serde_json::from_slice(&bytes)
        .map_err(|e| CoreError::Sync(format!("Invalid pending {provider} OAuth state: {e}")))
}

pub fn clear_pending_flow(cache_dir: &Path, provider: &str) {
    let path = pending_flow_path(cache_dir, provider);
    if path.exists() {
        let _ = fs::remove_file(path);
    }
}

pub fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

pub fn default_oauth_client_id(provider: &str) -> Option<String> {
    let var = match provider {
        "dropbox" => "CONNECTOME_DROPBOX_CLIENT_ID",
        "gdrive" => "CONNECTOME_GOOGLE_CLIENT_ID",
        _ => return None,
    };
    std::env::var(var)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub fn default_oauth_client_secret(provider: &str) -> Option<String> {
    let var = match provider {
        "dropbox" => "CONNECTOME_DROPBOX_CLIENT_SECRET",
        "gdrive" => "CONNECTOME_GOOGLE_CLIENT_SECRET",
        _ => return None,
    };
    std::env::var(var)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub fn resolve_client_id(provider: &str, supplied: &str) -> Result<String, CoreError> {
    let trimmed = supplied.trim();
    if !trimmed.is_empty() {
        return Ok(trimmed.to_string());
    }
    if let Some(env_id) = default_oauth_client_id(provider) {
        return Ok(env_id);
    }
    let env_name = match provider {
        "dropbox" => "CONNECTOME_DROPBOX_CLIENT_ID",
        "gdrive" => "CONNECTOME_GOOGLE_CLIENT_ID",
        _ => "OAUTH_CLIENT_ID",
    };
    Err(CoreError::Sync(format!(
        "Provide an OAuth Client ID (or set {env_name})"
    )))
}

pub fn resolve_client_secret(provider: &str, supplied: Option<&str>) -> Option<String> {
    supplied
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| default_oauth_client_secret(provider))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_challenge_matches_sha256_of_verifier() {
        let (verifier, challenge) = generate_pkce_pair();
        assert!(verifier.len() >= 43);
        let expected = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        assert_eq!(challenge, expected);
    }

    #[test]
    fn extracts_code_from_redirect_url_and_raw_string() {
        let code = extract_code_and_verify_state(
            "http://127.0.0.1:53682/callback?state=abc123&code=4%2F0AfJohX&scope=drive#frag",
            "abc123",
        )
        .expect("code");
        assert_eq!(code, "4/0AfJohX");

        assert_eq!(
            extract_code_and_verify_state("  raw-code-xyz  ", "abc123").expect("raw"),
            "raw-code-xyz"
        );
    }

    #[test]
    fn rejects_mismatched_state_and_oauth_error() {
        let err = extract_code_and_verify_state(
            "http://127.0.0.1:53682/callback?state=wrong&code=ok",
            "expected",
        )
        .expect_err("state mismatch");
        assert!(err.to_string().contains("state mismatch"));

        let err2 = extract_code_and_verify_state(
            "http://127.0.0.1:53682/callback?error=access_denied&error_description=User+cancelled",
            "expected",
        )
        .expect_err("oauth error");
        assert!(err2.to_string().contains("access_denied"));
    }
}
