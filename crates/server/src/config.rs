use std::fs;
use std::path::{Path, PathBuf};

use connectome_core::write_atomic;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersistedConfig {
    pub archive_dir: Option<PathBuf>,
    pub bearer_token: Option<String>,
    #[serde(default = "default_true")]
    pub auth_enabled: bool,
}

fn default_true() -> bool {
    true
}

impl Default for PersistedConfig {
    fn default() -> Self {
        Self {
            archive_dir: None,
            bearer_token: None,
            auth_enabled: true,
        }
    }
}

pub fn generate_bearer_token() -> Result<String, std::io::Error> {
    let mut bytes = [0u8; 24];
    getrandom::getrandom(&mut bytes).map_err(|e| std::io::Error::other(e.to_string()))?;
    Ok(hex::encode(bytes))
}

pub fn load_or_init_config(
    local_cache_dir: &Path,
    cli_archive_dir: Option<&Path>,
    env_token: Option<&str>,
    no_auth: bool,
) -> Result<PersistedConfig, std::io::Error> {
    fs::create_dir_all(local_cache_dir)?;
    let cfg_path = local_cache_dir.join("config.json");

    let mut cfg = if cfg_path.exists() {
        let bytes = fs::read(&cfg_path)?;
        serde_json::from_slice::<PersistedConfig>(&bytes).unwrap_or_default()
    } else {
        PersistedConfig::default()
    };

    let mut dirty = !cfg_path.exists();

    if let Some(dir) = cli_archive_dir {
        let pb = dir.to_path_buf();
        if cfg.archive_dir.as_ref() != Some(&pb) {
            cfg.archive_dir = Some(pb);
            dirty = true;
        }
    }

    if no_auth {
        cfg.auth_enabled = false;
    } else if let Some(tok) = env_token {
        if !tok.trim().is_empty() {
            cfg.bearer_token = Some(tok.trim().to_string());
            cfg.auth_enabled = true;
        }
    } else if cfg.auth_enabled && cfg.bearer_token.is_none() {
        cfg.bearer_token = Some(generate_bearer_token()?);
        dirty = true;
    }

    if dirty {
        let json = serde_json::to_vec_pretty(&cfg)
            .map_err(|e| std::io::Error::other(e.to_string()))?;
        write_atomic(&cfg_path, &json)
            .map_err(|e| std::io::Error::other(e.to_string()))?;
    }

    Ok(cfg)
}

pub fn save_config(local_cache_dir: &Path, cfg: &PersistedConfig) -> Result<(), std::io::Error> {
    fs::create_dir_all(local_cache_dir)?;
    let cfg_path = local_cache_dir.join("config.json");
    let json =
        serde_json::to_vec_pretty(cfg).map_err(|e| std::io::Error::other(e.to_string()))?;
    write_atomic(&cfg_path, &json).map_err(|e| std::io::Error::other(e.to_string()))?;
    Ok(())
}
