use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::{DateTime, SecondsFormat};
use reqwest::Method;
use reqwest::header::HeaderValue;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::Mutex;

use crate::{CoreError, write_atomic};

use super::oauth::{
    OAuthStartResult, PendingOAuthFlow, clear_pending_flow, extract_code_and_verify_state,
    form_encode, generate_pkce_pair, generate_state, load_pending_flow, now_ms, resolve_client_id,
    resolve_client_secret, save_pending_flow, url_encode,
};
use super::{
    BoxFuture, CloudService, CloudStorage, RemoteFile, RemoteFileRef, RemoteFolder, RemoteListing,
    UploadedFile,
};

const DROPBOX_SESSION_FILE: &str = "dropbox_session.json";
pub const DROPBOX_ROOT_ID: &str = "/";

const DROPBOX_AUTH_URL: &str = "https://www.dropbox.com/oauth2/authorize";
const DROPBOX_TOKEN_URL: &str = "https://api.dropboxapi.com/oauth2/token";
const DROPBOX_API_BASE: &str = "https://api.dropboxapi.com/2";
const DROPBOX_CONTENT_BASE: &str = "https://content.dropboxapi.com/2";

const CONTENT_HASH_BLOCK_SIZE: usize = 4 * 1024 * 1024;
const SINGLE_UPLOAD_LIMIT: usize = 100 * 1024 * 1024;
const UPLOAD_CHUNK_SIZE: usize = 8 * 1024 * 1024;
const EXPIRY_MARGIN_MS: i64 = 60_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DropboxSession {
    pub client_id: String,
    #[serde(default)]
    pub client_secret: Option<String>,
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub expires_at_ms: i64,
    #[serde(default)]
    pub account_email: Option<String>,
    #[serde(default)]
    pub account_name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_in: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct AccountResponse {
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    name: Option<AccountName>,
}

#[derive(Debug, Deserialize)]
struct AccountName {
    #[serde(default)]
    display_name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ListFolderResponse {
    entries: Vec<DropboxEntry>,
    cursor: String,
    has_more: bool,
}

#[derive(Debug, Deserialize)]
struct DropboxEntry {
    #[serde(rename = ".tag", default)]
    tag: String,
    name: String,
    #[serde(default)]
    path_display: Option<String>,
    #[serde(default)]
    path_lower: Option<String>,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    server_modified: Option<String>,
    #[serde(default)]
    content_hash: Option<String>,
}

#[derive(Debug, Deserialize)]
struct UploadSessionStartResponse {
    session_id: String,
}

#[derive(Debug, Clone)]
pub struct DropboxEndpoints {
    pub token_url: String,
    pub api_base: String,
    pub content_base: String,
}

impl Default for DropboxEndpoints {
    fn default() -> Self {
        Self {
            token_url: DROPBOX_TOKEN_URL.to_string(),
            api_base: DROPBOX_API_BASE.to_string(),
            content_base: DROPBOX_CONTENT_BASE.to_string(),
        }
    }
}

fn normalize_dropbox_path(raw: &str) -> String {
    let trimmed = raw.trim().replace('\\', "/");
    if trimmed.is_empty() || trimmed == "/" {
        return DROPBOX_ROOT_ID.to_string();
    }
    let clean = trimmed.trim_matches('/');
    if clean.is_empty() {
        DROPBOX_ROOT_ID.to_string()
    } else {
        format!("/{clean}")
    }
}

fn dropbox_list_api_path(raw: &str) -> String {
    let norm = normalize_dropbox_path(raw);
    if norm == DROPBOX_ROOT_ID {
        String::new()
    } else {
        norm
    }
}

fn join_dropbox_path(parent: &str, name: &str) -> String {
    let p = normalize_dropbox_path(parent);
    let clean_name = name.trim().trim_matches('/');
    if p == DROPBOX_ROOT_ID {
        format!("/{clean_name}")
    } else {
        format!("{p}/{clean_name}")
    }
}

fn parse_rfc3339_ms(raw: Option<&str>) -> i64 {
    raw.and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|dt| dt.timestamp_millis())
        .unwrap_or(0)
}

fn format_dropbox_client_modified(ms: i64) -> Option<String> {
    if ms <= 0 {
        return None;
    }
    let dt = DateTime::from_timestamp_millis(ms)?;
    Some(dt.to_rfc3339_opts(SecondsFormat::Secs, true))
}

/// Dropbox requires `Dropbox-API-Arg` header JSON to be ASCII-only with non-ASCII escaped as `\uXXXX`.
fn escape_dropbox_api_arg(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for ch in json.chars() {
        let code = ch as u32;
        if code <= 0x7F {
            out.push(ch);
        } else if code <= 0xFFFF {
            out.push_str(&format!("\\u{code:04x}"));
        } else {
            let mut buf = [0u16; 2];
            for unit in ch.encode_utf16(&mut buf) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    out
}

fn api_arg_header(value: &serde_json::Value) -> Result<HeaderValue, CoreError> {
    let raw = serde_json::to_string(value)?;
    let escaped = escape_dropbox_api_arg(&raw);
    HeaderValue::from_str(&escaped)
        .map_err(|e| CoreError::Sync(format!("Invalid Dropbox-API-Arg header: {e}")))
}

fn session_path(cache_dir: &Path) -> PathBuf {
    cache_dir.join(DROPBOX_SESSION_FILE)
}

fn load_session(cache_dir: &Path) -> Option<DropboxSession> {
    let bytes = fs::read(session_path(cache_dir)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn save_session(cache_dir: &Path, session: &DropboxSession) -> Result<(), CoreError> {
    let bytes = serde_json::to_vec_pretty(session)?;
    write_atomic(&session_path(cache_dir), &bytes)
}

fn clear_session(cache_dir: &Path) -> Result<(), CoreError> {
    let path = session_path(cache_dir);
    if path.exists() {
        fs::remove_file(path)?;
    }
    clear_pending_flow(cache_dir, "dropbox");
    Ok(())
}

fn compute_dropbox_content_hash(path: &Path) -> Result<String, CoreError> {
    let mut f = fs::File::open(path)?;
    let mut overall = Sha256::new();
    let mut buf = vec![0u8; CONTENT_HASH_BLOCK_SIZE];
    loop {
        let mut filled = 0;
        while filled < buf.len() {
            let n = f.read(&mut buf[filled..])?;
            if n == 0 {
                break;
            }
            filled += n;
        }
        if filled == 0 {
            break;
        }
        let block_hash = Sha256::digest(&buf[..filled]);
        overall.update(block_hash);
    }
    Ok(hex::encode(overall.finalize()))
}

fn is_dropbox_error_tag(body: &str, expected: &str) -> bool {
    body.contains(expected)
}

pub struct DropboxStorage {
    http: reqwest::Client,
    session: Arc<Mutex<DropboxSession>>,
    cache_dir: Option<PathBuf>,
    endpoints: DropboxEndpoints,
}

impl DropboxStorage {
    pub fn new(session: DropboxSession, cache_dir: PathBuf) -> Result<Self, CoreError> {
        Self::with_endpoints(session, Some(cache_dir), DropboxEndpoints::default())
    }

    pub fn with_endpoints(
        session: DropboxSession,
        cache_dir: Option<PathBuf>,
        endpoints: DropboxEndpoints,
    ) -> Result<Self, CoreError> {
        let http = reqwest::Client::builder()
            .user_agent("Connectome/0.3")
            .build()
            .map_err(|e| CoreError::Sync(format!("Failed to build Dropbox HTTP client: {e}")))?;
        Ok(Self {
            http,
            session: Arc::new(Mutex::new(session)),
            cache_dir,
            endpoints,
        })
    }

    async fn get_access_token(&self) -> Result<String, CoreError> {
        let (needs_refresh, access_token) = {
            let s = self.session.lock().await;
            let expired = s.expires_at_ms > 0 && now_ms() + EXPIRY_MARGIN_MS >= s.expires_at_ms;
            (expired && s.refresh_token.is_some(), s.access_token.clone())
        };
        if needs_refresh {
            return self.refresh_access_token().await;
        }
        Ok(access_token)
    }

    async fn refresh_access_token(&self) -> Result<String, CoreError> {
        let (client_id, client_secret, refresh_token) = {
            let s = self.session.lock().await;
            let rt = s.refresh_token.clone().ok_or_else(|| {
                CoreError::Sync("Dropbox session expired and no refresh token is stored".to_string())
            })?;
            (s.client_id.clone(), s.client_secret.clone(), rt)
        };

        let mut form: Vec<(&str, &str)> = vec![
            ("grant_type", "refresh_token"),
            ("refresh_token", &refresh_token),
            ("client_id", &client_id),
        ];
        if let Some(ref secret) = client_secret {
            form.push(("client_secret", secret));
        }

        let resp = self
            .http
            .post(&self.endpoints.token_url)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(form_encode(&form))
            .send()
            .await
            .map_err(|e| CoreError::Sync(format!("Dropbox token refresh failed: {e}")))?;

        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| CoreError::Sync(format!("Dropbox token refresh read failed: {e}")))?;
        if !status.is_success() {
            return Err(CoreError::Sync(format!(
                "Dropbox token refresh returned HTTP {}: {text}",
                status.as_u16()
            )));
        }

        let parsed: TokenResponse = serde_json::from_str(&text)
            .map_err(|e| CoreError::Sync(format!("Invalid Dropbox refresh response: {e}")))?;

        let new_expires = parsed
            .expires_in
            .map(|secs| now_ms() + secs.saturating_mul(1000))
            .unwrap_or(0);

        let updated = {
            let mut s = self.session.lock().await;
            s.access_token = parsed.access_token.clone();
            if parsed.refresh_token.is_some() {
                s.refresh_token = parsed.refresh_token;
            }
            s.expires_at_ms = new_expires;
            s.clone()
        };

        if let Some(ref dir) = self.cache_dir {
            let _ = save_session(dir, &updated);
        }

        Ok(updated.access_token)
    }

    async fn rpc_post_json(
        &self,
        path: &str,
        body: &serde_json::Value,
    ) -> Result<(reqwest::StatusCode, String), CoreError> {
        let url = format!("{}/{path}", self.endpoints.api_base.trim_end_matches('/'));
        for attempt in 0..2 {
            let token = if attempt == 0 {
                self.get_access_token().await?
            } else {
                self.refresh_access_token().await?
            };
            let resp = self
                .http
                .post(&url)
                .bearer_auth(&token)
                .json(body)
                .send()
                .await
                .map_err(|e| CoreError::Sync(format!("Dropbox {path} request failed: {e}")))?;
            let status = resp.status();
            let text = resp
                .text()
                .await
                .map_err(|e| CoreError::Sync(format!("Dropbox {path} read failed: {e}")))?;
            if status.as_u16() == 401 && attempt == 0 && self.session.lock().await.refresh_token.is_some() {
                continue;
            }
            return Ok((status, text));
        }
        Err(CoreError::Sync(format!("Dropbox {path} failed after token refresh")))
    }

    async fn content_post_bytes(
        &self,
        path: &str,
        arg: &serde_json::Value,
        bytes: Vec<u8>,
    ) -> Result<(reqwest::StatusCode, Vec<u8>), CoreError> {
        let url = format!("{}/{path}", self.endpoints.content_base.trim_end_matches('/'));
        let header_val = api_arg_header(arg)?;
        for attempt in 0..2 {
            let token = if attempt == 0 {
                self.get_access_token().await?
            } else {
                self.refresh_access_token().await?
            };
            let resp = self
                .http
                .post(&url)
                .bearer_auth(&token)
                .header("Dropbox-API-Arg", header_val.clone())
                .header("Content-Type", "application/octet-stream")
                .body(bytes.clone())
                .send()
                .await
                .map_err(|e| CoreError::Sync(format!("Dropbox {path} request failed: {e}")))?;
            let status = resp.status();
            let body = resp
                .bytes()
                .await
                .map_err(|e| CoreError::Sync(format!("Dropbox {path} body failed: {e}")))?;
            if status.as_u16() == 401 && attempt == 0 && self.session.lock().await.refresh_token.is_some() {
                continue;
            }
            return Ok((status, body.to_vec()));
        }
        Err(CoreError::Sync(format!("Dropbox {path} failed after token refresh")))
    }

    async fn fetch_account(&self) -> Result<(Option<String>, Option<String>), CoreError> {
        let url = format!("{}/users/get_current_account", self.endpoints.api_base.trim_end_matches('/'));
        let token = self.get_access_token().await?;
        let resp = self
            .http
            .request(Method::POST, &url)
            .bearer_auth(&token)
            .send()
            .await
            .map_err(|e| CoreError::Sync(format!("Dropbox account lookup failed: {e}")))?;
        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| CoreError::Sync(format!("Dropbox account read failed: {e}")))?;
        if !status.is_success() {
            return Err(CoreError::Sync(format!(
                "Dropbox get_current_account returned HTTP {}: {text}",
                status.as_u16()
            )));
        }
        let info: AccountResponse = serde_json::from_str(&text)
            .map_err(|e| CoreError::Sync(format!("Invalid Dropbox account JSON: {e}")))?;
        Ok((info.email, info.name.and_then(|n| n.display_name)))
    }

    async fn upload_large_file(
        &self,
        target_path: &str,
        bytes: &[u8],
        last_modified_ms: i64,
    ) -> Result<UploadedFile, CoreError> {
        let first_end = UPLOAD_CHUNK_SIZE.min(bytes.len());
        let start_arg = serde_json::json!({ "close": false });
        let (status, resp_bytes) = self
            .content_post_bytes(
                "files/upload_session/start",
                &start_arg,
                bytes[..first_end].to_vec(),
            )
            .await?;
        if !status.is_success() {
            return Err(CoreError::Sync(format!(
                "Dropbox upload_session/start returned HTTP {}: {}",
                status.as_u16(),
                String::from_utf8_lossy(&resp_bytes)
            )));
        }
        let started: UploadSessionStartResponse = serde_json::from_slice(&resp_bytes)
            .map_err(|e| CoreError::Sync(format!("Invalid upload_session/start JSON: {e}")))?;

        let mut offset = first_end;
        while offset + UPLOAD_CHUNK_SIZE < bytes.len() {
            let next_end = offset + UPLOAD_CHUNK_SIZE;
            let append_arg = serde_json::json!({
                "cursor": {
                    "session_id": started.session_id,
                    "offset": offset as u64,
                },
                "close": false,
            });
            let (st, rb) = self
                .content_post_bytes(
                    "files/upload_session/append_v2",
                    &append_arg,
                    bytes[offset..next_end].to_vec(),
                )
                .await?;
            if !st.is_success() {
                return Err(CoreError::Sync(format!(
                    "Dropbox upload_session/append_v2 returned HTTP {}: {}",
                    st.as_u16(),
                    String::from_utf8_lossy(&rb)
                )));
            }
            offset = next_end;
        }

        let mut commit = serde_json::json!({
            "path": target_path,
            "mode": "overwrite",
            "autorename": false,
            "mute": true,
        });
        if let Some(cm) = format_dropbox_client_modified(last_modified_ms) {
            commit["client_modified"] = serde_json::Value::String(cm);
        }
        let finish_arg = serde_json::json!({
            "cursor": {
                "session_id": started.session_id,
                "offset": offset as u64,
            },
            "commit": commit,
        });
        let (st, rb) = self
            .content_post_bytes(
                "files/upload_session/finish",
                &finish_arg,
                bytes[offset..].to_vec(),
            )
            .await?;
        if !st.is_success() {
            return Err(CoreError::Sync(format!(
                "Dropbox upload_session/finish returned HTTP {}: {}",
                st.as_u16(),
                String::from_utf8_lossy(&rb)
            )));
        }
        let entry: DropboxEntry = serde_json::from_slice(&rb)
            .map_err(|e| CoreError::Sync(format!("Invalid upload_session/finish JSON: {e}")))?;
        let id = entry
            .path_display
            .as_deref()
            .map(normalize_dropbox_path)
            .unwrap_or_else(|| target_path.to_string());
        let modified = parse_rfc3339_ms(entry.server_modified.as_deref());
        Ok(UploadedFile {
            id,
            last_modified_ms: if modified > 0 { modified } else { last_modified_ms },
        })
    }
}

impl CloudStorage for DropboxStorage {
    fn list<'a>(&'a self, folder_id: &'a str) -> BoxFuture<'a, Result<RemoteListing, CoreError>> {
        Box::pin(async move {
            let api_path = dropbox_list_api_path(folder_id);
            let mut out = RemoteListing::default();

            let (mut status, mut text) = self
                .rpc_post_json(
                    "files/list_folder",
                    &serde_json::json!({
                        "path": api_path,
                        "recursive": false,
                        "include_deleted": false,
                        "limit": 2000,
                    }),
                )
                .await?;

            loop {
                if !status.is_success() {
                    return Err(CoreError::Sync(format!(
                        "Dropbox list_folder returned HTTP {}: {text}",
                        status.as_u16()
                    )));
                }
                let page: ListFolderResponse = serde_json::from_str(&text)
                    .map_err(|e| CoreError::Sync(format!("Invalid Dropbox list_folder JSON: {e}")))?;

                for entry in page.entries {
                    let entry_path = entry
                        .path_display
                        .as_deref()
                        .or(entry.path_lower.as_deref())
                        .map(normalize_dropbox_path)
                        .or(entry.id.clone())
                        .unwrap_or_else(|| join_dropbox_path(folder_id, &entry.name));

                    match entry.tag.as_str() {
                        "folder" => {
                            out.folders.push(RemoteFolder {
                                id: entry_path,
                                name: entry.name,
                            });
                        }
                        "file" => {
                            out.files.push(RemoteFile {
                                id: entry_path.clone(),
                                name: entry.name,
                                size: entry.size,
                                last_modified_ms: parse_rfc3339_ms(entry.server_modified.as_deref()),
                                hash: entry.content_hash.map(|h| h.to_ascii_lowercase()),
                                file_ref: RemoteFileRef::Opaque { id: entry_path },
                            });
                        }
                        _ => {}
                    }
                }

                if !page.has_more {
                    break;
                }
                let next = self
                    .rpc_post_json(
                        "files/list_folder/continue",
                        &serde_json::json!({ "cursor": page.cursor }),
                    )
                    .await?;
                status = next.0;
                text = next.1;
            }

            Ok(out)
        })
    }

    fn create_folder<'a>(
        &'a self,
        parent_id: &'a str,
        name: &'a str,
    ) -> BoxFuture<'a, Result<String, CoreError>> {
        Box::pin(async move {
            let target = join_dropbox_path(parent_id, name);
            let (status, text) = self
                .rpc_post_json(
                    "files/create_folder_v2",
                    &serde_json::json!({
                        "path": target,
                        "autorename": false,
                    }),
                )
                .await?;
            if status.is_success() {
                let parsed: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
                let returned = parsed
                    .get("metadata")
                    .and_then(|m| m.get("path_display"))
                    .and_then(|v| v.as_str())
                    .map(normalize_dropbox_path)
                    .unwrap_or(target);
                return Ok(returned);
            }
            if status.as_u16() == 409 && is_dropbox_error_tag(&text, "folder") {
                return Ok(target);
            }
            Err(CoreError::Sync(format!(
                "Dropbox create_folder_v2 returned HTTP {} for {target}: {text}",
                status.as_u16()
            )))
        })
    }

    fn ensure_folder_path<'a>(
        &'a self,
        parent_id: &'a str,
        segments: &'a [String],
    ) -> BoxFuture<'a, Result<String, CoreError>> {
        Box::pin(async move {
            let mut current = normalize_dropbox_path(parent_id);
            for seg in segments {
                let clean = seg.trim_matches('/');
                if clean.is_empty() {
                    continue;
                }
                current = self.create_folder(&current, clean).await?;
            }
            Ok(current)
        })
    }

    fn upload_file<'a>(
        &'a self,
        parent_id: &'a str,
        name: &'a str,
        local_path: &'a Path,
        last_modified_ms: i64,
    ) -> BoxFuture<'a, Result<UploadedFile, CoreError>> {
        Box::pin(async move {
            let bytes = fs::read(local_path)?;
            let target = join_dropbox_path(parent_id, name);
            if bytes.len() > SINGLE_UPLOAD_LIMIT {
                return self.upload_large_file(&target, &bytes, last_modified_ms).await;
            }
            let mut arg = serde_json::json!({
                "path": target,
                "mode": "overwrite",
                "autorename": false,
                "mute": true,
            });
            if let Some(cm) = format_dropbox_client_modified(last_modified_ms) {
                arg["client_modified"] = serde_json::Value::String(cm);
            }
            let (status, resp_bytes) = self.content_post_bytes("files/upload", &arg, bytes).await?;
            if !status.is_success() {
                return Err(CoreError::Sync(format!(
                    "Dropbox files/upload returned HTTP {} for {target}: {}",
                    status.as_u16(),
                    String::from_utf8_lossy(&resp_bytes)
                )));
            }
            let entry: DropboxEntry = serde_json::from_slice(&resp_bytes)
                .map_err(|e| CoreError::Sync(format!("Invalid Dropbox upload JSON: {e}")))?;
            let id = entry
                .path_display
                .as_deref()
                .map(normalize_dropbox_path)
                .unwrap_or(target);
            let modified = parse_rfc3339_ms(entry.server_modified.as_deref());
            Ok(UploadedFile {
                id,
                last_modified_ms: if modified > 0 { modified } else { last_modified_ms },
            })
        })
    }

    fn download_file<'a>(
        &'a self,
        file: &'a RemoteFile,
        dest_path: &'a Path,
    ) -> BoxFuture<'a, Result<(), CoreError>> {
        Box::pin(async move {
            let path = match &file.file_ref {
                RemoteFileRef::Opaque { id } => id.as_str(),
                _ => file.id.as_str(),
            };
            let arg = serde_json::json!({ "path": path });
            let (status, bytes) = self
                .content_post_bytes("files/download", &arg, Vec::new())
                .await?;
            if !status.is_success() {
                return Err(CoreError::Sync(format!(
                    "Dropbox files/download returned HTTP {} for {path}: {}",
                    status.as_u16(),
                    String::from_utf8_lossy(&bytes)
                )));
            }
            write_atomic(dest_path, &bytes)
        })
    }

    fn trash_file<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<(), CoreError>> {
        Box::pin(async move {
            let (status, text) = self
                .rpc_post_json("files/delete_v2", &serde_json::json!({ "path": id }))
                .await?;
            if status.is_success()
                || (status.as_u16() == 409 && is_dropbox_error_tag(&text, "not_found"))
            {
                Ok(())
            } else {
                Err(CoreError::Sync(format!(
                    "Dropbox delete_v2 returned HTTP {} for {id}: {text}",
                    status.as_u16()
                )))
            }
        })
    }

    fn trash_folder<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<(), CoreError>> {
        self.trash_file(id)
    }

    fn hash_file(&self, path: &Path) -> Result<String, CoreError> {
        compute_dropbox_content_hash(path)
    }
}

