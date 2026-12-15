//! The centre's public website: the texts the owner writes and what it shows.

use sqlx::SqlitePool;

#[derive(Clone, Debug, Default, sqlx::FromRow)]
pub struct Website {
    pub published: bool,
    pub tagline: String,
    pub about: String,
    pub address: String,
    pub map_url: String,
    /// One phone number per line.
    pub phones: String,
    pub hours: String,
    pub telegram_url: String,
    pub instagram_url: String,
    pub show_stats: bool,
    pub show_prices: bool,
    pub show_teachers: bool,
}

impl Website {
    pub fn phone_list(&self) -> Vec<&str> {
        self.phones
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect()
    }
}

pub async fn get(db: &SqlitePool) -> sqlx::Result<Website> {
    sqlx::query_as(
        "SELECT published, tagline, about, address, map_url, phones, hours, telegram_url,
                instagram_url, show_stats, show_prices, show_teachers
         FROM website WHERE id = 1",
    )
    .fetch_one(db)
    .await
}

pub async fn save(db: &SqlitePool, w: &Website) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE website SET published = ?, tagline = ?, about = ?, address = ?, map_url = ?,
             phones = ?, hours = ?, telegram_url = ?, instagram_url = ?, show_stats = ?,
             show_prices = ?, show_teachers = ?
         WHERE id = 1",
    )
    .bind(w.published)
    .bind(&w.tagline)
    .bind(&w.about)
    .bind(&w.address)
    .bind(&w.map_url)
    .bind(&w.phones)
    .bind(&w.hours)
    .bind(&w.telegram_url)
    .bind(&w.instagram_url)
    .bind(w.show_stats)
    .bind(w.show_prices)
    .bind(w.show_teachers)
    .execute(db)
    .await?;
    Ok(())
}
