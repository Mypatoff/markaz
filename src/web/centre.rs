//! The owner's setup pages under Settings: courses, rooms, teachers and users.

use askama::Template;
use axum::extract::{Form, Path, Query, State};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;

use super::{
    Choice, Notice, NoticeQuery, Page, not_found_page, password_problem, redirect_err, redirect_ok,
    render, required_text, ticked, valid_login,
};
use crate::auth::{self, RequireOwner, Role};
use crate::error::AppResult;
use crate::format;
use crate::i18n::{self, Lang};
use crate::state::AppState;
use crate::store::courses::Course;
use crate::store::days_off::DayOff;
use crate::store::rooms::Room;
use crate::store::teachers::{PayKind, Teacher, TeacherInput};
use crate::store::users::{NewUser, UserRow};
use crate::{audit, store};

use super::checked;

// ---------------------------------------------------------------------------------- courses

#[derive(Deserialize, Default)]
pub struct CourseForm {
    name: String,
    price: String,
    #[serde(default)]
    active: Option<String>,
}

#[derive(Template)]
#[template(path = "centre/courses.html")]
struct CoursesPage {
    p: Page,
    tab: &'static str,
    courses: Vec<Course>,
    form: CourseForm,
    errors: Vec<String>,
    notice: Option<super::Notice>,
}

#[derive(Template)]
#[template(path = "centre/course_edit.html")]
struct CourseEditPage {
    p: Page,
    tab: &'static str,
    id: i64,
    form: CourseForm,
    errors: Vec<String>,
}

fn check_course(lang: Lang, form: &CourseForm) -> Result<(String, i64), Vec<String>> {
    let name = required_text(&form.name, 60);
    let price = format::parse_money(&form.price);
    let mut errors = vec![];
    if name.is_none() {
        errors.push(i18n::get(lang, "course.err_name").to_owned());
    }
    if price.is_none() {
        errors.push(i18n::get(lang, "common.err_money").to_owned());
    }
    match (name, price) {
        (Some(name), Some(price)) => Ok((name, price)),
        _ => Err(errors),
    }
}

async fn courses_page(
    state: &AppState,
    user: &auth::CurrentUser,
    form: CourseForm,
    errors: Vec<String>,
    notice: Option<super::Notice>,
) -> AppResult<Response> {
    let p = Page::for_user(state, user, "settings", "/settings/courses").await?;
    let courses = store::courses::list(&state.db).await?;
    render(CoursesPage {
        p,
        tab: "courses",
        courses,
        form,
        errors,
        notice,
    })
}

pub async fn courses(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Query(query): Query<NoticeQuery>,
) -> AppResult<Response> {
    let notice = query.notice(user.language);
    courses_page(&state, &user, CourseForm::default(), vec![], notice).await
}

pub async fn course_create(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Form(form): Form<CourseForm>,
) -> AppResult<Response> {
    let (name, price) = match check_course(user.language, &form) {
        Ok(ok) => ok,
        Err(errors) => return courses_page(&state, &user, form, errors, None).await,
    };
    match store::courses::create(&state.db, &name, price).await {
        Ok(_) => {}
        Err(err) if store::is_unique_violation(&err) => {
            let errors = vec![i18n::get(user.language, "course.err_taken").to_owned()];
            return courses_page(&state, &user, form, errors, None).await;
        }
        Err(err) => return Err(err.into()),
    }
    audit::record(
        &state.db,
        state.now_unix(),
        Some(user.id),
        "course.created",
        &name,
    )
    .await?;
    Ok(redirect_ok("/settings/courses", "saved"))
}

pub async fn course_form(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    let Some(course) = store::courses::get(&state.db, id).await? else {
        return not_found_page(&state, &user).await;
    };
    let p = Page::for_user(
        &state,
        &user,
        "settings",
        &format!("/settings/courses/{id}"),
    )
    .await?;
    let form = CourseForm {
        name: course.name,
        price: course.default_price.to_string(),
        active: checked(course.active),
    };
    render(CourseEditPage {
        p,
        tab: "courses",
        id,
        form,
        errors: vec![],
    })
}

