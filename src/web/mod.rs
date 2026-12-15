//! The web pages: the router, what every page shows (`Page`), and things shared by all
//! handlers (static files, the 403/404 pages, the language switch, safety headers).

mod attendance;
mod centre;
mod dashboard;
mod excel;
mod groups;
mod import;
mod login;
mod logins;
mod me;
mod money;
mod program;
mod reports;
mod settings;
mod site;
mod students;
mod telegram;

/// The lessons of a day, for the Telegram summary.
pub use attendance::{DayLesson, lessons_on};

#[cfg(test)]
mod http_tests;
#[cfg(test)]
mod logins_tests;
#[cfg(test)]
mod phase2_tests;
#[cfg(test)]
mod phase3_tests;
#[cfg(test)]
mod phase4_tests;
#[cfg(test)]
mod phase5_tests;
#[cfg(test)]
mod phase6_tests;
#[cfg(test)]
mod phase7_tests;
#[cfg(test)]
mod site_tests;

use std::borrow::Borrow;

use askama::Template;
use axum::Router;
use axum::extract::{DefaultBodyLimit, Form, Path, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::{Next, from_fn};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use rust_embed::RustEmbed;
use serde::Deserialize;

use crate::auth::{self, CurrentUser, Role};
use crate::error::AppResult;
use crate::format;
use crate::i18n::{self, Lang};
use crate::schedule::Weekdays;
use crate::state::AppState;
use crate::store;
use time::Date;

pub fn app(state: AppState) -> Router {
    Router::new()
        .route("/", get(site::home))
        .route("/dashboard", get(dashboard::show))
        .route("/dashboard/checklist/hide", post(dashboard::hide_checklist))
        .route("/settings/website", get(site::settings).post(site::save))
        .route(
            "/settings/website/images/{name}",
            post(site::upload_image)
                .layer(DefaultBodyLimit::max(store::images::MAX_BYTES + 64 * 1024)),
        )
        .route(
            "/settings/website/images/{name}/delete",
            post(site::remove_image),
        )
        .route("/images/{name}", get(site::image))
        .route("/setup", get(login::setup_form).post(login::setup_submit))
        .route("/login", get(login::login_form).post(login::login_submit))
        .route("/logout", post(login::logout))
        .route("/lang", post(switch_language))
        .route("/settings", get(settings::show).post(settings::save))
        .route(
            "/settings/courses",
            get(centre::courses).post(centre::course_create),
        )
        .route(
            "/settings/courses/{id}",
            get(centre::course_form).post(centre::course_update),
        )
        .route(
            "/settings/rooms",
            get(centre::rooms).post(centre::room_create),
        )
        .route(
            "/settings/rooms/{id}",
            get(centre::room_form).post(centre::room_update),
        )
        .route("/settings/teachers", get(centre::teachers))
        .route(
            "/settings/teachers/new",
            get(centre::teacher_new).post(centre::teacher_create),
        )
        .route(
            "/settings/teachers/{id}",
            get(centre::teacher_form).post(centre::teacher_update),
        )
        .route(
            "/settings/users",
            get(centre::users).post(centre::user_create),
        )
        .route("/settings/users/{id}/active", post(centre::user_set_active))
        .route("/settings/teachers/{id}/login", post(logins::teacher_make))
        .route(
            "/settings/teachers/{id}/new-password",
            post(logins::teacher_new_password),
        )
        .route("/settings/teachers/{id}/slip", get(logins::teacher_slip))
        .route(
            "/settings/teachers/{id}/groups",
            post(centre::teacher_give_group),
        )
        .route("/students/logins", post(logins::students_make_all))
        .route("/students/{id}/login", post(logins::student_make))
        .route(
            "/students/{id}/new-password",
            post(logins::student_new_password),
        )
        .route(
            "/students/{id}/login-active",
            post(logins::student_set_active),
        )
        .route("/students/{id}/slip", get(logins::student_slip))
        .route("/groups/{id}/slips", get(logins::group_slips))
        .route("/groups/{id}/logins", post(logins::group_make))
        .route("/me", get(me::home))
        .route(
            "/settings/users/{id}/password",
            post(centre::user_set_password),
        )
        .route("/groups", get(groups::list))
        .route("/groups/new", get(groups::new_form).post(groups::create))
        .route("/groups/{id}", get(groups::show))
        .route(
            "/groups/{id}/edit",
            get(groups::edit_form).post(groups::update),
        )
        .route("/groups/{id}/enrol", post(groups::enrol))
        .route("/timetable", get(groups::timetable))
        .route("/students", get(students::list))
        .route(
            "/students/new",
            get(students::new_form).post(students::create),
        )
        .route("/students/{id}", get(students::show))
        .route(
            "/students/{id}/edit",
            get(students::edit_form).post(students::update),
        )
        .route("/students/{id}/archive", post(students::archive))
        .route("/students/{id}/restore", post(students::restore))
        .route("/students/{id}/enrol", post(students::enrol))
        .route("/enrollments/{id}/leave", post(students::leave))
        .route("/enrollments/{id}/move", post(students::move_group))
        .route("/enrollments/{id}/discount", post(students::set_discount))
        .route("/account", get(settings::account))
        .route("/account/password", post(settings::change_password))
        .route("/t", get(attendance::teacher_home))
        .route("/t/groups", get(attendance::teacher_groups))
        .route("/t/pay/{id}", post(attendance::teacher_pay))
        .route("/attendance", get(attendance::day))
        .route(
            "/attendance/{group_id}/{date}",
            get(attendance::lesson).post(attendance::save),
        )
        .route(
            "/attendance/{group_id}/{date}/cancel",
            post(attendance::cancel),
        )
        .route(
            "/attendance/{group_id}/{date}/restore",
            post(attendance::restore),
        )
        .route("/groups/{id}/extra", post(attendance::add_extra))
        .route("/groups/{id}/attendance", get(attendance::month))
        .route(
            "/settings/days-off",
            get(centre::days_off).post(centre::day_off_add),
        )
        .route(
            "/settings/days-off/{day}/delete",
            post(centre::day_off_remove),
        )
        .route("/money", get(money::cash))
        .route("/money/debtors", get(money::debtors))
        .route("/students/{id}/pay", get(money::pay_form).post(money::pay))
        .route("/students/{id}/refund", post(money::refund))
        .route("/payments/{id}/receipt", get(money::receipt))
        .route("/payments/{id}/cancel", post(money::cancel))
        .route("/enrollments/{id}/adjust", post(money::adjust))
        .route("/reports", get(reports::income))
        .route("/reports/attendance", get(reports::attendance))
        .route("/reports/students", get(reports::students))
        .route("/reports/pay", get(reports::pay))
        .route("/reports/export.xlsx", get(reports::export))
        .route("/export/students.xlsx", get(excel::students))
        .route("/export/debtors.xlsx", get(excel::debtors))
        .route("/export/payments.xlsx", get(excel::payments))
        .route(
            "/students/import",
            get(import::form)
                .post(import::upload)
                .layer(DefaultBodyLimit::max(import::MAX_FILE_BYTES)),
        )
        .route("/students/import/template.xlsx", get(import::template))
        .route("/students/import/confirm", post(import::confirm))
        .route("/settings/program", get(program::show))
        .route("/settings/program/check", post(program::check))
        .route("/settings/program/update", post(program::install))
        .route("/settings/backups/now", post(program::backup_now))
        .route("/settings/backups/file/{name}", get(program::download))
        .route(
            "/settings/backups/upload",
            post(program::upload).layer(DefaultBodyLimit::max(program::MAX_UPLOAD_BYTES)),
        )
        .route("/settings/backups/restore", post(program::restore))
        .route(
            "/settings/telegram",
            get(telegram::show).post(telegram::save),
        )
        .route("/settings/telegram/test", post(telegram::test))
        .route(
            "/students/{id}/telegram/unlink",
            post(telegram::unlink_student),
        )
        .route("/health", get(health))
        .route("/static/{*path}", get(static_file))
        .fallback(not_found)
        .layer(from_fn(check_origin))
        .layer(from_fn(safety_headers))
        .with_state(state)
}

// ---------------------------------------------------------------------------------- Page

/// What the shared layout (`templates/layout.html`) needs on every page. Each page's template
/// struct has it as the field `p`, and templates write `{{ p.t("key") }}` for texts.
pub struct Page {
    pub lang: Lang,
    pub user: Option<CurrentUser>,
    pub centre: String,
    /// Label shown after sums, for example "so'm".
    pub currency: String,
    /// Today in the centre's time zone.
    pub today: Date,
    /// Which menu item to highlight.
    pub active: &'static str,
    /// This page's address, so the language switch can come back to it.
    pub path: String,
    /// The centre's own logo (`/images/logo?v=...`), when one was uploaded.
    pub logo: Option<String>,
}

/// The centre's logo address, if it has one.
async fn logo_url(state: &AppState) -> AppResult<Option<String>> {
    let versions = store::images::versions(&state.db).await?;
    Ok(store::images::url(&versions, "logo"))
}

pub struct LangOption {
    pub code: &'static str,
    pub name: &'static str,
    pub current: bool,
}

impl Page {
    /// A page for a logged-in user, in their language.
    pub async fn for_user(
        state: &AppState,
        user: &CurrentUser,
        active: &'static str,
        path: &str,
    ) -> AppResult<Page> {
        let settings = store::settings::get(&state.db).await?;
        let (centre, currency) = settings
            .map(|s| (s.centre_name, s.currency))
            .unwrap_or_default();
        Ok(Page {
            lang: user.language,
            user: Some(user.clone()),
            centre,
            currency,
            today: state.now().date(),
            active,
            path: path.to_owned(),
            logo: logo_url(state).await?,
        })
    }

    /// A page for someone not logged in (login, setup, 404): the language they picked in this
    /// browser, otherwise the centre's default.
    pub async fn public(state: &AppState, jar: &CookieJar, path: &str) -> AppResult<Page> {
        let settings = store::settings::get(&state.db).await?;
        let lang = cookie_lang(jar)
            .or(settings.as_ref().map(|s| s.language))
            .unwrap_or(Lang::Uz);
        let (centre, currency) = settings
            .map(|s| (s.centre_name, s.currency))
            .unwrap_or_default();
        Ok(Page {
            lang,
            user: None,
            centre,
            currency,
            today: state.now().date(),
            active: "",
            path: path.to_owned(),
            logo: logo_url(state).await?,
        })
    }

    pub fn t(&self, key: &str) -> &'static str {
        i18n::get(self.lang, key)
    }

    /// A text with one `{name}` placeholder filled in.
    pub fn t_with(&self, key: &str, name: &str, value: &str) -> String {
        i18n::format(self.lang, key, &[(name, value)])
    }

    /// `1 200 000 so'm`.
    /// Takes a number or a reference to one: askama passes fields by reference and method results
    /// by value.
    pub fn money(&self, amount: impl Borrow<i64>) -> String {
        format!("{}\u{a0}{}", format::money(*amount.borrow()), self.currency)
    }

    /// A sum without the currency, for form fields.
    pub fn amount(&self, amount: impl Borrow<i64>) -> String {
        format::money(*amount.borrow())
    }

    /// `15.12.2026`.
    pub fn date(&self, date: &Date) -> String {
        format::date(*date)
    }

    /// Optional dates: empty when there is none.
    pub fn date_or_empty(&self, date: &Option<Date>) -> String {
        date.map(format::date).unwrap_or_default()
    }

    /// `2026-12-15`, for `<input type="date">`.
    pub fn iso(&self, date: &Date) -> String {
        format::iso_date(*date)
    }

    pub fn iso_or_empty(&self, date: &Option<Date>) -> String {
        date.map(format::iso_date).unwrap_or_default()
    }

    /// The weekday's full name, for example `Dushanba`.
    pub fn weekday(&self, date: &Date) -> &'static str {
        self.t(&format!("day.long.{}", date.weekday().number_from_monday()))
    }

    /// The weekday's short name, for example `Du`.
    pub fn weekday_short(&self, date: &Date) -> &'static str {
        self.t(&format!(
            "day.short.{}",
            date.weekday().number_from_monday()
        ))
    }

    /// `2026-12`, the month a date is in.
    pub fn month_of(&self, date: &Date) -> String {
        format::iso_month(*date)
    }

    /// `09:00-10:30` from the start (minutes after midnight) and the length.
    pub fn time_range(&self, start_minute: &i64, length_minutes: &i64) -> String {
        format!(
            "{}\u{2013}{}",
            format::hhmm(*start_minute),
            format::hhmm(start_minute + length_minutes)
        )
    }

    /// The short names of a group's weekdays, for example `Du, Ch, Ju`.
    pub fn days(&self, weekday_bits: &i64) -> String {
        let Some(weekdays) = Weekdays::from_bits(*weekday_bits) else {
            return String::new();
        };
        let names: Vec<&str> = weekdays
            .days()
            .into_iter()
            .map(|day| self.t(&format!("day.short.{day}")))
            .collect();
        names.join(", ")
    }

    pub fn version(&self) -> &'static str {
        env!("CARGO_PKG_VERSION")
    }

    pub fn lang_options(&self) -> Vec<LangOption> {
        Lang::ALL
            .iter()
            .map(|&lang| LangOption {
                code: lang.code(),
                name: lang.name(),
                current: lang == self.lang,
            })
            .collect()
    }

    fn role(&self) -> Option<Role> {
        self.user.as_ref().map(|u| u.role)
    }

    pub fn is_owner(&self) -> bool {
        self.role() == Some(Role::Owner)
    }

    pub fn is_staff(&self) -> bool {
        matches!(self.role(), Some(Role::Owner | Role::Reception))
    }

    pub fn is_teacher(&self) -> bool {
        self.role() == Some(Role::Teacher)
    }

    /// The centre's logo, or the program's icon when none was uploaded.
    pub fn logo_src(&self) -> String {
        self.logo
            .clone()
            .unwrap_or_else(|| format!("/static/icon.svg?v={}", self.version()))
    }

    pub fn is_student(&self) -> bool {
        self.role() == Some(Role::Student)
    }

    pub fn user_name(&self) -> &str {
        self.user
            .as_ref()
            .map(|u| u.full_name.as_str())
            .unwrap_or("")
    }

    pub fn role_label(&self) -> &'static str {
        self.role().map(|r| self.t(r.label_key())).unwrap_or("")
    }
}

