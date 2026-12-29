use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::time::Duration;

use chrono::{DateTime, TimeZone, Utc};
use reqwest::header::{AUTHORIZATION, COOKIE, HeaderMap, HeaderValue, ORIGIN, REFERER, USER_AGENT};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::session_identity::{apply_identity, is_same_login};
use super::validate_media_response;
use crate::{
    CHROME_USER_AGENT, ChatDocument, CoreError, parse_deepseek_conversation, write_atomic,
};

const DEEPSEEK_BASE_URL: &str = "https://chat.deepseek.com";
const SESSION_COOKIE_PREFIXES: &[&str] =
    &["ds_session_id"];
const PAGE_SIZE: usize = 20;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeepSeekSessionFile {
    #[serde(default)]
    pub cookie_header: String,
    #[serde(default)]
    pub bearer_token: Option<String>,
    #[serde(default)]
    pub user_agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub source: String,
    #[serde(default, alias = "saved_at")]
    pub updated_at: String,
}

impl DeepSeekSessionFile {
    /// DeepSeek's API only accepts the Bearer `userToken`; cookies alone are not a login.
    pub fn is_authenticated(&self) -> bool {
        self.bearer_token.as_deref().is_some_and(|t| !t.trim().is_empty())
    }

    pub fn effective_label(&self) -> String {
        self.label
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| self.email.as_deref().map(str::trim).filter(|s| !s.is_empty()))
            .unwrap_or("DeepSeek")
            .to_string()
    }
}

#[derive(Debug, Clone, Default)]
pub struct DeepSeekUserInfo {
    pub id: Option<String>,
    pub email: Option<String>,
    pub name: Option<String>,
}

#[derive(Debug, Clone)]
pub struct DeepSeekChatSummary {
    pub external_id: String,
    pub title: String,
    pub updated_at: Option<DateTime<Utc>>,
    pub updated_at_raw: f64,
    pub pinned: bool,
}

