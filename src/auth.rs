//! Passwords, login sessions, the wrong-password guard, and the extractors that let a handler
//! say who may call it: `CurrentUser` (anyone logged in), `RequireOwner`, `RequireStaff`
//! (owner or reception), `RequireTeacher` and `RequireStudent`. A handler that takes a bare
//! `CurrentUser` must itself decide what each role may see (a student must never reach the desk).

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use argon2::Argon2;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::response::{IntoResponse, Redirect, Response};
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::i18n::Lang;
use crate::state::AppState;
use crate::store;
use crate::web::forbidden;

pub const SESSION_COOKIE: &str = "markaz_session";
/// Teachers use phones: a long session means they do not log in every day.
pub const SESSION_DAYS: i64 = 30;

// ---------------------------------------------------------------------------------- roles

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum Role {
    Owner,
    Reception,
    Teacher,
    /// A student, or their parent, looking at the student's own page (`/me`).
    Student,
}

impl Role {
    /// The i18n key of the role's name.
    pub fn label_key(self) -> &'static str {
        match self {
            Role::Owner => "role.owner",
            Role::Reception => "role.reception",
            Role::Teacher => "role.teacher",
            Role::Student => "role.student",
        }
    }

    /// Where this role lands after logging in.
    pub fn home(self) -> &'static str {
        match self {
            Role::Teacher => "/t",
            Role::Student => "/me",
            Role::Owner | Role::Reception => "/dashboard",
        }
    }
}

// ---------------------------------------------------------------------------------- passwords

pub const MIN_PASSWORD_LEN: usize = 6;

/// Hashes a password with argon2id. Slow on purpose (tens of milliseconds): call it through
/// `tokio::task::spawn_blocking`, as `hash_password_async` does.
pub fn hash_password(password: &str) -> anyhow::Result<String> {
    let hash = Argon2::default()
        .hash_password(password.as_bytes())
        .map_err(|err| anyhow::anyhow!("cannot hash a password: {err}"))?;
    Ok(hash.to_string())
}

pub fn verify_password(password: &str, stored_hash: &str) -> bool {
    match PasswordHash::new(stored_hash) {
        Ok(parsed) => Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok(),
        Err(_) => false,
    }
}

pub async fn hash_password_async(password: String) -> anyhow::Result<String> {
    tokio::task::spawn_blocking(move || hash_password(&password)).await?
}

pub async fn verify_password_async(password: String, stored_hash: String) -> bool {
    tokio::task::spawn_blocking(move || verify_password(&password, &stored_hash))
        .await
        .unwrap_or(false)
}

/// The password check at login and for "current password". A made-up password (kept readable,
/// see `store::users::set_made_up_password`) is compared as text; one the person picked is
/// checked against its argon2 hash. Both take about as long, so timing tells nothing.
pub async fn password_ok(password: String, stored_hash: String, starter: Option<String>) -> bool {
    match starter {
        Some(starter) => {
            let same = same_text(&password, &starter);
            waste_time_like_a_password_check(password).await;
            same
        }
        None => verify_password_async(password, stored_hash).await,
    }
}

/// Compares without stopping at the first different letter.
fn same_text(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

/// Checked when the login name does not exist, so a wrong name takes as long as a wrong
/// password and nobody can tell which logins exist by timing the answer.
static DUMMY_HASH: LazyLock<String> =
    LazyLock::new(|| hash_password("not a real password").expect("argon2 works"));

pub async fn waste_time_like_a_password_check(password: String) {
    let dummy = DUMMY_HASH.clone();
    verify_password_async(password, dummy).await;
}

// ---------------------------------------------------------------------------------- sessions

/// A new random session token (what the browser keeps) and its hash (what the database keeps).
pub fn new_session_token() -> (String, String) {
    let bytes: [u8; 32] = rand::random();
    let token = hex::encode(bytes);
    let hash = hash_token(&token);
    (token, hash)
}

pub fn hash_token(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

pub fn session_cookie(token: String) -> Cookie<'static> {
    Cookie::build((SESSION_COOKIE, token))
        .path("/")
        .http_only(true)
        .same_site(SameSite::Strict)
        .max_age(time::Duration::days(SESSION_DAYS))
        .build()
}

pub fn removal_cookie() -> Cookie<'static> {
    Cookie::build((SESSION_COOKIE, "")).path("/").build()
}