/// Renders a template into an HTML response.
pub fn render(template: impl Template) -> AppResult<Response> {
    Ok(Html(template.render()?).into_response())
}

/// `?ok=<key>` or `?err=<key>` after a redirect: a short message about what just happened.
/// Only `notice.*` keys are shown, so a link cannot put arbitrary text on the page.
#[derive(Deserialize, Default)]
pub struct NoticeQuery {
    #[serde(default)]
    ok: Option<String>,
    #[serde(default)]
    err: Option<String>,
}

pub struct Notice {
    pub text: &'static str,
    pub is_error: bool,
}

impl NoticeQuery {
    pub fn notice(&self, lang: Lang) -> Option<Notice> {
        let (key, is_error) = match (&self.ok, &self.err) {
            (_, Some(key)) => (key, true),
            (Some(key), None) => (key, false),
            (None, None) => return None,
        };
        (key.starts_with("notice.") && i18n::has(key)).then(|| Notice {
            text: i18n::get(lang, key),
            is_error,
        })
    }
}

/// A redirect to `path` that shows the `notice.<key>` message there.
pub fn redirect_ok(path: &str, key: &str) -> Response {
    Redirect::to(&with_notice(path, "ok", key)).into_response()
}

pub fn redirect_err(path: &str, key: &str) -> Response {
    Redirect::to(&with_notice(path, "err", key)).into_response()
}

