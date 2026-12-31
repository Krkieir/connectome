use std::collections::HashSet;
use std::time::Duration;

use chrono::Utc;
use reqwest::header::{
    CONTENT_TYPE, COOKIE, HeaderMap, HeaderValue, LOCATION, ORIGIN, REFERER, USER_AGENT,
};
use reqwest::redirect::Policy;
use serde_json::{Value, json};
use tracing::warn;

use crate::{
    ChatDocument, CoreError, GeminiChatSummary, GeminiIndexMap, parse_batchexecute_response,
    parse_gemini_chat_list, parse_gemini_h_nv_q_hb,
};

pub const CHROME_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeminiSessionTokens {
    pub at_token: String,
    pub bl: String,
    pub f_sid: String,
}

/// Extracts `SNlM0e` (`at`), `cfb2h` (`bl`), and `FdrFJe` (`f.sid`) from Gemini's `WIZ_global_data` HTML.
pub fn extract_wiz_global_data(html: &str) -> Result<GeminiSessionTokens, CoreError> {
    let at_token = extract_wiz_key(html, "SNlM0e").ok_or_else(|| {
        CoreError::Auth("Сессия истекла, войдите заново (не найден токен SNlM0e)".to_string())
    })?;
    let bl = extract_wiz_key(html, "cfb2h")
        .unwrap_or_else(|| "boq_gemini-web-uiserver_20261208.03_p0".to_string());
    let f_sid = extract_wiz_key(html, "FdrFJe").unwrap_or_default();

    Ok(GeminiSessionTokens {
        at_token,
        bl,
        f_sid,
    })
}

pub fn is_plausible_email(s: &str) -> bool {
    let trimmed = s.trim();
    if trimmed.is_empty() || trimmed.len() > 254 || trimmed.contains(char::is_whitespace) {
        return false;
    }
    let Some((local, domain)) = trimmed.split_once('@') else {
        return false;
    };
    if local.is_empty() || domain.is_empty() || domain.contains('@') {
        return false;
    }
    let Some((host, tld)) = domain.rsplit_once('.') else {
        return false;
    };
    !host.is_empty() && tld.len() >= 2
}

/// Extracts the signed-in Google account email from `WIZ_global_data` (`oPEP7c`) in Gemini HTML.
pub fn extract_account_email_from_html(html: &str) -> Option<String> {
    extract_wiz_key(html, "oPEP7c")
        .map(|s| s.trim().to_string())
        .filter(|s| is_plausible_email(s))
}

/// Extracts the primary signed-in Google account email from `accounts.google.com/ListAccounts` JS/HTML.
pub fn parse_list_accounts_email(body: &str) -> Option<String> {
    let normalized = body
        .replace("\\x22", "\"")
        .replace("\\\"", "\"")
        .replace("\\u0040", "@")
        .replace("\\x40", "@")
        .replace("\\/", "/");
    let anchor = normalized.find("\"gaia.l.a\"")?;
    let tail = &normalized[anchor..normalized.len().min(anchor + 600)];
    let mut pos = 0usize;
    while let Some(open) = tail[pos..].find('"') {
        let start = pos + open + 1;
        let Some(close) = tail[start..].find('"') else {
            break;
        };
        let candidate = tail[start..start + close].trim();
        if candidate != "gaia.l.a" && is_plausible_email(candidate) {
            return Some(candidate.to_string());
        }
        pos = start + close + 1;
    }
    None
}

fn decode_wiz_string(raw_val: &str) -> String {
    let quoted = format!("\"{raw_val}\"");
    if let Ok(decoded) = serde_json::from_str::<String>(&quoted) {
        return decoded;
    }
    raw_val
        .replace("\\u003d", "=")
        .replace("\\u0040", "@")
        .replace("\\u0026", "&")
        .replace("\\/", "/")
}

fn extract_wiz_key(html: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let mut search_from = 0usize;
    while let Some(pos) = html[search_from..].find(&needle) {
        let after_key = &html[search_from + pos + needle.len()..];
        let trimmed = after_key.trim_start();
        if let Some(after_colon) = trimmed.strip_prefix(':') {
            let after_colon = after_colon.trim_start();
            if let Some(rest) = after_colon.strip_prefix('"')
                && let Some(end_quote) = find_unescaped_quote(rest)
            {
                let raw_val = &rest[..end_quote];
                if !raw_val.is_empty() {
                    return Some(decode_wiz_string(raw_val));
                }
            }
        }
        search_from += pos + needle.len();
    }
    None
}

