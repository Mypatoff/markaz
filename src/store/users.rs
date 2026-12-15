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
    /// For role Student: which student this login belongs to.
    pub student_id: Option<i64>,
    /// A password the program made up (kept readable for the slip); `None` when someone typed it.
    pub starter_password: Option<&'a str>,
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
    /// A made-up password still in use (see `auth::password_ok`).
    pub starter_password: Option<String>,
    pub role: Role,
    pub language: Lang,
    /// The login may be used: turned on, and not the login of an archived student.
    pub active: bool,
}

/// SQL: user `u` may log in. Turned on, and a student's login only while the student is not
/// archived (so archiving stops it and restoring brings it back).
const USABLE: &str = "(u.active = 1 AND (u.student_id IS NULL OR EXISTS
        (SELECT 1 FROM students st WHERE st.id = u.student_id AND st.archived = 0)))";

/// A teacher's or student's login, for their card and their slip.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct LoginInfo {
    pub user_id: i64,
    pub login: String,
    /// The made-up password, while the person has not picked their own.
    pub starter_password: Option<String>,
    pub active: bool,
}

/// What a made-up login is for.
pub enum Owner {
    Teacher(i64),
    Student(i64),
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
        "INSERT INTO users (full_name, login, password_hash, role, language, teacher_id, student_id,
                            starter_password, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(user.full_name)
    .bind(user.login)
    .bind(user.password_hash)
    .bind(user.role)
    .bind(user.language)
    .bind(user.teacher_id)
    .bind(user.student_id)
    .bind(user.starter_password)
    .bind(now)
    .execute(db)
    .await?;
    Ok(result.last_insert_rowid())
}

/// Login names ignore upper/lower case (the column is `COLLATE NOCASE`).
pub async fn find_for_login(db: &SqlitePool, login: &str) -> sqlx::Result<Option<LoginRow>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT u.id, u.login, u.password_hash, u.starter_password, u.role, u.language,
                {USABLE} AS active
         FROM users u WHERE u.login = ?"
    )))
    .bind(login)
    .fetch_optional(db)
    .await
}

/// The stored hash and the made-up password (if still in use), to check "current password".
pub async fn stored_password(
    db: &SqlitePool,
    user_id: i64,
) -> sqlx::Result<(String, Option<String>)> {
    sqlx::query_as("SELECT password_hash, starter_password FROM users WHERE id = ?")
        .bind(user_id)
        .fetch_one(db)
        .await
}

/// A password someone typed: the made-up one (if any) is forgotten, it no longer works anyway.
pub async fn set_password_hash(db: &SqlitePool, user_id: i64, hash: &str) -> sqlx::Result<()> {
    sqlx::query("UPDATE users SET password_hash = ?, starter_password = NULL WHERE id = ?")
        .bind(hash)
        .bind(user_id)
        .execute(db)
        .await?;
    Ok(())
}

/// A new password the program makes up. It is kept readable (so its slip can be printed again)
/// and has no hash: hashing would protect nothing, and it would make "logins for everyone" slow.
/// Returns the new password.
pub async fn set_made_up_password(db: &SqlitePool, user_id: i64) -> sqlx::Result<String> {
    let password = crate::credentials::new_password();
    sqlx::query("UPDATE users SET password_hash = '', starter_password = ? WHERE id = ?")
        .bind(&password)
        .bind(user_id)
        .execute(db)
        .await?;
    Ok(password)
}

/// Makes a login for a teacher or a student, with a login made from the name (`aziz.k`,
/// `aziz.k2`...) and a made-up password. Returns the new user's id.
pub async fn create_made_up(
    db: &SqlitePool,
    owner: Owner,
    full_name: &str,
    language: Lang,
    now: i64,
) -> sqlx::Result<i64> {
    let (role, teacher_id, student_id, fallback) = match owner {
        Owner::Teacher(id) => (Role::Teacher, Some(id), None, "teacher"),
        Owner::Student(id) => (Role::Student, None, Some(id), "student"),
    };
    let base = crate::credentials::login_from_name(full_name, fallback);
    let mut tries = 0;
    loop {
        let login = free_login(db, &base).await?;
        let password = crate::credentials::new_password();
        let user = NewUser {
            full_name,
            login: &login,
            password_hash: "",
            role,
            language,
            teacher_id,
            student_id,
            starter_password: Some(&password),
        };
        match create(db, &user, now).await {
            // Someone took that login a moment ago: try the next one.
            Err(err) if super::is_unique_violation(&err) && tries < 3 => tries += 1,
            other => return other,
        }
    }
}

const LOGIN_INFO: &str =
    "SELECT u.id AS user_id, u.login, u.starter_password, u.active FROM users u";

pub async fn login_of_teacher(db: &SqlitePool, teacher_id: i64) -> sqlx::Result<Option<LoginInfo>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{LOGIN_INFO} WHERE u.teacher_id = ?"
    )))
    .bind(teacher_id)
    .fetch_optional(db)
    .await
}

pub async fn login_of_student(db: &SqlitePool, student_id: i64) -> sqlx::Result<Option<LoginInfo>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{LOGIN_INFO} WHERE u.student_id = ?"
    )))
    .bind(student_id)
    .fetch_optional(db)
    .await
}

/// Students (not archived) who have no login yet: id and name.
pub async fn students_without_login(db: &SqlitePool) -> sqlx::Result<Vec<(i64, String)>> {
    sqlx::query_as(
        "SELECT s.id, s.full_name FROM students s
         WHERE s.archived = 0 AND NOT EXISTS (SELECT 1 FROM users u WHERE u.student_id = s.id)
         ORDER BY s.id",
    )
    .fetch_all(db)
    .await
}

/// Keeps the name on a login in step with the student's or teacher's card.
pub async fn rename(db: &SqlitePool, owner: Owner, full_name: &str) -> sqlx::Result<()> {
    let (column, id) = match owner {
        Owner::Teacher(id) => ("teacher_id", id),
        Owner::Student(id) => ("student_id", id),
    };
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE users SET full_name = ? WHERE {column} = ?"
    )))
    .bind(full_name)
    .bind(id)
    .execute(db)
    .await?;
    Ok(())
}

/// The first of `aziz.k`, `aziz.k2`, `aziz.k3`... that nobody has.
pub async fn free_login<'e, E>(db: E, base: &str) -> sqlx::Result<String>
where
    E: SqliteExecutor<'e> + Copy,
{
    for login in crate::credentials::candidates(base) {
        let taken: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users WHERE login = ?)")
            .bind(&login)
            .fetch_one(db)
            .await?;
        if !taken {
            return Ok(login);
        }
    }
    unreachable!("candidates never end")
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
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT u.id, u.full_name, u.login, u.role, u.language, u.teacher_id, u.student_id,
                s.token_hash
         FROM sessions s JOIN users u ON u.id = s.user_id
         WHERE s.token_hash = ? AND s.expires_at > ? AND {USABLE}"
    )))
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

/// Everyone except students (they are on the students' pages), owner first, then by name.
pub async fn list(db: &SqlitePool) -> sqlx::Result<Vec<UserRow>> {
    sqlx::query_as(
        "SELECT u.id, u.full_name, u.login, u.role, u.active, t.full_name AS teacher_name
         FROM users u LEFT JOIN teachers t ON t.id = u.teacher_id
         WHERE u.role <> 'student'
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
