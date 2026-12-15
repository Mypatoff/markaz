//! What students paid. Never deleted: the owner cancels a payment with a reason instead.
//! A negative amount is a refund.

use std::collections::HashMap;

use sqlx::SqlitePool;
use time::Date;

#[derive(Clone, Copy, Debug, PartialEq, Eq, sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum Method {
    Cash,
    Card,
    /// A bank or app transfer (Click, Payme...).
    Transfer,
}

impl Method {
    pub const ALL: [Method; 3] = [Method::Cash, Method::Card, Method::Transfer];

    pub fn code(self) -> &'static str {
        match self {
            Method::Cash => "cash",
            Method::Card => "card",
            Method::Transfer => "transfer",
        }
    }

    pub fn from_code(code: &str) -> Option<Method> {
        Method::ALL.into_iter().find(|m| m.code() == code)
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Method::Cash => "method.cash",
            Method::Card => "method.card",
            Method::Transfer => "method.transfer",
        }
    }
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct Payment {
    pub id: i64,
    pub receipt_no: i64,
    pub student_id: i64,
    pub student_name: String,
    pub enrollment_id: i64,
    pub group_name: String,
    pub amount: i64,
    pub method: Method,
    pub note: String,
    pub taken_by: i64,
    pub taken_by_name: String,
    pub paid_at: i64,
    pub paid_on: Date,
    pub cancelled: bool,
    pub cancel_reason: String,
}

impl Payment {
    pub fn is_refund(&self) -> bool {
        self.amount < 0
    }

    /// What it adds to the day's cash: nothing when cancelled.
    pub fn counted(&self) -> i64 {
        if self.cancelled { 0 } else { self.amount }
    }
}

const SELECT: &str = "SELECT p.id, p.receipt_no, p.student_id, s.full_name AS student_name,
        p.enrollment_id, g.name AS group_name, p.amount, p.method, p.note, p.taken_by,
        u.full_name AS taken_by_name, p.paid_at, p.paid_on,
        p.cancelled_at IS NOT NULL AS cancelled, p.cancel_reason
     FROM payments p
     JOIN students s ON s.id = p.student_id
     JOIN enrollments e ON e.id = p.enrollment_id
     JOIN study_groups g ON g.id = e.group_id
     JOIN users u ON u.id = p.taken_by";

pub struct NewPayment<'a> {
    pub student_id: i64,
    pub enrollment_id: i64,
    pub amount: i64,
    pub method: Method,
    pub note: &'a str,
    pub taken_by: i64,
    pub paid_at: i64,
    pub paid_on: Date,
}

/// Saves a payment with the next receipt number. Returns the new payment's id.
pub async fn create(db: &SqlitePool, p: &NewPayment<'_>) -> sqlx::Result<i64> {
    // One statement, so two payments at the same moment cannot get the same number.
    let result = sqlx::query(
        "INSERT INTO payments (receipt_no, student_id, enrollment_id, amount, method, note, taken_by,
             paid_at, paid_on)
         SELECT COALESCE(MAX(receipt_no), 0) + 1, ?, ?, ?, ?, ?, ?, ?, ? FROM payments",
    )
    .bind(p.student_id)
    .bind(p.enrollment_id)
    .bind(p.amount)
    .bind(p.method)
    .bind(p.note)
    .bind(p.taken_by)
    .bind(p.paid_at)
    .bind(p.paid_on)
    .execute(db)
    .await?;
    Ok(result.last_insert_rowid())
}

pub async fn get(db: &SqlitePool, id: i64) -> sqlx::Result<Option<Payment>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT} WHERE p.id = ?")))
        .bind(id)
        .fetch_optional(db)
        .await
}

/// A student's payments, oldest first.
pub async fn for_student(db: &SqlitePool, student_id: i64) -> sqlx::Result<Vec<Payment>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} WHERE p.student_id = ? ORDER BY p.paid_at, p.id"
    )))
    .bind(student_id)
    .fetch_all(db)
    .await
}

/// What one person took on `day` (cancelled payments do not count).
pub async fn taken_by_on(db: &SqlitePool, user_id: i64, day: Date) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "SELECT COALESCE(SUM(amount), 0) FROM payments
         WHERE taken_by = ? AND paid_on = ? AND cancelled_at IS NULL",
    )
    .bind(user_id)
    .bind(day)
    .fetch_one(db)
    .await
}

/// The payments taken on `day`, in the order they were taken.
pub async fn on_day(db: &SqlitePool, day: Date) -> sqlx::Result<Vec<Payment>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} WHERE p.paid_on = ? ORDER BY p.paid_at, p.id"
    )))
    .bind(day)
    .fetch_all(db)
    .await
}

pub async fn cancel(
    db: &SqlitePool,
    id: i64,
    user_id: i64,
    reason: &str,
    now: i64,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE payments SET cancelled_at = ?, cancelled_by = ?, cancel_reason = ?
         WHERE id = ? AND cancelled_at IS NULL",
    )
    .bind(now)
    .bind(user_id)
    .bind(reason)
    .bind(id)
    .execute(db)
    .await?;
    Ok(())
}

/// What each enrolment has paid (cancelled payments left out, refunds taken off).
pub async fn totals_by_enrollment(db: &SqlitePool) -> sqlx::Result<HashMap<i64, i64>> {
    let rows: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT enrollment_id, SUM(amount) FROM payments WHERE cancelled_at IS NULL
         GROUP BY enrollment_id",
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().collect())
}
