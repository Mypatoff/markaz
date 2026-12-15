//! What every request handler can reach: the database, the clock and the login guard.

use std::path::PathBuf;
use std::sync::Arc;

use sqlx::SqlitePool;
use time::{OffsetDateTime, UtcOffset};

use crate::auth::LoginGuard;

#[derive(Clone)]
pub struct AppState {
    pub db: SqlitePool,
    /// The centre's time zone, read once at startup (see `main.rs`).
    pub offset: UtcOffset,
    /// The port the server listens on (shown to teachers as part of the address).
    pub port: u16,
    /// Folder of the database, the backups and the log.
    pub data_dir: PathBuf,
    /// The program may restart itself (after restoring a backup or an update). Off in tests.
    pub can_restart: bool,
    pub login_guard: Arc<LoginGuard>,
}

impl AppState {
    pub fn new(db: SqlitePool, offset: UtcOffset, port: u16, data_dir: PathBuf) -> AppState {
        AppState {
            db,
            offset,
            port,
            data_dir,
            can_restart: true,
            login_guard: Arc::new(LoginGuard::default()),
        }
    }

    /// The current time in the centre's time zone.
    pub fn now(&self) -> OffsetDateTime {
        OffsetDateTime::now_utc().to_offset(self.offset)
    }

    pub fn backups_dir(&self) -> PathBuf {
        self.data_dir.join("backups")
    }

    /// The current time as Unix seconds, the form the database keeps.
    pub fn now_unix(&self) -> i64 {
        OffsetDateTime::now_utc().unix_timestamp()
    }
}
