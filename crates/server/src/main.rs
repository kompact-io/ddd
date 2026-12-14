//! `ddd-server`: configuration from flags, environment or TOML, then serve.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::LazyLock;

use clap::{CommandFactory, Parser};
use ddd_dto::Capabilities;
use ddd_server::{App, REVISION, VERSION, system_clock};
use serde::Deserialize;

static BUILD_VERSION: LazyLock<String> = LazyLock::new(|| format!("{VERSION} ({REVISION})"));

/// DDD HTTP service.
#[derive(Parser)]
#[command(
    version = BUILD_VERSION.as_str(),
    after_help = "Settings use the first value supplied by a flag, its environment variable, \
                  the TOML file, or the built-in default. TOML keys are flat and use \
                  underscores instead of hyphens (e.g. max_blob_size)."
)]
struct Args {
    /// Read settings from this TOML file.
    #[arg(long, env = "DDD_CONFIG", value_name = "PATH")]
    config: Option<PathBuf>,
    /// Address to listen on.
    #[arg(long, env = "DDD_LISTEN")]
    listen: Option<SocketAddr>,
    /// The redb database file (created if missing).
    #[arg(long, env = "DDD_DATA")]
    data: Option<PathBuf>,
    /// Maximum blob body, in bytes.
    #[arg(long, env = "DDD_MAX_BLOB_SIZE")]
    max_blob_size: Option<u64>,
    /// Maximum blob lifetime, in seconds; at least the maximum ref lifetime.
    #[arg(long, env = "DDD_MAX_BLOB_LIFETIME")]
    max_blob_lifetime: Option<u64>,
    /// Maximum ref lifetime, in seconds.
    #[arg(long, env = "DDD_MAX_REF_LIFETIME")]
    max_ref_lifetime: Option<u64>,
    /// Seconds between sweeps of expired objects.
    #[arg(long, env = "DDD_SWEEP_INTERVAL")]
    sweep_interval: Option<u64>,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Config {
    listen: SocketAddr,
    data: PathBuf,
    max_blob_size: u64,
    max_blob_lifetime: u64,
    max_ref_lifetime: u64,
    sweep_interval: u64,
}

impl Default for Config {
    fn default() -> Self {
        let caps = Capabilities::default();
        Self {
            listen: SocketAddr::from(([127, 0, 0, 1], 8080)),
            data: PathBuf::from("ddd.redb"),
            max_blob_size: caps.max_blob_size,
            max_blob_lifetime: caps.max_blob_lifetime,
            max_ref_lifetime: caps.max_ref_lifetime,
            sweep_interval: 60,
        }
    }
}

impl Config {
    fn load(args: Args) -> Result<Self, String> {
        let mut config = Self::default();
        if let Some(path) = args.config {
            let text =
                std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            config = toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        config.listen = args.listen.unwrap_or(config.listen);
        config.data = args.data.unwrap_or(config.data);
        config.max_blob_size = args.max_blob_size.unwrap_or(config.max_blob_size);
        config.max_blob_lifetime = args.max_blob_lifetime.unwrap_or(config.max_blob_lifetime);
        config.max_ref_lifetime = args.max_ref_lifetime.unwrap_or(config.max_ref_lifetime);
        config.sweep_interval = args.sweep_interval.unwrap_or(config.sweep_interval);
        App::validate_capabilities(&config.capabilities())?;
        Ok(config)
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            max_blob_size: self.max_blob_size,
            max_blob_lifetime: self.max_blob_lifetime,
            max_ref_lifetime: self.max_ref_lifetime,
        }
    }
}

#[tokio::main]
async fn main() {
    let args = Args::parse();
    let fail = |msg: String| -> ! {
        Args::command()
            .error(clap::error::ErrorKind::Io, msg)
            .exit()
    };
    let config = Config::load(args).unwrap_or_else(|e| fail(e));
    let db = redb::Database::create(&config.data)
        .unwrap_or_else(|e| fail(format!("{}: {e}", config.data.display())));
    let app = App::new(db, config.capabilities(), system_clock()).unwrap_or_else(|e| fail(e));
    let listener = tokio::net::TcpListener::bind(config.listen)
        .await
        .unwrap_or_else(|e| fail(format!("{}: {e}", config.listen)));
    tokio::spawn(app.clone().sweeper(config.sweep_interval));
    eprintln!(
        "ddd-server {} on http://{}{}",
        BUILD_VERSION.as_str(),
        config.listen,
        ddd_dto::route::BASE
    );
    axum::serve(listener, app.router())
        .with_graceful_shutdown(shutdown())
        .await
        .unwrap_or_else(|e| fail(e.to_string()));
}

/// Ctrl-C, or SIGTERM (as systemd and containers send) on Unix.
async fn shutdown() {
    #[cfg(unix)]
    let term = async {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(_) => std::future::pending().await,
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        () = term => {}
    }
}
