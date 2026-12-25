use std::fs::{self, OpenOptions};
use std::io::Write;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use connectome_server::{ServerInitOptions, build_router, init_app_state};
use tokio::net::TcpListener;
use tracing::info;
use tracing_subscriber::EnvFilter;

#[derive(Clone)]
struct TeeWriter {
    file: Arc<Mutex<fs::File>>,
}

impl Write for TeeWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let _ = std::io::stderr().write_all(buf);
        if let Ok(mut f) = self.file.lock() {
            let _ = f.write_all(buf);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        let _ = std::io::stderr().flush();
        if let Ok(mut f) = self.file.lock() {
            let _ = f.flush();
        }
        Ok(())
    }
}

struct CliArgs {
    host: String,
    port: u16,
    archive_dir: Option<PathBuf>,
    cache_dir: PathBuf,
    no_auth: bool,
    mcp_allow_write: bool,
}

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

fn parse_cli() -> Result<CliArgs, String> {
    let mut host = std::env::var("CONNECTOME_HOST").unwrap_or_else(|_| "127.0.0.1".to_string());
    let mut port: u16 = std::env::var("CONNECTOME_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(8080);
    let mut archive_dir = std::env::var("CONNECTOME_ARCHIVE_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from);
    let mut cache_dir = std::env::var("CONNECTOME_CACHE_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(default_cache_dir);
    let mut no_auth = false;
    let mut mcp_allow_write = false;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--host" => {
                host = args.next().ok_or("--host requires a value")?;
            }
            "--port" => {
                let p = args.next().ok_or("--port requires a value")?;
                port = p.parse().map_err(|_| format!("Invalid port: {p}"))?;
            }
            "--archive-dir" => {
                archive_dir = Some(PathBuf::from(
                    args.next().ok_or("--archive-dir requires a value")?,
                ));
            }
            "--cache-dir" => {
                cache_dir = PathBuf::from(args.next().ok_or("--cache-dir requires a value")?);
            }
            "--no-auth" => {
                no_auth = true;
            }
            "--mcp-allow-write" => {
                mcp_allow_write = true;
            }
            "--help" | "-h" => {
                println!(
                    "connectome-server\n\nUsage:\n  connectome-server [--host 0.0.0.0] [--port 8080] [--archive-dir PATH] [--cache-dir PATH] [--no-auth]"
                );
                std::process::exit(0);
            }
            other => {
                return Err(format!("Unknown argument: {other}"));
            }
        }
    }

    Ok(CliArgs {
        host,
        port,
        archive_dir,
        cache_dir,
        no_auth,
        mcp_allow_write,
    })
}

#[tokio::main]
async fn main() {
    if let Some(cache_dir) = connectome_ai::agent_gateway_request() {
        if let Err(e) = connectome_ai::run_agent_gateway(cache_dir).await {
            eprintln!("Agent MCP gateway error: {e}");
            std::process::exit(1);
        }
        return;
    }

    let cli = match parse_cli() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("Argument error: {e}");
            std::process::exit(2);
        }
    };

    let _ = fs::create_dir_all(&cli.cache_dir);
    let log_path = cli.cache_dir.join("connectome-server.log");
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,connectome_core=debug,connectome_server=debug"));

    if let Ok(file) = OpenOptions::new().create(true).append(true).open(&log_path) {
        let tee = TeeWriter {
            file: Arc::new(Mutex::new(file)),
        };
        tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_ansi(false)
            .with_writer(move || tee.clone())
            .init();
        info!("Detailed log file: {}", log_path.display());
    } else {
        tracing_subscriber::fmt().with_env_filter(filter).init();
    }

    let env_token = std::env::var("CONNECTOME_TOKEN").ok();
    let state = match init_app_state(ServerInitOptions {
        archive_dir: cli.archive_dir,
        local_cache_dir: cli.cache_dir,
        env_token,
        no_auth: cli.no_auth,
        mcp_allow_write: cli.mcp_allow_write,
    })
    .await
    {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Failed to initialize server state: {e}");
            std::process::exit(1);
        }
    };

    if let Some(ref token) = state.auth_token {
        info!("Bearer auth enabled. Token: {token}");
    } else {
        info!("Bearer auth disabled (--no-auth)");
    }

    let addr: SocketAddr = match format!("{}:{}", cli.host, cli.port).parse() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("Invalid bind address {}:{}: {e}", cli.host, cli.port);
            std::process::exit(2);
        }
    };

    let app = build_router(state);
    let listener = match TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("Failed to bind {addr}: {e}");
            std::process::exit(1);
        }
    };

    info!("Connectome server listening on http://{addr}");
    if let Err(e) = axum::serve(listener, app).await {
        eprintln!("Server error: {e}");
        std::process::exit(1);
    }
}
