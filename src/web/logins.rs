//! Logins the program makes up for teachers and students, and their printable slips.
//!
//! A made-up password stays readable until the person picks their own (see
//! `store::users::set_made_up_password`), so a lost slip can simply be printed again. Once they
//! have picked their own, nobody can see it: the slip page then offers a new made-up one.

use askama::Template;
use axum::extract::{Form, Path, Query, State};
use axum::response::Response;
use serde::Deserialize;

use super::{
    Notice, NoticeQuery, Page, not_found_page, redirect_err, redirect_ok, render,
    settings::login_address,
};
use crate::audit;
use crate::auth::{CurrentUser, RequireOwner, RequireStaff};
use crate::error::AppResult;
use crate::i18n::Lang;
use crate::state::AppState;
use crate::store;
use crate::store::users::{LoginInfo, Owner};

/// One cut-out slip: whose login it is, the login and the password.
pub struct Slip {
    pub name: String,
    pub login: String,
    pub password: String,
}

#[derive(Template)]
#[template(path = "logins/slips.html")]
struct SlipsPage {
    p: Page,
    heading: String,
    /// Where the "back" button goes.
    back: String,
    slips: Vec<Slip>,
    /// People who picked their own password: there is nothing to print for them.
    own_password: Vec<String>,
    /// How many people (a group's students) have no login yet; `make_url` makes them.
    without_login: usize,
    make_url: String,
    /// For one person: where "New password" is sent (`None` on a group's page).
    new_password_url: Option<String>,
    /// The login page's address on the local network and its QR code.
    address: Option<String>,
    qr: String,
    notice: Option<Notice>,
}

/// New logins speak the centre's language until the person picks another.
async fn centre_lang(state: &AppState) -> AppResult<Lang> {
    Ok(store::settings::get(&state.db)
        .await?
        .map_or(Lang::Uz, |s| s.language))
}

/// Puts `info` on a slip, or on the "picked their own password" list.
fn sort_out(name: String, info: LoginInfo, slips: &mut Vec<Slip>, own: &mut Vec<String>) {
    match info.starter_password {
        Some(password) => slips.push(Slip {
            name,
            login: info.login,
            password,
        }),
        None => own.push(name),
    }
}

struct SlipsFor {
    heading: String,
    back: String,
    slips: Vec<Slip>,
    own_password: Vec<String>,
    without_login: usize,
    make_url: String,
    new_password_url: Option<String>,
}

async fn slips_page(
    state: &AppState,
    user: &CurrentUser,
    path: &str,
    notice: Option<Notice>,
    s: SlipsFor,
) -> AppResult<Response> {
    let p = Page::for_user(state, user, "settings", path).await?;
    let (address, qr) = login_address(state);
    render(SlipsPage {
        p,
        heading: s.heading,
        back: s.back,
        slips: s.slips,
        own_password: s.own_password,
        without_login: s.without_login,
        make_url: s.make_url,
        new_password_url: s.new_password_url,
        address,
        qr,
        notice,
    })
}

/// Makes a login for a student who has none (called when a student is added or imported, too).
pub async fn make_for_student(
    state: &AppState,
    student_id: i64,
    full_name: &str,
) -> AppResult<bool> {
    if store::users::login_of_student(&state.db, student_id)
        .await?
        .is_some()
    {
        return Ok(false);
    }
    let lang = centre_lang(state).await?;
    store::users::create_made_up(
        &state.db,
        Owner::Student(student_id),
        full_name,
        lang,
        state.now_unix(),
    )
    .await?;
    Ok(true)
}

/// A new made-up password: the old one stops working and every phone logged in with it is logged
/// out.
async fn new_password(state: &AppState, by: &CurrentUser, info: &LoginInfo) -> AppResult<()> {
    store::users::set_made_up_password(&state.db, info.user_id).await?;
    store::users::delete_all_sessions(&state.db, info.user_id).await?;
    audit::record(
        &state.db,
        state.now_unix(),
        Some(by.id),
        "user.password_made",
        &info.login,
    )
    .await?;
    Ok(())
}

