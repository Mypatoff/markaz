//! The owner forgot their password: put a file named `reset-password` in the data folder and
//! restart the program. If the file holds a password (at least 6 characters) on its first line,
//! that becomes the owner's password; otherwise a new one is made and written to
//! `new-owner-password.txt` next to it. The file is then deleted.

use std::path::Path;

use crate::auth::{self, MIN_PASSWORD_LEN};
use crate::{audit, store};

pub const RESET_FILE: &str = "reset-password";
pub const NEW_PASSWORD_FILE: &str = "new-owner-password.txt";

/// Letters and digits that cannot be mixed up when read from the screen (no 0/O, 1/l/I).
const ALPHABET: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";

fn new_password() -> String {
    (0..10)
        .map(|_| ALPHABET[rand::random_range(0..ALPHABET.len())] as char)
        .collect()
}

/// Does the reset if the file is there. Returns the owner's login when it was done.
pub async fn reset_owner_password_if_asked(
    db: &sqlx::SqlitePool,
    data_dir: &Path,
    now: i64,
) -> anyhow::Result<Option<String>> {
    let path = data_dir.join(RESET_FILE);
    if !path.exists() {
        return Ok(None);
    }
    let owner: Option<(i64, String)> =
        sqlx::query_as("SELECT id, login FROM users WHERE role = 'owner' ORDER BY id LIMIT 1")
            .fetch_optional(db)
            .await?;
    let Some((owner_id, login)) = owner else {
        // No owner yet: the first-run setup will make one.
        std::fs::remove_file(&path)?;
        return Ok(None);
    };
    let wanted = std::fs::read_to_string(&path)
        .unwrap_or_default()
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .to_owned();
    let (password, made_up) = if wanted.chars().count() >= MIN_PASSWORD_LEN {
        (wanted, false)
    } else {
        (new_password(), true)
    };
    let hash = auth::hash_password_async(password.clone()).await?;
    store::users::set_password_hash(db, owner_id, &hash).await?;
    sqlx::query("UPDATE users SET active = 1 WHERE id = ?")
        .bind(owner_id)
        .execute(db)
        .await?;
    store::users::delete_all_sessions(db, owner_id).await?;
    audit::record(db, now, Some(owner_id), "password.reset_file", &login).await?;
    if made_up {
        let text = format!(
            "Login: {login}\nPassword: {password}\n\nChange it on My account after logging in, then delete this file.\n"
        );
        std::fs::write(data_dir.join(NEW_PASSWORD_FILE), text)?;
    }
    std::fs::remove_file(&path)?;
    tracing::warn!("the owner's password was reset with the {RESET_FILE} file");
    Ok(Some(login))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{OWNER_PASSWORD, TestApp};

    #[tokio::test]
    async fn a_password_in_the_file_becomes_the_owners() {
        let (app, cookie) = TestApp::with_owner().await;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(RESET_FILE), "brand-new-pass\n").unwrap();
        let login = reset_owner_password_if_asked(&app.state.db, dir.path(), 0)
            .await
            .unwrap();
        assert_eq!(login.as_deref(), Some("owner"));
        assert!(!dir.path().join(RESET_FILE).exists(), "the file is deleted");
        assert!(!dir.path().join(NEW_PASSWORD_FILE).exists());
        // Old sessions and the old password no longer work; the new one does.
        assert_eq!(
            app.get("/dashboard", Some(&cookie)).await.location(),
            "/login"
        );
        let old = app
            .post(
                "/login",
                &[("login", "owner"), ("password", OWNER_PASSWORD)],
                None,
            )
            .await;
        assert!(old.session_cookie().is_none());
        app.login("owner", "brand-new-pass").await;
    }

    #[tokio::test]
    async fn an_empty_file_makes_a_new_password_and_writes_it_down() {
        let (app, _) = TestApp::with_owner().await;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(RESET_FILE), "").unwrap();
        reset_owner_password_if_asked(&app.state.db, dir.path(), 0)
            .await
            .unwrap();
        let note = std::fs::read_to_string(dir.path().join(NEW_PASSWORD_FILE)).unwrap();
        let password = note
            .lines()
            .find_map(|l| l.strip_prefix("Password: "))
            .unwrap();
        assert_eq!(password.len(), 10);
        app.login("owner", password).await;
    }

    #[tokio::test]
    async fn nothing_happens_without_the_file() {
        let (app, _) = TestApp::with_owner().await;
        let dir = tempfile::tempdir().unwrap();
        let done = reset_owner_password_if_asked(&app.state.db, dir.path(), 0)
            .await
            .unwrap();
        assert_eq!(done, None);
        app.login("owner", OWNER_PASSWORD).await;
    }
}
