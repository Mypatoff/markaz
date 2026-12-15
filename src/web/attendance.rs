//! Attendance: the day's lessons (desk), one lesson's marks (desk and teachers' phones),
//! cancelling, make-up lessons, a group's month grid, and the teachers' phone pages under `/t`.

use std::collections::HashMap;

use askama::Template;
use axum::extract::{Form, Path, Query, State};
use axum::response::Response;
use serde::Deserialize;
use time::{Date, Duration};

use super::{
    Notice, NoticeQuery, Page, forbidden, not_found_page, redirect_err, redirect_ok, render,
};
use crate::auth::{CurrentUser, RequireStaff, RequireTeacher, Role};
use crate::error::AppResult;
use crate::format;
use crate::i18n;
use crate::schedule::month_bounds;
use crate::state::AppState;
use crate::store::days_off::DayOff;
use crate::store::groups::{Filter, Group, GroupStatus};
use crate::store::lessons::{Lesson, Mark};
use crate::store::payments::{Method, NewPayment};
use crate::{audit, store, telegram};

/// Teachers may mark today's lessons and those of this many days before.
pub const TEACHER_DAYS_BACK: i64 = 1;

// ---------------------------------------------------------------------------------- the day's lessons

/// A lesson on a day, for the lists: by the timetable, or a lesson row (make-up, cancelled).
pub struct DayLesson {
    pub group: Group,
    pub day: Date,
    pub start_minute: i64,
    pub length_minutes: i64,
    pub cancelled: bool,
    pub extra: bool,
    /// Students in the group on that day.
    pub students: i64,
    /// Students with a mark, and how many of them came.
    pub marked: i64,
    pub came: i64,
}

impl DayLesson {
    pub fn url(&self) -> String {
        lesson_url(self.group.id, self.day)
    }

    pub fn is_marked(&self) -> bool {
        self.marked > 0
    }
}

fn lesson_url(group_id: i64, day: Date) -> String {
    format!("/attendance/{group_id}/{}", format::iso_date(day))
}

/// The lessons on `day`, by start time. `teacher_id` keeps only that teacher's groups.
pub async fn lessons_on(
    state: &AppState,
    day: Date,
    teacher_id: Option<i64>,
) -> AppResult<Vec<DayLesson>> {
    let is_day_off = store::days_off::get(&state.db, day).await?.is_some();
    let filter = Filter {
        teacher_id,
        ..Filter::default()
    };
    let groups = store::groups::list(&state.db, &filter, day).await?;
    let rows = store::lessons::on_day(&state.db, day).await?;
    let counts: HashMap<i64, (i64, i64)> = store::lessons::counts_on_day(&state.db, day)
        .await?
        .into_iter()
        .map(|(lesson, marked, came)| (lesson, (marked, came)))
        .collect();
    let students: HashMap<i64, i64> = store::enrollments::counts_on(&state.db, day)
        .await?
        .into_iter()
        .collect();

    let mut lessons = vec![];
    for group in groups {
        let row = rows.iter().find(|l| l.group_id == group.id);
        let planned = !is_day_off && group.has_lesson_on(day);
        if !planned && row.is_none() {
            continue;
        }
        let (marked, came) = row
            .and_then(|l| counts.get(&l.id).copied())
            .unwrap_or((0, 0));
        lessons.push(DayLesson {
            day,
            start_minute: row.map_or(group.start_minute, |l| l.start_minute),
            length_minutes: row.map_or(group.length_minutes, |l| l.length_minutes),
            cancelled: row.is_some_and(|l| l.cancelled),
            extra: row.is_some_and(|l| l.extra),
            students: students.get(&group.id).copied().unwrap_or(0),
            marked,
            came,
            group,
        });
    }
    lessons.sort_by_key(|l| (l.start_minute, l.group.name.to_lowercase()));
    Ok(lessons)
}

#[derive(Deserialize, Default)]
pub struct DayQuery {
    #[serde(default)]
    date: String,
}

