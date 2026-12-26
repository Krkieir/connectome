use std::path::Path;

use crate::{CoreError, write_atomic};

use super::client::FilenSession;

pub const FILEN_SESSION_FILENAME: &str = "filen_session.json";

/// Persists the Filen session strictly inside `<LOCAL_CACHE_DIR>` (never inside `<ARCHIVE_DIR>`).
pub fn save_filen_session(cache_dir: &Path, session: &FilenSession) -> Result<(), CoreError> {
    let path = cache_dir.join(FILEN_SESSION_FILENAME);
    let bytes = serde_json::to_vec_pretty(session)?;
    write_atomic(&path, &bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub fn load_filen_session(cache_dir: &Path) -> Option<FilenSession> {
    let path = cache_dir.join(FILEN_SESSION_FILENAME);
    let bytes = std::fs::read(path).ok()?;
    let session: FilenSession = serde_json::from_slice(&bytes).ok()?;
    if session.api_key.is_empty() || session.master_keys.is_empty() {
        return None;
    }
    Some(session)
}

pub fn clear_filen_session(cache_dir: &Path) -> Result<(), CoreError> {
    let path = cache_dir.join(FILEN_SESSION_FILENAME);
    if path.exists() {
        std::fs::remove_file(path)?;
    }
    Ok(())
}
