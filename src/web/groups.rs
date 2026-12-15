//! Groups: the list, one group's page, the group form (owner), and the weekly timetable.

use askama::Template;
use axum::extract::{Path, Query, State};
use axum::response::Response;
use axum_extra::extract::Form;
use serde::Deserialize;

use super::students::enrol_student;
use super::{Choice, Notice, NoticeQuery, Page, not_found_page, redirect_err, redirect_ok, render};
use crate::auth::{CurrentUser, RequireOwner, RequireStaff};
use crate::error::AppResult;
use crate::format;
use crate::i18n::{self, Lang};
use crate::schedule::Weekdays;
use crate::state::AppState;
use crate::store::enrollments::Enrollment;
use crate::store::groups::{Filter, Group, GroupInput, GroupStatus};
use crate::{audit, store};

// ---------------------------------------------------------------------------------- list

#[derive(Deserialize, Default)]
pub struct ListQuery {
    #[serde(default)]
    status: String,
}

#[derive(Template)]
#[template(path = "groups/list.html")]
struct ListPage {
    p: Page,
    groups: Vec<Group>,
    /// "active", "finished" or "all".
    status: String,
}

pub async fn list(
    State(state): State<AppState>,
    RequireStaff(user): RequireStaff,
    Query(query): Query<ListQuery>,
) -> AppResult<Response> {
    let p = Page::for_user(&state, &user, "groups", "/groups").await?;
    let status = match query.status.as_str() {
        "finished" | "all" => query.status.clone(),
        _ => "active".to_owned(),
    };
    let filter = Filter {
        status: GroupStatus::from_code(&status),
        ..Filter::default()
    };
    let groups = store::groups::list(&state.db, &filter, p.today).await?;
    render(ListPage { p, groups, status })
}

// ---------------------------------------------------------------------------------- one group

#[derive(Template)]
#[template(path = "groups/show.html")]
struct ShowPage {
    p: Page,
    group: Group,
    members: Vec<Enrollment>,
    /// Students who can be added (not archived, not in the group now).
    students: Vec<Choice>,
    notice: Option<Notice>,
}

pub async fn show(
    State(state): State<AppState>,
    RequireStaff(user): RequireStaff,
    Path(id): Path<i64>,
    Query(query): Query<NoticeQuery>,
) -> AppResult<Response> {
    let p = Page::for_user(&state, &user, "groups", &format!("/groups/{id}")).await?;
    let Some(group) = store::groups::get(&state.db, id, p.today).await? else {
        return not_found_page(&state, &user).await;
    };
    let members = store::enrollments::current_in_group(&state.db, id, p.today).await?;
    let students = store::students::list_active(&state.db)
        .await?
        .into_iter()
        .filter(|s| !members.iter().any(|m| m.student_id == s.id))
        .map(|s| Choice::new(s.id, s.full_name, false))
        .collect();
    render(ShowPage {
        notice: query.notice(p.lang),
        p,
        group,
        members,
        students,
    })
}

#[derive(Deserialize)]
pub struct EnrolForm {
    student_id: String,
    joined_on: String,
}

/// "Add a student" on the group's page.
pub async fn enrol(
    State(state): State<AppState>,
    RequireStaff(user): RequireStaff,
    Path(id): Path<i64>,
    Form(form): Form<EnrolForm>,
) -> AppResult<Response> {
    let back = format!("/groups/{id}");
    let (Ok(student_id), Some(day)) = (
        form.student_id.parse::<i64>(),
        format::parse_date(&form.joined_on),
    ) else {
        return Ok(redirect_err(&back, "check_form"));
    };
    match enrol_student(&state, &user, student_id, id, day).await? {
        Ok(()) => Ok(redirect_ok(&back, "enrolled")),
        Err(key) => Ok(redirect_err(&back, key)),
    }
}

// ---------------------------------------------------------------------------------- form

#[derive(Deserialize, Default)]
pub struct GroupForm {
    name: String,
    course_id: String,
    teacher_id: String,
    room_id: String,
    /// Empty means "the course's price".
    #[serde(default)]
    price: String,
    /// One field per ticked day, 1 = Monday ... 7 = Sunday.
    #[serde(default)]
    weekday: Vec<u8>,
    start: String,
    length: String,
    start_date: String,
    #[serde(default)]
    end_date: String,
    #[serde(default)]
    status: String,
}