pub async fn course_update(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Path(id): Path<i64>,
    Form(form): Form<CourseForm>,
) -> AppResult<Response> {
    if store::courses::get(&state.db, id).await?.is_none() {
        return not_found_page(&state, &user).await;
    }
    let mut errors = vec![];
    if let Ok((name, price)) = check_course(user.language, &form).map_err(|e| errors = e) {
        let active = ticked(&form.active);
        match store::courses::update(&state.db, id, &name, price, active).await {
            Ok(()) => {
                audit::record(
                    &state.db,
                    state.now_unix(),
                    Some(user.id),
                    "course.updated",
                    &name,
                )
                .await?;
                return Ok(redirect_ok("/settings/courses", "saved"));
            }
            Err(err) if store::is_unique_violation(&err) => {
                errors.push(i18n::get(user.language, "course.err_taken").to_owned());
            }
            Err(err) => return Err(err.into()),
        }
    }
    let p = Page::for_user(
        &state,
        &user,
        "settings",
        &format!("/settings/courses/{id}"),
    )
    .await?;
    render(CourseEditPage {
        p,
        tab: "courses",
        id,
        form,
        errors,
    })
}

// ---------------------------------------------------------------------------------- rooms

#[derive(Deserialize, Default)]
pub struct RoomForm {
    name: String,
    #[serde(default)]
    capacity: String,
    #[serde(default)]
    active: Option<String>,
}

#[derive(Template)]
#[template(path = "centre/rooms.html")]
struct RoomsPage {
    p: Page,
    tab: &'static str,
    rooms: Vec<Room>,
    form: RoomForm,
    errors: Vec<String>,
    notice: Option<super::Notice>,
}

#[derive(Template)]
#[template(path = "centre/room_edit.html")]
struct RoomEditPage {
    p: Page,
    tab: &'static str,
    id: i64,
    form: RoomForm,
    errors: Vec<String>,
}

fn check_room(lang: Lang, form: &RoomForm) -> Result<(String, i64), Vec<String>> {
    let name = required_text(&form.name, 40);
    let capacity = if form.capacity.trim().is_empty() {
        Some(0)
    } else {
        format::parse_int(&form.capacity, 0, 1000)
    };
    let mut errors = vec![];
    if name.is_none() {
        errors.push(i18n::get(lang, "room.err_name").to_owned());
    }
    if capacity.is_none() {
        errors.push(i18n::get(lang, "room.err_capacity").to_owned());
    }
    match (name, capacity) {
        (Some(name), Some(capacity)) => Ok((name, capacity)),
        _ => Err(errors),
    }
}

async fn rooms_page(
    state: &AppState,
    user: &auth::CurrentUser,
    form: RoomForm,
    errors: Vec<String>,
    notice: Option<super::Notice>,
) -> AppResult<Response> {
    let p = Page::for_user(state, user, "settings", "/settings/rooms").await?;
    let rooms = store::rooms::list(&state.db).await?;
    render(RoomsPage {
        p,
        tab: "rooms",
        rooms,
        form,
        errors,
        notice,
    })
}

pub async fn rooms(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Query(query): Query<NoticeQuery>,
) -> AppResult<Response> {
    let notice = query.notice(user.language);
    rooms_page(&state, &user, RoomForm::default(), vec![], notice).await
}

pub async fn room_create(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Form(form): Form<RoomForm>,
) -> AppResult<Response> {
    let (name, capacity) = match check_room(user.language, &form) {
        Ok(ok) => ok,
        Err(errors) => return rooms_page(&state, &user, form, errors, None).await,
    };
    match store::rooms::create(&state.db, &name, capacity).await {
        Ok(_) => {}
        Err(err) if store::is_unique_violation(&err) => {
            let errors = vec![i18n::get(user.language, "room.err_taken").to_owned()];
            return rooms_page(&state, &user, form, errors, None).await;
        }
        Err(err) => return Err(err.into()),
    }
    audit::record(
        &state.db,
        state.now_unix(),
        Some(user.id),
        "room.created",
        &name,
    )
    .await?;
    Ok(redirect_ok("/settings/rooms", "saved"))
}

