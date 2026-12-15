//! The audit log: who did what and when. Kept for the owner, never shown to teachers.

use sqlx::SqliteExecutor;

/// Writes one line to the audit log. `db` can be the pool or an open transaction.
pub async fn record<'e>(
    db: impl SqliteExecutor<'e>,
    now: i64,
    user_id: Option<i64>,
    action: &str,
    details: &str,
) -> sqlx::Result<()> {
    sqlx::query("INSERT INTO audit_log (at, user_id, action, details) VALUES (?, ?, ?, ?)")
        .bind(now)
        .bind(user_id)
        .bind(action)
        .bind(details)
        .execute(db)
        .await?;
    Ok(())
}