#[derive(Template)]
#[template(path = "attendance/day.html")]
struct DayPage {
    p: Page,
    day: Date,
    day_off: Option<DayOff>,
    lessons: Vec<DayLesson>,
    prev: Date,
    next: Date,
}

/// The desk's attendance page: every lesson of one day (today unless another is picked).
pub async fn day(
    State(state): State<AppState>,
    RequireStaff(user): RequireStaff,
    Query(query): Query<DayQuery>,
) -> AppResult<Response> {
    let p = Page::for_user(&state, &user, "attendance", "/attendance").await?;
    let day = format::parse_date(&query.date).unwrap_or(p.today);
    let day_off = store::days_off::get(&state.db, day).await?;
    let lessons = lessons_on(&state, day, None).await?;
    render(DayPage {
        p,
        day,
        day_off,
        lessons,
        prev: day - Duration::days(1),
        next: day + Duration::days(1),
    })
}

// ---------------------------------------------------------------------------------- one lesson

/// Who may open a lesson: the desk always; a teacher only their own group, today or yesterday.
fn may_mark(user: &CurrentUser, group: &Group, day: Date, today: Date) -> bool {
    match user.role {
        Role::Owner | Role::Reception => true,
        Role::Student => false,
        Role::Teacher => {
            user.teacher_id == Some(group.teacher_id)
                && day <= today
                && day >= today - Duration::days(TEACHER_DAYS_BACK)
        }
    }
}

pub struct MarkOption {
    pub code: &'static str,
    pub label: &'static str,
    pub checked: bool,
}

pub struct MarkRow {
    pub student_id: i64,
    pub name: String,
    pub options: Vec<MarkOption>,
}

#[derive(Template)]
#[template(path = "attendance/lesson.html")]
struct LessonPage {
    p: Page,
    group: Group,
    day: Date,
    lesson: Option<Lesson>,
    day_off: Option<DayOff>,
    rows: Vec<MarkRow>,
    /// Where "Back" goes: the teacher's phone page or the desk's day list.
    back: String,
    notice: Option<Notice>,
}

impl LessonPage {
    fn is_cancelled(&self) -> bool {
        self.lesson.as_ref().is_some_and(|l| l.cancelled)
    }

    fn is_extra(&self) -> bool {
        self.lesson.as_ref().is_some_and(|l| l.extra)
    }

    fn start_minute(&self) -> i64 {
        self.lesson
            .as_ref()
            .map_or(self.group.start_minute, |l| l.start_minute)
    }

    fn length_minutes(&self) -> i64 {
        self.lesson
            .as_ref()
            .map_or(self.group.length_minutes, |l| l.length_minutes)
    }

    /// `09:00-10:30` of this lesson (its own time if it has a row, else the group's).
    fn time_text(&self) -> String {
        self.p
            .time_range(&self.start_minute(), &self.length_minutes())
    }
}

/// The group and the lesson row (if any) for `/attendance/{group}/{date}`, after checking the
/// date, that there is a lesson that day, and who is asking. `Err` is the page to send instead.
async fn find_lesson(
    state: &AppState,
    user: &CurrentUser,
    group_id: i64,
    date: &str,
) -> AppResult<Result<(Group, Date, Option<Lesson>, Option<DayOff>), Response>> {
    let today = state.now().date();
    let Some(day) = format::parse_date(date) else {
        return Ok(Err(not_found_page(state, user).await?));
    };
    let Some(group) = store::groups::get(&state.db, group_id, day).await? else {
        return Ok(Err(not_found_page(state, user).await?));
    };
    if !may_mark(user, &group, day, today) {
        return Ok(Err(forbidden(state, user).await));
    }
    let lesson = store::lessons::get(&state.db, group_id, day).await?;
    let day_off = store::days_off::get(&state.db, day).await?;
    let planned = day_off.is_none() && group.has_lesson_on(day);
    if !planned && lesson.is_none() {
        return Ok(Err(not_found_page(state, user).await?));
    }
    Ok(Ok((group, day, lesson, day_off)))
}

