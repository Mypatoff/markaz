//! Users and their login sessions.

use sqlx::{SqliteExecutor, SqlitePool};

use crate::auth::{CurrentUser, Role, SESSION_DAYS};
use crate::i18n::Lang;

pub struct NewUser<'a> {
    pub full_name: &'a str,
    pub login: &'a str,
    /// Already hashed (see `auth::hash_password`).
    pub password_hash: &'a str,
    pub role: Role,
    pub language: Lang,
    /// For role Teacher: which teacher this login belongs to.
    pub teacher_id: Option<i64>,
}

/// One row of the Users page.
#[derive(sqlx::FromRow)]
pub struct UserRow {
    pub id: i64,
    pub full_name: String,
    pub login: String,
    pub role: Role,
    pub active: bool,
    pub teacher_name: Option<String>,
}

impl UserRow {
    pub fn is_owner(&self) -> bool {
        self.role == Role::Owner
    }
}

/// What the login form needs to check a password.
#[derive(sqlx::FromRow)]
pub struct LoginRow {
    pub id: i64,
    pub login: String,
    pub password_hash: String,
    pub role: Role,
    pub language: Lang,
    pub active: bool,
}

pub async fn count<'e>(db: impl SqliteExecutor<'e>) -> sqlx::Result<i64> {
    sqlx::query_scalar("SELECT COUNT(*) FROM users")
        .fetch_one(db)
        .await
}

pub async fn create<'e>(
    db: impl SqliteExecutor<'e>,
    user: &NewUser<'_>,
    now: i64,
) -> sqlx::Result<i64> {
    let result = sqlx::query(
        "INSERT INTO users (full_name, login, password_hash, role, language, teacher_id, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(user.full_name)
    .bind(user.login)
    .bind(user.password_hash)
    .bind(user.role)
    .bind(user.language)
    .bind(user.teacher_id)
    .bind(now)
    .execute(db)
    .await?;
    Ok(result.last_insert_rowid())
}

/// Login names ignore upper/lower case (the column is `COLLATE NOCASE`).
pub async fn find_for_login(db: &SqlitePool, login: &str) -> sqlx::Result<Option<LoginRow>> {
    sqlx::query_as(
        "SELECT id, login, password_hash, role, language, active FROM users WHERE login = ?",
    )
    .bind(login)
    .fetch_optional(db)
    .await
}

pub async fn password_hash(db: &SqlitePool, user_id: i64) -> sqlx::Result<String> {
    sqlx::query_scalar("SELECT password_hash FROM users WHERE id = ?")
        .bind(user_id)
        .fetch_one(db)
        .await
}

pub async fn set_password_hash(db: &SqlitePool, user_id: i64, hash: &str) -> sqlx::Result<()> {
    sqlx::query("UPDATE users SET password_hash = ? WHERE id = ?")
        .bind(hash)
        .bind(user_id)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn set_language(db: &SqlitePool, user_id: i64, lang: Lang) -> sqlx::Result<()> {
    sqlx::query("UPDATE users SET language = ? WHERE id = ?")
        .bind(lang)
        .bind(user_id)
        .execute(db)
        .await?;
    Ok(())
}

// ---------------------------------------------------------------------------------- sessions

pub async fn create_session<'e>(
    db: impl SqliteExecutor<'e>,
    token_hash: &str,
    user_id: i64,
    now: i64,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO sessions (token_hash, user_id, created_at, expires_at) VALUES (?, ?, ?, ?)",
    )
    .bind(token_hash)
    .bind(user_id)
    .bind(now)
    .bind(now + SESSION_DAYS * 24 * 60 * 60)
    .execute(db)
    .await?;
    Ok(())
}

/// The active user behind a session that has not expired.
pub async fn by_session(
    db: &SqlitePool,
    token_hash: &str,
    now: i64,
) -> sqlx::Result<Option<CurrentUser>> {
    sqlx::query_as(
        "SELECT u.id, u.full_name, u.login, u.role, u.language, u.teacher_id, s.token_hash
         FROM sessions s JOIN users u ON u.id = s.user_id
         WHERE s.token_hash = ? AND s.expires_at > ? AND u.active = 1",
    )
    .bind(token_hash)
    .bind(now)
    .fetch_optional(db)
    .await
}

pub async fn delete_session(db: &SqlitePool, token_hash: &str) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM sessions WHERE token_hash = ?")
        .bind(token_hash)
        .execute(db)
        .await?;
    Ok(())
}

/// After a password change: log out every other phone or browser of this user.
pub async fn delete_other_sessions(
    db: &SqlitePool,
    user_id: i64,
    keep_token_hash: &str,
) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM sessions WHERE user_id = ? AND token_hash <> ?")
        .bind(user_id)
        .bind(keep_token_hash)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn delete_expired_sessions(db: &SqlitePool, now: i64) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM sessions WHERE expires_at <= ?")
        .bind(now)
        .execute(db)
        .await?;
    Ok(())
}

/// Everyone, owner first, then by name.
pub async fn list(db: &SqlitePool) -> sqlx::Result<Vec<UserRow>> {
    sqlx::query_as(
        "SELECT u.id, u.full_name, u.login, u.role, u.active, t.full_name AS teacher_name
         FROM users u LEFT JOIN teachers t ON t.id = u.teacher_id
         ORDER BY u.role = 'owner' DESC, u.active DESC, u.full_name COLLATE NOCASE",
    )
    .fetch_all(db)
    .await
}

pub async fn get_row(db: &SqlitePool, id: i64) -> sqlx::Result<Option<UserRow>> {
    sqlx::query_as(
        "SELECT u.id, u.full_name, u.login, u.role, u.active, t.full_name AS teacher_name
         FROM users u LEFT JOIN teachers t ON t.id = u.teacher_id WHERE u.id = ?",
    )
    .bind(id)
    .fetch_optional(db)
    .await
}

/// Turning a user off also logs them out everywhere.
pub async fn set_active(db: &SqlitePool, user_id: i64, active: bool) -> sqlx::Result<()> {
    let mut tx = db.begin().await?;
    sqlx::query("UPDATE users SET active = ? WHERE id = ?")
        .bind(active)
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    if !active {
        sqlx::query("DELETE FROM sessions WHERE user_id = ?")
            .bind(user_id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await
}

/// After the owner sets someone's password: that person logs in again everywhere.
pub async fn delete_all_sessions(db: &SqlitePool, user_id: i64) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM sessions WHERE user_id = ?")
        .bind(user_id)
        .execute(db)
        .await?;
    Ok(())
}

/// The teacher behind a teacher's login.
pub async fn teacher_id_of(db: &SqlitePool, user_id: i64) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar("SELECT teacher_id FROM users WHERE id = ?")
        .bind(user_id)
        .fetch_one(db)
        .await
}
