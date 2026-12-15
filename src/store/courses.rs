//! Courses (English, Maths, IT...) and their default monthly price.

use sqlx::SqlitePool;

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct Course {
    pub id: i64,
    pub name: String,
    pub default_price: i64,
    pub active: bool,
}

/// All courses, active ones first.
pub async fn list(db: &SqlitePool) -> sqlx::Result<Vec<Course>> {
    sqlx::query_as(
        "SELECT id, name, default_price, active FROM courses ORDER BY active DESC, name COLLATE NOCASE",
    )
    .fetch_all(db)
    .await
}

pub async fn get(db: &SqlitePool, id: i64) -> sqlx::Result<Option<Course>> {
    sqlx::query_as("SELECT id, name, default_price, active FROM courses WHERE id = ?")
        .bind(id)
        .fetch_optional(db)
        .await
}

pub async fn create(db: &SqlitePool, name: &str, default_price: i64) -> sqlx::Result<i64> {
    let result = sqlx::query("INSERT INTO courses (name, default_price) VALUES (?, ?)")
        .bind(name)
        .bind(default_price)
        .execute(db)
        .await?;
    Ok(result.last_insert_rowid())
}

pub async fn update(
    db: &SqlitePool,
    id: i64,
    name: &str,
    default_price: i64,
    active: bool,
) -> sqlx::Result<()> {
    sqlx::query("UPDATE courses SET name = ?, default_price = ?, active = ? WHERE id = ?")
        .bind(name)
        .bind(default_price)
        .bind(active)
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}