pub async fn lesson(
    State(state): State<AppState>,
    user: CurrentUser,
    Path((group_id, date)): Path<(i64, String)>,
    Query(query): Query<NoticeQuery>,
) -> AppResult<Response> {
    let (group, day, lesson, day_off) = match find_lesson(&state, &user, group_id, &date).await? {
        Ok(found) => found,
        Err(page) => return Ok(page),
    };
    let active = if user.role == Role::Teacher {
        "teacher"
    } else {
        "attendance"
    };
    let p = Page::for_user(&state, &user, active, &lesson_url(group_id, day)).await?;

    let marks: HashMap<i64, Mark> = match &lesson {
        Some(l) => store::lessons::marks(&state.db, l.id)
            .await?
            .into_iter()
            .collect(),
        None => HashMap::new(),
    };
    let rows = store::enrollments::in_group_on(&state.db, group_id, day)
        .await?
        .into_iter()
        .map(|e| MarkRow {
            options: Mark::ALL
                .iter()
                .map(|&mark| MarkOption {
                    code: mark.code(),
                    label: i18n::get(p.lang, mark.label_key()),
                    checked: marks.get(&e.student_id) == Some(&mark),
                })
                .collect(),
            student_id: e.student_id,
            name: e.student_name,
        })
        .collect();
    let back = if user.role == Role::Teacher {
        "/t".to_owned()
    } else {
        format!("/attendance?date={}", format::iso_date(day))
    };
    render(LessonPage {
        notice: query.notice(p.lang),
        p,
        group,
        day,
        lesson,
        day_off,
        rows,
        back,
    })
}

/// Saves the marks. The form has one field `m<student id>` per student who got a mark.
pub async fn save(
    State(state): State<AppState>,
    user: CurrentUser,
    Path((group_id, date)): Path<(i64, String)>,
    Form(form): Form<HashMap<String, String>>,
) -> AppResult<Response> {
    let (group, day, lesson, _) = match find_lesson(&state, &user, group_id, &date).await? {
        Ok(found) => found,
        Err(page) => return Ok(page),
    };
    let here = lesson_url(group_id, day);
    if lesson.as_ref().is_some_and(|l| l.cancelled) {
        return Ok(redirect_err(&here, "lesson_cancelled"));
    }
    // Only students who are in the group that day can get a mark.
    let members = store::enrollments::in_group_on(&state.db, group_id, day).await?;
    let marks: Vec<(i64, Mark)> = members
        .iter()
        .filter_map(|e| {
            let code = form.get(&format!("m{}", e.student_id))?;
            Some((e.student_id, Mark::from_code(code)?))
        })
        .collect();
    if marks.is_empty() {
        return Ok(redirect_err(&here, "nothing_marked"));
    }
    let now = state.now_unix();
    let lesson = match lesson {
        Some(l) => l,
        None => store::lessons::ensure(&state.db, &group, day, false, now).await?,
    };
    store::lessons::save_marks(&state.db, lesson.id, &marks, user.id, now).await?;
    // Parents linked on Telegram hear about an absence (once per lesson).
    telegram::on_attendance_saved(
        &state.db,
        &group,
        lesson.id,
        day,
        lesson.start_minute,
        &marks,
        now,
    )
    .await?;
    let details = format!(
        "{} {}: {} marks",
        group.name,
        format::iso_date(day),
        marks.len()
    );
    audit::record(&state.db, now, Some(user.id), "attendance.saved", &details).await?;
    if user.role == Role::Teacher {
        Ok(redirect_ok("/t", "attendance_saved"))
    } else {
        Ok(redirect_ok(&here, "attendance_saved"))
    }
}

