use std::fs;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use chrono::DateTime;
use reqwest::Method;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{CoreError, write_atomic};

use super::{
    BoxFuture, CloudService, CloudStorage, RemoteFile, RemoteFileRef, RemoteFolder, RemoteListing,
    UploadedFile,
};

const WEBDAV_SESSION_FILE: &str = "webdav_session.json";
const NEXTCLOUD_SESSION_FILE: &str = "nextcloud_session.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebDavSession {
    pub base_url: String,
    pub username: String,
    pub password: String,
    #[serde(default = "default_root")]
    pub root_path: String,
}

fn default_root() -> String {
    "/".to_string()
}

fn normalize_root_path(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.is_empty() || trimmed == "/" {
        return "/".to_string();
    }
    let clean = trimmed.trim_matches('/');
    format!("/{clean}/")
}

fn normalize_base_url(raw: &str, is_nextcloud: bool, username: &str) -> Result<String, CoreError> {
    let trimmed = raw.trim().trim_end_matches('/');
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return Err(CoreError::Sync(
            "WebDAV URL must start with http:// or https://".to_string(),
        ));
    }
    if is_nextcloud && !trimmed.contains("/remote.php/dav/") {
        let user_enc = percent_encode_segment(username.trim());
        Ok(format!("{trimmed}/remote.php/dav/files/{user_enc}"))
    } else {
        Ok(trimmed.to_string())
    }
}

