//! Students: the list and search, the student's card, the form, archiving, and moving them
//! into, between and out of groups.

use askama::Template;
use axum::extract::{Form, Path, Query, State};
use axum::response::Response;
use serde::Deserialize;
use time::{Date, OffsetDateTime};

use super::{Choice, Notice, NoticeQuery, Page, not_found_page, redirect_err, redirect_ok, render};
use crate::auth::{CurrentUser, RequireOwner, RequireStaff};
use crate::error::AppResult;
use crate::format;
use crate::i18n::{self, Lang};
use crate::money::GroupBalance;
use crate::state::AppState;
use crate::store::charges::ChargeKind;
use crate::store::enrollments::{DiscountKind, Enrollment};
use crate::store::groups::{Filter, GroupStatus};
use crate::store::lessons::Mark;
use crate::store::students::{SEARCH_LIMIT, Student, StudentInput, StudentRow};
use crate::{audit, money, store};

// ---------------------------------------------------------------------------------- list

#[derive(Deserialize, Default)]
pub struct ListQuery {
    #[serde(default)]
    q: String,
    #[serde(default)]
    archived: Option<String>,
}

#[derive(Template)]
#[template(path = "students/list.html")]
struct ListPage {
    p: Page,
    q: String,
    archived: bool,
    rows: Vec<StudentRow>,
    /// More students match than are shown.
    cut_off: bool,
    /// Students (not archived) who have no login yet.
    without_login: usize,
    notice: Option<Notice>,
}

pub async fn list(
    State(state): State<AppState>,
    RequireStaff(user): RequireStaff,
    Query(query): Query<ListQuery>,
    Query(notice): Query<NoticeQuery>,
) -> AppResult<Response> {
    let p = Page::for_user(&state, &user, "students", "/students").await?;
    money::ensure_charges(&state.db, p.today, state.now_unix()).await?;
    let archived = query.archived.is_some();
    let rows = store::students::search(&state.db, &query.q, archived, p.today).await?;
    let without_login = store::users::students_without_login(&state.db).await?.len();
    render(ListPage {
        notice: notice.notice(p.lang),
        without_login,
        p,
        q: query.q.trim().to_owned(),
        archived,
        cut_off: rows.len() as i64 >= SEARCH_LIMIT,
        rows,
    })
}

// ---------------------------------------------------------------------------------- form

#[derive(Deserialize, Default)]
pub struct StudentForm {
    full_name: String,
    #[serde(default)]
    phone: String,
    #[serde(default)]
    parent_name: String,
    #[serde(default)]
    parent_phone: String,
    #[serde(default)]
    note: String,
}

#[derive(Template)]
#[template(path = "students/form.html")]
struct FormPage {
    p: Page,
    /// `None` for a new student.
    id: Option<i64>,
    form: StudentForm,
    errors: Vec<String>,
}

struct CheckedStudent {
    full_name: String,
    phone: String,
    parent_name: String,
    parent_phone: String,
    note: String,
}

impl CheckedStudent {
    fn input(&self) -> StudentInput<'_> {
        StudentInput {
            full_name: &self.full_name,
            phone: &self.phone,
            parent_name: &self.parent_name,
            parent_phone: &self.parent_phone,
            note: &self.note,
        }
    }
}

fn check_student(lang: Lang, form: &StudentForm) -> Result<CheckedStudent, Vec<String>> {
    let mut errors = vec![];
    let full_name = super::required_text(&form.full_name, 100);
    if full_name.is_none() {
        errors.push(i18n::get(lang, "student.err_name").to_owned());
    }
    let phone = format::clean_phone(&form.phone);
    let parent_phone = format::clean_phone(&form.parent_phone);
    if phone.is_none() || parent_phone.is_none() {
        errors.push(i18n::get(lang, "common.err_phone").to_owned());
    }
    let parent_name = form.parent_name.trim();
    let note = form.note.trim();
    if parent_name.chars().count() > 100 || note.chars().count() > 1000 {
        errors.push(i18n::get(lang, "common.err_too_long").to_owned());
    }
    match (full_name, phone, parent_phone, errors.is_empty()) {
        (Some(full_name), Some(phone), Some(parent_phone), true) => Ok(CheckedStudent {
            full_name,
            phone,
            parent_name: parent_name.to_owned(),
            parent_phone,
            note: note.to_owned(),
        }),
        _ => Err(errors),
    }
}

