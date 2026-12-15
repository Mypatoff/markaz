//! The start page at the desk: today's lessons, today's cash, debts, and how many students there
//! are. The owner also sees this month's income.

use askama::Template;
use axum::extract::State;
use axum::response::{IntoResponse, Redirect, Response};

use super::attendance::{DayLesson, lessons_on};
use super::{Page, render};
use crate::auth::{CurrentUser, Role};
use crate::error::AppResult;
use crate::money::{self, Debtor};
use crate::schedule::month_bounds;
use crate::state::AppState;
use crate::store;

/// How many debtors the start page lists.
const TOP_DEBTORS: usize = 5;

#[derive(Template)]
#[template(path = "dashboard.html")]
struct DashboardPage {
    p: Page,
    lessons: Vec<DayLesson>,
    cash_today: i64,
    payments_today: usize,
    debt_total: i64,
    debtors_count: usize,
    top_debtors: Vec<Debtor>,
    active_students: i64,
    new_this_month: i64,
    left_this_month: i64,
    /// Only filled for the owner.
    income_this_month: Option<i64>,
    /// No courses yet: show the first steps instead.
    first_steps: bool,
}

impl DashboardPage {
    fn income(&self) -> i64 {
        self.income_this_month.unwrap_or(0)
    }

    fn lessons_marked(&self) -> usize {
        self.lessons
            .iter()
            .filter(|l| l.is_marked() || l.cancelled)
            .count()
    }
}

pub async fn show(State(state): State<AppState>, user: CurrentUser) -> AppResult<Response> {
    // Teachers and students have their own phone pages; only the desk sees this one.
    if !matches!(user.role, Role::Owner | Role::Reception) {
        return Ok(Redirect::to(user.role.home()).into_response());
    }
    let p = Page::for_user(&state, &user, "dashboard", "/dashboard").await?;
    let today = p.today;
    money::ensure_charges(&state.db, today, state.now_unix()).await?;

    let lessons = lessons_on(&state, today, None).await?;
    let payments = store::payments::on_day(&state.db, today).await?;
    let cash_today = payments.iter().map(|x| x.counted()).sum();
    let payments_today = payments.iter().filter(|x| !x.cancelled).count();
    let debtors = money::debtors(&state.db, None, None).await?;
    let debt_total = debtors.iter().map(|d| d.debt).sum();
    let debtors_count = debtors.len();
    let top_debtors = debtors.into_iter().take(TOP_DEBTORS).collect();
    let (first, last) = month_bounds(today);
    let active_students = store::reports::active_students_on(&state.db, today).await?;
    let new_this_month = store::reports::new_students_between(&state.db, first, last).await?;
    let left_this_month = store::reports::students_who_left_between(&state.db, first, last).await?;
    let income_this_month = if user.role == Role::Owner {
        let groups = store::reports::income_by_group(&state.db, first, last).await?;
        Some(groups.iter().map(|g| g.amount).sum())
    } else {
        None
    };
    let first_steps = store::courses::list(&state.db).await?.is_empty();
    render(DashboardPage {
        p,
        lessons,
        cash_today,
        payments_today,
        debt_total,
        debtors_count,
        top_debtors,
        active_students,
        new_this_month,
        left_this_month,
        income_this_month,
        first_steps,
    })
}