pub async fn room_form(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    let Some(room) = store::rooms::get(&state.db, id).await? else {
        return not_found_page(&state, &user).await;
    };
    let p = Page::for_user(&state, &user, "settings", &format!("/settings/rooms/{id}")).await?;
    let form = RoomForm {
        name: room.name,
        capacity: if room.capacity > 0 {
            room.capacity.to_string()
        } else {
            String::new()
        },
        active: checked(room.active),
    };
    render(RoomEditPage {
        p,
        tab: "rooms",
        id,
        form,
        errors: vec![],
    })
}

pub async fn room_update(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Path(id): Path<i64>,
    Form(form): Form<RoomForm>,
) -> AppResult<Response> {
    if store::rooms::get(&state.db, id).await?.is_none() {
        return not_found_page(&state, &user).await;
    }
    let mut errors = vec![];
    if let Ok((name, capacity)) = check_room(user.language, &form).map_err(|e| errors = e) {
        let active = ticked(&form.active);
        match store::rooms::update(&state.db, id, &name, capacity, active).await {
            Ok(()) => {
                audit::record(
                    &state.db,
                    state.now_unix(),
                    Some(user.id),
                    "room.updated",
                    &name,
                )
                .await?;
                return Ok(redirect_ok("/settings/rooms", "saved"));
            }
            Err(err) if store::is_unique_violation(&err) => {
                errors.push(i18n::get(user.language, "room.err_taken").to_owned());
            }
            Err(err) => return Err(err.into()),
        }
    }
    let p = Page::for_user(&state, &user, "settings", &format!("/settings/rooms/{id}")).await?;
    render(RoomEditPage {
        p,
        tab: "rooms",
        id,
        form,
        errors,
    })
}

// ---------------------------------------------------------------------------------- teachers

#[derive(Template)]
#[template(path = "centre/teachers.html")]
struct TeachersPage {
    p: Page,
    tab: &'static str,
    teachers: Vec<Teacher>,
    notice: Option<super::Notice>,
}

#[derive(Deserialize)]
pub struct TeacherForm {
    full_name: String,
    #[serde(default)]
    phone: String,
    pay_kind: String,
    #[serde(default)]
    pay_value: String,
    #[serde(default)]
    active: Option<String>,
}

#[derive(Template)]
#[template(path = "centre/teacher_form.html")]
struct TeacherFormPage {
    p: Page,
    tab: &'static str,
    /// `None` for a new teacher.
    id: Option<i64>,
    form: TeacherForm,
    errors: Vec<String>,
    /// The teacher's login, if one was made.
    login: Option<store::users::LoginInfo>,
    /// The teacher's active groups.
    groups: Vec<store::groups::Group>,
    /// Other active groups the owner can give this teacher.
    other_groups: Vec<Choice>,
    notice: Option<Notice>,
}

/// The teacher form, with (for a saved teacher) their login and groups below it.
async fn teacher_page(
    state: &AppState,
    user: &auth::CurrentUser,
    id: Option<i64>,
    form: TeacherForm,
    errors: Vec<String>,
    notice: Option<Notice>,
) -> AppResult<Response> {
    let path = match id {
        Some(id) => format!("/settings/teachers/{id}"),
        None => "/settings/teachers/new".to_owned(),
    };
    let p = Page::for_user(state, user, "settings", &path).await?;
    let (mut login, mut groups, mut other_groups) = (None, vec![], vec![]);
    if let Some(id) = id {
        login = store::users::login_of_teacher(&state.db, id).await?;
        let filter = store::groups::Filter {
            status: Some(store::groups::GroupStatus::Active),
            ..store::groups::Filter::default()
        };
        for g in store::groups::list(&state.db, &filter, p.today).await? {
            if g.teacher_id == id {
                groups.push(g);
            } else {
                let label = format!(
                    "{} \u{b7} {} \u{b7} {} {}",
                    g.name,
                    g.teacher_name,
                    p.days(&g.weekdays),
                    format::hhmm(g.start_minute)
                );
                other_groups.push(Choice::new(g.id, label, false));
            }
        }
    }
    render(TeacherFormPage {
        p,
        tab: "teachers",
        id,
        form,
        errors,
        login,
        groups,
        other_groups,
        notice,
    })
}

