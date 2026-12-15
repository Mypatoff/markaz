//! Markaz: a learning centre manager. `main.rs` starts the program; everything else lives here
//! so the tests can build the same app on an in-memory database.

pub mod audit;
pub mod auth;
pub mod config;
pub mod db;
pub mod error;
pub mod i18n;
pub mod state;
pub mod store;
pub mod web;

#[cfg(test)]
mod testing;

pub use web::app;
