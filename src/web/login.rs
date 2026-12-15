//! First-run setup (the owner account), logging in and logging out.

use askama::Template;
use axum::extract::{Form, State};
use axum::response::{IntoResponse, Redirect, Response};
use axum_extra::extract::cookie::CookieJar;
use serde::Deserialize;

use super::{Page, cookie_lang, password_problem, render, required_text, valid_login};
use crate::auth::{self, CurrentUser, Role};
use crate::error::AppResult;
use crate::i18n::{self, Lang};
use crate::state::AppState;
use crate::store::settings::Settings;
use crate::store::users::NewUser;
use crate::{audit, store};

// ---------------------------------------------------------------------------------- setup

#[derive(Template)]
#[template(path = "setup.html")]
struct SetupPage {
    p: Page,
    form: SetupForm,
    errors: Vec<String>,
}

#[derive(Deserialize, Default)]
pub struct SetupForm {
    centre_name: String,
    full_name: String,
    login: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    password2: String,
    language: String,
}

impl SetupForm {
    /// The form as it comes back after an error: everything kept except the passwords.
    fn without_passwords(self) -> SetupForm {
        SetupForm {
            password: String::new(),
            password2: String::new(),
            ..self
        }
    }
}

pub async fn setup_form(State(state): State<AppState>, jar: CookieJar) -> AppResult<Response> {
    if store::users::count(&state.db).await? > 0 {
        return Ok(Redirect::to("/login").into_response());
    }
    let p = Page::public(&state, &jar, "/setup").await?;
    let form = SetupForm {
        language: p.lang.code().to_owned(),
        ..SetupForm::default()
    };
    render(SetupPage {
        p,
        form,
        errors: vec![],
    })
}

pub async fn setup_submit(
    State(state): State<AppState>,
    jar: CookieJar,
    Form(form): Form<SetupForm>,
) -> AppResult<Response> {
    if store::users::count(&state.db).await? > 0 {
        return Ok(Redirect::to("/login").into_response());
    }
    let p = Page::public(&state, &jar, "/setup").await?;
    let lang = p.lang;

    let mut errors = vec![];
    let centre_name = required_text(&form.centre_name, 100);
    if centre_name.is_none() {
        errors.push(i18n::get(lang, "setup.err_centre").to_owned());
    }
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
    let language = Lang::from_code(&form.language).unwrap_or(lang);
    let (Some(centre_name), Some(full_name), true) = (centre_name, full_name, errors.is_empty())
    else {
        let form = form.without_passwords();
        return render(SetupPage { p, form, errors });
    };

    let password_hash = auth::hash_password_async(form.password).await?;
    let now = state.now_unix();
    let (token, token_hash) = auth::new_session_token();

    // Settings, the owner and their first session are saved together or not at all.
    let mut tx = state.db.begin().await?;
    if store::users::count(&mut *tx).await? > 0 {
        return Ok(Redirect::to("/login").into_response());
    }
    let settings = Settings {
        centre_name,
        language,
        currency: "so'm".to_owned(),
        rounding_step: 1000,
        teachers_take_payments: true,
    };
    store::settings::create(&mut *tx, &settings).await?;
    let owner = NewUser {
        full_name: &full_name,
        login: &login,
        password_hash: &password_hash,
        role: Role::Owner,
        language,
        teacher_id: None,
        student_id: None,
        starter_password: None,
    };
    let owner_id = store::users::create(&mut *tx, &owner, now).await?;
    store::users::create_session(&mut *tx, &token_hash, owner_id, now).await?;
    audit::record(
        &mut *tx,
        now,
        Some(owner_id),
        "setup",
        &settings.centre_name,
    )
    .await?;
    tx.commit().await?;

    tracing::info!("first-run setup done, owner {login:?}");
    let jar = jar.add(auth::session_cookie(token));
    Ok((jar, Redirect::to("/dashboard")).into_response())
}

// ---------------------------------------------------------------------------------- login

#[derive(Template)]
#[template(path = "login.html")]
struct LoginPage {
    p: Page,
    login: String,
    error: Option<String>,
}

#[derive(Deserialize)]
pub struct LoginForm {
    login: String,
    password: String,
}

pub async fn login_form(State(state): State<AppState>, jar: CookieJar) -> AppResult<Response> {
    if store::users::count(&state.db).await? == 0 {
        return Ok(Redirect::to("/setup").into_response());
    }
    let p = Page::public(&state, &jar, "/login").await?;
    render(LoginPage {
        p,
        login: String::new(),
        error: None,
    })
}

pub async fn login_submit(
    State(state): State<AppState>,
    jar: CookieJar,
    Form(form): Form<LoginForm>,
) -> AppResult<Response> {
    let p = Page::public(&state, &jar, "/login").await?;
    let lang = p.lang;
    let login = form.login.trim().to_owned();
    let now = state.now_unix();

    if let Err(seconds) = state.login_guard.check(&login, now) {
        let error = i18n::format(lang, "login.locked", &[("seconds", &seconds.to_string())]);
        return render(LoginPage {
            p,
            login,
            error: Some(error),
        });
    }

    let row = store::users::find_for_login(&state.db, &login).await?;
    let user = match row {
        Some(row) => {
            let password_ok = auth::password_ok(
                form.password,
                row.password_hash.clone(),
                row.starter_password.clone(),
            )
            .await;
            (password_ok && row.active).then_some(row)
        }
        None => {
            auth::waste_time_like_a_password_check(form.password).await;
            None
        }
    };
    let Some(user) = user else {
        state.login_guard.failed(&login, now);
        let error = i18n::get(lang, "login.wrong").to_owned();
        return render(LoginPage {
            p,
            login,
            error: Some(error),
        });
    };

    state.login_guard.succeeded(&login);
    // A language picked on the login page is kept for this user.
    if let Some(picked) = cookie_lang(&jar)
        && picked != user.language
    {
        store::users::set_language(&state.db, user.id, picked).await?;
    }
    let (token, token_hash) = auth::new_session_token();
    store::users::create_session(&state.db, &token_hash, user.id, now).await?;
    audit::record(&state.db, now, Some(user.id), "login", &user.login).await?;

    let jar = jar.add(auth::session_cookie(token));
    Ok((jar, Redirect::to(user.role.home())).into_response())
}

pub async fn logout(
    State(state): State<AppState>,
    user: CurrentUser,
    jar: CookieJar,
) -> AppResult<Response> {
    store::users::delete_session(&state.db, &user.token_hash).await?;
    audit::record(
        &state.db,
        state.now_unix(),
        Some(user.id),
        "logout",
        &user.login,
    )
    .await?;
    let jar = jar.remove(auth::removal_cookie());
    Ok((jar, Redirect::to("/login")).into_response())
}