pub struct DropboxService;

impl DropboxService {
    pub fn start_oauth(
        cache_dir: &Path,
        client_id: &str,
        client_secret: Option<&str>,
        redirect_uri: Option<&str>,
    ) -> Result<OAuthStartResult, CoreError> {
        let resolved_id = resolve_client_id("dropbox", client_id)?;
        let resolved_secret = resolve_client_secret("dropbox", client_secret);
        let cleaned_redirect = redirect_uri
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);

        let (verifier, challenge) = generate_pkce_pair();
        let state = generate_state();

        let mut url = format!(
            "{DROPBOX_AUTH_URL}?client_id={}&response_type=code&token_access_type=offline&code_challenge={}&code_challenge_method=S256&state={}",
            url_encode(&resolved_id),
            url_encode(&challenge),
            url_encode(&state),
        );
        if let Some(ref uri) = cleaned_redirect {
            url.push_str(&format!("&redirect_uri={}", url_encode(uri)));
        }

        save_pending_flow(
            cache_dir,
            &PendingOAuthFlow {
                provider: "dropbox".to_string(),
                client_id: resolved_id,
                client_secret: resolved_secret,
                redirect_uri: cleaned_redirect.clone(),
                code_verifier: verifier,
                state: state.clone(),
                created_at_ms: now_ms(),
            },
        )?;

