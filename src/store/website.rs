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
    /// "Why choose us": `title | text` per line.
    pub advantages: String,
    /// Results in numbers: `number | what` per line.
    pub results: String,
    /// What parents say: `name | words` per line.
    pub testimonials: String,
    /// Questions and answers: `question | answer` per line.
    pub faq: String,
    /// Empty sections show sample text (to be replaced by the centre's own).
    pub show_samples: bool,
    /// The website's colour: one of `BRANDS`.
    pub brand: String,
}

/// The colours a centre can give its website (each is a class `brand-<name>` in site.css).
pub const BRANDS: [&str; 7] = ["teal", "blue", "indigo", "purple", "green", "orange", "red"];

/// A colour that is not offered (an old or hand-made value) shows as the first one.
pub fn brand_or_default(brand: &str) -> &'static str {
    BRANDS
        .iter()
        .find(|b| **b == brand)
        .copied()
        .unwrap_or(BRANDS[0])
}

/// One item of a section: the part before `|` and the part after it.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub head: String,
    pub body: String,
}

/// Most items a section shows.
pub const MAX_ITEMS: usize = 8;

/// Reads `first | second` lines (empty lines skipped; a line without `|` is all head).
pub fn parse_items(text: &str) -> Vec<Item> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .take(MAX_ITEMS)
        .map(|line| match line.split_once('|') {
            Some((head, body)) => Item {
                head: head.trim().to_owned(),
                body: body.trim().to_owned(),
            },
            None => Item {
                head: line.to_owned(),
                body: String::new(),
            },
        })
        .collect()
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
                instagram_url, show_stats, show_prices, show_teachers, advantages, results,
                testimonials, faq, show_samples, brand
         FROM website WHERE id = 1",
    )
    .fetch_one(db)
    .await
}

pub async fn save(db: &SqlitePool, w: &Website) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE website SET published = ?, tagline = ?, about = ?, address = ?, map_url = ?,
             phones = ?, hours = ?, telegram_url = ?, instagram_url = ?, show_stats = ?,
             show_prices = ?, show_teachers = ?, advantages = ?, results = ?, testimonials = ?,
             faq = ?, show_samples = ?, brand = ?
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
    .bind(&w.advantages)
    .bind(&w.results)
    .bind(&w.testimonials)
    .bind(&w.faq)
    .bind(w.show_samples)
    .bind(&w.brand)
    .execute(db)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_are_read_line_by_line() {
        let items = parse_items("Small groups | 12 at most\n\n  Free trial lesson  \nA | b | c");
        assert_eq!(
            items,
            vec![
                Item {
                    head: "Small groups".into(),
                    body: "12 at most".into()
                },
                Item {
                    head: "Free trial lesson".into(),
                    body: String::new()
                },
                Item {
                    head: "A".into(),
                    body: "b | c".into()
                },
            ]
        );
        let many = "x\n".repeat(20);
        assert_eq!(parse_items(&many).len(), MAX_ITEMS);
    }
}