struct CheckedTeacher {
    full_name: String,
    phone: String,
    pay_kind: PayKind,
    pay_value: i64,
}

fn check_teacher(lang: Lang, form: &TeacherForm) -> Result<CheckedTeacher, Vec<String>> {
    let mut errors = vec![];
    let full_name = required_text(&form.full_name, 100);
    if full_name.is_none() {
        errors.push(i18n::get(lang, "teacher.err_name").to_owned());
    }
    let phone = format::clean_phone(&form.phone);
    if phone.is_none() {
        errors.push(i18n::get(lang, "common.err_phone").to_owned());
    }
    let pay_kind = PayKind::from_code(&form.pay_kind);
    let pay_value = match pay_kind {
        _ if form.pay_value.trim().is_empty() => Some(0),
        Some(PayKind::Percent) => format::parse_int(&form.pay_value, 0, 100),
        Some(PayKind::PerLesson) => format::parse_money(&form.pay_value),
        None => None,
    };
    if pay_kind.is_none() || pay_value.is_none() {
        errors.push(i18n::get(lang, "teacher.err_pay").to_owned());
    }
    match (full_name, phone, pay_kind, pay_value) {
        (Some(full_name), Some(phone), Some(pay_kind), Some(pay_value)) => Ok(CheckedTeacher {
            full_name,
            phone,
            pay_kind,
            pay_value,
        }),
        _ => Err(errors),
    }
}

pub async fn teachers(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Query(query): Query<NoticeQuery>,
) -> AppResult<Response> {
    let p = Page::for_user(&state, &user, "settings", "/settings/teachers").await?;
    let teachers = store::teachers::list(&state.db).await?;
    render(TeachersPage {
        notice: query.notice(p.lang),
        p,
        tab: "teachers",
        teachers,
    })
}

pub async fn teacher_new(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
) -> AppResult<Response> {
    let form = TeacherForm {
        full_name: String::new(),
        phone: String::new(),
        pay_kind: PayKind::Percent.code().to_owned(),
        pay_value: String::new(),
        active: checked(true),
    };
    teacher_page(&state, &user, None, form, vec![], None).await
}

pub async fn teacher_create(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Form(form): Form<TeacherForm>,
) -> AppResult<Response> {
    let t = match check_teacher(user.language, &form) {
        Ok(t) => t,
        Err(errors) => return teacher_page(&state, &user, None, form, errors, None).await,
    };
    let input = TeacherInput {
        full_name: &t.full_name,
        phone: &t.phone,
        pay_kind: t.pay_kind,
        pay_value: t.pay_value,
        active: true,
    };
    let now = state.now_unix();
    store::teachers::create(&state.db, &input, now).await?;
    audit::record(
        &state.db,
        now,
        Some(user.id),
        "teacher.created",
        &t.full_name,
    )
    .await?;
    Ok(redirect_ok("/settings/teachers", "saved"))
}

pub async fn teacher_form(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Path(id): Path<i64>,
    Query(query): Query<NoticeQuery>,
) -> AppResult<Response> {
    let Some(teacher) = store::teachers::get(&state.db, id).await? else {
        return not_found_page(&state, &user).await;
    };
    let notice = query.notice(user.language);
    teacher_page(
        &state,
        &user,
        Some(id),
        saved_teacher_form(teacher),
        vec![],
        notice,
    )
    .await
}

fn saved_teacher_form(teacher: store::teachers::Teacher) -> TeacherForm {
    TeacherForm {
        full_name: teacher.full_name,
        phone: teacher.phone,
        pay_kind: teacher.pay_kind.code().to_owned(),
        pay_value: teacher.pay_value.to_string(),
        active: checked(teacher.active),
    }
}