/// `path` with `ok=notice.<key>` (or `err=`) added to its query, which it may already have.
fn with_notice(path: &str, kind: &str, key: &str) -> String {
    let separator = if path.contains('?') { '&' } else { '?' };
    format!("{path}{separator}{kind}=notice.{key}")
}

/// A QR code of `text` as an `<svg>` element (empty if it cannot be made).
pub fn qr_svg(text: &str) -> String {
    let Ok(code) = qrcode::QrCode::new(text.as_bytes()) else {
        return String::new();
    };
    let image = code
        .render::<qrcode::render::svg::Color>()
        .min_dimensions(200, 200)
        .build();
    // Keep only the <svg> element (the library starts with an XML declaration).
    image
        .find("<svg")
        .map(|start| image[start..].to_owned())
        .unwrap_or_default()
}

/// Checkboxes send their field only when ticked.
pub fn ticked(value: &Option<String>) -> bool {
    value.is_some()
}

/// The other way round: how a ticked box is put back into a form.
pub fn checked(on: bool) -> Option<String> {
    on.then(|| "on".to_owned())
}

// ---------------------------------------------------------------------------------- language

const LANG_COOKIE: &str = "lang";

fn cookie_lang(jar: &CookieJar) -> Option<Lang> {
    jar.get(LANG_COOKIE)
        .and_then(|c| Lang::from_code(c.value()))
}

