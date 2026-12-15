//! Students. They are archived, never deleted (their payments must stay explainable).

use sqlx::SqlitePool;
use time::Date;

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct Student {
    pub id: i64,
    pub full_name: String,
    pub phone: String,
    pub parent_name: String,
    pub parent_phone: String,
    pub note: String,
    pub archived: bool,
}

/// One row of the student list.
#[derive(sqlx::FromRow)]
pub struct StudentRow {
    pub id: i64,
    pub full_name: String,
    pub phone: String,
    pub parent_phone: String,
    /// Names of the groups the student is in now, comma separated.
    pub groups: Option<String>,
    /// What the student owes (negative: paid ahead).
    pub balance: i64,
}

pub struct StudentInput<'a> {
    pub full_name: &'a str,
    pub phone: &'a str,
    pub parent_name: &'a str,
    pub parent_phone: &'a str,
    pub note: &'a str,
}

impl StudentInput<'_> {
    /// What the search looks in: names in lower case (SQLite's own lower() knows only
    /// English letters, so Rust does it) and the phone numbers' digits.
    fn search_key(&self) -> String {
        let digits = |s: &str| s.chars().filter(char::is_ascii_digit).collect::<String>();
        format!(
            "{} {} {} {}",
            self.full_name.to_lowercase(),
            self.parent_name.to_lowercase(),
            digits(self.phone),
            digits(self.parent_phone)
        )
    }
}

/// What to look for: lower-case words, or only the digits when a phone number was typed.
fn search_pattern(query: &str) -> String {
    let query = query.trim();
    let looks_like_phone = !query.is_empty()
        && query
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | ' ' | '(' | ')'));
    let needle = if looks_like_phone {
        query.chars().filter(char::is_ascii_digit).collect()
    } else {
        query.to_lowercase()
    };
    // `%` and `_` are wildcards in LIKE; a typed one must match itself.
    let escaped = needle
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

pub const SEARCH_LIMIT: i64 = 200;

/// Students whose name, parent's name or phone contains `query` (all when empty).
pub async fn search(
    db: &SqlitePool,
    query: &str,
    archived: bool,
    today: Date,
) -> sqlx::Result<Vec<StudentRow>> {
    sqlx::query_as(
        "SELECT s.id, s.full_name, s.phone, s.parent_phone,
            (SELECT GROUP_CONCAT(g.name, ', ') FROM enrollments e
               JOIN study_groups g ON g.id = e.group_id
              WHERE e.student_id = s.id AND (e.left_on IS NULL OR e.left_on >= ?)) AS groups,
            (SELECT COALESCE(SUM(c.amount), 0) FROM charges c
               JOIN enrollments e ON e.id = c.enrollment_id WHERE e.student_id = s.id)
            - (SELECT COALESCE(SUM(p.amount), 0) FROM payments p
               WHERE p.student_id = s.id AND p.cancelled_at IS NULL) AS balance
         FROM students s
         WHERE s.archived = ? AND s.search_key LIKE ? ESCAPE '\\'
         ORDER BY s.full_name COLLATE NOCASE
         LIMIT ?",
    )
    .bind(today)
    .bind(archived)
    .bind(search_pattern(query))
    .bind(SEARCH_LIMIT)
    .fetch_all(db)
    .await
}

/// Students who are not archived, for pickers.
pub async fn list_active(db: &SqlitePool) -> sqlx::Result<Vec<Student>> {
    sqlx::query_as(
        "SELECT id, full_name, phone, parent_name, parent_phone, note, archived
         FROM students WHERE archived = 0 ORDER BY full_name COLLATE NOCASE",
    )
    .fetch_all(db)
    .await
}

pub async fn get(db: &SqlitePool, id: i64) -> sqlx::Result<Option<Student>> {
    sqlx::query_as(
        "SELECT id, full_name, phone, parent_name, parent_phone, note, archived
         FROM students WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(db)
    .await
}

pub async fn create(db: &SqlitePool, s: &StudentInput<'_>, now: i64) -> sqlx::Result<i64> {
    let result = sqlx::query(
        "INSERT INTO students (full_name, phone, parent_name, parent_phone, note, search_key, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(s.full_name)
    .bind(s.phone)
    .bind(s.parent_name)
    .bind(s.parent_phone)
    .bind(s.note)
    .bind(s.search_key())
    .bind(now)
    .execute(db)
    .await?;
    Ok(result.last_insert_rowid())
}

pub async fn update(db: &SqlitePool, id: i64, s: &StudentInput<'_>) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE students SET full_name = ?, phone = ?, parent_name = ?, parent_phone = ?, note = ?,
             search_key = ?
         WHERE id = ?",
    )
    .bind(s.full_name)
    .bind(s.phone)
    .bind(s.parent_name)
    .bind(s.parent_phone)
    .bind(s.note)
    .bind(s.search_key())
    .bind(id)
    .execute(db)
    .await?;
    Ok(())
}

/// Archiving ends every group the student is still in: today, or for a group they had not
/// started yet, the day before they would have (so it never counted).
pub async fn archive(db: &SqlitePool, id: i64, today: Date) -> sqlx::Result<()> {
    let mut tx = db.begin().await?;
    sqlx::query(
        "UPDATE enrollments SET left_on = MAX(?, date(joined_on, '-1 day'))
         WHERE student_id = ? AND left_on IS NULL",
    )
    .bind(today)
    .bind(id)
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE students SET archived = 1 WHERE id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await
}

pub async fn restore(db: &SqlitePool, id: i64) -> sqlx::Result<()> {
    sqlx::query("UPDATE students SET archived = 0 WHERE id = ?")
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_patterns() {
        assert_eq!(search_pattern("Ali"), "%ali%");
        assert_eq!(search_pattern("  Алишер "), "%алишер%");
        assert_eq!(search_pattern("+998 90 123"), "%99890123%");
        assert_eq!(search_pattern("50%_off"), "%50\\%\\_off%");
        assert_eq!(search_pattern(""), "%%");
    }
}
