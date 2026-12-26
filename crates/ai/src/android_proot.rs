//! Executes guest Linux commands inside the embedded Ubuntu ARM64 rootfs via Termux `proot`.
//!
//! `libproot.so` and its loaders live in `nativeLibraryDir` (`useLegacyPackaging = true`) so
//! Android allows `execve()` even with `targetSdk = 36`.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::OnceLock;

use tokio::process::Command;

pub const ROOTFS_MARKER: &str = ".connectome-rootfs-v1";
pub const NODE_MARKER: &str = ".connectome-node-v1";
const GUEST_PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";
const GUEST_SEARCH_DIRS: &[&str] = &[
    "/usr/local/bin",
    "/usr/bin",
    "/root/.local/bin",
    "/root/.npm-global/bin",
    "/root/.opencode/bin",
];

#[derive(Debug, Clone)]
pub struct ProotRuntime {
    pub proot_bin: PathBuf,
    pub loader_bin: PathBuf,
    pub loader32_bin: PathBuf,
    pub lib_dir: PathBuf,
    pub tmp_dir: PathBuf,
    pub rootfs_dir: PathBuf,
    pub host_cache_dir: PathBuf,
}

static RUNTIME: OnceLock<ProotRuntime> = OnceLock::new();

pub fn init_proot_runtime(rt: ProotRuntime) {
    let _ = RUNTIME.set(rt);
}

pub fn proot_runtime() -> Option<&'static ProotRuntime> {
    RUNTIME.get()
}

pub fn is_rootfs_ready() -> bool {
    proot_runtime().is_some_and(|rt| rt.rootfs_dir.join(ROOTFS_MARKER).is_file())
}

pub fn is_node_ready() -> bool {
    proot_runtime().is_some_and(|rt| rt.rootfs_dir.join(NODE_MARKER).is_file())
}

/// Finds an executable inside the guest Ubuntu rootfs and returns its guest path (e.g. `/usr/local/bin/claude`).
pub fn find_in_rootfs(name: &str) -> Option<String> {
    let rt = proot_runtime()?;
    if !is_rootfs_ready() {
        return None;
    }
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with('/') {
        let host = rt.rootfs_dir.join(trimmed.trim_start_matches('/'));
        return host.is_file().then(|| trimmed.to_string());
    }
    for dir in GUEST_SEARCH_DIRS {
        let guest = format!("{dir}/{trimmed}");
        let host = rt.rootfs_dir.join(guest.trim_start_matches('/'));
        if host.is_file() {
            return Some(guest);
        }
    }
    None
}

/// Builds a `tokio::process::Command` that runs `program` inside `proot`.
/// Host `CONNECTOME_*` / `LD_PRELOAD` vars are never passed into the guest.
pub fn build_command(
    program: &str,
    args: &[String],
    env: &[(String, String)],
    cwd: Option<&str>,
) -> Result<Command, String> {
    let rt = proot_runtime()
        .ok_or_else(|| "Локальное Linux-окружение (proot) не инициализировано".to_string())?;
    if !rt.proot_bin.is_file() {
        return Err(format!("proot не найден: {}", rt.proot_bin.display()));
    }
    if !is_rootfs_ready() {
        return Err(
            "Локальный Ubuntu rootfs ещё не установлен. Откройте установку CLI-агента, чтобы скачать окружение.".to_string(),
        );
    }

    let guest_cwd = cwd
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("/root");

    let mut cmd = Command::new(&rt.proot_bin);
    cmd.env("LD_LIBRARY_PATH", &rt.lib_dir)
        .env("PROOT_LOADER", &rt.loader_bin)
        .env("PROOT_LOADER_32", &rt.loader32_bin)
        .env("PROOT_TMP_DIR", &rt.tmp_dir)
        .env_remove("LD_PRELOAD")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let host_bind = format!(
        "{}:{}",
        rt.host_cache_dir.display(),
        rt.host_cache_dir.display()
    );
    let tmp_bind = format!("{}:/tmp", rt.tmp_dir.display());
    cmd.arg("--link2symlink")
        .arg("-0")
        .arg("-r")
        .arg(&rt.rootfs_dir)
        .args(["-b", "/dev", "-b", "/proc", "-b", "/sys"])
        .args(["-b", &host_bind])
        .args(["-b", &tmp_bind])
        .args(["-w", guest_cwd])
        .args(["/usr/bin/env", "-i"])
        .arg("HOME=/root")
        .arg("TERM=xterm-256color")
        .arg("LANG=C.UTF-8")
        .arg("TMPDIR=/tmp")
        .arg(format!("PATH={GUEST_PATH}"));

    for (k, v) in env {
        if !k.trim().is_empty() {
            cmd.arg(format!("{k}={v}"));
        }
    }

    let guest_prog = program
        .strip_prefix(&rt.rootfs_dir.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or(program);
    cmd.arg(guest_prog).args(args);
    Ok(cmd)
}

pub fn guest_cwd(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}