async fn form_page(
    state: &AppState,
    user: &CurrentUser,
    id: Option<i64>,
    form: StudentForm,
    errors: Vec<String>,
) -> AppResult<Response> {
    let path = match id {
        Some(id) => format!("/students/{id}/edit"),
        None => "/students/new".to_owned(),
    };
    let p = Page::for_user(state, user, "students", &path).await?;
    render(FormPage {
        p,
        id,
        form,
        errors,
    })
}

pub async fn new_form(
    State(state): State<AppState>,
    RequireStaff(user): RequireStaff,
) -> AppResult<Response> {
    form_page(&state, &user, None, StudentForm::default(), vec![]).await
}

pub async fn create(
    State(state): State<AppState>,
    RequireStaff(user): RequireStaff,
    Form(form): Form<StudentForm>,
) -> AppResult<Response> {
    let student = match check_student(user.language, &form) {
        Ok(s) => s,
        Err(errors) => return form_page(&state, &user, None, form, errors).await,
    };
    let now = state.now_unix();
    let id = store::students::create(&state.db, &student.input(), now).await?;
    // Every new student gets a login straight away; its slip is on the student card.
    super::logins::make_for_student(&state, id, &student.full_name).await?;
    audit::record(
        &state.db,
        now,
        Some(user.id),
        "student.created",
        &student.full_name,
    )
    .await?;
    Ok(redirect_ok(&format!("/students/{id}"), "student_created"))
}

pub async fn edit_form(
    State(state): State<AppState>,
    RequireStaff(user): RequireStaff,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    let Some(s) = store::students::get(&state.db, id).await? else {
        return not_found_page(&state, &user).await;
    };
    let form = StudentForm {
        full_name: s.full_name,
        phone: s.phone,
        parent_name: s.parent_name,
        parent_phone: s.parent_phone,
        note: s.note,
    };
    form_page(&state, &user, Some(id), form, vec![]).await
}

pub async fn update(
    State(state): State<AppState>,
    RequireStaff(user): RequireStaff,
    Path(id): Path<i64>,
    Form(form): Form<StudentForm>,
) -> AppResult<Response> {
    if store::students::get(&state.db, id).await?.is_none() {
        return not_found_page(&state, &user).await;
    }
    let student = match check_student(user.language, &form) {
        Ok(s) => s,
        Err(errors) => return form_page(&state, &user, Some(id), form, errors).await,
    };
    store::students::update(&state.db, id, &student.input()).await?;
    store::users::rename(
        &state.db,
        store::users::Owner::Student(id),
        &student.full_name,
    )
    .await?;
    audit::record(
        &state.db,
        state.now_unix(),
        Some(user.id),
        "student.updated",
        &student.full_name,
    )
    .await?;
    Ok(redirect_ok(&format!("/students/{id}"), "saved"))
}

// ---------------------------------------------------------------------------------- card

#[derive(Template)]
#[template(path = "students/show.html")]
struct ShowPage {
    p: Page,
    student: Student,
    current: Vec<Enrollment>,
    past: Vec<Enrollment>,
    /// Active groups the student is not in, for "Add to a group" and "Move".
    groups: Vec<Choice>,
    /// How many times present / late / absent / excused, in every lesson held.
    attendance: Vec<MarkTotal>,
    /// The latest marks, newest first.
    recent: Vec<RecentMark>,
    /// Money in each group the student is or was in.
    balances: Vec<GroupBalance>,
    /// Charges and payments in date order, with the balance after each.
    statement: Vec<StatementRow>,
    /// The parents' Telegram code, when a bot is set up.
    telegram: Option<super::telegram::StudentTelegram>,
    /// The student's login (for the student and their parents), if one was made.
    login: Option<store::users::LoginInfo>,
    notice: Option<Notice>,
}

