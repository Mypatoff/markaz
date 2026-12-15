use std::net::{Ipv4Addr, SocketAddr};

use anyhow::Context;
use time::UtcOffset;

use markaz::config::Config;
use markaz::state::AppState;

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "markaz=info,tower_http=warn".into()),
        )
        .init();

    // Read the computer's time zone before any other thread starts: on Linux the `time` crate
    // refuses to read it once the program has several threads. Uzbekistan has no summer time,
    // so reading it once at startup is enough.
    let offset = UtcOffset::current_local_offset().unwrap_or(UtcOffset::UTC);

    let runtime = tokio::runtime::Runtime::new()?;
    runtime.block_on(run(offset))
}

async fn run(offset: UtcOffset) -> anyhow::Result<()> {
    let config = Config::from_env()?;
    std::fs::create_dir_all(&config.data_dir).with_context(|| {
        format!(
            "cannot create the data folder {}",
            config.data_dir.display()
        )
    })?;

    let db_path = config.data_dir.join("markaz.db");
    let db = markaz::db::open(&db_path).await?;
    let state = AppState::new(db, offset, config.port);
    markaz::store::users::delete_expired_sessions(&state.db, state.now_unix()).await?;
    tokio::spawn(markaz::money::run_hourly(state.clone()));
    tokio::spawn(markaz::backup::run_daily(
        state.clone(),
        config.data_dir.join("backups"),
    ));

    let addr = SocketAddr::from((Ipv4Addr::UNSPECIFIED, config.port));
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .with_context(|| format!("port {} is busy - is Markaz already running?", config.port))?;

    let local_url = format!("http://127.0.0.1:{}", config.port);
    tracing::info!(
        "Markaz {} is running at {local_url}",
        env!("CARGO_PKG_VERSION")
    );
    tracing::info!("database: {}", db_path.display());
    if config.open_browser {
        open_browser(&local_url);
    }

    axum::serve(listener, markaz::app(state))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}

/// Opens the app in the default browser. Phase 6 replaces this with the program's own window.
fn open_browser(url: &str) {
    let result = if cfg!(windows) {
        std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url])
            .spawn()
    } else {
        std::process::Command::new("xdg-open").arg(url).spawn()
    };
    if let Err(err) = result {
        tracing::warn!("could not open the browser ({err}); open {url} yourself");
    }
}