fn find_unescaped_quote(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == b'"' {
            return Some(i);
        }
        i += 1;
    }
    None
}

pub fn build_batchexecute_url(rpc_id: &str, tokens: &GeminiSessionTokens, req_id: u64) -> String {
    format!(
        "https://gemini.google.com/_/BardChatUi/data/batchexecute?rpcids={}&source-path=%2Fapp&bl={}&f.sid={}&hl=ru&_reqid={}&rt=c",
        url_encode_component(rpc_id),
        url_encode_component(&tokens.bl),
        url_encode_component(&tokens.f_sid),
        req_id
    )
}

pub fn build_batchexecute_form_body(rpc_id: &str, inner_payload: &Value, at_token: &str) -> String {
    let inner_str = serde_json::to_string(inner_payload).unwrap_or_else(|_| "[]".to_string());
    let f_req = json!([[[rpc_id, inner_str, Value::Null, "generic"]]]);
    let f_req_str = serde_json::to_string(&f_req).unwrap_or_else(|_| "[]".to_string());
    format!(
        "f.req={}&at={}",
        url_encode_component(&f_req_str),
        url_encode_component(at_token)
    )
}

fn url_encode_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            b' ' => out.push('+'),
            other => {
                out.push('%');
                out.push_str(&format!("{other:02X}"));
            }
        }
    }
    out
}

/// Result of listing chats.
#[derive(Debug, Clone, Default)]
pub struct GeminiChatListing {
    pub chats: Vec<GeminiChatSummary>,
    /// False when Google stopped returning pages before the end of the history. True when the
    /// end was reached or the caller stopped the listing itself.
    pub complete: bool,
}

pub struct GeminiSyncClient {
    http: reqwest::Client,
    http_media: reqwest::Client,
    google_cookies: String,
    req_counter: std::sync::atomic::AtomicU64,
    rate_limit_until_ms: std::sync::atomic::AtomicU64,
}

fn filter_google_media_cookies(cookie_header: &str) -> String {
    cookie_header
        .split(';')
        .map(str::trim)
        .filter(|part| {
            !part.is_empty()
                && !part.starts_with("OSID=")
                && !part.starts_with("__Secure-OSID=")
                && !part.starts_with("_ga=")
                && !part.starts_with("_ga_")
        })
        .collect::<Vec<_>>()
        .join("; ")
}

impl GeminiSyncClient {
    pub fn new(cookie_header: &str) -> Result<Self, CoreError> {
        let mut headers = HeaderMap::new();
        headers.insert(USER_AGENT, HeaderValue::from_static(CHROME_USER_AGENT));
        headers.insert(
            ORIGIN,
            HeaderValue::from_static("https://gemini.google.com"),
        );
        headers.insert(
            REFERER,
            HeaderValue::from_static("https://gemini.google.com/"),
        );
        let cookie_val = HeaderValue::from_str(cookie_header.trim())
            .map_err(|e| CoreError::Auth(format!("Некорректный заголовок Cookie: {e}")))?;
        headers.insert(COOKIE, cookie_val);

        let http = reqwest::Client::builder()
            .default_headers(headers)
            .timeout(Duration::from_secs(30))
            .build()?;

        let mut media_headers = HeaderMap::new();
        media_headers.insert(USER_AGENT, HeaderValue::from_static(CHROME_USER_AGENT));
        media_headers.insert(
            REFERER,
            HeaderValue::from_static("https://gemini.google.com/"),
        );
        let http_media = reqwest::Client::builder()
            .default_headers(media_headers)
            .redirect(Policy::none())
            .timeout(Duration::from_secs(30))
            .build()?;

        let google_cookies = filter_google_media_cookies(cookie_header);

        Ok(Self {
            http,
            http_media,
            google_cookies,
            req_counter: std::sync::atomic::AtomicU64::new(100_000),
            rate_limit_until_ms: std::sync::atomic::AtomicU64::new(0),
        })
    }