/// The desk marks a lesson as not held (or held again).
async fn set_cancelled(
    state: &AppState,
    user: &CurrentUser,
    group_id: i64,
    date: &str,
    cancelled: bool,
) -> AppResult<Response> {
    let (group, day, lesson, _) = match find_lesson(state, user, group_id, date).await? {
        Ok(found) => found,
        Err(page) => return Ok(page),
    };
    let now = state.now_unix();
    let lesson = match lesson {
        Some(l) => l,
        None => store::lessons::ensure(&state.db, &group, day, false, now).await?,
    };
    store::lessons::set_cancelled(&state.db, lesson.id, cancelled).await?;
    let action = if cancelled {
        "lesson.cancelled"
    } else {
        "lesson.restored"
    };
    let details = format!("{} {}", group.name, format::iso_date(day));
    audit::record(&state.db, now, Some(user.id), action, &details).await?;
    let key = if cancelled {
        "lesson_cancelled"
    } else {
        "lesson_restored"
    };
    Ok(redirect_ok(&lesson_url(group_id, day), key))
}

pub async fn cancel(
    State(state): State<AppState>,
    RequireStaff(user): RequireStaff,
    Path((group_id, date)): Path<(i64, String)>,
) -> AppResult<Response> {
    set_cancelled(&state, &user, group_id, &date, true).await
}

pub async fn restore(
    State(state): State<AppState>,
    RequireStaff(user): RequireStaff,
    Path((group_id, date)): Path<(i64, String)>,
) -> AppResult<Response> {
    set_cancelled(&state, &user, group_id, &date, false).await
}

#[derive(Deserialize)]
pub struct ExtraForm {
    day: String,
}

/// Adds a make-up lesson on a day the group does not normally meet.
pub async fn add_extra(
    State(state): State<AppState>,
    RequireStaff(user): RequireStaff,
    Path(group_id): Path<i64>,
    Form(form): Form<ExtraForm>,
) -> AppResult<Response> {
    let back = format!("/groups/{group_id}");
    let Some(day) = format::parse_date(&form.day) else {
        return Ok(redirect_err(&back, "check_form"));
    };
    let Some(group) = store::groups::get(&state.db, group_id, day).await? else {
        return not_found_page(&state, &user).await;
    };
    if group.status == GroupStatus::Finished {
        return Ok(redirect_err(&back, "group_finished"));
    }
    let day_off = store::days_off::get(&state.db, day).await?;
    let planned = day_off.is_none() && group.has_lesson_on(day);
    let exists = store::lessons::get(&state.db, group_id, day)
        .await?
        .is_some();
    if planned || exists {
        // There already is a lesson that day: just open it.
        return Ok(redirect_ok(&lesson_url(group_id, day), "lesson_exists"));
    }
    let now = state.now_unix();
    store::lessons::ensure(&state.db, &group, day, true, now).await?;
    let details = format!("{} {}", group.name, format::iso_date(day));
    audit::record(
        &state.db,
        now,
        Some(user.id),
        "lesson.extra_added",
        &details,
    )
    .await?;
    Ok(redirect_ok(&lesson_url(group_id, day), "extra_added"))
}

// ---------------------------------------------------------------------------------- month grid

pub struct GridDay {
    pub day: Date,
    pub cancelled: bool,
    pub extra: bool,
}

pub struct GridCell {
    pub text: &'static str,
    /// CSS class: the mark's code, "cancelled", "none" (no mark yet) or "out" (not in the group).
    pub class: &'static str,
}

pub struct GridRow {
    pub student_id: i64,
    pub name: String,
    pub cells: Vec<GridCell>,
    pub came: i64,
    pub marked: i64,
}

impl GridRow {
    /// Share of marked lessons the student came to, in whole percent.
    pub fn percent(&self) -> i64 {
        if self.marked == 0 {
            0
        } else {
            self.came * 100 / self.marked
        }
    }
}

#[derive(Template)]
#[template(path = "attendance/month.html")]
struct MonthPage {
    p: Page,
    group: Group,
    month_label: String,
    prev_month: String,
    next_month: String,
    days: Vec<GridDay>,
    rows: Vec<GridRow>,
}

#[derive(Deserialize, Default)]
pub struct MonthQuery {
    #[serde(default)]
    month: String,
}

