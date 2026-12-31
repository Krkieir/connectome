use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use reqwest::Method;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{CoreError, write_atomic};

use super::{
    BoxFuture, CloudService, CloudStorage, RemoteFile, RemoteFileRef, RemoteFolder, RemoteListing,
    UploadedFile,
};

const SEAFILE_SESSION_FILE: &str = "seafile_session.json";
pub const SEAFILE_ROOT_ID: &str = "__repos__";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SeafileSession {
    pub server_url: String,
    pub username: String,
    pub token: String,
}

#[derive(Debug, Deserialize)]
struct AuthTokenResponse {
    token: String,
}

#[derive(Debug, Deserialize)]
struct AccountInfoResponse {
    #[serde(default)]
    email: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SeafileRepo {
    id: String,
    name: String,
    #[serde(default)]
    encrypted: bool,
}

#[derive(Debug, Deserialize)]
struct CreateRepoResponse {
    repo_id: String,
}

#[derive(Debug, Deserialize)]
struct SeafileDirEntry {
    #[serde(rename = "type")]
    entry_type: String,
    name: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    mtime: i64,
}

fn normalize_server_url(raw: &str) -> Result<String, CoreError> {
    let trimmed = raw.trim().trim_end_matches('/');
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return Err(CoreError::Sync(
            "Seafile URL must start with http:// or https://".to_string(),
        ));
    }
    Ok(trimmed.to_string())
}

fn normalize_seafile_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "/" {
        return "/".to_string();
    }
    let clean = trimmed.trim_matches('/');
    if clean.is_empty() {
        "/".to_string()
    } else {
        format!("/{clean}")
    }
}

fn join_seafile_path(parent: &str, name: &str) -> String {
    let p = normalize_seafile_path(parent);
    let clean_name = name.trim().trim_matches('/');
    if p == "/" {
        format!("/{clean_name}")
    } else {
        format!("{p}/{clean_name}")
    }
}

fn encode_folder_id(repo_id: &str, path: &str) -> String {
    format!("{}:{}", repo_id.trim(), normalize_seafile_path(path))
}

fn parse_folder_id(raw: &str) -> Result<(String, String), CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == SEAFILE_ROOT_ID {
        return Err(CoreError::Sync(
            "Select a Seafile library before accessing files".to_string(),
        ));
    }
    let (repo_id, path) = trimmed
        .split_once(':')
        .ok_or_else(|| CoreError::Sync(format!("Invalid Seafile folder id: {trimmed}")))?;
    let repo_id = repo_id.trim();
    if repo_id.is_empty() {
        return Err(CoreError::Sync(format!("Missing Seafile library id in: {trimmed}")));
    }
    Ok((repo_id.to_string(), normalize_seafile_path(path)))
}

