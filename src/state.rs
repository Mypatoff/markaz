//! What every request handler can reach: the database, the clock and the login guard.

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
    pub login_guard: Arc<LoginGuard>,
}

impl AppState {
    pub fn new(db: SqlitePool, offset: UtcOffset, port: u16) -> AppState {
        AppState {
            db,
            offset,
            port,
            login_guard: Arc::new(LoginGuard::default()),
        }
    }

    /// The current time in the centre's time zone.
    pub fn now(&self) -> OffsetDateTime {
        OffsetDateTime::now_utc().to_offset(self.offset)
    }

    /// The current time as Unix seconds, the form the database keeps.
    pub fn now_unix(&self) -> i64 {
        OffsetDateTime::now_utc().unix_timestamp()
    }
}
