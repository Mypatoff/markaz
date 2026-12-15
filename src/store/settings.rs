//! The centre's settings: one row, created by the first-run setup.

use sqlx::{SqliteExecutor, SqlitePool};

use crate::i18n::Lang;

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct Settings {
    pub centre_name: String,
    /// The language for people who have not logged in or picked one yet.
    pub language: Lang,
    /// Label shown after sums, for example "so'm".
    pub currency: String,
    /// Prorated fees are rounded to this (phase 4).
    pub rounding_step: i64,
    /// Teachers may record payments for their own groups' students from their phones.
    pub teachers_take_payments: bool,
}

/// `None` until the first-run setup has been done.
pub async fn get(db: &SqlitePool) -> sqlx::Result<Option<Settings>> {
    sqlx::query_as(
        "SELECT centre_name, language, currency, rounding_step, teachers_take_payments
         FROM settings WHERE id = 1",
    )
    .fetch_optional(db)
    .await
}

pub async fn create<'e>(db: impl SqliteExecutor<'e>, s: &Settings) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO settings (id, centre_name, language, currency, rounding_step)
         VALUES (1, ?, ?, ?, ?)",
    )
    .bind(&s.centre_name)
    .bind(s.language)
    .bind(&s.currency)
    .bind(s.rounding_step)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn save(db: &SqlitePool, s: &Settings) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE settings SET centre_name = ?, language = ?, currency = ?, rounding_step = ?,
             teachers_take_payments = ?
         WHERE id = 1",
    )
    .bind(&s.centre_name)
    .bind(s.language)
    .bind(&s.currency)
    .bind(s.rounding_step)
    .bind(s.teachers_take_payments)
    .execute(db)
    .await?;
    Ok(())
}

/// How far a new centre has got with setting up, for the owner's "Getting started" list.
#[derive(sqlx::FromRow)]
pub struct SetupProgress {
    pub courses: i64,
    pub rooms: i64,
    pub teachers: i64,
    pub groups: i64,
    pub students: i64,
    /// Teachers (in use) who have no login yet.
    pub teachers_without_login: i64,
    pub hidden: bool,
}

pub async fn setup_progress(db: &SqlitePool) -> sqlx::Result<SetupProgress> {
    sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM courses) AS courses,
                (SELECT COUNT(*) FROM rooms) AS rooms,
                (SELECT COUNT(*) FROM teachers WHERE active = 1) AS teachers,
                (SELECT COUNT(*) FROM study_groups) AS groups,
                (SELECT COUNT(*) FROM students) AS students,
                (SELECT COUNT(*) FROM teachers t WHERE t.active = 1
                   AND NOT EXISTS (SELECT 1 FROM users u WHERE u.teacher_id = t.id))
                    AS teachers_without_login,
                (SELECT checklist_hidden FROM settings WHERE id = 1) AS hidden",
    )
    .fetch_one(db)
    .await
}

pub async fn hide_checklist(db: &SqlitePool) -> sqlx::Result<()> {
    sqlx::query("UPDATE settings SET checklist_hidden = 1 WHERE id = 1")
        .execute(db)
        .await?;
    Ok(())
}
