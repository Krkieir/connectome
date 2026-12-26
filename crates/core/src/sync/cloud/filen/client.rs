use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::CoreError;

use super::api::{FilenApi, FilenRemoteFile, FilenRemoteFolder, UploadDoneParams, UploadEmptyParams};
use super::crypto;

const CHUNK_SIZE: usize = 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FilenSession {
    pub email: String,
    pub api_key: String,
    pub master_keys: Vec<String>,
    pub auth_version: i32,
    pub base_folder_uuid: String,
}

#[derive(Debug, Clone)]
pub struct FilenFileMetadata {
    pub name: String,
    pub size: u64,
    pub mime: String,
    pub key: String,
    pub last_modified_ms: i64,
    pub hash: Option<String>,
}

#[derive(Debug, Clone)]
pub struct DecryptedDirContent {
    pub folders: Vec<(String, FilenRemoteFolder)>,
    pub files: Vec<(FilenRemoteFile, FilenFileMetadata)>,
}

/// High-level Filen operations over [`FilenApi`] and `crypto`.
/// Mirrors Sponka's `FilenClient.kt` (v2 file encryption scheme).
#[derive(Debug, Clone)]
pub struct FilenClient {
    api: FilenApi,
    session: FilenSession,
}

impl FilenClient {
    pub fn new(api: FilenApi, session: FilenSession) -> Self {
        Self { api, session }
    }

    pub fn session(&self) -> &FilenSession {
        &self.session
    }

    /// Current (last) master key encrypts new metadata; all keys are tried when decrypting.
    fn enc_key(&self) -> Result<&str, CoreError> {
        self.session
            .master_keys
            .last()
            .map(String::as_str)
            .ok_or_else(|| CoreError::Sync("У сессии Filen отсутствует master key".to_string()))
    }

    pub async fn login(
        mut api: FilenApi,
        email: &str,
        password: &str,
        two_factor_code: &str,
    ) -> Result<FilenSession, CoreError> {
        let email_trimmed = email.trim();
        let info = api.auth_info(email_trimmed).await?;
        let derived = crypto::derive_auth(password, &info.salt, info.auth_version)?;
        let result = api
            .login(email_trimmed, &derived.password, two_factor_code, info.auth_version)
            .await?;
        api.set_api_key(Some(result.api_key.clone()));

        let mut seen = HashSet::new();
        let mut keys = Vec::new();
        if let Some(blob) = result.master_keys {
            let derived_mk = vec![derived.master_key.clone()];
            if let Some(plain) = crypto::decrypt_metadata(&blob, &derived_mk) {
                for part in plain.split('|') {
                    let trimmed = part.trim();
                    if !trimmed.is_empty() && seen.insert(trimmed.to_string()) {
                        keys.push(trimmed.to_string());
                    }
                }
            }
        }
        if seen.insert(derived.master_key.clone()) {
            keys.push(derived.master_key);
        }

        let base_folder_uuid = api.base_folder_uuid().await?;
        Ok(FilenSession {
            email: email_trimmed.to_string(),
            api_key: result.api_key,
            master_keys: keys,
            auth_version: info.auth_version,
            base_folder_uuid,
        })
    }

    /// One request per folder: decrypted subfolder names and file metadata together.
    /// Any item that cannot be decrypted fails the run so it is never mistaken for a delete.
    pub async fn list_decrypted(&self, parent_uuid: &str) -> Result<DecryptedDirContent, CoreError> {
        let content = self.api.dir_content(parent_uuid).await?;
        let mut folders = Vec::with_capacity(content.folders.len());
        for f in content.folders {
            let name = self.decrypt_name(&f.name).ok_or_else(|| {
                CoreError::Sync(format!("Не удалось расшифровать имя папки {}", f.uuid))
            })?;
            folders.push((name, f));
        }
        let mut files = Vec::with_capacity(content.files.len());
        for file in content.files {
            let meta = self.decrypt_file_metadata(&file.metadata).ok_or_else(|| {
                CoreError::Sync(format!("Не удалось расшифровать метаданные файла {}", file.uuid))
            })?;
            files.push((file, meta));
        }
        Ok(DecryptedDirContent { folders, files })
    }

    pub async fn create_folder(&self, parent_uuid: &str, name: &str) -> Result<String, CoreError> {
        let uuid = crypto::uuid_v4();
        let name_json = json!({ "name": name }).to_string();
        let name_enc = crypto::encrypt_metadata(&name_json, self.enc_key()?)?;
        let name_hashed = crypto::hash_file_name_v2(name);
        self.api
            .create_dir(&uuid, &name_enc, &name_hashed, parent_uuid)
            .await
    }

