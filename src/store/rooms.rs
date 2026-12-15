//! Rooms (classrooms) where groups meet.

use sqlx::SqlitePool;

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct Room {
    pub id: i64,
    pub name: String,
    /// Seats; 0 means not set.
    pub capacity: i64,
    pub active: bool,
}

/// All rooms, active ones first.
pub async fn list(db: &SqlitePool) -> sqlx::Result<Vec<Room>> {
    sqlx::query_as(
        "SELECT id, name, capacity, active FROM rooms ORDER BY active DESC, name COLLATE NOCASE",
    )
    .fetch_all(db)
    .await
}

pub async fn get(db: &SqlitePool, id: i64) -> sqlx::Result<Option<Room>> {
    sqlx::query_as("SELECT id, name, capacity, active FROM rooms WHERE id = ?")
        .bind(id)
        .fetch_optional(db)
        .await
}

pub async fn create(db: &SqlitePool, name: &str, capacity: i64) -> sqlx::Result<i64> {
    let result = sqlx::query("INSERT INTO rooms (name, capacity) VALUES (?, ?)")
        .bind(name)
        .bind(capacity)
        .execute(db)
        .await?;
    Ok(result.last_insert_rowid())
}

pub async fn update(
    db: &SqlitePool,
    id: i64,
    name: &str,
    capacity: i64,
    active: bool,
) -> sqlx::Result<()> {
    sqlx::query("UPDATE rooms SET name = ?, capacity = ?, active = ? WHERE id = ?")
        .bind(name)
        .bind(capacity)
        .bind(active)
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}
