//! Test helpers: the real app on a fresh in-memory database, and requests that look like a
//! browser's (with Host/Origin headers and the session cookie).

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use http_body_util::BodyExt;
use time::UtcOffset;
use tower::ServiceExt;

use crate::auth::{self, Role};
use crate::i18n::Lang;
use crate::state::AppState;
use crate::store;
use crate::store::users::NewUser;

pub const HOST: &str = "localhost:8090";
pub const ORIGIN: &str = "http://localhost:8090";
pub const OWNER_PASSWORD: &str = "owner-pass";

pub struct TestApp {
    pub state: AppState,
    router: Router,
    /// The data folder (backups...) lives as long as the test app.
    _data_dir: tempfile::TempDir,
}

pub struct TestResponse {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: String,
}

impl TestResponse {
    /// Where a redirect points.
    pub fn location(&self) -> &str {
        self.headers
            .get(header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
    }

    /// The new session cookie (`markaz_session=...`) this response sets, if any.
    pub fn session_cookie(&self) -> Option<String> {
        self.headers
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .find(|v| v.starts_with(auth::SESSION_COOKIE) && !v.starts_with("markaz_session=;"))
            .map(|v| v.split(';').next().unwrap().to_owned())
    }
}

impl TestApp {
    /// A fresh app with an empty database (the first-run setup has not been done).
    pub async fn new() -> TestApp {
        let db = crate::db::open_in_memory()
            .await
            .expect("in-memory database");
        let data_dir = tempfile::tempdir().expect("a temp folder");
        let mut state = AppState::new(
            db,
            UtcOffset::from_hms(5, 0, 0).unwrap(),
            8090,
            data_dir.path().to_owned(),
        );
        // Tests never restart the test program.
        state.can_restart = false;
        let router = crate::app(state.clone());
        TestApp {
            state,
            router,
            _data_dir: data_dir,
        }
    }

    /// A fresh app after the setup: centre "Ziyo", owner "owner" (English). Returns the owner's cookie.
    pub async fn with_owner() -> (TestApp, String) {
        let app = TestApp::new().await;
        let response = app
            .post(
                "/setup",
                &[
                    ("centre_name", "Ziyo"),
                    ("full_name", "Owner Person"),
                    ("login", "owner"),
                    ("password", OWNER_PASSWORD),
                    ("password2", OWNER_PASSWORD),
                    ("language", "en"),
                ],
                None,
            )
            .await;
        let cookie = response.session_cookie().expect("setup logs the owner in");
        (app, cookie)
    }

    /// Adds a user straight into the database (the users page comes in phase 2).
    pub async fn add_user(&self, login: &str, password: &str, role: Role) -> i64 {
        let hash = auth::hash_password(password).unwrap();
        let user = NewUser {
            full_name: login,
            login,
            password_hash: &hash,
            role,
            language: Lang::En,
            teacher_id: None,
            student_id: None,
            starter_password: None,
        };
        store::users::create(&self.state.db, &user, self.state.now_unix())
            .await
            .unwrap()
    }

    /// Logs in through the form and returns the session cookie.
    pub async fn login(&self, login: &str, password: &str) -> String {
        let response = self
            .post("/login", &[("login", login), ("password", password)], None)
            .await;
        response
            .session_cookie()
            .unwrap_or_else(|| panic!("login {login:?} failed: {}", response.body))
    }

    pub async fn get(&self, path: &str, cookie: Option<&str>) -> TestResponse {
        let mut request = Request::get(path).header(header::HOST, HOST);
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        self.send(request.body(Body::empty()).unwrap()).await
    }

    /// A form POST from this app's own page (same Origin).
    pub async fn post(
        &self,
        path: &str,
        form: &[(&str, &str)],
        cookie: Option<&str>,
    ) -> TestResponse {
        self.post_from(path, form, cookie, ORIGIN).await
    }

    pub async fn post_from(
        &self,
        path: &str,
        form: &[(&str, &str)],
        cookie: Option<&str>,
        origin: &str,
    ) -> TestResponse {
        let body = serde_urlencoded::to_string(form).unwrap();
        let mut request = Request::post(path)
            .header(header::HOST, HOST)
            .header(header::ORIGIN, origin)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        self.send(request.body(Body::from(body)).unwrap()).await
    }

    /// Uploads one file as the form field `field` (multipart/form-data, as a browser does).
    pub async fn post_file(
        &self,
        path: &str,
        field: &str,
        bytes: &[u8],
        cookie: Option<&str>,
    ) -> TestResponse {
        let boundary = "markaz-test-boundary";
        let mut body = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"upload.xlsx\"\r\nContent-Type: application/octet-stream\r\n\r\n"
        )
        .into_bytes();
        body.extend_from_slice(bytes);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let mut request = Request::post(path)
            .header(header::HOST, HOST)
            .header(header::ORIGIN, ORIGIN)
            .header(
                header::CONTENT_TYPE,
                format!("multipart/form-data; boundary={boundary}"),
            );
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        self.send(request.body(Body::from(body)).unwrap()).await
    }

    /// Like `get`, but returns the raw bytes (for downloads).
    pub async fn get_bytes(&self, path: &str, cookie: &str) -> (StatusCode, HeaderMap, Vec<u8>) {
        let request = Request::get(path)
            .header(header::HOST, HOST)
            .header(header::COOKIE, cookie)
            .body(Body::empty())
            .unwrap();
        let response = self.router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (status, headers, bytes.to_vec())
    }

    async fn send(&self, request: Request<Body>) -> TestResponse {
        let response = self.router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        TestResponse {
            status,
            headers,
            body: String::from_utf8_lossy(&bytes).into_owned(),
        }
    }
}
