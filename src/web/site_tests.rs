//! Tests of the centre's public website at "/" and its Settings tab.

use axum::http::StatusCode;

use crate::auth::Role;
use crate::testing::TestApp;

/// A course with one active group (Mon/Wed/Fri 09:00), its teacher, and a student in it.
async fn centre() -> (TestApp, String) {
    let (app, owner) = TestApp::with_owner().await;
    let start = app.state.now().date() - time::Duration::days(30);
    let db = &app.state.db;
    for sql in [
        "INSERT INTO courses (name, default_price) VALUES ('English', 400000)",
        "INSERT INTO courses (name, default_price) VALUES ('Chess', 200000)",
        "INSERT INTO rooms (name) VALUES ('Room 1')",
        "INSERT INTO teachers (full_name, created_at) VALUES ('Dilnoza Karimova', 0)",
        "INSERT INTO students (full_name, search_key, created_at) VALUES ('Secret Student', '', 0)",
    ] {
        sqlx::query(sql).execute(db).await.unwrap();
    }
    sqlx::query(
        "INSERT INTO study_groups (name, course_id, teacher_id, room_id, monthly_price, weekdays,
             start_minute, length_minutes, start_date, created_at)
         VALUES ('A1', 1, 1, 1, 400000, 21, 540, 90, ?, 0)",
    )
    .bind(start)
    .execute(db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO enrollments (student_id, group_id, joined_on, created_at) VALUES (1, 1, ?, 0)",
    )
    .bind(start)
    .execute(db)
    .await
    .unwrap();
    (app, owner)
}

#[tokio::test]
async fn before_the_setup_the_home_page_leads_to_it() {
    let app = TestApp::new().await;
    assert_eq!(app.get("/", None).await.location(), "/setup");
}

#[tokio::test]
async fn visitors_see_the_centre_and_a_login_button() {
    let (app, _) = centre().await;
    let page = app.get("/", None).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("<h1>Ziyo</h1>"));
    assert!(page.body.contains("href=\"/login\""), "a Login button");
    assert!(!page.body.contains("/dashboard"));
    assert!(page.body.contains("English") && page.body.contains("Chess"));
    assert!(page.body.contains("09:00\u{2013}10:30"));
    assert!(
        page.body.contains("New groups are forming"),
        "Chess has no group yet"
    );
    // The numbers strip: 1 student, 2 courses, 1 group, 1 teacher.
    assert!(
        page.body
            .contains("<strong>1</strong><span>students</span>"),
        "{}",
        page.body
    );
    assert!(page.body.contains("<strong>2</strong><span>courses</span>"));
    // Off until the owner turns them on; students' names are never shown.
    assert!(!page.body.contains("400\u{a0}000"), "prices hidden");
    assert!(!page.body.contains("Dilnoza"), "teacher names hidden");
    assert!(!page.body.contains("Secret Student"));
}

#[tokio::test]
async fn logged_in_people_get_their_own_button() {
    let (app, owner) = centre().await;
    let page = app.get("/", Some(&owner)).await;
    assert!(
        page.body.contains("href=\"/dashboard\">Dashboard</a>"),
        "{}",
        page.body
    );
    app.add_user("desk", "secret1", Role::Reception).await;
    let desk = app.login("desk", "secret1").await;
    assert!(
        app.get("/", Some(&desk))
            .await
            .body
            .contains("href=\"/dashboard\"")
    );
    app.add_user("teach", "secret1", Role::Teacher).await;
    let teacher = app.login("teach", "secret1").await;
    let page = app.get("/", Some(&teacher)).await;
    assert!(page.body.contains("href=\"/t\">My lessons</a>"));
    // The owner lands on the dashboard after logging in.
    let r = app
        .post(
            "/login",
            &[
                ("login", "owner"),
                ("password", crate::testing::OWNER_PASSWORD),
            ],
            None,
        )
        .await;
    assert_eq!(r.location(), "/dashboard");
}

