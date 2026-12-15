//! Days the whole centre is closed. No lessons are planned on them; fees do not change.

use sqlx::SqlitePool;
use time::Date;

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct DayOff {
    pub day: Date,
    pub reason: String,
}

pub async fn get(db: &SqlitePool, day: Date) -> sqlx::Result<Option<DayOff>> {
    sqlx::query_as("SELECT day, reason FROM days_off WHERE day = ?")
        .bind(day)
        .fetch_optional(db)
        .await
}

/// Days off from `from` to `to`, both included, in date order.
pub async fn between(db: &SqlitePool, from: Date, to: Date) -> sqlx::Result<Vec<DayOff>> {
    sqlx::query_as("SELECT day, reason FROM days_off WHERE day BETWEEN ? AND ? ORDER BY day")
        .bind(from)
        .bind(to)
        .fetch_all(db)
        .await
}

/// Fails with a UNIQUE violation when that day is already a day off.
pub async fn add(db: &SqlitePool, day: Date, reason: &str) -> sqlx::Result<()> {
    sqlx::query("INSERT INTO days_off (day, reason) VALUES (?, ?)")
        .bind(day)
        .bind(reason)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn remove(db: &SqlitePool, day: Date) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM days_off WHERE day = ?")
        .bind(day)
        .execute(db)
        .await?;
    Ok(())
}
