//! Lessons that have been held, cancelled or added, and the attendance marks of their students.

use sqlx::SqlitePool;
use time::Date;

use crate::store::groups::Group;

/// One student's mark for one lesson.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum Mark {
    Present,
    Absent,
    Late,
    /// Absent with a good reason (illness...).
    Excused,
}

impl Mark {
    pub const ALL: [Mark; 4] = [Mark::Present, Mark::Absent, Mark::Late, Mark::Excused];

    pub fn code(self) -> &'static str {
        match self {
            Mark::Present => "present",
            Mark::Absent => "absent",
            Mark::Late => "late",
            Mark::Excused => "excused",
        }
    }

    pub fn from_code(code: &str) -> Option<Mark> {
        Mark::ALL.into_iter().find(|m| m.code() == code)
    }

    /// The i18n key of the mark's name ("Present").
    pub fn label_key(self) -> &'static str {
        match self {
            Mark::Present => "mark.present",
            Mark::Absent => "mark.absent",
            Mark::Late => "mark.late",
            Mark::Excused => "mark.excused",
        }
    }

    /// The i18n key of the mark's one-letter form, for the month grid.
    pub fn letter_key(self) -> &'static str {
        match self {
            Mark::Present => "mark.letter_present",
            Mark::Absent => "mark.letter_absent",
            Mark::Late => "mark.letter_late",
            Mark::Excused => "mark.letter_excused",
        }
    }

    /// The student was in the lesson (on time or late).
    pub fn came(self) -> bool {
        matches!(self, Mark::Present | Mark::Late)
    }
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct Lesson {
    pub id: i64,
    pub group_id: i64,
    pub day: Date,
    pub start_minute: i64,
    pub length_minutes: i64,
    /// A make-up lesson outside the timetable.
    pub extra: bool,
    pub cancelled: bool,
}

const SELECT: &str =
    "SELECT id, group_id, day, start_minute, length_minutes, extra, cancelled FROM lessons";

pub async fn get(db: &SqlitePool, group_id: i64, day: Date) -> sqlx::Result<Option<Lesson>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} WHERE group_id = ? AND day = ?"
    )))
    .bind(group_id)
    .bind(day)
    .fetch_optional(db)
    .await
}

/// Every lesson row on `day`, of any group.
pub async fn on_day(db: &SqlitePool, day: Date) -> sqlx::Result<Vec<Lesson>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT} WHERE day = ?")))
        .bind(day)
        .fetch_all(db)
        .await
}

/// A group's lesson rows from `from` to `to`, both included.
pub async fn of_group_between(
    db: &SqlitePool,
    group_id: i64,
    from: Date,
    to: Date,
) -> sqlx::Result<Vec<Lesson>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} WHERE group_id = ? AND day BETWEEN ? AND ? ORDER BY day"
    )))
    .bind(group_id)
    .bind(from)
    .bind(to)
    .fetch_all(db)
    .await
}