fn lang_cookie(lang: Lang) -> Cookie<'static> {
    Cookie::build((LANG_COOKIE, lang.code()))
        .path("/")
        .same_site(SameSite::Strict)
        .max_age(time::Duration::days(365))
        .build()
}

/// The user behind this browser's session, if there is one. For pages that work both ways.
async fn optional_user(state: &AppState, jar: &CookieJar) -> AppResult<Option<CurrentUser>> {
    let Some(cookie) = jar.get(auth::SESSION_COOKIE) else {
        return Ok(None);
    };
    let hash = auth::hash_token(cookie.value());
    Ok(store::users::by_session(&state.db, &hash, state.now_unix()).await?)
}

#[derive(Deserialize)]
struct LangForm {
    lang: String,
    #[serde(default)]
    back: String,
}

/// The UZ / RU / EN buttons: remembered in this browser, and for a logged-in user also saved
/// with the user, so their phone and the reception PC agree.
async fn switch_language(
    State(state): State<AppState>,
    jar: CookieJar,
    Form(form): Form<LangForm>,
) -> AppResult<Response> {
    let back = safe_back_path(&form.back);
    let Some(lang) = Lang::from_code(&form.lang) else {
        return Ok(Redirect::to(back).into_response());
    };
    if let Some(user) = optional_user(&state, &jar).await? {
        store::users::set_language(&state.db, user.id, lang).await?;
    }
    Ok((jar.add(lang_cookie(lang)), Redirect::to(back)).into_response())
}

