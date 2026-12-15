//! The centre's Telegram bot: parents link a chat to a student with "/start <code>" (the code is on
//! the student card and on receipts), then get a message when the child misses a lesson, when a
//! payment is taken, and a debt reminder once a month. The owner links with the owner code and
//! gets an evening summary.
//!
//! Every message goes through the `outbox` table, so nothing is lost while the PC has no internet,
//! and a `dedupe_key` keeps one event from being sent twice. The bot uses long polling, so the
//! centre needs no public address.

use std::time::Duration;

use sqlx::SqlitePool;
use time::Date;

use crate::format;
use crate::i18n::{self, Lang};
use crate::state::AppState;
use crate::store;
use crate::store::groups::Group;
use crate::store::lessons::Mark;

/// A message that failed this many times is given up.
pub const MAX_ATTEMPTS: i64 = 20;
/// Reminders are not sent before this hour (nobody wants a debt reminder at 6 in the morning).
const FIRST_HOUR_FOR_REMINDERS: u8 = 10;

/// Letters and digits that cannot be mixed up (no 0/O, 1/I).
const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

pub fn new_code(len: usize) -> String {
    (0..len)
        .map(|_| ALPHABET[rand::random_range(0..ALPHABET.len())] as char)
        .collect()
}

/// The language messages are written in: the centre's default.
async fn centre_lang(db: &SqlitePool) -> sqlx::Result<Lang> {
    Ok(store::settings::get(db)
        .await?
        .map_or(Lang::Uz, |s| s.language))
}

async fn money_text(db: &SqlitePool, amount: i64) -> sqlx::Result<String> {
    let currency = store::settings::get(db)
        .await?
        .map(|s| s.currency)
        .unwrap_or_default();
    Ok(format!(
        "{} {currency}",
        format::money(amount).replace('\u{a0}', " ")
    ))
}

/// The student's code for linking, made the first time it is asked for.
pub async fn student_code(db: &SqlitePool, student_id: i64) -> sqlx::Result<String> {
    for _ in 0..10 {
        if let Some(code) = store::telegram::student_code(db, student_id).await? {
            return Ok(code);
        }
        match store::telegram::set_student_code(db, student_id, &new_code(6)).await {
            Ok(()) => {}
            Err(err) if store::is_unique_violation(&err) => continue,
            Err(err) => return Err(err),
        }
    }
    Err(sqlx::Error::Protocol("no free link code".into()))
}

/// The owner's code, made the first time it is asked for.
pub async fn owner_code(db: &SqlitePool) -> sqlx::Result<String> {
    let settings = store::telegram::get(db).await?;
    if !settings.owner_code.is_empty() {
        return Ok(settings.owner_code);
    }
    let code = format!("OWN{}", new_code(6));
    store::telegram::set_owner_code(db, &code).await?;
    Ok(code)
}

// ---------------------------------------------------------------------------------- the bot's answers

/// What the bot answers to a message from `chat_id`. `None`: no answer.
pub async fn handle_message(
    db: &SqlitePool,
    chat_id: i64,
    text: &str,
    now: i64,
) -> sqlx::Result<Option<String>> {
    let lang = centre_lang(db).await?;
    let text = text.trim();
    if text == "/stop" {
        store::telegram::unlink_chat(db, chat_id).await?;
        let settings = store::telegram::get(db).await?;
        if settings.owner_chat_id == Some(chat_id) {
            store::telegram::set_owner_chat(db, None).await?;
        }
        return Ok(Some(i18n::get(lang, "tg.stopped").to_owned()));
    }
    // "/start CODE" (also what a t.me/<bot>?start=CODE link sends), or just the code.
    let code = text
        .strip_prefix("/start")
        .unwrap_or(text)
        .trim()
        .to_uppercase();
    if code.is_empty() || code.starts_with('/') {
        return Ok(Some(i18n::get(lang, "tg.welcome").to_owned()));
    }
    let settings = store::telegram::get(db).await?;
    if !settings.owner_code.is_empty() && code == settings.owner_code {
        store::telegram::set_owner_chat(db, Some(chat_id)).await?;
        return Ok(Some(i18n::get(lang, "tg.owner_linked").to_owned()));
    }
    match store::telegram::student_by_code(db, &code).await? {
        Some((student_id, name)) => {
            store::telegram::link(db, chat_id, student_id, now).await?;
            Ok(Some(i18n::format(lang, "tg.linked", &[("student", &name)])))
        }
        None => Ok(Some(i18n::get(lang, "tg.unknown_code").to_owned())),
    }
}

