use std::path::PathBuf;
use std::sync::Arc;

use connectome_ai::{GATEWAY_CHILD_ENV, McpGateway};
use connectome_mcp::{McpContext, run_stdio_loop};
use tracing_subscriber::EnvFilter;

fn default_cache_dir() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME")
        && !xdg.trim().is_empty()
    {
        return PathBuf::from(xdg).join("connectome");
    }
    if let Ok(home) = std::env::var("HOME")
        && !home.trim().is_empty()
    {
        return PathBuf::from(home).join(".local/share/connectome");
    }
    PathBuf::from(".local_cache")
}

fn parse_args() -> Result<(PathBuf, PathBuf, bool), String> {
    let mut archive_dir = std::env::var("CONNECTOME_ARCHIVE_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from);
    let mut cache_dir = std::env::var("CONNECTOME_CACHE_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(default_cache_dir);

    let mut allow_write = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--archive-dir" => {
                archive_dir = Some(PathBuf::from(
                    args.next().ok_or("--archive-dir requires a value")?,
                ));
            }
            "--cache-dir" => {
                cache_dir = PathBuf::from(args.next().ok_or("--cache-dir requires a value")?);
            }
            "--allow-write" => {
                allow_write = true;
            }
            "--help" | "-h" => {
                eprintln!(
                    "connectome-mcp\n\nUsage:\n  connectome-mcp --archive-dir PATH [--cache-dir PATH] [--allow-write]"
                );
                std::process::exit(0);
            }
            other => return Err(format!("Unknown argument: {other}")),
        }
    }

    let archive = archive_dir
        .ok_or_else(|| "Missing --archive-dir (or CONNECTOME_ARCHIVE_DIR)".to_string())?;
    Ok((archive, cache_dir, allow_write))
}

#[tokio::main]
async fn main() {
    // Log strictly to stderr so stdout remains clean for JSON-RPC 2.0
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn")),
        )
        .init();

    let (archive_dir, cache_dir, allow_write) = match parse_args() {
        Ok(paths) => paths,
        Err(e) => {
            eprintln!("connectome-mcp error: {e}");
            std::process::exit(2);
        }
    };

    // Started by another gateway: re-exposing external servers again could recurse forever.
    let gateway = std::env::var_os(GATEWAY_CHILD_ENV)
        .is_none()
        .then(|| Arc::new(McpGateway::new(&cache_dir)));
    let ctx = match McpContext::open(archive_dir, cache_dir) {
        Ok(c) => c.with_allow_write(allow_write).with_gateway(gateway),
        Err(e) => {
            eprintln!("Failed to open archive: {e}");
            std::process::exit(1);
        }
    };

    if let Err(e) = run_stdio_loop(ctx).await {
        eprintln!("MCP stdio loop error: {e}");
        std::process::exit(1);
    }
}