fn percent_encode_query(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        let safe = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b'/');
        if safe {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn percent_encode_form(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        let safe = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'*');
        if safe {
            out.push(b as char);
        } else if b == b' ' {
            out.push('+');
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn unquote_seafile_link(raw: &str) -> Result<String, CoreError> {
    let trimmed = raw.trim();
    let unquoted = serde_json::from_str::<String>(trimmed)
        .unwrap_or_else(|_| trimmed.trim_matches('"').trim().to_string());
    if !(unquoted.starts_with("https://") || unquoted.starts_with("http://")) {
        return Err(CoreError::Sync(format!(
            "Seafile returned invalid transfer URL: {unquoted}"
        )));
    }
    Ok(unquoted)
}

fn sanitize_multipart_filename(name: &str) -> String {
    name.chars()
        .filter(|&c| c != '\r' && c != '\n')
        .map(|c| if c == '"' || c == '\\' { '_' } else { c })
        .collect()
}

fn build_seafile_multipart(
    boundary: &str,
    parent_dir: &str,
    filename: &str,
    bytes: &[u8],
) -> Vec<u8> {
    let safe_name = sanitize_multipart_filename(filename);
    let mut body = Vec::with_capacity(bytes.len() + 512);
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"parent_dir\"\r\n\r\n{parent_dir}\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"replace\"\r\n\r\n1\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{safe_name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

fn build_http_client() -> Result<reqwest::Client, CoreError> {
    reqwest::Client::builder()
        .user_agent("Connectome-Seafile/1.0")
        .build()
        .map_err(|e| CoreError::Sync(format!("Failed to initialize HTTP client: {e}")))
}

fn status_error(op: &str, status: reqwest::StatusCode, body: &str) -> CoreError {
    let code = status.as_u16();
    if code == 440 {
        return CoreError::Sync(
            "Seafile library is encrypted and locked. Use local Seafile client folder sync for encrypted libraries.".to_string(),
        );
    }
    let detail = body.trim();
    if detail.is_empty() {
        CoreError::Sync(format!("{op} returned HTTP {code}"))
    } else {
        let short: String = detail.chars().take(240).collect();
        CoreError::Sync(format!("{op} returned HTTP {code}: {short}"))
    }
}

fn load_session(cache_dir: &Path) -> Option<SeafileSession> {
    let path = cache_dir.join(SEAFILE_SESSION_FILE);
    let bytes = fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn save_session(cache_dir: &Path, session: &SeafileSession) -> Result<(), CoreError> {
    let path = cache_dir.join(SEAFILE_SESSION_FILE);
    let bytes = serde_json::to_vec_pretty(session)?;
    write_atomic(&path, &bytes)
}

fn clear_session(cache_dir: &Path) -> Result<(), CoreError> {
    let path = cache_dir.join(SEAFILE_SESSION_FILE);
    if path.exists() {
        fs::remove_file(path)?;
    }
    Ok(())
}

pub struct SeafileStorage {
    http: reqwest::Client,
    session: SeafileSession,
}

impl SeafileStorage {
    pub fn new(session: SeafileSession) -> Result<Self, CoreError> {
        Ok(Self {
            http: build_http_client()?,
            session,
        })
    }

    fn req(&self, method: Method, api_path: &str) -> reqwest::RequestBuilder {
        let url = format!("{}{}", self.session.server_url, api_path);
        self.http
            .request(method, url)
            .header("Authorization", format!("Token {}", self.session.token))
            .header("Accept", "application/json")
    }

    async fn list_repos(&self) -> Result<RemoteListing, CoreError> {
        let resp = self
            .req(Method::GET, "/api2/repos/")
            .send()
            .await
            .map_err(|e| CoreError::Sync(format!("Seafile list libraries failed: {e}")))?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(status_error("Seafile GET /api2/repos/", status, &body));
        }
        let repos: Vec<SeafileRepo> = resp
            .json()
            .await
            .map_err(|e| CoreError::Sync(format!("Seafile repos JSON invalid: {e}")))?;
        let mut seen = HashSet::new();
        let mut folders = Vec::new();
        for repo in repos {
            if seen.insert(repo.id.clone()) {
                let name = if repo.encrypted {
                    format!("{} [encrypted]", repo.name)
                } else {
                    repo.name
                };
                folders.push(RemoteFolder {
                    id: encode_folder_id(&repo.id, "/"),
                    name,
                });
            }
        }
        Ok(RemoteListing {
            folders,
            files: Vec::new(),
        })
    }

    async fn list_dir(&self, repo_id: &str, dir_path: &str) -> Result<RemoteListing, CoreError> {
        let api_path = format!(
            "/api2/repos/{}/dir/?p={}",
            percent_encode_query(repo_id),
            percent_encode_query(dir_path)
        );
        let resp = self
            .req(Method::GET, &api_path)
            .send()
            .await
            .map_err(|e| CoreError::Sync(format!("Seafile list dir failed: {e}")))?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(status_error("Seafile GET dir", status, &body));
        }
        let entries: Vec<SeafileDirEntry> = resp
            .json()
            .await
            .map_err(|e| CoreError::Sync(format!("Seafile dir JSON invalid: {e}")))?;
        let mut listing = RemoteListing::default();
        for entry in entries {
            let child_path = join_seafile_path(dir_path, &entry.name);
            let child_id = encode_folder_id(repo_id, &child_path);
            if entry.entry_type == "dir" {
                listing.folders.push(RemoteFolder {
                    id: child_id,
                    name: entry.name,
                });
            } else {
                listing.files.push(RemoteFile {
                    id: child_id.clone(),
                    name: entry.name,
                    size: entry.size,
                    last_modified_ms: entry.mtime.saturating_mul(1000),
                    // Seafile exposes git object SHA-1 rather than SHA-256, so rely on baseline/size/mtime.
                    hash: None,
                    file_ref: RemoteFileRef::Opaque { id: child_id },
                });
            }
        }
        Ok(listing)
    }
}

impl CloudStorage for SeafileStorage {
    fn list<'a>(&'a self, folder_id: &'a str) -> BoxFuture<'a, Result<RemoteListing, CoreError>> {
        Box::pin(async move {
            let trimmed = folder_id.trim();
            if trimmed.is_empty() || trimmed == SEAFILE_ROOT_ID {
                return self.list_repos().await;
            }
            let (repo_id, path) = parse_folder_id(trimmed)?;
            self.list_dir(&repo_id, &path).await
        })
    }

    fn create_folder<'a>(
        &'a self,
        parent_id: &'a str,
        name: &'a str,
    ) -> BoxFuture<'a, Result<String, CoreError>> {
        Box::pin(async move {
            let clean_name = name.trim();
            if clean_name.is_empty() {
                return Err(CoreError::Sync("Folder name cannot be empty".to_string()));
            }
            if parent_id.trim().is_empty() || parent_id.trim() == SEAFILE_ROOT_ID {
                let form = format!("name={}", percent_encode_form(clean_name));
                let resp = self
                    .req(Method::POST, "/api2/repos/")
                    .header("Content-Type", "application/x-www-form-urlencoded")
                    .body(form)
                    .send()
                    .await
                    .map_err(|e| CoreError::Sync(format!("Seafile create library failed: {e}")))?;
                let status = resp.status();
                if !status.is_success() {
                    let body = resp.text().await.unwrap_or_default();
                    return Err(status_error("Seafile create library", status, &body));
                }
                let created: CreateRepoResponse = resp
                    .json()
                    .await
                    .map_err(|e| CoreError::Sync(format!("Seafile create library JSON invalid: {e}")))?;
                return Ok(encode_folder_id(&created.repo_id, "/"));
            }

            let (repo_id, parent_path) = parse_folder_id(parent_id)?;
            let target_path = join_seafile_path(&parent_path, clean_name);
            let api_path = format!(
                "/api2/repos/{}/dir/?p={}",
                percent_encode_query(&repo_id),
                percent_encode_query(&target_path)
            );
            let resp = self
                .req(Method::POST, &api_path)
                .header("Content-Type", "application/x-www-form-urlencoded")
                .body("operation=mkdir")
                .send()
                .await
                .map_err(|e| CoreError::Sync(format!("Seafile mkdir failed: {e}")))?;
            let status = resp.status();
            let code = status.as_u16();
            if status.is_success() || code == 409 {
                Ok(encode_folder_id(&repo_id, &target_path))
            } else {
                let body = resp.text().await.unwrap_or_default();
                if code == 400 && body.to_lowercase().contains("exist") {
                    Ok(encode_folder_id(&repo_id, &target_path))
                } else {
                    Err(status_error("Seafile mkdir", status, &body))
                }
            }
        })
    }

    fn ensure_folder_path<'a>(
        &'a self,
        parent_id: &'a str,
        segments: &'a [String],
    ) -> BoxFuture<'a, Result<String, CoreError>> {
        Box::pin(async move {
            let mut current = parent_id.to_string();
            for seg in segments {
                let clean = seg.trim();
                if clean.is_empty() {
                    continue;
                }
                let existing = self.list(&current).await?;
                if let Some(found) = existing.folders.into_iter().find(|f| f.name == clean) {
                    current = found.id;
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
            let (repo_id, parent_path) = parse_folder_id(parent_id)?;
            let bytes = fs::read(local_path)?;

            let link_api = format!(
                "/api2/repos/{}/upload-link/?p={}",
                percent_encode_query(&repo_id),
                percent_encode_query(&parent_path)
            );
            let link_resp = self
                .req(Method::GET, &link_api)
                .send()
                .await
                .map_err(|e| CoreError::Sync(format!("Seafile upload-link failed: {e}")))?;
            let link_status = link_resp.status();
            let link_body = link_resp
                .text()
                .await
                .map_err(|e| CoreError::Sync(format!("Seafile upload-link body failed: {e}")))?;
            if !link_status.is_success() {
                return Err(status_error("Seafile upload-link", link_status, &link_body));
            }
            let upload_url = unquote_seafile_link(&link_body)?;

            let boundary = format!("----ConnectomeSeafile{}", Uuid::new_v4().simple());
            let body = build_seafile_multipart(&boundary, &parent_path, name, &bytes);
            let up_resp = self
                .http
                .post(&upload_url)
                .header(
                    "Content-Type",
                    format!("multipart/form-data; boundary={boundary}"),
                )
                .body(body)
                .send()
                .await
                .map_err(|e| CoreError::Sync(format!("Seafile upload POST failed: {e}")))?;
            let up_status = up_resp.status();
            if !up_status.is_success() {
                let err_body = up_resp.text().await.unwrap_or_default();
                return Err(status_error("Seafile upload POST", up_status, &err_body));
            }

            let file_path = join_seafile_path(&parent_path, name);
            Ok(UploadedFile {
                id: encode_folder_id(&repo_id, &file_path),
                last_modified_ms,
            })
        })
    }

    fn download_file<'a>(
        &'a self,
        file: &'a RemoteFile,
        dest_path: &'a Path,
    ) -> BoxFuture<'a, Result<(), CoreError>> {
        Box::pin(async move {
            let raw_id = match &file.file_ref {
                RemoteFileRef::Opaque { id } => id.as_str(),
                _ => file.id.as_str(),
            };
            let (repo_id, file_path) = parse_folder_id(raw_id)?;
            let link_api = format!(
                "/api2/repos/{}/file/?p={}&reuse=1",
                percent_encode_query(&repo_id),
                percent_encode_query(&file_path)
            );
            let link_resp = self
                .req(Method::GET, &link_api)
                .send()
                .await
                .map_err(|e| CoreError::Sync(format!("Seafile download-link failed: {e}")))?;
            let link_status = link_resp.status();
            let link_body = link_resp
                .text()
                .await
                .map_err(|e| CoreError::Sync(format!("Seafile download-link body failed: {e}")))?;
            if !link_status.is_success() {
                return Err(status_error("Seafile download-link", link_status, &link_body));
            }
            let download_url = unquote_seafile_link(&link_body)?;

            let dl_resp = self
                .http
                .get(&download_url)
                .send()
                .await
                .map_err(|e| CoreError::Sync(format!("Seafile download GET failed: {e}")))?;
            let dl_status = dl_resp.status();
            if !dl_status.is_success() {
                let err_body = dl_resp.text().await.unwrap_or_default();
                return Err(status_error("Seafile download GET", dl_status, &err_body));
            }
            let bytes = dl_resp
                .bytes()
                .await
                .map_err(|e| CoreError::Sync(format!("Seafile download read failed: {e}")))?;
            write_atomic(dest_path, &bytes)
        })
    }

    fn trash_file<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<(), CoreError>> {
        Box::pin(async move {
            let (repo_id, path) = parse_folder_id(id)?;
            let api_path = format!(
                "/api2/repos/{}/file/?p={}",
                percent_encode_query(&repo_id),
                percent_encode_query(&path)
            );
            let resp = self
                .req(Method::DELETE, &api_path)
                .send()
                .await
                .map_err(|e| CoreError::Sync(format!("Seafile delete file failed: {e}")))?;
            let status = resp.status();
            if status.is_success() || status.as_u16() == 404 {
                Ok(())
            } else {
                let body = resp.text().await.unwrap_or_default();
                Err(status_error("Seafile DELETE file", status, &body))
            }
        })
    }

    fn trash_folder<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<(), CoreError>> {
        Box::pin(async move {
            let (repo_id, path) = parse_folder_id(id)?;
            let api_path = format!(
                "/api2/repos/{}/dir/?p={}",
                percent_encode_query(&repo_id),
                percent_encode_query(&path)
            );
            let resp = self
                .req(Method::DELETE, &api_path)
                .send()
                .await
                .map_err(|e| CoreError::Sync(format!("Seafile delete dir failed: {e}")))?;
            let status = resp.status();
            if status.is_success() || status.as_u16() == 404 {
                Ok(())
            } else {
                let body = resp.text().await.unwrap_or_default();
                Err(status_error("Seafile DELETE dir", status, &body))
            }
        })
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

pub struct SeafileService;

impl SeafileService {
    pub fn load_session(cache_dir: &Path) -> Option<SeafileSession> {
        load_session(cache_dir)
    }

    pub async fn sign_in(
        cache_dir: &Path,
        server_url: &str,
        username: &str,
        password: &str,
        two_factor_code: &str,
    ) -> Result<SeafileSession, CoreError> {
        let base = normalize_server_url(server_url)?;
        let user = username.trim();
        if user.is_empty() || password.is_empty() {
            return Err(CoreError::Sync(
                "Seafile username/email and password are required".to_string(),
            ));
        }

        let http = build_http_client()?;
        let form = format!(
            "username={}&password={}",
            percent_encode_form(user),
            percent_encode_form(password)
        );
        let mut req = http
            .post(format!("{base}/api2/auth-token/"))
            .header("Content-Type", "application/x-www-form-urlencoded")
            .header("Accept", "application/json")
            .body(form);
        let otp = two_factor_code.trim();
        if !otp.is_empty() {
            req = req.header("X-SEAFILE-OTP", otp);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| CoreError::Sync(format!("Seafile login failed: {e}")))?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(status_error("Seafile auth-token", status, &body));
        }
        let auth: AuthTokenResponse = resp
            .json()
            .await
            .map_err(|e| CoreError::Sync(format!("Seafile auth-token JSON invalid: {e}")))?;
        if auth.token.trim().is_empty() {
            return Err(CoreError::Sync(
                "Seafile returned an empty auth token".to_string(),
            ));
        }

        let mut canonical_user = user.to_string();
        if let Ok(info_resp) = http
            .get(format!("{base}/api2/account/info/"))
            .header("Authorization", format!("Token {}", auth.token))
            .header("Accept", "application/json")
            .send()
            .await
            && info_resp.status().is_success()
            && let Ok(info) = info_resp.json::<AccountInfoResponse>().await
            && let Some(email) = info.email.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
        {
            canonical_user = email;
        }

        let session = SeafileSession {
            server_url: base,
            username: canonical_user,
            token: auth.token,
        };
        let storage = SeafileStorage::new(session.clone())?;
        // Confirm token can list libraries before persisting credentials.
        storage.list_repos().await?;
        save_session(cache_dir, &session)?;
        Ok(session)
    }
}

