//! Tests of the phase 2 pages: centre setup, groups and their clashes, students and enrolment.

use axum::http::StatusCode;
use time::macros::date;

use crate::auth::Role;
use crate::testing::TestApp;

/// One course (400 000), two rooms, two teachers. Returns (course, room1, room2, teacher1, teacher2).
async fn setup_centre(app: &TestApp, owner: &str) -> (i64, i64, i64, i64, i64) {
    let r = app
        .post(
            "/settings/courses",
            &[("name", "English"), ("price", "400 000")],
            Some(owner),
        )
        .await;
    assert_eq!(
        r.location(),
        "/settings/courses?ok=notice.saved",
        "{}",
        r.body
    );
    for room in ["Room 1", "Room 2"] {
        app.post(
            "/settings/rooms",
            &[("name", room), ("capacity", "12")],
            Some(owner),
        )
        .await;
    }
    for name in ["Dilnoza Karimova", "Jasur Aliyev"] {
        let r = app
            .post(
                "/settings/teachers/new",
                &[
                    ("full_name", name),
                    ("phone", ""),
                    ("pay_kind", "percent"),
                    ("pay_value", "40"),
                ],
                Some(owner),
            )
            .await;
        assert_eq!(
            r.location(),
            "/settings/teachers?ok=notice.saved",
            "{}",
            r.body
        );
    }
    let id = |sql: &'static str| async move {
        sqlx::query_scalar::<_, i64>(sql)
            .fetch_one(&app.state.db)
            .await
            .unwrap()
    };
    (
        id("SELECT id FROM courses WHERE name = 'English'").await,
        id("SELECT id FROM rooms WHERE name = 'Room 1'").await,
        id("SELECT id FROM rooms WHERE name = 'Room 2'").await,
        id("SELECT id FROM teachers WHERE full_name = 'Dilnoza Karimova'").await,
        id("SELECT id FROM teachers WHERE full_name = 'Jasur Aliyev'").await,
    )
}

/// Posts the new-group form. `days` like `["1", "3", "5"]`.
async fn post_group(
    app: &TestApp,
    owner: &str,
    name: &str,
    ids: (i64, i64, i64),
    days: &[&str],
    start: &str,
    price: &str,
) -> crate::testing::TestResponse {
    let (course, room, teacher) = (ids.0.to_string(), ids.1.to_string(), ids.2.to_string());
    let mut form = vec![
        ("name", name),
        ("course_id", course.as_str()),
        ("teacher_id", teacher.as_str()),
        ("room_id", room.as_str()),
        ("price", price),
        ("start", start),
        ("length", "90"),
        ("start_date", "2026-01-05"),
        ("end_date", ""),
    ];
    for day in days {
        form.push(("weekday", day));
    }
    app.post("/groups/new", &form, Some(owner)).await
}

