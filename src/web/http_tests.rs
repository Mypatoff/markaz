//! Tests of the pages through real HTTP requests (no browser): setup, login, roles, safety.

use axum::http::StatusCode;

use crate::auth::Role;
use crate::store;
use crate::testing::{OWNER_PASSWORD, TestApp};

#[tokio::test]
async fn a_fresh_app_sends_everyone_to_setup() {
    let app = TestApp::new().await;
    let home = app.get("/dashboard", None).await;
    assert_eq!(home.status, StatusCode::SEE_OTHER);
    assert_eq!(home.location(), "/login");
    let login = app.get("/login", None).await;
    assert_eq!(login.location(), "/setup");
    let setup = app.get("/setup", None).await;
    assert_eq!(setup.status, StatusCode::OK);
    assert!(setup.body.contains("name=\"centre_name\""));
}

#[tokio::test]
async fn setup_creates_the_owner_and_logs_them_in() {
    let (app, cookie) = TestApp::with_owner().await;
    let home = app.get("/dashboard", Some(&cookie)).await;
    assert_eq!(home.status, StatusCode::OK);
    assert!(home.body.contains("Welcome, Owner Person"), "{}", home.body);
    assert!(home.body.contains("Ziyo"));
    let settings = store::settings::get(&app.state.db).await.unwrap().unwrap();
    assert_eq!(settings.centre_name, "Ziyo");
    let audit: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM audit_log WHERE action = 'setup'")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(audit, 1);
}

#[tokio::test]
async fn setup_rejects_bad_input_and_keeps_what_was_typed() {
    let app = TestApp::new().await;
    let response = app
        .post(
            "/setup",
            &[
                ("centre_name", "Ziyo"),
                ("full_name", "Owner"),
                ("login", "a b"),
                ("password", "secret1"),
                ("password2", "secret2"),
                ("language", "en"),
            ],
            // The page speaks the browser's language (Uzbek until one is picked).
            Some("lang=en"),
        )
        .await;
    assert_eq!(response.status, StatusCode::OK);
    assert!(
        response
            .body
            .contains("The two passwords are not the same.")
    );
    assert!(response.body.contains("The login must be"));
    assert!(response.body.contains("value=\"Ziyo\""));
    assert!(
        !response.body.contains("secret1"),
        "passwords are never sent back"
    );
    assert_eq!(store::users::count(&app.state.db).await.unwrap(), 0);
}

#[tokio::test]
async fn setup_is_closed_once_an_owner_exists() {
    let (app, _) = TestApp::with_owner().await;
    let again = app
        .post(
            "/setup",
            &[
                ("centre_name", "Other"),
                ("full_name", "Intruder"),
                ("login", "intruder"),
                ("password", "secret1"),
                ("password2", "secret1"),
                ("language", "en"),
            ],
            None,
        )
        .await;
    assert_eq!(again.location(), "/login");
    assert!(again.session_cookie().is_none());
    assert_eq!(store::users::count(&app.state.db).await.unwrap(), 1);
    assert_eq!(app.get("/setup", None).await.location(), "/login");
}

