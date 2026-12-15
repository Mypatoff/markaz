//! The centre's settings (owner only) and the user's own account page (everyone).

use askama::Template;
use axum::extract::{Form, Query, State};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;

use super::{Page, password_problem, render, required_text};
use crate::auth::{self, CurrentUser, RequireOwner};
use crate::error::AppResult;
use crate::i18n::{self, Lang};
use crate::state::AppState;
use crate::{audit, store};

#[derive(Deserialize)]
pub struct SavedQuery {
    #[serde(default)]
    saved: Option<String>,
}

// ---------------------------------------------------------------------------------- settings

#[derive(Template)]
#[template(path = "settings.html")]
struct SettingsPage {
    p: Page,
    tab: &'static str,
    form: SettingsForm,
    errors: Vec<String>,
    saved: bool,
}

#[derive(Deserialize)]
pub struct SettingsForm {
    centre_name: String,
    language: String,
    currency: String,
}

pub async fn show(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Query(query): Query<SavedQuery>,
) -> AppResult<Response> {
    let p = Page::for_user(&state, &user, "settings", "/settings").await?;
    let settings = store::settings::get(&state.db)
        .await?
        .ok_or_else(|| anyhow::anyhow!("settings are missing after setup"))?;
    let form = SettingsForm {
        centre_name: settings.centre_name,
        language: settings.language.code().to_owned(),
        currency: settings.currency,
    };
    render(SettingsPage {
        p,
        tab: "general",
        form,
        errors: vec![],
        saved: query.saved.is_some(),
    })
}

pub async fn save(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Form(form): Form<SettingsForm>,
) -> AppResult<Response> {
    let lang = user.language;
    let mut errors = vec![];
    let centre_name = required_text(&form.centre_name, 100);
    if centre_name.is_none() {
        errors.push(i18n::get(lang, "setup.err_centre").to_owned());
    }
    let currency = required_text(&form.currency, 10);
    if currency.is_none() {
        errors.push(i18n::get(lang, "settings.err_currency").to_owned());
    }
    let language = Lang::from_code(&form.language);
    if language.is_none() {
        errors.push(i18n::get(lang, "settings.err_language").to_owned());
    }
    let (Some(centre_name), Some(currency), Some(language)) = (centre_name, currency, language)
    else {
        let p = Page::for_user(&state, &user, "settings", "/settings").await?;
        return render(SettingsPage {
            p,
            tab: "general",
            form,
            errors,
            saved: false,
        });
    };

    let mut settings = store::settings::get(&state.db)
        .await?
        .ok_or_else(|| anyhow::anyhow!("settings are missing after setup"))?;
    settings.centre_name = centre_name;
    settings.currency = currency;
    settings.language = language;
    store::settings::save(&state.db, &settings).await?;
    audit::record(
        &state.db,
        state.now_unix(),
        Some(user.id),
        "settings.saved",
        &settings.centre_name,
    )
    .await?;
    Ok(Redirect::to("/settings?saved=1").into_response())
}

// ---------------------------------------------------------------------------------- account

#[derive(Template)]
#[template(path = "account.html")]
struct AccountPage {
    p: Page,
    errors: Vec<String>,
    saved: bool,
}

#[derive(Deserialize)]
pub struct PasswordForm {
    current: String,
    password: String,
    password2: String,
}

pub async fn account(
    State(state): State<AppState>,
    user: CurrentUser,
    Query(query): Query<SavedQuery>,
) -> AppResult<Response> {
    let p = Page::for_user(&state, &user, "account", "/account").await?;
    render(AccountPage {
        p,
        errors: vec![],
        saved: query.saved.is_some(),
    })
}

pub async fn change_password(
    State(state): State<AppState>,
    user: CurrentUser,
    Form(form): Form<PasswordForm>,
) -> AppResult<Response> {
    let lang = user.language;
    let stored = store::users::password_hash(&state.db, user.id).await?;
    let mut errors = vec![];
    if !auth::verify_password_async(form.current, stored).await {
        errors.push(i18n::get(lang, "account.err_current").to_owned());
    }
    if let Some(problem) = password_problem(lang, &form.password, &form.password2) {
        errors.push(problem);
    }
    if !errors.is_empty() {
        let p = Page::for_user(&state, &user, "account", "/account").await?;
        return render(AccountPage {
            p,
            errors,
            saved: false,
        });
    }

    let hash = auth::hash_password_async(form.password).await?;
    store::users::set_password_hash(&state.db, user.id, &hash).await?;
    // Anyone else logged in as this user (an old phone, a shared PC) is logged out.
    store::users::delete_other_sessions(&state.db, user.id, &user.token_hash).await?;
    audit::record(
        &state.db,
        state.now_unix(),
        Some(user.id),
        "password.changed",
        &user.login,
    )
    .await?;
    Ok(Redirect::to("/account?saved=1").into_response())
}