    pub async fn ensure_folder_path(
        &self,
        parent_uuid: &str,
        segments: &[String],
    ) -> Result<String, CoreError> {
        let mut current = parent_uuid.to_string();
        for seg in segments {
            let existing = self.list_decrypted(&current).await?.folders;
            let found = existing
                .into_iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(seg));
            current = match found {
                Some((_, folder)) => folder.uuid,
                None => self.create_folder(&current, seg).await?,
            };
        }
        Ok(current)
    }

    /// Reads `local_path` one 1 MiB chunk at a time so only one chunk stays in memory.
    pub async fn upload_file(
        &self,
        parent_uuid: &str,
        file_name: &str,
        local_path: &Path,
        last_modified_ms: i64,
    ) -> Result<String, CoreError> {
        let key = crypto::generate_file_key();
        let upload_key = crypto::random_string(32);
        let rm = crypto::random_string(32);
        let uuid = crypto::uuid_v4();
        let path_owned = local_path.to_path_buf();
        let hash = tokio::task::spawn_blocking(move || crypto::sha512_hex_file(&path_owned))
            .await
            .map_err(|e| CoreError::Sync(format!("Ошибка вычисления SHA-512: {e}")))??;

        let mut file = File::open(local_path)?;
        let mut buf = vec![0u8; CHUNK_SIZE];
        let mut size: u64 = 0;
        let mut chunks: u32 = 0;

        loop {
            let mut n = 0usize;
            while n < buf.len() {
                let read = file.read(&mut buf[n..])?;
                if read == 0 {
                    break;
                }
                n += read;
            }
            if n == 0 {
                break;
            }
            let encrypted = crypto::encrypt_chunk(&buf[..n], &key)?;
            self.api
                .upload_chunk(&uuid, chunks, parent_uuid, &upload_key, encrypted)
                .await?;
            chunks += 1;
            size += n as u64;
            if n < buf.len() {
                break;
            }
        }

        let mime = "application/octet-stream";
        let metadata_json = json!({
            "name": file_name,
            "size": size,
            "mime": mime,
            "key": key,
            "lastModified": last_modified_ms,
            "hash": hash,
        })
        .to_string();

        let encrypted_name = crypto::encrypt_metadata(file_name, &key)?;
        let name_hashed = crypto::hash_file_name_v2(file_name);
        let encrypted_size = crypto::encrypt_metadata(&size.to_string(), &key)?;
        let encrypted_mime = crypto::encrypt_metadata(mime, &key)?;
        let metadata = crypto::encrypt_metadata(&metadata_json, self.enc_key()?)?;

        if chunks == 0 {
            self.api
                .upload_empty(&UploadEmptyParams {
                    uuid: &uuid,
                    name: &encrypted_name,
                    name_hashed: &name_hashed,
                    size: &encrypted_size,
                    parent: parent_uuid,
                    mime: &encrypted_mime,
                    metadata: &metadata,
                    version: 2,
                })
                .await?;
        } else {
            self.api
                .upload_done(&UploadDoneParams {
                    uuid: &uuid,
                    name: &encrypted_name,
                    name_hashed: &name_hashed,
                    size: &encrypted_size,
                    chunks,
                    mime: &encrypted_mime,
                    rm: &rm,
                    metadata: &metadata,
                    version: 2,
                    upload_key: &upload_key,
                })
                .await?;
        }

        Ok(uuid)
    }

    pub async fn download_file(
        &self,
        region: &str,
        bucket: &str,
        uuid: &str,
        chunks: u32,
        file_key: &str,
        expected_size: u64,
        expected_hash: Option<&str>,
        name_for_error: &str,
        dest_path: &Path,
    ) -> Result<(), CoreError> {
        if let Some(parent) = dest_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut out = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(dest_path)?;
        let mut written: u64 = 0;

        for index in 0..chunks {
            let enc = self.api.download_chunk(region, bucket, uuid, index).await?;
            let plain = crypto::decrypt_chunk(&enc, file_key)?;
            out.write_all(&plain)?;
            written += plain.len() as u64;
        }
        out.flush()?;
        drop(out);

        // Multi-chunk hashes from Filen's official SDK can reflect upload-thread order; GCM checks each chunk.
        let corrupt = if chunks <= 1 {
            if let Some(exp) = expected_hash {
                let path_owned = dest_path.to_path_buf();
                let actual = tokio::task::spawn_blocking(move || crypto::sha512_hex_file(&path_owned))
                    .await
                    .map_err(|e| CoreError::Sync(format!("Ошибка проверки SHA-512: {e}")))??;
                !exp.eq_ignore_ascii_case(&actual)
            } else {
                written != expected_size
            }
        } else {
            written != expected_size
        };

        if corrupt {
            let _ = std::fs::remove_file(dest_path);
            return Err(CoreError::Sync(format!(
                "Скачанный файл {name_for_error} не прошёл проверку целостности"
            )));
        }

        Ok(())
    }

    pub async fn trash_file(&self, uuid: &str) -> Result<(), CoreError> {
        self.api.trash_file(uuid).await
    }

    pub async fn trash_folder(&self, uuid: &str) -> Result<(), CoreError> {
        self.api.trash_dir(uuid).await
    }

    fn decrypt_name(&self, encrypted: &str) -> Option<String> {
        let plain = crypto::decrypt_metadata(encrypted, &self.session.master_keys)?;
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&plain)
            && let Some(name) = val.get("name").and_then(|v| v.as_str())
            && !name.is_empty()
        {
            return Some(name.to_string());
        }
        let trimmed = plain.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    }

    fn decrypt_file_metadata(&self, encrypted: &str) -> Option<FilenFileMetadata> {
        let plain = crypto::decrypt_metadata(encrypted, &self.session.master_keys)?;
        let val: serde_json::Value = serde_json::from_str(&plain).ok()?;
        let key = val.get("key").and_then(|v| v.as_str())?.to_string();
        let name = val.get("name").and_then(|v| v.as_str())?.to_string();
        if key.is_empty() || name.is_empty() {
            return None;
        }
        let size = val.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
        let mime = val
            .get("mime")
            .and_then(|v| v.as_str())
            .unwrap_or("application/octet-stream")
            .to_string();
        let last_modified_ms = val
            .get("lastModified")
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        let hash = val
            .get("hash")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        Some(FilenFileMetadata {
            name,
            size,
            mime,
            key,
            last_modified_ms,
            hash,
        })
    }
}