/// A group's month: one row per student, one column per lesson, a letter per mark.
pub async fn month(
    State(state): State<AppState>,
    RequireStaff(user): RequireStaff,
    Path(group_id): Path<i64>,
    Query(query): Query<MonthQuery>,
) -> AppResult<Response> {
    let today = state.now().date();
    let some_day = format::parse_month(&query.month).unwrap_or(today);
    let (first, last) = month_bounds(some_day);
    let Some(group) = store::groups::get(&state.db, group_id, today).await? else {
        return not_found_page(&state, &user).await;
    };
    let path = format!("/groups/{group_id}/attendance");
    let p = Page::for_user(&state, &user, "groups", &path).await?;

    // The columns: the timetable's days (not days off) and every lesson row of the month.
    let days_off: Vec<Date> = store::days_off::between(&state.db, first, last)
        .await?
        .into_iter()
        .map(|d| d.day)
        .collect();
    let rows_in_month = store::lessons::of_group_between(&state.db, group_id, first, last).await?;
    let mut day_list: Vec<Date> = match (group.is_active(), group.slot()) {
        (true, Some(slot)) => slot.lesson_days(first, last, &days_off),
        _ => vec![],
    };
    day_list.extend(rows_in_month.iter().map(|l| l.day));
    day_list.sort();
    day_list.dedup();
    let days: Vec<GridDay> = day_list
        .iter()
        .map(|&day| {
            let row = rows_in_month.iter().find(|l| l.day == day);
            GridDay {
                day,
                cancelled: row.is_some_and(|l| l.cancelled),
                extra: row.is_some_and(|l| l.extra),
            }
        })
        .collect();

    let marks: HashMap<(Date, i64), Mark> =
        store::lessons::group_marks_between(&state.db, group_id, first, last)
            .await?
            .into_iter()
            .map(|(day, student, mark)| ((day, student), mark))
            .collect();
    // A student can have left and come back within a month: several enrolments, one row.
    let enrolments = store::enrollments::in_group_between(&state.db, group_id, first, last).await?;
    let mut rows: Vec<GridRow> = vec![];
    for e in &enrolments {
        if rows.iter().any(|r| r.student_id == e.student_id) {
            continue;
        }
        let periods: Vec<_> = enrolments
            .iter()
            .filter(|x| x.student_id == e.student_id)
            .collect();
        let mut row = GridRow {
            student_id: e.student_id,
            name: e.student_name.clone(),
            cells: vec![],
            came: 0,
            marked: 0,
        };
        for d in &days {
            let enrolled = periods
                .iter()
                .any(|x| x.joined_on <= d.day && x.left_on.is_none_or(|left| left >= d.day));
            let cell = match marks.get(&(d.day, e.student_id)) {
                Some(&mark) if !d.cancelled => {
                    row.marked += 1;
                    if mark.came() {
                        row.came += 1;
                    }
                    GridCell {
                        text: i18n::get(p.lang, mark.letter_key()),
                        class: mark.code(),
                    }
                }
                _ if d.cancelled => GridCell {
                    text: "\u{d7}",
                    class: "cancelled",
                },
                _ if !enrolled => GridCell {
                    text: "",
                    class: "out",
                },
                _ => GridCell {
                    text: "",
                    class: "none",
                },
            };
            row.cells.push(cell);
        }
        rows.push(row);
    }

    let month_label = format!(
        "{} {}",
        i18n::get(p.lang, &format!("month.{}", u8::from(first.month()))),
        first.year()
    );
    render(MonthPage {
        p,
        group,
        month_label,
        prev_month: format::iso_month(first - Duration::days(1)),
        next_month: format::iso_month(last + Duration::days(1)),
        days,
        rows,
    })
}

// ---------------------------------------------------------------------------------- teachers' phones

#[derive(Template)]
#[template(path = "teacher/home.html")]
struct TeacherHome {
    p: Page,
    /// The login is linked to a teacher (otherwise there is nothing to show).
    linked: bool,
    /// What this teacher took today (payments recorded on the phone), to hand to the desk.
    taken_today: i64,
    today: Vec<DayLesson>,
    yesterday: Vec<DayLesson>,
    notice: Option<Notice>,
}