// ---------------------------------------------------------------------------------- teachers

pub async fn teacher_make(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    let Some(teacher) = store::teachers::get(&state.db, id).await? else {
        return not_found_page(&state, &user).await;
    };
    if store::users::login_of_teacher(&state.db, id)
        .await?
        .is_none()
    {
        let lang = centre_lang(&state).await?;
        let now = state.now_unix();
        store::users::create_made_up(&state.db, Owner::Teacher(id), &teacher.full_name, lang, now)
            .await?;
        audit::record(
            &state.db,
            now,
            Some(user.id),
            "user.created",
            &teacher.full_name,
        )
        .await?;
    }
    Ok(redirect_ok(
        &format!("/settings/teachers/{id}/slip"),
        "login_made",
    ))
}

pub async fn teacher_new_password(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    let Some(info) = store::users::login_of_teacher(&state.db, id).await? else {
        return Ok(redirect_err(
            &format!("/settings/teachers/{id}"),
            "no_login",
        ));
    };
    new_password(&state, &user, &info).await?;
    Ok(redirect_ok(
        &format!("/settings/teachers/{id}/slip"),
        "password_made",
    ))
}

pub async fn teacher_slip(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Path(id): Path<i64>,
    Query(query): Query<NoticeQuery>,
) -> AppResult<Response> {
    let Some(teacher) = store::teachers::get(&state.db, id).await? else {
        return not_found_page(&state, &user).await;
    };
    let Some(info) = store::users::login_of_teacher(&state.db, id).await? else {
        return Ok(redirect_err(
            &format!("/settings/teachers/{id}"),
            "no_login",
        ));
    };
    let (mut slips, mut own_password) = (vec![], vec![]);
    sort_out(
        teacher.full_name.clone(),
        info,
        &mut slips,
        &mut own_password,
    );
    let path = format!("/settings/teachers/{id}/slip");
    slips_page(
        &state,
        &user,
        &path,
        query.notice(user.language),
        SlipsFor {
            heading: teacher.full_name,
            back: format!("/settings/teachers/{id}"),
            slips,
            own_password,
            without_login: 0,
            make_url: String::new(),
            new_password_url: Some(format!("/settings/teachers/{id}/new-password")),
        },
    )
    .await
}

// ---------------------------------------------------------------------------------- students

pub async fn student_make(
    State(state): State<AppState>,
    RequireStaff(user): RequireStaff,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    let Some(student) = store::students::get(&state.db, id).await? else {
        return not_found_page(&state, &user).await;
    };
    if make_for_student(&state, id, &student.full_name).await? {
        audit::record(
            &state.db,
            state.now_unix(),
            Some(user.id),
            "user.created",
            &student.full_name,
        )
        .await?;
    }
    Ok(redirect_ok(&format!("/students/{id}/slip"), "login_made"))
}

pub async fn student_new_password(
    State(state): State<AppState>,
    RequireStaff(user): RequireStaff,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    let Some(info) = store::users::login_of_student(&state.db, id).await? else {
        return Ok(redirect_err(&format!("/students/{id}"), "no_login"));
    };
    new_password(&state, &user, &info).await?;
    Ok(redirect_ok(
        &format!("/students/{id}/slip"),
        "password_made",
    ))
}

#[derive(Deserialize)]
pub struct ActiveForm {
    active: String,
}

/// Turns a student's login off (for example a lost phone) or on again.
pub async fn student_set_active(
    State(state): State<AppState>,
    RequireStaff(user): RequireStaff,
    Path(id): Path<i64>,
    Form(form): Form<ActiveForm>,
) -> AppResult<Response> {
    let Some(info) = store::users::login_of_student(&state.db, id).await? else {
        return Ok(redirect_err(&format!("/students/{id}"), "no_login"));
    };
    let active = form.active == "1";
    store::users::set_active(&state.db, info.user_id, active).await?;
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
        &info.login,
    )
    .await?;
    Ok(redirect_ok(&format!("/students/{id}"), "saved"))
}

