//! The start page at the desk: today's lessons, today's cash, debts, and how many students there
//! are. The owner also sees this month's income.

use askama::Template;
use axum::extract::State;
use axum::response::{IntoResponse, Redirect, Response};

use super::attendance::{DayLesson, lessons_on};
use super::{Page, render};
use crate::auth::{CurrentUser, RequireOwner, Role};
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
    /// No courses yet: show the first steps instead (reception).
    first_steps: bool,
    /// The owner's "Getting started" list, until every step is done or the owner hides it.
    checklist: Vec<Step>,
}

/// One step of setting up a new centre.
pub struct Step {
    pub label: &'static str,
    pub href: &'static str,
    pub done: bool,
    /// Nice to have; the list goes away without it.
    pub optional: bool,
}

/// The owner's list of what a new centre sets up, each step ticked when it is done. Empty when
/// everything needed is done or the owner hid it.
async fn checklist(state: &AppState, page: &Page) -> AppResult<Vec<Step>> {
    let progress = store::settings::setup_progress(&state.db).await?;
    if progress.hidden {
        return Ok(vec![]);
    }
    let site = store::website::get(&state.db).await?;
    let has_logo = store::images::versions(&state.db)
        .await?
        .contains_key("logo");
    let own_texts = !site.show_samples
        || [
            &site.advantages,
            &site.results,
            &site.testimonials,
            &site.faq,
        ]
        .iter()
        .all(|text| !text.trim().is_empty());
    let telegram = !store::telegram::get(&state.db).await?.token.is_empty();
    let step = |key: &'static str, href: &'static str, done: bool, optional: bool| Step {
        label: page.t(key),
        href,
        done,
        optional,
    };
    let steps = vec![
        step(
            "dashboard.check_courses",
            "/settings/courses",
            progress.courses > 0 && progress.rooms > 0,
            false,
        ),
        step(
            "dashboard.check_teachers",
            "/settings/teachers",
            progress.teachers > 0,
            false,
        ),
        step(
            "dashboard.check_groups",
            "/groups/new",
            progress.groups > 0,
            false,
        ),
        step(
            "dashboard.check_students",
            "/students",
            progress.students > 0,
            false,
        ),
        step(
            "dashboard.check_logins",
            "/settings/teachers",
            progress.teachers > 0 && progress.teachers_without_login == 0,
            false,
        ),
        step(
            "dashboard.check_contacts",
            "/settings/website",
            !site.phones.trim().is_empty() || !site.address.trim().is_empty(),
            false,
        ),
        step("dashboard.check_logo", "/settings/website", has_logo, false),
        step(
            "dashboard.check_texts",
            "/settings/website",
            own_texts,
            false,
        ),
        step(
            "dashboard.check_telegram",
            "/settings/telegram",
            telegram,
            true,
        ),
    ];
    let all_done = steps.iter().all(|s| s.done || s.optional);
    Ok(if all_done { vec![] } else { steps })
}

impl DashboardPage {
    fn steps_done(&self) -> usize {
        self.checklist.iter().filter(|s| s.done).count()
    }
}

/// The owner hides the "Getting started" list.
pub async fn hide_checklist(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
) -> AppResult<Response> {
    store::settings::hide_checklist(&state.db).await?;
    crate::audit::record(
        &state.db,
        state.now_unix(),
        Some(user.id),
        "checklist.hidden",
        "",
    )
    .await?;
    Ok(Redirect::to("/dashboard").into_response())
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
    let checklist = if user.role == Role::Owner {
        checklist(&state, &p).await?
    } else {
        vec![]
    };
    let first_steps = user.role != Role::Owner && store::courses::list(&state.db).await?.is_empty();
    render(DashboardPage {
        checklist,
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