#[derive(Deserialize)]
pub struct GiveGroupForm {
    group_id: String,
}

/// Pairs a teacher with a group from the teacher's page: the group gets this teacher, if the
/// teacher is free at the group's times.
pub async fn teacher_give_group(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Path(id): Path<i64>,
    Form(form): Form<GiveGroupForm>,
) -> AppResult<Response> {
    let Some(teacher) = store::teachers::get(&state.db, id).await? else {
        return not_found_page(&state, &user).await;
    };
    let today = state.now().date();
    let group = match form.group_id.parse::<i64>() {
        Ok(group_id) => store::groups::get(&state.db, group_id, today).await?,
        Err(_) => None,
    };
    let Some((group, mut input)) = group.and_then(|g| g.input().map(|input| (g, input))) else {
        return Ok(redirect_err(
            &format!("/settings/teachers/{id}"),
            "pick_group",
        ));
    };
    input.teacher_id = id;
    let errors =
        super::groups::clash_errors(&state, user.language, &input, Some(group.id), today).await?;
    if !errors.is_empty() {
        let form = saved_teacher_form(teacher);
        return teacher_page(&state, &user, Some(id), form, errors, None).await;
    }
    store::groups::set_teacher(&state.db, group.id, id).await?;
    let details = format!(
        "{}: {} -> {}",
        group.name, group.teacher_name, teacher.full_name
    );
    audit::record(
        &state.db,
        state.now_unix(),
        Some(user.id),
        "group.teacher_changed",
        &details,
    )
    .await?;
    Ok(redirect_ok(
        &format!("/settings/teachers/{id}"),
        "group_given",
    ))
}

pub async fn teacher_update(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Path(id): Path<i64>,
    Form(form): Form<TeacherForm>,
) -> AppResult<Response> {
    if store::teachers::get(&state.db, id).await?.is_none() {
        return not_found_page(&state, &user).await;
    }
    let t = match check_teacher(user.language, &form) {
        Ok(t) => t,
        Err(errors) => return teacher_page(&state, &user, Some(id), form, errors, None).await,
    };
    let input = TeacherInput {
        full_name: &t.full_name,
        phone: &t.phone,
        pay_kind: t.pay_kind,
        pay_value: t.pay_value,
        active: ticked(&form.active),
    };
    store::teachers::update(&state.db, id, &input).await?;
    store::users::rename(&state.db, store::users::Owner::Teacher(id), &t.full_name).await?;
    audit::record(
        &state.db,
        state.now_unix(),
        Some(user.id),
        "teacher.updated",
        &t.full_name,
    )
    .await?;
    Ok(redirect_ok("/settings/teachers", "saved"))
}

// ---------------------------------------------------------------------------------- users

#[derive(Deserialize, Default)]
pub struct UserForm {
    full_name: String,
    login: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    password2: String,
    role: String,
    #[serde(default)]
    teacher_id: String,
}

#[derive(Template)]
#[template(path = "centre/users.html")]
struct UsersPage {
    p: Page,
    tab: &'static str,
    users: Vec<UserRow>,
    /// Teachers who do not have a login yet.
    free_teachers: Vec<Teacher>,
    form: UserForm,
    errors: Vec<String>,
    notice: Option<super::Notice>,
}

async fn users_page(
    state: &AppState,
    user: &auth::CurrentUser,
    form: UserForm,
    errors: Vec<String>,
    notice: Option<super::Notice>,
) -> AppResult<Response> {
    let p = Page::for_user(state, user, "settings", "/settings/users").await?;
    let users = store::users::list(&state.db).await?;
    let free_teachers = store::teachers::list(&state.db)
        .await?
        .into_iter()
        .filter(|t| t.active && t.login.is_none())
        .collect();
    render(UsersPage {
        p,
        tab: "users",
        users,
        free_teachers,
        form,
        errors,
        notice,
    })
}