pub async fn student_slip(
    State(state): State<AppState>,
    RequireStaff(user): RequireStaff,
    Path(id): Path<i64>,
    Query(query): Query<NoticeQuery>,
) -> AppResult<Response> {
    let Some(student) = store::students::get(&state.db, id).await? else {
        return not_found_page(&state, &user).await;
    };
    let Some(info) = store::users::login_of_student(&state.db, id).await? else {
        return Ok(redirect_err(&format!("/students/{id}"), "no_login"));
    };
    let (mut slips, mut own_password) = (vec![], vec![]);
    sort_out(
        student.full_name.clone(),
        info,
        &mut slips,
        &mut own_password,
    );
    slips_page(
        &state,
        &user,
        &format!("/students/{id}/slip"),
        query.notice(user.language),
        SlipsFor {
            heading: student.full_name,
            back: format!("/students/{id}"),
            slips,
            own_password,
            without_login: 0,
            make_url: String::new(),
            new_password_url: Some(format!("/students/{id}/new-password")),
        },
    )
    .await
}

/// Logins for every student who has none yet (students added before logins existed).
pub async fn students_make_all(
    State(state): State<AppState>,
    RequireStaff(user): RequireStaff,
) -> AppResult<Response> {
    let missing = store::users::students_without_login(&state.db).await?;
    let mut made = 0;
    for (id, name) in &missing {
        if make_for_student(&state, *id, name).await? {
            made += 1;
        }
    }
    audit::record(
        &state.db,
        state.now_unix(),
        Some(user.id),
        "logins.made",
        &made.to_string(),
    )
    .await?;
    Ok(redirect_ok("/students", "logins_made"))
}

// ---------------------------------------------------------------------------------- a group

/// The slips of a group's students, to print on A4 and cut out in class.
pub async fn group_slips(
    State(state): State<AppState>,
    RequireStaff(user): RequireStaff,
    Path(id): Path<i64>,
    Query(query): Query<NoticeQuery>,
) -> AppResult<Response> {
    let today = state.now().date();
    let Some(group) = store::groups::get(&state.db, id, today).await? else {
        return not_found_page(&state, &user).await;
    };
    let (mut slips, mut own_password, mut without_login) = (vec![], vec![], 0);
    for e in store::enrollments::current_in_group(&state.db, id, today).await? {
        match store::users::login_of_student(&state.db, e.student_id).await? {
            Some(info) => sort_out(e.student_name, info, &mut slips, &mut own_password),
            None => without_login += 1,
        }
    }
    slips_page(
        &state,
        &user,
        &format!("/groups/{id}/slips"),
        query.notice(user.language),
        SlipsFor {
            heading: group.name,
            back: format!("/groups/{id}"),
            slips,
            own_password,
            without_login,
            make_url: format!("/groups/{id}/logins"),
            new_password_url: None,
        },
    )
    .await
}

/// Logins for the group's students who have none yet.
pub async fn group_make(
    State(state): State<AppState>,
    RequireStaff(user): RequireStaff,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    let today = state.now().date();
    if store::groups::get(&state.db, id, today).await?.is_none() {
        return not_found_page(&state, &user).await;
    }
    let mut made = 0;
    for e in store::enrollments::current_in_group(&state.db, id, today).await? {
        if make_for_student(&state, e.student_id, &e.student_name).await? {
            made += 1;
        }
    }
    audit::record(
        &state.db,
        state.now_unix(),
        Some(user.id),
        "logins.made",
        &made.to_string(),
    )
    .await?;
    Ok(redirect_ok(&format!("/groups/{id}/slips"), "logins_made"))
}
