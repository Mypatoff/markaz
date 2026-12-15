//! The Telegram bot's settings, which chats get messages about which student, and the outbox.

use sqlx::SqlitePool;

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct TelegramSettings {
    pub token: String,
    pub enabled: bool,
    pub bot_name: String,
    pub notify_absence: bool,
    pub notify_payment: bool,
    /// Day of the month for debt reminders; 0 = none.
    pub remind_day: i64,
    /// Hour of the owner's evening summary; -1 = none.
    pub summary_hour: i64,
    pub owner_code: String,
    pub owner_chat_id: Option<i64>,
    pub next_update: i64,
}

impl TelegramSettings {
    /// The bot is switched on and has a token.
    pub fn is_on(&self) -> bool {
        self.enabled && !self.token.is_empty()
    }
}

pub async fn get(db: &SqlitePool) -> sqlx::Result<TelegramSettings> {
    sqlx::query_as(
        "SELECT token, enabled, bot_name, notify_absence, notify_payment, remind_day, summary_hour,
                owner_code, owner_chat_id, next_update
         FROM telegram WHERE id = 1",
    )
    .fetch_one(db)
    .await
}

/// Saves what the owner can change on the Telegram tab.
pub async fn save(db: &SqlitePool, s: &TelegramSettings) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE telegram SET token = ?, enabled = ?, notify_absence = ?, notify_payment = ?,
             remind_day = ?, summary_hour = ?
         WHERE id = 1",
    )
    .bind(&s.token)
    .bind(s.enabled)
    .bind(s.notify_absence)
    .bind(s.notify_payment)
    .bind(s.remind_day)
    .bind(s.summary_hour)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn set_bot_name(db: &SqlitePool, name: &str) -> sqlx::Result<()> {
    sqlx::query("UPDATE telegram SET bot_name = ? WHERE id = 1")
        .bind(name)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn set_owner_code(db: &SqlitePool, code: &str) -> sqlx::Result<()> {
    sqlx::query("UPDATE telegram SET owner_code = ? WHERE id = 1")
        .bind(code)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn set_owner_chat(db: &SqlitePool, chat_id: Option<i64>) -> sqlx::Result<()> {
    sqlx::query("UPDATE telegram SET owner_chat_id = ? WHERE id = 1")
        .bind(chat_id)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn set_next_update(db: &SqlitePool, next: i64) -> sqlx::Result<()> {
    sqlx::query("UPDATE telegram SET next_update = ? WHERE id = 1")
        .bind(next)
        .execute(db)
        .await?;
    Ok(())
}

// ---------------------------------------------------------------------------------- students' codes

pub async fn student_code(db: &SqlitePool, student_id: i64) -> sqlx::Result<Option<String>> {
    sqlx::query_scalar("SELECT link_code FROM students WHERE id = ?")
        .bind(student_id)
        .fetch_one(db)
        .await
}

/// Gives the student this code unless they have one. Fails on a UNIQUE violation when another
/// student has it (the caller tries a new code).
pub async fn set_student_code(db: &SqlitePool, student_id: i64, code: &str) -> sqlx::Result<()> {
    sqlx::query("UPDATE students SET link_code = ? WHERE id = ? AND link_code IS NULL")
        .bind(code)
        .bind(student_id)
        .execute(db)
        .await?;
    Ok(())
}

/// (id, name) of the student with this code (any letter case).
pub async fn student_by_code(db: &SqlitePool, code: &str) -> sqlx::Result<Option<(i64, String)>> {
    sqlx::query_as("SELECT id, full_name FROM students WHERE link_code = ? AND archived = 0")
        .bind(code.trim().to_uppercase())
        .fetch_optional(db)
        .await
}

// ---------------------------------------------------------------------------------- links

pub async fn link(db: &SqlitePool, chat_id: i64, student_id: i64, now: i64) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT OR IGNORE INTO telegram_links (chat_id, student_id, linked_at) VALUES (?, ?, ?)",
    )
    .bind(chat_id)
    .bind(student_id)
    .bind(now)
    .execute(db)
    .await?;
    Ok(())
}

/// The chat no longer gets messages about anyone. Returns how many links went.
pub async fn unlink_chat(db: &SqlitePool, chat_id: i64) -> sqlx::Result<u64> {
    let result = sqlx::query("DELETE FROM telegram_links WHERE chat_id = ?")
        .bind(chat_id)
        .execute(db)
        .await?;
    Ok(result.rows_affected())
}

pub async fn unlink_student(db: &SqlitePool, student_id: i64) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM telegram_links WHERE student_id = ?")
        .bind(student_id)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn chats_of(db: &SqlitePool, student_id: i64) -> sqlx::Result<Vec<i64>> {
    sqlx::query_scalar("SELECT chat_id FROM telegram_links WHERE student_id = ? ORDER BY linked_at")
        .bind(student_id)
        .fetch_all(db)
        .await
}

// ---------------------------------------------------------------------------------- outbox

/// Puts a message in the outbox, unless the same event was already queued for that chat.
pub async fn enqueue(
    db: &SqlitePool,
    chat_id: i64,
    text: &str,
    dedupe_key: &str,
    now: i64,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT OR IGNORE INTO outbox (chat_id, text, dedupe_key, created_at, send_after)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(chat_id)
    .bind(text)
    .bind(dedupe_key)
    .bind(now)
    .bind(now)
    .execute(db)
    .await?;
    Ok(())
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct OutboxMessage {
    pub id: i64,
    pub chat_id: i64,
    pub text: String,
    pub attempts: i64,
}

/// Messages due to be sent, oldest first.
pub async fn waiting(
    db: &SqlitePool,
    now: i64,
    max_attempts: i64,
    limit: i64,
) -> sqlx::Result<Vec<OutboxMessage>> {
    sqlx::query_as(
        "SELECT id, chat_id, text, attempts FROM outbox
         WHERE sent_at IS NULL AND send_after <= ? AND attempts < ?
         ORDER BY id LIMIT ?",
    )
    .bind(now)
    .bind(max_attempts)
    .bind(limit)
    .fetch_all(db)
    .await
}

pub async fn mark_sent(db: &SqlitePool, id: i64, now: i64) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE outbox SET sent_at = ?, attempts = attempts + 1, last_error = '' WHERE id = ?",
    )
    .bind(now)
    .bind(id)
    .execute(db)
    .await?;
    Ok(())
}

/// A failed try: it is tried again at `retry_at` (or never, with `give_up`).
pub async fn mark_failed(
    db: &SqlitePool,
    id: i64,
    error: &str,
    retry_at: i64,
    give_up: bool,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE outbox SET attempts = CASE WHEN ? THEN 1000 ELSE attempts + 1 END,
             last_error = ?, send_after = ?
         WHERE id = ?",
    )
    .bind(give_up)
    .bind(error)
    .bind(retry_at)
    .bind(id)
    .execute(db)
    .await?;
    Ok(())
}

/// (messages waiting, messages sent, the newest error) for the Telegram tab.
pub async fn outbox_status(db: &SqlitePool, max_attempts: i64) -> sqlx::Result<(i64, i64, String)> {
    let waiting: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM outbox WHERE sent_at IS NULL AND attempts < ?")
            .bind(max_attempts)
            .fetch_one(db)
            .await?;
    let sent: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM outbox WHERE sent_at IS NOT NULL")
        .fetch_one(db)
        .await?;
    let error: Option<String> = sqlx::query_scalar(
        "SELECT last_error FROM outbox WHERE last_error <> '' ORDER BY id DESC LIMIT 1",
    )
    .fetch_optional(db)
    .await?;
    Ok((waiting, sent, error.unwrap_or_default()))
}
