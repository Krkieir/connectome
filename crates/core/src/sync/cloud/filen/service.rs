use std::path::Path;
use std::sync::Arc;

use crate::CoreError;

use super::super::{
    BoxFuture, CloudService, CloudStorage, RemoteFile, RemoteFileRef, RemoteFolder, RemoteListing,
    UploadedFile,
};
use super::api::FilenApi;
use super::client::{FilenClient, FilenSession};
use super::crypto;
use super::store::{clear_filen_session, load_filen_session, save_filen_session};

pub struct FilenService;

impl FilenService {
    pub fn load_session(cache_dir: &Path) -> Option<FilenSession> {
        load_filen_session(cache_dir)
    }

    pub async fn sign_in(
        cache_dir: &Path,
        email: &str,
        password: &str,
        two_factor_code: &str,
    ) -> Result<FilenSession, CoreError> {
        let api = FilenApi::new(None)?;
        let session = FilenClient::login(api, email, password, two_factor_code).await?;
        save_filen_session(cache_dir, &session)?;
        Ok(session)
    }
}

impl CloudService for FilenService {
    fn id(&self) -> &'static str {
        "filen"
    }

    fn display_name(&self) -> &'static str {
        "Filen"
    }

    fn account(&self, cache_dir: &Path) -> Option<String> {
        load_filen_session(cache_dir).map(|s| s.email)
    }

    fn sign_out(&self, cache_dir: &Path) -> Result<(), CoreError> {
        clear_filen_session(cache_dir)
    }

    fn root_folder_id(&self, cache_dir: &Path) -> Option<String> {
        load_filen_session(cache_dir)
            .map(|s| s.base_folder_uuid)
            .filter(|id| !id.is_empty())
    }

    fn storage(&self, cache_dir: &Path) -> Result<Arc<dyn CloudStorage>, CoreError> {
        let session = load_filen_session(cache_dir)
            .ok_or_else(|| CoreError::Sync("Вы не вошли в аккаунт Filen".to_string()))?;
        let api = FilenApi::new(Some(session.api_key.clone()))?;
        Ok(Arc::new(FilenStorage {
            client: FilenClient::new(api, session),
        }))
    }
}

struct FilenStorage {
    client: FilenClient,
}

impl CloudStorage for FilenStorage {
    fn list<'a>(&'a self, folder_id: &'a str) -> BoxFuture<'a, Result<RemoteListing, CoreError>> {
        Box::pin(async move {
            let content = self.client.list_decrypted(folder_id).await?;
            let folders = content
                .folders
                .into_iter()
                .map(|(name, f)| RemoteFolder { id: f.uuid, name })
                .collect();
            let files = content
                .files
                .into_iter()
                .map(|(f, meta)| {
                    // Filen's SDK hashes chunks in upload-thread order, so only single-chunk hashes are reliable.
                    let hash = if f.chunks <= 1 { meta.hash } else { None };
                    RemoteFile {
                        id: f.uuid,
                        name: meta.name,
                        size: meta.size,
                        last_modified_ms: meta.last_modified_ms,
                        hash,
                        file_ref: RemoteFileRef::Filen {
                            region: f.region,
                            bucket: f.bucket,
                            chunks: f.chunks,
                            key: meta.key,
                        },
                    }
                })
                .collect();
            Ok(RemoteListing { folders, files })
        })
    }

    fn create_folder<'a>(
        &'a self,
        parent_id: &'a str,
        name: &'a str,
    ) -> BoxFuture<'a, Result<String, CoreError>> {
        Box::pin(async move { self.client.create_folder(parent_id, name).await })
    }

    fn ensure_folder_path<'a>(
        &'a self,
        parent_id: &'a str,
        segments: &'a [String],
    ) -> BoxFuture<'a, Result<String, CoreError>> {
        Box::pin(async move { self.client.ensure_folder_path(parent_id, segments).await })
    }

    fn upload_file<'a>(
        &'a self,
        parent_id: &'a str,
        name: &'a str,
        local_path: &'a Path,
        last_modified_ms: i64,
    ) -> BoxFuture<'a, Result<UploadedFile, CoreError>> {
        Box::pin(async move {
            let id = self
                .client
                .upload_file(parent_id, name, local_path, last_modified_ms)
                .await?;
            Ok(UploadedFile {
                id,
                last_modified_ms,
            })
        })
    }

    fn download_file<'a>(
        &'a self,
        file: &'a RemoteFile,
        dest_path: &'a Path,
    ) -> BoxFuture<'a, Result<(), CoreError>> {
        Box::pin(async move {
            let RemoteFileRef::Filen {
                region,
                bucket,
                chunks,
                key,
            } = &file.file_ref
            else {
                return Err(CoreError::Sync(
                    "Некорректная ссылка на файл Filen".to_string(),
                ));
            };
            self.client
                .download_file(
                    region,
                    bucket,
                    &file.id,
                    *chunks,
                    key,
                    file.size,
                    file.hash.as_deref(),
                    &file.name,
                    dest_path,
                )
                .await
        })
    }

    fn trash_file<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<(), CoreError>> {
        Box::pin(async move { self.client.trash_file(id).await })
    }

    fn trash_folder<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<(), CoreError>> {
        Box::pin(async move { self.client.trash_folder(id).await })
    }

    fn hash_file(&self, path: &Path) -> Result<String, CoreError> {
        crypto::sha512_hex_file(path)
    }
}
