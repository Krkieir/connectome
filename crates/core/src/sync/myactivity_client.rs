use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use reqwest::header::{
    CONTENT_TYPE, COOKIE, HeaderMap, HeaderValue, LOCATION, ORIGIN, REFERER, SET_COOKIE, USER_AGENT,
};
use reqwest::redirect::Policy;
use serde_json::{Value, json};

use crate::{
    CHROME_USER_AGENT, CoreError, GeminiSessionTokens, MyActivityEntry,
    build_batchexecute_form_body, extract_wiz_global_data, parse_batchexecute_response,
    parse_myactivity_ds4_value, parse_myactivity_html,
};

pub struct MyActivityClient {
    http: reqwest::Client,
    cookies: HashMap<String, String>,
    tokens: Option<GeminiSessionTokens>,
    req_counter: AtomicU64,
}

impl MyActivityClient {
    pub fn new(cookie_header: &str) -> Result<Self, CoreError> {
        let mut headers = HeaderMap::new();
        headers.insert(USER_AGENT, HeaderValue::from_static(CHROME_USER_AGENT));
        headers.insert(
            REFERER,
            HeaderValue::from_static("https://myactivity.google.com/product/gemini"),
        );

        let mut cookies = HashMap::new();
        for part in cookie_header.split(';') {
            if let Some((k, v)) = part.trim().split_once('=') {
                let k = k.trim();
                let v = v.trim();
                if !k.is_empty() {
                    cookies.insert(k.to_string(), v.to_string());
                }
            }
        }
        if cookies.is_empty() {
            return Err(CoreError::Auth("Пустой заголовок Cookie".to_string()));
        }

        let http = reqwest::Client::builder()
            .default_headers(headers)
            .redirect(Policy::none())
            .timeout(Duration::from_secs(30))
            .build()?;

        Ok(Self {
            http,
            cookies,
            tokens: None,
            req_counter: AtomicU64::new(100_000),
        })
    }

    fn cookie_header_value(&self) -> String {
        self.cookies
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; ")
    }

    pub async fn fetch_page(
        &mut self,
        cursor: Option<&str>,
    ) -> Result<(Vec<MyActivityEntry>, Option<String>), CoreError> {
        if let Some(ct) = cursor
            && let Some(tokens) = self.tokens.clone()
        {
            return self.fetch_batchexecute_page(&tokens, ct).await;
        }

        let mut current_url = match cursor {
            Some(ct) => format!(
                "https://myactivity.google.com/product/gemini?hl=ru&ct={}",
                urlencoding_simple(ct)
            ),
            None => "https://myactivity.google.com/product/gemini?hl=ru".to_string(),
        };

        for _hop in 0..8 {
            let resp = self
                .http
                .get(&current_url)
                .header(COOKIE, self.cookie_header_value())
                .send()
                .await?;

            // Merge any Set-Cookie (e.g. OSID issued during passive=1209600 redirect)
            for val in resp.headers().get_all(SET_COOKIE) {
                if let Ok(s) = val.to_str()
                    && let Some(kv) = s.split(';').next()
                    && let Some((k, v)) = kv.trim().split_once('=')
                {
                    self.cookies.insert(k.trim().to_string(), v.trim().to_string());
                }
            }

            let status = resp.status();
            if status.is_redirection()
                && let Some(loc) = resp.headers().get(LOCATION).and_then(|v| v.to_str().ok())
            {
                let next_url = if loc.starts_with("http") {
                    loc.to_string()
                } else if let Ok(base) = reqwest::Url::parse(&current_url) {
                    base.join(loc).map(|u| u.to_string()).unwrap_or_else(|_| loc.to_string())
                } else {
                    loc.to_string()
                };
                tracing::debug!(from = %current_url, to = %next_url, "MyActivity redirect");
                current_url = next_url;
                continue;
            }

            tracing::info!(final_url = %current_url, %status, "MyActivity HTTP response");
            if current_url.contains("accounts.google.com") {
                return Err(CoreError::Auth(
                    "Требуется авторизация на myactivity.google.com (нет куки OSID — скопируйте Cookie именно с запроса к myactivity.google.com)"
                        .to_string(),
                ));
            }
            if !status.is_success() {
                return Err(CoreError::Sync(format!(
                    "Ошибка MyActivity HTTP {status}"
                )));
            }

            let html = resp.text().await?;
            if let Ok(tokens) = extract_wiz_global_data(&html) {
                tracing::debug!(bl = %tokens.bl, f_sid = %tokens.f_sid, "Extracted MyActivity WIZ tokens");
                self.tokens = Some(tokens);
            }
            let (entries, next_cursor) = parse_myactivity_html(&html);
            tracing::info!(
                html_len = html.len(),
                entries = entries.len(),
                has_next_cursor = next_cursor.is_some(),
                "MyActivity HTML parsed"
            );
            return Ok((entries, next_cursor));
        }

        Err(CoreError::Sync("Too many redirects on myactivity.google.com".to_string()))
    }