fn percent_encode_segment(seg: &str) -> String {
    let mut out = String::with_capacity(seg.len());
    for b in seg.bytes() {
        let safe = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~');
        if safe {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((h << 4) | l);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn join_child_path(parent: &str, name: &str, is_dir: bool) -> String {
    let p = normalize_root_path(parent);
    let seg = name.trim_matches('/');
    if seg.is_empty() {
        return p;
    }
    if is_dir {
        format!("{p}{seg}/")
    } else {
        format!("{p}{seg}")
    }
}

fn build_request_url(base_url: &str, rel_path: &str) -> String {
    let base = base_url.trim_end_matches('/');
    let trimmed = rel_path.trim_matches('/');
    if trimmed.is_empty() {
        return format!("{base}/");
    }
    let encoded: Vec<String> = trimmed
        .split('/')
        .filter(|s| !s.is_empty())
        .map(percent_encode_segment)
        .collect();
    let suffix = if rel_path.ends_with('/') { "/" } else { "" };
    format!("{base}/{}{suffix}", encoded.join("/"))
}

fn extract_tag_inner<'a>(xml: &'a str, local_name: &str) -> Option<&'a str> {
    let lower = xml.to_ascii_lowercase();
    let needle = local_name.to_ascii_lowercase();
    let mut offset = 0usize;
    while let Some(lt_rel) = lower[offset..].find('<') {
        let lt = offset + lt_rel;
        let rest = &lower[lt + 1..];
        if rest.starts_with('/') || rest.starts_with('?') || rest.starts_with('!') {
            offset = lt + 1;
            continue;
        }
        let Some(gt_rel) = rest.find('>') else {
            break;
        };
        let tag_header = &rest[..gt_rel];
        let is_self_closing = tag_header.trim_end().ends_with('/');
        let tag_name = tag_header
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim_end_matches('/');
        let tag_local = tag_name.rsplit(':').next().unwrap_or(tag_name);
        if tag_local == needle {
            if is_self_closing {
                return Some("");
            }
            let content_start = lt + 1 + gt_rel + 1;
            let close_pat = format!("</{tag_name}>");
            if let Some(end_rel) = lower[content_start..].find(&close_pat) {
                return Some(&xml[content_start..content_start + end_rel]);
            }
            // Fallback: match closing tag with any prefix
            let close_local = format!(":{needle}>");
            if let Some(end_rel) = lower[content_start..].find(&close_local)
                && let Some(slash_pos) = lower[content_start..content_start + end_rel].rfind("</")
            {
                return Some(&xml[content_start..content_start + slash_pos]);
            }
            return None;
        }
        offset = lt + 1;
    }
    None
}

fn split_dav_responses(xml: &str) -> Vec<&str> {
    let lower = xml.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut cursor = 0usize;
    while let Some(lt_rel) = lower[cursor..].find('<') {
        let lt = cursor + lt_rel;
        let rest = &lower[lt + 1..];
        let Some(gt_rel) = rest.find('>') else {
            break;
        };
        let header = &rest[..gt_rel];
        if !header.starts_with('/') && !header.starts_with('?') && !header.starts_with('!') {
            let tag_name = header.split_whitespace().next().unwrap_or("");
            let local = tag_name.rsplit(':').next().unwrap_or(tag_name);
            if local == "response" {
                let close_pat = format!("</{tag_name}>");
                let body_start = lt + 1 + gt_rel + 1;
                if let Some(end_rel) = lower[body_start..].find(&close_pat) {
                    out.push(&xml[body_start..body_start + end_rel]);
                    cursor = body_start + end_rel + close_pat.len();
                    continue;
                }
            }
        }
        cursor = lt + 1;
    }
    out
}

fn xml_unescape(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

fn base_path_prefix(base_url: &str) -> String {
    // Extract path component from http(s)://host[:port]/path
    let without_scheme = base_url
        .strip_prefix("https://")
        .or_else(|| base_url.strip_prefix("http://"))
        .unwrap_or(base_url);
    match without_scheme.find('/') {
        Some(idx) => without_scheme[idx..].trim_end_matches('/').to_string(),
        None => String::new(),
    }
}

fn parse_propfind_xml(xml: &str, base_url: &str, requested_folder: &str) -> RemoteListing {
    let mut listing = RemoteListing::default();
    let req_norm = normalize_root_path(requested_folder);
    let prefix = base_path_prefix(base_url);

    for resp_xml in split_dav_responses(xml) {
        let Some(href_raw) = extract_tag_inner(resp_xml, "href") else {
            continue;
        };
        let href_unescaped = xml_unescape(href_raw.trim());
        // Strip scheme+host if server returned absolute URL
        let href_path = if href_unescaped.starts_with("http://")
            || href_unescaped.starts_with("https://")
        {
            let rest = href_unescaped
                .strip_prefix("https://")
                .or_else(|| href_unescaped.strip_prefix("http://"))
                .unwrap_or(&href_unescaped);
            match rest.find('/') {
                Some(i) => &rest[i..],
                None => "/",
            }
        } else {
            href_unescaped.as_str()
        };
        let decoded_path = percent_decode(href_path);
        let rel = if !prefix.is_empty() && decoded_path.starts_with(&prefix) {
            &decoded_path[prefix.len()..]
        } else {
            decoded_path.as_str()
        };
        let rel_dir_norm = normalize_root_path(rel);
        if rel_dir_norm == req_norm {
            // Skip self entry returned by Depth: 1
            continue;
        }
        let is_collection = extract_tag_inner(resp_xml, "resourcetype")
            .is_some_and(|rt| rt.to_ascii_lowercase().contains("collection"));
        let trimmed = rel.trim_matches('/');
        let Some(name) = trimmed.rsplit('/').next().filter(|n| !n.is_empty()) else {
            continue;
        };

        if is_collection {
            listing.folders.push(RemoteFolder {
                id: rel_dir_norm,
                name: name.to_string(),
            });
        } else {
            let size = extract_tag_inner(resp_xml, "getcontentlength")
                .and_then(|s| s.trim().parse::<u64>().ok())
                .unwrap_or(0);
            let last_modified_ms = extract_tag_inner(resp_xml, "getlastmodified")
                .and_then(|s| DateTime::parse_from_rfc2822(s.trim()).ok())
                .map(|dt| dt.timestamp_millis())
                .unwrap_or(0);
            let id = format!("/{trimmed}");
            listing.files.push(RemoteFile {
                id: id.clone(),
                name: name.to_string(),
                size,
                last_modified_ms,
                hash: None,
                file_ref: RemoteFileRef::Opaque { id },
            });
        }
    }

    listing
}

pub fn load_webdav_session(cache_dir: &Path, filename: &str) -> Option<WebDavSession> {
    let bytes = fs::read(cache_dir.join(filename)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub fn save_webdav_session(
    cache_dir: &Path,
    filename: &str,
    session: &WebDavSession,
) -> Result<(), CoreError> {
    let bytes = serde_json::to_vec_pretty(session)?;
    write_atomic(&cache_dir.join(filename), &bytes)
}

pub fn clear_webdav_session(cache_dir: &Path, filename: &str) -> Result<(), CoreError> {
    let path = cache_dir.join(filename);
    if path.exists() {
        fs::remove_file(path)?;
    }
    Ok(())
}

pub struct WebDavStorage {
    http: reqwest::Client,
    session: WebDavSession,
}

impl WebDavStorage {
    pub fn new(session: WebDavSession) -> Result<Self, CoreError> {
        let http = reqwest::Client::builder()
            .build()
            .map_err(|e| CoreError::Sync(format!("HTTP client init failed: {e}")))?;
        Ok(Self { http, session })
    }

    fn req(&self, method: Method, rel_path: &str) -> reqwest::RequestBuilder {
        let url = build_request_url(&self.session.base_url, rel_path);
        self.http
            .request(method, url)
            .basic_auth(&self.session.username, Some(&self.session.password))
    }
}

impl CloudStorage for WebDavStorage {
    fn list<'a>(&'a self, folder_id: &'a str) -> BoxFuture<'a, Result<RemoteListing, CoreError>> {
        Box::pin(async move {
            let propfind = Method::from_bytes(b"PROPFIND")
                .map_err(|e| CoreError::Sync(format!("Invalid PROPFIND method: {e}")))?;
            let folder = normalize_root_path(folder_id);
            let body = r#"<?xml version="1.0" encoding="utf-8"?><d:propfind xmlns:d="DAV:"><d:prop><d:resourcetype/><d:getcontentlength/><d:getlastmodified/><d:getetag/></d:prop></d:propfind>"#;
            let resp = self
                .req(propfind, &folder)
                .header("Depth", "1")
                .header("Content-Type", "application/xml; charset=utf-8")
                .body(body)
                .send()
                .await
                .map_err(|e| CoreError::Sync(format!("WebDAV PROPFIND failed: {e}")))?;
            let status = resp.status();
            if !(status.is_success() || status.as_u16() == 207) {
                return Err(CoreError::Sync(format!(
                    "WebDAV PROPFIND returned HTTP {}",
                    status.as_u16()
                )));
            }
            let xml = resp
                .text()
                .await
                .map_err(|e| CoreError::Sync(format!("WebDAV PROPFIND read failed: {e}")))?;
            Ok(parse_propfind_xml(&xml, &self.session.base_url, &folder))
        })
    }

    fn create_folder<'a>(
        &'a self,
        parent_id: &'a str,
        name: &'a str,
    ) -> BoxFuture<'a, Result<String, CoreError>> {
        Box::pin(async move {
            let mkcol = Method::from_bytes(b"MKCOL")
                .map_err(|e| CoreError::Sync(format!("Invalid MKCOL method: {e}")))?;
            let target = join_child_path(parent_id, name, true);
            let resp = self
                .req(mkcol, &target)
                .send()
                .await
                .map_err(|e| CoreError::Sync(format!("WebDAV MKCOL failed: {e}")))?;
            let code = resp.status().as_u16();
            if resp.status().is_success() || code == 405 {
                Ok(target)
            } else {
                Err(CoreError::Sync(format!(
                    "WebDAV MKCOL returned HTTP {code} for {target}"
                )))
            }
        })
    }

    fn ensure_folder_path<'a>(
        &'a self,
        parent_id: &'a str,
        segments: &'a [String],
    ) -> BoxFuture<'a, Result<String, CoreError>> {
        Box::pin(async move {
            let mut current = normalize_root_path(parent_id);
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
            let target = join_child_path(parent_id, name, false);
            let resp = self
                .req(Method::PUT, &target)
                .body(bytes)
                .send()
                .await
                .map_err(|e| CoreError::Sync(format!("WebDAV PUT failed: {e}")))?;
            if !resp.status().is_success() {
                return Err(CoreError::Sync(format!(
                    "WebDAV PUT returned HTTP {} for {target}",
                    resp.status().as_u16()
                )));
            }
            Ok(UploadedFile {
                id: target,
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
            let rel = match &file.file_ref {
                RemoteFileRef::Opaque { id } => id.as_str(),
                _ => file.id.as_str(),
            };
            let resp = self
                .req(Method::GET, rel)
                .send()
                .await
                .map_err(|e| CoreError::Sync(format!("WebDAV GET failed: {e}")))?;
            if !resp.status().is_success() {
                return Err(CoreError::Sync(format!(
                    "WebDAV GET returned HTTP {} for {rel}",
                    resp.status().as_u16()
                )));
            }
            let bytes = resp
                .bytes()
                .await
                .map_err(|e| CoreError::Sync(format!("WebDAV GET body failed: {e}")))?;
            write_atomic(dest_path, &bytes)
        })
    }

    fn trash_file<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<(), CoreError>> {
        Box::pin(async move {
            let resp = self
                .req(Method::DELETE, id)
                .send()
                .await
                .map_err(|e| CoreError::Sync(format!("WebDAV DELETE failed: {e}")))?;
            let code = resp.status().as_u16();
            if resp.status().is_success() || code == 404 {
                Ok(())
            } else {
                Err(CoreError::Sync(format!(
                    "WebDAV DELETE returned HTTP {code} for {id}"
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

pub struct WebDavService {
    is_nextcloud: bool,
}

impl WebDavService {
    pub const fn webdav() -> Self {
        Self { is_nextcloud: false }
    }

    pub const fn nextcloud() -> Self {
        Self { is_nextcloud: true }
    }

    fn session_file(&self) -> &'static str {
        if self.is_nextcloud {
            NEXTCLOUD_SESSION_FILE
        } else {
            WEBDAV_SESSION_FILE
        }
    }

    pub async fn sign_in(
        &self,
        cache_dir: &Path,
        base_url: &str,
        username: &str,
        password: &str,
        root_path: &str,
    ) -> Result<WebDavSession, CoreError> {
        let normalized_url = normalize_base_url(base_url, self.is_nextcloud, username)?;
        let session = WebDavSession {
            base_url: normalized_url,
            username: username.trim().to_string(),
            password: password.to_string(),
            root_path: normalize_root_path(root_path),
        };
        let storage = WebDavStorage::new(session.clone())?;
        // Verify credentials & endpoint with a shallow PROPFIND.
        let _ = storage.list(&session.root_path).await?;
        save_webdav_session(cache_dir, self.session_file(), &session)?;
        Ok(session)
    }
}

impl CloudService for WebDavService {
    fn id(&self) -> &'static str {
        if self.is_nextcloud {
            "nextcloud"
        } else {
            "webdav"
        }
    }

    fn display_name(&self) -> &'static str {
        if self.is_nextcloud {
            "Nextcloud"
        } else {
            "WebDAV"
        }
    }

    fn account(&self, cache_dir: &Path) -> Option<String> {
        load_webdav_session(cache_dir, self.session_file()).map(|s| s.username)
    }

    fn sign_out(&self, cache_dir: &Path) -> Result<(), CoreError> {
        clear_webdav_session(cache_dir, self.session_file())
    }

    fn root_folder_id(&self, cache_dir: &Path) -> Option<String> {
        load_webdav_session(cache_dir, self.session_file()).map(|s| s.root_path)
    }

    fn storage(&self, cache_dir: &Path) -> Result<Arc<dyn CloudStorage>, CoreError> {
        let session = load_webdav_session(cache_dir, self.session_file())
            .ok_or_else(|| CoreError::Sync(format!("Not signed in to {}", self.display_name())))?;
        Ok(Arc::new(WebDavStorage::new(session)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::Mutex;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn nextcloud_url_normalization_appends_dav_prefix() {
        let url = normalize_base_url("https://cloud.example.com/", true, "alice smith")
            .expect("normalized");
        assert_eq!(
            url,
            "https://cloud.example.com/remote.php/dav/files/alice%20smith"
        );
    }

    #[test]
    fn parse_propfind_extracts_folders_and_files_and_skips_self() {
        let xml = r#"<?xml version="1.0"?>
        <D:multistatus xmlns:D="DAV:">
          <D:response>
            <D:href>/dav/connectome/</D:href>
            <D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop></D:propstat>
          </D:response>
          <D:response>
            <D:href>/dav/connectome/chats/</D:href>
            <D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop></D:propstat>
          </D:response>
          <D:response>
            <D:href>/dav/connectome/manifest.json</D:href>
            <D:propstat><D:prop>
              <D:resourcetype/>
              <D:getcontentlength>42</D:getcontentlength>
              <D:getlastmodified>Wed, 21 Oct 2015 07:28:00 GMT</D:getlastmodified>
            </D:prop></D:propstat>
          </D:response>
        </D:multistatus>"#;

        let listing = parse_propfind_xml(xml, "http://127.0.0.1:9999/dav", "/connectome/");
        assert_eq!(listing.folders.len(), 1);
        assert_eq!(listing.folders[0].name, "chats");
        assert_eq!(listing.folders[0].id, "/connectome/chats/");
        assert_eq!(listing.files.len(), 1);
        assert_eq!(listing.files[0].name, "manifest.json");
        assert_eq!(listing.files[0].size, 42);
        assert!(listing.files[0].last_modified_ms > 0);
    }

    #[tokio::test]
    async fn webdav_storage_roundtrip_against_mock_server() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let files: Arc<Mutex<BTreeMap<String, Vec<u8>>>> = Arc::new(Mutex::new(BTreeMap::new()));
        let files_srv = files.clone();

        let server = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let store = files_srv.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 4096];
                    let header_end = loop {
                        let Ok(n) = sock.read(&mut tmp).await else {
                            return;
                        };
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            break pos + 4;
                        }
                    };
                    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
                    let mut lines = head.lines();
                    let first = lines.next().unwrap_or("");
                    let mut parts = first.split_whitespace();
                    let method = parts.next().unwrap_or("");
                    let path = parts.next().unwrap_or("/").to_string();
                    let content_len: usize = head
                        .lines()
                        .find_map(|l| {
                            let lower = l.to_ascii_lowercase();
                            lower
                                .strip_prefix("content-length:")
                                .and_then(|v| v.trim().parse().ok())
                        })
                        .unwrap_or(0);
                    let mut body = buf[header_end..].to_vec();
                    while body.len() < content_len {
                        let Ok(n) = sock.read(&mut tmp).await else {
                            return;
                        };
                        if n == 0 {
                            break;
                        }
                        body.extend_from_slice(&tmp[..n]);
                    }
                    body.truncate(content_len);

                    let (status, resp_body) = match method {
                        "MKCOL" => ("201 Created", Vec::new()),
                        "PUT" => {
                            if let Ok(mut g) = store.lock() {
                                g.insert(path.clone(), body);
                            }
                            ("201 Created", Vec::new())
                        }
                        "GET" => {
                            let found = store.lock().ok().and_then(|g| g.get(&path).cloned());
                            match found {
                                Some(b) => ("200 OK", b),
                                None => ("404 Not Found", Vec::new()),
                            }
                        }
                        "DELETE" => {
                            if let Ok(mut g) = store.lock() {
                                g.remove(&path);
                            }
                            ("204 No Content", Vec::new())
                        }
                        "PROPFIND" => {
                            let xml = r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:"><d:response><d:href>/dav/chats/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></D:prop></d:propstat></d:response><d:response><d:href>/dav/chats/hello.txt</d:href><d:propstat><d:prop><d:resourcetype/><d:getcontentlength>11</d:getcontentlength></d:prop></d:propstat></d:response></d:multistatus>"#;
                            ("207 Multi-Status", xml.as_bytes().to_vec())
                        }
                        _ => ("405 Method Not Allowed", Vec::new()),
                    };
                    let resp = format!(
                        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        resp_body.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.write_all(&resp_body).await;
                });
            }
        });

        let session = WebDavSession {
            base_url: format!("http://{addr}/dav"),
            username: "u".to_string(),
            password: "p".to_string(),
            root_path: "/".to_string(),
        };
        let storage = WebDavStorage::new(session).expect("storage");
        let dir = storage
            .ensure_folder_path("/", &["chats".to_string()])
            .await
            .expect("ensure_folder_path");
        assert_eq!(dir, "/chats/");

        let tmp_dir =
            std::env::temp_dir().join(format!("connectome-webdav-{}", uuid::Uuid::new_v4()));
        let _ = fs::create_dir_all(&tmp_dir);
        let src = tmp_dir.join("hello.txt");
        let dst = tmp_dir.join("downloaded.txt");
        let _ = fs::write(&src, b"hello world");

        let hash = storage.hash_file(&src).expect("hash");
        assert_eq!(hash.len(), 64);

        let uploaded = storage
            .upload_file(&dir, "hello.txt", &src, 12345)
            .await
            .expect("upload");
        assert_eq!(uploaded.id, "/chats/hello.txt");

        let listing = storage.list(&dir).await.expect("list");
        assert_eq!(listing.files.len(), 1);
        assert_eq!(listing.files[0].name, "hello.txt");

        storage
            .download_file(&listing.files[0], &dst)
            .await
            .expect("download");
        assert_eq!(fs::read(&dst).expect("read"), b"hello world");

        storage.trash_file(&uploaded.id).await.expect("delete");
        assert!(files.lock().expect("lock").is_empty());

        let _ = fs::remove_dir_all(tmp_dir);
        server.abort();
    }
}
