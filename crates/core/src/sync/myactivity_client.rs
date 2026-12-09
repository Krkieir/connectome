use std::collections::HashMap;
use std::time::Duration;

use reqwest::header::{CONTENT_TYPE, COOKIE, HeaderMap, HeaderValue, LOCATION, REFERER, SET_COOKIE, USER_AGENT};
use reqwest::redirect::Policy;

use crate::{CHROME_USER_AGENT, CoreError, MyActivityEntry, parse_myactivity_html};

pub struct MyActivityClient {
    http: reqwest::Client,
    cookies: HashMap<String, String>,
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

        Ok(Self { http, cookies })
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

    pub async fn download_media(&self, url: &str) -> Result<(Vec<u8>, String), CoreError> {
        let resp = self
            .http
            .get(url)
            .header(COOKIE, self.cookie_header_value())
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(CoreError::Sync(format!(
                "Ошибка скачивания медиа MyActivity {url}: HTTP {}",
                resp.status()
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
        Ok((bytes, mime))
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