/// The lesson of `group` on `day`, made now if there is none yet (with the group's current time).
pub async fn ensure(
    db: &SqlitePool,
    group: &Group,
    day: Date,
    extra: bool,
    now: i64,
) -> sqlx::Result<Lesson> {
    sqlx::query(
        "INSERT OR IGNORE INTO lessons (group_id, day, start_minute, length_minutes, extra, created_at)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(group.id)
    .bind(day)
    .bind(group.start_minute)
    .bind(group.length_minutes)
    .bind(extra)
    .bind(now)
    .execute(db)
    .await?;
    let lesson = get(db, group.id, day).await?;
    Ok(lesson.expect("the lesson was just made"))
}

pub async fn set_cancelled(db: &SqlitePool, lesson_id: i64, cancelled: bool) -> sqlx::Result<()> {
    sqlx::query("UPDATE lessons SET cancelled = ? WHERE id = ?")
        .bind(cancelled)
        .bind(lesson_id)
        .execute(db)
        .await?;
    Ok(())
}

/// Saves the marks of one lesson (a new mark replaces the old one). All or nothing.
pub async fn save_marks(
    db: &SqlitePool,
    lesson_id: i64,
    marks: &[(i64, Mark)],
    user_id: i64,
    now: i64,
) -> sqlx::Result<()> {
    let mut tx = db.begin().await?;
    for (student_id, mark) in marks {
        sqlx::query(
            "INSERT INTO attendance (lesson_id, student_id, status, marked_by, marked_at)
             VALUES (?, ?, ?, ?, ?)
             ON CONFLICT (lesson_id, student_id)
             DO UPDATE SET status = excluded.status, marked_by = excluded.marked_by,
                           marked_at = excluded.marked_at",
        )
        .bind(lesson_id)
        .bind(student_id)
        .bind(mark)
        .bind(user_id)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await
}

/// (student, mark) for one lesson.
pub async fn marks(db: &SqlitePool, lesson_id: i64) -> sqlx::Result<Vec<(i64, Mark)>> {
    sqlx::query_as("SELECT student_id, status FROM attendance WHERE lesson_id = ?")
        .bind(lesson_id)
        .fetch_all(db)
        .await
}

/// How many students have a mark, and how many of them came, per lesson on `day`:
/// (lesson, marked, came).
pub async fn counts_on_day(db: &SqlitePool, day: Date) -> sqlx::Result<Vec<(i64, i64, i64)>> {
    sqlx::query_as(
        "SELECT a.lesson_id, COUNT(*), SUM(a.status IN ('present', 'late'))
         FROM attendance a JOIN lessons l ON l.id = a.lesson_id
         WHERE l.day = ?
         GROUP BY a.lesson_id",
    )
    .bind(day)
    .fetch_all(db)
    .await
}

/// (day, student, mark) of a group's lessons from `from` to `to`.
pub async fn group_marks_between(
    db: &SqlitePool,
    group_id: i64,
    from: Date,
    to: Date,
) -> sqlx::Result<Vec<(Date, i64, Mark)>> {
    sqlx::query_as(
        "SELECT l.day, a.student_id, a.status
         FROM attendance a JOIN lessons l ON l.id = a.lesson_id
         WHERE l.group_id = ? AND l.day BETWEEN ? AND ?",
    )
    .bind(group_id)
    .bind(from)
    .bind(to)
    .fetch_all(db)
    .await
}

/// One line of a student's attendance history.
#[derive(sqlx::FromRow)]
pub struct StudentMark {
    pub day: Date,
    pub group_id: i64,
    pub group_name: String,
    pub status: Mark,
}

/// A student's marks from `from` to `to` (both included), oldest first.
pub async fn marks_for_student_between(
    db: &SqlitePool,
    student_id: i64,
    from: Date,
    to: Date,
) -> sqlx::Result<Vec<StudentMark>> {
    sqlx::query_as(
        "SELECT l.day, l.group_id, g.name AS group_name, a.status
         FROM attendance a
         JOIN lessons l ON l.id = a.lesson_id
         JOIN study_groups g ON g.id = l.group_id
         WHERE a.student_id = ? AND l.cancelled = 0 AND l.day BETWEEN ? AND ?
         ORDER BY l.day, l.start_minute",
    )
    .bind(student_id)
    .bind(from)
    .bind(to)
    .fetch_all(db)
    .await
}

/// How many times each student of a group was absent from `from` to `to`: student id, count.
pub async fn absences_in_group(
    db: &SqlitePool,
    group_id: i64,
    from: Date,
    to: Date,
) -> sqlx::Result<Vec<(i64, i64)>> {
    sqlx::query_as(
        "SELECT a.student_id, COUNT(*)
         FROM attendance a JOIN lessons l ON l.id = a.lesson_id
         WHERE l.group_id = ? AND l.cancelled = 0 AND l.day BETWEEN ? AND ? AND a.status = ?
         GROUP BY a.student_id",
    )
    .bind(group_id)
    .bind(from)
    .bind(to)
    .bind(Mark::Absent)
    .fetch_all(db)
    .await
}

/// A student's latest marks, newest first.
pub async fn recent_for_student(
    db: &SqlitePool,
    student_id: i64,
    limit: i64,
) -> sqlx::Result<Vec<StudentMark>> {
    sqlx::query_as(
        "SELECT l.day, l.group_id, g.name AS group_name, a.status
         FROM attendance a
         JOIN lessons l ON l.id = a.lesson_id
         JOIN study_groups g ON g.id = l.group_id
         WHERE a.student_id = ? AND l.cancelled = 0
         ORDER BY l.day DESC, l.start_minute DESC
         LIMIT ?",
    )
    .bind(student_id)
    .bind(limit)
    .fetch_all(db)
    .await
}

/// How many of each mark a student has had in all lessons that were held.
pub async fn totals_for_student(
    db: &SqlitePool,
    student_id: i64,
) -> sqlx::Result<Vec<(Mark, i64)>> {
    sqlx::query_as(
        "SELECT a.status, COUNT(*)
         FROM attendance a JOIN lessons l ON l.id = a.lesson_id
         WHERE a.student_id = ? AND l.cancelled = 0
         GROUP BY a.status",
    )
    .bind(student_id)
    .fetch_all(db)
    .await
}
