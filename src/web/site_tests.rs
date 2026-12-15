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

#[tokio::test]
async fn the_centre_uploads_its_logo_and_banner_photos() {
    let (app, owner) = centre().await;
    // A tiny PNG (only its first bytes matter to the check).
    let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR fake picture".to_vec();
    let saved = app
        .post_file("/settings/website/images/logo", "file", &png, Some(&owner))
        .await;
    assert_eq!(saved.location(), "/settings/website?ok=notice.image_saved");
    let jpeg = [0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3, 4];
    app.post_file(
        "/settings/website/images/slide1",
        "file",
        &jpeg,
        Some(&owner),
    )
    .await;

    // Anyone can fetch them (they are on the public site), with the right type.
    let (status, headers, bytes) = app.get_bytes("/images/logo", "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["content-type"], "image/png");
    assert_eq!(bytes, png);
    let (_, headers, _) = app.get_bytes("/images/slide1", "").await;
    assert_eq!(headers["content-type"], "image/jpeg");

    // The logo replaces the program's icon; slide 1 shows the photo, slide 2 keeps its drawing.
    let page = app.get("/", None).await;
    assert!(page.body.contains("src=\"/images/logo?v="));
    assert!(
        page.body
            .contains("class=\"slide-photo\" src=\"/images/slide1?v=")
    );
    assert_eq!(page.body.matches("class=\"slide-photo\"").count(), 1);
    assert!(page.body.contains("has-photo"));
    let desk = app.get("/dashboard", Some(&owner)).await;
    assert!(desk.body.contains("src=\"/images/logo?v="));

    // Not a picture (an SVG can carry a script), too big, or an unknown name: refused.
    let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>";
    for (name, bytes) in [
        ("logo", svg.to_vec()),
        ("logo", Vec::new()),
        ("slide1", vec![0xFF; 10]),
        ("favicon", png.clone()),
    ] {
        let refused = app
            .post_file(
                &format!("/settings/website/images/{name}"),
                "file",
                &bytes,
                Some(&owner),
            )
            .await;
        assert!(
            refused.location().contains("err=notice.image_bad"),
            "{name}"
        );
    }
    let mut big = png.clone();
    big.resize(crate::store::images::MAX_BYTES + 1, 0);
    let too_big = app
        .post_file("/settings/website/images/logo", "file", &big, Some(&owner))
        .await;
    assert_ne!(
        too_big.location(),
        "/settings/website?ok=notice.image_saved"
    );
    let (_, _, still) = app.get_bytes("/images/logo", "").await;
    assert_eq!(still, png, "the old logo stays");
    assert_eq!(
        app.get_bytes("/images/other", "").await.0,
        StatusCode::NOT_FOUND
    );

    // Only the owner uploads; removing brings the icon back.
    app.add_user("desk", "secret1", crate::auth::Role::Reception)
        .await;
    let desk_user = app.login("desk", "secret1").await;
    let denied = app
        .post_file(
            "/settings/website/images/logo",
            "file",
            &png,
            Some(&desk_user),
        )
        .await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN);
    app.post("/settings/website/images/logo/delete", &[], Some(&owner))
        .await;
    assert_eq!(
        app.get_bytes("/images/logo", "").await.0,
        StatusCode::NOT_FOUND
    );
    assert!(app.get("/", None).await.body.contains("/static/icon.svg"));
}

#[tokio::test]
async fn the_website_takes_the_centres_colour() {
    let (app, owner) = centre().await;
    assert!(
        app.get("/", None)
            .await
            .body
            .contains("<body class=\"brand-teal\">")
    );
    app.post(
        "/settings/website",
        &[("published", "on"), ("brand", "purple")],
        Some(&owner),
    )
    .await;
    assert!(
        app.get("/", None)
            .await
            .body
            .contains("<body class=\"brand-purple\">")
    );
    let form = app.get("/settings/website", Some(&owner)).await;
    assert!(form.body.contains("value=\"purple\" checked"));
    // A colour that is not offered falls back to the first one.
    app.post(
        "/settings/website",
        &[("published", "on"), ("brand", "\" onload=\"x")],
        Some(&owner),
    )
    .await;
    assert!(
        app.get("/", None)
            .await
            .body
            .contains("<body class=\"brand-teal\">")
    );
}