// ---------------------------------------------------------------------------------- wrong passwords

pub const MAX_FAILURES: u32 = 5;
pub const FAILURE_WINDOW_SECS: i64 = 15 * 60;
pub const LOCK_SECS: i64 = 60;

/// Counts wrong passwords per login name (in memory; a restart forgets them, which is fine).
/// After `MAX_FAILURES` within `FAILURE_WINDOW_SECS` that login must wait `LOCK_SECS`.
#[derive(Default)]
pub struct LoginGuard {
    entries: Mutex<HashMap<String, Failures>>,
}

#[derive(Clone, Copy)]
struct Failures {
    count: u32,
    first_at: i64,
    locked_until: i64,
}

impl LoginGuard {
    /// `Err(seconds)` while the login has to wait.
    pub fn check(&self, login: &str, now: i64) -> Result<(), i64> {
        let entries = self.entries.lock().unwrap();
        match entries.get(&login.to_lowercase()) {
            Some(f) if f.locked_until > now => Err(f.locked_until - now),
            _ => Ok(()),
        }
    }

    pub fn failed(&self, login: &str, now: i64) {
        let mut entries = self.entries.lock().unwrap();
        let f = entries.entry(login.to_lowercase()).or_insert(Failures {
            count: 0,
            first_at: now,
            locked_until: 0,
        });
        if now - f.first_at > FAILURE_WINDOW_SECS {
            f.count = 0;
            f.first_at = now;
        }
        f.count += 1;
        if f.count >= MAX_FAILURES {
            f.locked_until = now + LOCK_SECS;
            f.count = 0;
            f.first_at = now;
        }
    }

    pub fn succeeded(&self, login: &str) {
        self.entries.lock().unwrap().remove(&login.to_lowercase());
    }
}

// ---------------------------------------------------------------------------------- extractors

/// The logged-in user. A handler that takes this argument is only reached with a valid session;
/// without one the browser is sent to the login page.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct CurrentUser {
    pub id: i64,
    pub full_name: String,
    pub login: String,
    pub role: Role,
    pub language: Lang,
    /// For a teacher's login: which teacher it is.
    pub teacher_id: Option<i64>,
    /// For a student's login: which student it is.
    pub student_id: Option<i64>,
    /// Hash of this request's session token, so logging out can end exactly this session.
    pub token_hash: String,
}

impl FromRequestParts<AppState> for CurrentUser {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        // Several extractors in one request look the user up only once.
        if let Some(user) = parts.extensions.get::<CurrentUser>() {
            return Ok(user.clone());
        }
        let jar = CookieJar::from_headers(&parts.headers);
        let Some(token) = jar.get(SESSION_COOKIE).map(|c| c.value().to_owned()) else {
            return Err(Redirect::to("/login").into_response());
        };
        let found =
            store::users::by_session(&state.db, &hash_token(&token), state.now_unix()).await;
        match found {
            Ok(Some(user)) => {
                parts.extensions.insert(user.clone());
                Ok(user)
            }
            Ok(None) => Err(Redirect::to("/login").into_response()),
            Err(err) => Err(crate::error::AppError::from(err).into_response()),
        }
    }
}

/// Only the owner.
pub struct RequireOwner(pub CurrentUser);

/// Owner or reception: the people at the desk.
pub struct RequireStaff(pub CurrentUser);

/// Only teachers (the phone pages under `/t`).
pub struct RequireTeacher(pub CurrentUser);

/// Only a student's login (the page under `/me`), with the student's id.
pub struct RequireStudent(pub CurrentUser, pub i64);

