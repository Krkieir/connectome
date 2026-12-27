//! Clean-room native Android Bionic runtime for CLI agents and stdio MCP servers.
//!
//! Runs Termux-compatible ARM64 binaries directly inside Android userspace under
//! `<filesDir>/usr` (requires `targetSdk = 28` so Android permits `execve()` from
//! app data storage). No `proot`, no `dpkg`, and no `apt-get` are used.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::OnceLock;

use rayon::prelude::*;
use tokio::process::Command;

pub const BIONIC_MARKER: &str = ".connectome-bionic-v1";
pub const NODE_MARKER: &str = ".connectome-node-v1";
pub const TERMUX_PREFIX: &str = "/data/data/com.termux/files/usr";
const TERMUX_HOME: &str = "/data/data/com.termux/files/home";
const TERMUX_PREFIX_USER0: &str = "/data/user/0/com.termux/files/usr";
const TERMUX_HOME_USER0: &str = "/data/user/0/com.termux/files/home";
const MAX_REWRITE_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct BionicRuntime {
    pub prefix_dir: PathBuf,
    pub home_dir: PathBuf,
    pub tmp_dir: PathBuf,
    pub host_files_dir: PathBuf,
}

static RUNTIME: OnceLock<BionicRuntime> = OnceLock::new();

pub fn init_bionic_runtime(rt: BionicRuntime) {
    let _ = RUNTIME.set(rt);
}

pub fn bionic_runtime() -> Option<&'static BionicRuntime> {
    RUNTIME.get()
}

pub fn is_bionic_ready() -> bool {
    bionic_runtime().is_some_and(|rt| rt.prefix_dir.join(BIONIC_MARKER).is_file())
}

pub fn is_node_ready() -> bool {
    bionic_runtime().is_some_and(|rt| {
        rt.prefix_dir.join(NODE_MARKER).is_file() && rt.prefix_dir.join("bin/node").exists()
    })
}

pub fn guest_path(rt: &BionicRuntime) -> String {
    format!(
        "{}:{}:{}:{}:/system/bin",
        rt.prefix_dir.join("bin").display(),
        rt.home_dir.join(".local/bin").display(),
        rt.home_dir.join(".npm-global/bin").display(),
        rt.home_dir.join(".opencode/bin").display(),
    )
}

pub fn search_dirs(rt: &BionicRuntime) -> [PathBuf; 4] {
    [
        rt.prefix_dir.join("bin"),
        rt.home_dir.join(".local/bin"),
        rt.home_dir.join(".npm-global/bin"),
        rt.home_dir.join(".opencode/bin"),
    ]
}

/// Finds an executable inside the Bionic prefix or home bin directories.
pub fn find_in_prefix(name: &str) -> Option<PathBuf> {
    let rt = bionic_runtime()?;
    if !is_bionic_ready() {
        return None;
    }
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return None;
    }
    let candidate = Path::new(trimmed);
    if candidate.is_absolute() {
        if candidate.exists() {
            return Some(candidate.to_path_buf());
        }
        if let Ok(rel) = candidate.strip_prefix(TERMUX_PREFIX) {
            let mapped = rt.prefix_dir.join(rel);
            if mapped.exists() {
                return Some(mapped);
            }
        }
        return None;
    }
    for dir in search_dirs(rt) {
        let p = dir.join(trimmed);
        if p.exists() {
            return Some(p);
        }
    }
    None
}