impl ShowPage {
    /// Everything the student owes (negative: paid ahead).
    fn total_balance(&self) -> i64 {
        self.balances.iter().map(GroupBalance::balance).sum()
    }

    /// Paid ahead in some group, so the owner can give money back.
    fn has_credit(&self) -> bool {
        self.balances.iter().any(|b| b.balance() < 0)
    }
}

/// One line of a student's statement.
pub struct StatementRow {
    pub date: Date,
    pub text: String,
    pub group: String,
    /// What was charged (0 on payment lines; negative for an adjustment that takes off).
    pub charge: i64,
    /// What was paid (0 on charge lines; negative for a refund).
    pub paid: i64,
    /// What the student owes after this line.
    pub balance: i64,
    pub payment_id: Option<i64>,
    pub cancelled: bool,
    pub cancel_reason: String,
}

/// Charges and payments in date order, each with the balance after it. Cancelled payments are
/// shown but do not change the balance.
async fn statement(state: &AppState, lang: Lang, student_id: i64) -> AppResult<Vec<StatementRow>> {
    let mut rows: Vec<(Date, u8, i64, StatementRow)> = vec![];
    for c in store::charges::for_student(&state.db, student_id).await? {
        let (date, order, text) = match c.kind {
            ChargeKind::Monthly => {
                let month = format::parse_month(&c.month).unwrap_or(Date::MIN);
                let label = format!(
                    "{} {}",
                    i18n::get(lang, &format!("month.{}", u8::from(month.month()))),
                    month.year()
                );
                (month, 0, label)
            }
            ChargeKind::Adjustment => {
                let day = OffsetDateTime::from_unix_timestamp(c.created_at)
                    .map(|t| t.to_offset(state.offset).date())
                    .unwrap_or(Date::MIN);
                let label = format!("{}: {}", i18n::get(lang, "money.adjustment"), c.reason);
                (day, 1, label)
            }
        };
        let row = StatementRow {
            date,
            text,
            group: c.group_name,
            charge: c.amount,
            paid: 0,
            balance: 0,
            payment_id: None,
            cancelled: false,
            cancel_reason: String::new(),
        };
        rows.push((date, order, c.id, row));
    }
    for pay in store::payments::for_student(&state.db, student_id).await? {
        let key = if pay.is_refund() {
            "money.refund"
        } else {
            "money.payment"
        };
        let text = format!(
            "{} \u{2116}{} \u{b7} {}",
            i18n::get(lang, key),
            pay.receipt_no,
            i18n::get(lang, pay.method.label_key())
        );
        let row = StatementRow {
            date: pay.paid_on,
            text,
            group: pay.group_name,
            charge: 0,
            paid: pay.amount,
            balance: 0,
            payment_id: Some(pay.id),
            cancelled: pay.cancelled,
            cancel_reason: pay.cancel_reason,
        };
        rows.push((pay.paid_on, 2, pay.id, row));
    }
    rows.sort_by_key(|(date, order, id, _)| (*date, *order, *id));
    let mut balance = 0;
    Ok(rows
        .into_iter()
        .map(|(_, _, _, mut row)| {
            if !row.cancelled {
                balance += row.charge - row.paid;
            }
            row.balance = balance;
            row
        })
        .collect())
}

pub struct MarkTotal {
    pub label: &'static str,
    pub class: &'static str,
    pub count: i64,
}

pub struct RecentMark {
    pub day: Date,
    pub group_id: i64,
    pub group_name: String,
    pub label: &'static str,
    pub class: &'static str,
}

/// How many marks of the latest lessons the student card shows.
const RECENT_MARKS: i64 = 10;