pub async fn users(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Query(query): Query<NoticeQuery>,
) -> AppResult<Response> {
    let notice = query.notice(user.language);
    let form = UserForm {
        role: "reception".to_owned(),
        ..UserForm::default()
    };
    users_page(&state, &user, form, vec![], notice).await
}

pub async fn user_create(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Form(form): Form<UserForm>,
) -> AppResult<Response> {
    let lang = user.language;
    let mut errors = vec![];
    let full_name = required_text(&form.full_name, 100);
    if full_name.is_none() {
        errors.push(i18n::get(lang, "setup.err_name").to_owned());
    }
    let login = form.login.trim().to_owned();
    if !valid_login(&login) {
        errors.push(i18n::get(lang, "setup.err_login").to_owned());
    }
    if let Some(problem) = password_problem(lang, &form.password, &form.password2) {
        errors.push(problem);
    }
    // Only the setup makes an owner; here it is reception or a teacher.
    let role = match form.role.as_str() {
        "reception" => Some(Role::Reception),
        "teacher" => Some(Role::Teacher),
        _ => None,
    };
    let mut teacher_id = None;
    match role {
        None => errors.push(i18n::get(lang, "user.err_role").to_owned()),
        Some(Role::Teacher) => {
            let picked = form.teacher_id.parse::<i64>().ok();
            let teacher = match picked {
                Some(id) => store::teachers::get(&state.db, id).await?,
                None => None,
            };
            match teacher {
                Some(t) if t.login.is_none() => teacher_id = Some(t.id),
                _ => errors.push(i18n::get(lang, "user.err_teacher").to_owned()),
            }
        }
        Some(_) => {}
    }
    let (Some(full_name), Some(role), true) = (full_name, role, errors.is_empty()) else {
        let form = UserForm {
            password: String::new(),
            password2: String::new(),
            ..form
        };
        return users_page(&state, &user, form, errors, None).await;
    };

    let hash = auth::hash_password_async(form.password.clone()).await?;
    let settings_lang = store::settings::get(&state.db)
        .await?
        .map(|s| s.language)
        .unwrap_or(Lang::Uz);
    let new_user = NewUser {
        full_name: &full_name,
        login: &login,
        password_hash: &hash,
        role,
        language: settings_lang,
        teacher_id,
        student_id: None,
        starter_password: None,
    };
    let now = state.now_unix();
    match store::users::create(&state.db, &new_user, now).await {
        Ok(_) => {}
        Err(err) if store::is_unique_violation(&err) => {
            let errors = vec![i18n::get(lang, "user.err_login_taken").to_owned()];
            let form = UserForm {
                password: String::new(),
                password2: String::new(),
                ..form
            };
            return users_page(&state, &user, form, errors, None).await;
        }
        Err(err) => return Err(err.into()),
    }
    audit::record(&state.db, now, Some(user.id), "user.created", &login).await?;
    Ok(redirect_ok("/settings/users", "user_created"))
}

#[derive(Deserialize)]
pub struct ActiveForm {
    active: String,
}

pub async fn user_set_active(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Path(id): Path<i64>,
    Form(form): Form<ActiveForm>,
) -> AppResult<Response> {
    let Some(target) = store::users::get_row(&state.db, id).await? else {
        return not_found_page(&state, &user).await;
    };
    // The owner cannot lock themselves (or another owner) out.
    if target.role == Role::Owner {
        return Ok(Redirect::to("/settings/users").into_response());
    }
    let active = form.active == "1";
    store::users::set_active(&state.db, id, active).await?;
    let action = if active {
        "user.enabled"
    } else {
        "user.disabled"
    };
    audit::record(
        &state.db,
        state.now_unix(),
        Some(user.id),
        action,
        &target.login,
    )
    .await?;
    Ok(redirect_ok("/settings/users", "saved"))
}

#[derive(Deserialize)]
pub struct SetPasswordForm {
    password: String,
    password2: String,
}

