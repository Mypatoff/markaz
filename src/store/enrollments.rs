//! Who is in which group, from when to when, and with what discount.
//! `joined_on` is the first day in the group; `left_on` the last day (NULL while still in it).

use serde::Deserialize;
use sqlx::SqlitePool;
use time::Date;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum DiscountKind {
    None,
    /// `discount_value` % off the group's price.
    Percent,
    /// `discount_value` so'm off every month.
    Fixed,
}

impl DiscountKind {
    pub fn code(self) -> &'static str {
        match self {
            DiscountKind::None => "none",
            DiscountKind::Percent => "percent",
            DiscountKind::Fixed => "fixed",
        }
    }

    pub fn from_code(code: &str) -> Option<DiscountKind> {
        match code {
            "none" => Some(DiscountKind::None),
            "percent" => Some(DiscountKind::Percent),
            "fixed" => Some(DiscountKind::Fixed),
            _ => None,
        }
    }
}

/// An enrolment with the names needed to show it.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct Enrollment {
    pub id: i64,
    pub student_id: i64,
    pub student_name: String,
    pub student_phone: String,
    pub parent_phone: String,
    pub group_id: i64,
    pub group_name: String,
    pub course_name: String,
    pub teacher_id: i64,
    pub teacher_name: String,
    pub monthly_price: i64,
    pub weekdays: i64,
    pub start_minute: i64,
    pub length_minutes: i64,
    pub group_start: Date,
    pub group_end: Option<Date>,
    pub joined_on: Date,
    pub left_on: Option<Date>,
    pub discount_kind: DiscountKind,
    pub discount_value: i64,
}

impl Enrollment {
    /// Still in the group on `day` or later (also true before the first day).
    pub fn is_current(&self, day: Date) -> bool {
        self.left_on.is_none_or(|left| left >= day)
    }

    pub fn has_discount(&self) -> bool {
        self.discount_kind != DiscountKind::None && self.discount_value > 0
    }

    pub fn is_percent(&self) -> bool {
        self.discount_kind == DiscountKind::Percent
    }

    /// What the fee rules need to know about this enrolment.
    pub fn period(&self) -> Option<crate::billing::Period> {
        Some(crate::billing::Period {
            weekdays: crate::schedule::Weekdays::from_bits(self.weekdays)?,
            group_start: self.group_start,
            group_end: self.group_end,
            joined_on: self.joined_on,
            left_on: self.left_on,
        })
    }

    /// The month's full price after this student's discount.
    pub fn base_price(&self) -> i64 {
        crate::billing::discounted_price(
            self.monthly_price,
            self.discount_kind,
            self.discount_value,
        )
    }
}

const SELECT: &str = "SELECT e.id, e.student_id, s.full_name AS student_name,
        s.phone AS student_phone, s.parent_phone, e.group_id, g.name AS group_name,
        c.name AS course_name, g.teacher_id, t.full_name AS teacher_name, g.monthly_price, g.weekdays,
        g.start_minute, g.length_minutes, g.start_date AS group_start, g.end_date AS group_end,
        e.joined_on, e.left_on, e.discount_kind, e.discount_value
     FROM enrollments e
     JOIN students s ON s.id = e.student_id
     JOIN study_groups g ON g.id = e.group_id
     JOIN courses c ON c.id = g.course_id
     JOIN teachers t ON t.id = g.teacher_id";

/// A student's groups: the current ones first, then the past ones, newest first.
pub async fn for_student(db: &SqlitePool, student_id: i64) -> sqlx::Result<Vec<Enrollment>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} WHERE e.student_id = ?
         ORDER BY e.left_on IS NOT NULL, e.left_on DESC, e.joined_on DESC"
    )))
    .bind(student_id)
    .fetch_all(db)
    .await
}

/// The students in a group now or joining later, by name.
pub async fn current_in_group(
    db: &SqlitePool,
    group_id: i64,
    today: Date,
) -> sqlx::Result<Vec<Enrollment>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} WHERE e.group_id = ? AND (e.left_on IS NULL OR e.left_on >= ?)
         ORDER BY s.full_name COLLATE NOCASE"
    )))
    .bind(group_id)
    .bind(today)
    .fetch_all(db)
    .await
}