async fn group_id(app: &TestApp, name: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM study_groups WHERE name = ?")
        .bind(name)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

async fn new_student(app: &TestApp, cookie: &str, name: &str, phone: &str) -> i64 {
    let r = app
        .post(
            "/students/new",
            &[
                ("full_name", name),
                ("phone", phone),
                ("parent_phone", "+998 90 000 00 00"),
            ],
            Some(cookie),
        )
        .await;
    let location = r.location().to_owned();
    assert!(location.starts_with("/students/"), "{}", r.body);
    location
        .trim_start_matches("/students/")
        .split('?')
        .next()
        .unwrap()
        .parse()
        .unwrap()
}

#[tokio::test]
async fn the_owner_sets_up_courses_rooms_and_teachers() {
    let (app, owner) = TestApp::with_owner().await;
    let (course, ..) = setup_centre(&app, &owner).await;
    let price: i64 = sqlx::query_scalar("SELECT default_price FROM courses WHERE id = ?")
        .bind(course)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(price, 400_000);

    let page = app.get("/settings/courses", Some(&owner)).await;
    assert!(
        page.body.contains("400\u{a0}000\u{a0}so&#39;m")
            || page.body.contains("400\u{a0}000\u{a0}so&#x27;m"),
        "{}",
        page.body
    );

    let duplicate = app
        .post(
            "/settings/courses",
            &[("name", "english"), ("price", "1")],
            Some(&owner),
        )
        .await;
    assert!(
        duplicate
            .body
            .contains("There is already a course with this name.")
    );
    let bad_price = app
        .post(
            "/settings/courses",
            &[("name", "Maths"), ("price", "12.5")],
            Some(&owner),
        )
        .await;
    assert!(bad_price.body.contains("Enter a sum in whole so"));

    let teachers = app.get("/settings/teachers", Some(&owner)).await;
    assert!(teachers.body.contains("Dilnoza Karimova"));
    assert!(teachers.body.contains("40%"));
}

#[tokio::test]
async fn reception_and_teachers_cannot_change_the_setup() {
    let (app, owner) = TestApp::with_owner().await;
    setup_centre(&app, &owner).await;
    app.add_user("desk", "secret1", Role::Reception).await;
    app.add_user("teach", "secret1", Role::Teacher).await;
    let desk = app.login("desk", "secret1").await;
    let teacher = app.login("teach", "secret1").await;

    for path in [
        "/settings/courses",
        "/settings/rooms",
        "/settings/teachers",
        "/settings/users",
        "/groups/new",
    ] {
        assert_eq!(
            app.get(path, Some(&desk)).await.status,
            StatusCode::FORBIDDEN,
            "{path}"
        );
        assert_eq!(
            app.get(path, Some(&teacher)).await.status,
            StatusCode::FORBIDDEN,
            "{path}"
        );
    }
    let sneaky = app
        .post(
            "/settings/courses",
            &[("name", "Free"), ("price", "0")],
            Some(&desk),
        )
        .await;
    assert_eq!(sneaky.status, StatusCode::FORBIDDEN);
    // Reception works with students, groups and the timetable; teachers do not.
    for path in ["/students", "/students/new", "/groups", "/timetable"] {
        assert_eq!(
            app.get(path, Some(&desk)).await.status,
            StatusCode::OK,
            "{path}"
        );
        assert_eq!(
            app.get(path, Some(&teacher)).await.status,
            StatusCode::FORBIDDEN,
            "{path}"
        );
    }
}

#[tokio::test]
async fn groups_cannot_clash_in_a_room_or_for_a_teacher() {
    let (app, owner) = TestApp::with_owner().await;
    let (course, room1, room2, t1, t2) = setup_centre(&app, &owner).await;

    // Mon/Wed/Fri 09:00-10:30, Room 1, teacher 1; empty price = the course's price.
    let r = post_group(
        &app,
        &owner,
        "A1 morning",
        (course, room1, t1),
        &["1", "3", "5"],
        "09:00",
        "",
    )
    .await;
    assert!(r.location().starts_with("/groups/"), "{}", r.body);
    let price: i64 = sqlx::query_scalar("SELECT monthly_price FROM study_groups")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(price, 400_000);

    // Same room, Friday 10:00: clash.
    let r = post_group(&app, &owner, "B1", (course, room1, t2), &["5"], "10:00", "").await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(
        r.body
            .contains("The room is busy at that time: group A1 morning meets there."),
        "{}",
        r.body
    );
    // Same teacher in another room, Monday 09:30: clash.
    let r = post_group(&app, &owner, "B1", (course, room2, t1), &["1"], "09:30", "").await;
    assert!(
        r.body
            .contains("The teacher is busy at that time with group A1 morning."),
        "{}",
        r.body
    );
    // Same room right after (10:30): fine.
    let r = post_group(
        &app,
        &owner,
        "B1",
        (course, room1, t2),
        &["1"],
        "10:30",
        "350000",
    )
    .await;
    assert!(r.location().starts_with("/groups/"), "{}", r.body);
    // No days ticked: error.
    let r = post_group(&app, &owner, "C1", (course, room2, t2), &[], "15:00", "").await;
    assert!(r.body.contains("Tick at least one day."));

    // Saving a group unchanged does not clash with itself.
    let id = group_id(&app, "A1 morning").await;
    let form = app.get(&format!("/groups/{id}/edit"), Some(&owner)).await;
    assert!(form.body.contains("value=\"A1 morning\""));
    let (course, room, teacher) = (course.to_string(), room1.to_string(), t1.to_string());
    let r = app
        .post(
            &format!("/groups/{id}/edit"),
            &[
                ("name", "A1 morning"),
                ("course_id", &course),
                ("teacher_id", &teacher),
                ("room_id", &room),
                ("price", "420 000"),
                ("weekday", "1"),
                ("weekday", "3"),
                ("weekday", "5"),
                ("start", "09:00"),
                ("length", "90"),
                ("start_date", "2026-01-05"),
                ("end_date", ""),
                ("status", "active"),
            ],
            Some(&owner),
        )
        .await;
    assert_eq!(
        r.location(),
        format!("/groups/{id}?ok=notice.saved"),
        "{}",
        r.body
    );

    let timetable = app.get("/timetable", Some(&owner)).await;
    assert!(timetable.body.contains("A1 morning"));
    assert!(timetable.body.contains("09:00\u{2013}10:30"));
}

#[tokio::test]
async fn students_are_found_by_name_or_phone() {
    let (app, owner) = TestApp::with_owner().await;
    new_student(&app, &owner, "Алишер Каримов", "+998 90 111 22 33").await;
    new_student(&app, &owner, "Malika Tosheva", "").await;

    let all = app.get("/students", Some(&owner)).await;
    assert!(all.body.contains("Алишер Каримов") && all.body.contains("Malika Tosheva"));
    // Lower-case Cyrillic finds the capitalised name.
    let by_name = app
        .get(
            "/students?q=%D0%B0%D0%BB%D0%B8%D1%88%D0%B5%D1%80",
            Some(&owner),
        )
        .await;
    assert!(by_name.body.contains("Алишер Каримов"));
    assert!(!by_name.body.contains("Malika"));
    // Phone digits, typed with other spacing.
    let by_phone = app.get("/students?q=901112233", Some(&owner)).await;
    assert!(by_phone.body.contains("Алишер Каримов"));
    // The parent's phone too.
    let by_parent = app.get("/students?q=90000", Some(&owner)).await;
    assert!(by_parent.body.contains("Malika Tosheva"));

    let bad = app
        .post(
            "/students/new",
            &[("full_name", " "), ("phone", "12")],
            Some(&owner),
        )
        .await;
    assert!(bad.body.contains("Enter the student"));
    assert!(bad.body.contains("A phone number has 7 to 15 digits"));
}

#[tokio::test]
async fn enrolling_moving_and_leaving() {
    let (app, owner) = TestApp::with_owner().await;
    let (course, room1, room2, t1, t2) = setup_centre(&app, &owner).await;
    post_group(
        &app,
        &owner,
        "A1",
        (course, room1, t1),
        &["1", "3", "5"],
        "09:00",
        "",
    )
    .await;
    post_group(
        &app,
        &owner,
        "A2",
        (course, room2, t2),
        &["2", "4"],
        "09:00",
        "",
    )
    .await;
    let a1 = group_id(&app, "A1").await;
    let a2 = group_id(&app, "A2").await;
    app.add_user("desk", "secret1", Role::Reception).await;
    let desk = app.login("desk", "secret1").await;
    let student = new_student(&app, &desk, "Ali Valiyev", "").await;
    let back = format!("/students/{student}");

    // Before the group starts (5 January): refused.
    let r = app
        .post(
            &format!("{back}/enrol"),
            &[("group_id", &a1.to_string()), ("joined_on", "2026-01-01")],
            Some(&desk),
        )
        .await;
    assert_eq!(
        r.location(),
        format!("{back}?err=notice.before_group_start")
    );
    let r = app
        .post(
            &format!("{back}/enrol"),
            &[("group_id", &a1.to_string()), ("joined_on", "2026-02-10")],
            Some(&desk),
        )
        .await;
    assert_eq!(r.location(), format!("{back}?ok=notice.enrolled"));
    // Twice: refused.
    let r = app
        .post(
            &format!("{back}/enrol"),
            &[("group_id", &a1.to_string()), ("joined_on", "2026-02-11")],
            Some(&desk),
        )
        .await;
    assert_eq!(r.location(), format!("{back}?err=notice.already_in_group"));
    let card = app
        .get(&format!("{back}?ok=notice.enrolled"), Some(&desk))
        .await;
    assert!(card.body.contains("Added to the group."));
    assert!(card.body.contains("A1"));

    // Move to A2 from 1 March: A1 ends on 28 February.
    let enrolment: i64 = sqlx::query_scalar("SELECT id FROM enrollments WHERE group_id = ?")
        .bind(a1)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    let r = app
        .post(
            &format!("/enrollments/{enrolment}/move"),
            &[("group_id", &a2.to_string()), ("day", "2026-03-01")],
            Some(&desk),
        )
        .await;
    assert_eq!(r.location(), format!("{back}?ok=notice.moved"));
    let left: Option<time::Date> =
        sqlx::query_scalar("SELECT left_on FROM enrollments WHERE id = ?")
            .bind(enrolment)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(left, Some(date!(2026 - 02 - 28)));
    let joined: time::Date =
        sqlx::query_scalar("SELECT joined_on FROM enrollments WHERE group_id = ?")
            .bind(a2)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(joined, date!(2026 - 03 - 01));

    // Leaving A2: not before the day before joining.
    let in_a2: i64 = sqlx::query_scalar("SELECT id FROM enrollments WHERE group_id = ?")
        .bind(a2)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    let r = app
        .post(
            &format!("/enrollments/{in_a2}/leave"),
            &[("left_on", "2026-02-20")],
            Some(&desk),
        )
        .await;
    assert_eq!(r.location(), format!("{back}?err=notice.leave_before_join"));
    let r = app
        .post(
            &format!("/enrollments/{in_a2}/leave"),
            &[("left_on", "2026-04-30")],
            Some(&desk),
        )
        .await;
    assert_eq!(r.location(), format!("{back}?ok=notice.left_group"));
    let r = app
        .post(
            &format!("/enrollments/{in_a2}/leave"),
            &[("left_on", "2026-05-30")],
            Some(&desk),
        )
        .await;
    assert_eq!(r.location(), format!("{back}?err=notice.already_left"));
}

#[tokio::test]
async fn only_the_owner_gives_discounts() {
    let (app, owner) = TestApp::with_owner().await;
    let (course, room1, _, t1, _) = setup_centre(&app, &owner).await;
    post_group(&app, &owner, "A1", (course, room1, t1), &["1"], "09:00", "").await;
    let a1 = group_id(&app, "A1").await;
    let student = new_student(&app, &owner, "Ali", "").await;
    app.post(
        &format!("/students/{student}/enrol"),
        &[("group_id", &a1.to_string()), ("joined_on", "2026-02-01")],
        Some(&owner),
    )
    .await;
    let enrolment: i64 = sqlx::query_scalar("SELECT id FROM enrollments")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    let url = format!("/enrollments/{enrolment}/discount");

    app.add_user("desk", "secret1", Role::Reception).await;
    let desk = app.login("desk", "secret1").await;
    let r = app
        .post(&url, &[("kind", "percent"), ("value", "50")], Some(&desk))
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);

    let r = app
        .post(
            &url,
            &[("kind", "fixed"), ("value", "500 000")],
            Some(&owner),
        )
        .await;
    assert!(
        r.location().ends_with("err=notice.bad_discount"),
        "more than the price"
    );
    let r = app
        .post(&url, &[("kind", "percent"), ("value", "20")], Some(&owner))
        .await;
    assert!(r.location().ends_with("ok=notice.saved"));
    let (kind, value): (String, i64) =
        sqlx::query_as("SELECT discount_kind, discount_value FROM enrollments WHERE id = ?")
            .bind(enrolment)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!((kind.as_str(), value), ("percent", 20));
}