/// A teacher's start page: their lessons today and yesterday.
pub async fn teacher_home(
    State(state): State<AppState>,
    RequireTeacher(user): RequireTeacher,
    Query(query): Query<NoticeQuery>,
) -> AppResult<Response> {
    let p = Page::for_user(&state, &user, "teacher", "/t").await?;
    let (today, yesterday) = match user.teacher_id {
        Some(teacher_id) => (
            lessons_on(&state, p.today, Some(teacher_id)).await?,
            lessons_on(&state, p.today - Duration::days(1), Some(teacher_id)).await?,
        ),
        None => (vec![], vec![]),
    };
    let taken_today = store::payments::taken_by_on(&state.db, user.id, p.today).await?;
    render(TeacherHome {
        notice: query.notice(p.lang),
        taken_today,
        linked: user.teacher_id.is_some(),
        p,
        today,
        yesterday,
    })
}

/// One student on the teacher's group page.
pub struct TeacherStudent {
    pub enrollment_id: i64,
    pub name: String,
    /// What the student owes in this group (shown only when teachers take payments).
    pub owes: i64,
    /// How many lessons of this group the student missed this month.
    pub missed: i64,
}

pub struct TeacherGroup {
    pub group: Group,
    pub students: Vec<TeacherStudent>,
}

#[derive(Template)]
#[template(path = "teacher/groups.html")]
struct TeacherGroups {
    p: Page,
    groups: Vec<TeacherGroup>,
    /// The owner lets teachers record payments (Settings > General).
    take_payments: bool,
    taken_today: i64,
    methods: Vec<super::money::MethodOption>,
    notice: Option<Notice>,
}

/// A teacher's active groups and their students: absences this month and, when the owner lets
/// teachers take payments, what each owes with a "Paid" form. No phone numbers.
pub async fn teacher_groups(
    State(state): State<AppState>,
    RequireTeacher(user): RequireTeacher,
    Query(query): Query<NoticeQuery>,
) -> AppResult<Response> {
    let p = Page::for_user(&state, &user, "teacher_groups", "/t/groups").await?;
    let take_payments = store::settings::get(&state.db)
        .await?
        .is_some_and(|s| s.teachers_take_payments);
    if take_payments {
        crate::money::ensure_charges(&state.db, p.today, state.now_unix()).await?;
    }
    let charged = store::charges::totals_by_enrollment(&state.db).await?;
    let paid = store::payments::totals_by_enrollment(&state.db).await?;
    let (first, last) = month_bounds(p.today);
    let mut groups = vec![];
    if let Some(teacher_id) = user.teacher_id {
        let filter = Filter {
            status: Some(GroupStatus::Active),
            teacher_id: Some(teacher_id),
            ..Filter::default()
        };
        for group in store::groups::list(&state.db, &filter, p.today).await? {
            let missed: HashMap<i64, i64> =
                store::lessons::absences_in_group(&state.db, group.id, first, last)
                    .await?
                    .into_iter()
                    .collect();
            let students = store::enrollments::current_in_group(&state.db, group.id, p.today)
                .await?
                .into_iter()
                .map(|e| TeacherStudent {
                    owes: charged.get(&e.id).copied().unwrap_or(0)
                        - paid.get(&e.id).copied().unwrap_or(0),
                    missed: missed.get(&e.student_id).copied().unwrap_or(0),
                    enrollment_id: e.id,
                    name: e.student_name,
                })
                .collect();
            groups.push(TeacherGroup { group, students });
        }
    }
    let taken_today = store::payments::taken_by_on(&state.db, user.id, p.today).await?;
    render(TeacherGroups {
        methods: super::money::method_options(p.lang, Method::Cash.code()),
        notice: query.notice(p.lang),
        p,
        groups,
        take_payments,
        taken_today,
    })
}

/// The most a teacher can record at once, so a slip of the finger (an extra zero or two) is
/// caught. The desk has no such limit.
const TEACHER_MAX_PAYMENT: i64 = 10_000_000;

#[derive(Deserialize)]
pub struct TeacherPayForm {
    #[serde(default)]
    amount: String,
    #[serde(default)]
    method: String,
}