impl CloudService for SeafileService {
    fn id(&self) -> &'static str {
        "seafile"
    }

    fn display_name(&self) -> &'static str {
        "Seafile"
    }

    fn account(&self, cache_dir: &Path) -> Option<String> {
        load_session(cache_dir).map(|s| {
            let host = s
                .server_url
                .trim_start_matches("https://")
                .trim_start_matches("http://");
            format!("{} @ {host}", s.username)
        })
    }

    fn sign_out(&self, cache_dir: &Path) -> Result<(), CoreError> {
        clear_session(cache_dir)
    }

    fn root_folder_id(&self, cache_dir: &Path) -> Option<String> {
        load_session(cache_dir).map(|_| SEAFILE_ROOT_ID.to_string())
    }

    fn storage(&self, cache_dir: &Path) -> Result<Arc<dyn CloudStorage>, CoreError> {
        let session = load_session(cache_dir)
            .ok_or_else(|| CoreError::Sync("Not signed in to Seafile".to_string()))?;
        Ok(Arc::new(SeafileStorage::new(session)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn url_and_folder_id_helpers() {
        assert_eq!(
            normalize_server_url("https://seafile.example.com/").unwrap(),
            "https://seafile.example.com"
        );
        assert!(normalize_server_url("ftp://seafile.example.com").is_err());

        assert_eq!(encode_folder_id("repo-1", "/chats/"), "repo-1:/chats");
        assert_eq!(
            parse_folder_id("repo-1:/chats/").unwrap(),
            ("repo-1".to_string(), "/chats".to_string())
        );
        assert_eq!(
            parse_folder_id("repo-1:/").unwrap(),
            ("repo-1".to_string(), "/".to_string())
        );
        assert!(parse_folder_id(SEAFILE_ROOT_ID).is_err());
        assert_eq!(join_seafile_path("/", "chats"), "/chats");
        assert_eq!(join_seafile_path("/chats", "a.json"), "/chats/a.json");
        assert_eq!(
            unquote_seafile_link("\"https://seafile.example.com/seafhttp/upload/abc\"").unwrap(),
            "https://seafile.example.com/seafhttp/upload/abc"
        );
    }

    #[test]
    fn multipart_body_contains_fields_and_sanitizes_filename() {
        let body = build_seafile_multipart("BND", "/chats", "a\"b\r\n.json", b"{}");
        let text = String::from_utf8_lossy(&body);
        assert!(text.contains("name=\"parent_dir\"\r\n\r\n/chats\r\n"));
        assert!(text.contains("name=\"replace\"\r\n\r\n1\r\n"));
        assert!(text.contains("filename=\"a_b.json\""));
        assert!(text.contains("\r\n\r\n{}\r\n--BND--\r\n"));
    }

    #[tokio::test]
    async fn seafile_storage_sign_in_and_roundtrip_against_mock_server() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let base_url = format!("http://{addr}");
        let base_clone = base_url.clone();

        let server = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = vec![0u8; 16 * 1024];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let first_line = req.lines().next().unwrap_or("");
                let (status, ctype, body) = if first_line.starts_with("POST /api2/auth-token/") {
                    assert!(req.contains("X-SEAFILE-OTP: 123456") || req.to_lowercase().contains("x-seafile-otp: 123456"));
                    ("200 OK", "application/json", r#"{"token":"tok_abc"}"#.to_string())
                } else if first_line.starts_with("GET /api2/account/info/") {
                    ("200 OK", "application/json", r#"{"email":"user@example.com"}"#.to_string())
                } else if first_line.starts_with("GET /api2/repos/?") || first_line.starts_with("GET /api2/repos/ HTTP") {
                    assert!(req.to_lowercase().contains("authorization: token tok_abc"));
                    (
                        "200 OK",
                        "application/json",
                        r#"[{"id":"r1","name":"Archive","encrypted":false}]"#.to_string(),
                    )
                } else if first_line.starts_with("POST /api2/repos/r1/dir/?p=%2Fchats") || first_line.starts_with("POST /api2/repos/r1/dir/?p=/chats") {
                    ("201 Created", "text/plain", r#""success""#.to_string())
                } else if first_line.starts_with("GET /api2/repos/r1/upload-link/") {
                    ("200 OK", "application/json", format!("\"{base_clone}/seafhttp/upload-api/u1\""))
                } else if first_line.starts_with("POST /seafhttp/upload-api/u1") {
                    assert!(req.contains("hello-seafile"));
                    ("200 OK", "text/plain", r#""fid1""#.to_string())
                } else if first_line.starts_with("GET /api2/repos/r1/dir/?p=/chats") {
                    (
                        "200 OK",
                        "application/json",
                        r#"[{"type":"file","name":"note.json","size":13,"mtime":1700000000}]"#.to_string(),
                    )
                } else if first_line.starts_with("GET /api2/repos/r1/file/") {
                    ("200 OK", "application/json", format!("\"{base_clone}/seafhttp/files/f1\""))
                } else if first_line.starts_with("GET /seafhttp/files/f1") {
                    ("200 OK", "application/octet-stream", "hello-seafile".to_string())
                } else {
                    ("404 Not Found", "text/plain", first_line.to_string())
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });

        let temp = std::env::temp_dir().join(format!("connectome_seafile_test_{}", Uuid::new_v4()));
        fs::create_dir_all(&temp).expect("mkdir");
        let session = SeafileService::sign_in(&temp, &base_url, "user@example.com", "secret", "123456")
            .await
            .expect("sign_in");
        assert_eq!(session.token, "tok_abc");
        let svc = SeafileService;
        assert!(svc.account(&temp).unwrap().contains("user@example.com"));
        let storage = svc.storage(&temp).expect("storage");

        let repos = storage.list(SEAFILE_ROOT_ID).await.expect("list repos");
        assert_eq!(repos.folders.len(), 1);
        assert_eq!(repos.folders[0].id, "r1:/");

        let created = storage.create_folder("r1:/", "chats").await.expect("mkdir");
        assert_eq!(created, "r1:/chats");

        let src = temp.join("note.json");
        fs::write(&src, b"hello-seafile").expect("write src");
        let uploaded = storage
            .upload_file("r1:/chats", "note.json", &src, 1_700_000_000_000)
            .await
            .expect("upload");
        assert_eq!(uploaded.id, "r1:/chats/note.json");

        let listing = storage.list("r1:/chats").await.expect("list dir");
        assert_eq!(listing.files.len(), 1);
        assert_eq!(listing.files[0].name, "note.json");

        let dst = temp.join("downloaded.json");
        storage.download_file(&listing.files[0], &dst).await.expect("download");
        assert_eq!(fs::read(&dst).expect("read dst"), b"hello-seafile");

        server.abort();
        let _ = fs::remove_dir_all(&temp);
    }
}