pub async fn show(
    State(state): State<AppState>,
    RequireStaff(user): RequireStaff,
    Path(id): Path<i64>,
    Query(query): Query<NoticeQuery>,
) -> AppResult<Response> {
    let p = Page::for_user(&state, &user, "students", &format!("/students/{id}")).await?;
    let Some(student) = store::students::get(&state.db, id).await? else {
        return not_found_page(&state, &user).await;
    };
    let (current, past): (Vec<Enrollment>, Vec<Enrollment>) =
        store::enrollments::for_student(&state.db, id)
            .await?
            .into_iter()
            .partition(|e| e.is_current(p.today));
    let filter = Filter {
        status: Some(GroupStatus::Active),
        ..Filter::default()
    };
    let groups = store::groups::list(&state.db, &filter, p.today)
        .await?
        .into_iter()
        .filter(|g| !current.iter().any(|e| e.group_id == g.id))
        .map(|g| {
            let label = format!(
                "{} \u{b7} {} \u{b7} {} {}",
                g.name,
                g.teacher_name,
                p.days(&g.weekdays),
                format::hhmm(g.start_minute)
            );
            Choice::new(g.id, label, false)
        })
        .collect();
    let totals = store::lessons::totals_for_student(&state.db, id).await?;
    let attendance = Mark::ALL
        .iter()
        .map(|&mark| MarkTotal {
            label: i18n::get(p.lang, mark.label_key()),
            class: mark.code(),
            count: totals
                .iter()
                .find(|(m, _)| *m == mark)
                .map_or(0, |(_, n)| *n),
        })
        .collect();
    let recent = store::lessons::recent_for_student(&state.db, id, RECENT_MARKS)
        .await?
        .into_iter()
        .map(|m| RecentMark {
            day: m.day,
            group_id: m.group_id,
            group_name: m.group_name,
            label: i18n::get(p.lang, m.status.label_key()),
            class: m.status.code(),
        })
        .collect();
    money::ensure_charges(&state.db, p.today, state.now_unix()).await?;
    let balances = money::student_balances(&state.db, id, p.today)
        .await?
        .into_iter()
        .filter(|b| b.current || b.charged != 0 || b.paid != 0)
        .collect();
    let statement = statement(&state, p.lang, id).await?;
    let telegram = super::telegram::for_student(&state, id).await?;
    let login = store::users::login_of_student(&state.db, id).await?;
    render(ShowPage {
        login,
        notice: query.notice(p.lang),
        p,
        student,
        current,
        past,
        groups,
        attendance,
        recent,
        balances,
        statement,
        telegram,
    })
}

pub async fn archive(
    State(state): State<AppState>,
    RequireStaff(user): RequireStaff,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    let Some(student) = store::students::get(&state.db, id).await? else {
        return not_found_page(&state, &user).await;
    };
    let today = state.now().date();
    let ended: Vec<i64> = store::enrollments::for_student(&state.db, id)
        .await?
        .into_iter()
        .filter(|e| e.left_on.is_none())
        .map(|e| e.id)
        .collect();
    store::students::archive(&state.db, id, today).await?;
    // Their fees stop with their last day (see SPEC.md, money).
    for enrollment_id in ended {
        money::recalculate(&state.db, enrollment_id, today, false).await?;
    }
    audit::record(
        &state.db,
        state.now_unix(),
        Some(user.id),
        "student.archived",
        &student.full_name,
    )
    .await?;
    Ok(redirect_ok(&format!("/students/{id}"), "archived"))
}

pub async fn restore(
    State(state): State<AppState>,
    RequireStaff(user): RequireStaff,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    let Some(student) = store::students::get(&state.db, id).await? else {
        return not_found_page(&state, &user).await;
    };
    store::students::restore(&state.db, id).await?;
    audit::record(
        &state.db,
        state.now_unix(),
        Some(user.id),
        "student.restored",
        &student.full_name,
    )
    .await?;
    Ok(redirect_ok(&format!("/students/{id}"), "restored"))
}