    fn now_epoch_ms() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64
    }

    fn next_req_id(&self) -> u64 {
        self.req_counter
            .fetch_add(100_000, std::sync::atomic::Ordering::Relaxed)
    }

    pub async fn fetch_session_tokens(&self) -> Result<GeminiSessionTokens, CoreError> {
        let (tokens, _) = self.fetch_session_with_email().await?;
        Ok(tokens)
    }

    pub async fn fetch_session_with_email(
        &self,
    ) -> Result<(GeminiSessionTokens, Option<String>), CoreError> {
        let resp = self.http.get("https://gemini.google.com/app").send().await?;
        let status = resp.status();
        let final_url = resp.url().to_string();
        if status.as_u16() == 429 {
            return Err(CoreError::Auth(
                "Google запросил капчу или ограничил запросы (HTTP 429). Нажмите «Обновить вход» у этого аккаунта, пройдите капчу в открывшемся окне и повторите синхронизацию."
                    .to_string(),
            ));
        }
        if !status.is_success() {
            return Err(CoreError::Auth(format!(
                "Не удалось открыть gemini.google.com/app (HTTP {status})"
            )));
        }
        let html = resp.text().await?;
        if is_captcha_challenge(&final_url, &html) {
            return Err(CoreError::Auth(
                "Google требует пройти капчу. Нажмите «Обновить вход» у этого аккаунта, пройдите проверку в окне и повторите синхронизацию."
                    .to_string(),
            ));
        }
        let tokens = extract_wiz_global_data(&html)?;
        let email = match extract_account_email_from_html(&html) {
            Some(email) => Some(email),
            None => self.fetch_list_accounts_email().await,
        };
        Ok((tokens, email))
    }

    pub async fn fetch_account_email(&self) -> Option<String> {
        if let Ok((_, Some(email))) = self.fetch_session_with_email().await {
            return Some(email);
        }
        self.fetch_list_accounts_email().await
    }

    async fn fetch_list_accounts_email(&self) -> Option<String> {
        if self.google_cookies.is_empty() {
            return None;
        }
        let cookie_val = HeaderValue::from_str(&self.google_cookies).ok()?;
        let resp = self
            .http_media
            .post("https://accounts.google.com/ListAccounts?gpsia=1&source=ogb&mo=1&origin=https://gemini.google.com")
            .header(COOKIE, cookie_val)
            .header(ORIGIN, "https://gemini.google.com")
            .header(REFERER, "https://gemini.google.com/")
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body("")
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let text = resp.text().await.ok()?;
        parse_list_accounts_email(&text)
    }

    pub async fn list_chats(
        &self,
        tokens: &GeminiSessionTokens,
    ) -> Result<Vec<GeminiChatSummary>, CoreError> {
        self.list_chats_with_progress(tokens, |_| {}).await
    }

    /// Fetches only the most recent page of unpinned chats, without paging through the account.
    pub async fn list_recent_chats(
        &self,
        tokens: &GeminiSessionTokens,
        limit: u32,
    ) -> Result<Vec<GeminiChatSummary>, CoreError> {
        let payload = json!([limit, null, [0, null, 1]]);
        let raw_text = self.post_batchexecute("MaZiqc", &payload, tokens).await?;
        Ok(parse_batchexecute_response(&raw_text)
            .iter()
            .filter(|f| f.rpc_id == "MaZiqc")
            .flat_map(|f| parse_gemini_chat_list(&f.payload).0)
            .collect())
    }

    pub async fn list_chats_with_progress<F>(
        &self,
        tokens: &GeminiSessionTokens,
        mut on_progress: F,
    ) -> Result<Vec<GeminiChatSummary>, CoreError>
    where
        F: FnMut(usize),
    {
        self.list_chats_from_cursor(tokens, None, |_, _, _| {}, &mut on_progress)
            .await
    }

    pub async fn list_chats_from_cursor<F, C>(
        &self,
        tokens: &GeminiSessionTokens,
        start_cursor: Option<String>,
        on_cursor: C,
        on_progress: F,
    ) -> Result<Vec<GeminiChatSummary>, CoreError>
    where
        C: FnMut(Option<&str>, usize, usize),
        F: FnMut(usize),
    {
        self.list_chats_with_early_stop(tokens, start_cursor, on_cursor, on_progress, |_| false)
            .await
            .map(|listing| listing.chats)
    }

    pub async fn list_chats_with_early_stop<F, C, S>(
        &self,
        tokens: &GeminiSessionTokens,
        start_cursor: Option<String>,
        mut on_cursor: C,
        mut on_progress: F,
        mut should_stop_page: S,
    ) -> Result<GeminiChatListing, CoreError>
    where
        C: FnMut(Option<&str>, usize, usize),
        F: FnMut(usize),
        S: FnMut(&[GeminiChatSummary]) -> bool,
    {
        let mut all_chats = Vec::new();
        let mut seen_ids = HashSet::new();
        let mut pinned_ok = true;
        let mut reached_end = false;

        // 1. Fetch pinned chats first ([page_size, cursor, [1, null, 1]])
        let mut pinned_cursor: Option<String> = None;
        let mut seen_pinned_cursors = HashSet::new();
        for _pinned_page in 0..20 {
            let payload = match &pinned_cursor {
                Some(c) => json!([100, c, [1, null, 1]]),
                None => json!([100, null, [1, null, 1]]),
            };
            let Ok(raw_text) = self.post_batchexecute("MaZiqc", &payload, tokens).await else {
                pinned_ok = false;
                break;
            };
            let parsed = parse_batchexecute_response(&raw_text);
            let mut next_pinned_cursor: Option<String> = None;
            let mut found_pinned = 0usize;
            for frame in parsed {
                if frame.rpc_id == "MaZiqc" && !frame.payload.is_null() {
                    let (chats, _) = parse_gemini_chat_list(&frame.payload);
                    for mut c in chats {
                        c.is_pinned = true;
                        if seen_ids.insert(c.external_id.clone()) {
                            all_chats.push(c);
                            found_pinned += 1;
                        }
                    }
                    if let Some(arr) = frame.payload.as_array()
                        && let Some(next_c) = arr.get(1).and_then(Value::as_str)
                        && !next_c.is_empty()
                    {
                        next_pinned_cursor = Some(next_c.to_string());
                    }
                }
            }
            if found_pinned > 0 {
                on_progress(all_chats.len());
            }
            match next_pinned_cursor {
                Some(c) if seen_pinned_cursors.insert(c.clone()) => pinned_cursor = Some(c),
                _ => break,
            }
        }

        // 2. Fetch regular (unpinned) chats ([page_size, cursor, [0, null, 1]])
        let mut cursor: Option<String> = start_cursor;

        let mut seen_cursors = HashSet::new();
        if let Some(ref c) = cursor {
            seen_cursors.insert(c.clone());
        }

        for page in 0..500 {
            let mut frames = Vec::new();
            let mut page_backoff_ms = 1200u64;
            let page_sizes: &[u64] = if page == 0 && cursor.is_none() {
                &[100, 20, 13, 5]
            } else {
                &[100, 20, 10, 5]
            };

            for attempt in 0..4 {
                let page_size = page_sizes[attempt.min(page_sizes.len() - 1)];
                let payload = match &cursor {
                    Some(c) => json!([page_size, c, [0, null, 1]]),
                    None => json!([page_size, null, [0, null, 1]]),
                };

                let raw_text = self.post_batchexecute("MaZiqc", &payload, tokens).await?;
                let parsed = parse_batchexecute_response(&raw_text);
                let has_valid = parsed
                    .iter()
                    .any(|f| f.rpc_id == "MaZiqc" && !f.payload.is_null());

                if has_valid {
                    tracing::debug!(
                        page,
                        page_size,
                        attempt,
                        raw_len = raw_text.len(),
                        frames = parsed.len(),
                        "MaZiqc page fetched"
                    );
                    frames = parsed;
                    break;
                }

                let raw_preview: String = raw_text.chars().take(400).collect();
                warn!(
                    page,
                    page_size,
                    attempt,
                    raw_len = raw_text.len(),
                    frames = parsed.len(),
                    raw_preview = %raw_preview.replace('\n', " "),
                    "MaZiqc returned null/empty payload"
                );

                if attempt < 3 {
                    tokio::time::sleep(Duration::from_millis(page_backoff_ms)).await;
                    page_backoff_ms *= 2;
                }
            }

            let page_loaded = !frames.is_empty();
            let mut page_next_cursor: Option<String> = None;
            let mut found_in_page = 0usize;
            let mut page_items = Vec::new();

            for frame in frames {
                if frame.rpc_id == "MaZiqc" {
                    let (chats, _) = parse_gemini_chat_list(&frame.payload);
                    for c in chats {
                        if seen_ids.insert(c.external_id.clone()) {
                            page_items.push(c.clone());
                            all_chats.push(c);
                            found_in_page += 1;
                        }
                    }
                    if let Some(arr) = frame.payload.as_array()
                        && let Some(next_c) = arr.get(1).and_then(Value::as_str)
                        && !next_c.is_empty()
                    {
                        page_next_cursor = Some(next_c.to_string());
                    }
                }
            }

            tracing::debug!(
                page,
                found_in_page,
                total_listed = all_chats.len(),
                has_next_cursor = page_next_cursor.is_some(),
                "MaZiqc page parsed"
            );

            on_cursor(page_next_cursor.as_deref(), all_chats.len(), found_in_page);
            on_progress(all_chats.len());

            if !page_items.is_empty() && should_stop_page(&page_items) {
                tracing::info!(
                    page,
                    total_listed = all_chats.len(),
                    "Gemini delta sync early-stop triggered"
                );
                reached_end = true;
                break;
            }

            match page_next_cursor {
                Some(next) if found_in_page > 0 && seen_cursors.insert(next.clone()) => {
                    cursor = Some(next);
                }
                next => {
                    reached_end = page_loaded && next.is_none();
                    break;
                }
            }

            tokio::time::sleep(Duration::from_millis(50)).await;
        }

        Ok(GeminiChatListing {
            chats: all_chats,
            complete: pinned_ok && reached_end,
        })
    }

    pub async fn fetch_chat(
        &self,
        tokens: &GeminiSessionTokens,
        external_id: &str,
        title: Option<&str>,
        index_map: &GeminiIndexMap,
    ) -> Result<ChatDocument, CoreError> {
        let clean_ext = external_id.strip_prefix("c_").unwrap_or(external_id);
        let payload = json!([format!("c_{clean_ext}"), 100, null, 1, [1], [4], null, 1]);

        for attempt in 0..2 {
            let raw_text = self.post_batchexecute("hNvQHb", &payload, tokens).await?;
            let frames = parse_batchexecute_response(&raw_text);

            if let Some(h_frame) = frames
                .into_iter()
                .find(|f| f.rpc_id == "hNvQHb" && !f.payload.is_null())
            {
                return parse_gemini_h_nv_q_hb(
                    clean_ext,
                    title,
                    &h_frame.payload,
                    index_map,
                    Utc::now(),
                );
            }

            if attempt == 0 {
                tokio::time::sleep(Duration::from_millis(900)).await;
            }
        }

        Err(CoreError::Sync(format!(
            "Пустой или отсутствующий ответ hNvQHb для чата {clean_ext}"
        )))
    }

    pub async fn download_attachment(&self, url: &str) -> Result<(Vec<u8>, String), CoreError> {
        let video_candidates = super::fife_video_candidate_urls(url);
        if !video_candidates.is_empty() {
            let mut fallback: Option<(Vec<u8>, String)> = None;
            for cand in video_candidates {
                if let Ok((bytes, mime)) = self.download_attachment_raw(&cand).await {
                    if super::is_video_bytes_or_mime(&mime, &bytes) {
                        return Ok((bytes, mime));
                    }
                    if fallback.is_none() {
                        fallback = Some((bytes, mime));
                    }
                }
            }
            if let Some(pair) = fallback {
                return Ok(pair);
            }
        }
        let full_url = super::normalize_full_size_media_url(url);
        if full_url != url {
            if let Ok(res) = self.download_attachment_raw(&full_url).await {
                return Ok(res);
            }
        }
        self.download_attachment_raw(url).await
    }

    async fn download_attachment_raw(&self, url: &str) -> Result<(Vec<u8>, String), CoreError> {
        let mut current_url = url.to_string();

        for _ in 0..6 {
            let parsed = reqwest::Url::parse(&current_url)
                .map_err(|e| CoreError::Sync(format!("Некорректный URL вложения {current_url}: {e}")))?;

            let mut req = self.http_media.get(parsed.clone());
            if let Some(host) = parsed.host_str()
                && (host == "google.com"
                    || host.ends_with(".google.com")
                    || host == "googleusercontent.com"
                    || host.ends_with(".googleusercontent.com"))
                && !self.google_cookies.is_empty()
                && let Ok(val) = HeaderValue::from_str(&self.google_cookies)
            {
                req = req.header(COOKIE, val);
            }

            let resp = req.send().await?;
            let status = resp.status();
            if status.is_redirection()
                && let Some(loc) = resp.headers().get(LOCATION).and_then(|v| v.to_str().ok())
            {
                current_url = parsed
                    .join(loc)
                    .map_err(|e| {
                        CoreError::Sync(format!(
                            "Некорректный редирект вложения {current_url} -> {loc}: {e}"
                        ))
                    })?
                    .to_string();
                continue;
            }

            if !status.is_success() {
                return Err(CoreError::Sync(format!(
                    "Ошибка скачивания вложения {url}: HTTP {status}"
                )));
            }

            let mime = resp
                .headers()
                .get(CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.split(';').next())
                .unwrap_or("application/octet-stream")
                .trim()
                .to_string();
            let bytes = resp.bytes().await?.to_vec();
            super::validate_media_response(&current_url, &mime, &bytes)?;
            return Ok((bytes, mime));
        }

        Err(CoreError::Sync(format!(
            "Слишком много редиректов при скачивании вложения {url}"
        )))
    }

    async fn post_batchexecute(
        &self,
        rpc_id: &str,
        payload: &Value,
        tokens: &GeminiSessionTokens,
    ) -> Result<String, CoreError> {
        let body = build_batchexecute_form_body(rpc_id, payload, &tokens.at_token);
        let mut backoff_ms = 2000u64;

        for attempt in 0..6 {
            let now_ms = Self::now_epoch_ms();
            let until_ms = self
                .rate_limit_until_ms
                .load(std::sync::atomic::Ordering::Acquire);
            if until_ms > now_ms {
                tokio::time::sleep(Duration::from_millis((until_ms - now_ms).min(60_000))).await;
            }

            let url = build_batchexecute_url(rpc_id, tokens, self.next_req_id());
            let resp = self
                .http
                .post(&url)
                .header(
                    CONTENT_TYPE,
                    "application/x-www-form-urlencoded;charset=UTF-8",
                )
                .body(body.clone())
                .send()
                .await?;

            let status = resp.status();
            let final_url = resp.url().to_string();
            if status.as_u16() == 429 && attempt < 5 {
                let retry_after_ms = resp
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.trim().parse::<u64>().ok())
                    .map(|secs| secs * 1000)
                    .unwrap_or(backoff_ms);
                let wait_ms = retry_after_ms.max(backoff_ms).min(60_000);
                let cooldown_target = Self::now_epoch_ms().saturating_add(wait_ms);
                self.rate_limit_until_ms
                    .fetch_max(cooldown_target, std::sync::atomic::Ordering::AcqRel);
                warn!(rpc_id, attempt, wait_ms, "Gemini returned 429, backing off");
                tokio::time::sleep(Duration::from_millis(wait_ms)).await;
                backoff_ms = (backoff_ms * 2).min(32_000);
                continue;
            }
            if status.as_u16() == 429 {
                return Err(CoreError::Auth(
                    "Google требует пройти капчу или ограничил запросы (HTTP 429). Нажмите «Обновить вход» у этого аккаунта в Настройках, пройдите капчу и повторите синхронизацию."
                        .to_string(),
                ));
            }
            if status.as_u16() == 401 || status.as_u16() == 403 {
                return Err(CoreError::Auth(
                    "Сессия истекла, войдите заново".to_string(),
                ));
            }
            if !status.is_success() {
                return Err(CoreError::Sync(format!(
                    "Ошибка RPC {rpc_id}: HTTP {status}"
                )));
            }

            let text = resp.text().await?;
            if is_captcha_challenge(&final_url, &text) {
                return Err(CoreError::Auth(
                    "Google требует пройти капчу. Нажмите «Обновить вход» у этого аккаунта в Настройках, пройдите проверку в окне и повторите синхронизацию."
                        .to_string(),
                ));
            }
            return Ok(text);
        }

        Err(CoreError::Auth(
            "Google требует пройти капчу или ограничил запросы (HTTP 429). Нажмите «Обновить вход» у этого аккаунта в Настройках, пройдите капчу и повторите синхронизацию."
                .to_string(),
        ))
    }
}

pub fn is_captcha_challenge(url: &str, body: &str) -> bool {
    let url_l = url.to_ascii_lowercase();
    if url_l.contains("/sorry/") || url_l.contains("signin/challenge") {
        return true;
    }
    let trimmed = body.trim_start();
    if trimmed.starts_with('<') {
        let lower = body.to_ascii_lowercase();
        if lower.contains("/sorry/")
            || lower.contains("g-recaptcha")
            || lower.contains("recaptcha/api")
            || lower.contains("unusual traffic")
        {
            return true;
        }
    }
    false
}

/// Best-effort detection of the signed-in Google account email from cookies (bounded to 8 seconds).
pub async fn detect_google_account_email(cookie_header: &str) -> Option<String> {
    let client = GeminiSyncClient::new(cookie_header).ok()?;
    tokio::time::timeout(Duration::from_secs(8), client.fetch_account_email())
        .await
        .ok()
        .flatten()
}
