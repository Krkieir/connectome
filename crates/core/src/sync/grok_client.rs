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
    CHROME_USER_AGENT, ChatDocument, CoreError, parse_grok_conversation, write_atomic,
};

const GROK_BASE_URL: &str = "https://grok.com";
const SESSION_COOKIE_PREFIXES: &[&str] = &["sso", "sso-rw"];
const PAGE_SIZE: usize = 60;
const LOAD_RESPONSES_CHUNK_SIZE: usize = 100;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GrokSessionFile {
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

impl GrokSessionFile {
    pub fn effective_label(&self) -> String {
        self.label
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| self.email.as_deref().map(str::trim).filter(|s| !s.is_empty()))
            .unwrap_or("Grok")
            .to_string()
    }
}

#[derive(Debug, Clone, Default)]
pub struct GrokSessionInfo {
    pub user_id: Option<String>,
    pub email: Option<String>,
    pub username: Option<String>,
}

#[derive(Debug, Clone)]
pub struct GrokConversationSummary {
    pub external_id: String,
    pub title: String,
    pub create_time: Option<String>,
    pub modify_time: Option<String>,
    pub updated_at: Option<DateTime<Utc>>,
}

pub fn load_grok_session_file(local_cache_dir: &Path) -> Option<GrokSessionFile> {
    let path = local_cache_dir.join("grok_session.json");
    let bytes = fs::read(&path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub fn save_grok_session_file(
    local_cache_dir: &Path,
    cookie_header: &str,
    user_agent: Option<&str>,
    source: &str,
) -> Result<(), String> {
    fs::create_dir_all(local_cache_dir).map_err(|e| e.to_string())?;
    let path = local_cache_dir.join("grok_session.json");
    let existing = load_grok_session_file(local_cache_dir).filter(|e| {
        is_same_login(
            SESSION_COOKIE_PREFIXES,
            (&e.cookie_header, None),
            (cookie_header, None),
        )
    });
    let data = GrokSessionFile {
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
    write_atomic(&path, &bytes).map_err(|e| e.to_string())?;
    crate::sync::provider_accounts::sync_active_account_from_legacy_save(
        local_cache_dir,
        "grok",
        cookie_header,
        None,
        user_agent,
        source,
    );
    Ok(())
}

pub fn update_grok_session_identity(
    local_cache_dir: &Path,
    email: Option<&str>,
    label: Option<&str>,
) -> bool {
    let Some(mut data) = load_grok_session_file(local_cache_dir) else {
        return false;
    };
    let changed = apply_identity(&mut data.email, &mut data.label, email, label);
    if !changed {
        return false;
    }
    let path = local_cache_dir.join("grok_session.json");
    serde_json::to_vec_pretty(&data)
        .ok()
        .is_some_and(|bytes| write_atomic(&path, &bytes).is_ok())
}

pub fn remove_grok_session_file(local_cache_dir: &Path) -> Result<(), String> {
    if crate::sync::provider_accounts::remove_active_account_from_legacy_logout(
        local_cache_dir,
        "grok",
    )? {
        return Ok(());
    }
    let path = local_cache_dir.join("grok_session.json");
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

#[derive(Clone)]
pub struct GrokSyncClient {
    http: reqwest::Client,
    base_url: String,
}

impl GrokSyncClient {
    pub fn new(cookie_header: &str, user_agent: Option<&str>) -> Result<Self, CoreError> {
        Self::with_base_url(cookie_header, user_agent, GROK_BASE_URL)
    }

    pub fn with_base_url(
        cookie_header: &str,
        user_agent: Option<&str>,
        base_url: &str,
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
        headers.insert(ORIGIN, HeaderValue::from_static(GROK_BASE_URL));
        headers.insert(REFERER, HeaderValue::from_static("https://grok.com/"));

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

        Ok(Self {
            http,
            base_url: base_url.trim_end_matches('/').to_string(),
        })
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
                "Grok отклонил запрос ({reason}, HTTP {status}). Войдите заново через браузер/CDP или используйте импорт ZIP/JSON."
            )));
        }
        if !status.is_success() {
            return Err(CoreError::Sync(format!(
                "Grok API вернул HTTP {status} для {url}: {}",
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
                "Grok: {hint}. Войдите заново через браузер/CDP или используйте импорт ZIP/JSON."
            ))
        })
    }

    pub async fn fetch_session_info(&self) -> Result<GrokSessionInfo, CoreError> {
        let url = format!("{}/api/auth/session", self.base_url);
        let resp = self.http.get(&url).send().await?;
        let json = self.parse_response(resp, &url).await?;
        let session = json.get("session").ok_or_else(|| {
            CoreError::Auth("Grok /api/auth/session не содержит session — войдите заново.".to_string())
        })?;
        let non_empty = |k: &str| {
            session
                .get(k)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        let info = GrokSessionInfo {
            user_id: non_empty("userId"),
            email: non_empty("email").or_else(|| non_empty("googleEmail")),
            username: non_empty("xUsername").or_else(|| non_empty("givenName")),
        };
        if info.user_id.is_none() && info.email.is_none() {
            return Err(CoreError::Auth(
                "Сессия Grok не авторизована — войдите заново.".to_string(),
            ));
        }
        Ok(info)
    }

    pub async fn list_conversations(&self) -> Result<Vec<GrokConversationSummary>, CoreError> {
        self.list_conversations_with_early_stop(|_| false).await
    }

    /// Lists conversations via verified `GET /rest/app-chat/conversations?pageSize=60&pageToken=...`.
    pub async fn list_conversations_with_early_stop<S>(
        &self,
        mut should_stop_page: S,
    ) -> Result<Vec<GrokConversationSummary>, CoreError>
    where
        S: FnMut(&[GrokConversationSummary]) -> bool,
    {
        let mut all = Vec::new();
        let mut seen_ids = HashSet::new();
        let mut page_token: Option<String> = None;
        let mut seen_tokens = HashSet::new();

        loop {
            let mut req = self
                .http
                .get(format!("{}/rest/app-chat/conversations", self.base_url))
                .query(&[("pageSize", PAGE_SIZE.to_string())]);
            if let Some(ref tok) = page_token {
                req = req.query(&[("pageToken", tok.as_str())]);
            }
            let url = format!("{}/rest/app-chat/conversations", self.base_url);
            let resp = req.send().await?;
            let json = self.parse_response(resp, &url).await?;

            let mut page_items = Vec::new();
            if let Some(arr) = json.get("conversations").and_then(Value::as_array) {
                for item in arr {
                    let Some(id) = item
                        .get("conversationId")
                        .or_else(|| item.get("id"))
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    else {
                        continue;
                    };
                    if !seen_ids.insert(id.to_string()) {
                        continue;
                    }
                    let title = item
                        .get("title")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("Untitled Chat")
                        .to_string();
                    let create_time = item
                        .get("createTime")
                        .or_else(|| item.get("create_time"))
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    let modify_time = item
                        .get("modifyTime")
                        .or_else(|| item.get("modify_time"))
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    let updated_at = modify_time
                        .as_deref()
                        .or(create_time.as_deref())
                        .and_then(|s| DateTime::parse_from_rfc3339(s.trim()).ok())
                        .map(|d| d.with_timezone(&Utc));

                    page_items.push(GrokConversationSummary {
                        external_id: id.to_string(),
                        title,
                        create_time,
                        modify_time,
                        updated_at,
                    });
                }
            }

            if page_items.is_empty() {
                break;
            }
            let stop = should_stop_page(&page_items);
            all.extend(page_items);
            if stop {
                break;
            }

            let next = json
                .get("nextPageToken")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            match next {
                Some(tok) if seen_tokens.insert(tok.clone()) => page_token = Some(tok),
                _ => break,
            }
        }

        Ok(all)
    }

    /// Fetches a full conversation via `GET /response-node?includeThreads=true` +
    /// batched `POST /load-responses` and converts it into a `ChatDocument`.
    pub async fn fetch_conversation(
        &self,
        summary: &GrokConversationSummary,
    ) -> Result<ChatDocument, CoreError> {
        let cid = &summary.external_id;
        let nodes_url = format!(
            "{}/rest/app-chat/conversations/{cid}/response-node?includeThreads=true",
            self.base_url
        );
        let nodes_resp = self.http.get(&nodes_url).send().await?;
        let nodes_json = self.parse_response(nodes_resp, &nodes_url).await?;

        let response_ids: Vec<String> = nodes_json
            .get("responseNodes")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|n| {
                        n.get("responseId")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                    })
                    .collect()
            })
            .unwrap_or_default();

        let mut all_responses: Vec<Value> = Vec::new();
        let load_url = format!(
            "{}/rest/app-chat/conversations/{cid}/load-responses",
            self.base_url
        );
        for chunk in response_ids.chunks(LOAD_RESPONSES_CHUNK_SIZE) {
            let resp = self
                .http
                .post(&load_url)
                .json(&json!({ "responseIds": chunk }))
                .send()
                .await?;
            let json = self.parse_response(resp, &load_url).await?;
            if let Some(arr) = json.get("responses").and_then(Value::as_array) {
                all_responses.extend(arr.iter().cloned());
            }
        }

        let synthetic = json!({
            "conversation": {
                "id": summary.external_id,
                "title": summary.title,
                "create_time": summary.create_time,
                "modify_time": summary.modify_time,
            },
            "responses": all_responses,
        });
        let parsed = parse_grok_conversation(&synthetic)?;
        Ok(parsed.document)
    }
}
