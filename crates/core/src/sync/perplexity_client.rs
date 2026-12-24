use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::time::Duration;

use chrono::{DateTime, Utc};
use reqwest::header::{COOKIE, HeaderMap, HeaderValue, ORIGIN, REFERER, USER_AGENT};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::session_identity::{apply_identity, is_same_login};
use crate::{
    CHROME_USER_AGENT, ChatDocument, CoreError, parse_perplexity_thread, write_atomic,
};

const PERPLEXITY_BASE_URL: &str = "https://www.perplexity.ai";
const SESSION_COOKIE_PREFIXES: &[&str] =
    &["__Secure-next-auth.session-token", "next-auth.session-token"];
const PAGE_SIZE: usize = 20;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PerplexitySessionFile {
    pub cookie_header: String,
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

impl PerplexitySessionFile {
    pub fn effective_label(&self) -> String {
        self.label
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| self.email.as_deref().map(str::trim).filter(|s| !s.is_empty()))
            .unwrap_or("Perplexity")
            .to_string()
    }
}

#[derive(Debug, Clone, Default)]
pub struct PerplexitySessionInfo {
    pub email: Option<String>,
    pub username: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PerplexityThreadSummary {
    pub slug: String,
    pub title: String,
    pub updated_at: Option<DateTime<Utc>>,
}

pub fn load_perplexity_session_file(local_cache_dir: &Path) -> Option<PerplexitySessionFile> {
    let path = local_cache_dir.join("perplexity_session.json");
    let bytes = fs::read(&path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub fn save_perplexity_session_file(
    local_cache_dir: &Path,
    cookie_header: &str,
    user_agent: Option<&str>,
    source: &str,
) -> Result<(), String> {
    fs::create_dir_all(local_cache_dir).map_err(|e| e.to_string())?;
    let path = local_cache_dir.join("perplexity_session.json");
    // A different login must not inherit the previous account's email/label.
    let existing = load_perplexity_session_file(local_cache_dir).filter(|e| {
        is_same_login(
            SESSION_COOKIE_PREFIXES,
            (&e.cookie_header, None),
            (cookie_header, None),
        )
    });
    let data = PerplexitySessionFile {
        cookie_header: cookie_header.trim().to_string(),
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

pub fn update_perplexity_session_identity(
    local_cache_dir: &Path,
    email: Option<&str>,
    label: Option<&str>,
) -> bool {
    let Some(mut data) = load_perplexity_session_file(local_cache_dir) else {
        return false;
    };
    let changed = apply_identity(&mut data.email, &mut data.label, email, label);
    if !changed {
        return false;
    }
    let path = local_cache_dir.join("perplexity_session.json");
    serde_json::to_vec_pretty(&data)
        .ok()
        .is_some_and(|bytes| write_atomic(&path, &bytes).is_ok())
}

pub fn remove_perplexity_session_file(local_cache_dir: &Path) -> Result<(), String> {
    let path = local_cache_dir.join("perplexity_session.json");
    if path.exists() {
        fs::remove_file(&path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn is_cf_challenge(body: &str) -> bool {
    let lower = body.to_ascii_lowercase();
    lower.contains("cf-challenge")
        || lower.contains("just a moment")
        || lower.contains("cloudflare")
        || lower.contains("turnstile")
}

pub struct PerplexitySyncClient {
    http: reqwest::Client,
}

impl PerplexitySyncClient {
    pub fn new(cookie_header: &str, user_agent: Option<&str>) -> Result<Self, CoreError> {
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
        headers.insert(ORIGIN, HeaderValue::from_static(PERPLEXITY_BASE_URL));
        headers.insert(REFERER, HeaderValue::from_static("https://www.perplexity.ai/"));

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

        Ok(Self { http })
    }

    async fn parse_response(&self, resp: reqwest::Response, url: &str) -> Result<Value, CoreError> {
        let status = resp.status();
        let body = resp.text().await?;
        if status.as_u16() == 401 || status.as_u16() == 403 {
            let reason = if is_cf_challenge(&body) || status.as_u16() == 403 {
                "Cloudflare / CAPTCHA challenge"
            } else {
                "сессия истекла"
            };
            return Err(CoreError::Auth(format!(
                "Perplexity отклонил запрос ({reason}, HTTP {status}). Войдите заново через WebView/браузер или используйте импорт JSON."
            )));
        }
        if !status.is_success() {
            return Err(CoreError::Sync(format!(
                "Perplexity API вернул HTTP {status} для {url}: {}",
                body.chars().take(200).collect::<String>()
            )));
        }
        serde_json::from_str(&body).map_err(|_| {
            let hint = if is_cf_challenge(&body) {
                "Cloudflare / CAPTCHA challenge"
            } else {
                "получен не-JSON ответ"
            };
            CoreError::Auth(format!(
                "Perplexity: {hint}. Войдите заново через WebView/браузер или используйте импорт JSON."
            ))
        })
    }

    pub async fn fetch_session_info(&self) -> Result<PerplexitySessionInfo, CoreError> {
        let url = format!("{PERPLEXITY_BASE_URL}/api/auth/session");
        let resp = self.http.get(&url).send().await?;
        let json = self.parse_response(resp, &url).await?;
        let user = json.get("user").ok_or_else(|| {
            CoreError::Auth(
                "Perplexity /api/auth/session не содержит user — войдите заново.".to_string(),
            )
        })?;
        Ok(PerplexitySessionInfo {
            email: user
                .get("email")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            username: user
                .get("username")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
        })
    }

    pub async fn list_threads(&self) -> Result<Vec<PerplexityThreadSummary>, CoreError> {
        self.list_threads_with_early_stop(|_| false).await
    }

    /// Lists threads via verified `POST /rest/thread/list_ask_threads`.
    pub async fn list_threads_with_early_stop<S>(
        &self,
        mut should_stop_page: S,
    ) -> Result<Vec<PerplexityThreadSummary>, CoreError>
    where
        S: FnMut(&[PerplexityThreadSummary]) -> bool,
    {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut offset = 0usize;

        for _ in 0..200 {
            let url = format!(
                "{PERPLEXITY_BASE_URL}/rest/thread/list_ask_threads?limit={PAGE_SIZE}&offset={offset}"
            );
            let resp = self
                .http
                .post(&url)
                .json(&json!({ "limit": PAGE_SIZE, "offset": offset, "search_term": "" }))
                .send()
                .await?;
            let json = self.parse_response(resp, &url).await?;
            let Some(arr) = json.as_array() else {
                return Err(CoreError::Sync(
                    "Perplexity вернул неожиданный список тредов".to_string(),
                ));
            };
            if arr.is_empty() {
                break;
            }

            let mut page_items = Vec::new();
            for item in arr {
                let Some(slug) = item
                    .get("slug")
                    .or_else(|| item.get("uuid"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    continue;
                };
                if !seen.insert(slug.to_string()) {
                    continue;
                }
                let updated_at = item
                    .get("last_query_datetime")
                    .or_else(|| item.get("updated_at"))
                    .and_then(Value::as_str)
                    .and_then(|s| DateTime::parse_from_rfc3339(s.trim()).ok())
                    .map(|dt| dt.with_timezone(&Utc));
                let summary = PerplexityThreadSummary {
                    slug: slug.to_string(),
                    title: item
                        .get("title")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("Perplexity Thread")
                        .to_string(),
                    updated_at,
                };
                page_items.push(summary.clone());
                out.push(summary);
            }

            if !page_items.is_empty() && should_stop_page(&page_items) {
                tracing::info!(
                    total_listed = out.len(),
                    "Perplexity delta sync early-stop triggered"
                );
                break;
            }
            if arr.len() < PAGE_SIZE {
                break;
            }
            offset += PAGE_SIZE;
            tokio::time::sleep(Duration::from_millis(200)).await;
        }

        Ok(out)
    }

    pub async fn fetch_thread(&self, slug: &str) -> Result<ChatDocument, CoreError> {
        let url = format!(
            "{PERPLEXITY_BASE_URL}/rest/thread/{slug}?with_parent_info=true&with_schematized_response=true&version=2.18&source=default"
        );
        let resp = self.http.get(&url).send().await?;
        let raw = self.parse_response(resp, &url).await?;
        parse_perplexity_thread(&raw, Some(slug))
    }
}