// ---------------------------------------------------------------------------------- events

/// After attendance is saved: a message to the parents of each student marked absent.
pub async fn on_attendance_saved(
    db: &SqlitePool,
    group: &Group,
    lesson_id: i64,
    day: Date,
    start_minute: i64,
    marks: &[(i64, Mark)],
    now: i64,
) -> sqlx::Result<()> {
    let settings = store::telegram::get(db).await?;
    if !settings.is_on() || !settings.notify_absence {
        return Ok(());
    }
    let lang = centre_lang(db).await?;
    for (student_id, mark) in marks {
        if *mark != Mark::Absent {
            continue;
        }
        let chats = store::telegram::chats_of(db, *student_id).await?;
        if chats.is_empty() {
            continue;
        }
        let Some(student) = store::students::get(db, *student_id).await? else {
            continue;
        };
        let text = i18n::format(
            lang,
            "tg.absence",
            &[
                ("student", &student.full_name),
                ("group", &group.name),
                ("date", &format::date(day)),
                ("time", &format::hhmm(start_minute)),
            ],
        );
        let key = format!("absent:{lesson_id}:{student_id}");
        for chat in chats {
            store::telegram::enqueue(db, chat, &text, &key, now).await?;
        }
    }
    Ok(())
}

/// After a payment is taken: a message to the student's parents with what is still owed.
pub async fn on_payment(
    db: &SqlitePool,
    payment_id: i64,
    today: Date,
    now: i64,
) -> sqlx::Result<()> {
    let settings = store::telegram::get(db).await?;
    if !settings.is_on() || !settings.notify_payment {
        return Ok(());
    }
    let Some(payment) = store::payments::get(db, payment_id).await? else {
        return Ok(());
    };
    if payment.is_refund() {
        return Ok(());
    }
    let chats = store::telegram::chats_of(db, payment.student_id).await?;
    if chats.is_empty() {
        return Ok(());
    }
    let lang = centre_lang(db).await?;
    // The month's charges first, so "still to pay" is right even on the 1st.
    crate::money::ensure_charges(db, today, now).await?;
    let still_owed: i64 = crate::money::student_balances(db, payment.student_id, today)
        .await?
        .iter()
        .map(crate::money::GroupBalance::balance)
        .sum();
    let mut text = i18n::format(
        lang,
        "tg.payment",
        &[
            ("student", &payment.student_name),
            ("group", &payment.group_name),
            ("amount", &money_text(db, payment.amount).await?),
            ("receipt", &payment.receipt_no.to_string()),
        ],
    );
    if still_owed > 0 {
        let owed = money_text(db, still_owed).await?;
        text.push('\n');
        text.push_str(&i18n::format(lang, "tg.still_owes", &[("amount", &owed)]));
    }
    let key = format!("payment:{payment_id}");
    for chat in chats {
        store::telegram::enqueue(db, chat, &text, &key, now).await?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------------- daily jobs

/// Debt reminders (on the reminder day of the month) and the owner's evening summary. Safe to run
/// often: each is queued once (per month, per day) by its dedupe key.
pub async fn run_daily_jobs(state: &AppState) -> anyhow::Result<()> {
    run_daily_jobs_at(state, state.now()).await
}

/// `run_daily_jobs` at a given local time (tests pick the day and the hour).
pub async fn run_daily_jobs_at(
    state: &AppState,
    local: time::OffsetDateTime,
) -> anyhow::Result<()> {
    let db = &state.db;
    let settings = store::telegram::get(db).await?;
    if !settings.is_on() {
        return Ok(());
    }
    let today = local.date();
    let now = state.now_unix();
    let lang = centre_lang(db).await?;

    if settings.remind_day > 0
        && i64::from(today.day()) >= settings.remind_day
        && local.hour() >= FIRST_HOUR_FOR_REMINDERS
    {
        crate::money::ensure_charges(db, today, now).await?;
        let month = format::iso_month(today);
        for debtor in crate::money::debtors(db, None, None).await? {
            let chats = store::telegram::chats_of(db, debtor.student_id).await?;
            if chats.is_empty() {
                continue;
            }
            let text = i18n::format(
                lang,
                "tg.reminder",
                &[
                    ("student", &debtor.name),
                    ("amount", &money_text(db, debtor.debt).await?),
                ],
            );
            let key = format!("debt:{}:{month}", debtor.student_id);
            for chat in chats {
                store::telegram::enqueue(db, chat, &text, &key, now).await?;
            }
        }
    }

    if let Some(owner_chat) = settings.owner_chat_id
        && settings.summary_hour >= 0
        && i64::from(local.hour()) >= settings.summary_hour
    {
        let text = summary_text(state, today, lang).await?;
        let key = format!("summary:{}", format::iso_date(today));
        store::telegram::enqueue(db, owner_chat, &text, &key, now).await?;
    }
    Ok(())
}

/// The owner's day in a few lines.
pub async fn summary_text(state: &AppState, day: Date, lang: Lang) -> anyhow::Result<String> {
    let db = &state.db;
    let payments = store::payments::on_day(db, day).await?;
    let cash: i64 = payments.iter().map(|p| p.counted()).sum();
    let count = payments.iter().filter(|p| !p.cancelled).count();
    let lessons = crate::web::lessons_on(state, day, None)
        .await
        .map_err(crate::error::AppError::into_inner)?;
    let marked = lessons
        .iter()
        .filter(|l| l.is_marked() || l.cancelled)
        .count();
    let absences: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM attendance a JOIN lessons l ON l.id = a.lesson_id
         WHERE l.day = ? AND a.status = 'absent'",
    )
    .bind(day)
    .fetch_one(db)
    .await?;
    let debt: i64 = crate::money::debtors(db, None, None)
        .await?
        .iter()
        .map(|d| d.debt)
        .sum();
    Ok(i18n::format(
        lang,
        "tg.summary",
        &[
            ("date", &format::date(day)),
            ("cash", &money_text(db, cash).await?),
            ("payments", &count.to_string()),
            ("marked", &marked.to_string()),
            ("lessons", &lessons.len().to_string()),
            ("absences", &absences.to_string()),
            ("debt", &money_text(db, debt).await?),
        ],
    ))
}

// ---------------------------------------------------------------------------------- sending

/// Why a send failed: try again later, or never (the person blocked the bot or left).
pub enum SendError {
    Later(String),
    Never(String),
}

/// Sends the messages that are due, with `send` (the Bot API in the program, a fake in tests).
/// A failed message is tried again later, waiting longer each time; one Telegram refuses for good
/// (the parent blocked the bot) is given up and that chat is unlinked. Returns how many were sent.
pub async fn send_waiting<F>(db: &SqlitePool, now: i64, send: F) -> sqlx::Result<usize>
where
    F: Fn(i64, String) -> Result<(), SendError>,
{
    let mut sent = 0;
    for message in store::telegram::waiting(db, now, MAX_ATTEMPTS, 50).await? {
        match send(message.chat_id, message.text.clone()) {
            Ok(()) => {
                store::telegram::mark_sent(db, message.id, now).await?;
                sent += 1;
            }
            Err(SendError::Later(error)) => {
                let wait = 60 * (message.attempts + 1).min(60);
                store::telegram::mark_failed(db, message.id, &error, now + wait, false).await?;
            }
            Err(SendError::Never(error)) => {
                store::telegram::mark_failed(db, message.id, &error, now, true).await?;
                store::telegram::unlink_chat(db, message.chat_id).await?;
            }
        }
    }
    Ok(sent)
}

// ---------------------------------------------------------------------------------- the Bot API

/// Telegram's Bot API over HTTPS. These block; call them through `spawn_blocking`.
pub mod api {
    use std::time::Duration;

    use serde::Deserialize;

    use super::SendError;

    fn agent(timeout: Duration) -> ureq::Agent {
        ureq::Agent::config_builder()
            .tls_config(
                ureq::tls::TlsConfig::builder()
                    .provider(ureq::tls::TlsProvider::NativeTls)
                    .build(),
            )
            .http_status_as_error(false)
            .timeout_global(Some(timeout))
            .build()
            .into()
    }

    fn url(token: &str, method: &str) -> String {
        format!("https://api.telegram.org/bot{token}/{method}")
    }

    #[derive(Deserialize)]
    struct Answer<T> {
        ok: bool,
        result: Option<T>,
        #[serde(default)]
        description: String,
    }

    #[derive(Deserialize)]
    struct Me {
        username: String,
    }

    /// The bot's @name, which also proves the token works.
    pub fn get_me(token: &str) -> Result<String, String> {
        let mut response = agent(Duration::from_secs(20))
            .get(url(token, "getMe"))
            .call()
            .map_err(|e| e.to_string())?;
        let body = response
            .body_mut()
            .read_to_string()
            .map_err(|e| e.to_string())?;
        let answer: Answer<Me> = serde_json::from_str(&body).map_err(|e| e.to_string())?;
        match (answer.ok, answer.result) {
            (true, Some(me)) => Ok(me.username),
            _ => Err(answer.description),
        }
    }

    pub fn send_message(token: &str, chat_id: i64, text: &str) -> Result<(), SendError> {
        let body = serde_json::json!({ "chat_id": chat_id, "text": text }).to_string();
        let mut response = agent(Duration::from_secs(30))
            .post(url(token, "sendMessage"))
            .header("Content-Type", "application/json")
            .send(body)
            .map_err(|e| SendError::Later(e.to_string()))?;
        let status = response.status().as_u16();
        let body = response
            .body_mut()
            .read_to_string()
            .map_err(|e| SendError::Later(e.to_string()))?;
        let answer: Answer<serde_json::Value> =
            serde_json::from_str(&body).map_err(|e| SendError::Later(e.to_string()))?;
        match (answer.ok, status) {
            (true, _) => Ok(()),
            // Blocked by the user, chat gone, or a bad chat id: trying again will not help.
            (false, 400 | 403) => Err(SendError::Never(answer.description)),
            (false, _) => Err(SendError::Later(answer.description)),
        }
    }

    /// One message someone sent to the bot.
    #[derive(Debug, PartialEq)]
    pub struct Incoming {
        pub update_id: i64,
        pub chat_id: i64,
        pub text: String,
    }

    #[derive(Deserialize)]
    struct Update {
        update_id: i64,
        #[serde(default)]
        message: Option<Message>,
    }

    #[derive(Deserialize)]
    struct Message {
        chat: Chat,
        #[serde(default)]
        text: Option<String>,
    }

    #[derive(Deserialize)]
    struct Chat {
        id: i64,
    }

    /// Reads a getUpdates answer: (the next offset, the text messages in it).
    pub fn parse_updates(json: &str) -> Result<(Option<i64>, Vec<Incoming>), String> {
        let answer: Answer<Vec<Update>> = serde_json::from_str(json).map_err(|e| e.to_string())?;
        if !answer.ok {
            return Err(answer.description);
        }
        let updates = answer.result.unwrap_or_default();
        let next = updates.iter().map(|u| u.update_id + 1).max();
        let incoming = updates
            .into_iter()
            .filter_map(|u| {
                let message = u.message?;
                Some(Incoming {
                    update_id: u.update_id,
                    chat_id: message.chat.id,
                    text: message.text?,
                })
            })
            .collect();
        Ok((next, incoming))
    }

    /// Waits up to `wait_secs` for new messages (long polling).
    pub fn get_updates(
        token: &str,
        offset: i64,
        wait_secs: u64,
    ) -> Result<(Option<i64>, Vec<Incoming>), String> {
        let address = format!(
            "{}?offset={offset}&timeout={wait_secs}",
            url(token, "getUpdates")
        );
        let mut response = agent(Duration::from_secs(wait_secs + 15))
            .get(&address)
            .call()
            .map_err(|e| e.to_string())?;
        let body = response
            .body_mut()
            .read_to_string()
            .map_err(|e| e.to_string())?;
        parse_updates(&body)
    }
}

// ---------------------------------------------------------------------------------- running

/// Runs for as long as the program does: reads what people send to the bot and answers it, makes
/// the daily messages, and sends what is in the outbox. Does nothing while the bot is off.
pub async fn run(state: AppState) {
    tokio::spawn(listen(state.clone()));
    loop {
        if let Err(err) = send_round(&state).await {
            tracing::warn!("telegram: {err:#}");
        }
        tokio::time::sleep(Duration::from_secs(10)).await;
    }
}

async fn send_round(state: &AppState) -> anyhow::Result<()> {
    let settings = store::telegram::get(&state.db).await?;
    if !settings.is_on() {
        return Ok(());
    }
    run_daily_jobs(state).await?;
    let token = settings.token.clone();
    let send = move |chat_id: i64, text: String| api::send_message(&token, chat_id, &text);
    let db = state.db.clone();
    let now = state.now_unix();
    // The Bot API client blocks, so the whole round runs on a blocking thread.
    let sent = tokio::task::spawn_blocking(move || {
        tokio::runtime::Handle::current().block_on(send_waiting(&db, now, send))
    })
    .await??;
    if sent > 0 {
        tracing::info!("telegram: {sent} messages sent");
    }
    Ok(())
}

/// Long polling: waits for messages to the bot and answers them (through the outbox).
async fn listen(state: AppState) {
    loop {
        let settings = match store::telegram::get(&state.db).await {
            Ok(s) => s,
            Err(_) => {
                tokio::time::sleep(Duration::from_secs(30)).await;
                continue;
            }
        };
        if !settings.is_on() {
            tokio::time::sleep(Duration::from_secs(15)).await;
            continue;
        }
        let token = settings.token.clone();
        let offset = settings.next_update;
        let polled =
            tokio::task::spawn_blocking(move || api::get_updates(&token, offset, 25)).await;
        match polled {
            Ok(Ok((next, messages))) => {
                for m in messages {
                    let now = state.now_unix();
                    match handle_message(&state.db, m.chat_id, &m.text, now).await {
                        Ok(Some(reply)) => {
                            let key = format!("reply:{}", m.update_id);
                            let _ =
                                store::telegram::enqueue(&state.db, m.chat_id, &reply, &key, now)
                                    .await;
                        }
                        Ok(None) => {}
                        Err(err) => tracing::warn!("telegram: {err:#}"),
                    }
                }
                if let Some(next) = next {
                    let _ = store::telegram::set_next_update(&state.db, next).await;
                }
            }
            Ok(Err(err)) => {
                tracing::warn!("telegram: {err}");
                tokio::time::sleep(Duration::from_secs(30)).await;
            }
            Err(err) => {
                tracing::warn!("telegram: {err}");
                tokio::time::sleep(Duration::from_secs(30)).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::api::{Incoming, parse_updates};

    #[test]
    fn reads_what_people_sent_to_the_bot() {
        let json = r#"{"ok":true,"result":[
            {"update_id":10,"message":{"chat":{"id":555},"text":"/start ABC123"}},
            {"update_id":11,"message":{"chat":{"id":556},"sticker":{}}},
            {"update_id":12,"edited_message":{"chat":{"id":557},"text":"x"}}
        ]}"#;
        let (next, messages) = parse_updates(json).unwrap();
        assert_eq!(next, Some(13));
        assert_eq!(
            messages,
            vec![Incoming {
                update_id: 10,
                chat_id: 555,
                text: "/start ABC123".into()
            }]
        );
        assert_eq!(
            parse_updates(r#"{"ok":true,"result":[]}"#).unwrap(),
            (None, vec![])
        );
        assert!(parse_updates(r#"{"ok":false,"description":"Unauthorized"}"#).is_err());
    }

    #[test]
    fn codes_use_letters_that_cannot_be_mixed_up() {
        let code = super::new_code(6);
        assert_eq!(code.len(), 6);
        assert!(code.chars().all(|c| !"01OI".contains(c)));
    }
}