/// Standard environment variables for running Termux-built Bionic binaries
/// under a non-Termux `applicationId` prefix.
pub fn base_env(rt: &BionicRuntime) -> Vec<(String, String)> {
    let cert_pem = rt.prefix_dir.join("etc/tls/cert.pem");
    let openssl_cnf = rt.prefix_dir.join("etc/tls/openssl.cnf");
    let sh = rt.prefix_dir.join("bin/sh");
    let mut env = vec![
        ("PREFIX".to_string(), rt.prefix_dir.to_string_lossy().into_owned()),
        ("HOME".to_string(), rt.home_dir.to_string_lossy().into_owned()),
        ("TMPDIR".to_string(), rt.tmp_dir.to_string_lossy().into_owned()),
        ("TERM".to_string(), "xterm-256color".to_string()),
        ("LANG".to_string(), "C.UTF-8".to_string()),
        ("LC_ALL".to_string(), "C.UTF-8".to_string()),
        (
            "LD_LIBRARY_PATH".to_string(),
            rt.prefix_dir.join("lib").to_string_lossy().into_owned(),
        ),
        ("PATH".to_string(), guest_path(rt)),
        ("SHELL".to_string(), sh.to_string_lossy().into_owned()),
        (
            "SSL_CERT_FILE".to_string(),
            cert_pem.to_string_lossy().into_owned(),
        ),
        (
            "CURL_CA_BUNDLE".to_string(),
            cert_pem.to_string_lossy().into_owned(),
        ),
        (
            "GIT_SSL_CAINFO".to_string(),
            cert_pem.to_string_lossy().into_owned(),
        ),
        (
            "NODE_EXTRA_CA_CERTS".to_string(),
            cert_pem.to_string_lossy().into_owned(),
        ),
        (
            "GIT_EXEC_PATH".to_string(),
            rt.prefix_dir
                .join("libexec/git-core")
                .to_string_lossy()
                .into_owned(),
        ),
        (
            "GIT_TEMPLATE_DIR".to_string(),
            rt.prefix_dir
                .join("share/git-core/templates")
                .to_string_lossy()
                .into_owned(),
        ),
        ("GIT_CONFIG_NOSYSTEM".to_string(), "1".to_string()),
        (
            "npm_config_prefix".to_string(),
            rt.prefix_dir.to_string_lossy().into_owned(),
        ),
        (
            "npm_config_script_shell".to_string(),
            sh.to_string_lossy().into_owned(),
        ),
        (
            "npm_config_cache".to_string(),
            rt.home_dir.join(".npm").to_string_lossy().into_owned(),
        ),
        (
            "npm_config_cafile".to_string(),
            cert_pem.to_string_lossy().into_owned(),
        ),
    ];
    if openssl_cnf.is_file() {
        env.push((
            "OPENSSL_CONF".to_string(),
            openssl_cnf.to_string_lossy().into_owned(),
        ));
    }
    env
}

/// Resolves a program name/path and builds a direct `tokio::process::Command`
/// with a sanitized Bionic environment (host `CONNECTOME_*` vars are never passed).
pub fn build_command(
    program: &str,
    args: &[String],
    env: &[(String, String)],
    cwd: Option<&str>,
) -> Result<Command, String> {
    let rt = bionic_runtime()
        .ok_or_else(|| "Локальное Bionic-окружение не инициализировано".to_string())?;
    if !is_bionic_ready() {
        return Err(
            "Локальное Termux/Bionic-окружение ещё не установлено. Откройте установку CLI-агента, чтобы скачать окружение.".to_string(),
        );
    }

    let resolved = resolve_program(rt, program)?;
    let _ = fs::create_dir_all(&rt.home_dir);
    let _ = fs::create_dir_all(&rt.tmp_dir);

    let mut cmd = if let Some((interp, interp_arg)) = read_non_native_shebang(rt, &resolved) {
        let mut c = Command::new(interp);
        if let Some(a) = interp_arg {
            c.arg(a);
        }
        c.arg(&resolved);
        c
    } else {
        Command::new(&resolved)
    };

    cmd.env_clear();
    for (k, v) in base_env(rt) {
        cmd.env(k, v);
    }
    for (k, v) in env {
        let key = k.trim();
        if !key.is_empty() && !key.to_ascii_uppercase().starts_with("CONNECTOME_") {
            cmd.env(key, v);
        }
    }

    let work_dir = cwd
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or_else(|| rt.home_dir.clone());
    cmd.current_dir(work_dir)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    Ok(cmd)
}

