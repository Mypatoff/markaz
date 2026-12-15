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
