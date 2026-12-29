use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Utc};
use reqwest::header::{AUTHORIZATION, COOKIE, HeaderMap, HeaderValue, ORIGIN, REFERER, USER_AGENT};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::Mutex;
use tokio::time::Instant;

use super::session_identity::{apply_identity, is_same_login};
use crate::{
    CHROME_USER_AGENT, ChatGptChatSummary, CoreError, ParsedChatGptConversation,
    parse_chatgpt_conversation, parse_chatgpt_conversation_list, write_atomic,
};

use super::validate_media_response;

const CHATGPT_BASE_URL: &str = "https://chatgpt.com";
const SESSION_COOKIE_PREFIXES: &[&str] =
    &["__Secure-next-auth.session-token", "next-auth.session-token"];
const PAGE_SIZE: usize = 100;
const DEFAULT_MIN_REQUEST_INTERVAL_MS: u64 = 450;
const MAX_REQUEST_INTERVAL_MS: u64 = 1_500;
const RECOVERY_SUCCESS_THRESHOLD: u32 = 10;
const RECOVERY_STEP_MS: u64 = 150;
const RATE_LIMIT_MAX_ATTEMPTS: u32 = 4;
const RATE_LIMIT_BASE_BACKOFF_SECS: u64 = 4;
const RATE_LIMIT_MAX_BACKOFF_SECS: u64 = 60;
const TRANSIENT_MAX_BACKOFF_SECS: u64 = 45;

struct ChatGptRateLimiter {
    base_interval_ms: u64,
    min_interval_ms: AtomicU64,
    max_interval_ms: u64,
    consecutive_ok: std::sync::atomic::AtomicU32,
    cooldown_until_ms: AtomicU64,
    next_slot: Mutex<Option<Instant>>,
}

impl ChatGptRateLimiter {
    fn new(min_interval_ms: u64, max_interval_ms: u64) -> Self {
        Self {
            base_interval_ms: min_interval_ms,
            min_interval_ms: AtomicU64::new(min_interval_ms),
            max_interval_ms: max_interval_ms.max(min_interval_ms),
            consecutive_ok: std::sync::atomic::AtomicU32::new(0),
            cooldown_until_ms: AtomicU64::new(0),
            next_slot: Mutex::new(None),
        }
    }

    fn now_epoch_ms() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64
    }

    fn cooldown_remaining_secs(&self) -> Option<u64> {
        let now_ms = Self::now_epoch_ms();
        let until_ms = self.cooldown_until_ms.load(Ordering::Acquire);
        if until_ms > now_ms {
            Some((until_ms - now_ms).div_ceil(1000))
        } else {
            None
        }
    }

    async fn acquire_slot(&self) {
        loop {
            let now_ms = Self::now_epoch_ms();
            let until_ms = self.cooldown_until_ms.load(Ordering::Acquire);
            if until_ms > now_ms {
                let wait_ms = (until_ms - now_ms).min(RATE_LIMIT_MAX_BACKOFF_SECS * 1000);
                tokio::time::sleep(Duration::from_millis(wait_ms)).await;
                continue;
            }

            let sleep_for = {
                let mut next = self.next_slot.lock().await;
                let now = Instant::now();
                let scheduled = match *next {
                    Some(t) if t > now => t,
                    _ => now,
                };
                let interval = Duration::from_millis(self.min_interval_ms.load(Ordering::Acquire));
                *next = Some(scheduled + interval);
                scheduled.saturating_duration_since(now)
            };

            if !sleep_for.is_zero() {
                tokio::time::sleep(sleep_for).await;
            }

            // Re-check cooldown after waking in case another in-flight request hit 429.
            if self.cooldown_until_ms.load(Ordering::Acquire) <= Self::now_epoch_ms() {
                break;
            }
        }
    }

    fn record_rate_limit(&self, wait: Duration) -> bool {
        self.consecutive_ok.store(0, Ordering::Release);
        let now_ms = Self::now_epoch_ms();
        let target_ms = now_ms.saturating_add(wait.as_millis() as u64);
        let prev_until = self.cooldown_until_ms.fetch_max(target_ms, Ordering::AcqRel);
        let new_wave = prev_until <= now_ms;
        if new_wave {
            // Multiplicatively slow down once per rate-limit wave (AIMD).
            let _ = self.min_interval_ms.fetch_update(
                Ordering::AcqRel,
                Ordering::Acquire,
                |cur| {
                    let next = cur.saturating_mul(2).clamp(cur, self.max_interval_ms);
                    (next != cur).then_some(next)
                },
            );
        }
        new_wave
    }

    fn record_success(&self) {
        if self.min_interval_ms.load(Ordering::Acquire) <= self.base_interval_ms {
            return;
        }
        let ok = self.consecutive_ok.fetch_add(1, Ordering::AcqRel) + 1;
        if ok >= RECOVERY_SUCCESS_THRESHOLD {
            self.consecutive_ok.store(0, Ordering::Release);
            let _ = self.min_interval_ms.fetch_update(
                Ordering::AcqRel,
                Ordering::Acquire,
                |cur| {
                    let next = cur
                        .saturating_sub(RECOVERY_STEP_MS)
                        .max(self.base_interval_ms);
                    (next != cur).then_some(next)
                },
            );
        }
    }

    fn current_interval_ms(&self) -> u64 {
        self.min_interval_ms.load(Ordering::Acquire)
    }
}