/// Only paths inside this app: never `//evil.example` or a full address.
pub fn safe_back_path(back: &str) -> &str {
    if back.starts_with('/') && !back.starts_with("//") && !back.contains('\\') {
        back
    } else {
        "/"
    }
}

// ---------------------------------------------------------------------------------- 403 / 404

#[derive(Template)]
#[template(path = "forbidden.html")]
struct ForbiddenPage {
    p: Page,
}

/// The page shown when a logged-in user opens something their role may not see.
pub async fn forbidden(state: &AppState, user: &CurrentUser) -> Response {
    let page = match Page::for_user(state, user, "", "/").await {
        Ok(page) => page,
        Err(err) => return err.into_response(),
    };
    match render(ForbiddenPage { p: page }) {
        Ok(html) => (StatusCode::FORBIDDEN, html).into_response(),
        Err(err) => err.into_response(),
    }
}

#[derive(Template)]
#[template(path = "not_found.html")]
struct NotFoundPage {
    p: Page,
}

/// The 404 page for a logged-in user, for example a student id that does not exist.
pub async fn not_found_page(state: &AppState, user: &CurrentUser) -> AppResult<Response> {
    let p = Page::for_user(state, user, "", "/").await?;
    Ok((StatusCode::NOT_FOUND, render(NotFoundPage { p })?).into_response())
}

/// One option of a `<select>`.
pub struct Choice {
    pub value: String,
    pub label: String,
    pub selected: bool,
}

impl Choice {
    pub fn new(value: impl ToString, label: impl Into<String>, selected: bool) -> Choice {
        Choice {
            value: value.to_string(),
            label: label.into(),
            selected,
        }
    }
}

async fn not_found(State(state): State<AppState>, jar: CookieJar) -> AppResult<Response> {
    let p = match optional_user(&state, &jar).await? {
        Some(user) => Page::for_user(&state, &user, "", "/").await?,
        None => Page::public(&state, &jar, "/").await?,
    };
    Ok((StatusCode::NOT_FOUND, render(NotFoundPage { p })?).into_response())
}

/// Lets a second start of the program (and monitoring) see that Markaz answers on this port.
async fn health() -> &'static str {
    concat!("markaz ", env!("CARGO_PKG_VERSION"))
}

// ---------------------------------------------------------------------------------- static files

#[derive(RustEmbed)]
#[folder = "static/"]
struct Assets;