// ---------------------------------------------------------------------------------- groups

/// Puts a student into a group from `day`, after checking the rules. `Ok(Err(key))` names the
/// `notice.<key>` message for a rule that was broken. Used by both the student's and the group's
/// page.
pub async fn enrol_student(
    state: &AppState,
    user: &CurrentUser,
    student_id: i64,
    group_id: i64,
    day: Date,
) -> AppResult<Result<(), &'static str>> {
    let today = state.now().date();
    let Some(student) = store::students::get(&state.db, student_id).await? else {
        return Ok(Err("check_form"));
    };
    let Some(group) = store::groups::get(&state.db, group_id, today).await? else {
        return Ok(Err("check_form"));
    };
    if student.archived {
        return Ok(Err("student_archived"));
    }
    if !group.is_active() {
        return Ok(Err("group_finished"));
    }
    if day < group.start_date {
        return Ok(Err("before_group_start"));
    }
    if group.end_date.is_some_and(|end| day > end) {
        return Ok(Err("after_group_end"));
    }
    let now = state.now_unix();
    match store::enrollments::create(&state.db, student_id, group_id, day, now).await {
        Ok(_) => {}
        Err(err) if store::is_unique_violation(&err) => return Ok(Err("already_in_group")),
        Err(err) => return Err(err.into()),
    }
    money::ensure_charges(&state.db, today, now).await?;
    let details = format!(
        "{} -> {} from {}",
        student.full_name,
        group.name,
        format::iso_date(day)
    );
    audit::record(&state.db, now, Some(user.id), "student.enrolled", &details).await?;
    Ok(Ok(()))
}

#[derive(Deserialize)]
pub struct EnrolForm {
    group_id: String,
    joined_on: String,
}

pub async fn enrol(
    State(state): State<AppState>,
    RequireStaff(user): RequireStaff,
    Path(id): Path<i64>,
    Form(form): Form<EnrolForm>,
) -> AppResult<Response> {
    let back = format!("/students/{id}");
    let (Ok(group_id), Some(day)) = (
        form.group_id.parse::<i64>(),
        format::parse_date(&form.joined_on),
    ) else {
        return Ok(redirect_err(&back, "check_form"));
    };
    match enrol_student(&state, &user, id, group_id, day).await? {
        Ok(()) => Ok(redirect_ok(&back, "enrolled")),
        Err(key) => Ok(redirect_err(&back, key)),
    }
}

#[derive(Deserialize)]
pub struct LeaveForm {
    left_on: String,
}

/// Ends a student's time in a group; `left_on` is their last day.
pub async fn leave(
    State(state): State<AppState>,
    RequireStaff(user): RequireStaff,
    Path(id): Path<i64>,
    Form(form): Form<LeaveForm>,
) -> AppResult<Response> {
    let Some(e) = store::enrollments::get(&state.db, id).await? else {
        return not_found_page(&state, &user).await;
    };
    let back = format!("/students/{}", e.student_id);
    let Some(last_day) = format::parse_date(&form.left_on) else {
        return Ok(redirect_err(&back, "check_form"));
    };
    if e.left_on.is_some() {
        return Ok(redirect_err(&back, "already_left"));
    }
    // The last day can be the day before the first one (they never came), not earlier.
    if last_day.next_day().is_none_or(|d| d < e.joined_on) {
        return Ok(redirect_err(&back, "leave_before_join"));
    }
    store::enrollments::set_left_on(&state.db, id, last_day).await?;
    money::recalculate(&state.db, id, last_day, false).await?;
    let details = format!(
        "{} <- {} last day {}",
        e.student_name,
        e.group_name,
        format::iso_date(last_day)
    );
    audit::record(
        &state.db,
        state.now_unix(),
        Some(user.id),
        "student.left",
        &details,
    )
    .await?;
    Ok(redirect_ok(&back, "left_group"))
}

