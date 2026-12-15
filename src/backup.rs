//! A copy of the database once a day, in `<data folder>/backups/markaz-YYYY-MM-DD.db`.
//! The newest `KEEP` copies are kept. Restoring from one comes in phase 6; until then a copy can
//! be put back by hand while the program is stopped.

use std::path::{Path, PathBuf};
use std::time::Duration;

use sqlx::SqlitePool;
use time::Date;

use crate::format;
use crate::state::AppState;

pub const KEEP: usize = 30;

fn file_name(day: Date) -> String {
    format!("markaz-{}.db", format::iso_date(day))
}

fn is_backup_name(name: &str) -> bool {
    name.starts_with("markaz-") && name.ends_with(".db")
}

/// Makes today's copy unless there already is one. Returns its path when a new one was made.
pub async fn backup_today(
    db: &SqlitePool,
    dir: &Path,
    today: Date,
) -> anyhow::Result<Option<PathBuf>> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(file_name(today));
    if path.exists() {
        return Ok(None);
    }
    // Written under another name first, so a half-written copy never looks like a backup.
    let part = dir.join(format!("{}.part", file_name(today)));
    let _ = std::fs::remove_file(&part);
    sqlx::query("VACUUM INTO ?")
        .bind(part.to_string_lossy().into_owned())
        .execute(db)
        .await?;
    std::fs::rename(&part, &path)?;
    prune(dir, KEEP)?;
    Ok(Some(path))
}

/// Deletes the oldest copies so that at most `keep` remain. The names hold the date, so sorting
/// by name sorts by age.
pub fn prune(dir: &Path, keep: usize) -> std::io::Result<()> {
    let mut names: Vec<String> = std::fs::read_dir(dir)?
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| is_backup_name(name))
        .collect();
    names.sort();
    let extra = names.len().saturating_sub(keep);
    for name in &names[..extra] {
        std::fs::remove_file(dir.join(name))?;
    }
    Ok(())
}

/// Runs for as long as the program does: a backup at startup, then a check every hour for a new
/// day (the reception PC usually runs all day).
pub async fn run_daily(state: AppState, dir: PathBuf) {
    loop {
        match backup_today(&state.db, &dir, state.now().date()).await {
            Ok(Some(path)) => tracing::info!("backup saved: {}", path.display()),
            Ok(None) => {}
            Err(err) => tracing::error!("backup failed: {err:#}"),
        }
        tokio::time::sleep(Duration::from_secs(60 * 60)).await;
    }
}

#[cfg(test)]
mod tests {
    use time::macros::date;

    use super::*;

    #[tokio::test]
    async fn one_copy_a_day() {
        // A real file: an in-memory database would "copy" into memory, not to disk.
        let dir = tempfile::tempdir().unwrap();
        let db = crate::db::open(&dir.path().join("markaz.db"))
            .await
            .unwrap();
        sqlx::query("INSERT INTO settings (id, centre_name) VALUES (1, 'Ziyo')")
            .execute(&db)
            .await
            .unwrap();
        let dir = dir.path().join("backups");
        let day = date!(2026 - 12 - 15);

        let made = backup_today(&db, &dir, day).await.unwrap();
        let path = made.expect("the first call makes a copy");
        assert!(path.ends_with("markaz-2026-12-15.db"));
        assert_eq!(backup_today(&db, &dir, day).await.unwrap(), None);

        // The copy is a real database with the data in it.
        let copy = crate::db::open(&path).await.unwrap();
        let name: String = sqlx::query_scalar("SELECT centre_name FROM settings")
            .fetch_one(&copy)
            .await
            .unwrap();
        assert_eq!(name, "Ziyo");
    }

    #[test]
    fn only_the_newest_copies_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        for day in 1..=5 {
            std::fs::write(dir.path().join(format!("markaz-2026-01-0{day}.db")), "x").unwrap();
        }
        std::fs::write(dir.path().join("notes.txt"), "not a backup").unwrap();
        prune(dir.path(), 3).unwrap();
        let mut left: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(
            left,
            vec![
                "markaz-2026-01-03.db",
                "markaz-2026-01-04.db",
                "markaz-2026-01-05.db",
                "notes.txt"
            ]
        );
    }
}

// ---------------------------------------------------------------------------------- the Backups page

/// One backup file, for the list.
pub struct BackupFile {
    pub name: String,
    pub bytes: u64,
}

impl BackupFile {
    /// `1.2 MB`.
    pub fn size_text(&self) -> String {
        format!("{:.1} MB", self.bytes as f64 / 1_048_576.0)
    }
}

/// Only names this program makes are accepted in links and forms (no paths, no `..`).
pub fn is_valid_name(name: &str) -> bool {
    is_backup_name(name)
        && name.len() <= 80
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.')
        && !name.contains("..")
}

/// The backups, newest first.
pub fn list(dir: &Path) -> std::io::Result<Vec<BackupFile>> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Ok(vec![]);
    };
    let mut files: Vec<BackupFile> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let bytes = e.metadata().ok()?.len();
            is_valid_name(&name).then_some(BackupFile { name, bytes })
        })
        .collect();
    files.sort_by(|a, b| b.name.cmp(&a.name));
    Ok(files)
}

