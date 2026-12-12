use std::time::Duration;

use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{AiError, AiProviderKind, AiProviderProfile};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

impl ChatMessage {
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: "system".to_string(),
            content: content.into(),
        }
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: "user".to_string(),
            content: content.into(),
        }
    }

    pub fn assistant(content: impl Into<String>) -> Self {
        Self {
            role: "assistant".to_string(),
            content: content.into(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct LlmRequest {
    pub model: String,
    pub messages: Vec<ChatMessage>,
    pub temperature: Option<f32>,
    pub max_tokens: Option<u32>,
    pub json_mode: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LlmResponse {
    pub content: String,
    pub model: String,
}

#[derive(Clone)]
pub struct LlmClient {
    http: Client,
    profile: AiProviderProfile,
}

impl LlmClient {
    pub fn new(profile: AiProviderProfile) -> Result<Self, AiError> {
        let http = Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(180))
            .build()?;
        Ok(Self { http, profile })
    }

    pub fn profile(&self) -> &AiProviderProfile {
        &self.profile
    }

    pub async fn complete(&self, req: &LlmRequest) -> Result<LlmResponse, AiError> {
        match self.profile.kind {
            AiProviderKind::OpenAiCompatible => self.complete_openai(req).await,
            AiProviderKind::Anthropic => self.complete_anthropic(req).await,
            AiProviderKind::Gemini => self.complete_gemini(req).await,
        }
    }

    pub async fn stream_complete<F>(
        &self,
        req: &LlmRequest,
        mut on_delta: F,
    ) -> Result<LlmResponse, AiError>
    where
        F: FnMut(&str) + Send,
    {
        match self.profile.kind {
            AiProviderKind::OpenAiCompatible => self.stream_openai(req, &mut on_delta).await,
            AiProviderKind::Anthropic => self.stream_anthropic(req, &mut on_delta).await,
            AiProviderKind::Gemini => self.stream_gemini(req, &mut on_delta).await,
        }
    }

    pub async fn list_models(&self) -> Result<Vec<String>, AiError> {
        let base = self.profile.base_url.trim_end_matches('/');
        match self.profile.kind {
            AiProviderKind::OpenAiCompatible => {
                let mut rb = self.http.get(format!("{base}/models"));
                if let Some(key) = self.profile.api_key.as_deref().filter(|k| !k.is_empty()) {
                    rb = rb.bearer_auth(key);
                }
                let resp = rb.send().await?;
                let body = check_json_response(resp).await?;
                let mut models: Vec<String> = body["data"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v["id"].as_str().map(str::to_string))
                    .collect();
                models.sort();
                Ok(models)
            }
            AiProviderKind::Anthropic => {
                let Some(key) = self.profile.api_key.as_deref().filter(|k| !k.is_empty()) else {
                    return Err(AiError::Config("Anthropic API key is required".into()));
                };
                let resp = self
                    .http
                    .get(format!("{base}/models"))
                    .header("x-api-key", key)
                    .header("anthropic-version", "2023-06-01")
                    .send()
                    .await?;
                let body = check_json_response(resp).await?;
                let mut models: Vec<String> = body["data"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v["id"].as_str().map(str::to_string))
                    .collect();
                models.sort();
                Ok(models)
            }
            AiProviderKind::Gemini => {
                let Some(key) = self.profile.api_key.as_deref().filter(|k| !k.is_empty()) else {
                    return Err(AiError::Config("Gemini API key is required".into()));
                };
                let resp = self
                    .http
                    .get(format!("{base}/models?key={key}"))
                    .send()
                    .await?;
                let body = check_json_response(resp).await?;
                let mut models: Vec<String> = body["models"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| {
                        v["name"]
                            .as_str()
                            .map(|s| s.strip_prefix("models/").unwrap_or(s).to_string())
                    })
                    .collect();
                models.sort();
                Ok(models)
            }
        }
    }

    pub async fn embed(&self, model: &str, texts: &[&str]) -> Result<Vec<Vec<f32>>, AiError> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let base = self.profile.base_url.trim_end_matches('/');
        match self.profile.kind {
            AiProviderKind::OpenAiCompatible => {
                let payload = json!({
                    "model": model,
                    "input": texts,
                });
                let mut rb = self.http.post(format!("{base}/embeddings")).json(&payload);
                if let Some(key) = self.profile.api_key.as_deref().filter(|k| !k.is_empty()) {
                    rb = rb.bearer_auth(key);
                }
                let resp = rb.send().await?;
                let body = check_json_response(resp).await?;
                let data = body["data"].as_array().ok_or_else(|| AiError::Provider {
                    status: 500,
                    message: "Missing 'data' array in embeddings response".into(),
                })?;
                let mut out = vec![Vec::new(); texts.len()];
                for (i, item) in data.iter().enumerate() {
                    let idx = item["index"].as_u64().map(|n| n as usize).unwrap_or(i);
                    let vec_vals: Vec<f32> = item["embedding"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|v| v.as_f64().map(|f| f as f32))
                        .collect();
                    if idx < out.len() {
                        out[idx] = vec_vals;
                    }
                }
                Ok(out)
            }
            AiProviderKind::Gemini => {
                let Some(key) = self.profile.api_key.as_deref().filter(|k| !k.is_empty()) else {
                    return Err(AiError::Config("Gemini API key is required".into()));
                };
                let model_path = if model.starts_with("models/") {
                    model.to_string()
                } else {
                    format!("models/{model}")
                };
                let requests: Vec<Value> = texts
                    .iter()
                    .map(|t| {
                        json!({
                            "model": model_path,
                            "content": { "parts": [{ "text": t }] }
                        })
                    })
                    .collect();
                let resp = self
                    .http
                    .post(format!("{base}/{model_path}:batchEmbedContents?key={key}"))
                    .json(&json!({ "requests": requests }))
                    .send()
                    .await?;
                let body = check_json_response(resp).await?;
                let embeddings = body["embeddings"]
                    .as_array()
                    .ok_or_else(|| AiError::Provider {
                        status: 500,
                        message: "Missing 'embeddings' array in Gemini response".into(),
                    })?;
                Ok(embeddings
                    .iter()
                    .map(|e| {
                        e["values"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|v| v.as_f64().map(|f| f as f32))
                            .collect()
                    })
                    .collect())
            }
            AiProviderKind::Anthropic => Err(AiError::Config(
                "Anthropic does not provide an embeddings endpoint; use OpenAI-compatible or Gemini for embeddings".into(),
            )),
        }
    }

    async fn complete_openai(&self, req: &LlmRequest) -> Result<LlmResponse, AiError> {
        let base = self.profile.base_url.trim_end_matches('/');
        let mut payload = json!({
            "model": req.model,
            "messages": req.messages,
            "stream": false,
        });
        if let Some(t) = req.temperature {
            payload["temperature"] = json!(t);
        }
        if let Some(max) = req.max_tokens {
            payload["max_tokens"] = json!(max);
        }
        if req.json_mode {
            payload["response_format"] = json!({ "type": "json_object" });
        }

        let mut rb = self
            .http
            .post(format!("{base}/chat/completions"))
            .json(&payload);
        if let Some(key) = self.profile.api_key.as_deref().filter(|k| !k.is_empty()) {
            rb = rb.bearer_auth(key);
        }
        let resp = rb.send().await?;
        let body = check_json_response(resp).await?;
        let content = body["choices"][0]["message"]["content"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let model = body["model"].as_str().unwrap_or(&req.model).to_string();
        Ok(LlmResponse { content, model })
    }

    async fn stream_openai<F>(&self, req: &LlmRequest, on_delta: &mut F) -> Result<LlmResponse, AiError>
    where
        F: FnMut(&str) + Send,
    {
        let base = self.profile.base_url.trim_end_matches('/');
        let mut payload = json!({
            "model": req.model,
            "messages": req.messages,
            "stream": true,
        });
        if let Some(t) = req.temperature {
            payload["temperature"] = json!(t);
        }
        if let Some(max) = req.max_tokens {
            payload["max_tokens"] = json!(max);
        }

        let mut rb = self
            .http
            .post(format!("{base}/chat/completions"))
            .json(&payload);
        if let Some(key) = self.profile.api_key.as_deref().filter(|k| !k.is_empty()) {
            rb = rb.bearer_auth(key);
        }
        let mut resp = rb.send().await?;
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let text = resp.text().await.unwrap_or_default();
            return Err(AiError::Provider {
                status,
                message: text,
            });
        }

        let mut full = String::new();
        let mut buf = String::new();
        while let Some(chunk) = resp.chunk().await? {
            buf.push_str(&String::from_utf8_lossy(&chunk));
            while let Some(pos) = buf.find('\n') {
                let line = buf[..pos].trim().to_string();
                buf.drain(..=pos);
                if let Some(data) = line.strip_prefix("data:") {
                    let data = data.trim();
                    if data == "[DONE]" {
                        continue;
                    }
                    if let Ok(val) = serde_json::from_str::<Value>(data) {
                        if let Some(delta) = val["choices"][0]["delta"]["content"].as_str() {
                            if !delta.is_empty() {
                                full.push_str(delta);
                                on_delta(delta);
                            }
                        }
                    }
                }
            }
        }
        Ok(LlmResponse {
            content: full,
            model: req.model.clone(),
        })
    }

    async fn complete_anthropic(&self, req: &LlmRequest) -> Result<LlmResponse, AiError> {
        let Some(key) = self.profile.api_key.as_deref().filter(|k| !k.is_empty()) else {
            return Err(AiError::Config("Anthropic API key is required".into()));
        };
        let base = self.profile.base_url.trim_end_matches('/');
        let (system, messages) = split_system_messages(&req.messages);
        let mut payload = json!({
            "model": req.model,
            "max_tokens": req.max_tokens.unwrap_or(4096),
            "messages": messages,
        });
        if !system.is_empty() {
            payload["system"] = json!(system);
        }
        if let Some(t) = req.temperature {
            payload["temperature"] = json!(t);
        }

        let resp = self
            .http
            .post(format!("{base}/messages"))
            .header("x-api-key", key)
            .header("anthropic-version", "2023-06-01")
            .json(&payload)
            .send()
            .await?;
        let body = check_json_response(resp).await?;
        let content = body["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|block| block["text"].as_str())
            .collect::<Vec<_>>()
            .join("");
        let model = body["model"].as_str().unwrap_or(&req.model).to_string();
        Ok(LlmResponse { content, model })
    }

    async fn stream_anthropic<F>(
        &self,
        req: &LlmRequest,
        on_delta: &mut F,
    ) -> Result<LlmResponse, AiError>
    where
        F: FnMut(&str) + Send,
    {
        let Some(key) = self.profile.api_key.as_deref().filter(|k| !k.is_empty()) else {
            return Err(AiError::Config("Anthropic API key is required".into()));
        };
        let base = self.profile.base_url.trim_end_matches('/');
        let (system, messages) = split_system_messages(&req.messages);
        let mut payload = json!({
            "model": req.model,
            "max_tokens": req.max_tokens.unwrap_or(4096),
            "messages": messages,
            "stream": true,
        });
        if !system.is_empty() {
            payload["system"] = json!(system);
        }
        if let Some(t) = req.temperature {
            payload["temperature"] = json!(t);
        }

        let mut resp = self
            .http
            .post(format!("{base}/messages"))
            .header("x-api-key", key)
            .header("anthropic-version", "2023-06-01")
            .json(&payload)
            .send()
            .await?;
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let text = resp.text().await.unwrap_or_default();
            return Err(AiError::Provider {
                status,
                message: text,
            });
        }

        let mut full = String::new();
        let mut buf = String::new();
        while let Some(chunk) = resp.chunk().await? {
            buf.push_str(&String::from_utf8_lossy(&chunk));
            while let Some(pos) = buf.find('\n') {
                let line = buf[..pos].trim().to_string();
                buf.drain(..=pos);
                if let Some(data) = line.strip_prefix("data:") {
                    if let Ok(val) = serde_json::from_str::<Value>(data.trim()) {
                        if val["type"] == "content_block_delta" {
                            if let Some(delta) = val["delta"]["text"].as_str() {
                                if !delta.is_empty() {
                                    full.push_str(delta);
                                    on_delta(delta);
                                }
                            }
                        }
                    }
                }
            }
        }
        Ok(LlmResponse {
            content: full,
            model: req.model.clone(),
        })
    }

    async fn complete_gemini(&self, req: &LlmRequest) -> Result<LlmResponse, AiError> {
        let Some(key) = self.profile.api_key.as_deref().filter(|k| !k.is_empty()) else {
            return Err(AiError::Config("Gemini API key is required".into()));
        };
        let base = self.profile.base_url.trim_end_matches('/');
        let payload = build_gemini_payload(req);
        let resp = self
            .http
            .post(format!("{base}/models/{}:generateContent?key={key}", req.model))
            .json(&payload)
            .send()
            .await?;
        let body = check_json_response(resp).await?;
        let content = body["candidates"][0]["content"]["parts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| p["text"].as_str())
            .collect::<Vec<_>>()
            .join("");
        Ok(LlmResponse {
            content,
            model: req.model.clone(),
        })
    }

    async fn stream_gemini<F>(&self, req: &LlmRequest, on_delta: &mut F) -> Result<LlmResponse, AiError>
    where
        F: FnMut(&str) + Send,
    {
        let Some(key) = self.profile.api_key.as_deref().filter(|k| !k.is_empty()) else {
            return Err(AiError::Config("Gemini API key is required".into()));
        };
        let base = self.profile.base_url.trim_end_matches('/');
        let payload = build_gemini_payload(req);
        let mut resp = self
            .http
            .post(format!(
                "{base}/models/{}:streamGenerateContent?alt=sse&key={key}",
                req.model
            ))
            .json(&payload)
            .send()
            .await?;
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let text = resp.text().await.unwrap_or_default();
            return Err(AiError::Provider {
                status,
                message: text,
            });
        }

        let mut full = String::new();
        let mut buf = String::new();
        while let Some(chunk) = resp.chunk().await? {
            buf.push_str(&String::from_utf8_lossy(&chunk));
            while let Some(pos) = buf.find('\n') {
                let line = buf[..pos].trim().to_string();
                buf.drain(..=pos);
                if let Some(data) = line.strip_prefix("data:") {
                    if let Ok(val) = serde_json::from_str::<Value>(data.trim()) {
                        if let Some(parts) = val["candidates"][0]["content"]["parts"].as_array() {
                            for p in parts {
                                if let Some(delta) = p["text"].as_str() {
                                    if !delta.is_empty() {
                                        full.push_str(delta);
                                        on_delta(delta);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        Ok(LlmResponse {
            content: full,
            model: req.model.clone(),
        })
    }
}

fn split_system_messages(messages: &[ChatMessage]) -> (String, Vec<ChatMessage>) {
    let mut sys = Vec::new();
    let mut rest = Vec::new();
    for m in messages {
        if m.role == "system" {
            sys.push(m.content.clone());
        } else {
            rest.push(m.clone());
        }
    }
    (sys.join("\n\n"), rest)
}

fn build_gemini_payload(req: &LlmRequest) -> Value {
    let (system, rest) = split_system_messages(&req.messages);
    let contents: Vec<Value> = rest
        .into_iter()
        .map(|m| {
            let role = if m.role == "assistant" { "model" } else { "user" };
            json!({
                "role": role,
                "parts": [{ "text": m.content }]
            })
        })
        .collect();
    let mut gen_cfg = serde_json::Map::new();
    if let Some(t) = req.temperature {
        gen_cfg.insert("temperature".into(), json!(t));
    }
    if let Some(max) = req.max_tokens {
        gen_cfg.insert("maxOutputTokens".into(), json!(max));
    }
    if req.json_mode {
        gen_cfg.insert("responseMimeType".into(), json!("application/json"));
    }

    let mut payload = json!({ "contents": contents });
    if !system.is_empty() {
        payload["systemInstruction"] = json!({ "parts": [{ "text": system }] });
    }
    if !gen_cfg.is_empty() {
        payload["generationConfig"] = Value::Object(gen_cfg);
    }
    payload
}

async fn check_json_response(resp: reqwest::Response) -> Result<Value, AiError> {
    let status = resp.status();
    let text = resp.text().await?;
    if !status.is_success() {
        return Err(AiError::Provider {
            status: status.as_u16(),
            message: text,
        });
    }
    let val: Value = serde_json::from_str(&text)?;
    Ok(val)
}