pub async fn get(db: &SqlitePool, id: i64) -> sqlx::Result<Option<Enrollment>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT} WHERE e.id = ?")))
        .bind(id)
        .fetch_optional(db)
        .await
}

/// Fails with a UNIQUE violation when the student is already in the group.
pub async fn create(
    db: &SqlitePool,
    student_id: i64,
    group_id: i64,
    joined_on: Date,
    now: i64,
) -> sqlx::Result<i64> {
    let result = sqlx::query(
        "INSERT INTO enrollments (student_id, group_id, joined_on, created_at) VALUES (?, ?, ?, ?)",
    )
    .bind(student_id)
    .bind(group_id)
    .bind(joined_on)
    .bind(now)
    .execute(db)
    .await?;
    Ok(result.last_insert_rowid())
}

pub async fn set_left_on(db: &SqlitePool, id: i64, left_on: Date) -> sqlx::Result<()> {
    sqlx::query("UPDATE enrollments SET left_on = ? WHERE id = ?")
        .bind(left_on)
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

/// Moves a student to another group from `day`: the old group ends on the day before, the new
/// one starts on `day`. Both happen or neither.
pub async fn move_to(
    db: &SqlitePool,
    enrollment_id: i64,
    student_id: i64,
    new_group_id: i64,
    day: Date,
    now: i64,
) -> sqlx::Result<i64> {
    let last_day = day.previous_day().expect("a real date has a day before it");
    let mut tx = db.begin().await?;
    sqlx::query("UPDATE enrollments SET left_on = ? WHERE id = ?")
        .bind(last_day)
        .bind(enrollment_id)
        .execute(&mut *tx)
        .await?;
    let result = sqlx::query(
        "INSERT INTO enrollments (student_id, group_id, joined_on, created_at) VALUES (?, ?, ?, ?)",
    )
    .bind(student_id)
    .bind(new_group_id)
    .bind(day)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(result.last_insert_rowid())
}

pub async fn set_discount(
    db: &SqlitePool,
    id: i64,
    kind: DiscountKind,
    value: i64,
) -> sqlx::Result<()> {
    sqlx::query("UPDATE enrollments SET discount_kind = ?, discount_value = ? WHERE id = ?")
        .bind(kind)
        .bind(if kind == DiscountKind::None { 0 } else { value })
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

/// The students in a group on `day` (joined on or before it, not left before it), by name.
pub async fn in_group_on(
    db: &SqlitePool,
    group_id: i64,
    day: Date,
) -> sqlx::Result<Vec<Enrollment>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} WHERE e.group_id = ? AND e.joined_on <= ? AND (e.left_on IS NULL OR e.left_on >= ?)
         ORDER BY s.full_name COLLATE NOCASE"
    )))
    .bind(group_id)
    .bind(day)
    .bind(day)
    .fetch_all(db)
    .await
}

/// The enrolments of a group that overlap `from`..=`to`, by name (for the month grid).
pub async fn in_group_between(
    db: &SqlitePool,
    group_id: i64,
    from: Date,
    to: Date,
) -> sqlx::Result<Vec<Enrollment>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} WHERE e.group_id = ? AND e.joined_on <= ? AND (e.left_on IS NULL OR e.left_on >= ?)
         ORDER BY s.full_name COLLATE NOCASE, e.joined_on"
    )))
    .bind(group_id)
    .bind(to)
    .bind(from)
    .fetch_all(db)
    .await
}

/// How many students each group has on `day`: (group, count).
pub async fn counts_on(db: &SqlitePool, day: Date) -> sqlx::Result<Vec<(i64, i64)>> {
    sqlx::query_as(
        "SELECT group_id, COUNT(*) FROM enrollments
         WHERE joined_on <= ? AND (left_on IS NULL OR left_on >= ?)
         GROUP BY group_id",
    )
    .bind(day)
    .bind(day)
    .fetch_all(db)
    .await
}

/// Every enrolment there is (for making the monthly charges and the debtors list).
pub async fn all(db: &SqlitePool) -> sqlx::Result<Vec<Enrollment>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} ORDER BY s.full_name COLLATE NOCASE, e.joined_on"
    )))
    .fetch_all(db)
    .await
}
