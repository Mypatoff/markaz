//! The student's own page (`/me`), for the student or their parent on a phone: their groups and
//! when they meet, this month's attendance, and their money. A student's login sees nothing else,
//! and never another student.

use askama::Template;
use axum::extract::State;
use axum::response::Response;
use time::Date;

use super::telegram::StudentTelegram;
use super::{Page, render};
use crate::auth::RequireStudent;
use crate::error::AppResult;
use crate::i18n;
use crate::money;
use crate::schedule::month_bounds;
use crate::state::AppState;
use crate::store;
use crate::store::lessons::Mark;
use crate::store::payments::Payment;

/// How many payments the page lists (newest first).
const PAYMENTS_SHOWN: usize = 10;

pub struct MyMark {
    pub day: Date,
    pub label: &'static str,
    pub class: &'static str,
}

pub struct MyGroup {
    pub name: String,
    pub course: String,
    pub teacher: String,
    pub room: String,
    pub weekdays: i64,
    pub start_minute: i64,
    pub length_minutes: i64,
    /// Positive: owes this much in this group. Negative: paid ahead.
    pub balance: i64,
    /// This month's marks, oldest first.
    pub marks: Vec<MyMark>,
    /// Lessons this month the student came to (on time or late) and missed.
    pub came: usize,
    pub missed: usize,
}

#[derive(Template)]
#[template(path = "me/home.html")]
struct MyPage {
    p: Page,
    name: String,
    groups: Vec<MyGroup>,
    month_label: String,
    /// What is owed in all groups together (0 when nothing), or paid ahead.
    owed: i64,
    ahead: i64,
    payments: Vec<Payment>,
    telegram: Option<StudentTelegram>,
}

impl MyPage {
    fn method_label(&self, payment: &Payment) -> &'static str {
        self.p.t(payment.method.label_key())
    }
}

pub async fn home(
    State(state): State<AppState>,
    RequireStudent(user, student_id): RequireStudent,
) -> AppResult<Response> {
    let p = Page::for_user(&state, &user, "me", "/me").await?;
    let Some(student) = store::students::get(&state.db, student_id).await? else {
        return Err(anyhow::anyhow!("the student of login {} is missing", user.login).into());
    };
    money::ensure_charges(&state.db, p.today, state.now_unix()).await?;
    let balances = money::student_balances(&state.db, student_id, p.today).await?;
    let (first, last) = month_bounds(p.today);
    let marks =
        store::lessons::marks_for_student_between(&state.db, student_id, first, last).await?;

    let mut groups = vec![];
    for e in store::enrollments::for_student(&state.db, student_id).await? {
        if !e.is_current(p.today) {
            continue;
        }
        let room = store::groups::get(&state.db, e.group_id, p.today)
            .await?
            .map(|g| g.room_name)
            .unwrap_or_default();
        let mine: Vec<_> = marks.iter().filter(|m| m.group_id == e.group_id).collect();
        groups.push(MyGroup {
            came: mine
                .iter()
                .filter(|m| matches!(m.status, Mark::Present | Mark::Late))
                .count(),
            missed: mine.iter().filter(|m| m.status == Mark::Absent).count(),
            marks: mine
                .iter()
                .map(|m| MyMark {
                    day: m.day,
                    label: i18n::get(p.lang, m.status.label_key()),
                    class: m.status.code(),
                })
                .collect(),
            balance: balances
                .iter()
                .find(|b| b.enrollment_id == e.id)
                .map_or(0, |b| b.balance()),
            name: e.group_name,
            course: e.course_name,
            teacher: e.teacher_name,
            room,
            weekdays: e.weekdays,
            start_minute: e.start_minute,
            length_minutes: e.length_minutes,
        });
    }

    let total: i64 = balances.iter().map(|b| b.balance()).sum();
    let mut payments: Vec<Payment> = store::payments::for_student(&state.db, student_id)
        .await?
        .into_iter()
        .filter(|pay| !pay.cancelled)
        .collect();
    payments.reverse();
    payments.truncate(PAYMENTS_SHOWN);
    let month_label = format!(
        "{} {}",
        i18n::get(p.lang, &format!("month.{}", u8::from(first.month()))),
        first.year()
    );
    let telegram = super::telegram::for_student(&state, student_id).await?;
    render(MyPage {
        p,
        name: student.full_name,
        groups,
        month_label,
        owed: total.max(0),
        ahead: (-total).max(0),
        payments,
        telegram,
    })
}