pub struct DayBox {
    pub value: u8,
    pub label: &'static str,
    pub checked: bool,
}

#[derive(Template)]
#[template(path = "groups/form.html")]
struct FormPage {
    p: Page,
    /// `None` for a new group.
    id: Option<i64>,
    form: GroupForm,
    days: Vec<DayBox>,
    courses: Vec<Choice>,
    teachers: Vec<Choice>,
    rooms: Vec<Choice>,
    errors: Vec<String>,
}

impl FormPage {
    fn is_finished(&self) -> bool {
        self.form.status == "finished"
    }
}

/// The short day names with the ticked ones marked.
fn day_boxes(lang: Lang, ticked: &[u8]) -> Vec<DayBox> {
    (1..=7)
        .map(|day| DayBox {
            value: day,
            label: i18n::get(lang, &format!("day.short.{day}")),
            checked: ticked.contains(&day),
        })
        .collect()
}

async fn form_page(
    state: &AppState,
    user: &CurrentUser,
    id: Option<i64>,
    form: GroupForm,
    errors: Vec<String>,
) -> AppResult<Response> {
    let path = match id {
        Some(id) => format!("/groups/{id}/edit"),
        None => "/groups/new".to_owned(),
    };
    let p = Page::for_user(state, user, "groups", &path).await?;
    // Inactive courses, teachers and rooms are not offered, unless the group already uses one.
    let courses = store::courses::list(&state.db)
        .await?
        .into_iter()
        .filter(|c| c.active || c.id.to_string() == form.course_id)
        .map(|c| {
            let label = format!("{} ({})", c.name, p.money(c.default_price));
            Choice::new(c.id, label, c.id.to_string() == form.course_id)
        })
        .collect();
    let teachers = store::teachers::list(&state.db)
        .await?
        .into_iter()
        .filter(|t| t.active || t.id.to_string() == form.teacher_id)
        .map(|t| Choice::new(t.id, t.full_name, t.id.to_string() == form.teacher_id))
        .collect();
    let rooms = store::rooms::list(&state.db)
        .await?
        .into_iter()
        .filter(|r| r.active || r.id.to_string() == form.room_id)
        .map(|r| Choice::new(r.id, r.name, r.id.to_string() == form.room_id))
        .collect();
    let days = day_boxes(p.lang, &form.weekday);
    render(FormPage {
        p,
        id,
        form,
        days,
        courses,
        teachers,
        rooms,
        errors,
    })
}

