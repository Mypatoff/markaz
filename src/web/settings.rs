//! The centre's settings (owner only) and the user's own account page (everyone).

use askama::Template;
use axum::extract::{Form, Query, State};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;

use super::{Page, password_problem, render, required_text};
use crate::auth::{self, CurrentUser, RequireOwner};
use crate::error::AppResult;
use crate::format;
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
    /// The address teachers open on their phones, when this PC is on a network.
    phone_url: Option<String>,
    /// That address as a QR code (an `<svg>` element).
    qr_svg: String,
    form: SettingsForm,
    errors: Vec<String>,
    saved: bool,
}

#[derive(Deserialize)]
pub struct SettingsForm {
    centre_name: String,
    language: String,
    currency: String,
    rounding_step: String,
    #[serde(default)]
    teachers_take_payments: Option<String>,
}

/// The rounding steps offered for prorated fees.
const ROUNDING_STEPS: [i64; 5] = [1, 100, 500, 1000, 5000];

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
        rounding_step: settings.rounding_step.to_string(),
        teachers_take_payments: super::checked(settings.teachers_take_payments),
    };
    let (phone_url, qr_svg) = phone_address(&state);
    render(SettingsPage {
        p,
        tab: "general",
        phone_url,
        qr_svg,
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
    let rounding_step = form
        .rounding_step
        .parse::<i64>()
        .ok()
        .filter(|step| ROUNDING_STEPS.contains(step));
    if rounding_step.is_none() {
        errors.push(i18n::get(lang, "settings.err_rounding").to_owned());
    }
    let (Some(centre_name), Some(currency), Some(language), Some(rounding_step)) =
        (centre_name, currency, language, rounding_step)
    else {
        let p = Page::for_user(&state, &user, "settings", "/settings").await?;
        let (phone_url, qr_svg) = phone_address(&state);
        return render(SettingsPage {
            p,
            tab: "general",
            phone_url,
            qr_svg,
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
    settings.rounding_step = rounding_step;
    settings.teachers_take_payments = super::ticked(&form.teachers_take_payments);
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

/// The address of this PC on the local network (for example `http://192.168.1.10:8090`) and a QR
/// code of it, so teachers can open the app by pointing their phone's camera at the screen.
pub(super) fn phone_address(state: &AppState) -> (Option<String>, String) {
    let Some(ip) = lan_ip() else {
        return (None, String::new());
    };
    let url = format!("http://{ip}:{}", state.port);
    let svg = super::qr_svg(&url);
    (Some(url), svg)
}

/// The login page's address on the local network and a QR code of it, for the login slips.
pub(super) fn login_address(state: &AppState) -> (Option<String>, String) {
    let Some(ip) = lan_ip() else {
        return (None, String::new());
    };
    let url = format!("http://{ip}:{}/login", state.port);
    let svg = super::qr_svg(&url);
    (Some(url), svg)
}

/// This PC's IP address on the local network. "Connecting" a UDP socket sends nothing; it only
/// makes the system pick the network card it would use, whose address is what phones need.
fn lan_ip() -> Option<std::net::IpAddr> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("8.8.8.8:80").ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then_some(ip)
}

impl SettingsPage {
    fn rounding_steps(&self) -> Vec<super::Choice> {
        ROUNDING_STEPS
            .iter()
            .map(|step| {
                super::Choice::new(
                    step,
                    format::money(*step),
                    step.to_string() == self.form.rounding_step,
                )
            })
            .collect()
    }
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
    let (stored, starter) = store::users::stored_password(&state.db, user.id).await?;
    let mut errors = vec![];
    if !auth::password_ok(form.current, stored, starter).await {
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