pub async fn user_set_password(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Path(id): Path<i64>,
    Form(form): Form<SetPasswordForm>,
) -> AppResult<Response> {
    let Some(target) = store::users::get_row(&state.db, id).await? else {
        return not_found_page(&state, &user).await;
    };
    // The owner changes their own password on My account (it asks for the current one).
    if target.role == Role::Owner {
        return Ok(Redirect::to("/account").into_response());
    }
    if let Some(problem) = password_problem(user.language, &form.password, &form.password2) {
        let form = UserForm {
            role: "reception".to_owned(),
            ..UserForm::default()
        };
        let errors = vec![format!("{}: {problem}", target.login)];
        return users_page(&state, &user, form, errors, None).await;
    }
    let hash = auth::hash_password_async(form.password).await?;
    store::users::set_password_hash(&state.db, id, &hash).await?;
    store::users::delete_all_sessions(&state.db, id).await?;
    audit::record(
        &state.db,
        state.now_unix(),
        Some(user.id),
        "user.password_set",
        &target.login,
    )
    .await?;
    Ok(redirect_ok("/settings/users", "password_set"))
}

// ---------------------------------------------------------------------------------- days off

#[derive(Deserialize, Default)]
pub struct DayOffForm {
    day: String,
    #[serde(default)]
    reason: String,
}

#[derive(Template)]
#[template(path = "centre/days_off.html")]
struct DaysOffPage {
    p: Page,
    tab: &'static str,
    days: Vec<DayOff>,
    form: DayOffForm,
    errors: Vec<String>,
    notice: Option<super::Notice>,
}

async fn days_off_page(
    state: &AppState,
    user: &auth::CurrentUser,
    form: DayOffForm,
    errors: Vec<String>,
    notice: Option<super::Notice>,
) -> AppResult<Response> {
    let p = Page::for_user(state, user, "settings", "/settings/days-off").await?;
    // Last year's and the coming year's days off.
    let from = p.today - time::Duration::days(366);
    let to = p.today + time::Duration::days(366);
    let days = store::days_off::between(&state.db, from, to).await?;
    render(DaysOffPage {
        p,
        tab: "days_off",
        days,
        form,
        errors,
        notice,
    })
}

pub async fn days_off(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Query(query): Query<NoticeQuery>,
) -> AppResult<Response> {
    let notice = query.notice(user.language);
    days_off_page(&state, &user, DayOffForm::default(), vec![], notice).await
}

pub async fn day_off_add(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Form(form): Form<DayOffForm>,
) -> AppResult<Response> {
    let lang = user.language;
    let day = format::parse_date(&form.day);
    let reason = form.reason.trim().to_owned();
    let mut errors = vec![];
    if day.is_none() {
        errors.push(i18n::get(lang, "dayoff.err_day").to_owned());
    }
    if reason.chars().count() > 60 {
        errors.push(i18n::get(lang, "common.err_too_long").to_owned());
    }
    let (Some(day), true) = (day, errors.is_empty()) else {
        return days_off_page(&state, &user, form, errors, None).await;
    };
    match store::days_off::add(&state.db, day, &reason).await {
        Ok(()) => {}
        Err(err) if store::is_unique_violation(&err) => {
            let errors = vec![i18n::get(lang, "dayoff.err_taken").to_owned()];
            return days_off_page(&state, &user, form, errors, None).await;
        }
        Err(err) => return Err(err.into()),
    }
    let details = format!("{} {reason}", format::iso_date(day));
    audit::record(
        &state.db,
        state.now_unix(),
        Some(user.id),
        "day_off.added",
        &details,
    )
    .await?;
    Ok(redirect_ok("/settings/days-off", "saved"))
}

pub async fn day_off_remove(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Path(day): Path<String>,
) -> AppResult<Response> {
    let Some(day) = format::parse_date(&day) else {
        return not_found_page(&state, &user).await;
    };
    store::days_off::remove(&state.db, day).await?;
    let details = format::iso_date(day);
    audit::record(
        &state.db,
        state.now_unix(),
        Some(user.id),
        "day_off.removed",
        &details,
    )
    .await?;
    Ok(redirect_ok("/settings/days-off", "saved"))
}
