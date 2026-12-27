//! Clean-room pure-Rust Termux `.deb` package installer for Android Bionic.
//!
//! Fetches official Termux `Packages.gz` metadata, resolves runtime dependencies,
//! downloads `.deb` archives concurrently with SHA-256 verification, unpacks `ar`
//! + `data.tar.{xz,gz,zst}` directly into `<filesDir>/usr`, and rewrites text
//! prefixes/shebangs. No `dpkg`, no `apt-get`, and no `proot` are required.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Cursor, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tar::{Archive, EntryType};
use tokio::sync::Semaphore;

use crate::android_bionic::{
    BionicRuntime, NODE_MARKER, TERMUX_PREFIX, rewrite_prefix_paths, rewrite_symlink_target,
};

const TERMUX_MIRRORS: &[&str] = &[
    "https://packages.termux.dev/apt/termux-main",
    "https://packages-cf.termux.dev/apt/termux-main",
];
const PACKAGES_INDEX_REL: &str = "dists/stable/main/binary-aarch64/Packages.gz";
const TERMUX_PREFIX_REL: &str = "data/data/com.termux/files/usr";
const STATE_REL: &str = "var/lib/connectome-pkg/installed.json";
const MAX_CONCURRENT_DOWNLOADS: usize = 4;

/// Base toolchain packages installed on first CLI-agent setup.
/// `nodejs-lts` is listed before `npm` so `npm`'s `nodejs | nodejs-lts` resolves to LTS.
pub const BASE_PACKAGES: &[&str] = &[
    "ca-certificates",
    "openssl",
    "curl",
    "nodejs-lts",
    "npm",
    "git",
    "python",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebPackage {
    pub name: String,
    pub version: String,
    pub filename: String,
    pub sha256: String,
    pub size: u64,
    pub depends: Vec<Vec<String>>,
    pub provides: Vec<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct InstalledState {
    packages: BTreeMap<String, String>,
}

/// Installs the base Node/Python/Git/Curl/TLS toolchain inside the Bionic prefix.
pub async fn install_base_packages<F>(rt: &BionicRuntime, on_log: F) -> Result<(), String>
where
    F: Fn(String) + Send + Sync + 'static,
{
    install_packages(rt, BASE_PACKAGES, true, on_log).await
}

/// Installs one or more Termux packages (with transitive dependencies) into the Bionic prefix.
pub async fn install_packages<F>(
    rt: &BionicRuntime,
    roots: &[&str],
    mark_node_ready: bool,
    on_log: F,
) -> Result<(), String>
where
    F: Fn(String) + Send + Sync + 'static,
{
    let log: Arc<dyn Fn(String) + Send + Sync> = Arc::new(on_log);
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(600))
        .user_agent("connectome-bionic-pkg/0.2")
        .build()
        .map_err(|e| format!("Не удалось создать HTTP-клиент: {e}"))?;

    log("Загрузка индекса пакетов Termux (Packages.gz)...".to_string());
    let (mirror, index_gz) = fetch_packages_index(&client).await?;
    log(format!(
        "Индекс получен с {mirror} ({:.1} КБ). Разбор зависимостей...",
        index_gz.len() as f64 / 1024.0
    ));

    let index_text = gunzip_to_string(&index_gz)?;
    let (packages, provides) = parse_packages_index(&index_text);
    if packages.is_empty() {
        return Err("Индекс пакетов Termux пуст".to_string());
    }

    let state_path = rt.prefix_dir.join(STATE_REL);
    let mut state = load_state(&state_path);
    let resolved = resolve_dependencies(&packages, &provides, roots)?;

    let to_install: Vec<DebPackage> = resolved
        .into_iter()
        .filter(|pkg| state.packages.get(&pkg.name) != Some(&pkg.version))
        .collect();

    if to_install.is_empty() {
        log("Пакеты уже установлены.".to_string());
    } else {
        let total_bytes: u64 = to_install.iter().map(|p| p.size).sum();
        log(format!(
            "К установке пакетов: {} (~{:.1} МБ)...",
            to_install.len(),
            total_bytes as f64 / (1024.0 * 1024.0)
        ));

        let _ = fs::create_dir_all(&rt.tmp_dir);
        let downloaded =
            download_all_debs(&client, &mirror, &to_install, &rt.tmp_dir, Arc::clone(&log)).await?;
        let prefix_dir = rt.prefix_dir.clone();
        let home_dir = rt.home_dir.clone();
        let tmp_dir = rt.tmp_dir.clone();

        log("Распаковка пакетов и настройка путей...".to_string());
        let log_extract = Arc::clone(&log);
        let extracted_count = tokio::task::spawn_blocking(move || -> Result<usize, String> {
            let mut count = 0usize;
            let mut extracted_files = Vec::new();
            let total = downloaded.len();
            for (pkg, deb_path) in downloaded {
                let res = (|| -> Result<Vec<PathBuf>, String> {
                    let deb_bytes = fs::read(&deb_path)
                        .map_err(|e| format!("Чтение {}: {e}", pkg.name))?;
                    let data_tar = extract_deb_data_tar(&deb_bytes)
                        .map_err(|e| format!("Пакет {}: {e}", pkg.name))?;
                    drop(deb_bytes);
                    extract_data_tar_streaming(
                        &data_tar.bytes,
                        data_tar.compression,
                        &prefix_dir,
                        &home_dir,
                        &tmp_dir,
                    )
                    .map_err(|e| format!("Распаковка {}: {e}", pkg.name))
                })();
                let _ = fs::remove_file(&deb_path);
                let paths = res?;
                extracted_files.extend(paths);
                count += 1;
                if count == 1 || count == total || count % 8 == 0 || pkg.size >= 5 * 1024 * 1024 {
                    log_extract(format!("Распакован: {} ({})", pkg.name, pkg.version));
                }
            }
            let rewritten = rewrite_prefix_paths(&extracted_files, &prefix_dir, &home_dir);
            log_extract(format!("Обновлено путей в скриптах/симлинках: {rewritten}"));
            Ok(count)
        })
        .await
        .map_err(|e| format!("Ошибка потока распаковки: {e}"))??;

        for pkg in &to_install {
            state.packages.insert(pkg.name.clone(), pkg.version.clone());
        }
        save_state(&state_path, &state)?;
        log(format!("Установлено пакетов: {extracted_count}."));
    }

    ensure_tls_bundle(&rt.prefix_dir)?;
    if mark_node_ready {
        fs::write(rt.prefix_dir.join(NODE_MARKER), "termux-bionic-node-lts\n")
            .map_err(|e| format!("Не удалось записать маркер готовности Node: {e}"))?;
        log("Bionic-окружение (Node.js LTS, npm, Python, Git, curl) готово.".to_string());
    }
    Ok(())
}

async fn fetch_packages_index(client: &reqwest::Client) -> Result<(String, Vec<u8>), String> {
    let mut last_err = String::new();
    for mirror in TERMUX_MIRRORS {
        let url = format!("{mirror}/{PACKAGES_INDEX_REL}");
        match client.get(&url).send().await {
            Ok(resp) if resp.status().is_success() => match resp.bytes().await {
                Ok(bytes) => return Ok(((*mirror).to_string(), bytes.to_vec())),
                Err(e) => last_err = format!("{url}: {e}"),
            },
            Ok(resp) => last_err = format!("{url}: HTTP {}", resp.status()),
            Err(e) => last_err = format!("{url}: {e}"),
        }
    }
    Err(format!("Не удалось загрузить Packages.gz: {last_err}"))
}

async fn download_all_debs(
    client: &reqwest::Client,
    mirror: &str,
    packages: &[DebPackage],
    tmp_dir: &Path,
    log: Arc<dyn Fn(String) + Send + Sync>,
) -> Result<Vec<(DebPackage, PathBuf)>, String> {
    let sem = Arc::new(Semaphore::new(MAX_CONCURRENT_DOWNLOADS));
    let total = packages.len();
    let mut tasks = tokio::task::JoinSet::new();

    for (idx, pkg) in packages.iter().cloned().enumerate() {
        let client = client.clone();
        let mirror = mirror.to_string();
        let sem = Arc::clone(&sem);
        let log = Arc::clone(&log);
        let deb_path = tmp_dir.join(format!("connectome-deb-{idx}-{}.deb", sanitize_filename(&pkg.name)));
        tasks.spawn(async move {
            let _permit = sem
                .acquire_owned()
                .await
                .map_err(|e| format!("Семафор загрузки: {e}"))?;
            fetch_verified_deb(&client, &mirror, &pkg, &deb_path).await?;
            if (idx + 1) % 5 == 0 || idx + 1 == total || pkg.size >= 1024 * 1024 {
                log(format!(
                    "Скачан [{}/{}]: {} ({})",
                    idx + 1,
                    total,
                    pkg.name,
                    pkg.version
                ));
            }
            Ok::<(usize, DebPackage, PathBuf), String>((idx, pkg, deb_path))
        });
    }

    let mut results = Vec::with_capacity(total);
    while let Some(joined) = tasks.join_next().await {
        let item = joined.map_err(|e| format!("Ошибка загрузки пакета: {e}"))??;
        results.push(item);
    }
    results.sort_by_key(|(idx, _, _)| *idx);
    Ok(results.into_iter().map(|(_, p, b)| (p, b)).collect())
}

fn sanitize_filename(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect()
}

async fn fetch_verified_deb(
    client: &reqwest::Client,
    primary_mirror: &str,
    pkg: &DebPackage,
    dest_path: &Path,
) -> Result<(), String> {
    let mut mirrors = vec![primary_mirror];
    for m in TERMUX_MIRRORS {
        if *m != primary_mirror {
            mirrors.push(m);
        }
    }
    let mut last_err = String::new();
    for mirror in mirrors {
        let url = format!("{mirror}/{}", pkg.filename.trim_start_matches('/'));
        match client.get(&url).send().await {
            Ok(resp) if resp.status().is_success() => {
                let bytes = match resp.bytes().await {
                    Ok(b) => b,
                    Err(e) => {
                        last_err = format!("{}: {e}", pkg.name);
                        continue;
                    }
                };
                if !pkg.sha256.is_empty() {
                    let actual = hex::encode(Sha256::digest(&bytes));
                    if !actual.eq_ignore_ascii_case(&pkg.sha256) {
                        last_err = format!(
                            "{}: несовпадение SHA-256 (ожидалось {}, получено {})",
                            pkg.name, pkg.sha256, actual
                        );
                        continue;
                    }
                }
                fs::write(dest_path, &bytes)
                    .map_err(|e| format!("Запись {}: {e}", dest_path.display()))?;
                return Ok(());
            }
            Ok(resp) => last_err = format!("{}: HTTP {}", pkg.name, resp.status()),
            Err(e) => last_err = format!("{}: {e}", pkg.name),
        }
    }
    Err(format!("Не удалось скачать {}: {last_err}", pkg.name))
}

/// Parses Debian/Termux `Packages` text into a name map and a virtual-provides map.
pub fn parse_packages_index(
    text: &str,
) -> (HashMap<String, DebPackage>, HashMap<String, String>) {
    let mut packages = HashMap::new();
    let mut provides_map = HashMap::new();

    for stanza in text.split("\n\n") {
        let mut name = String::new();
        let mut version = String::new();
        let mut filename = String::new();
        let mut sha256 = String::new();
        let mut size = 0u64;
        let mut depends = Vec::new();
        let mut provides = Vec::new();

        for raw_line in stanza.lines() {
            let line = raw_line.trim_end_matches('\r');
            if line.starts_with(' ') || line.starts_with('\t') {
                continue;
            }
            let Some((key, val)) = line.split_once(':') else {
                continue;
            };
            let v = val.trim();
            match key {
                "Package" => name = v.to_string(),
                "Version" => version = v.to_string(),
                "Filename" => filename = v.to_string(),
                "SHA256" => sha256 = v.to_string(),
                "Size" => size = v.parse().unwrap_or(0),
                "Depends" | "Pre-Depends" => depends.extend(parse_depends_field(v)),
                "Provides" => {
                    for alt in parse_depends_field(v) {
                        for p in alt {
                            provides.push(p);
                        }
                    }
                }
                _ => {}
            }
        }

        if name.is_empty() || filename.is_empty() {
            continue;
        }
        for virtual_name in &provides {
            provides_map
                .entry(virtual_name.clone())
                .or_insert_with(|| name.clone());
        }
        packages.insert(
            name.clone(),
            DebPackage {
                name,
                version,
                filename,
                sha256,
                size,
                depends,
                provides,
            },
        );
    }

    (packages, provides_map)
}

fn parse_depends_field(raw: &str) -> Vec<Vec<String>> {
    raw.split(',')
        .filter_map(|group| {
            let alts: Vec<String> = group
                .split('|')
                .filter_map(|item| {
                    let s = item.trim();
                    let name = s
                        .split(['(', ' ', ':'])
                        .next()
                        .unwrap_or("")
                        .trim();
                    (!name.is_empty()).then(|| name.to_string())
                })
                .collect();
            (!alts.is_empty()).then_some(alts)
        })
        .collect()
}

/// Resolves the transitive dependency closure for `roots`.
/// Already-requested alternatives take precedence (so `nodejs-lts` satisfies `nodejs | nodejs-lts`).
pub fn resolve_dependencies(
    packages: &HashMap<String, DebPackage>,
    provides: &HashMap<String, String>,
    roots: &[&str],
) -> Result<Vec<DebPackage>, String> {
    let preferred: BTreeSet<&str> = roots.iter().copied().collect();
    let mut visited = BTreeSet::new();
    let mut order = Vec::new();
    let mut queue = VecDeque::new();

    for &root in roots {
        let actual = lookup_package_name(packages, provides, root)
            .ok_or_else(|| format!("Пакет не найден в индексе Termux: {root}"))?;
        if visited.insert(actual.clone()) {
            queue.push_back(actual);
        }
    }

    while let Some(name) = queue.pop_front() {
        let Some(pkg) = packages.get(&name) else {
            continue;
        };
        for alts in &pkg.depends {
            // If any alternative is already queued or explicitly preferred, skip choosing another.
            if alts.iter().any(|alt| {
                lookup_package_name(packages, provides, alt)
                    .is_some_and(|n| visited.contains(&n) || preferred.contains(n.as_str()))
            }) {
                for alt in alts {
                    if let Some(n) = lookup_package_name(packages, provides, alt)
                        && preferred.contains(n.as_str())
                        && visited.insert(n.clone())
                    {
                        queue.push_back(n);
                    }
                }
                continue;
            }
            if let Some(chosen) = alts
                .iter()
                .find_map(|alt| lookup_package_name(packages, provides, alt))
                && visited.insert(chosen.clone())
            {
                queue.push_back(chosen);
            }
        }
        order.push(pkg.clone());
    }

    Ok(order)
}

fn lookup_package_name(
    packages: &HashMap<String, DebPackage>,
    provides: &HashMap<String, String>,
    name: &str,
) -> Option<String> {
    if packages.contains_key(name) {
        return Some(name.to_string());
    }
    provides
        .get(name)
        .filter(|target| packages.contains_key(target.as_str()))
        .cloned()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TarCompression {
    Xz,
    Gzip,
    Zstd,
    None,
}

pub struct DataTar {
    pub compression: TarCompression,
    pub bytes: Vec<u8>,
}

/// Extracts the `data.tar.*` member from a standard Debian `ar` archive.
pub fn extract_deb_data_tar(deb_bytes: &[u8]) -> Result<DataTar, String> {
    if deb_bytes.len() < 8 || &deb_bytes[..8] != b"!<arch>\n" {
        return Err("Некорректный заголовок ar-архива (.deb)".to_string());
    }
    let mut off = 8usize;
    while off + 60 <= deb_bytes.len() {
        let name_raw = std::str::from_utf8(&deb_bytes[off..off + 16])
            .map_err(|_| "Некорректное имя файла в ar-архиве".to_string())?
            .trim()
            .trim_end_matches('/');
        let size_raw = std::str::from_utf8(&deb_bytes[off + 48..off + 58])
            .map_err(|_| "Некорректный размер файла в ar-архиве".to_string())?
            .trim();
        let size: usize = size_raw
            .parse()
            .map_err(|_| format!("Не удалось разобрать размер ar-записи: {size_raw}"))?;
        let data_start = off + 60;
        let data_end = data_start
            .checked_add(size)
            .ok_or_else(|| "Переполнение размера ar-записи".to_string())?;
        if data_end > deb_bytes.len() {
            return Err(format!("Усечённый ar-архив на записи {name_raw}"));
        }

        let compression = match name_raw {
            "data.tar.xz" => Some(TarCompression::Xz),
            "data.tar.gz" => Some(TarCompression::Gzip),
            "data.tar.zst" => Some(TarCompression::Zstd),
            "data.tar" => Some(TarCompression::None),
            _ => None,
        };
        if let Some(compression) = compression {
            return Ok(DataTar {
                compression,
                bytes: deb_bytes[data_start..data_end].to_vec(),
            });
        }

        off = data_end + (size % 2);
    }
    Err("В .deb не найден архив data.tar.*".to_string())
}

fn gunzip_to_string(data: &[u8]) -> Result<String, String> {
    let mut decoder = GzDecoder::new(Cursor::new(data));
    let mut text = String::new();
    decoder
        .read_to_string(&mut text)
        .map_err(|e| format!("Ошибка распаковки Packages.gz: {e}"))?;
    Ok(text)
}

/// Safely extracts a Termux `data.tar.*` payload directly into `prefix_dir`,
/// decompressing large `.xz` archives through a temp file to keep RAM low on mobile.
/// Returns the list of extracted file/symlink paths for targeted prefix rewriting.
pub fn extract_data_tar_streaming(
    compressed: &[u8],
    compression: TarCompression,
    prefix_dir: &Path,
    home_dir: &Path,
    tmp_dir: &Path,
) -> Result<Vec<PathBuf>, String> {
    match compression {
        TarCompression::None => extract_tar_reader(Cursor::new(compressed), prefix_dir, home_dir),
        TarCompression::Gzip => {
            extract_tar_reader(GzDecoder::new(Cursor::new(compressed)), prefix_dir, home_dir)
        }
        TarCompression::Zstd => {
            let dec = zstd::stream::read::Decoder::new(Cursor::new(compressed))
                .map_err(|e| format!("zstd init: {e}"))?;
            extract_tar_reader(dec, prefix_dir, home_dir)
        }
        TarCompression::Xz => {
            let _ = fs::create_dir_all(tmp_dir);
            let tar_path = tmp_dir.join("connectome-data.tar");
            let res = (|| -> Result<Vec<PathBuf>, String> {
                {
                    let out_file =
                        File::create(&tar_path).map_err(|e| format!("create data.tar: {e}"))?;
                    let mut writer = BufWriter::new(out_file);
                    let mut reader = BufReader::new(Cursor::new(compressed));
                    lzma_rs::xz_decompress(&mut reader, &mut writer)
                        .map_err(|e| format!("xz: {e}"))?;
                }
                let in_file = File::open(&tar_path).map_err(|e| format!("open data.tar: {e}"))?;
                extract_tar_reader(BufReader::new(in_file), prefix_dir, home_dir)
            })();
            let _ = fs::remove_file(&tar_path);
            res
        }
    }
}

/// Safely extracts a Termux `data.tar.*` payload directly into `prefix_dir`,
/// stripping `./data/data/com.termux/files/usr/` and preventing path traversal.
#[cfg(test)]
pub fn extract_data_tar(
    compressed: &[u8],
    compression: TarCompression,
    prefix_dir: &Path,
    home_dir: &Path,
) -> Result<(), String> {
    let tmp = std::env::temp_dir();
    extract_data_tar_streaming(compressed, compression, prefix_dir, home_dir, &tmp).map(|_| ())
}

fn extract_tar_reader<R: Read>(
    reader: R,
    prefix_dir: &Path,
    home_dir: &Path,
) -> Result<Vec<PathBuf>, String> {
    let prefix_str = prefix_dir.to_string_lossy().into_owned();
    let home_str = home_dir.to_string_lossy().into_owned();
    let mut archive = Archive::new(reader);
    let entries = archive.entries().map_err(|e| format!("tar entries: {e}"))?;
    let mut extracted = Vec::new();

    for entry_res in entries {
        let mut entry = entry_res.map_err(|e| format!("tar entry: {e}"))?;
        let raw_path = entry.path().map_err(|e| format!("tar path: {e}"))?.into_owned();
        let Some(rel_path) = strip_termux_prefix(&raw_path) else {
            continue;
        };
        if rel_path.as_os_str().is_empty() || !is_safe_relative(&rel_path) {
            continue;
        }
        let dest = prefix_dir.join(&rel_path);
        let entry_type = entry.header().entry_type();
        let mode = entry.header().mode().unwrap_or(0o644) & 0o777;

        match entry_type {
            EntryType::Directory => {
                fs::create_dir_all(&dest).map_err(|e| format!("mkdir {}: {e}", dest.display()))?;
            }
            EntryType::Symlink => {
                if let Some(parent) = dest.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                let link_raw = entry
                    .link_name()
                    .map_err(|e| format!("tar link: {e}"))?
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let target = rewrite_symlink_target(&link_raw, &prefix_str, &home_str)
                    .unwrap_or(link_raw);
                let _ = fs::remove_file(&dest);
                #[cfg(unix)]
                {
                    let _ = std::os::unix::fs::symlink(&target, &dest);
                }
                #[cfg(not(unix))]
                {
                    let _ = target;
                }
            }
            EntryType::Regular | EntryType::GNUSparse => {
                if let Some(parent) = dest.parent() {
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
                }
                if fs::symlink_metadata(&dest).is_ok() {
                    let _ = fs::remove_file(&dest);
                }
                let mut file =
                    File::create(&dest).map_err(|e| format!("create {}: {e}", dest.display()))?;
                std::io::copy(&mut entry, &mut file)
                    .map_err(|e| format!("write {}: {e}", dest.display()))?;
                drop(file);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let rel_str = rel_path.to_string_lossy();
                    let force_exec = rel_str.starts_with("bin/")
                        || rel_str.starts_with("libexec/")
                        || rel_str.contains("/bin/");
                    let final_mode = if force_exec { mode | 0o100 } else { mode };
                    let _ = fs::set_permissions(&dest, fs::Permissions::from_mode(final_mode));
                }
                #[cfg(not(unix))]
                let _ = mode;
                extracted.push(dest);
            }
            EntryType::Link => {
                if let Some(parent) = dest.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                if let Ok(Some(link)) = entry.link_name()
                    && let Some(src_rel) = strip_termux_prefix(&link)
                    && is_safe_relative(&src_rel)
                {
                    let src = prefix_dir.join(src_rel);
                    if src.is_file() {
                        let _ = fs::remove_file(&dest);
                        if fs::hard_link(&src, &dest).is_err() {
                            let _ = fs::copy(&src, &dest);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    Ok(extracted)
}

fn strip_termux_prefix(path: &Path) -> Option<PathBuf> {
    let s = path.to_string_lossy();
    let trimmed = s.strip_prefix("./").unwrap_or(&s).trim_start_matches('/');
    if trimmed == TERMUX_PREFIX_REL {
        return Some(PathBuf::new());
    }
    let rest = trimmed
        .strip_prefix(TERMUX_PREFIX_REL)
        .and_then(|r| r.strip_prefix('/'))?;
    Some(PathBuf::from(rest))
}

fn is_safe_relative(path: &Path) -> bool {
    !path.is_absolute()
        && path.components().all(|c| {
            matches!(c, Component::Normal(_) | Component::CurDir)
        })
}

fn ensure_tls_bundle(prefix_dir: &Path) -> Result<(), String> {
    let cert_pem = prefix_dir.join("etc/tls/cert.pem");
    if cert_pem.is_file() {
        return Ok(());
    }
    let alt = prefix_dir.join("etc/tls/certs/ca-certificates.crt");
    if alt.is_file() {
        if let Some(parent) = cert_pem.parent() {
            let _ = fs::create_dir_all(parent);
        }
        fs::copy(&alt, &cert_pem)
            .map_err(|e| format!("Не удалось скопировать CA bundle: {e}"))?;
    }
    let _ = TERMUX_PREFIX;
    Ok(())
}

fn load_state(path: &Path) -> InstalledState {
    fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save_state(path: &Path, state: &InstalledState) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("mkdir state: {e}"))?;
    }
    let bytes = serde_json::to_vec_pretty(state).map_err(|e| format!("serialize state: {e}"))?;
    fs::write(path, bytes).map_err(|e| format!("write state: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn parses_packages_and_prefers_lts_for_npm() {
        let index = "\
Package: nodejs-lts
Version: 24.24.0-1
Depends: libc++, openssl (>= 1:3.0)
Filename: pool/main/n/nodejs-lts/nodejs-lts.deb
Size: 100
SHA256: abc

Package: nodejs
Version: 26.15.1
Depends: libc++
Filename: pool/main/n/nodejs/nodejs.deb
Size: 110
SHA256: def

Package: npm
Version: 12.2.3
Depends: nodejs | nodejs-lts
Filename: pool/main/n/npm/npm.deb
Size: 20
SHA256: 123

Package: libc++
Version: 28
Filename: pool/main/l/libc++/libc++.deb
Size: 10
SHA256: 456

Package: openssl
Version: 1:4.1.1
Filename: pool/main/o/openssl/openssl.deb
Size: 30
SHA256: 789
";
        let (pkgs, provides) = parse_packages_index(index);
        let resolved =
            resolve_dependencies(&pkgs, &provides, &["nodejs-lts", "npm"]).expect("resolve");
        let names: Vec<&str> = resolved.iter().map(|p| p.name.as_str()).collect();
        assert!(names.contains(&"nodejs-lts"));
        assert!(names.contains(&"npm"));
        assert!(names.contains(&"libc++"));
        assert!(names.contains(&"openssl"));
        assert!(!names.contains(&"nodejs"));
    }

    #[test]
    fn extracts_deb_ar_and_data_tar_gz() {
        let mut tar_buf = Vec::new();
        {
            let mut builder = tar::Builder::new(&mut tar_buf);
            let data = b"hello bionic";
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o755);
            header.set_cksum();
            builder
                .append_data(
                    &mut header,
                    "./data/data/com.termux/files/usr/bin/demo",
                    &data[..],
                )
                .expect("append");
            builder.finish().expect("finish");
        }
        let mut gz_buf = Vec::new();
        {
            let mut enc = flate2::write::GzEncoder::new(&mut gz_buf, flate2::Compression::fast());
            enc.write_all(&tar_buf).expect("gz write");
            enc.finish().expect("gz finish");
        }

        let mut deb = b"!<arch>\n".to_vec();
        append_ar_member(&mut deb, "debian-binary", b"2.0\n");
        append_ar_member(&mut deb, "data.tar.gz", &gz_buf);

        let data_tar = extract_deb_data_tar(&deb).expect("deb");
        assert_eq!(data_tar.compression, TarCompression::Gzip);

        let tmp = std::env::temp_dir().join(format!("connectome-bionic-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let prefix = tmp.join("usr");
        let home = tmp.join("home");
        fs::create_dir_all(&prefix).expect("mkdir");
        extract_data_tar(&data_tar.bytes, data_tar.compression, &prefix, &home).expect("extract");
        assert_eq!(
            fs::read_to_string(prefix.join("bin/demo")).expect("read"),
            "hello bionic"
        );
        let _ = fs::remove_dir_all(&tmp);
    }

    fn append_ar_member(out: &mut Vec<u8>, name: &str, payload: &[u8]) {
        let header = format!(
            "{:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n",
            name,
            0,
            0,
            0,
            "100644",
            payload.len()
        );
        out.extend_from_slice(header.as_bytes());
        out.extend_from_slice(payload);
        if payload.len() % 2 == 1 {
            out.push(b'\n');
        }
    }
}
