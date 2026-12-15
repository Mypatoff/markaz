// On Windows the finished program has no console window (it lives in the tray); a debug build
// keeps one for the log.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::fs::OpenOptions;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use anyhow::Context;
use time::UtcOffset;
use tracing_subscriber::fmt::writer::MakeWriterExt;

use markaz::config::Config;
use markaz::desktop;
use markaz::i18n::Lang;
use markaz::state::AppState;

/// The log is started again (the old one kept as `markaz.log.old`) once it is this big.
const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;

fn main() {
    if let Err(err) = start() {
        desktop::fatal(&format!("{err:#}"));
        std::process::exit(1);
    }
}

/// Writes the log to the screen and to `markaz.log` in the data folder.
fn init_logging(data_dir: &Path) -> anyhow::Result<()> {
    let path = data_dir.join("markaz.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_LOG_BYTES) {
        let _ = std::fs::rename(&path, data_dir.join("markaz.log.old"));
    }
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .with_context(|| format!("cannot write the log {}", path.display()))?;
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "markaz=info,tower_http=warn".into()),
        )
        .with_ansi(false)
        .with_writer(std::io::stdout.and(Mutex::new(file)))
        .init();
    Ok(())
}

fn start() -> anyhow::Result<()> {
    // Read the computer's time zone before any other thread starts: on Linux the `time` crate
    // refuses to read it once the program has several threads. Uzbekistan has no summer time,
    // so reading it once at startup is enough.
    let offset = UtcOffset::current_local_offset().unwrap_or(UtcOffset::UTC);

    let config = Config::from_env()?;
    std::fs::create_dir_all(&config.data_dir).with_context(|| {
        format!(
            "cannot create the data folder {}",
            config.data_dir.display()
        )
    })?;
    init_logging(&config.data_dir)?;
    let url = format!("http://127.0.0.1:{}", config.port);
    let runtime = tokio::runtime::Runtime::new()?;

    // The port first: if Markaz already runs, a second start only opens its window.
    let retry = std::env::var_os("MARKAZ_RETRY_BIND").is_some();
    let listener = match runtime.block_on(desktop::bind(config.port, retry)) {
        Ok(listener) => listener,
        Err(_) if desktop::is_markaz_running(config.port) => {
            tracing::info!("Markaz already runs; opening its window");
            if config.open_browser {
                desktop::open_window(&url);
            }
            return Ok(());
        }
        Err(err) => {
            return Err(err)
                .with_context(|| format!("port {} is used by another program", config.port));
        }
    };

    let db_path = config.data_dir.join("markaz.db");
    let db = runtime.block_on(markaz::db::open(&db_path))?;
    let state = AppState::new(db, offset, config.port, config.data_dir.clone());
    let lang = runtime.block_on(async {
        let now = state.now_unix();
        markaz::recovery::reset_owner_password_if_asked(&state.db, &state.data_dir, now).await?;
        markaz::store::users::delete_expired_sessions(&state.db, now).await?;
        let settings = markaz::store::settings::get(&state.db).await?;
        anyhow::Ok(settings.map_or(Lang::Uz, |s| s.language))
    })?;
    runtime.spawn(markaz::money::run_hourly(state.clone()));
    runtime.spawn(markaz::telegram::run(state.clone()));
    runtime.spawn(markaz::backup::run_daily(
        state.clone(),
        state.backups_dir(),
    ));

    tracing::info!("Markaz {} is running at {url}", env!("CARGO_PKG_VERSION"));
    tracing::info!("data folder: {}", config.data_dir.display());
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let server = runtime.spawn(async move {
        axum::serve(listener, markaz::app(state))
            .with_graceful_shutdown(async {
                let _ = stopped.await;
            })
            .await
    });
    if config.open_browser {
        desktop::open_window(&url);
    }

    wait_until_quit(&runtime, &url, lang)?;

    tracing::info!("Markaz is stopping");
    let _ = stop.send(());
    runtime.block_on(async {
        let _ = tokio::time::timeout(Duration::from_secs(5), server).await;
    });
    Ok(())
}

/// Windows: the tray icon until Quit is chosen. Elsewhere: until Ctrl+C.
#[cfg(windows)]
fn wait_until_quit(
    _runtime: &tokio::runtime::Runtime,
    url: &str,
    lang: Lang,
) -> anyhow::Result<()> {
    use markaz::i18n::get;
    markaz::tray::run(url, get(lang, "tray.open"), get(lang, "tray.quit"))
}

#[cfg(not(windows))]
fn wait_until_quit(
    runtime: &tokio::runtime::Runtime,
    _url: &str,
    _lang: Lang,
) -> anyhow::Result<()> {
    runtime.block_on(tokio::signal::ctrl_c())?;
    Ok(())
}
