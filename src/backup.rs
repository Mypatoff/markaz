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