fn parse_retry_after_secs(value: &str, now: DateTime<Utc>) -> Option<u64> {
    let trimmed = value.trim();
    if let Ok(secs) = trimmed.parse::<u64>() {
        return Some(secs);
    }
    let dt = DateTime::parse_from_rfc2822(trimmed).ok()?;
    let delta = dt.with_timezone(&Utc) - now;
    Some(delta.num_seconds().max(0) as u64)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatGptSessionFile {
    pub cookie_header: String,
    #[serde(default)]
    pub access_token: Option<String>,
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

impl ChatGptSessionFile {
    pub fn effective_label(&self) -> String {
        self.label
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| self.email.as_deref().map(str::trim).filter(|s| !s.is_empty()))
            .unwrap_or("ChatGPT")
            .to_string()
    }
}

#[derive(Debug, Clone, Default)]
pub struct ChatGptSessionInfo {
    pub access_token: String,
    pub email: Option<String>,
    pub name: Option<String>,
}

pub fn load_chatgpt_session_file(local_cache_dir: &Path) -> Option<ChatGptSessionFile> {
    let path = local_cache_dir.join("chatgpt_session.json");
    let bytes = fs::read(&path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub fn save_chatgpt_session_file(
    local_cache_dir: &Path,
    cookie_header: &str,
    access_token: Option<&str>,
    user_agent: Option<&str>,
    source: &str,
) -> Result<(), String> {
    fs::create_dir_all(local_cache_dir).map_err(|e| e.to_string())?;
    let path = local_cache_dir.join("chatgpt_session.json");
    // A different login must not inherit the previous account's email/label.
    let existing = load_chatgpt_session_file(local_cache_dir).filter(|e| {
        is_same_login(
            SESSION_COOKIE_PREFIXES,
            (&e.cookie_header, e.access_token.as_deref()),
            (cookie_header, access_token),
        )
    });
    let data = ChatGptSessionFile {
        cookie_header: cookie_header.trim().to_string(),
        access_token: access_token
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
        "chatgpt",
        cookie_header,
        access_token,
        user_agent,
        source,
    );
    Ok(())
}

pub fn update_chatgpt_session_identity(
    local_cache_dir: &Path,
    email: Option<&str>,
    label: Option<&str>,
) -> bool {
    let Some(mut data) = load_chatgpt_session_file(local_cache_dir) else {
        return false;
    };
    let changed = apply_identity(&mut data.email, &mut data.label, email, label);
    if !changed {
        return false;
    }
    let path = local_cache_dir.join("chatgpt_session.json");
    serde_json::to_vec_pretty(&data)
        .ok()
        .is_some_and(|bytes| write_atomic(&path, &bytes).is_ok())
}

pub fn remove_chatgpt_session_file(local_cache_dir: &Path) -> Result<(), String> {
    if crate::sync::provider_accounts::remove_active_account_from_legacy_logout(
        local_cache_dir,
        "chatgpt",
    )? {
        return Ok(());
    }
    let path = local_cache_dir.join("chatgpt_session.json");
    if path.exists() {
        fs::remove_file(&path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[derive(Clone)]
pub struct ChatGptSyncClient {
    http: reqwest::Client,
    http_media: reqwest::Client,
    access_token: Option<String>,
    base_url: String,
    rate_limiter: Arc<ChatGptRateLimiter>,
    rate_limit_base_backoff: Duration,
    rate_limit_max_backoff: Duration,
}

impl ChatGptSyncClient {
    pub fn is_rate_limit_error(err: &CoreError) -> bool {
        matches!(err, CoreError::Sync(msg) if msg.contains("HTTP 429"))
    }

    pub fn cooldown_remaining_secs(&self) -> Option<u64> {
        self.rate_limiter.cooldown_remaining_secs()
    }

    pub fn current_request_interval_ms(&self) -> u64 {
        self.rate_limiter.current_interval_ms()
    }

    pub fn new(
        cookie_header: &str,
        access_token: Option<&str>,
        user_agent: Option<&str>,
    ) -> Result<Self, CoreError> {
        Self::with_config(
            cookie_header,
            access_token,
            user_agent,
            CHATGPT_BASE_URL,
            DEFAULT_MIN_REQUEST_INTERVAL_MS,
            MAX_REQUEST_INTERVAL_MS,
            Duration::from_secs(RATE_LIMIT_BASE_BACKOFF_SECS),
            Duration::from_secs(RATE_LIMIT_MAX_BACKOFF_SECS),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn with_config(
        cookie_header: &str,
        access_token: Option<&str>,
        user_agent: Option<&str>,
        base_url: &str,
        min_interval_ms: u64,
        max_interval_ms: u64,
        rate_limit_base_backoff: Duration,
        rate_limit_max_backoff: Duration,
    ) -> Result<Self, CoreError> {
        let mut headers = HeaderMap::new();
        let ua = user_agent
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(CHROME_USER_AGENT);
        headers.insert(
            USER_AGENT,
            HeaderValue::from_str(ua)
                .map_err(|e| CoreError::Auth(format!("Некорректный User-Agent: {e}")))?,
        );
        headers.insert(ORIGIN, HeaderValue::from_static(CHATGPT_BASE_URL));
        headers.insert(REFERER, HeaderValue::from_static("https://chatgpt.com/"));

        let cookie_trimmed = cookie_header.trim();
        if !cookie_trimmed.is_empty() {
            headers.insert(
                COOKIE,
                HeaderValue::from_str(cookie_trimmed)
                    .map_err(|e| CoreError::Auth(format!("Некорректный формат Cookie: {e}")))?,
            );
        }

        let http = reqwest::Client::builder()
            .default_headers(headers)
            .timeout(Duration::from_secs(30))
            .build()?;

        let http_media = reqwest::Client::builder()
            .timeout(Duration::from_secs(45))
            .build()?;

        Ok(Self {
            http,
            http_media,
            access_token: access_token
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            base_url: base_url.trim_end_matches('/').to_string(),
            rate_limiter: Arc::new(ChatGptRateLimiter::new(min_interval_ms, max_interval_ms)),
            rate_limit_base_backoff,
            rate_limit_max_backoff,
        })
    }

    pub async fn resolve_access_token(&self) -> Result<String, CoreError> {
        if let Some(tok) = &self.access_token {
            return Ok(tok.clone());
        }
        Ok(self.fetch_session_info().await?.access_token)
    }

    /// Checks the login against the backend API. Works for token-only sessions, where
    /// `/api/auth/session` cannot be used because there are no cookies.
    pub async fn verify_access_token(&self) -> Result<(), CoreError> {
        let token = self.resolve_access_token().await?;
        let url =
            format!("{}/backend-api/conversations?offset=0&limit=1&order=updated", self.base_url);
        self.get_authed_json(&url, &token).await.map(|_| ())
    }

    pub async fn fetch_session_info(&self) -> Result<ChatGptSessionInfo, CoreError> {
        let url = format!("{}/api/auth/session", self.base_url);
        let resp = self.http.get(&url).send().await?;
        let status = resp.status();
        let body = resp.text().await?;

        if status.as_u16() == 401 || status.as_u16() == 403 {
            return Err(CoreError::Auth(format!(
                "ChatGPT отклонил сессию (HTTP {status}). Если сработала защита Cloudflare, войдите заново через WebView/куки с актуальным User-Agent или используйте bulk-cdp."
            )));
        }
        if !status.is_success() {
            return Err(CoreError::Sync(format!(
                "Ошибка /api/auth/session (HTTP {status}): {}",
                body.chars().take(200).collect::<String>()
            )));
        }

        let json: Value = serde_json::from_str(&body).map_err(|_| {
            CoreError::Auth(
                "Получен не-JSON ответ от ChatGPT (возможно, Cloudflare challenge). Войдите заново или используйте bulk-cdp."
                    .to_string(),
            )
        })?;

        let access_token = json
            .get("accessToken")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .ok_or_else(|| {
                CoreError::Auth(
                    "В /api/auth/session отсутствует accessToken — войдите в ChatGPT заново."
                        .to_string(),
                )
            })?;
        let user = json.get("user");
        let email = user
            .and_then(|u| u.get("email"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let name = user
            .and_then(|u| u.get("name"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        Ok(ChatGptSessionInfo {
            access_token,
            email,
            name,
        })
    }

    async fn get_authed_json(&self, url: &str, token: &str) -> Result<Value, CoreError> {
        let auth_val = HeaderValue::from_str(&format!("Bearer {token}"))
            .map_err(|e| CoreError::Auth(format!("Некорректный accessToken: {e}")))?;

        let max_attempts = RATE_LIMIT_MAX_ATTEMPTS;
        for attempt in 1..=max_attempts {
            self.rate_limiter.acquire_slot().await;
            let resp = self
                .http
                .get(url)
                .header(AUTHORIZATION, auth_val.clone())
                .send()
                .await?;
            let status = resp.status();
            let retry_after_secs = resp
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| parse_retry_after_secs(s, Utc::now()));
            let body = resp.text().await?;

            if status.as_u16() == 401 || status.as_u16() == 403 {
                return Err(CoreError::Auth(format!(
                    "Доступ к ChatGPT API запрещён (HTTP {status}). Обновите сессию или используйте bulk-cdp."
                )));
            }

            if status.as_u16() == 429 && attempt < max_attempts {
                let fallback = self
                    .rate_limit_base_backoff
                    .saturating_mul(1u32 << (attempt - 1));
                let wait = retry_after_secs
                    .map(Duration::from_secs)
                    .unwrap_or(fallback)
                    .min(self.rate_limit_max_backoff)
                    .max(self.rate_limit_base_backoff);
                let slowed = self.rate_limiter.record_rate_limit(wait);
                tracing::warn!(
                    slowed,
                    wait_ms = wait.as_millis() as u64,
                    "ChatGPT API {status} for {url}, retry {attempt}/{max_attempts}"
                );
                // The shared cooldown is enforced at the top of the next loop iteration.
                continue;
            }

            if matches!(status.as_u16(), 502..=504) && attempt < max_attempts {
                let delay_secs = retry_after_secs
                    .unwrap_or_else(|| 3u64 * (1u64 << (attempt - 1)))
                    .clamp(2, TRANSIENT_MAX_BACKOFF_SECS);
                tracing::warn!(
                    "ChatGPT API {status} for {url}, retry {attempt}/{max_attempts} after {delay_secs}s"
                );
                tokio::time::sleep(Duration::from_secs(delay_secs)).await;
                continue;
            }

            if status.as_u16() == 429 {
                return Err(CoreError::Sync(format!(
                    "ChatGPT API ограничил частоту запросов (HTTP {status}) для {url}: {}. Подождите немного и повторите синхронизацию (уже загруженные чаты сохранены).",
                    body.chars().take(200).collect::<String>()
                )));
            }

            if !status.is_success() {
                return Err(CoreError::Sync(format!(
                    "ChatGPT API вернул HTTP {status} для {url}: {}",
                    body.chars().take(200).collect::<String>()
                )));
            }
            self.rate_limiter.record_success();
            return serde_json::from_str(&body).map_err(CoreError::from);
        }

        Err(CoreError::Sync(format!(
            "ChatGPT API превысил лимит попыток для {url}"
        )))
    }

    pub async fn list_conversations(
        &self,
        token: &str,
    ) -> Result<Vec<ChatGptChatSummary>, CoreError> {
        self.list_conversations_with_early_stop(token, |_, _| false)
            .await
    }

    /// Lists active and archived conversations ordered by `updated`.
    /// When `should_stop_page(is_archived, page_items)` returns true, stops paging that list early.
    pub async fn list_conversations_with_early_stop<S>(
        &self,
        token: &str,
        mut should_stop_page: S,
    ) -> Result<Vec<ChatGptChatSummary>, CoreError>
    where
        S: FnMut(bool, &[ChatGptChatSummary]) -> bool,
    {
        let mut out = Vec::new();
        let mut seen = HashSet::new();

        for is_archived in [false, true] {
            let mut offset = 0usize;
            loop {
                let mut url = format!(
                    "{}/backend-api/conversations?offset={offset}&limit={PAGE_SIZE}&order=updated",
                    self.base_url
                );
                if is_archived {
                    url.push_str("&is_archived=true");
                }
                let raw = self.get_authed_json(&url, token).await?;
                let page = parse_chatgpt_conversation_list(&raw);
                let count = page.chats.len();
                let mut page_items = Vec::with_capacity(count);
                for chat in page.chats {
                    if seen.insert(chat.external_id.clone()) {
                        page_items.push(chat.clone());
                        out.push(chat);
                    }
                }
                if !page_items.is_empty() && should_stop_page(is_archived, &page_items) {
                    tracing::info!(
                        is_archived,
                        offset,
                        total_listed = out.len(),
                        "ChatGPT delta sync early-stop triggered"
                    );
                    break;
                }
                if !page.has_more || count == 0 {
                    break;
                }
                offset += PAGE_SIZE;
            }
        }

        Ok(out)
    }

    pub async fn fetch_conversation(
        &self,
        token: &str,
        external_id: &str,
        title_fallback: Option<&str>,
    ) -> Result<ParsedChatGptConversation, CoreError> {
        let url = format!("{}/backend-api/conversation/{external_id}", self.base_url);
        let raw = self.get_authed_json(&url, token).await?;
        parse_chatgpt_conversation(&raw, Some(external_id), title_fallback)
    }

    pub async fn download_asset(
        &self,
        token: &str,
        file_id: &str,
    ) -> Result<(Vec<u8>, String, Option<String>), CoreError> {
        let meta_url = format!("{}/backend-api/files/{file_id}/download", self.base_url);
        let meta = self.get_authed_json(&meta_url, token).await?;
        let download_url = meta
            .get("download_url")
            .and_then(Value::as_str)
            .ok_or_else(|| CoreError::Sync(format!("Нет download_url для файла {file_id}")))?;
        let file_name = meta
            .get("file_name")
            .and_then(Value::as_str)
            .map(str::to_string);

        let resp = match reqwest::Url::parse(download_url)
            .ok()
            .and_then(|u| u.host_str().map(|h| h == "chatgpt.com" || h.ends_with(".chatgpt.com")))
        {
            Some(true) => {
                self.rate_limiter.acquire_slot().await;
                self.http.get(download_url).send().await?
            }
            _ => self.http_media.get(download_url).send().await?,
        };
        if !resp.status().is_success() {
            return Err(CoreError::Sync(format!(
                "Ошибка скачивания файла {file_id}: HTTP {}",
                resp.status()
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
        validate_media_response(download_url, &mime, &bytes)?;

        Ok((bytes, mime, file_name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    async fn spawn_mock_server<F>(handler: F) -> (String, tokio::task::JoinHandle<()>)
    where
        F: Fn(usize, String) -> (u16, String, Vec<(String, String)>) + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let handler = Arc::new(handler);
        let counter = Arc::new(AtomicUsize::new(0));
        let task = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let handler = handler.clone();
                let idx = counter.fetch_add(1, Ordering::SeqCst);
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                    let (status, body, headers) = handler(idx, req);
                    let reason = match status {
                        200 => "OK",
                        429 => "Too Many Requests",
                        _ => "Error",
                    };
                    let mut resp = format!(
                        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
                        body.len()
                    );
                    for (k, v) in headers {
                        resp.push_str(&format!("{k}: {v}\r\n"));
                    }
                    resp.push_str("\r\n");
                    resp.push_str(&body);
                    let _ = socket.write_all(resp.as_bytes()).await;
                });
            }
        });
        (format!("http://{addr}"), task)
    }

    #[test]
    fn parses_retry_after_seconds_and_http_date() {
        let now = DateTime::parse_from_rfc3339("2026-12-25T00:18:00Z")
            .unwrap()
            .with_timezone(&Utc);
        assert_eq!(parse_retry_after_secs("15", now), Some(15));
        assert_eq!(parse_retry_after_secs(" 0 ", now), Some(0));
        assert_eq!(
            parse_retry_after_secs("Fri, 25 Dec 2026 00:18:25 GMT", now),
            Some(25)
        );
        assert_eq!(
            parse_retry_after_secs("Fri, 25 Dec 2026 00:17:00 GMT", now),
            Some(0)
        );
        assert_eq!(parse_retry_after_secs("not-a-date", now), None);
    }

    #[tokio::test]
    async fn shared_rate_limiter_paces_and_cools_down_clones() {
        let hits = Arc::new(Mutex::new(Vec::<Instant>::new()));
        let hits_srv = hits.clone();
        let (base_url, server) = spawn_mock_server(move |idx, _req| {
            let hits_srv = hits_srv.clone();
            // Record arrival synchronously via try_lock fallback not needed; tests run sequentially on accept.
            if let Ok(mut guard) = hits_srv.try_lock() {
                guard.push(Instant::now());
            }
            if idx == 0 {
                (
                    429,
                    r#"{"detail":"Too many requests"}"#.to_string(),
                    vec![("Retry-After".to_string(), "1".to_string())],
                )
            } else {
                (200, r#"{"ok":true}"#.to_string(), vec![])
            }
        })
        .await;

        let client = ChatGptSyncClient::with_config(
            "",
            Some("tok"),
            None,
            &base_url,
            50,
            200,
            Duration::from_millis(80),
            Duration::from_secs(2),
        )
        .expect("client");
        let clone = client.clone();
        let url = format!("{base_url}/backend-api/conversations?offset=0&limit=1");

        let start = Instant::now();
        let (r1, r2) = tokio::join!(
            client.get_authed_json(&url, "tok"),
            clone.get_authed_json(&url, "tok")
        );
        let elapsed = start.elapsed();
        server.abort();

        assert!(r1.is_ok(), "r1 failed: {r1:?}");
        assert!(r2.is_ok(), "r2 failed: {r2:?}");
        assert!(
            elapsed >= Duration::from_millis(900),
            "expected shared Retry-After cooldown, got {elapsed:?}"
        );
        assert_eq!(client.rate_limiter.current_interval_ms(), 100);
    }

    #[test]
    fn rate_limiter_recovers_interval_after_consecutive_successes() {
        let limiter = ChatGptRateLimiter::new(450, 1_500);
        assert!(limiter.record_rate_limit(Duration::from_millis(10)));
        assert_eq!(limiter.current_interval_ms(), 900);
        for _ in 0..(RECOVERY_SUCCESS_THRESHOLD - 1) {
            limiter.record_success();
        }
        assert_eq!(limiter.current_interval_ms(), 900);
        limiter.record_success();
        assert_eq!(limiter.current_interval_ms(), 750);
        for _ in 0..(RECOVERY_SUCCESS_THRESHOLD * 3) {
            limiter.record_success();
        }
        assert_eq!(limiter.current_interval_ms(), 450);
    }

    #[tokio::test]
    async fn exhausted_429_returns_detectable_rate_limit_error() {
        let (base_url, server) = spawn_mock_server(|_idx, _req| {
            (
                429,
                r#"{"detail":"Too many requests"}"#.to_string(),
                vec![],
            )
        })
        .await;

        let client = ChatGptSyncClient::with_config(
            "",
            Some("tok"),
            None,
            &base_url,
            5,
            20,
            Duration::from_millis(10),
            Duration::from_millis(20),
        )
        .expect("client");
        let url = format!("{base_url}/backend-api/conversation/test");
        let err = client
            .get_authed_json(&url, "tok")
            .await
            .expect_err("must fail");
        server.abort();

        assert!(ChatGptSyncClient::is_rate_limit_error(&err));
        assert!(crate::is_auto_pause_error(&err.to_string()));
        assert!(err.to_string().contains("Too many requests"));
    }
}
