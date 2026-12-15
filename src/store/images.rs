//! The centre's own pictures: its logo and photos for the website's banner.

use std::collections::HashMap;

use sqlx::SqlitePool;

/// The pictures a centre can upload.
pub const NAMES: [&str; 5] = ["logo", "slide1", "slide2", "slide3", "slide4"];

/// How many banner slides can have a photo (the first ones; later slides keep their drawing).
pub const SLIDE_PHOTOS: usize = 4;

/// The largest picture accepted (a phone photo shrunk for the web is far smaller).
pub const MAX_BYTES: usize = 2 * 1024 * 1024;

#[derive(sqlx::FromRow)]
pub struct Image {
    pub content_type: String,
    pub data: Vec<u8>,
}

/// What kind of picture `bytes` is, by its first bytes (never by what the browser says):
/// PNG, JPEG or WebP. Anything else (SVG, which can carry scripts, included) is refused.
pub fn sniff(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

pub async fn get(db: &SqlitePool, name: &str) -> sqlx::Result<Option<Image>> {
    sqlx::query_as("SELECT content_type, data FROM images WHERE name = ?")
        .bind(name)
        .fetch_optional(db)
        .await
}

pub async fn put(
    db: &SqlitePool,
    name: &str,
    content_type: &str,
    data: &[u8],
    now: i64,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO images (name, content_type, data, updated_at) VALUES (?, ?, ?, ?)
         ON CONFLICT (name) DO UPDATE SET content_type = excluded.content_type,
             data = excluded.data, updated_at = excluded.updated_at",
    )
    .bind(name)
    .bind(content_type)
    .bind(data)
    .bind(now)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn delete(db: &SqlitePool, name: &str) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM images WHERE name = ?")
        .bind(name)
        .execute(db)
        .await?;
    Ok(())
}

/// When each uploaded picture last changed, for addresses like `/images/logo?v=1734000000`
/// (a new picture gets a new address, so browsers do not keep showing the old one).
pub async fn versions(db: &SqlitePool) -> sqlx::Result<HashMap<String, i64>> {
    let rows: Vec<(String, i64)> = sqlx::query_as("SELECT name, updated_at FROM images")
        .fetch_all(db)
        .await?;
    Ok(rows.into_iter().collect())
}

/// The address of an uploaded picture, or `None` when there is none.
pub fn url(versions: &HashMap<String, i64>, name: &str) -> Option<String> {
    versions.get(name).map(|v| format!("/images/{name}?v={v}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_known_by_their_first_bytes() {
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\n...."), Some("image/png"));
        assert_eq!(sniff(&[0xFF, 0xD8, 0xFF, 0xE0, 0, 0]), Some("image/jpeg"));
        assert_eq!(sniff(b"RIFF\x10\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(
            sniff(b"<svg xmlns='http://www.w3.org/2000/svg'><script/></svg>"),
            None
        );
        assert_eq!(sniff(b"GIF89a"), None);
        assert_eq!(sniff(b"RIFF\0\0\0\0WAVE    "), None);
        assert_eq!(sniff(b""), None);
    }
}