pub fn load_deepseek_session_file(local_cache_dir: &Path) -> Option<DeepSeekSessionFile> {
    let path = local_cache_dir.join("deepseek_session.json");
    let bytes = fs::read(&path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub fn save_deepseek_session_file(
    local_cache_dir: &Path,
    cookie_header: &str,
    bearer_token: Option<&str>,
    user_agent: Option<&str>,
    source: &str,
) -> Result<(), String> {
    fs::create_dir_all(local_cache_dir).map_err(|e| e.to_string())?;
    let path = local_cache_dir.join("deepseek_session.json");
    // A different login must not inherit the previous account's email/label.
    let existing = load_deepseek_session_file(local_cache_dir).filter(|e| {
        is_same_login(
            SESSION_COOKIE_PREFIXES,
            (&e.cookie_header, e.bearer_token.as_deref()),
            (cookie_header, bearer_token),
        )
    });
    let data = DeepSeekSessionFile {
        cookie_header: cookie_header.trim().to_string(),
        bearer_token: bearer_token
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        user_agent: user_agent
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        email: existing.as_ref().and_then(|e| e.email.clone()),
        label: existing.and_then(|e| e.label),
        source: source.to_string(),
        updated_at: Utc::now().to_rfc3339(),
    };
    let bytes = serde_json::to_vec_pretty(&data).map_err(|e| e.to_string())?;
    write_atomic(&path, &bytes).map_err(|e| e.to_string())?;
    crate::sync::provider_accounts::sync_active_account_from_legacy_save(
        local_cache_dir,
        "deepseek",
        cookie_header,
        bearer_token,
        user_agent,
        source,
    );
    Ok(())
}

pub fn update_deepseek_session_identity(
    local_cache_dir: &Path,
    email: Option<&str>,
    label: Option<&str>,
) -> bool {
    let Some(mut data) = load_deepseek_session_file(local_cache_dir) else {
        return false;
    };
    let changed = apply_identity(&mut data.email, &mut data.label, email, label);
    if !changed {
        return false;
    }
    let path = local_cache_dir.join("deepseek_session.json");
    serde_json::to_vec_pretty(&data)
        .ok()
        .is_some_and(|bytes| write_atomic(&path, &bytes).is_ok())
}

pub fn remove_deepseek_session_file(local_cache_dir: &Path) -> Result<(), String> {
    if crate::sync::provider_accounts::remove_active_account_from_legacy_logout(
        local_cache_dir,
        "deepseek",
    )? {
        return Ok(());
    }
    let path = local_cache_dir.join("deepseek_session.json");
    if path.exists() {
        fs::remove_file(&path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Extracts the token from the raw `localStorage.userToken` value, which is either
/// `{"value":"<token>",...}`, a JSON string, or the bare token.
pub fn parse_deepseek_user_token(raw: &str) -> Option<String> {
    let token = match serde_json::from_str::<Value>(raw) {
        Ok(Value::String(s)) => s,
        Ok(Value::Object(map)) => map.get("value")?.as_str()?.to_string(),
        Ok(_) => return None,
        Err(_) => raw.to_string(),
    };
    let token = token.trim();
    (!token.is_empty()).then(|| token.to_string())
}

fn is_challenge_body(body: &str) -> bool {
    let lower = body.to_ascii_lowercase();
    lower.contains("cf-challenge")
        || lower.contains("just a moment")
        || lower.contains("aws-waf")
        || lower.contains("captcha")
}

fn parse_unix_secs(secs: f64) -> Option<DateTime<Utc>> {
    if !secs.is_finite() || secs <= 0.0 {
        return None;
    }
    let whole = secs.trunc() as i64;
    let nanos = ((secs.fract()) * 1_000_000_000.0).round() as u32;
    Utc.timestamp_opt(whole, nanos.min(999_999_999)).single()
}

#[derive(Clone)]
pub struct DeepSeekSyncClient {
    http: reqwest::Client,
    http_media: reqwest::Client,
}

impl DeepSeekSyncClient {
    pub fn new(
        cookie_header: &str,
        bearer_token: Option<&str>,
        user_agent: Option<&str>,
    ) -> Result<Self, CoreError> {
        let mut headers = HeaderMap::new();
        let ua = user_agent
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(CHROME_USER_AGENT);
        let ua_header = HeaderValue::from_str(ua)
            .map_err(|e| CoreError::Auth(format!("Некорректный User-Agent: {e}")))?;
        headers.insert(USER_AGENT, ua_header.clone());
        headers.insert(ORIGIN, HeaderValue::from_static(DEEPSEEK_BASE_URL));
        headers.insert(REFERER, HeaderValue::from_static("https://chat.deepseek.com/"));

        let cookie_trimmed = cookie_header.trim();
        if !cookie_trimmed.is_empty() {
            headers.insert(
                COOKIE,
                HeaderValue::from_str(cookie_trimmed)
                    .map_err(|e| CoreError::Auth(format!("Некорректный формат Cookie: {e}")))?,
            );
        }

        if let Some(tok) = bearer_token.map(str::trim).filter(|s| !s.is_empty()) {
            let auth_val = HeaderValue::from_str(&format!("Bearer {tok}"))
                .map_err(|e| CoreError::Auth(format!("Некорректный DeepSeek token: {e}")))?;
            headers.insert(AUTHORIZATION, auth_val);
        }

        let http = reqwest::Client::builder()
            .default_headers(headers)
            .timeout(Duration::from_secs(30))
            .build()?;

        // External signed CDN/OSS URLs must NOT receive DeepSeek cookies or Bearer token,
        // but still need a realistic User-Agent/Referer.
        let mut media_headers = HeaderMap::new();
        media_headers.insert(USER_AGENT, ua_header);
        media_headers.insert(REFERER, HeaderValue::from_static("https://chat.deepseek.com/"));
        let http_media = reqwest::Client::builder()
            .default_headers(media_headers)
            .timeout(Duration::from_secs(45))
            .build()?;

        Ok(Self { http, http_media })
    }

    async fn get_json(&self, url: &str) -> Result<Value, CoreError> {
        let max_attempts = 4u32;
        for attempt in 1..=max_attempts {
            let resp = self.http.get(url).send().await?;
            let status = resp.status();
            let body = resp.text().await?;

            if status.as_u16() == 401 || status.as_u16() == 403 {
                let kind = if is_challenge_body(&body) || status.as_u16() == 403 {
                    "CAPTCHA / проверка безопасности"
                } else {
                    "сессия истекла"
                };
                return Err(CoreError::Auth(format!(
                    "DeepSeek отклонил запрос ({kind}, HTTP {status}). Войдите заново через браузер/WebView."
                )));
            }

            if (status.as_u16() == 429 || matches!(status.as_u16(), 502..=504))
                && attempt < max_attempts
            {
                let delay = (2u64 * (1u64 << (attempt - 1))).clamp(2, 30);
                tokio::time::sleep(Duration::from_secs(delay)).await;
                continue;
            }

            if !status.is_success() {
                return Err(CoreError::Sync(format!(
                    "DeepSeek API вернул HTTP {status}: {}",
                    body.chars().take(200).collect::<String>()
                )));
            }

            let val: Value = serde_json::from_str(&body).map_err(|_| {
                let hint = if is_challenge_body(&body) {
                    "обнаружена CAPTCHA/challenge"
                } else {
                    "получен не-JSON ответ"
                };
                CoreError::Auth(format!(
                    "DeepSeek: {hint}. Войдите заново через браузер/WebView."
                ))
            })?;
            return Ok(val);
        }

        Err(CoreError::Sync(format!(
            "DeepSeek API превысил лимит попыток для {url}"
        )))
    }

    pub async fn fetch_user_info(&self) -> Result<DeepSeekUserInfo, CoreError> {
        let json = self
            .get_json(&format!("{DEEPSEEK_BASE_URL}/api/v0/users/current"))
            .await?;
        let biz = json
            .get("data")
            .and_then(|d| d.get("biz_data"))
            .ok_or_else(|| {
                CoreError::Auth(
                    "DeepSeek /users/current не вернул biz_data — войдите заново.".to_string(),
                )
            })?;
        let id = biz.get("id").and_then(Value::as_str).map(str::to_string);
        let email = biz
            .get("email")
            .or_else(|| biz.get("id_profile").and_then(|p| p.get("email")))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let name = biz
            .get("id_profile")
            .and_then(|p| p.get("name"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        Ok(DeepSeekUserInfo { id, email, name })
    }

    pub async fn list_sessions(&self) -> Result<Vec<DeepSeekChatSummary>, CoreError> {
        self.list_sessions_with_early_stop(|_| false).await
    }

    /// Lists chat sessions ordered by newest first using `lte_cursor.{updated_at,pinned}`.
    /// Deduplicates the 1-item overlap returned by the `<=` cursor.
    pub async fn list_sessions_with_early_stop<S>(
        &self,
        mut should_stop_page: S,
    ) -> Result<Vec<DeepSeekChatSummary>, CoreError>
    where
        S: FnMut(&[DeepSeekChatSummary]) -> bool,
    {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut cursor_updated: Option<f64> = None;
        let mut cursor_pinned = false;

        for _ in 0..200 {
            let url = match cursor_updated {
                Some(ts) => format!(
                    "{DEEPSEEK_BASE_URL}/api/v0/chat_session/fetch_page?count={PAGE_SIZE}&lte_cursor.updated_at={ts}&lte_cursor.pinned={cursor_pinned}"
                ),
                None => format!(
                    "{DEEPSEEK_BASE_URL}/api/v0/chat_session/fetch_page?count={PAGE_SIZE}"
                ),
            };
            let json = self.get_json(&url).await?;
            let biz = json
                .get("data")
                .and_then(|d| d.get("biz_data"))
                .unwrap_or(&Value::Null);
            // DeepSeek reports failures as HTTP 200 without `chat_sessions`. An empty list here
            // would look like a finished history.
            let Some(sessions) = biz.get("chat_sessions").and_then(Value::as_array).cloned()
            else {
                let msg = json.get("msg").and_then(Value::as_str).unwrap_or("нет chat_sessions");
                return Err(match json.get("code").and_then(Value::as_i64) {
                    Some(40001..=40003) => CoreError::Auth(format!(
                        "DeepSeek: сессия истекла ({msg}). Войдите заново через браузер/WebView."
                    )),
                    _ => CoreError::Sync(format!("DeepSeek вернул неожиданный список чатов: {msg}")),
                });
            };
            if sessions.is_empty() {
                break;
            }

            let has_more = biz
                .get("has_more")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let mut page_items = Vec::new();
            let mut last_ts = None;
            let mut last_pinned = false;

            for item in &sessions {
                let Some(id) = item
                    .get("id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    continue;
                };
                let updated_raw = item.get("updated_at").and_then(Value::as_f64).unwrap_or(0.0);
                let pinned = item.get("pinned").and_then(Value::as_bool).unwrap_or(false);
                last_ts = Some(updated_raw);
                last_pinned = pinned;

                if !seen.insert(id.to_string()) {
                    continue;
                }
                let summary = DeepSeekChatSummary {
                    external_id: id.to_string(),
                    title: item
                        .get("title")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("DeepSeek Chat")
                        .to_string(),
                    updated_at: parse_unix_secs(updated_raw),
                    updated_at_raw: updated_raw,
                    pinned,
                };
                page_items.push(summary.clone());
                out.push(summary);
            }

            if !page_items.is_empty() && should_stop_page(&page_items) {
                tracing::info!(
                    total_listed = out.len(),
                    "DeepSeek delta sync early-stop triggered"
                );
                break;
            }

            if !has_more || page_items.is_empty() {
                break;
            }
            let Some(next_ts) = last_ts.filter(|t| *t > 0.0) else {
                break;
            };
            cursor_updated = Some(next_ts);
            cursor_pinned = last_pinned;
            tokio::time::sleep(Duration::from_millis(50)).await;
        }

        Ok(out)
    }

    pub async fn fetch_chat(&self, external_id: &str) -> Result<ChatDocument, CoreError> {
        let url = format!(
            "{DEEPSEEK_BASE_URL}/api/v0/chat/history_messages?chat_session_id={external_id}"
        );
        let raw = self.get_json(&url).await?;
        let mut doc = parse_deepseek_conversation(&raw)?;
        if doc.external_id == "unknown" {
            doc.external_id = external_id.to_string();
            doc.id = format!("deepseek_{external_id}");
            doc.source_url = Some(format!("{DEEPSEEK_BASE_URL}/a/chat/s/{external_id}"));
            doc.refresh_content_hash()?;
        }
        Ok(doc)
    }

    /// Downloads a resolved DeepSeek file URL, sending cookies/Bearer token only to
    /// `*.deepseek.com` and using `http_media` (with User-Agent, no credentials) for external CDNs.
    pub async fn download_direct_url(
        &self,
        url: &str,
    ) -> Result<Option<(Vec<u8>, String)>, CoreError> {
        let parsed = reqwest::Url::parse(url)
            .map_err(|e| CoreError::Sync(format!("Некорректный URL файла DeepSeek: {e}")))?;
        let is_ds_host = parsed
            .host_str()
            .is_some_and(|h| h == "chat.deepseek.com" || h.ends_with(".deepseek.com"));
        let is_ds_api = is_ds_host && parsed.path().starts_with("/api/");

        let resp = if is_ds_host {
            self.http.get(url).send().await?
        } else {
            self.http_media.get(url).send().await?
        };
        let status = resp.status();
        if status.as_u16() == 404 || status.as_u16() == 410 {
            return Ok(None);
        }
        if !status.is_success() {
            return Err(CoreError::Sync(format!(
                "Ошибка скачивания файла DeepSeek ({}): HTTP {status}",
                parsed.host_str().unwrap_or("unknown")
            )));
        }
        let mime = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("application/octet-stream")
            .split(';')
            .next()
            .unwrap_or("application/octet-stream")
            .trim()
            .to_string();
        let bytes = resp.bytes().await?.to_vec();
        validate_media_response(url, &mime, &bytes)?;

        // DeepSeek's API returns HTTP 200 JSON envelopes for errors (e.g. FILE_NOT_FOUND / expired token).
        if is_ds_api
            && mime.to_ascii_lowercase().contains("json")
            && let Ok(env) = serde_json::from_slice::<Value>(&bytes)
            && let Some(code) = env.get("code").and_then(Value::as_i64)
            && code != 0
        {
            let msg = env.get("msg").and_then(Value::as_str).unwrap_or("ошибка API");
            if matches!(code, 40001..=40003) {
                return Err(CoreError::Auth(format!(
                    "DeepSeek: сессия истекла при скачивании файла ({msg})."
                )));
            }
            if is_deepseek_file_not_found_msg(msg) {
                return Ok(None);
            }
            return Err(CoreError::Sync(format!(
                "DeepSeek API вернул ошибку при скачивании файла (code={code}): {msg}"
            )));
        }

        Ok(Some((bytes, mime)))
    }

    /// Tries to resolve and download a DeepSeek uploaded file via `/api/v0/file/preview`
    /// (falling back to `/api/v0/file/fetch_files`). Returns `Ok(None)` only when the file was
    /// genuinely removed/expired on DeepSeek's side (`FILE_NOT_FOUND`, empty result, or HTTP 404/410).
    pub async fn download_file(
        &self,
        file_id: &str,
        chat_session_id: &str,
    ) -> Result<Option<(Vec<u8>, String)>, CoreError> {
        let preview_url = format!(
            "{DEEPSEEK_BASE_URL}/api/v0/file/preview?file_id={}&chat_session_id={}",
            urlencoding_simple(file_id),
            urlencoding_simple(chat_session_id),
        );
        let mut resolved_url: Option<String> = None;
        let mut last_api_error: Option<CoreError> = None;

        match self.get_json(&preview_url).await {
            Ok(json) => match parse_deepseek_file_biz_response(&json, Some(file_id)) {
                Ok(url) => resolved_url = url,
                Err(e @ CoreError::Auth(_)) => return Err(e),
                Err(e) => last_api_error = Some(e),
            },
            Err(e @ CoreError::Auth(_)) => return Err(e),
            Err(e) => {
                tracing::debug!(file_id, error = %e, "DeepSeek /file/preview failed, trying /file/fetch_files");
                last_api_error = Some(e);
            }
        }

        if resolved_url.is_none() {
            let fetch_url = format!(
                "{DEEPSEEK_BASE_URL}/api/v0/file/fetch_files?file_ids={}",
                urlencoding_simple(file_id),
            );
            match self.get_json(&fetch_url).await {
                Ok(json) => match parse_deepseek_file_biz_response(&json, Some(file_id)) {
                    Ok(url) => resolved_url = url,
                    Err(e @ CoreError::Auth(_)) => return Err(e),
                    Err(e) => last_api_error = Some(e),
                },
                Err(e @ CoreError::Auth(_)) => return Err(e),
                Err(e) => {
                    tracing::debug!(file_id, error = %e, "DeepSeek /file/fetch_files failed");
                    last_api_error = Some(e);
                }
            }
        }

        let Some(dl_url) = resolved_url else {
            if let Some(err) = last_api_error {
                return Err(err);
            }
            return Ok(None);
        };

        self.download_direct_url(&dl_url).await
    }
}

fn is_deepseek_file_not_found_msg(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    if lower.contains("token") || lower.contains("auth") || lower.contains("login") {
        return false;
    }
    lower.contains("not_found")
        || lower.contains("not found")
        || lower.contains("deleted")
        || lower.contains("expired")
        || lower.contains("no such file")
}

fn parse_deepseek_file_biz_response(
    json: &Value,
    target_file_id: Option<&str>,
) -> Result<Option<String>, CoreError> {
    if let Some(code) = json.get("code").and_then(Value::as_i64)
        && code != 0
    {
        let msg = json.get("msg").and_then(Value::as_str).unwrap_or("");
        if matches!(code, 40001..=40003) {
            return Err(CoreError::Auth(format!(
                "DeepSeek: сессия истекла ({msg}). Войдите заново."
            )));
        }
        if is_deepseek_file_not_found_msg(msg) {
            return Ok(None);
        }
        return Err(CoreError::Sync(format!(
            "DeepSeek file API вернул code={code}: {msg}"
        )));
    }
    let biz = json.get("data").and_then(|d| d.get("biz_data"));
    if let Some(url) = extract_deepseek_file_url(biz) {
        return Ok(Some(url));
    }
    if let Some(files) = biz.and_then(|b| b.get("files")).and_then(Value::as_array) {
        let matched = target_file_id.and_then(|tid| {
            files.iter().find(|f| {
                f.get("id")
                    .or_else(|| f.get("file_id"))
                    .and_then(|v| match v {
                        Value::String(s) => Some(s.as_str() == tid),
                        Value::Number(n) => Some(n.to_string() == tid),
                        _ => None,
                    })
                    .unwrap_or(false)
            })
        });
        if let Some(url) = matched.and_then(|f| extract_deepseek_file_url(Some(f))) {
            return Ok(Some(url));
        }
        if let Some(url) = files.iter().find_map(|f| extract_deepseek_file_url(Some(f))) {
            return Ok(Some(url));
        }
    }
    Ok(None)
}

fn normalize_deepseek_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
        Some(trimmed.to_string())
    } else if trimmed.starts_with('/') && !trimmed.starts_with("//") {
        Some(format!("{DEEPSEEK_BASE_URL}{trimmed}"))
    } else {
        None
    }
}

fn extract_deepseek_file_url(val: Option<&Value>) -> Option<String> {
    let v = val?;
    for key in ["download_url", "file_url", "url", "preview_url", "signed_url"] {
        if let Some(u) = v
            .get(key)
            .and_then(Value::as_str)
            .and_then(normalize_deepseek_url)
        {
            return Some(u);
        }
    }
    for nested_key in ["file", "file_info", "data"] {
        if let Some(nested) = v.get(nested_key)
            && nested.is_object()
            && let Some(u) = extract_deepseek_file_url(Some(nested))
        {
            return Some(u);
        }
    }
    None
}

fn urlencoding_simple(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn extracts_nested_and_relative_deepseek_file_urls() {
        assert_eq!(
            extract_deepseek_file_url(Some(&json!({ "download_url": "https://cdn.example.com/a.png" }))),
            Some("https://cdn.example.com/a.png".to_string())
        );
        assert_eq!(
            extract_deepseek_file_url(Some(&json!({ "file_info": { "url": "/api/v0/file/raw?id=1" } }))),
            Some("https://chat.deepseek.com/api/v0/file/raw?id=1".to_string())
        );
        assert_eq!(
            extract_deepseek_file_url(Some(&json!({ "file": { "preview_url": "https://oss.example.com/b.pdf" } }))),
            Some("https://oss.example.com/b.pdf".to_string())
        );
    }

    #[test]
    fn parses_deepseek_file_biz_responses_without_swallowing_errors() {
        // Matches target_file_id in files array
        let ok_list = json!({
            "code": 0,
            "data": {
                "biz_data": {
                    "files": [
                        { "id": "other", "download_url": "https://cdn.example.com/other.png" },
                        { "id": "target", "download_url": "https://cdn.example.com/target.png" }
                    ]
                }
            }
        });
        assert_eq!(
            parse_deepseek_file_biz_response(&ok_list, Some("target")).unwrap(),
            Some("https://cdn.example.com/target.png".to_string())
        );

        // Genuine not found -> Ok(None)
        let nf = json!({ "code": 40010, "msg": "FILE_NOT_FOUND" });
        assert_eq!(parse_deepseek_file_biz_response(&nf, Some("x")).unwrap(), None);

        // Expired token -> Auth error (never disguised as missing file)
        let auth_err = json!({ "code": 40003, "msg": "token expired" });
        assert!(matches!(
            parse_deepseek_file_biz_response(&auth_err, Some("x")),
            Err(CoreError::Auth(_))
        ));

        // Unexpected API failure -> Sync error
        let api_err = json!({ "code": 50099, "msg": "internal error" });
        assert!(matches!(
            parse_deepseek_file_biz_response(&api_err, Some("x")),
            Err(CoreError::Sync(_))
        ));
    }
}
