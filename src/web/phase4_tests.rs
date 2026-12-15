//! Tests of the phase 4 money pages and rules: monthly charges, payments and receipts,
//! cancelling, leaving and discounts, refunds and adjustments, the day's cash and debtors.
//! Dates are worked out from today, so the tests pass whatever day they run on.

use axum::http::StatusCode;
use time::{Date, Duration};

use crate::auth::Role;
use crate::billing::{self, Period};
use crate::format::iso_date;
use crate::schedule::{Weekdays, month_bounds};
use crate::testing::TestApp;

const PRICE: i64 = 400_000;
/// Monday, Wednesday, Friday.
const MWF: i64 = 0b10101;

/// The first day of the month `n` months before today's.
fn months_ago(today: Date, n: u32) -> Date {
    let mut first = month_bounds(today).0;
    for _ in 0..n {
        first = month_bounds(first - Duration::days(1)).0;
    }
    first
}

struct Setup {
    app: TestApp,
    owner: String,
    desk: String,
    group: i64,
    student: i64,
    today: Date,
}

/// A Mon/Wed/Fri group at 400 000 that started a year ago, one student (not yet in it), and a
/// reception login.
async fn setup() -> Setup {
    let (app, owner) = TestApp::with_owner().await;
    let today = app.state.now().date();
    let db = &app.state.db;
    sqlx::query("INSERT INTO courses (name, default_price) VALUES ('English', 400000)")
        .execute(db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO rooms (name) VALUES ('Room 1')")
        .execute(db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO teachers (full_name, created_at) VALUES ('Dilnoza', 0)")
        .execute(db)
        .await
        .unwrap();
    let group = sqlx::query(
        "INSERT INTO study_groups (name, course_id, teacher_id, room_id, monthly_price, weekdays,
             start_minute, length_minutes, start_date, created_at)
         VALUES ('A1', 1, 1, 1, ?, ?, 540, 90, ?, 0)",
    )
    .bind(PRICE)
    .bind(MWF)
    .bind(today - Duration::days(365))
    .execute(db)
    .await
    .unwrap()
    .last_insert_rowid();
    let student = sqlx::query(
        "INSERT INTO students (full_name, parent_phone, search_key, created_at)
         VALUES ('Ali Valiyev', '+998 90 765 43 21', '', 0)",
    )
    .execute(db)
    .await
    .unwrap()
    .last_insert_rowid();
    app.add_user("desk", "secret1", Role::Reception).await;
    let desk = app.login("desk", "secret1").await;
    Setup {
        app,
        owner,
        desk,
        group,
        student,
        today,
    }
}

impl Setup {
    async fn enrol(&self, joined_on: Date) -> i64 {
        let r = self
            .app
            .post(
                &format!("/students/{}/enrol", self.student),
                &[
                    ("group_id", &self.group.to_string()),
                    ("joined_on", &iso_date(joined_on)),
                ],
                Some(&self.desk),
            )
            .await;
        assert!(
            r.location().ends_with("ok=notice.enrolled"),
            "{}",
            r.location()
        );
        sqlx::query_scalar("SELECT id FROM enrollments WHERE student_id = ? AND left_on IS NULL")
            .bind(self.student)
            .fetch_one(&self.app.state.db)
            .await
            .unwrap()
    }

    async fn charged(&self) -> i64 {
        sqlx::query_scalar("SELECT COALESCE(SUM(amount), 0) FROM charges")
            .fetch_one(&self.app.state.db)
            .await
            .unwrap()
    }

    async fn pay(&self, amount: &str, method: &str, enrollment: i64, cookie: &str) -> String {
        let r = self
            .app
            .post(
                &format!("/students/{}/pay", self.student),
                &[
                    ("enrollment_id", &enrollment.to_string()),
                    ("amount", amount),
                    ("method", method),
                    ("note", ""),
                ],
                Some(cookie),
            )
            .await;
        r.location().to_owned()
    }

    async fn balance(&self) -> i64 {
        let charged = self.charged().await;
        let paid: i64 = sqlx::query_scalar(
            "SELECT COALESCE(SUM(amount), 0) FROM payments WHERE cancelled_at IS NULL",
        )
        .fetch_one(&self.app.state.db)
        .await
        .unwrap();
        charged - paid
    }

    fn period(&self, joined_on: Date, left_on: Option<Date>) -> Period {
        Period {
            weekdays: Weekdays::from_bits(MWF).unwrap(),
            group_start: self.today - Duration::days(365),
            group_end: None,
            joined_on,
            left_on,
        }
    }
}

#[tokio::test]
async fn every_month_is_charged_once() {
    let s = setup().await;
    s.enrol(months_ago(s.today, 2)).await;
    // Two whole months before this one, and this one: three full months.
    assert_eq!(s.charged().await, 3 * PRICE);
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM charges")
        .fetch_one(&s.app.state.db)
        .await
        .unwrap();
    assert_eq!(count, 3);
    // Running it again makes nothing new.
    let made = crate::money::ensure_charges(&s.app.state.db, s.today, 0)
        .await
        .unwrap();
    assert_eq!(made, 0);
    assert_eq!(s.charged().await, 3 * PRICE);

    let card = s
        .app
        .get(&format!("/students/{}", s.student), Some(&s.desk))
        .await;
    assert!(
        card.body.contains("Owes: 1\u{a0}200\u{a0}000"),
        "{}",
        card.body
    );
}

#[tokio::test]
async fn joining_this_month_pays_for_the_lessons_left() {
    let s = setup().await;
    s.enrol(s.today).await;
    let expected = billing::monthly_charge(PRICE, &s.period(s.today, None), s.today, 1000);
    assert_eq!(s.charged().await, expected);
}

#[tokio::test]
async fn payments_reduce_the_debt_and_print_a_receipt() {
    let s = setup().await;
    let enrollment = s.enrol(months_ago(s.today, 2)).await;

    let location = s.pay("400 000", "cash", enrollment, &s.desk).await;
    assert!(
        location.starts_with("/payments/")
            && location.ends_with("/receipt?ok=notice.payment_taken"),
        "{location}"
    );
    let receipt = s.app.get(&location, Some(&s.desk)).await;
    assert_eq!(receipt.status, StatusCode::OK);
    assert!(
        receipt.body.contains("Receipt &numero;1") || receipt.body.contains("Receipt №1"),
        "{}",
        receipt.body
    );
    assert!(receipt.body.contains("400\u{a0}000"));
    assert!(receipt.body.contains("Still owes"));

    s.pay("400000", "card", enrollment, &s.desk).await;
    let numbers: Vec<i64> = sqlx::query_scalar("SELECT receipt_no FROM payments ORDER BY id")
        .fetch_all(&s.app.state.db)
        .await
        .unwrap();
    assert_eq!(numbers, vec![1, 2]);
    assert_eq!(s.balance().await, PRICE);

    // One month is left unpaid.
    let debtors = s.app.get("/money/debtors", Some(&s.desk)).await;
    assert!(debtors.body.contains("Ali Valiyev"));
    assert!(
        debtors.body.contains("<td class=\"num\">1</td>"),
        "{}",
        debtors.body
    );
    s.pay("400000", "transfer", enrollment, &s.desk).await;
    let debtors = s.app.get("/money/debtors", Some(&s.desk)).await;
    assert!(!debtors.body.contains("Ali Valiyev"));
    assert!(debtors.body.contains("Nobody owes anything."));
}

#[tokio::test]
async fn a_payment_needs_a_sum_and_one_of_the_students_groups() {
    let s = setup().await;
    let enrollment = s.enrol(s.today).await;
    let url = format!("/students/{}/pay", s.student);
    let r = s
        .app
        .post(
            &url,
            &[
                ("enrollment_id", &enrollment.to_string()),
                ("amount", "0"),
                ("method", "cash"),
            ],
            Some(&s.desk),
        )
        .await;
    assert!(r.body.contains("Enter the sum paid"));
    let r = s
        .app
        .post(
            &url,
            &[
                ("enrollment_id", "999"),
                ("amount", "1000"),
                ("method", "cash"),
            ],
            Some(&s.desk),
        )
        .await;
    assert!(r.body.contains("Choose the group the payment is for."));
    let r = s
        .app
        .post(
            &url,
            &[
                ("enrollment_id", &enrollment.to_string()),
                ("amount", "1000"),
                ("method", "gold"),
            ],
            Some(&s.desk),
        )
        .await;
    assert!(r.body.contains("Choose how it was paid."));
    let paid: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM payments")
        .fetch_one(&s.app.state.db)
        .await
        .unwrap();
    assert_eq!(paid, 0);
    // Teachers cannot take payments.
    s.app.add_user("teach", "secret1", Role::Teacher).await;
    let teacher = s.app.login("teach", "secret1").await;
    assert_eq!(
        s.app.get(&url, Some(&teacher)).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        s.app.get("/money", Some(&teacher)).await.status,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn only_the_owner_cancels_a_payment_and_it_stops_counting() {
    let s = setup().await;
    let enrollment = s.enrol(months_ago(s.today, 0)).await;
    s.pay("100000", "cash", enrollment, &s.desk).await;
    let before = s.balance().await;
    let payment: i64 = sqlx::query_scalar("SELECT id FROM payments")
        .fetch_one(&s.app.state.db)
        .await
        .unwrap();
    let url = format!("/payments/{payment}/cancel");

    let r = s
        .app
        .post(&url, &[("reason", "mistake")], Some(&s.desk))
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = s.app.post(&url, &[("reason", " ")], Some(&s.owner)).await;
    assert!(r.location().ends_with("err=notice.cancel_needs_reason"));
    let r = s
        .app
        .post(&url, &[("reason", "typed the wrong sum")], Some(&s.owner))
        .await;
    assert!(r.location().ends_with("ok=notice.payment_cancelled"));
    assert_eq!(s.balance().await, before + 100_000);

    // Still listed on the day's cash, struck through, and not in the total.
    let cash = s.app.get("/money", Some(&s.desk)).await;
    assert!(cash.body.contains("cancelled-row"));
    assert!(cash.body.contains("typed the wrong sum"));
    assert!(cash.body.contains("<strong>0\u{a0}so"), "{}", cash.body);
    let again = s
        .app
        .post(&url, &[("reason", "twice")], Some(&s.owner))
        .await;
    assert!(again.location().ends_with("err=notice.already_cancelled"));
}

#[tokio::test]
async fn leaving_recalculates_the_month_of_the_last_day() {
    let s = setup().await;
    let joined = months_ago(s.today, 2);
    let enrollment = s.enrol(joined).await;
    let r = s
        .app
        .post(
            &format!("/enrollments/{enrollment}/leave"),
            &[("left_on", &iso_date(s.today))],
            Some(&s.desk),
        )
        .await;
    assert!(r.location().ends_with("ok=notice.left_group"));
    let this_month =
        billing::monthly_charge(PRICE, &s.period(joined, Some(s.today)), s.today, 1000);
    assert_eq!(s.charged().await, 2 * PRICE + this_month);
}

#[tokio::test]
async fn a_new_discount_changes_this_month_not_the_past() {
    let s = setup().await;
    let enrollment = s.enrol(months_ago(s.today, 2)).await;
    let r = s
        .app
        .post(
            &format!("/enrollments/{enrollment}/discount"),
            &[("kind", "percent"), ("value", "50")],
            Some(&s.owner),
        )
        .await;
    assert!(r.location().ends_with("ok=notice.saved"));
    assert_eq!(s.charged().await, 2 * PRICE + PRICE / 2);
}

#[tokio::test]
async fn refunds_and_adjustments_are_for_the_owner() {
    let s = setup().await;
    let enrollment = s.enrol(months_ago(s.today, 0)).await;
    // Paid 300 000 more than this month's fee.
    s.pay(&(PRICE + 300_000).to_string(), "cash", enrollment, &s.desk)
        .await;
    assert_eq!(s.balance().await, -300_000);
    let refund = format!("/students/{}/refund", s.student);
    let id = enrollment.to_string();
    let back_300k = [
        ("enrollment_id", id.as_str()),
        ("amount", "300000"),
        ("method", "cash"),
    ];
    let back_400k = [
        ("enrollment_id", id.as_str()),
        ("amount", "400000"),
        ("method", "cash"),
    ];

    assert_eq!(
        s.app.post(&refund, &back_300k, Some(&s.desk)).await.status,
        StatusCode::FORBIDDEN
    );
    let r = s.app.post(&refund, &back_400k, Some(&s.owner)).await;
    assert!(r.location().ends_with("err=notice.refund_too_big"));
    let r = s.app.post(&refund, &back_300k, Some(&s.owner)).await;
    assert!(
        r.location().ends_with("/receipt?ok=notice.refund_made"),
        "{}",
        r.location()
    );
    assert_eq!(s.balance().await, 0);
    let receipt = s
        .app
        .get(r.location().split('?').next().unwrap(), Some(&s.owner))
        .await;
    assert!(receipt.body.contains("Refund"));

    let adjust = format!("/enrollments/{enrollment}/adjust");
    let r = s
        .app
        .post(
            &adjust,
            &[("amount", "-100000"), ("reason", "pause")],
            Some(&s.desk),
        )
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = s
        .app
        .post(
            &adjust,
            &[("amount", "-100000"), ("reason", "")],
            Some(&s.owner),
        )
        .await;
    assert!(r.location().ends_with("err=notice.adjust_needs_reason"));
    let r = s
        .app
        .post(
            &adjust,
            &[("amount", "-100 000"), ("reason", "pause")],
            Some(&s.owner),
        )
        .await;
    assert!(r.location().ends_with("ok=notice.adjusted"));
    assert_eq!(s.balance().await, -100_000);
    let card = s
        .app
        .get(&format!("/students/{}", s.student), Some(&s.owner))
        .await;
    assert!(card.body.contains("Adjustment: pause"));
    assert!(card.body.contains("Paid ahead: 100\u{a0}000"));
}

#[tokio::test]
async fn the_days_cash_is_added_up_by_method_and_person() {
    let s = setup().await;
    let enrollment = s.enrol(months_ago(s.today, 1)).await;
    s.pay("100000", "cash", enrollment, &s.desk).await;
    s.pay("200000", "card", enrollment, &s.owner).await;
    let cash = s.app.get("/money", Some(&s.desk)).await;
    assert!(cash.body.contains("300\u{a0}000"), "the total");
    assert!(cash.body.contains("Cash (1)") && cash.body.contains("Card (1)"));
    assert!(
        cash.body.contains("desk &mdash; 100\u{a0}000")
            || cash.body.contains("desk — 100\u{a0}000"),
        "{}",
        cash.body
    );
    assert!(cash.body.contains("Owner Person"));
    // Another day is empty.
    let yesterday = s
        .app
        .get(
            &format!("/money?date={}", iso_date(s.today - Duration::days(1))),
            Some(&s.desk),
        )
        .await;
    assert!(yesterday.body.contains("No payments on this day."));
}

#[tokio::test]
async fn the_owner_sets_the_rounding_step() {
    let s = setup().await;
    let form = |step: &'static str| {
        [
            ("centre_name", "Ziyo"),
            ("language", "en"),
            ("currency", "so'm"),
            ("rounding_step", step),
        ]
    };
    let r = s.app.post("/settings", &form("7"), Some(&s.owner)).await;
    assert!(r.body.contains("Choose a rounding step."));
    let r = s.app.post("/settings", &form("500"), Some(&s.owner)).await;
    assert_eq!(r.location(), "/settings?saved=1");
    assert_eq!(
        crate::money::rounding_step(&s.app.state.db).await.unwrap(),
        500
    );
}