        Ok(OAuthStartResult {
            provider: "dropbox".to_string(),
            auth_url: url,
            redirect_uri: cleaned_redirect,
            state,
        })
    }

    pub async fn complete_oauth(cache_dir: &Path, code_or_url: &str) -> Result<DropboxSession, CoreError> {
        Self::complete_oauth_with_endpoints(cache_dir, code_or_url, DropboxEndpoints::default()).await
    }

    pub async fn complete_oauth_with_endpoints(
        cache_dir: &Path,
        code_or_url: &str,
        endpoints: DropboxEndpoints,
    ) -> Result<DropboxSession, CoreError> {
        let flow = load_pending_flow(cache_dir, "dropbox")?;
        let code = extract_code_and_verify_state(code_or_url, &flow.state)?;

        let http = reqwest::Client::builder()
            .user_agent("Connectome/0.3")
            .build()
            .map_err(|e| CoreError::Sync(format!("Failed to build Dropbox HTTP client: {e}")))?;

        let mut form: Vec<(&str, &str)> = vec![
            ("code", &code),
            ("grant_type", "authorization_code"),
            ("client_id", &flow.client_id),
            ("code_verifier", &flow.code_verifier),
        ];
        if let Some(ref secret) = flow.client_secret {
            form.push(("client_secret", secret));
        }
        if let Some(ref uri) = flow.redirect_uri {
            form.push(("redirect_uri", uri));
        }

        let resp = http
            .post(&endpoints.token_url)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(form_encode(&form))
            .send()
            .await
            .map_err(|e| CoreError::Sync(format!("Dropbox OAuth token exchange failed: {e}")))?;

        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| CoreError::Sync(format!("Dropbox token read failed: {e}")))?;
        if !status.is_success() {
            return Err(CoreError::Sync(format!(
                "Dropbox OAuth token exchange returned HTTP {}: {text}",
                status.as_u16()
            )));
        }

        let parsed: TokenResponse = serde_json::from_str(&text)
            .map_err(|e| CoreError::Sync(format!("Invalid Dropbox token JSON: {e}")))?;

        let mut session = DropboxSession {
            client_id: flow.client_id,
            client_secret: flow.client_secret,
            access_token: parsed.access_token,
            refresh_token: parsed.refresh_token,
            expires_at_ms: parsed
                .expires_in
                .map(|secs| now_ms() + secs.saturating_mul(1000))
                .unwrap_or(0),
            account_email: None,
            account_name: None,
        };

        let storage = DropboxStorage::with_endpoints(session.clone(), Some(cache_dir.to_path_buf()), endpoints)?;
        if let Ok((email, name)) = storage.fetch_account().await {
            session.account_email = email;
            session.account_name = name;
        }
        // Confirm listing root works.
        let _ = storage.list(DROPBOX_ROOT_ID).await?;

        save_session(cache_dir, &session)?;
        clear_pending_flow(cache_dir, "dropbox");
        Ok(session)
    }
}

