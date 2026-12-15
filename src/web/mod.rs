//! The web pages: the router, what every page shows (`Page`), and things shared by all
//! handlers (static files, the 403/404 pages, the language switch, safety headers).

mod dashboard;
mod login;
mod settings;
mod teacher;

#[cfg(test)]
mod http_tests;

use askama::Template;
use axum::Router;
use axum::extract::{Form, Path, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::{Next, from_fn};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use rust_embed::RustEmbed;
use serde::Deserialize;

use crate::auth::{self, CurrentUser, Role};
use crate::error::AppResult;
use crate::i18n::{self, Lang};
use crate::state::AppState;
use crate::store;

pub fn app(state: AppState) -> Router {
    Router::new()
        .route("/", get(dashboard::show))
        .route("/setup", get(login::setup_form).post(login::setup_submit))
        .route("/login", get(login::login_form).post(login::login_submit))
        .route("/logout", post(login::logout))
        .route("/lang", post(switch_language))
        .route("/settings", get(settings::show).post(settings::save))
        .route("/account", get(settings::account))
        .route("/account/password", post(settings::change_password))
        .route("/t", get(teacher::home))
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
    /// Which menu item to highlight.
    pub active: &'static str,
    /// This page's address, so the language switch can come back to it.
    pub path: String,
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
        let centre = store::settings::get(&state.db)
            .await?
            .map(|s| s.centre_name)
            .unwrap_or_default();
        Ok(Page {
            lang: user.language,
            user: Some(user.clone()),
            centre,
            active,
            path: path.to_owned(),
        })
    }

    /// A page for someone not logged in (login, setup, 404): the language they picked in this
    /// browser, otherwise the centre's default.
    pub async fn public(state: &AppState, jar: &CookieJar, path: &str) -> AppResult<Page> {
        let settings = store::settings::get(&state.db).await?;
        let lang = cookie_lang(jar)
            .or(settings.as_ref().map(|s| s.language))
            .unwrap_or(Lang::Uz);
        Ok(Page {
            lang,
            user: None,
            centre: settings.map(|s| s.centre_name).unwrap_or_default(),
            active: "",
            path: path.to_owned(),
        })
    }

    pub fn t(&self, key: &str) -> &'static str {
        i18n::get(self.lang, key)
    }

    /// A text with one `{name}` placeholder filled in.
    pub fn t_with(&self, key: &str, name: &str, value: &str) -> String {
        i18n::format(self.lang, key, &[(name, value)])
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
fn safe_back_path(back: &str) -> &str {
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

async fn not_found(State(state): State<AppState>, jar: CookieJar) -> AppResult<Response> {
    let p = match optional_user(&state, &jar).await? {
        Some(user) => Page::for_user(&state, &user, "", "/").await?,
        None => Page::public(&state, &jar, "/").await?,
    };
    Ok((StatusCode::NOT_FOUND, render(NotFoundPage { p })?).into_response())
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