#[tokio::test]
async fn login_works_ignores_case_and_rejects_wrong_passwords() {
    let (app, _) = TestApp::with_owner().await;
    let wrong = app
        .post("/login", &[("login", "owner"), ("password", "nope")], None)
        .await;
    assert!(wrong.body.contains("Wrong login or password."));
    assert!(wrong.session_cookie().is_none());
    let unknown = app
        .post("/login", &[("login", "nobody"), ("password", "nope")], None)
        .await;
    assert!(unknown.body.contains("Wrong login or password."));

    let cookie = app.login("OWNER", OWNER_PASSWORD).await;
    assert_eq!(
        app.get("/dashboard", Some(&cookie)).await.status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn five_wrong_passwords_lock_the_login() {
    let (app, _) = TestApp::with_owner().await;
    for _ in 0..5 {
        app.post("/login", &[("login", "owner"), ("password", "nope")], None)
            .await;
    }
    let locked = app
        .post(
            "/login",
            &[("login", "owner"), ("password", OWNER_PASSWORD)],
            None,
        )
        .await;
    assert!(
        locked.body.contains("Too many wrong passwords"),
        "{}",
        locked.body
    );
    assert!(locked.session_cookie().is_none());
}

#[tokio::test]
async fn a_disabled_user_cannot_log_in() {
    let (app, _) = TestApp::with_owner().await;
    let id = app.add_user("gone", "secret1", Role::Reception).await;
    sqlx::query("UPDATE users SET active = 0 WHERE id = ?")
        .bind(id)
        .execute(&app.state.db)
        .await
        .unwrap();
    let response = app
        .post(
            "/login",
            &[("login", "gone"), ("password", "secret1")],
            None,
        )
        .await;
    assert!(response.session_cookie().is_none());
}

#[tokio::test]
async fn each_role_lands_on_its_own_start_page() {
    let (app, owner) = TestApp::with_owner().await;
    app.add_user("teacher1", "secret1", Role::Teacher).await;
    app.add_user("desk", "secret1", Role::Reception).await;

    let response = app
        .post(
            "/login",
            &[("login", "teacher1"), ("password", "secret1")],
            None,
        )
        .await;
    assert_eq!(response.location(), "/t");
    let teacher = response.session_cookie().unwrap();
    let reception = app.login("desk", "secret1").await;

    // Teachers are sent from the desk start page to their phone page.
    assert_eq!(app.get("/dashboard", Some(&teacher)).await.location(), "/t");
    assert_eq!(app.get("/t", Some(&teacher)).await.status, StatusCode::OK);
    assert_eq!(
        app.get("/dashboard", Some(&reception)).await.status,
        StatusCode::OK
    );

    // Settings: owner only.
    assert_eq!(
        app.get("/settings", Some(&owner)).await.status,
        StatusCode::OK
    );
    assert_eq!(
        app.get("/settings", Some(&reception)).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        app.get("/settings", Some(&teacher)).await.status,
        StatusCode::FORBIDDEN
    );
    let sneaky = app
        .post(
            "/settings",
            &[
                ("centre_name", "Hacked"),
                ("language", "en"),
                ("currency", "x"),
            ],
            Some(&reception),
        )
        .await;
    assert_eq!(sneaky.status, StatusCode::FORBIDDEN);
    let settings = store::settings::get(&app.state.db).await.unwrap().unwrap();
    assert_eq!(settings.centre_name, "Ziyo");

    // Teacher pages: teachers only.
    assert_eq!(
        app.get("/t", Some(&owner)).await.status,
        StatusCode::FORBIDDEN
    );
    // Everyone has their own account page.
    for cookie in [&owner, &reception, &teacher] {
        assert_eq!(
            app.get("/account", Some(cookie)).await.status,
            StatusCode::OK
        );
    }
}

#[tokio::test]
async fn logging_out_ends_the_session() {
    let (app, cookie) = TestApp::with_owner().await;
    let response = app.post("/logout", &[], Some(&cookie)).await;
    assert_eq!(response.location(), "/login");
    assert_eq!(
        app.get("/dashboard", Some(&cookie)).await.location(),
        "/login"
    );
}

#[tokio::test]
async fn a_made_up_or_expired_cookie_does_not_work() {
    let (app, cookie) = TestApp::with_owner().await;
    let fake = "markaz_session=0000";
    assert_eq!(app.get("/dashboard", Some(fake)).await.location(), "/login");
    sqlx::query("UPDATE sessions SET expires_at = 0")
        .execute(&app.state.db)
        .await
        .unwrap();
    assert_eq!(
        app.get("/dashboard", Some(&cookie)).await.location(),
        "/login"
    );
}

#[tokio::test]
async fn forms_sent_from_another_site_are_refused() {
    let (app, cookie) = TestApp::with_owner().await;
    let response = app
        .post_from("/logout", &[], Some(&cookie), "http://evil.example")
        .await;
    assert_eq!(response.status, StatusCode::FORBIDDEN);
    // Still logged in.
    assert_eq!(
        app.get("/dashboard", Some(&cookie)).await.status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn the_language_switch_is_saved_with_the_user() {
    let (app, cookie) = TestApp::with_owner().await;
    let response = app
        .post(
            "/lang",
            &[("lang", "ru"), ("back", "/account")],
            Some(&cookie),
        )
        .await;
    assert_eq!(response.location(), "/account");
    // The cookie alone is not sent here: the saved user language must be enough.
    let home = app.get("/dashboard", Some(&cookie)).await;
    assert!(home.body.contains("Главная"), "{}", home.body);
    assert!(home.body.contains("lang=\"ru\""));
}

#[tokio::test]
async fn the_language_picked_before_login_is_kept() {
    let (app, _) = TestApp::with_owner().await;
    let response = app
        .post(
            "/login",
            &[("login", "owner"), ("password", OWNER_PASSWORD)],
            Some("lang=uz"),
        )
        .await;
    let cookie = response.session_cookie().unwrap();
    let home = app.get("/dashboard", Some(&cookie)).await;
    assert!(home.body.contains("Bosh sahifa"), "{}", home.body);
}

#[tokio::test]
async fn the_owner_can_change_the_settings() {
    let (app, cookie) = TestApp::with_owner().await;
    let bad = app
        .post(
            "/settings",
            &[
                ("centre_name", " "),
                ("language", "en"),
                ("currency", "so'm"),
                ("rounding_step", "1000"),
            ],
            Some(&cookie),
        )
        .await;
    assert!(
        bad.body.contains("Enter the centre&#39;s name")
            || bad.body.contains("Enter the centre&#x27;s name"),
        "{}",
        bad.body
    );

    let saved = app
        .post(
            "/settings",
            &[
                ("centre_name", "Ziyo Plus"),
                ("language", "ru"),
                ("currency", "UZS"),
                ("rounding_step", "1000"),
            ],
            Some(&cookie),
        )
        .await;
    assert_eq!(saved.location(), "/settings?saved=1");
    let settings = store::settings::get(&app.state.db).await.unwrap().unwrap();
    assert_eq!(settings.centre_name, "Ziyo Plus");
    assert_eq!(settings.currency, "UZS");
    let page = app.get("/settings?saved=1", Some(&cookie)).await;
    assert!(page.body.contains("Saved."));
    assert!(page.body.contains("Ziyo Plus"));
}

#[tokio::test]
async fn changing_the_password_logs_out_other_devices() {
    let (app, desk) = TestApp::with_owner().await;
    let phone = app.login("owner", OWNER_PASSWORD).await;

    let wrong = app
        .post(
            "/account/password",
            &[
                ("current", "nope"),
                ("password", "newpass1"),
                ("password2", "newpass1"),
            ],
            Some(&desk),
        )
        .await;
    assert!(wrong.body.contains("The current password is wrong."));

    let ok = app
        .post(
            "/account/password",
            &[
                ("current", OWNER_PASSWORD),
                ("password", "newpass1"),
                ("password2", "newpass1"),
            ],
            Some(&desk),
        )
        .await;
    assert_eq!(ok.location(), "/account?saved=1");
    assert_eq!(
        app.get("/dashboard", Some(&desk)).await.status,
        StatusCode::OK
    );
    assert_eq!(
        app.get("/dashboard", Some(&phone)).await.location(),
        "/login"
    );
    app.login("owner", "newpass1").await;
}

#[tokio::test]
async fn unknown_pages_and_static_files() {
    let (app, cookie) = TestApp::with_owner().await;
    let missing = app.get("/no-such-page", Some(&cookie)).await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert!(missing.body.contains("Page not found"));

    let css = app.get("/static/style.css", None).await;
    assert_eq!(css.status, StatusCode::OK);
    assert!(
        css.headers["content-type"]
            .to_str()
            .unwrap()
            .starts_with("text/css")
    );
    assert_eq!(
        app.get("/static/nope.css", None).await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn pages_carry_the_safety_headers() {
    let app = TestApp::new().await;
    let page = app.get("/setup", None).await;
    assert!(
        page.headers["content-security-policy"]
            .to_str()
            .unwrap()
            .contains("frame-ancestors 'none'")
    );
    assert_eq!(page.headers["cache-control"], "no-store");
    assert_eq!(page.headers["x-content-type-options"], "nosniff");
}

#[tokio::test]
async fn a_new_centre_gets_a_getting_started_list_until_it_is_set_up() {
    let (app, owner) = TestApp::with_owner().await;
    let page = app.get("/dashboard", Some(&owner)).await;
    assert!(page.body.contains("Getting started"));
    assert!(page.body.contains("0 / 9"));

    // A course and a room tick the first step.
    sqlx::query("INSERT INTO courses (name, default_price) VALUES ('English', 400000)")
        .execute(&app.state.db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO rooms (name) VALUES ('Room 1')")
        .execute(&app.state.db)
        .await
        .unwrap();
    let page = app.get("/dashboard", Some(&owner)).await;
    assert!(page.body.contains("1 / 9"));
    assert!(page.body.contains("<li class=\"done\">"));

    // Reception never sees it; the owner can hide it.
    app.add_user("desk", "secret1", Role::Reception).await;
    let desk = app.login("desk", "secret1").await;
    assert!(
        !app.get("/dashboard", Some(&desk))
            .await
            .body
            .contains("Getting started")
    );
    let hidden = app
        .post("/dashboard/checklist/hide", &[], Some(&desk))
        .await;
    assert_eq!(hidden.status, StatusCode::FORBIDDEN);
    app.post("/dashboard/checklist/hide", &[], Some(&owner))
        .await;
    assert!(
        !app.get("/dashboard", Some(&owner))
            .await
            .body
            .contains("Getting started")
    );
}