impl CloudService for DropboxService {
    fn id(&self) -> &'static str {
        "dropbox"
    }

    fn display_name(&self) -> &'static str {
        "Dropbox"
    }

    fn account(&self, cache_dir: &Path) -> Option<String> {
        load_session(cache_dir).map(|s| {
            s.account_email
                .filter(|v| !v.is_empty())
                .or_else(|| s.account_name.filter(|v| !v.is_empty()))
                .unwrap_or_else(|| "Dropbox".to_string())
        })
    }

    fn sign_out(&self, cache_dir: &Path) -> Result<(), CoreError> {
        clear_session(cache_dir)
    }

    fn root_folder_id(&self, cache_dir: &Path) -> Option<String> {
        load_session(cache_dir).map(|_| DROPBOX_ROOT_ID.to_string())
    }

    fn storage(&self, cache_dir: &Path) -> Result<Arc<dyn CloudStorage>, CoreError> {
        let session = load_session(cache_dir)
            .ok_or_else(|| CoreError::Sync("Not signed in to Dropbox".to_string()))?;
        Ok(Arc::new(DropboxStorage::new(session, cache_dir.to_path_buf())?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn dropbox_content_hash_matches_empty_and_small_vectors() {
        let tmp = std::env::temp_dir().join(format!("ct-dbx-hash-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&tmp).expect("mkdir");

        let empty = tmp.join("empty.bin");
        fs::write(&empty, b"").expect("write empty");
        assert_eq!(
            compute_dropbox_content_hash(&empty).expect("hash empty"),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );

        let hello = tmp.join("hello.txt");
        fs::write(&hello, b"hello").expect("write hello");
        let block = Sha256::digest(b"hello");
        let expected = hex::encode(Sha256::digest(block));
        assert_eq!(compute_dropbox_content_hash(&hello).expect("hash hello"), expected);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn escapes_non_ascii_in_dropbox_api_arg_header() {
        let escaped = escape_dropbox_api_arg(r#"{"path":"/Архив/привет.json"}"#);
        assert!(escaped.is_ascii());
        assert!(escaped.contains("\\u0410"));
    }

    async fn read_http_request(stream: &mut tokio::net::TcpStream) -> (String, String, Vec<u8>) {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        let header_end;
        loop {
            let n = stream.read(&mut chunk).await.expect("read");
            if n == 0 {
                return (String::new(), String::new(), Vec::new());
            }
            buf.extend_from_slice(&chunk[..n]);
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                header_end = pos + 4;
                break;
            }
        }
        let header_str = String::from_utf8_lossy(&buf[..header_end]).to_string();
        let first_line = header_str.lines().next().unwrap_or("").to_string();
        let content_len = header_str
            .lines()
            .find_map(|l| {
                let (k, v) = l.split_once(':')?;
                k.eq_ignore_ascii_case("content-length")
                    .then(|| v.trim().parse::<usize>().ok())
                    .flatten()
            })
            .unwrap_or(0);
        while buf.len() < header_end + content_len {
            let n = stream.read(&mut chunk).await.expect("read body");
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
        }
        let body = buf[header_end..header_end + content_len.min(buf.len() - header_end)].to_vec();
        (first_line, header_str, body)
    }

    #[tokio::test]
    async fn dropbox_storage_roundtrip_and_token_refresh() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let base = format!("http://{addr}");

        let server = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let (first_line, _headers, body) = read_http_request(&mut stream).await;
                let (status, content_type, resp_body): (&str, &str, Vec<u8>) =
                    if first_line.starts_with("POST /oauth2/token ") {
                        (
                            "200 OK",
                            "application/json",
                            br#"{"access_token":"fresh-tok","expires_in":14400}"#.to_vec(),
                        )
                    } else if first_line.starts_with("POST /2/files/list_folder ") {
                        let req_json: serde_json::Value =
                            serde_json::from_slice(&body).unwrap_or_default();
                        let path = req_json.get("path").and_then(|v| v.as_str()).unwrap_or("");
                        if path.is_empty() {
                            (
                                "200 OK",
                                "application/json",
                                br#"{"entries":[{"tag":"folder",".tag":"folder","name":"Connectome","path_display":"/Connectome"}],"cursor":"c1","has_more":true}"#.to_vec(),
                            )
                        } else {
                            (
                                "200 OK",
                                "application/json",
                                br#"{"entries":[{"tag":"file",".tag":"file","name":"chat.json","path_display":"/Connectome/chat.json","size":5,"server_modified":"2026-12-30T10:00:00Z","content_hash":"abc"}],"cursor":"c2","has_more":false}"#.to_vec(),
                            )
                        }
                    } else if first_line.starts_with("POST /2/files/list_folder/continue ") {
                        (
                            "200 OK",
                            "application/json",
                            br#"{"entries":[],"cursor":"c2","has_more":false}"#.to_vec(),
                        )
                    } else if first_line.starts_with("POST /2/files/create_folder_v2 ") {
                        (
                            "200 OK",
                            "application/json",
                            br#"{"metadata":{"path_display":"/Connectome/chats"}}"#.to_vec(),
                        )
                    } else if first_line.starts_with("POST /2/files/upload ") {
                        (
                            "200 OK",
                            "application/json",
                            br#"{"name":"a.json","path_display":"/Connectome/chats/a.json","server_modified":"2026-12-30T11:00:00Z"}"#.to_vec(),
                        )
                    } else if first_line.starts_with("POST /2/files/download ") {
                        ("200 OK", "application/octet-stream", b"hello".to_vec())
                    } else if first_line.starts_with("POST /2/files/delete_v2 ") {
                        ("200 OK", "application/json", br#"{"metadata":{}}"#.to_vec())
                    } else {
                        ("404 Not Found", "text/plain", b"nope".to_vec())
                    };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    resp_body.len()
                );
                let _ = stream.write_all(head.as_bytes()).await;
                let _ = stream.write_all(&resp_body).await;
            }
        });

        let tmp = std::env::temp_dir().join(format!("ct-dbx-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&tmp).expect("mkdir");

        let session = DropboxSession {
            client_id: "app-key".to_string(),
            client_secret: None,
            access_token: "expired-tok".to_string(),
            refresh_token: Some("rt-123".to_string()),
            expires_at_ms: 1, // force refresh
            account_email: Some("alice@example.com".to_string()),
            account_name: None,
        };
        let storage = DropboxStorage::with_endpoints(
            session,
            Some(tmp.clone()),
            DropboxEndpoints {
                token_url: format!("{base}/oauth2/token"),
                api_base: format!("{base}/2"),
                content_base: format!("{base}/2"),
            },
        )
        .expect("storage");

        let root = storage.list(DROPBOX_ROOT_ID).await.expect("list root");
        assert_eq!(root.folders.len(), 1);
        assert_eq!(root.folders[0].id, "/Connectome");

        let sub = storage.list("/Connectome").await.expect("list sub");
        assert_eq!(sub.files.len(), 1);
        assert_eq!(sub.files[0].name, "chat.json");

        let folder = storage
            .ensure_folder_path("/Connectome", &["chats".to_string()])
            .await
            .expect("ensure folder");
        assert_eq!(folder, "/Connectome/chats");

        let src = tmp.join("a.json");
        fs::write(&src, b"hello").expect("write src");
        let up = storage
            .upload_file("/Connectome/chats", "a.json", &src, 1_700_000_000_000)
            .await
            .expect("upload");
        assert_eq!(up.id, "/Connectome/chats/a.json");

        let dest = tmp.join("downloaded.json");
        storage.download_file(&sub.files[0], &dest).await.expect("download");
        assert_eq!(fs::read(&dest).expect("read dest"), b"hello");

        storage.trash_file(&up.id).await.expect("trash");

        let persisted = load_session(&tmp).expect("persisted session");
        assert_eq!(persisted.access_token, "fresh-tok");
        assert_eq!(persisted.refresh_token.as_deref(), Some("rt-123"));

        server.abort();
        let _ = fs::remove_dir_all(&tmp);
    }
}