#[tokio::test]
async fn archiving_ends_the_groups_and_restoring_brings_the_student_back() {
    let (app, owner) = TestApp::with_owner().await;
    let (course, room1, _, t1, _) = setup_centre(&app, &owner).await;
    post_group(&app, &owner, "A1", (course, room1, t1), &["1"], "09:00", "").await;
    let a1 = group_id(&app, "A1").await;
    let student = new_student(&app, &owner, "Ali", "").await;
    app.post(
        &format!("/students/{student}/enrol"),
        &[("group_id", &a1.to_string()), ("joined_on", "2026-02-01")],
        Some(&owner),
    )
    .await;

    let r = app
        .post(&format!("/students/{student}/archive"), &[], Some(&owner))
        .await;
    assert!(r.location().ends_with("ok=notice.archived"));
    let left: Option<time::Date> = sqlx::query_scalar("SELECT left_on FROM enrollments")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(left, Some(app.state.now().date()));
    // Archived students are not listed, unless asked for.
    assert!(
        !app.get("/students", Some(&owner))
            .await
            .body
            .contains(">Ali<")
    );
    assert!(
        app.get("/students?archived=on", Some(&owner))
            .await
            .body
            .contains(">Ali<")
    );
    // They cannot join a group while archived.
    let r = app
        .post(
            &format!("/students/{student}/enrol"),
            &[("group_id", &a1.to_string()), ("joined_on", "2026-12-01")],
            Some(&owner),
        )
        .await;
    assert!(r.location().ends_with("err=notice.student_archived"));

    app.post(&format!("/students/{student}/restore"), &[], Some(&owner))
        .await;
    assert!(
        app.get("/students", Some(&owner))
            .await
            .body
            .contains(">Ali<")
    );
}