#[derive(Deserialize)]
pub struct MoveForm {
    group_id: String,
    day: String,
}

/// Moves a student to another group from `day` (their first day in the new group).
pub async fn move_group(
    State(state): State<AppState>,
    RequireStaff(user): RequireStaff,
    Path(id): Path<i64>,
    Form(form): Form<MoveForm>,
) -> AppResult<Response> {
    let Some(e) = store::enrollments::get(&state.db, id).await? else {
        return not_found_page(&state, &user).await;
    };
    let back = format!("/students/{}", e.student_id);
    let (Ok(new_group_id), Some(day)) =
        (form.group_id.parse::<i64>(), format::parse_date(&form.day))
    else {
        return Ok(redirect_err(&back, "check_form"));
    };
    if e.left_on.is_some() {
        return Ok(redirect_err(&back, "already_left"));
    }
    if new_group_id == e.group_id {
        return Ok(redirect_err(&back, "already_in_group"));
    }
    if day < e.joined_on {
        return Ok(redirect_err(&back, "leave_before_join"));
    }
    let today = state.now().date();
    let Some(group) = store::groups::get(&state.db, new_group_id, today).await? else {
        return Ok(redirect_err(&back, "check_form"));
    };
    if !group.is_active() {
        return Ok(redirect_err(&back, "group_finished"));
    }
    if day < group.start_date {
        return Ok(redirect_err(&back, "before_group_start"));
    }
    if group.end_date.is_some_and(|end| day > end) {
        return Ok(redirect_err(&back, "after_group_end"));
    }
    let now = state.now_unix();
    match store::enrollments::move_to(&state.db, id, e.student_id, new_group_id, day, now).await {
        Ok(_) => {}
        Err(err) if store::is_unique_violation(&err) => {
            return Ok(redirect_err(&back, "already_in_group"));
        }
        Err(err) => return Err(err.into()),
    }
    let last_day = day.previous_day().unwrap_or(day);
    money::recalculate(&state.db, id, last_day, false).await?;
    money::ensure_charges(&state.db, today, now).await?;
    let details = format!(
        "{}: {} -> {} from {}",
        e.student_name,
        e.group_name,
        group.name,
        format::iso_date(day)
    );
    audit::record(&state.db, now, Some(user.id), "student.moved", &details).await?;
    Ok(redirect_ok(&back, "moved"))
}

#[derive(Deserialize)]
pub struct DiscountForm {
    kind: String,
    #[serde(default)]
    value: String,
}

/// The owner sets a student's monthly discount in one group.
pub async fn set_discount(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Path(id): Path<i64>,
    Form(form): Form<DiscountForm>,
) -> AppResult<Response> {
    let Some(e) = store::enrollments::get(&state.db, id).await? else {
        return not_found_page(&state, &user).await;
    };
    let back = format!("/students/{}", e.student_id);
    let kind = DiscountKind::from_code(&form.kind);
    let value = match kind {
        Some(DiscountKind::None) => Some(0),
        Some(DiscountKind::Percent) => format::parse_int(&form.value, 0, 100),
        Some(DiscountKind::Fixed) => {
            format::parse_money(&form.value).filter(|&v| v <= e.monthly_price)
        }
        None => None,
    };
    let (Some(kind), Some(value)) = (kind, value) else {
        return Ok(redirect_err(&back, "bad_discount"));
    };
    store::enrollments::set_discount(&state.db, id, kind, value).await?;
    // From this month on the new discount counts; earlier months stay as they were.
    money::recalculate(&state.db, id, state.now().date(), true).await?;
    let details = format!(
        "{} in {}: {} {}",
        e.student_name,
        e.group_name,
        kind.code(),
        value
    );
    audit::record(
        &state.db,
        state.now_unix(),
        Some(user.id),
        "discount.set",
        &details,
    )
    .await?;
    Ok(redirect_ok(&back, "saved"))
}
