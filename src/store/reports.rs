//! Totals for the dashboard and the owner's reports. Everything here only reads.

use sqlx::SqlitePool;
use time::Date;

/// Money taken for one group in a period (cancelled payments left out, refunds taken off).
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct GroupIncome {
    pub group_id: i64,
    pub group_name: String,
    pub course_name: String,
    pub teacher_id: i64,
    pub teacher_name: String,
    pub amount: i64,
    pub payments: i64,
}

/// Income per group from `from` to `to`, the biggest first. Groups with no payments are left out.
pub async fn income_by_group(
    db: &SqlitePool,
    from: Date,
    to: Date,
) -> sqlx::Result<Vec<GroupIncome>> {
    sqlx::query_as(
        "SELECT g.id AS group_id, g.name AS group_name, c.name AS course_name,
                g.teacher_id, t.full_name AS teacher_name,
                SUM(p.amount) AS amount, COUNT(p.id) AS payments
         FROM payments p
         JOIN enrollments e ON e.id = p.enrollment_id
         JOIN study_groups g ON g.id = e.group_id
         JOIN courses c ON c.id = g.course_id
         JOIN teachers t ON t.id = g.teacher_id
         WHERE p.cancelled_at IS NULL AND p.paid_on BETWEEN ? AND ?
         GROUP BY g.id
         ORDER BY amount DESC, g.name COLLATE NOCASE",
    )
    .bind(from)
    .bind(to)
    .fetch_all(db)
    .await
}

/// (`YYYY-MM`, income) for the months from `from` to `to` that had any payments.
pub async fn income_by_month(
    db: &SqlitePool,
    from: Date,
    to: Date,
) -> sqlx::Result<Vec<(String, i64)>> {
    sqlx::query_as(
        "SELECT substr(paid_on, 1, 7) AS month, SUM(amount)
         FROM payments WHERE cancelled_at IS NULL AND paid_on BETWEEN ? AND ?
         GROUP BY month ORDER BY month",
    )
    .bind(from)
    .bind(to)
    .fetch_all(db)
    .await
}

/// (method, income, payments) from `from` to `to`.
pub async fn income_by_method(
    db: &SqlitePool,
    from: Date,
    to: Date,
) -> sqlx::Result<Vec<(crate::store::payments::Method, i64, i64)>> {
    sqlx::query_as(
        "SELECT method, SUM(amount), COUNT(*)
         FROM payments WHERE cancelled_at IS NULL AND paid_on BETWEEN ? AND ?
         GROUP BY method",
    )
    .bind(from)
    .bind(to)
    .fetch_all(db)
    .await
}

/// Everything charged for a month (`YYYY-MM`), monthly charges and adjustments.
pub async fn charged_for_month(db: &SqlitePool, month: &str) -> sqlx::Result<i64> {
    sqlx::query_scalar("SELECT COALESCE(SUM(amount), 0) FROM charges WHERE month = ?")
        .bind(month)
        .fetch_one(db)
        .await
}

/// A group's lessons and marks in a period.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct GroupAttendance {
    pub group_id: i64,
    pub group_name: String,
    pub teacher_id: i64,
    pub teacher_name: String,
    pub active: bool,
    /// Lessons held: not cancelled, with at least one mark.
    pub held: i64,
    pub cancelled: i64,
    pub marks: i64,
    /// Marks "present" or "late".
    pub came: i64,
    pub absent: i64,
}

impl GroupAttendance {
    /// Share of marks where the student came, in whole percent.
    pub fn percent(&self) -> i64 {
        if self.marks == 0 {
            0
        } else {
            self.came * 100 / self.marks
        }
    }
}

/// Lessons and marks of every group from `from` to `to`, by name. Finished groups without
/// lessons in the period are left out.
pub async fn attendance_by_group(
    db: &SqlitePool,
    from: Date,
    to: Date,
) -> sqlx::Result<Vec<GroupAttendance>> {
    let rows: Vec<GroupAttendance> = sqlx::query_as(
        "SELECT g.id AS group_id, g.name AS group_name, g.teacher_id, t.full_name AS teacher_name,
            g.status = 'active' AS active,
            (SELECT COUNT(*) FROM lessons l WHERE l.group_id = g.id AND l.cancelled = 0
               AND l.day BETWEEN ?1 AND ?2
               AND EXISTS (SELECT 1 FROM attendance a WHERE a.lesson_id = l.id)) AS held,
            (SELECT COUNT(*) FROM lessons l WHERE l.group_id = g.id AND l.cancelled = 1
               AND l.day BETWEEN ?1 AND ?2) AS cancelled,
            (SELECT COUNT(*) FROM attendance a JOIN lessons l ON l.id = a.lesson_id
              WHERE l.group_id = g.id AND l.cancelled = 0 AND l.day BETWEEN ?1 AND ?2) AS marks,
            (SELECT COUNT(*) FROM attendance a JOIN lessons l ON l.id = a.lesson_id
              WHERE l.group_id = g.id AND l.cancelled = 0 AND l.day BETWEEN ?1 AND ?2
                AND a.status IN ('present', 'late')) AS came,
            (SELECT COUNT(*) FROM attendance a JOIN lessons l ON l.id = a.lesson_id
              WHERE l.group_id = g.id AND l.cancelled = 0 AND l.day BETWEEN ?1 AND ?2
                AND a.status = 'absent') AS absent
         FROM study_groups g JOIN teachers t ON t.id = g.teacher_id
         ORDER BY g.name COLLATE NOCASE",
    )
    .bind(from)
    .bind(to)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .filter(|r| r.active || r.held > 0 || r.cancelled > 0)
        .collect())
}

/// How many different students are in at least one group on `day`.
pub async fn active_students_on(db: &SqlitePool, day: Date) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "SELECT COUNT(DISTINCT student_id) FROM enrollments
         WHERE joined_on <= ? AND (left_on IS NULL OR left_on >= ?)",
    )
    .bind(day)
    .bind(day)
    .fetch_one(db)
    .await
}

/// Students whose very first group started from `from` to `to` (new to the centre).
pub async fn new_students_between(db: &SqlitePool, from: Date, to: Date) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "SELECT COUNT(*) FROM (
            SELECT student_id, MIN(joined_on) AS first_day FROM enrollments GROUP BY student_id
         ) WHERE first_day BETWEEN ? AND ?",
    )
    .bind(from)
    .bind(to)
    .fetch_one(db)
    .await
}

/// Students who left their last group from `from` to `to` and are in no group after it.
pub async fn students_who_left_between(db: &SqlitePool, from: Date, to: Date) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "SELECT COUNT(*) FROM (
            SELECT student_id, MAX(COALESCE(left_on, '9999-12-31')) AS last_day
            FROM enrollments GROUP BY student_id
         ) WHERE last_day BETWEEN ? AND ?",
    )
    .bind(from)
    .bind(to)
    .fetch_one(db)
    .await
}

/// Lessons held (not cancelled, with marks) per teacher from `from` to `to`: (teacher, lessons).
pub async fn lessons_held_by_teacher(
    db: &SqlitePool,
    from: Date,
    to: Date,
) -> sqlx::Result<Vec<(i64, i64)>> {
    sqlx::query_as(
        "SELECT g.teacher_id, COUNT(*)
         FROM lessons l JOIN study_groups g ON g.id = l.group_id
         WHERE l.cancelled = 0 AND l.day BETWEEN ? AND ?
           AND EXISTS (SELECT 1 FROM attendance a WHERE a.lesson_id = l.id)
         GROUP BY g.teacher_id",
    )
    .bind(from)
    .bind(to)
    .fetch_all(db)
    .await
}
