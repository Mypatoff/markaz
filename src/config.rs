//! Startup settings that come from environment variables (everything else is in the database).

use std::path::PathBuf;

use anyhow::Context;

pub const DEFAULT_PORT: u16 = 8090;

pub struct Config {
    /// Port the web server listens on, on every network interface so phones can reach it.
    pub port: u16,
    /// Folder for the database (and later backups and logs).
    pub data_dir: PathBuf,
    /// Open the app in the browser after starting.
    pub open_browser: bool,
}

impl Config {
    /// Reads `MARKAZ_PORT`, `MARKAZ_DATA_DIR` and `MARKAZ_NO_BROWSER`; all are optional.
    pub fn from_env() -> anyhow::Result<Config> {
        let port = match std::env::var("MARKAZ_PORT") {
            Ok(text) => text
                .trim()
                .parse()
                .with_context(|| format!("MARKAZ_PORT must be a port number, not {text:?}"))?,
            Err(_) => DEFAULT_PORT,
        };
        let data_dir = match std::env::var_os("MARKAZ_DATA_DIR") {
            Some(dir) => PathBuf::from(dir),
            None => default_data_dir(),
        };
        let open_browser = std::env::var_os("MARKAZ_NO_BROWSER").is_none();
        Ok(Config {
            port,
            data_dir,
            open_browser,
        })
    }
}

/// `%ProgramData%\Markaz` on Windows (shared by every Windows user of the reception PC),
/// `~/.local/share/markaz` elsewhere.
fn default_data_dir() -> PathBuf {
    if cfg!(windows) {
        let base = std::env::var_os("PROGRAMDATA").unwrap_or_else(|| r"C:\ProgramData".into());
        PathBuf::from(base).join("Markaz")
    } else if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
        PathBuf::from(xdg).join("markaz")
    } else {
        let home = std::env::var_os("HOME").unwrap_or_else(|| ".".into());
        PathBuf::from(home).join(".local/share/markaz")
    }
}
