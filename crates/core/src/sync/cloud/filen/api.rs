use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::CoreError;

use super::crypto;

const GATEWAY_HOSTS: &[&str] = &["https://gateway.filen.io", "https://gateway.filen.net"];
const INGEST_HOSTS: &[&str] = &["https://ingest.filen.io", "https://ingest.filen.net"];
const EGEST_HOSTS: &[&str] = &["https://egest.filen.io", "https://egest.filen.net"];

#[derive(Debug, Clone)]
pub struct AuthInfo {
    pub auth_version: i32,
    pub salt: String,
}

#[derive(Debug, Clone)]
pub struct LoginResult {
    pub api_key: String,
    pub master_keys: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FilenRemoteFolder {
    pub uuid: String,
    pub name: String,
    #[serde(default)]
    pub parent: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FilenRemoteFile {
    pub uuid: String,
    pub metadata: String,
    #[serde(default)]
    pub parent: String,
    #[serde(default)]
    pub chunks: u32,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub region: String,
    #[serde(default)]
    pub bucket: String,
    #[serde(default = "default_file_version")]
    pub version: i32,
}

fn default_file_version() -> i32 {
    2
}

#[derive(Debug, Clone, Default)]
pub struct FilenDirContent {
    pub folders: Vec<FilenRemoteFolder>,
    pub files: Vec<FilenRemoteFile>,
}

#[derive(Debug, Deserialize)]
struct FilenEnvelope {
    #[serde(default)]
    status: bool,
    #[serde(default)]
    message: String,
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    data: Value,
}

#[derive(Debug, Clone, Serialize)]
pub struct UploadDoneParams<'a> {
    pub uuid: &'a str,
    pub name: &'a str,
    #[serde(rename = "nameHashed")]
    pub name_hashed: &'a str,
    pub size: &'a str,
    pub chunks: u32,
    pub mime: &'a str,
    pub rm: &'a str,
    pub metadata: &'a str,
    pub version: i32,
    #[serde(rename = "uploadKey")]
    pub upload_key: &'a str,
}

#[derive(Debug, Clone, Serialize)]
pub struct UploadEmptyParams<'a> {
    pub uuid: &'a str,
    pub name: &'a str,
    #[serde(rename = "nameHashed")]
    pub name_hashed: &'a str,
    pub size: &'a str,
    pub parent: &'a str,
    pub mime: &'a str,
    pub metadata: &'a str,
    pub version: i32,
}

/// Thin async Filen HTTP API client over `reqwest`, mirroring Sponka's `FilenApi.kt`.
#[derive(Debug, Clone)]
pub struct FilenApi {
    http: reqwest::Client,
    api_key: Option<String>,
}