/// A backup made now, named `markaz-YYYY-MM-DD-HHMMSS-<what>.db` (`what`: manual, before-restore,
/// uploaded). Returns its name.
pub async fn backup_now(
    db: &SqlitePool,
    dir: &Path,
    at: time::OffsetDateTime,
    what: &str,
) -> anyhow::Result<String> {
    std::fs::create_dir_all(dir)?;
    let name = format!(
        "markaz-{}-{:02}{:02}{:02}-{what}.db",
        format::iso_date(at.date()),
        at.hour(),
        at.minute(),
        at.second()
    );
    let part = dir.join(format!("{name}.part"));
    let _ = std::fs::remove_file(&part);
    sqlx::query("VACUUM INTO ?")
        .bind(part.to_string_lossy().into_owned())
        .execute(db)
        .await?;
    std::fs::rename(&part, dir.join(&name))?;
    prune(dir, KEEP)?;
    Ok(name)
}

/// True when the file is a Markaz database this version can open: an SQLite file with the
/// program's tables, made by this version or an older one.
pub async fn is_usable(path: &Path) -> bool {
    let Ok(mut head) = std::fs::File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 16];
    if std::io::Read::read_exact(&mut head, &mut magic).is_err() || &magic != b"SQLite format 3\0" {
        return false;
    }
    let options = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(path)
        .read_only(true);
    let Ok(pool) = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
    else {
        return false;
    };
    let newest_known = crate::db::MIGRATOR
        .iter()
        .map(|m| m.version)
        .max()
        .unwrap_or(0);
    let version: Result<Option<i64>, _> =
        sqlx::query_scalar("SELECT MAX(version) FROM _sqlx_migrations")
            .fetch_one(&pool)
            .await;
    let has_settings = sqlx::query("SELECT COUNT(*) FROM settings")
        .fetch_one(&pool)
        .await
        .is_ok();
    pool.close().await;
    matches!(version, Ok(Some(v)) if v <= newest_known) && has_settings
}

/// Puts a backup in place of the database. The database must be closed (no connections).
/// The old database's `-wal` and `-shm` files go too: they belong to it, not to the backup.
pub fn replace_database(data_dir: &Path, backup: &Path) -> std::io::Result<()> {
    let db = data_dir.join("markaz.db");
    let incoming = data_dir.join("markaz.db.restoring");
    std::fs::copy(backup, &incoming)?;
    for extra in ["markaz.db-wal", "markaz.db-shm"] {
        let path = data_dir.join(extra);
        if path.exists() {
            std::fs::remove_file(path)?;
        }
    }
    std::fs::rename(incoming, db)
}

#[cfg(test)]
mod page_tests {
    use super::*;

    #[test]
    fn only_our_names_are_accepted() {
        assert!(is_valid_name("markaz-2026-12-15.db"));
        assert!(is_valid_name("markaz-2026-12-15-143012-manual.db"));
        assert!(!is_valid_name("../markaz.db"));
        assert!(!is_valid_name("markaz-..-x.db"));
        assert!(!is_valid_name("markaz-2026/12.db"));
        assert!(!is_valid_name("other.db"));
        assert!(!is_valid_name("markaz-2026-12-15.db.part"));
    }

    #[tokio::test]
    async fn a_backup_can_be_checked_and_put_back() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::db::open(&dir.path().join("markaz.db"))
            .await
            .unwrap();
        sqlx::query("INSERT INTO settings (id, centre_name) VALUES (1, 'Before')")
            .execute(&db)
            .await
            .unwrap();
        let backups = dir.path().join("backups");
        let at = time::OffsetDateTime::now_utc();
        let name = backup_now(&db, &backups, at, "manual").await.unwrap();
        assert!(is_valid_name(&name), "{name}");
        assert_eq!(list(&backups).unwrap().len(), 1);
        assert!(is_usable(&backups.join(&name)).await);

        // Change the data, then put the backup back.
        sqlx::query("UPDATE settings SET centre_name = 'After'")
            .execute(&db)
            .await
            .unwrap();
        db.close().await;
        replace_database(dir.path(), &backups.join(&name)).unwrap();
        let db = crate::db::open(&dir.path().join("markaz.db"))
            .await
            .unwrap();
        let centre: String = sqlx::query_scalar("SELECT centre_name FROM settings")
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(centre, "Before");
    }

    #[tokio::test]
    async fn other_files_are_not_usable() {
        let dir = tempfile::tempdir().unwrap();
        let text = dir.path().join("notes.db");
        std::fs::write(&text, "hello").unwrap();
        assert!(!is_usable(&text).await);
        // An SQLite file that is not a Markaz database.
        let other = dir.path().join("other.db");
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .connect_with(
                sqlx::sqlite::SqliteConnectOptions::new()
                    .filename(&other)
                    .create_if_missing(true),
            )
            .await
            .unwrap();
        sqlx::query("CREATE TABLE x (y INTEGER)")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;
        assert!(!is_usable(&other).await);
    }
}
