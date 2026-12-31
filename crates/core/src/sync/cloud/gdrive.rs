use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::{DateTime, SecondsFormat};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::Mutex;
use uuid::Uuid;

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

const GDRIVE_SESSION_FILE: &str = "gdrive_session.json";
pub const GDRIVE_ROOT_ID: &str = "root";
pub const GDRIVE_DEFAULT_REDIRECT_URI: &str = "http://127.0.0.1:53682/callback";
const GDRIVE_FOLDER_MIME: &str = "application/vnd.google-apps.folder";
const GDRIVE_SCOPE: &str = "https://www.googleapis.com/auth/drive";

const GDRIVE_AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const GDRIVE_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const GDRIVE_API_BASE: &str = "https://www.googleapis.com/drive/v3";
const GDRIVE_UPLOAD_BASE: &str = "https://www.googleapis.com/upload/drive/v3";
const EXPIRY_MARGIN_MS: i64 = 60_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoogleDriveSession {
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
struct AboutResponse {
    #[serde(default)]
    user: Option<AboutUser>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AboutUser {
    #[serde(default)]
    email_address: Option<String>,
    #[serde(default)]
    display_name: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FilesListResponse {
    #[serde(default)]
    files: Vec<DriveFile>,
    #[serde(default)]
    next_page_token: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DriveFile {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    mime_type: String,
    #[serde(default)]
    size: Option<String>,
    #[serde(default)]
    modified_time: Option<String>,
    #[serde(default)]
    sha256_checksum: Option<String>,
}

#[derive(Debug, Clone)]
pub struct GoogleDriveEndpoints {
    pub token_url: String,
    pub api_base: String,
    pub upload_base: String,
}

impl Default for GoogleDriveEndpoints {
    fn default() -> Self {
        Self {
            token_url: GDRIVE_TOKEN_URL.to_string(),
            api_base: GDRIVE_API_BASE.to_string(),
            upload_base: GDRIVE_UPLOAD_BASE.to_string(),
        }
    }
}

fn drive_query_escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('\'', "\\'")
}

fn parse_rfc3339_ms(raw: Option<&str>) -> i64 {
    raw.and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|dt| dt.timestamp_millis())
        .unwrap_or(0)
}

fn format_rfc3339_ms(ms: i64) -> Option<String> {
    if ms <= 0 {
        return None;
    }
    let dt = DateTime::from_timestamp_millis(ms)?;
    Some(dt.to_rfc3339_opts(SecondsFormat::Millis, true))
}

fn session_path(cache_dir: &Path) -> PathBuf {
    cache_dir.join(GDRIVE_SESSION_FILE)
}

fn load_session(cache_dir: &Path) -> Option<GoogleDriveSession> {
    let bytes = fs::read(session_path(cache_dir)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn save_session(cache_dir: &Path, session: &GoogleDriveSession) -> Result<(), CoreError> {
    let bytes = serde_json::to_vec_pretty(session)?;
    write_atomic(&session_path(cache_dir), &bytes)
}

fn clear_session(cache_dir: &Path) -> Result<(), CoreError> {
    let path = session_path(cache_dir);
    if path.exists() {
        fs::remove_file(path)?;
    }
    clear_pending_flow(cache_dir, "gdrive");
    Ok(())
}

fn build_multipart_related(boundary: &str, metadata_json: &str, file_bytes: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(metadata_json.len() + file_bytes.len() + 256);
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{metadata_json}\r\n--{boundary}\r\nContent-Type: application/octet-stream\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(file_bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

pub struct GoogleDriveStorage {
    http: reqwest::Client,
    session: Arc<Mutex<GoogleDriveSession>>,
    cache_dir: Option<PathBuf>,
    endpoints: GoogleDriveEndpoints,
}

impl GoogleDriveStorage {
    pub fn new(session: GoogleDriveSession, cache_dir: PathBuf) -> Result<Self, CoreError> {
        Self::with_endpoints(session, Some(cache_dir), GoogleDriveEndpoints::default())
    }

    pub fn with_endpoints(
        session: GoogleDriveSession,
        cache_dir: Option<PathBuf>,
        endpoints: GoogleDriveEndpoints,
    ) -> Result<Self, CoreError> {
        let http = reqwest::Client::builder()
            .user_agent("Connectome/0.3")
            .build()
            .map_err(|e| CoreError::Sync(format!("Failed to build Google Drive HTTP client: {e}")))?;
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
                CoreError::Sync(
                    "Google Drive session expired and no refresh token is stored".to_string(),
                )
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
            .map_err(|e| CoreError::Sync(format!("Google Drive token refresh failed: {e}")))?;

        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| CoreError::Sync(format!("Google Drive token refresh read failed: {e}")))?;
        if !status.is_success() {
            return Err(CoreError::Sync(format!(
                "Google Drive token refresh returned HTTP {}: {text}",
                status.as_u16()
            )));
        }

        let parsed: TokenResponse = serde_json::from_str(&text)
            .map_err(|e| CoreError::Sync(format!("Invalid Google Drive refresh response: {e}")))?;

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

    async fn send_bytes(
        &self,
        method: Method,
        url: &str,
        content_type: Option<&str>,
        body: Option<Vec<u8>>,
    ) -> Result<(reqwest::StatusCode, Vec<u8>), CoreError> {
        for attempt in 0..2 {
            let token = if attempt == 0 {
                self.get_access_token().await?
            } else {
                self.refresh_access_token().await?
            };
            let mut req = self.http.request(method.clone(), url).bearer_auth(&token);
            if let Some(ct) = content_type {
                req = req.header("Content-Type", ct);
            }
            if let Some(ref data) = body {
                req = req.body(data.clone());
            }
            let resp = req
                .send()
                .await
                .map_err(|e| CoreError::Sync(format!("Google Drive request failed: {e}")))?;
            let status = resp.status();
            let bytes = resp
                .bytes()
                .await
                .map_err(|e| CoreError::Sync(format!("Google Drive response read failed: {e}")))?;
            if status.as_u16() == 401
                && attempt == 0
                && self.session.lock().await.refresh_token.is_some()
            {
                continue;
            }
            return Ok((status, bytes.to_vec()));
        }
        Err(CoreError::Sync(
            "Google Drive request failed after token refresh".to_string(),
        ))
    }

    async fn fetch_account(&self) -> Result<Option<String>, CoreError> {
        let url = format!(
            "{}/about?fields=user(emailAddress,displayName)",
            self.endpoints.api_base.trim_end_matches('/')
        );
        let (status, bytes) = self.send_bytes(Method::GET, &url, None, None).await?;
        if !status.is_success() {
            return Err(CoreError::Sync(format!(
                "Google Drive about lookup returned HTTP {}: {}",
                status.as_u16(),
                String::from_utf8_lossy(&bytes)
            )));
        }
        let info: AboutResponse = serde_json::from_slice(&bytes)
            .map_err(|e| CoreError::Sync(format!("Invalid Google Drive about JSON: {e}")))?;
        Ok(info.user.and_then(|u| {
            u.email_address
                .filter(|v| !v.is_empty())
                .or_else(|| u.display_name.filter(|v| !v.is_empty()))
        }))
    }

    async fn find_child_id(
        &self,
        parent_id: &str,
        name: &str,
        is_folder: bool,
    ) -> Result<Option<String>, CoreError> {
        let parent = if parent_id.trim().is_empty() {
            GDRIVE_ROOT_ID
        } else {
            parent_id.trim()
        };
        let mime_op = if is_folder { "=" } else { "!=" };
        let q = format!(
            "'{}' in parents and name = '{}' and mimeType {mime_op} '{GDRIVE_FOLDER_MIME}' and trashed = false",
            drive_query_escape(parent),
            drive_query_escape(name),
        );
        let url = format!(
            "{}/files?q={}&fields=files(id,name)&pageSize=1&supportsAllDrives=true&includeItemsFromAllDrives=true",
            self.endpoints.api_base.trim_end_matches('/'),
            url_encode(&q),
        );
        let (status, bytes) = self.send_bytes(Method::GET, &url, None, None).await?;
        if !status.is_success() {
            return Err(CoreError::Sync(format!(
                "Google Drive search returned HTTP {}: {}",
                status.as_u16(),
                String::from_utf8_lossy(&bytes)
            )));
        }
        let parsed: FilesListResponse = serde_json::from_slice(&bytes)
            .map_err(|e| CoreError::Sync(format!("Invalid Google Drive search JSON: {e}")))?;
        Ok(parsed.files.into_iter().next().map(|f| f.id))
    }
}

impl CloudStorage for GoogleDriveStorage {
    fn list<'a>(&'a self, folder_id: &'a str) -> BoxFuture<'a, Result<RemoteListing, CoreError>> {
        Box::pin(async move {
            let parent = if folder_id.trim().is_empty() {
                GDRIVE_ROOT_ID
            } else {
                folder_id.trim()
            };
            let q = format!("'{}' in parents and trashed = false", drive_query_escape(parent));
            let mut out = RemoteListing::default();
            let mut page_token: Option<String> = None;

            loop {
                let mut url = format!(
                    "{}/files?q={}&fields={}&pageSize=1000&supportsAllDrives=true&includeItemsFromAllDrives=true",
                    self.endpoints.api_base.trim_end_matches('/'),
                    url_encode(&q),
                    url_encode("nextPageToken,files(id,name,mimeType,size,modifiedTime,sha256Checksum)"),
                );
                if let Some(ref pt) = page_token {
                    url.push_str(&format!("&pageToken={}", url_encode(pt)));
                }
                let (status, bytes) = self.send_bytes(Method::GET, &url, None, None).await?;
                if !status.is_success() {
                    return Err(CoreError::Sync(format!(
                        "Google Drive files.list returned HTTP {}: {}",
                        status.as_u16(),
                        String::from_utf8_lossy(&bytes)
                    )));
                }
                let page: FilesListResponse = serde_json::from_slice(&bytes).map_err(|e| {
                    CoreError::Sync(format!("Invalid Google Drive files.list JSON: {e}"))
                })?;

                for f in page.files {
                    if f.mime_type == GDRIVE_FOLDER_MIME {
                        out.folders.push(RemoteFolder {
                            id: f.id,
                            name: f.name,
                        });
                    } else if !f.mime_type.starts_with("application/vnd.google-apps.") {
                        let size = f
                            .size
                            .as_deref()
                            .and_then(|s| s.parse::<u64>().ok())
                            .unwrap_or(0);
                        out.files.push(RemoteFile {
                            id: f.id.clone(),
                            name: f.name,
                            size,
                            last_modified_ms: parse_rfc3339_ms(f.modified_time.as_deref()),
                            hash: f.sha256_checksum.map(|h| h.to_ascii_lowercase()),
                            file_ref: RemoteFileRef::Opaque { id: f.id },
                        });
                    }
                }

                match page.next_page_token.filter(|s| !s.is_empty()) {
                    Some(next) => page_token = Some(next),
                    None => break,
                }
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
            let parent = if parent_id.trim().is_empty() {
                GDRIVE_ROOT_ID
            } else {
                parent_id.trim()
            };
            if let Some(existing_id) = self.find_child_id(parent, name, true).await? {
                return Ok(existing_id);
            }
            let url = format!(
                "{}/files?supportsAllDrives=true&fields=id",
                self.endpoints.api_base.trim_end_matches('/')
            );
            let payload = serde_json::json!({
                "name": name,
                "mimeType": GDRIVE_FOLDER_MIME,
                "parents": [parent],
            });
            let body = serde_json::to_vec(&payload)?;
            let (status, bytes) = self
                .send_bytes(Method::POST, &url, Some("application/json"), Some(body))
                .await?;
            if !status.is_success() {
                return Err(CoreError::Sync(format!(
                    "Google Drive create folder returned HTTP {}: {}",
                    status.as_u16(),
                    String::from_utf8_lossy(&bytes)
                )));
            }
            let created: DriveFile = serde_json::from_slice(&bytes)
                .map_err(|e| CoreError::Sync(format!("Invalid Google Drive folder JSON: {e}")))?;
            Ok(created.id)
        })
    }

    fn ensure_folder_path<'a>(
        &'a self,
        parent_id: &'a str,
        segments: &'a [String],
    ) -> BoxFuture<'a, Result<String, CoreError>> {
        Box::pin(async move {
            let mut current = if parent_id.trim().is_empty() {
                GDRIVE_ROOT_ID.to_string()
            } else {
                parent_id.trim().to_string()
            };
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
            let parent = if parent_id.trim().is_empty() {
                GDRIVE_ROOT_ID
            } else {
                parent_id.trim()
            };
            let file_bytes = fs::read(local_path)?;
            let existing_id = self.find_child_id(parent, name, false).await?;
            let boundary = format!("ct-{}", Uuid::new_v4().simple());

            let (method, url, mut meta) = if let Some(ref id) = existing_id {
                (
                    Method::PATCH,
                    format!(
                        "{}/files/{}?uploadType=multipart&supportsAllDrives=true&fields=id,modifiedTime",
                        self.endpoints.upload_base.trim_end_matches('/'),
                        url_encode(id),
                    ),
                    serde_json::json!({ "name": name }),
                )
            } else {
                (
                    Method::POST,
                    format!(
                        "{}/files?uploadType=multipart&supportsAllDrives=true&fields=id,modifiedTime",
                        self.endpoints.upload_base.trim_end_matches('/')
                    ),
                    serde_json::json!({
                        "name": name,
                        "parents": [parent],
                    }),
                )
            };

            if let Some(mt) = format_rfc3339_ms(last_modified_ms) {
                meta["modifiedTime"] = serde_json::Value::String(mt);
            }
            let meta_json = serde_json::to_string(&meta)?;
            let body = build_multipart_related(&boundary, &meta_json, &file_bytes);
            let ct = format!("multipart/related; boundary={boundary}");

            let (status, resp_bytes) = self.send_bytes(method, &url, Some(&ct), Some(body)).await?;
            if !status.is_success() {
                return Err(CoreError::Sync(format!(
                    "Google Drive upload returned HTTP {}: {}",
                    status.as_u16(),
                    String::from_utf8_lossy(&resp_bytes)
                )));
            }
            let uploaded: DriveFile = serde_json::from_slice(&resp_bytes)
                .map_err(|e| CoreError::Sync(format!("Invalid Google Drive upload JSON: {e}")))?;
            let modified = parse_rfc3339_ms(uploaded.modified_time.as_deref());
            Ok(UploadedFile {
                id: uploaded.id,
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
            let id = match &file.file_ref {
                RemoteFileRef::Opaque { id } => id.as_str(),
                _ => file.id.as_str(),
            };
            let url = format!(
                "{}/files/{}?alt=media&supportsAllDrives=true",
                self.endpoints.api_base.trim_end_matches('/'),
                url_encode(id),
            );
            let (status, bytes) = self.send_bytes(Method::GET, &url, None, None).await?;
            if !status.is_success() {
                return Err(CoreError::Sync(format!(
                    "Google Drive download returned HTTP {} for {id}: {}",
                    status.as_u16(),
                    String::from_utf8_lossy(&bytes)
                )));
            }
            write_atomic(dest_path, &bytes)
        })
    }

    fn trash_file<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<(), CoreError>> {
        Box::pin(async move {
            let url = format!(
                "{}/files/{}?supportsAllDrives=true",
                self.endpoints.api_base.trim_end_matches('/'),
                url_encode(id),
            );
            let body = serde_json::to_vec(&serde_json::json!({ "trashed": true }))?;
            let (status, bytes) = self
                .send_bytes(Method::PATCH, &url, Some("application/json"), Some(body))
                .await?;
            if status.is_success() || status.as_u16() == 404 {
                Ok(())
            } else {
                Err(CoreError::Sync(format!(
                    "Google Drive trash returned HTTP {} for {id}: {}",
                    status.as_u16(),
                    String::from_utf8_lossy(&bytes)
                )))
            }
        })
    }

    fn trash_folder<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<(), CoreError>> {
        self.trash_file(id)
    }

    fn hash_file(&self, path: &Path) -> Result<String, CoreError> {
        let mut f = fs::File::open(path)?;
        let mut hasher = Sha256::new();
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
        Ok(hex::encode(hasher.finalize()))
    }
}

pub struct GoogleDriveService;

impl GoogleDriveService {
    pub fn start_oauth(
        cache_dir: &Path,
        client_id: &str,
        client_secret: Option<&str>,
        redirect_uri: Option<&str>,
    ) -> Result<OAuthStartResult, CoreError> {
        let resolved_id = resolve_client_id("gdrive", client_id)?;
        let resolved_secret = resolve_client_secret("gdrive", client_secret);
        let resolved_redirect = redirect_uri
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(GDRIVE_DEFAULT_REDIRECT_URI)
            .to_string();

        let (verifier, challenge) = generate_pkce_pair();
        let state = generate_state();

        let url = format!(
            "{GDRIVE_AUTH_URL}?client_id={}&redirect_uri={}&response_type=code&scope={}&access_type=offline&prompt=consent&code_challenge={}&code_challenge_method=S256&state={}",
            url_encode(&resolved_id),
            url_encode(&resolved_redirect),
            url_encode(GDRIVE_SCOPE),
            url_encode(&challenge),
            url_encode(&state),
        );

        save_pending_flow(
            cache_dir,
            &PendingOAuthFlow {
                provider: "gdrive".to_string(),
                client_id: resolved_id,
                client_secret: resolved_secret,
                redirect_uri: Some(resolved_redirect.clone()),
                code_verifier: verifier,
                state: state.clone(),
                created_at_ms: now_ms(),
            },
        )?;

        Ok(OAuthStartResult {
            provider: "gdrive".to_string(),
            auth_url: url,
            redirect_uri: Some(resolved_redirect),
            state,
        })
    }

    pub async fn complete_oauth(
        cache_dir: &Path,
        code_or_url: &str,
    ) -> Result<GoogleDriveSession, CoreError> {
        Self::complete_oauth_with_endpoints(cache_dir, code_or_url, GoogleDriveEndpoints::default())
            .await
    }

    pub async fn complete_oauth_with_endpoints(
        cache_dir: &Path,
        code_or_url: &str,
        endpoints: GoogleDriveEndpoints,
    ) -> Result<GoogleDriveSession, CoreError> {
        let flow = load_pending_flow(cache_dir, "gdrive")?;
        let code = extract_code_and_verify_state(code_or_url, &flow.state)?;
        let redirect_uri = flow
            .redirect_uri
            .clone()
            .unwrap_or_else(|| GDRIVE_DEFAULT_REDIRECT_URI.to_string());

        let http = reqwest::Client::builder()
            .user_agent("Connectome/0.3")
            .build()
            .map_err(|e| CoreError::Sync(format!("Failed to build Google Drive HTTP client: {e}")))?;

        let mut form: Vec<(&str, &str)> = vec![
            ("code", &code),
            ("grant_type", "authorization_code"),
            ("client_id", &flow.client_id),
            ("code_verifier", &flow.code_verifier),
            ("redirect_uri", &redirect_uri),
        ];
        if let Some(ref secret) = flow.client_secret {
            form.push(("client_secret", secret));
        }

        let resp = http
            .post(&endpoints.token_url)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(form_encode(&form))
            .send()
            .await
            .map_err(|e| CoreError::Sync(format!("Google OAuth token exchange failed: {e}")))?;

        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| CoreError::Sync(format!("Google OAuth token read failed: {e}")))?;
        if !status.is_success() {
            return Err(CoreError::Sync(format!(
                "Google OAuth token exchange returned HTTP {}: {text}",
                status.as_u16()
            )));
        }

        let parsed: TokenResponse = serde_json::from_str(&text)
            .map_err(|e| CoreError::Sync(format!("Invalid Google OAuth token JSON: {e}")))?;

        let mut session = GoogleDriveSession {
            client_id: flow.client_id,
            client_secret: flow.client_secret,
            access_token: parsed.access_token,
            refresh_token: parsed.refresh_token,
            expires_at_ms: parsed
                .expires_in
                .map(|secs| now_ms() + secs.saturating_mul(1000))
                .unwrap_or(0),
            account_email: None,
        };

        let storage =
            GoogleDriveStorage::with_endpoints(session.clone(), Some(cache_dir.to_path_buf()), endpoints)?;
        if let Ok(email) = storage.fetch_account().await {
            session.account_email = email;
        }
        let _ = storage.list(GDRIVE_ROOT_ID).await?;

        save_session(cache_dir, &session)?;
        clear_pending_flow(cache_dir, "gdrive");
        Ok(session)
    }
}

impl CloudService for GoogleDriveService {
    fn id(&self) -> &'static str {
        "gdrive"
    }

    fn display_name(&self) -> &'static str {
        "Google Drive"
    }

    fn account(&self, cache_dir: &Path) -> Option<String> {
        load_session(cache_dir).map(|s| {
            s.account_email
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "Google Drive".to_string())
        })
    }

    fn sign_out(&self, cache_dir: &Path) -> Result<(), CoreError> {
        clear_session(cache_dir)
    }

    fn root_folder_id(&self, cache_dir: &Path) -> Option<String> {
        load_session(cache_dir).map(|_| GDRIVE_ROOT_ID.to_string())
    }

    fn storage(&self, cache_dir: &Path) -> Result<Arc<dyn CloudStorage>, CoreError> {
        let session = load_session(cache_dir)
            .ok_or_else(|| CoreError::Sync("Not signed in to Google Drive".to_string()))?;
        Ok(Arc::new(GoogleDriveStorage::new(
            session,
            cache_dir.to_path_buf(),
        )?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn escapes_drive_query_values() {
        assert_eq!(drive_query_escape("a'b\\c"), "a\\'b\\\\c");
    }

    async fn read_http_request(stream: &mut tokio::net::TcpStream) -> (String, Vec<u8>) {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        let header_end;
        loop {
            let n = stream.read(&mut chunk).await.expect("read");
            if n == 0 {
                return (String::new(), Vec::new());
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
        (first_line, body)
    }

    #[tokio::test]
    async fn gdrive_storage_roundtrip_and_token_refresh() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let base = format!("http://{addr}");

        let server = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let (first_line, _body) = read_http_request(&mut stream).await;
                let (status, content_type, resp_body): (&str, &str, Vec<u8>) =
                    if first_line.starts_with("POST /token ") {
                        (
                            "200 OK",
                            "application/json",
                            br#"{"access_token":"g-fresh","expires_in":3600}"#.to_vec(),
                        )
                    } else if first_line.starts_with("GET /drive/v3/files?q=")
                        && first_line.contains("name%20%3D%20")
                    {
                        ("200 OK", "application/json", br#"{"files":[]}"#.to_vec())
                    } else if first_line.starts_with("GET /drive/v3/files?q=") {
                        (
                            "200 OK",
                            "application/json",
                            br#"{"files":[{"id":"fld1","name":"Connectome","mimeType":"application/vnd.google-apps.folder"},{"id":"gdoc1","name":"IgnoredDoc","mimeType":"application/vnd.google-apps.document"},{"id":"f1","name":"chat.json","mimeType":"application/json","size":"5","modifiedTime":"2026-12-30T10:00:00.000Z","sha256Checksum":"deadbeef"}]}"#.to_vec(),
                        )
                    } else if first_line.starts_with("POST /drive/v3/files?") {
                        ("200 OK", "application/json", br#"{"id":"fld2"}"#.to_vec())
                    } else if first_line.starts_with("POST /upload/drive/v3/files?") {
                        (
                            "200 OK",
                            "application/json",
                            br#"{"id":"f2","modifiedTime":"2026-12-30T11:00:00.000Z"}"#.to_vec(),
                        )
                    } else if first_line.starts_with("GET /drive/v3/files/f1?alt=media") {
                        ("200 OK", "application/octet-stream", b"hello".to_vec())
                    } else if first_line.starts_with("PATCH /drive/v3/files/f2?") {
                        ("200 OK", "application/json", br#"{"id":"f2","trashed":true}"#.to_vec())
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

        let tmp = std::env::temp_dir().join(format!("ct-gdrive-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&tmp).expect("mkdir");

        let session = GoogleDriveSession {
            client_id: "g-client".to_string(),
            client_secret: None,
            access_token: "g-expired".to_string(),
            refresh_token: Some("g-rt".to_string()),
            expires_at_ms: 1, // force refresh
            account_email: Some("bob@example.com".to_string()),
        };
        let storage = GoogleDriveStorage::with_endpoints(
            session,
            Some(tmp.clone()),
            GoogleDriveEndpoints {
                token_url: format!("{base}/token"),
                api_base: format!("{base}/drive/v3"),
                upload_base: format!("{base}/upload/drive/v3"),
            },
        )
        .expect("storage");

        let root = storage.list(GDRIVE_ROOT_ID).await.expect("list root");
        assert_eq!(root.folders.len(), 1);
        assert_eq!(root.folders[0].id, "fld1");
        // Native Google Doc must be filtered out.
        assert_eq!(root.files.len(), 1);
        assert_eq!(root.files[0].id, "f1");
        assert_eq!(root.files[0].hash.as_deref(), Some("deadbeef"));

        let created = storage
            .create_folder("fld1", "chats")
            .await
            .expect("create folder");
        assert_eq!(created, "fld2");

        let src = tmp.join("a.json");
        fs::write(&src, b"hello").expect("write src");
        let up = storage
            .upload_file("fld2", "a.json", &src, 1_700_000_000_000)
            .await
            .expect("upload");
        assert_eq!(up.id, "f2");

        let dest = tmp.join("out.json");
        storage.download_file(&root.files[0], &dest).await.expect("download");
        assert_eq!(fs::read(&dest).expect("read dest"), b"hello");

        storage.trash_file("f2").await.expect("trash");

        let persisted = load_session(&tmp).expect("persisted");
        assert_eq!(persisted.access_token, "g-fresh");
        assert_eq!(persisted.refresh_token.as_deref(), Some("g-rt"));

        server.abort();
        let _ = fs::remove_dir_all(&tmp);
    }
}