/// Checks the form; on success the group to save.
async fn check_form(
    state: &AppState,
    lang: Lang,
    form: &GroupForm,
) -> AppResult<Result<GroupInput, Vec<String>>> {
    let t = |key: &str| i18n::get(lang, key).to_owned();
    let mut errors = vec![];

    let name = super::required_text(&form.name, 60);
    if name.is_none() {
        errors.push(t("group.err_name"));
    }
    let course = match form.course_id.parse::<i64>() {
        Ok(id) => store::courses::get(&state.db, id).await?,
        Err(_) => None,
    };
    if course.is_none() {
        errors.push(t("group.err_course"));
    }
    let teacher_ok = match form.teacher_id.parse::<i64>() {
        Ok(id) => store::teachers::get(&state.db, id).await?.is_some(),
        Err(_) => false,
    };
    if !teacher_ok {
        errors.push(t("group.err_teacher"));
    }
    let room_ok = match form.room_id.parse::<i64>() {
        Ok(id) => store::rooms::get(&state.db, id).await?.is_some(),
        Err(_) => false,
    };
    if !room_ok {
        errors.push(t("group.err_room"));
    }
    let price = if form.price.trim().is_empty() {
        course.as_ref().map(|c| c.default_price)
    } else {
        format::parse_money(&form.price)
    };
    if price.is_none() && course.is_some() {
        errors.push(t("common.err_money"));
    }
    let weekdays = Weekdays::from_days(&form.weekday);
    if weekdays.is_none() {
        errors.push(t("group.err_days"));
    }
    let start = format::parse_hhmm(&form.start);
    let length = format::parse_int(&form.length, 15, 480);
    if start.is_none() || length.is_none() {
        errors.push(t("group.err_time"));
    } else if start.unwrap_or(0) + length.unwrap_or(0) > 24 * 60 {
        errors.push(t("group.err_midnight"));
    }
    let start_date = format::parse_date(&form.start_date);
    let end_date = if form.end_date.trim().is_empty() {
        Some(None)
    } else {
        format::parse_date(&form.end_date).map(Some)
    };
    match (start_date, end_date) {
        (Some(from), Some(Some(until))) if until < from => errors.push(t("group.err_dates")),
        (Some(_), Some(_)) => {}
        _ => errors.push(t("group.err_dates")),
    }
    let status = GroupStatus::from_code(&form.status).unwrap_or(GroupStatus::Active);

    if !errors.is_empty() {
        return Ok(Err(errors));
    }
    // Every value was checked above; these `unwrap`s cannot fail.
    Ok(Ok(GroupInput {
        name: name.unwrap(),
        course_id: course.unwrap().id,
        teacher_id: form.teacher_id.parse().unwrap(),
        room_id: form.room_id.parse().unwrap(),
        monthly_price: price.unwrap(),
        weekdays: weekdays.unwrap(),
        start_minute: start.unwrap(),
        length_minutes: length.unwrap(),
        start_date: start_date.unwrap(),
        end_date: end_date.unwrap(),
        status,
    }))
}

/// Error lines for groups that would meet at the same time in the same room or with the same
/// teacher.
pub(super) async fn clash_errors(
    state: &AppState,
    lang: Lang,
    input: &GroupInput,
    except: Option<i64>,
    today: time::Date,
) -> AppResult<Vec<String>> {
    let clashes = store::groups::clashes(&state.db, input, except, today).await?;
    let mut errors = vec![];
    for clash in clashes {
        if clash.same_room {
            errors.push(i18n::format(
                lang,
                "group.clash_room",
                &[("group", &clash.group_name)],
            ));
        }
        if clash.same_teacher {
            errors.push(i18n::format(
                lang,
                "group.clash_teacher",
                &[("group", &clash.group_name)],
            ));
        }
    }
    Ok(errors)
}

pub async fn new_form(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
) -> AppResult<Response> {
    let today = state.now().date();
    let form = GroupForm {
        start: "09:00".to_owned(),
        length: "90".to_owned(),
        start_date: format::iso_date(today),
        status: "active".to_owned(),
        ..GroupForm::default()
    };
    form_page(&state, &user, None, form, vec![]).await
}

pub async fn create(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Form(form): Form<GroupForm>,
) -> AppResult<Response> {
    let lang = user.language;
    let input = match check_form(&state, lang, &form).await? {
        Ok(input) => input,
        Err(errors) => return form_page(&state, &user, None, form, errors).await,
    };
    let today = state.now().date();
    let errors = clash_errors(&state, lang, &input, None, today).await?;
    if !errors.is_empty() {
        return form_page(&state, &user, None, form, errors).await;
    }
    let now = state.now_unix();
    let id = match store::groups::create(&state.db, &input, now).await {
        Ok(id) => id,
        Err(err) if store::is_unique_violation(&err) => {
            let errors = vec![i18n::get(lang, "group.err_taken").to_owned()];
            return form_page(&state, &user, None, form, errors).await;
        }
        Err(err) => return Err(err.into()),
    };
    audit::record(&state.db, now, Some(user.id), "group.created", &input.name).await?;
    Ok(redirect_ok(&format!("/groups/{id}"), "saved"))
}