async fn static_file(Path(path): Path<String>) -> Response {
    match Assets::get(&path) {
        Some(file) => (
            [
                (header::CONTENT_TYPE, file.metadata.mimetype().to_owned()),
                // Pages link to `?v=<version>`, so a new version always loads fresh files.
                (header::CACHE_CONTROL, "public, max-age=86400".to_owned()),
            ],
            file.data,
        )
            .into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

// ---------------------------------------------------------------------------------- safety

/// Refuses a form sent from another website (cross-site request forgery). Browsers send
/// `Origin` (or at least `Referer`) with every POST; it must name this same host.
async fn check_origin(request: Request, next: Next) -> Response {
    if request.method() != Method::GET && request.method() != Method::HEAD {
        let headers = request.headers();
        let source = header_text(headers, header::ORIGIN).or(header_text(headers, header::REFERER));
        if let Some(source) = source {
            let host = header_text(headers, header::HOST);
            if host.is_none() || host_of(source) != host {
                tracing::warn!("refused a {} from {source:?}", request.method());
                return StatusCode::FORBIDDEN.into_response();
            }
        }
    }
    next.run(request).await
}

fn header_text(headers: &HeaderMap, name: header::HeaderName) -> Option<&str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

/// `http://192.168.1.10:8090/login` -> `192.168.1.10:8090`. `None` for anything else
/// (including the `null` origin of sandboxed pages).
fn host_of(url: &str) -> Option<&str> {
    let rest = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))?;
    let host = rest.split('/').next().unwrap_or("");
    if host.is_empty() { None } else { Some(host) }
}

/// Headers that make the browser stricter: no framing, no scripts from elsewhere, and pages are
/// not kept in the cache (so Back after logging out shows nothing).
async fn safety_headers(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'self'; img-src 'self' data:; form-action 'self'; frame-ancestors 'none'; base-uri 'none'",
        ),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("same-origin"),
    );
    let is_html = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("text/html"));
    if is_html {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    response
}

// ---------------------------------------------------------------------------------- form checks

/// Trimmed text of 1..=max characters, or `None`.
pub fn required_text(value: &str, max: usize) -> Option<String> {
    let value = value.trim();
    let len = value.chars().count();
    (len >= 1 && len <= max).then(|| value.to_owned())
}

/// Login names: 3..=32 letters, digits, `.`, `_` or `-`.
pub fn valid_login(value: &str) -> bool {
    let len = value.chars().count();
    (3..=32).contains(&len)
        && value
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// Error text for a new password, or `None` when it is fine.
pub fn password_problem(lang: Lang, password: &str, repeated: &str) -> Option<String> {
    if password.chars().count() < auth::MIN_PASSWORD_LEN {
        let min = auth::MIN_PASSWORD_LEN.to_string();
        return Some(i18n::format(lang, "password.too_short", &[("min", &min)]));
    }
    if password.len() > 200 {
        return Some(i18n::get(lang, "password.too_long").to_owned());
    }
    if password != repeated {
        return Some(i18n::get(lang, "password.mismatch").to_owned());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_of_reads_the_host_and_port() {
        assert_eq!(
            host_of("http://192.168.1.10:8090/login"),
            Some("192.168.1.10:8090")
        );
        assert_eq!(host_of("http://localhost:8090"), Some("localhost:8090"));
        assert_eq!(host_of("https://evil.example/x"), Some("evil.example"));
        assert_eq!(host_of("null"), None);
        assert_eq!(host_of("http://"), None);
    }

    #[test]
    fn notices_are_added_to_any_address() {
        assert_eq!(
            with_notice("/money", "ok", "saved"),
            "/money?ok=notice.saved"
        );
        assert_eq!(
            with_notice("/money?date=2026-12-15", "err", "x"),
            "/money?date=2026-12-15&err=notice.x"
        );
    }

    #[test]
    fn back_path_stays_inside_the_app() {
        assert_eq!(safe_back_path("/settings"), "/settings");
        assert_eq!(safe_back_path("//evil.example"), "/");
        assert_eq!(safe_back_path("https://evil.example"), "/");
        assert_eq!(safe_back_path("/\\evil.example"), "/");
        assert_eq!(safe_back_path(""), "/");
    }

    #[test]
    fn login_names() {
        assert!(valid_login("ali.karimov"));
        assert!(valid_login("Алишер"));
        assert!(!valid_login("al"));
        assert!(!valid_login("ali karimov"));
        assert!(!valid_login("ali@x"));
    }

    #[test]
    fn required_text_trims_and_limits() {
        assert_eq!(required_text("  Ziyo  ", 10), Some("Ziyo".to_owned()));
        assert_eq!(required_text("   ", 10), None);
        assert_eq!(required_text("abcdef", 5), None);
    }
}