impl FilenApi {
    pub fn new(api_key: Option<String>) -> Result<Self, CoreError> {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(30))
            .timeout(Duration::from_secs(180))
            .build()
            .map_err(|e| CoreError::Sync(format!("Не удалось создать HTTP-клиент Filen: {e}")))?;
        Ok(Self { http, api_key })
    }

    pub fn set_api_key(&mut self, api_key: Option<String>) {
        self.api_key = api_key;
    }

    pub fn api_key(&self) -> Option<&str> {
        self.api_key.as_deref()
    }

    pub async fn auth_info(&self, email: &str) -> Result<AuthInfo, CoreError> {
        let data = self
            .post_json(GATEWAY_HOSTS, "/v3/auth/info", &json!({ "email": email }), false)
            .await?;
        let auth_version = data
            .get("authVersion")
            .and_then(|v| v.as_i64())
            .ok_or_else(|| CoreError::Sync("Filen не вернул authVersion".to_string()))?
            as i32;
        let salt = data
            .get("salt")
            .and_then(|v| v.as_str())
            .ok_or_else(|| CoreError::Sync("Filen не вернул salt".to_string()))?
            .to_string();
        Ok(AuthInfo { auth_version, salt })
    }

    pub async fn login(
        &self,
        email: &str,
        derived_password: &str,
        two_factor_code: &str,
        auth_version: i32,
    ) -> Result<LoginResult, CoreError> {
        let two_fa = if two_factor_code.trim().is_empty() {
            "XXXXXX"
        } else {
            two_factor_code.trim()
        };
        let body = json!({
            "email": email,
            "password": derived_password,
            "twoFactorCode": two_fa,
            "authVersion": auth_version,
        });
        let data = self
            .post_json(GATEWAY_HOSTS, "/v3/login", &body, false)
            .await?;
        let api_key = data
            .get("apiKey")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| CoreError::Sync("Filen не вернул apiKey".to_string()))?
            .to_string();
        let master_keys = data
            .get("masterKeys")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        Ok(LoginResult {
            api_key,
            master_keys,
        })
    }

    pub async fn base_folder_uuid(&self) -> Result<String, CoreError> {
        let data = self.get_json(GATEWAY_HOSTS, "/v3/user/baseFolder").await?;
        data.get("uuid")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .ok_or_else(|| CoreError::Sync("Filen не вернул uuid корневой папки".to_string()))
    }

    pub async fn dir_content(&self, uuid: &str) -> Result<FilenDirContent, CoreError> {
        let data = self
            .post_json(GATEWAY_HOSTS, "/v3/dir/content", &json!({ "uuid": uuid }), true)
            .await?;
        let folders = data
            .get("folders")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| serde_json::from_value::<FilenRemoteFolder>(v.clone()).ok())
                    .collect()
            })
            .unwrap_or_default();
        let files = data
            .get("uploads")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| serde_json::from_value::<FilenRemoteFile>(v.clone()).ok())
                    .collect()
            })
            .unwrap_or_default();
        Ok(FilenDirContent { folders, files })
    }

    pub async fn create_dir(
        &self,
        uuid: &str,
        encrypted_name: &str,
        name_hashed: &str,
        parent: &str,
    ) -> Result<String, CoreError> {
        let body = json!({
            "uuid": uuid,
            "name": encrypted_name,
            "nameHashed": name_hashed,
            "parent": parent,
        });
        let data = self
            .post_json(GATEWAY_HOSTS, "/v3/dir/create", &body, true)
            .await?;
        Ok(data
            .get("uuid")
            .and_then(|v| v.as_str())
            .unwrap_or(uuid)
            .to_string())
    }

    pub async fn trash_file(&self, uuid: &str) -> Result<(), CoreError> {
        self.post_json(
            GATEWAY_HOSTS,
            "/v3/file/trash",
            &json!({ "uuid": uuid }),
            true,
        )
        .await?;
        Ok(())
    }

    pub async fn trash_dir(&self, uuid: &str) -> Result<(), CoreError> {
        self.post_json(
            GATEWAY_HOSTS,
            "/v3/dir/trash",
            &json!({ "uuid": uuid }),
            true,
        )
        .await?;
        Ok(())
    }

    /// Uploads one encrypted chunk. Returns `(bucket, region)`.
    pub async fn upload_chunk(
        &self,
        uuid: &str,
        index: u32,
        parent: &str,
        upload_key: &str,
        encrypted: Vec<u8>,
    ) -> Result<(String, String), CoreError> {
        let buffer_hash = crypto::sha512_hex(&encrypted);
        let endpoint = format!(
            "/v3/upload?uuid={uuid}&index={index}&parent={parent}&uploadKey={upload_key}&hash={buffer_hash}"
        );
        // Checksum is SHA-512 of URL params JSON in the exact order: uuid, index, parent, uploadKey, hash.
        let params_json = format!(
            "{{\"uuid\":\"{uuid}\",\"index\":\"{index}\",\"parent\":\"{parent}\",\"uploadKey\":\"{upload_key}\",\"hash\":\"{buffer_hash}\"}}"
        );
        let checksum = crypto::sha512_hex(params_json.as_bytes());
        let data = self
            .post_binary(INGEST_HOSTS, &endpoint, encrypted, &checksum)
            .await?;
        let bucket = data
            .get("bucket")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let region = data
            .get("region")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        Ok((bucket, region))
    }

    pub async fn upload_done(&self, params: &UploadDoneParams<'_>) -> Result<(), CoreError> {
        let body = serde_json::to_value(params)?;
        self.post_json(GATEWAY_HOSTS, "/v3/upload/done", &body, true)
            .await?;
        Ok(())
    }

    /// 0-byte files have no chunks; `/v3/upload/done` rejects them with "Invalid chunks".
    pub async fn upload_empty(&self, params: &UploadEmptyParams<'_>) -> Result<(), CoreError> {
        let body = serde_json::to_value(params)?;
        self.post_json(GATEWAY_HOSTS, "/v3/upload/empty", &body, true)
            .await?;
        Ok(())
    }

    pub async fn download_chunk(
        &self,
        region: &str,
        bucket: &str,
        uuid: &str,
        index: u32,
    ) -> Result<Vec<u8>, CoreError> {
        let mut last_err: Option<String> = None;
        for host in EGEST_HOSTS {
            let url = format!("{host}/{region}/{bucket}/{uuid}/{index}");
            let mut req = self.http.get(&url).timeout(Duration::from_secs(60));
            if let Some(ref key) = self.api_key {
                req = req.bearer_auth(key);
            }
            match req.send().await {
                Ok(resp) => {
                    let status = resp.status();
                    if !status.is_success() {
                        last_err = Some(format!("Filen download HTTP {status}"));
                        continue;
                    }
                    match resp.bytes().await {
                        Ok(bytes) => return Ok(bytes.to_vec()),
                        Err(e) => last_err = Some(format!("Ошибка чтения чанка Filen: {e}")),
                    }
                }
                Err(e) => last_err = Some(format!("Ошибка сети Filen ({host}): {e}")),
            }
        }
        Err(CoreError::Sync(
            last_err.unwrap_or_else(|| "Не удалось скачать чанк Filen".to_string()),
        ))
    }

    async fn get_json(&self, hosts: &[&str], endpoint: &str) -> Result<Value, CoreError> {
        self.request_envelope(hosts, endpoint, reqwest::Method::GET, None, None, true, None)
            .await
    }

    async fn post_json(
        &self,
        hosts: &[&str],
        endpoint: &str,
        body: &Value,
        auth: bool,
    ) -> Result<Value, CoreError> {
        let bytes = serde_json::to_vec(body)?;
        self.request_envelope(
            hosts,
            endpoint,
            reqwest::Method::POST,
            Some(bytes),
            Some("application/json"),
            auth,
            None,
        )
        .await
    }

    async fn post_binary(
        &self,
        hosts: &[&str],
        endpoint: &str,
        body: Vec<u8>,
        checksum: &str,
    ) -> Result<Value, CoreError> {
        self.request_envelope(
            hosts,
            endpoint,
            reqwest::Method::POST,
            Some(body),
            Some("application/octet-stream"),
            true,
            Some(checksum),
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn request_envelope(
        &self,
        hosts: &[&str],
        endpoint: &str,
        method: reqwest::Method,
        body: Option<Vec<u8>>,
        content_type: Option<&str>,
        auth: bool,
        checksum: Option<&str>,
    ) -> Result<Value, CoreError> {
        let mut last_err: Option<String> = None;
        for host in hosts {
            let url = format!("{host}{endpoint}");
            let timeout_secs = if content_type == Some("application/octet-stream") {
                180
            } else {
                60
            };
            let mut req = self
                .http
                .request(method.clone(), &url)
                .header("Accept", "application/json")
                .timeout(Duration::from_secs(timeout_secs));
            if auth && let Some(ref key) = self.api_key {
                req = req.bearer_auth(key);
            }
            if let Some(cs) = checksum {
                req = req.header("Checksum", cs);
            }
            if let Some(ct) = content_type {
                req = req.header("Content-Type", ct);
            }
            if let Some(ref b) = body {
                req = req.body(b.clone());
            }

            let resp = match req.send().await {
                Ok(r) => r,
                Err(e) => {
                    last_err = Some(format!("Ошибка сети Filen ({host}): {e}"));
                    continue;
                }
            };

            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            if !status.is_success() {
                let snippet: String = text.chars().take(200).collect();
                return Err(CoreError::Sync(format!("Filen HTTP {status}: {snippet}")));
            }
            let env: FilenEnvelope = serde_json::from_str(&text)
                .map_err(|e| CoreError::Sync(format!("Некорректный JSON-ответ Filen: {e}")))?;
            if !env.status {
                let msg = if env.message.trim().is_empty() {
                    env.code.unwrap_or_else(|| "request failed".to_string())
                } else {
                    env.message
                };
                return Err(CoreError::Sync(format!("Filen: {msg}")));
            }
            return Ok(env.data);
        }
        Err(CoreError::Sync(
            last_err.unwrap_or_else(|| "Запрос к Filen не выполнен".to_string()),
        ))
    }
}