/// A teacher records a payment from their phone: only for a student who is in one of their own
/// groups now, and only while the owner allows it. Like the desk's payments it gets a receipt
/// number, tells the parents on Telegram, and shows on Money > Cash today under the teacher's name
/// (the owner can cancel it there).
pub async fn teacher_pay(
    State(state): State<AppState>,
    RequireTeacher(user): RequireTeacher,
    Path(enrollment_id): Path<i64>,
    Form(form): Form<TeacherPayForm>,
) -> AppResult<Response> {
    let today = state.now().date();
    let allowed = store::settings::get(&state.db)
        .await?
        .is_some_and(|s| s.teachers_take_payments);
    let Some(e) = store::enrollments::get(&state.db, enrollment_id).await? else {
        return not_found_page(&state, &user).await;
    };
    let own_group = user.teacher_id == Some(e.teacher_id) && e.is_current(today);
    if !allowed || !own_group {
        return Ok(forbidden(&state, &user).await);
    }
    let amount = format::parse_money(&form.amount).filter(|&a| a > 0 && a <= TEACHER_MAX_PAYMENT);
    let (Some(amount), Some(method)) = (amount, Method::from_code(&form.method)) else {
        return Ok(redirect_err("/t/groups", "teacher_pay_invalid"));
    };
    let now = state.now_unix();
    let payment = NewPayment {
        student_id: e.student_id,
        enrollment_id: e.id,
        amount,
        method,
        note: "",
        taken_by: user.id,
        paid_at: now,
        paid_on: today,
    };
    let id = store::payments::create(&state.db, &payment).await?;
    telegram::on_payment(&state.db, id, today, now).await?;
    let details = format!(
        "{} {} ({}) {}",
        e.student_name,
        amount,
        method.code(),
        e.group_name
    );
    audit::record(&state.db, now, Some(user.id), "payment.taken", &details).await?;
    Ok(redirect_ok("/t/groups", "payment_taken"))
}

#[cfg(test)]
mod tests {
    use time::macros::date;

    use super::*;
    use crate::i18n::Lang;

    fn user(role: Role, teacher_id: Option<i64>) -> CurrentUser {
        CurrentUser {
            id: 1,
            full_name: "x".into(),
            login: "x".into(),
            role,
            language: Lang::En,
            teacher_id,
            student_id: None,
            token_hash: String::new(),
        }
    }

    fn group(teacher_id: i64) -> Group {
        Group {
            id: 1,
            name: "A1".into(),
            course_id: 1,
            course_name: "English".into(),
            teacher_id,
            teacher_name: "T".into(),
            room_id: 1,
            room_name: "R".into(),
            monthly_price: 0,
            weekdays: 127,
            start_minute: 540,
            length_minutes: 90,
            start_date: date!(2026 - 01 - 01),
            end_date: None,
            status: GroupStatus::Active,
            student_count: 0,
        }
    }

    #[test]
    fn teachers_mark_their_own_groups_today_and_yesterday_only() {
        let today = date!(2026 - 12 - 15);
        let t = user(Role::Teacher, Some(7));
        assert!(may_mark(&t, &group(7), today, today));
        assert!(may_mark(&t, &group(7), date!(2026 - 12 - 14), today));
        assert!(!may_mark(&t, &group(7), date!(2026 - 12 - 13), today));
        assert!(!may_mark(&t, &group(7), date!(2026 - 12 - 16), today));
        assert!(!may_mark(&t, &group(8), today, today));
        assert!(!may_mark(
            &user(Role::Teacher, None),
            &group(7),
            today,
            today
        ));
        // The desk can mark any day.
        assert!(may_mark(
            &user(Role::Reception, None),
            &group(8),
            date!(2026 - 01 - 05),
            today
        ));
        assert!(may_mark(
            &user(Role::Owner, None),
            &group(8),
            date!(2027 - 01 - 05),
            today
        )); // A student's login never marks anything.
        assert!(!may_mark(
            &user(Role::Student, None),
            &group(8),
            today,
            today
        ));
    }
}