pub async fn edit_form(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    let today = state.now().date();
    let Some(g) = store::groups::get(&state.db, id, today).await? else {
        return not_found_page(&state, &user).await;
    };
    let form = GroupForm {
        name: g.name,
        course_id: g.course_id.to_string(),
        teacher_id: g.teacher_id.to_string(),
        room_id: g.room_id.to_string(),
        price: g.monthly_price.to_string(),
        weekday: Weekdays::from_bits(g.weekdays)
            .map(|w| w.days())
            .unwrap_or_default(),
        start: format::hhmm(g.start_minute),
        length: g.length_minutes.to_string(),
        start_date: format::iso_date(g.start_date),
        end_date: g.end_date.map(format::iso_date).unwrap_or_default(),
        status: g.status.code().to_owned(),
    };
    form_page(&state, &user, Some(id), form, vec![]).await
}

pub async fn update(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Path(id): Path<i64>,
    Form(form): Form<GroupForm>,
) -> AppResult<Response> {
    let lang = user.language;
    let today = state.now().date();
    if store::groups::get(&state.db, id, today).await?.is_none() {
        return not_found_page(&state, &user).await;
    }
    let input = match check_form(&state, lang, &form).await? {
        Ok(input) => input,
        Err(errors) => return form_page(&state, &user, Some(id), form, errors).await,
    };
    let errors = clash_errors(&state, lang, &input, Some(id), today).await?;
    if !errors.is_empty() {
        return form_page(&state, &user, Some(id), form, errors).await;
    }
    match store::groups::update(&state.db, id, &input).await {
        Ok(()) => {}
        Err(err) if store::is_unique_violation(&err) => {
            let errors = vec![i18n::get(lang, "group.err_taken").to_owned()];
            return form_page(&state, &user, Some(id), form, errors).await;
        }
        Err(err) => return Err(err.into()),
    }
    audit::record(
        &state.db,
        state.now_unix(),
        Some(user.id),
        "group.updated",
        &input.name,
    )
    .await?;
    Ok(redirect_ok(&format!("/groups/{id}"), "saved"))
}

// ---------------------------------------------------------------------------------- timetable

#[derive(Deserialize, Default)]
pub struct TimetableQuery {
    #[serde(default)]
    room: String,
    #[serde(default)]
    teacher: String,
}

pub struct DayColumn {
    pub label: &'static str,
    pub lessons: Vec<Group>,
}

#[derive(Template)]
#[template(path = "groups/timetable.html")]
struct TimetablePage {
    p: Page,
    days: Vec<DayColumn>,
    rooms: Vec<Choice>,
    teachers: Vec<Choice>,
    any_groups: bool,
}

/// The week of the active groups, one column per day, each day's lessons by start time.
pub async fn timetable(
    State(state): State<AppState>,
    RequireStaff(user): RequireStaff,
    Query(query): Query<TimetableQuery>,
) -> AppResult<Response> {
    let p = Page::for_user(&state, &user, "timetable", "/timetable").await?;
    let room_id = query.room.parse::<i64>().ok();
    let teacher_id = query.teacher.parse::<i64>().ok();
    let filter = Filter {
        status: Some(GroupStatus::Active),
        teacher_id,
        room_id,
    };
    let mut groups = store::groups::list(&state.db, &filter, p.today).await?;
    // Groups that have ended by date are no longer on the timetable.
    groups.retain(|g| g.end_date.is_none_or(|end| end >= p.today));
    groups.sort_by_key(|g| (g.start_minute, g.name.to_lowercase()));

    let mut days = vec![];
    for day in 1..=7u8 {
        let lessons: Vec<Group> = groups.iter().filter(|g| g.meets_on(day)).cloned().collect();
        // Sunday only when something happens on Sunday.
        if day == 7 && lessons.is_empty() {
            continue;
        }
        days.push(DayColumn {
            label: i18n::get(p.lang, &format!("day.long.{day}")),
            lessons,
        });
    }
    let rooms = store::rooms::list(&state.db)
        .await?
        .into_iter()
        .filter(|r| r.active)
        .map(|r| Choice::new(r.id, r.name, Some(r.id) == room_id))
        .collect();
    let teachers = store::teachers::list(&state.db)
        .await?
        .into_iter()
        .filter(|t| t.active)
        .map(|t| Choice::new(t.id, t.full_name, Some(t.id) == teacher_id))
        .collect();
    render(TimetablePage {
        p,
        any_groups: !groups.is_empty(),
        days,
        rooms,
        teachers,
    })
}
