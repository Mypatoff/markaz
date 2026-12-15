//! Markaz: a learning centre manager. `main.rs` starts the program; everything else lives here
//! so the tests can build the same app on an in-memory database.

pub mod audit;
pub mod auth;
pub mod backup;
pub mod billing;
pub mod config;
pub mod credentials;
pub mod db;
pub mod desktop;
pub mod error;
pub mod format;
pub mod i18n;
pub mod money;
pub mod recovery;
pub mod schedule;
pub mod state;
pub mod store;
pub mod telegram;
#[cfg(windows)]
pub mod tray;
pub mod update;
pub mod web;

#[cfg(test)]
mod testing;

pub use web::app;
