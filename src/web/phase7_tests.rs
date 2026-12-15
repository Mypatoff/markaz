//! Tests of the phase 7 Telegram bot, without Telegram: the settings tab, linking with codes,
//! the messages queued on absences, payments, reminders and the evening summary, and the outbox
//! sender with a fake "send".

use std::sync::Mutex;

use axum::http::StatusCode;
use time::{Duration, Time};

use crate::auth::Role;
use crate::format::iso_date;
use crate::store;
use crate::telegram::{self, SendError};
use crate::testing::TestApp;

const TOKEN: &str = "123456789:AAEhBP0av28kKhRd7ZbCb_SW-xyz12345";

struct Centre {
    app: TestApp,
    owner: String,
    group: i64,
    ali: i64,
    enrollment: i64,
}

/// A group meeting every day (400 000), Ali in it since two months ago, and the bot switched on.
async fn centre() -> Centre {
    let (app, owner) = TestApp::with_owner().await;
    let start = app.state.now().date() - Duration::days(70);
    let db = &app.state.db;
    for sql in [
        "INSERT INTO courses (name, default_price) VALUES ('English', 400000)",
        "INSERT INTO rooms (name) VALUES ('Room 1')",
        "INSERT INTO teachers (full_name, created_at) VALUES ('Dilnoza', 0)",
    ] {
        sqlx::query(sql).execute(db).await.unwrap();
    }
    let group = sqlx::query(
        "INSERT INTO study_groups (name, course_id, teacher_id, room_id, monthly_price, weekdays,
             start_minute, length_minutes, start_date, created_at)
         VALUES ('A1', 1, 1, 1, 400000, 127, 540, 90, ?, 0)",
    )
    .bind(start)
    .execute(db)
    .await
    .unwrap()
    .last_insert_rowid();
    let ali = sqlx::query(
        "INSERT INTO students (full_name, search_key, created_at) VALUES ('Ali Valiyev', '', 0)",
    )
    .execute(db)
    .await
    .unwrap()
    .last_insert_rowid();
    let enrollment = sqlx::query(
        "INSERT INTO enrollments (student_id, group_id, joined_on, created_at) VALUES (?, ?, ?, 0)",
    )
    .bind(ali)
    .bind(group)
    .bind(start)
    .execute(db)
    .await
    .unwrap()
    .last_insert_rowid();
    sqlx::query("UPDATE telegram SET token = ?, enabled = 1, bot_name = 'ziyo_bot'")
        .bind(TOKEN)
        .execute(db)
        .await
        .unwrap();
    Centre {
        app,
        owner,
        group,
        ali,
        enrollment,
    }
}

