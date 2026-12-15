//! What students owe: one monthly charge per enrolment per month, plus the owner's adjustments.

use std::collections::{HashMap, HashSet};

use sqlx::SqlitePool;

#[derive(Clone, Copy, Debug, PartialEq, Eq, sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum ChargeKind {
    Monthly,
    Adjustment,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct Charge {
    pub id: i64,
    pub enrollment_id: i64,
    /// `YYYY-MM`.
    pub month: String,
    pub kind: ChargeKind,
    pub base_amount: i64,
    pub amount: i64,
    pub reason: String,
    pub created_at: i64,
}

/// A charge with the group's name, for a student's statement.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StudentCharge {
    pub id: i64,
    pub enrollment_id: i64,
    pub group_name: String,
    pub month: String,
    pub kind: ChargeKind,
    pub amount: i64,
    pub reason: String,
    pub created_at: i64,
}

/// (enrolment, month) of every monthly charge there is.
pub async fn monthly_keys(db: &SqlitePool) -> sqlx::Result<HashSet<(i64, String)>> {
    let rows: Vec<(i64, String)> =
        sqlx::query_as("SELECT enrollment_id, month FROM charges WHERE kind = 'monthly'")
            .fetch_all(db)
            .await?;
    Ok(rows.into_iter().collect())
}

/// Adds a month's charge unless that month already has one.
pub async fn insert_monthly(
    db: &SqlitePool,
    enrollment_id: i64,
    month: &str,
    base_amount: i64,
    amount: i64,
    now: i64,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT OR IGNORE INTO charges (enrollment_id, month, kind, base_amount, amount, created_at)
         VALUES (?, ?, 'monthly', ?, ?, ?)",
    )
    .bind(enrollment_id)
    .bind(month)
    .bind(base_amount)
    .bind(amount)
    .bind(now)
    .execute(db)
    .await?;
    Ok(())
}

/// An enrolment's monthly charges from `from_month` (`YYYY-MM`) on.
pub async fn monthly_from(
    db: &SqlitePool,
    enrollment_id: i64,
    from_month: &str,
) -> sqlx::Result<Vec<Charge>> {
    sqlx::query_as(
        "SELECT id, enrollment_id, month, kind, base_amount, amount, reason, created_at
         FROM charges WHERE enrollment_id = ? AND kind = 'monthly' AND month >= ? ORDER BY month",
    )
    .bind(enrollment_id)
    .bind(from_month)
    .fetch_all(db)
    .await
}

pub async fn set_monthly_amount(
    db: &SqlitePool,
    id: i64,
    base_amount: i64,
    amount: i64,
) -> sqlx::Result<()> {
    sqlx::query("UPDATE charges SET base_amount = ?, amount = ? WHERE id = ?")
        .bind(base_amount)
        .bind(amount)
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

/// A monthly charge that became nothing (the student left before the month).
pub async fn delete_monthly(db: &SqlitePool, id: i64) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM charges WHERE id = ? AND kind = 'monthly'")
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn add_adjustment(
    db: &SqlitePool,
    enrollment_id: i64,
    month: &str,
    amount: i64,
    reason: &str,
    user_id: i64,
    now: i64,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO charges (enrollment_id, month, kind, amount, reason, created_by, created_at)
         VALUES (?, ?, 'adjustment', ?, ?, ?, ?)",
    )
    .bind(enrollment_id)
    .bind(month)
    .bind(amount)
    .bind(reason)
    .bind(user_id)
    .bind(now)
    .execute(db)
    .await?;
    Ok(())
}

/// A student's charges, oldest first.
pub async fn for_student(db: &SqlitePool, student_id: i64) -> sqlx::Result<Vec<StudentCharge>> {
    sqlx::query_as(
        "SELECT c.id, c.enrollment_id, g.name AS group_name, c.month, c.kind, c.amount, c.reason,
                c.created_at
         FROM charges c
         JOIN enrollments e ON e.id = c.enrollment_id
         JOIN study_groups g ON g.id = e.group_id
         WHERE e.student_id = ?
         ORDER BY c.month, c.kind, c.created_at",
    )
    .bind(student_id)
    .fetch_all(db)
    .await
}

/// The total charged to each enrolment.
pub async fn totals_by_enrollment(db: &SqlitePool) -> sqlx::Result<HashMap<i64, i64>> {
    let rows: Vec<(i64, i64)> =
        sqlx::query_as("SELECT enrollment_id, SUM(amount) FROM charges GROUP BY enrollment_id")
            .fetch_all(db)
            .await?;
    Ok(rows.into_iter().collect())
}

/// Each enrolment's adjustments added up (they can be negative).
pub async fn adjustments_by_enrollment(db: &SqlitePool) -> sqlx::Result<HashMap<i64, i64>> {
    let rows: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT enrollment_id, SUM(amount) FROM charges WHERE kind = 'adjustment'
         GROUP BY enrollment_id",
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().collect())
}

/// (enrolment, month, amount) of every monthly charge, oldest month first.
pub async fn monthly_lines(db: &SqlitePool) -> sqlx::Result<Vec<(i64, String, i64)>> {
    sqlx::query_as(
        "SELECT enrollment_id, month, amount FROM charges WHERE kind = 'monthly'
         ORDER BY enrollment_id, month",
    )
    .fetch_all(db)
    .await
}