pub fn build_shell_command(
    script: &str,
    env: &[(String, String)],
    cwd: Option<&str>,
) -> Result<Command, String> {
    let rt = bionic_runtime()
        .ok_or_else(|| "Локальное Bionic-окружение не инициализировано".to_string())?;
    let sh = rt.prefix_dir.join("bin/sh");
    let sh_str = sh.to_string_lossy().into_owned();
    let args = vec!["-c".to_string(), script.to_string()];
    build_command(&sh_str, &args, env, cwd)
}

pub fn guest_cwd(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn resolve_program(rt: &BionicRuntime, program: &str) -> Result<PathBuf, String> {
    let trimmed = program.trim();
    if trimmed.is_empty() {
        return Err("Пустое имя команды".to_string());
    }
    let p = Path::new(trimmed);
    if p.is_absolute() {
        if p.exists() {
            return Ok(p.to_path_buf());
        }
        if let Ok(rel) = p.strip_prefix(TERMUX_PREFIX) {
            let mapped = rt.prefix_dir.join(rel);
            if mapped.exists() {
                return Ok(mapped);
            }
        }
        if matches!(trimmed, "/bin/sh" | "/usr/bin/sh") {
            let sh = rt.prefix_dir.join("bin/sh");
            if sh.exists() {
                return Ok(sh);
            }
        }
        if matches!(trimmed, "/bin/bash" | "/usr/bin/bash") {
            let bash = rt.prefix_dir.join("bin/bash");
            if bash.exists() {
                return Ok(bash);
            }
        }
        return Err(format!("Исполняемый файл не найден: {trimmed}"));
    }
    for dir in search_dirs(rt) {
        let candidate = dir.join(trimmed);
        if candidate.exists() {
            return Ok(candidate);
        }
    }
    let sys_candidate = Path::new("/system/bin").join(trimmed);
    if sys_candidate.exists() {
        return Ok(sys_candidate);
    }
    Err(format!("Команда не найдена в Bionic-окружении: {trimmed}"))
}

/// Handles scripts whose `#!` still references `/usr/bin/env`, `/bin/sh`, or Termux's prefix.
fn read_non_native_shebang(rt: &BionicRuntime, path: &Path) -> Option<(PathBuf, Option<String>)> {
    let bytes = fs::read(path).ok()?;
    if bytes.len() < 4 || &bytes[..2] != b"#!" || bytes.starts_with(b"\x7fELF") {
        return None;
    }
    let end = bytes.iter().position(|&b| b == b'\n').unwrap_or(bytes.len()).min(256);
    let line = std::str::from_utf8(&bytes[2..end]).ok()?.trim();
    if line.is_empty() {
        return None;
    }
    let mut parts = line.split_whitespace();
    let raw_interp = parts.next()?;
    let raw_arg = parts.next();

    if raw_interp == "/usr/bin/env" || raw_interp == format!("{TERMUX_PREFIX}/bin/env") {
        let tool = raw_arg?;
        let resolved_tool = find_in_prefix(tool)?;
        return Some((resolved_tool, None));
    }
    if matches!(raw_interp, "/bin/sh" | "/usr/bin/sh") {
        let sh = rt.prefix_dir.join("bin/sh");
        return sh.exists().then(|| (sh, raw_arg.map(str::to_string)));
    }
    if matches!(raw_interp, "/bin/bash" | "/usr/bin/bash") {
        let bash = rt.prefix_dir.join("bin/bash");
        return bash.exists().then(|| (bash, raw_arg.map(str::to_string)));
    }
    if let Some(rel) = raw_interp.strip_prefix(TERMUX_PREFIX) {
        let mapped = rt.prefix_dir.join(rel.trim_start_matches('/'));
        return mapped.exists().then(|| (mapped, raw_arg.map(str::to_string)));
    }
    None
}

/// Rewrites hardcoded Termux prefixes and common POSIX shebangs in a text buffer.
/// Returns `None` if the buffer looks binary or needs no changes.
pub fn rewrite_prefix_in_bytes(buf: &[u8], prefix_str: &str, home_str: &str) -> Option<Vec<u8>> {
    if buf.is_empty() || buf.starts_with(b"\x7fELF") {
        return None;
    }
    let probe_len = buf.len().min(8192);
    if buf[..probe_len].contains(&0) {
        return None;
    }
    let text = std::str::from_utf8(buf).ok()?;
    let mut changed = false;
    let mut out = if text.contains(TERMUX_PREFIX)
        || text.contains(TERMUX_HOME)
        || text.contains(TERMUX_PREFIX_USER0)
        || text.contains(TERMUX_HOME_USER0)
    {
        changed = true;
        text.replace(TERMUX_PREFIX, prefix_str)
            .replace(TERMUX_PREFIX_USER0, prefix_str)
            .replace(TERMUX_HOME, home_str)
            .replace(TERMUX_HOME_USER0, home_str)
    } else {
        text.to_string()
    };

    if let Some(rewritten) = rewrite_shebang_line(&out, prefix_str) {
        out = rewritten;
        changed = true;
    }

    changed.then(|| out.into_bytes())
}

fn rewrite_shebang_line(text: &str, prefix_str: &str) -> Option<String> {
    if !text.starts_with("#!") {
        return None;
    }
    let nl = text.find('\n').unwrap_or(text.len());
    let first = &text[2..nl];
    let trimmed = first.trim();
    let trimmed_cr = trimmed.trim_end_matches('\r');

    let new_shebang = if let Some(rest) = trimmed_cr.strip_prefix("/usr/bin/env ") {
        let tool = rest.trim();
        match tool {
            "node" | "sh" | "bash" | "python" | "python3" | "perl" => {
                format!("#!{prefix_str}/bin/{tool}")
            }
            _ => format!("#!{prefix_str}/bin/env {tool}"),
        }
    } else if let Some(rest) = trimmed_cr.strip_prefix(&format!("{prefix_str}/bin/env ")) {
        let tool = rest.trim();
        match tool {
            "node" | "sh" | "bash" | "python" | "python3" | "perl" => {
                format!("#!{prefix_str}/bin/{tool}")
            }
            _ => return None,
        }
    } else if trimmed_cr == "/bin/sh" || trimmed_cr == "/usr/bin/sh" {
        format!("#!{prefix_str}/bin/sh")
    } else if trimmed_cr == "/bin/bash" || trimmed_cr == "/usr/bin/bash" {
        format!("#!{prefix_str}/bin/bash")
    } else {
        return None;
    };

    let suffix = &text[nl..];
    let cr = if trimmed.ends_with('\r') { "\r" } else { "" };
    let candidate = format!("{new_shebang}{cr}{suffix}");
    (candidate != text).then_some(candidate)
}

/// Rewrites symlink targets pointing inside Termux's hardcoded prefix.
pub fn rewrite_symlink_target(target: &str, prefix_str: &str, home_str: &str) -> Option<String> {
    if let Some(rest) = target
        .strip_prefix(TERMUX_PREFIX)
        .or_else(|| target.strip_prefix(TERMUX_PREFIX_USER0))
    {
        return Some(format!("{prefix_str}{rest}"));
    }
    if let Some(rest) = target
        .strip_prefix(TERMUX_HOME)
        .or_else(|| target.strip_prefix(TERMUX_HOME_USER0))
    {
        return Some(format!("{home_str}{rest}"));
    }
    None
}

/// Walks `targets` in parallel and rewrites Termux prefixes/shebangs in text files
/// and absolute symlinks. Skips ELF binaries and files larger than 64 MiB.
pub fn rewrite_prefix_paths(targets: &[PathBuf], prefix_dir: &Path, home_dir: &Path) -> usize {
    let prefix_str = prefix_dir.to_string_lossy().into_owned();
    let home_str = home_dir.to_string_lossy().into_owned();

    let mut entries = Vec::new();
    for root in targets {
        collect_paths(root, &mut entries);
    }

    entries
        .par_iter()
        .map(|path| rewrite_single_entry(path, &prefix_str, &home_str))
        .sum()
}

fn collect_paths(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(meta) = fs::symlink_metadata(dir) else {
        return;
    };
    let ft = meta.file_type();
    if ft.is_symlink() || ft.is_file() {
        out.push(dir.to_path_buf());
        return;
    }
    if !ft.is_dir() {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        collect_paths(&entry.path(), out);
    }
}

fn rewrite_single_entry(path: &Path, prefix_str: &str, home_str: &str) -> usize {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.file_type().is_symlink() {
        #[cfg(unix)]
        {
            if let Ok(target) = fs::read_link(path) {
                let target_str = target.to_string_lossy();
                if let Some(new_target) = rewrite_symlink_target(&target_str, prefix_str, home_str)
                {
                    let _ = fs::remove_file(path);
                    if std::os::unix::fs::symlink(new_target, path).is_ok() {
                        return 1;
                    }
                }
            }
        }
        return 0;
    }
    if !meta.file_type().is_file() || meta.len() > MAX_REWRITE_BYTES {
        return 0;
    }
    let Ok(bytes) = fs::read(path) else {
        return 0;
    };
    let Some(updated) = rewrite_prefix_in_bytes(&bytes, prefix_str, home_str) else {
        return 0;
    };
    if fs::write(path, updated).is_ok() {
        1
    } else {
        0
    }
}

/// Ensures executable scripts created by `npm install -g` work under the Bionic prefix.
pub fn fixup_installed_scripts() {
    let Some(rt) = bionic_runtime() else {
        return;
    };
    let targets = [
        rt.prefix_dir.join("bin"),
        rt.prefix_dir.join("libexec"),
        rt.prefix_dir.join("lib/node_modules"),
        rt.prefix_dir.join("lib/opencode"),
        rt.home_dir.join(".local/bin"),
        rt.home_dir.join(".npm-global/bin"),
        rt.home_dir.join(".opencode/bin"),
    ];
    let _ = rewrite_prefix_paths(&targets, &rt.prefix_dir, &rt.home_dir);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_termux_prefix_and_shebang_in_scripts() {
        let input = b"#!/usr/bin/env node\nconst p = '/data/data/com.termux/files/usr/lib/opencode/chunk.js';\nconst q = '/data/user/0/com.termux/files/usr/share';\n";
        let out = rewrite_prefix_in_bytes(
            input,
            "/data/user/0/app.connectome.desktop/files/usr",
            "/data/user/0/app.connectome.desktop/files/home",
        )
        .expect("should rewrite");
        let text = String::from_utf8(out).expect("utf8");
        assert!(text.starts_with("#!/data/user/0/app.connectome.desktop/files/usr/bin/node\n"));
        assert!(text.contains("/data/user/0/app.connectome.desktop/files/usr/lib/opencode/chunk.js"));
        assert!(text.contains("/data/user/0/app.connectome.desktop/files/usr/share"));
    }

    #[test]
    fn rewrites_termux_env_shebang_to_direct_interpreter() {
        let input = b"#!/data/data/com.termux/files/usr/bin/env node\nconsole.log(1);\n";
        let out = rewrite_prefix_in_bytes(
            input,
            "/data/data/app.connectome.desktop/files/usr",
            "/data/data/app.connectome.desktop/files/home",
        )
        .expect("should rewrite");
        assert!(out.starts_with(b"#!/data/data/app.connectome.desktop/files/usr/bin/node\n"));
    }

    #[test]
    fn skips_elf_and_binary_buffers() {
        let elf = b"\x7fELF/data/data/com.termux/files/usr/bin/sh";
        assert!(rewrite_prefix_in_bytes(elf, "/p", "/h").is_none());
        let bin = b"abc\0/data/data/com.termux/files/usr";
        assert!(rewrite_prefix_in_bytes(bin, "/p", "/h").is_none());
    }

    #[test]
    fn rewrites_symlink_targets() {
        assert_eq!(
            rewrite_symlink_target(
                "/data/data/com.termux/files/usr/bin/node",
                "/data/data/app.connectome.desktop/files/usr",
                "/data/data/app.connectome.desktop/files/home"
            ),
            Some("/data/data/app.connectome.desktop/files/usr/bin/node".to_string())
        );
        assert_eq!(rewrite_symlink_target("../lib/foo", "/p", "/h"), None);
    }
}