async fn outbox(app: &TestApp) -> Vec<(i64, String)> {
    sqlx::query_as("SELECT chat_id, text FROM outbox ORDER BY id")
        .fetch_all(&app.state.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn parents_link_with_the_students_code() {
    let c = centre().await;
    let db = &c.app.state.db;
    let code = telegram::student_code(db, c.ali).await.unwrap();
    assert_eq!(code.len(), 6);
    assert_eq!(
        telegram::student_code(db, c.ali).await.unwrap(),
        code,
        "the code stays the same"
    );

    let hello = telegram::handle_message(db, 555, "/start", 0)
        .await
        .unwrap()
        .unwrap();
    assert!(hello.contains("/start ABC123"));
    let unknown = telegram::handle_message(db, 555, "/start NOPE99", 0)
        .await
        .unwrap()
        .unwrap();
    assert!(unknown.contains("not found"));
    // A t.me link sends "/start CODE"; typing the code alone (any case) works too.
    let linked = telegram::handle_message(db, 555, &format!("/start {code}"), 0)
        .await
        .unwrap()
        .unwrap();
    assert!(linked.contains("Ali Valiyev"));
    telegram::handle_message(db, 556, &code.to_lowercase(), 0)
        .await
        .unwrap();
    assert_eq!(
        store::telegram::chats_of(db, c.ali).await.unwrap(),
        vec![555, 556]
    );

    let stopped = telegram::handle_message(db, 555, "/stop", 0)
        .await
        .unwrap()
        .unwrap();
    assert!(stopped.contains("no more messages"));
    assert_eq!(
        store::telegram::chats_of(db, c.ali).await.unwrap(),
        vec![556]
    );

    // The owner links with the owner code.
    let owner_code = telegram::owner_code(db).await.unwrap();
    assert!(owner_code.starts_with("OWN"));
    telegram::handle_message(db, 900, &format!("/start {owner_code}"), 0)
        .await
        .unwrap();
    assert_eq!(
        store::telegram::get(db).await.unwrap().owner_chat_id,
        Some(900)
    );
}

#[tokio::test]
async fn an_absence_is_sent_once_to_each_linked_chat() {
    let c = centre().await;
    let db = &c.app.state.db;
    let code = telegram::student_code(db, c.ali).await.unwrap();
    telegram::handle_message(db, 555, &code, 0).await.unwrap();
    let today = c.app.state.now().date();
    let url = format!("/attendance/{}/{}", c.group, iso_date(today));
    let ali = format!("m{}", c.ali);

    c.app.post(&url, &[(&ali, "present")], Some(&c.owner)).await;
    assert!(outbox(&c.app).await.is_empty(), "present: nothing to say");
    c.app.post(&url, &[(&ali, "absent")], Some(&c.owner)).await;
    c.app.post(&url, &[(&ali, "absent")], Some(&c.owner)).await;
    let messages = outbox(&c.app).await;
    assert_eq!(messages.len(), 1, "saving again does not send again");
    assert_eq!(messages[0].0, 555);
    assert!(
        messages[0]
            .1
            .contains("Ali Valiyev did not come to the lesson today: A1"),
        "{}",
        messages[0].1
    );
}

#[tokio::test]
async fn nothing_is_queued_while_the_bot_is_off() {
    let c = centre().await;
    let db = &c.app.state.db;
    let code = telegram::student_code(db, c.ali).await.unwrap();
    telegram::handle_message(db, 555, &code, 0).await.unwrap();
    sqlx::query("UPDATE telegram SET enabled = 0")
        .execute(db)
        .await
        .unwrap();
    let url = format!(
        "/attendance/{}/{}",
        c.group,
        iso_date(c.app.state.now().date())
    );
    c.app
        .post(&url, &[(&format!("m{}", c.ali), "absent")], Some(&c.owner))
        .await;
    assert!(outbox(&c.app).await.is_empty());
}

#[tokio::test]
async fn a_payment_message_tells_what_is_still_owed() {
    let c = centre().await;
    let db = &c.app.state.db;
    let code = telegram::student_code(db, c.ali).await.unwrap();
    telegram::handle_message(db, 555, &code, 0).await.unwrap();
    c.app
        .post(
            &format!("/students/{}/pay", c.ali),
            &[
                ("enrollment_id", &c.enrollment.to_string()),
                ("amount", "100000"),
                ("method", "cash"),
                ("note", ""),
            ],
            Some(&c.owner),
        )
        .await;
    let messages = outbox(&c.app).await;
    assert_eq!(messages.len(), 1);
    assert!(
        messages[0]
            .1
            .contains("Payment received for Ali Valiyev (A1): 100 000 so'm. Receipt No. 1."),
        "{}",
        messages[0].1
    );
    assert!(messages[0].1.contains("Still to pay:"));
    // The receipt tells other parents how to link.
    let receipt = c.app.get("/payments/1/receipt", Some(&c.owner)).await;
    assert!(receipt.body.contains("@ziyo_bot") && receipt.body.contains(&code));
}

#[tokio::test]
async fn reminders_on_the_day_and_the_owners_evening_summary() {
    let c = centre().await;
    let db = &c.app.state.db;
    crate::money::ensure_charges(db, c.app.state.now().date(), 0)
        .await
        .unwrap();
    let code = telegram::student_code(db, c.ali).await.unwrap();
    telegram::handle_message(db, 555, &code, 0).await.unwrap();
    let owner_code = telegram::owner_code(db).await.unwrap();
    telegram::handle_message(db, 900, &owner_code, 0)
        .await
        .unwrap();
    let today = c.app.state.now().date();
    sqlx::query("UPDATE telegram SET remind_day = ?, summary_hour = 20")
        .bind(i64::from(today.day().min(28)))
        .execute(db)
        .await
        .unwrap();
    let morning = c
        .app
        .state
        .now()
        .replace_time(Time::from_hms(8, 0, 0).unwrap());
    let evening = c
        .app
        .state
        .now()
        .replace_time(Time::from_hms(21, 0, 0).unwrap());

    telegram::run_daily_jobs_at(&c.app.state, morning)
        .await
        .unwrap();
    assert!(
        outbox(&c.app).await.is_empty(),
        "no reminders before 10:00, no summary before 20:00"
    );
    if today.day() <= 28 {
        telegram::run_daily_jobs_at(&c.app.state, evening)
            .await
            .unwrap();
        telegram::run_daily_jobs_at(&c.app.state, evening)
            .await
            .unwrap();
        let messages = outbox(&c.app).await;
        assert_eq!(
            messages.len(),
            2,
            "one reminder, one summary, each once: {messages:?}"
        );
        assert!(
            messages
                .iter()
                .any(|(chat, text)| *chat == 555 && text.contains("Reminder: Ali Valiyev"))
        );
        assert!(
            messages
                .iter()
                .any(|(chat, text)| *chat == 900 && text.contains("Total owed:"))
        );
    }
}

#[tokio::test]
async fn the_outbox_retries_later_and_gives_up_on_blocked_chats() {
    let c = centre().await;
    let db = &c.app.state.db;
    let code = telegram::student_code(db, c.ali).await.unwrap();
    telegram::handle_message(db, 555, &code, 0).await.unwrap();
    telegram::handle_message(db, 556, &code, 0).await.unwrap();
    for (chat, key) in [(555, "a"), (556, "b"), (557, "c")] {
        store::telegram::enqueue(db, chat, "hello", key, 100)
            .await
            .unwrap();
    }
    let calls = Mutex::new(vec![]);
    let sent = telegram::send_waiting(db, 100, |chat, _text| {
        calls.lock().unwrap().push(chat);
        match chat {
            555 => Ok(()),
            556 => Err(SendError::Never(
                "Forbidden: bot was blocked by the user".into(),
            )),
            _ => Err(SendError::Later("no internet".into())),
        }
    })
    .await
    .unwrap();
    assert_eq!(sent, 1);
    assert_eq!(*calls.lock().unwrap(), vec![555, 556, 557]);
    // The blocked chat is unlinked and given up; the other waits a minute.
    assert_eq!(
        store::telegram::chats_of(db, c.ali).await.unwrap(),
        vec![555]
    );
    let again = telegram::send_waiting(db, 120, |_, _| Ok(()))
        .await
        .unwrap();
    assert_eq!(again, 0, "not before its retry time");
    let later = telegram::send_waiting(db, 200, |_, _| Ok(()))
        .await
        .unwrap();
    assert_eq!(later, 1, "only the one that can still be sent");
    let (waiting, sent, error) = store::telegram::outbox_status(db, telegram::MAX_ATTEMPTS)
        .await
        .unwrap();
    assert_eq!((waiting, sent), (0, 2));
    assert!(error.contains("blocked") || error.contains("internet"));
}

#[tokio::test]
async fn the_telegram_tab_is_for_the_owner_and_checks_the_token() {
    let (app, owner) = TestApp::with_owner().await;
    app.add_user("desk", "secret1", Role::Reception).await;
    let desk = app.login("desk", "secret1").await;
    assert_eq!(
        app.get("/settings/telegram", Some(&desk)).await.status,
        StatusCode::FORBIDDEN
    );
    let page = app.get("/settings/telegram", Some(&owner)).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("/start OWN"));

    let form = |token: &'static str, enabled: bool| {
        let mut f = vec![
            ("token", token),
            ("remind_day", "5"),
            ("summary_hour", "20"),
            ("notify_absence", "on"),
        ];
        if enabled {
            f.push(("enabled", "on"));
        }
        f
    };
    let r = app
        .post("/settings/telegram", &form("", true), Some(&owner))
        .await;
    assert!(r.body.contains("Paste the bot"), "no token yet");
    let r = app
        .post("/settings/telegram", &form("hello", false), Some(&owner))
        .await;
    assert!(r.body.contains("does not look like a bot token"));
    let r = app
        .post("/settings/telegram", &form(TOKEN, true), Some(&owner))
        .await;
    assert_eq!(r.location(), "/settings/telegram?ok=notice.saved");
    // An empty field keeps the saved token.
    app.post("/settings/telegram", &form("", true), Some(&owner))
        .await;
    let saved = store::telegram::get(&app.state.db).await.unwrap();
    assert_eq!(saved.token, TOKEN);
    assert!(saved.enabled && saved.notify_absence && !saved.notify_payment);
    // The token is never written back into the page.
    let page = app.get("/settings/telegram", Some(&owner)).await;
    assert!(!page.body.contains(TOKEN));
}

#[tokio::test]
async fn the_student_card_shows_the_code_and_can_stop_messages() {
    let c = centre().await;
    let card = c
        .app
        .get(&format!("/students/{}", c.ali), Some(&c.owner))
        .await;
    let code = telegram::student_code(&c.app.state.db, c.ali)
        .await
        .unwrap();
    assert!(card.body.contains(&format!("/start {code}")));
    assert!(
        card.body
            .contains(&format!("https://t.me/ziyo_bot?start={code}"))
    );
    assert!(card.body.contains("<svg"), "a QR code to scan");
    telegram::handle_message(&c.app.state.db, 555, &code, 0)
        .await
        .unwrap();
    let r = c
        .app
        .post(
            &format!("/students/{}/telegram/unlink", c.ali),
            &[],
            Some(&c.owner),
        )
        .await;
    assert!(r.location().ends_with("ok=notice.tg_unlinked"));
    assert!(
        store::telegram::chats_of(&c.app.state.db, c.ali)
            .await
            .unwrap()
            .is_empty()
    );
}
