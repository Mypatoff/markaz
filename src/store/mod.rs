//! Database queries, one file per group of tables. Handlers call these; they never write SQL.

pub mod charges;
pub mod courses;
pub mod days_off;
pub mod enrollments;
pub mod groups;
pub mod images;
pub mod lessons;
pub mod payments;
pub mod reports;
pub mod rooms;
pub mod settings;
pub mod students;
pub mod teachers;
pub mod telegram;
pub mod users;
pub mod website;

/// True when an insert or update broke a UNIQUE rule (for example a course name used twice),
/// so the page can say so instead of failing.
pub fn is_unique_violation(err: &sqlx::Error) -> bool {
    err.as_database_error()
        .is_some_and(|e| e.is_unique_violation())
}