async fn require(
    parts: &mut Parts,
    state: &AppState,
    allowed: &[Role],
) -> Result<CurrentUser, Response> {
    let user = CurrentUser::from_request_parts(parts, state).await?;
    if allowed.contains(&user.role) {
        Ok(user)
    } else {
        Err(forbidden(state, &user).await)
    }
}

impl FromRequestParts<AppState> for RequireOwner {
    type Rejection = Response;
    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        require(parts, state, &[Role::Owner])
            .await
            .map(RequireOwner)
    }
}

impl FromRequestParts<AppState> for RequireStaff {
    type Rejection = Response;
    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        require(parts, state, &[Role::Owner, Role::Reception])
            .await
            .map(RequireStaff)
    }
}

impl FromRequestParts<AppState> for RequireTeacher {
    type Rejection = Response;
    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        require(parts, state, &[Role::Teacher])
            .await
            .map(RequireTeacher)
    }
}

impl FromRequestParts<AppState> for RequireStudent {
    type Rejection = Response;
    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        let user = require(parts, state, &[Role::Student]).await?;
        match user.student_id {
            Some(id) => Ok(RequireStudent(user, id)),
            None => Err(forbidden(state, &user).await),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_hash_round_trip() {
        let hash = hash_password("secret1").unwrap();
        assert!(hash.starts_with("$argon2id$"));
        assert!(verify_password("secret1", &hash));
        assert!(!verify_password("secret2", &hash));
        assert!(!verify_password("secret1", "not a hash"));
    }

    #[test]
    fn session_tokens_are_random_and_only_the_hash_is_kept() {
        let (token1, hash1) = new_session_token();
        let (token2, _) = new_session_token();
        assert_ne!(token1, token2);
        assert_eq!(token1.len(), 64);
        assert_eq!(hash_token(&token1), hash1);
        assert_ne!(token1, hash1);
    }

    #[tokio::test]
    async fn made_up_passwords_are_compared_as_text() {
        let starter = Some("kitob-123456".to_owned());
        assert!(password_ok("kitob-123456".into(), String::new(), starter.clone()).await);
        assert!(!password_ok("kitob-123457".into(), String::new(), starter.clone()).await);
        assert!(!password_ok("kitob-12345".into(), String::new(), starter).await);
        // Without a made-up one, the hash decides; an empty hash never matches.
        let hash = hash_password("secret1").unwrap();
        assert!(password_ok("secret1".into(), hash.clone(), None).await);
        assert!(!password_ok("secret2".into(), hash, None).await);
        assert!(!password_ok(String::new(), String::new(), None).await);
    }

    #[test]
    fn five_wrong_passwords_lock_the_login_for_a_minute() {
        let guard = LoginGuard::default();
        for _ in 0..4 {
            guard.failed("Ali", 1000);
        }
        assert_eq!(guard.check("ali", 1000), Ok(()));
        guard.failed("ALI", 1000);
        assert_eq!(guard.check("ali", 1000), Err(60));
        assert_eq!(guard.check("ali", 1030), Err(30));
        assert_eq!(guard.check("ali", 1060), Ok(()));
        // Another login is not affected.
        assert_eq!(guard.check("vali", 1000), Ok(()));
    }

    #[test]
    fn old_failures_are_forgotten() {
        let guard = LoginGuard::default();
        for _ in 0..4 {
            guard.failed("ali", 0);
        }
        // 16 minutes later the count starts again, so one more failure does not lock.
        guard.failed("ali", 16 * 60);
        assert_eq!(guard.check("ali", 16 * 60), Ok(()));
    }

    #[test]
    fn a_correct_password_clears_the_count() {
        let guard = LoginGuard::default();
        for _ in 0..4 {
            guard.failed("ali", 0);
        }
        guard.succeeded("ali");
        guard.failed("ali", 1);
        assert_eq!(guard.check("ali", 1), Ok(()));
    }
}