    async fn fetch_batchexecute_page(
        &self,
        tokens: &GeminiSessionTokens,
        cursor: &str,
    ) -> Result<(Vec<MyActivityEntry>, Option<String>), CoreError> {
        let req_id = self.req_counter.fetch_add(100_000, Ordering::Relaxed);
        let url = format!(
            "https://myactivity.google.com/_/FootprintsMyactivityUi/data/batchexecute?rpcids=y3VFHd&source-path=%2Fproduct%2Fgemini&bl={}&f.sid={}&hl=ru&_reqid={}&rt=c",
            urlencoding_simple(&tokens.bl),
            urlencoding_simple(&tokens.f_sid),
            req_id
        );
        let inner = json!([
            [Value::Null, Value::Null, Value::Null, Value::Null, Value::Null, Value::Null, Value::Null, ["bard"]],
            cursor,
            100
        ]);
        let body = build_batchexecute_form_body("y3VFHd", &inner, &tokens.at_token);

        let resp = self
            .http
            .post(&url)
            .header(COOKIE, self.cookie_header_value())
            .header(ORIGIN, "https://myactivity.google.com")
            .header(
                CONTENT_TYPE,
                "application/x-www-form-urlencoded;charset=utf-8",
            )
            .body(body)
            .send()
            .await?;

        let status = resp.status();
        if !status.is_success() {
            return Err(CoreError::Sync(format!(
                "Ошибка MyActivity batchexecute y3VFHd HTTP {status}"
            )));
        }
        let text = resp.text().await?;
        let frames = parse_batchexecute_response(&text);
        let Some(frame) = frames.into_iter().find(|f| f.rpc_id == "y3VFHd") else {
            return Err(CoreError::Sync(
                "Ответ MyActivity batchexecute не содержит фрейм y3VFHd".to_string(),
            ));
        };
        let (entries, next_cursor) = parse_myactivity_ds4_value(&frame.payload);
        tracing::info!(
            entries = entries.len(),
            has_next_cursor = next_cursor.is_some(),
            "MyActivity batchexecute y3VFHd parsed"
        );
        Ok((entries, next_cursor))
    }

    pub async fn download_media(&self, url: &str) -> Result<(Vec<u8>, String), CoreError> {
        let full_url = super::normalize_full_size_media_url(url);
        if full_url != url {
            if let Ok(res) = self.download_media_raw(&full_url).await {
                return Ok(res);
            }
        }
        self.download_media_raw(url).await
    }

    async fn download_media_raw(&self, url: &str) -> Result<(Vec<u8>, String), CoreError> {
        let mut current_url = url.to_string();
        for _hop in 0..5 {
            let mut req = self.http.get(&current_url);
            if let Ok(parsed) = reqwest::Url::parse(&current_url)
                && let Some(host) = parsed.host_str()
                && (host.ends_with("google.com") || host.ends_with("googleusercontent.com"))
            {
                req = req.header(COOKIE, self.cookie_header_value());
            }

            let resp = req.send().await?;
            let status = resp.status();
            if status.is_redirection()
                && let Some(loc) = resp.headers().get(LOCATION).and_then(|v| v.to_str().ok())
            {
                current_url = if loc.starts_with("http") {
                    loc.to_string()
                } else if let Ok(base) = reqwest::Url::parse(&current_url) {
                    base.join(loc)
                        .map(|u| u.to_string())
                        .unwrap_or_else(|_| loc.to_string())
                } else {
                    loc.to_string()
                };
                continue;
            }

            if !status.is_success() {
                return Err(CoreError::Sync(format!(
                    "Ошибка скачивания медиа MyActivity {current_url}: HTTP {status}"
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
            "Too many redirects downloading MyActivity media {url}"
        )))
    }
}

fn urlencoding_simple(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => {
                out.push('%');
                out.push_str(&format!("{byte:02X}"));
            }
        }
    }
    out
}