#[tokio::test]
async fn the_owner_manages_users() {
    let (app, owner) = TestApp::with_owner().await;
    let (.., t1, _) = setup_centre(&app, &owner).await;

    let r = app
        .post(
            "/settings/users",
            &[
                ("full_name", "Desk Person"),
                ("login", "desk"),
                ("password", "secret1"),
                ("password2", "secret1"),
                ("role", "reception"),
            ],
            Some(&owner),
        )
        .await;
    assert_eq!(
        r.location(),
        "/settings/users?ok=notice.user_created",
        "{}",
        r.body
    );
    let desk = app.login("desk", "secret1").await;
    assert_eq!(
        app.get("/students", Some(&desk)).await.status,
        StatusCode::OK
    );

    // A teacher login must name a teacher.
    let r = app
        .post(
            "/settings/users",
            &[
                ("full_name", "T"),
                ("login", "teach"),
                ("password", "secret1"),
                ("password2", "secret1"),
                ("role", "teacher"),
                ("teacher_id", ""),
            ],
            Some(&owner),
        )
        .await;
    assert!(r.body.contains("choose the teacher"));
    let t1 = t1.to_string();
    let r = app
        .post(
            "/settings/users",
            &[
                ("full_name", "Dilnoza"),
                ("login", "dilnoza"),
                ("password", "secret1"),
                ("password2", "secret1"),
                ("role", "teacher"),
                ("teacher_id", &t1),
            ],
            Some(&owner),
        )
        .await;
    assert_eq!(
        r.location(),
        "/settings/users?ok=notice.user_created",
        "{}",
        r.body
    );
    let login = app
        .post(
            "/login",
            &[("login", "dilnoza"), ("password", "secret1")],
            None,
        )
        .await;
    assert_eq!(login.location(), "/t");
    // The same login twice: refused.
    let r = app
        .post(
            "/settings/users",
            &[
                ("full_name", "X"),
                ("login", "DESK"),
                ("password", "secret1"),
                ("password2", "secret1"),
                ("role", "reception"),
            ],
            Some(&owner),
        )
        .await;
    assert!(r.body.contains("This login is already taken."));

    // Turning a user off logs them out and stops new logins.
    let desk_id: i64 = sqlx::query_scalar("SELECT id FROM users WHERE login = 'desk'")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    app.post(
        &format!("/settings/users/{desk_id}/active"),
        &[("active", "0")],
        Some(&owner),
    )
    .await;
    assert_eq!(app.get("/students", Some(&desk)).await.location(), "/login");
    let again = app
        .post(
            "/login",
            &[("login", "desk"), ("password", "secret1")],
            None,
        )
        .await;
    assert!(again.session_cookie().is_none());

    // The owner sets a new password for someone who forgot theirs.
    app.post(
        &format!("/settings/users/{desk_id}/active"),
        &[("active", "1")],
        Some(&owner),
    )
    .await;
    let r = app
        .post(
            &format!("/settings/users/{desk_id}/password"),
            &[("password", "newpass1"), ("password2", "newpass1")],
            Some(&owner),
        )
        .await;
    assert_eq!(r.location(), "/settings/users?ok=notice.password_set");
    app.login("desk", "newpass1").await;

    // The owner's own row cannot be turned off from here.
    let owner_id: i64 = sqlx::query_scalar("SELECT id FROM users WHERE role = 'owner'")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    app.post(
        &format!("/settings/users/{owner_id}/active"),
        &[("active", "0")],
        Some(&owner),
    )
    .await;
    assert_eq!(
        app.get("/dashboard", Some(&owner)).await.status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn notices_only_show_known_texts() {
    let (app, owner) = TestApp::with_owner().await;
    let page = app
        .get("/settings/courses?ok=notice.saved", Some(&owner))
        .await;
    assert!(page.body.contains("Saved."));
    let page = app
        .get(
            "/settings/courses?err=%3Cscript%3Ealert(1)%3C/script%3E",
            Some(&owner),
        )
        .await;
    assert!(!page.body.contains("<script>alert"));
    let page = app
        .get("/settings/courses?ok=login.wrong", Some(&owner))
        .await;
    assert!(!page.body.contains("Wrong login or password."));
}

#[tokio::test]
async fn unknown_ids_give_404() {
    let (app, owner) = TestApp::with_owner().await;
    for path in [
        "/students/999",
        "/groups/999",
        "/settings/courses/999",
        "/settings/teachers/999",
        "/students/999/edit",
    ] {
        assert_eq!(
            app.get(path, Some(&owner)).await.status,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
}