#[tokio::test]
async fn the_owner_writes_the_website() {
    let (app, owner) = centre().await;
    app.add_user("desk", "secret1", Role::Reception).await;
    let desk = app.login("desk", "secret1").await;
    assert_eq!(
        app.get("/settings/website", Some(&desk)).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        app.get("/settings/website", Some(&owner)).await.status,
        StatusCode::OK
    );

    let mut form = vec![
        ("published", "on"),
        ("tagline", "English and chess for children"),
        ("about", "We teach since 2015."),
        ("address", "Tashkent, Chilonzor 5"),
        ("map_url", ""),
        ("phones", "+998 90 123 45 67\n+998 93 765 43 21"),
        ("hours", "Mon-Sat 8:00-20:00"),
        ("telegram_url", "http://t.me/ziyo"),
        ("instagram_url", ""),
        ("show_stats", "on"),
        ("show_prices", "on"),
        ("show_teachers", "on"),
    ];
    let bad = app.post("/settings/website", &form, Some(&owner)).await;
    assert!(bad.body.contains("Links must start with https://"));
    form[7] = ("telegram_url", "https://t.me/ziyo");
    let r = app.post("/settings/website", &form, Some(&owner)).await;
    assert_eq!(
        r.location(),
        "/settings/website?ok=notice.saved",
        "{}",
        r.body
    );

    let page = app.get("/", None).await;
    assert!(page.body.contains("English and chess for children"));
    assert!(page.body.contains("We teach since 2015."));
    assert!(page.body.contains("href=\"tel:+998901234567\""));
    assert!(page.body.contains("https://t.me/ziyo"));
    assert!(page.body.contains("https://www.google.com/maps/search/?api=1&#38;query=Ziyo%2C%20Tashkent%2C%20Chilonzor%205"), "{}", page.body);
    assert!(page.body.contains("400\u{a0}000"), "prices shown now");
    assert!(
        page.body.contains("Dilnoza Karimova"),
        "teacher names shown now"
    );
    assert!(!page.body.contains("Secret Student"));

    // Hidden: visitors go to the login page; staff still see it.
    let r = app
        .post("/settings/website", &[("tagline", "x")], Some(&owner))
        .await;
    assert_eq!(r.location(), "/settings/website?ok=notice.saved");
    assert_eq!(app.get("/", None).await.location(), "/login");
    assert_eq!(app.get("/", Some(&owner)).await.status, StatusCode::OK);
}

#[tokio::test]
async fn sample_sections_until_the_centre_writes_its_own() {
    let (app, owner) = centre().await;
    // A new website shows every section with sample text.
    let page = app.get("/", None).await;
    for text in [
        "Why choose us",
        "Small groups",
        "Our results",
        "120+",
        "What parents say",
        "Questions and answers",
        "Is there a trial lesson?",
        "Come to a free trial lesson",
    ] {
        assert!(page.body.contains(text), "{text}");
    }
    // In the visitor's language.
    let russian = app.get("/", Some("lang=ru")).await;
    assert!(russian.body.contains("Почему мы") && russian.body.contains("Небольшие группы"));

    // The centre's own lines replace a section's sample; the others stay samples.
    let mut form = vec![
        ("published", "on"),
        ("show_stats", "on"),
        ("show_samples", "on"),
        (
            "advantages",
            "Robotics lab | Real robots in every lesson\nSummer camp",
        ),
    ];
    app.post("/settings/website", &form, Some(&owner)).await;
    let page = app.get("/", None).await;
    assert!(
        page.body.contains("Robotics lab") && page.body.contains("Real robots in every lesson")
    );
    assert!(page.body.contains("Summer camp"));
    assert!(
        !page.body.contains("Small groups"),
        "the sample is replaced"
    );
    assert!(page.body.contains("What parents say"), "other samples stay");

    // Samples off: only what the centre wrote is shown.
    form.retain(|(name, _)| *name != "show_samples");
    app.post("/settings/website", &form, Some(&owner)).await;
    let page = app.get("/", None).await;
    assert!(page.body.contains("Robotics lab"));
    assert!(!page.body.contains("What parents say"));
    assert!(!page.body.contains("Questions and answers"));
    assert!(!page.body.contains("120+"));
}

#[tokio::test]
async fn the_banner_slides_through_the_why_us_points() {
    let (app, owner) = centre().await;
    let page = app.get("/", None).await;
    // Four sample points, four slides, each with its own background; only the first shows at first.
    assert_eq!(
        page.body.matches("aria-roledescription=\"slide\"").count(),
        4
    );
    for theme in ["theme-0 active", "theme-1", "theme-2", "theme-3"] {
        assert!(
            page.body.contains(&format!("class=\"slide {theme}")),
            "{theme}"
        );
    }
    assert_eq!(
        page.body
            .matches("<button type=\"button\" class=\"slider-dot")
            .count(),
        4
    );
    assert!(page.body.contains("/static/site.js"));

    // Nothing written and samples off: one slide with the centre's name, no controls.
    app.post(
        "/settings/website",
        &[("published", "on"), ("tagline", "Best centre")],
        Some(&owner),
    )
    .await;
    let page = app.get("/", None).await;
    assert_eq!(
        page.body.matches("aria-roledescription=\"slide\"").count(),
        1
    );
    assert!(page.body.contains("<h2 class=\"slide-title\">Ziyo</h2>"));
    assert!(!page.body.contains("class=\"slider-dot"));
}

#[tokio::test]
async fn numbers_that_are_zero_are_not_shown() {
    let (app, _) = TestApp::with_owner().await;
    let page = app.get("/", None).await;
    assert!(
        !page.body.contains("intro-stats"),
        "a new centre shows no zeros"
    );
}
