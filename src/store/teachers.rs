//! Teachers, how they are paid, and their login (if they have one).

use serde::Deserialize;
use sqlx::SqlitePool;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum PayKind {
    /// `pay_value` % of the payments collected for the teacher's groups.
    Percent,
    /// `pay_value` so'm for every lesson held.
    PerLesson,
}

impl PayKind {
    pub fn code(self) -> &'static str {
        match self {
            PayKind::Percent => "percent",
            PayKind::PerLesson => "per_lesson",
        }
    }

    pub fn from_code(code: &str) -> Option<PayKind> {
        match code {
            "percent" => Some(PayKind::Percent),
            "per_lesson" => Some(PayKind::PerLesson),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct Teacher {
    pub id: i64,
    pub full_name: String,
    pub phone: String,
    pub pay_kind: PayKind,
    pub pay_value: i64,
    pub active: bool,
    /// The login of the teacher's user account, if one was made.
    pub login: Option<String>,
}

impl Teacher {
    pub fn is_percent(&self) -> bool {
        self.pay_kind == PayKind::Percent
    }
}

pub struct TeacherInput<'a> {
    pub full_name: &'a str,
    pub phone: &'a str,
    pub pay_kind: PayKind,
    pub pay_value: i64,
    pub active: bool,
}

const SELECT: &str = "SELECT t.id, t.full_name, t.phone, t.pay_kind, t.pay_value, t.active, u.login
     FROM teachers t LEFT JOIN users u ON u.teacher_id = t.id";

/// All teachers, active ones first.
pub async fn list(db: &SqlitePool) -> sqlx::Result<Vec<Teacher>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} ORDER BY t.active DESC, t.full_name COLLATE NOCASE"
    )))
    .fetch_all(db)
    .await
}

pub async fn get(db: &SqlitePool, id: i64) -> sqlx::Result<Option<Teacher>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT} WHERE t.id = ?")))
        .bind(id)
        .fetch_optional(db)
        .await
}

pub async fn create(db: &SqlitePool, t: &TeacherInput<'_>, now: i64) -> sqlx::Result<i64> {
    let result = sqlx::query(
        "INSERT INTO teachers (full_name, phone, pay_kind, pay_value, active, created_at)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(t.full_name)
    .bind(t.phone)
    .bind(t.pay_kind)
    .bind(t.pay_value)
    .bind(t.active)
    .bind(now)
    .execute(db)
    .await?;
    Ok(result.last_insert_rowid())
}

pub async fn update(db: &SqlitePool, id: i64, t: &TeacherInput<'_>) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE teachers SET full_name = ?, phone = ?, pay_kind = ?, pay_value = ?, active = ?
         WHERE id = ?",
    )
    .bind(t.full_name)
    .bind(t.phone)
    .bind(t.pay_kind)
    .bind(t.pay_value)
    .bind(t.active)
    .bind(id)
    .execute(db)
    .await?;
    Ok(())
}
