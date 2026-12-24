use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::time::Duration;

use chrono::Utc;
use reqwest::header::{AUTHORIZATION, COOKIE, HeaderMap, HeaderValue, ORIGIN, REFERER, USER_AGENT};
use serde::{Deserialize, Serialize};
use serde_json::Value;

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
    write_atomic(&path, &bytes).map_err(|e| e.to_string())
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
}

impl ChatGptSyncClient {
    pub fn new(
        cookie_header: &str,
        access_token: Option<&str>,
        user_agent: Option<&str>,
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
            format!("{CHATGPT_BASE_URL}/backend-api/conversations?offset=0&limit=1&order=updated");
        self.get_authed_json(&url, &token).await.map(|_| ())
    }

    pub async fn fetch_session_info(&self) -> Result<ChatGptSessionInfo, CoreError> {
        let url = format!("{CHATGPT_BASE_URL}/api/auth/session");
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

        let max_attempts = 5u32;
        for attempt in 1..=max_attempts {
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
                .and_then(|s| s.trim().parse::<u64>().ok());
            let body = resp.text().await?;

            if status.as_u16() == 401 || status.as_u16() == 403 {
                return Err(CoreError::Auth(format!(
                    "Доступ к ChatGPT API запрещён (HTTP {status}). Обновите сессию или используйте bulk-cdp."
                )));
            }

            if (status.as_u16() == 429 || matches!(status.as_u16(), 502..=504))
                && attempt < max_attempts
            {
                let delay_secs = retry_after_secs
                    .unwrap_or_else(|| 3u64 * (1u64 << (attempt - 1)))
                    .clamp(2, 60);
                tracing::warn!(
                    "ChatGPT API {status} for {url}, retry {attempt}/{max_attempts} after {delay_secs}s"
                );
                tokio::time::sleep(Duration::from_secs(delay_secs)).await;
                continue;
            }

            if !status.is_success() {
                return Err(CoreError::Sync(format!(
                    "ChatGPT API вернул HTTP {status} для {url}: {}",
                    body.chars().take(200).collect::<String>()
                )));
            }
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
                    "{CHATGPT_BASE_URL}/backend-api/conversations?offset={offset}&limit={PAGE_SIZE}&order=updated"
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
                tokio::time::sleep(Duration::from_millis(50)).await;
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
        let url = format!("{CHATGPT_BASE_URL}/backend-api/conversation/{external_id}");
        let raw = self.get_authed_json(&url, token).await?;
        parse_chatgpt_conversation(&raw, Some(external_id), title_fallback)
    }

    pub async fn download_asset(
        &self,
        token: &str,
        file_id: &str,
    ) -> Result<(Vec<u8>, String, Option<String>), CoreError> {
        let meta_url = format!("{CHATGPT_BASE_URL}/backend-api/files/{file_id}/download");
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
            Some(true) => self.http.get(download_url).send().await?,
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
