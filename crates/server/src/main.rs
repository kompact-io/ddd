//! `ddd-server`: configuration from flags or environment, then serve.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::LazyLock;

use clap::{CommandFactory, Parser};
use ddd_dto::caps::{Capabilities, DEFAULT_MAX_BLOB_SIZE, DEFAULT_MAX_LIFETIME};
use ddd_server::{App, REVISION, VERSION, system_clock};

static BUILD_VERSION: LazyLock<String> = LazyLock::new(|| format!("{VERSION} ({REVISION})"));

/// DDD HTTP service. Every flag can also be set from the environment.
#[derive(Parser)]
#[command(version = BUILD_VERSION.as_str())]
struct Config {
    /// Address to listen on.
    #[arg(long, env = "DDD_LISTEN", default_value = "127.0.0.1:8080")]
    listen: SocketAddr,
    /// The redb database file (created if missing).
    #[arg(long, env = "DDD_DATA", default_value = "ddd.redb")]
    data: PathBuf,
    /// Maximum blob body, in bytes.
    #[arg(long, env = "DDD_MAX_BLOB_SIZE", default_value_t = DEFAULT_MAX_BLOB_SIZE)]
    max_blob_size: u64,
    /// Maximum blob lifetime, in seconds; at least the maximum ref lifetime.
    #[arg(long, env = "DDD_MAX_BLOB_LIFETIME", default_value_t = DEFAULT_MAX_LIFETIME)]
    max_blob_lifetime: u64,
    /// Maximum ref lifetime, in seconds.
    #[arg(long, env = "DDD_MAX_REF_LIFETIME", default_value_t = DEFAULT_MAX_LIFETIME)]
    max_ref_lifetime: u64,
    /// Seconds between sweeps of expired objects.
    #[arg(long, env = "DDD_SWEEP_INTERVAL", default_value_t = 60)]
    sweep_interval: u64,
}

#[tokio::main]
async fn main() {
    let config = Config::parse();
    let fail = |msg: String| -> ! {
        Config::command()
            .error(clap::error::ErrorKind::Io, msg)
            .exit()
    };
    let caps = Capabilities {
        max_blob_size: config.max_blob_size,
        max_blob_lifetime: config.max_blob_lifetime,
        max_ref_lifetime: config.max_ref_lifetime,
    };
    let db = redb::Database::create(&config.data)
        .unwrap_or_else(|e| fail(format!("{}: {e}", config.data.display())));
    let app = App::new(db, caps, system_clock()).unwrap_or_else(|e| fail(e));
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
