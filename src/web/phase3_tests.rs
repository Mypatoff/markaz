//! Tests of the phase 3 pages: attendance at the desk and on teachers' phones, days off,
//! cancelled and make-up lessons, the month grid.

use axum::http::StatusCode;
use time::{Date, Duration};

use crate::auth::Role;
use crate::format::{iso_date, iso_month};
use crate::testing::TestApp;

/// Two teachers with one group each (A: teacher 1, B: teacher 2), started 60 days ago and meeting
/// on `weekdays` (bits, 127 = every day). Ali and Vali are in A, Other is in B.
struct Centre {
    teacher1: i64,
    group_a: i64,
    group_b: i64,
    ali: i64,
    vali: i64,
    other: i64,
}

async fn exec(app: &TestApp, sql: &'static str) -> i64 {
    sqlx::query(sql)
        .execute(&app.state.db)
        .await
        .unwrap()
        .last_insert_rowid()
}

async fn centre(app: &TestApp, weekdays: i64) -> Centre {
    let start = app.state.now().date() - Duration::days(60);
    exec(
        app,
        "INSERT INTO courses (name, default_price) VALUES ('English', 400000)",
    )
    .await;
    exec(app, "INSERT INTO rooms (name) VALUES ('Room 1')").await;
    exec(app, "INSERT INTO rooms (name) VALUES ('Room 2')").await;
    let teacher1 = exec(
        app,
        "INSERT INTO teachers (full_name, created_at) VALUES ('Dilnoza', 0)",
    )
    .await;
    let teacher2 = exec(
        app,
        "INSERT INTO teachers (full_name, created_at) VALUES ('Jasur', 0)",
    )
    .await;
    let mut groups = vec![];
    for (name, teacher, room) in [("A", teacher1, 1), ("B", teacher2, 2)] {
        let id = sqlx::query(
            "INSERT INTO study_groups (name, course_id, teacher_id, room_id, monthly_price, weekdays,
                 start_minute, length_minutes, start_date, created_at)
             VALUES (?, 1, ?, ?, 400000, ?, 540, 90, ?, 0)",
        )
        .bind(name)
        .bind(teacher)
        .bind(room)
        .bind(weekdays)
        .bind(start)
        .execute(&app.state.db)
        .await
        .unwrap()
        .last_insert_rowid();
        groups.push(id);
    }
    let mut students = vec![];
    for (name, group) in [
        ("Ali", groups[0]),
        ("Vali", groups[0]),
        ("Other", groups[1]),
    ] {
        let student = sqlx::query(
            "INSERT INTO students (full_name, phone, search_key, created_at) VALUES (?, '+998 90 111 22 33', '', 0)",
        )
        .bind(name)
        .execute(&app.state.db)
        .await
        .unwrap()
        .last_insert_rowid();
        sqlx::query("INSERT INTO enrollments (student_id, group_id, joined_on, created_at) VALUES (?, ?, ?, 0)")
            .bind(student)
            .bind(group)
            .bind(start)
            .execute(&app.state.db)
            .await
            .unwrap();
        students.push(student);
    }
    Centre {
        teacher1,
        group_a: groups[0],
        group_b: groups[1],
        ali: students[0],
        vali: students[1],
        other: students[2],
    }
}

fn lesson_url(group: i64, day: Date) -> String {
    format!("/attendance/{group}/{}", iso_date(day))
}

async fn marks(app: &TestApp, group: i64, day: Date) -> Vec<(i64, String)> {
    sqlx::query_as(
        "SELECT a.student_id, a.status FROM attendance a JOIN lessons l ON l.id = a.lesson_id
         WHERE l.group_id = ? AND l.day = ? ORDER BY a.student_id",
    )
    .bind(group)
    .bind(day)
    .fetch_all(&app.state.db)
    .await
    .unwrap()
}

/// A teacher login for teacher 1, logged in.
async fn teacher_login(app: &TestApp, c: &Centre) -> String {
    app.add_user("dilnoza", "secret1", Role::Teacher).await;
    sqlx::query("UPDATE users SET teacher_id = ? WHERE login = 'dilnoza'")
        .bind(c.teacher1)
        .execute(&app.state.db)
        .await
        .unwrap();
    app.login("dilnoza", "secret1").await
}

#[tokio::test]
async fn the_desk_marks_attendance_and_can_change_it() {
    let (app, owner) = TestApp::with_owner().await;
    let c = centre(&app, 127).await;
    app.add_user("desk", "secret1", Role::Reception).await;
    let desk = app.login("desk", "secret1").await;
    let today = app.state.now().date();
    let url = lesson_url(c.group_a, today);

    let day = app.get("/attendance", Some(&desk)).await;
    assert!(day.body.contains(&url), "today's lesson of A is listed");
    let page = app.get(&url, Some(&desk)).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("Ali") && page.body.contains("Vali"));
    assert!(!page.body.contains("Other"), "only group A's students");

    let (ali, vali, other) = (
        format!("m{}", c.ali),
        format!("m{}", c.vali),
        format!("m{}", c.other),
    );
    let r = app
        .post(
            &url,
            &[(&ali, "present"), (&vali, "absent"), (&other, "present")],
            Some(&desk),
        )
        .await;
    assert_eq!(r.location(), format!("{url}?ok=notice.attendance_saved"));
    assert_eq!(
        marks(&app, c.group_a, today).await,
        vec![(c.ali, "present".to_owned()), (c.vali, "absent".to_owned())],
        "the mark for a student of another group is ignored"
    );
    let start: i64 = sqlx::query_scalar("SELECT start_minute FROM lessons")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(start, 540, "the lesson keeps the group's time");

    // Changing a mark replaces it.
    app.post(&url, &[(&vali, "excused")], Some(&desk)).await;
    assert_eq!(marks(&app, c.group_a, today).await[1].1, "excused");
    // Nothing chosen: refused.
    let r = app.post(&url, &[], Some(&desk)).await;
    assert_eq!(r.location(), format!("{url}?err=notice.nothing_marked"));

    let day = app.get("/attendance", Some(&owner)).await;
    assert!(day.body.contains("1/2"), "1 of 2 came: {}", day.body);
    // The desk can open any earlier day.
    let long_ago = today - Duration::days(30);
    assert_eq!(
        app.get(&lesson_url(c.group_a, long_ago), Some(&desk))
            .await
            .status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn teachers_mark_only_their_own_groups_today_and_yesterday() {
    let (app, _) = TestApp::with_owner().await;
    let c = centre(&app, 127).await;
    let teacher = teacher_login(&app, &c).await;
    let today = app.state.now().date();

    let home = app.get("/t", Some(&teacher)).await;
    assert!(home.body.contains(&lesson_url(c.group_a, today)));
    assert!(
        home.body
            .contains(&lesson_url(c.group_a, today - Duration::days(1))),
        "yesterday too"
    );
    assert!(
        !home.body.contains(&lesson_url(c.group_b, today)),
        "not another teacher's group"
    );

    let own = lesson_url(c.group_a, today);
    assert_eq!(app.get(&own, Some(&teacher)).await.status, StatusCode::OK);
    let r = app
        .post(&own, &[(&format!("m{}", c.ali), "late")], Some(&teacher))
        .await;
    assert_eq!(r.location(), "/t?ok=notice.attendance_saved");
    assert_eq!(
        marks(&app, c.group_a, today).await,
        vec![(c.ali, "late".to_owned())]
    );

    let others = lesson_url(c.group_b, today);
    assert_eq!(
        app.get(&others, Some(&teacher)).await.status,
        StatusCode::FORBIDDEN
    );
    let r = app
        .post(
            &others,
            &[(&format!("m{}", c.other), "absent")],
            Some(&teacher),
        )
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let old = lesson_url(c.group_a, today - Duration::days(3));
    assert_eq!(
        app.get(&old, Some(&teacher)).await.status,
        StatusCode::FORBIDDEN
    );
    let r = app
        .post(&old, &[(&format!("m{}", c.ali), "absent")], Some(&teacher))
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert!(
        marks(&app, c.group_a, today - Duration::days(3))
            .await
            .is_empty()
    );

    // The desk pages stay closed to teachers.
    for path in [
        "/attendance".to_owned(),
        format!("/groups/{}/attendance", c.group_a),
    ] {
        assert_eq!(
            app.get(&path, Some(&teacher)).await.status,
            StatusCode::FORBIDDEN,
            "{path}"
        );
    }
    let r = app
        .post(&format!("{own}/cancel"), &[], Some(&teacher))
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);

    // My groups: names, no phone numbers.
    let groups = app.get("/t/groups", Some(&teacher)).await;
    assert!(groups.body.contains("Ali") && groups.body.contains("Vali"));
    assert!(!groups.body.contains("Other"));
    assert!(!groups.body.contains("111 22 33"));
}

#[tokio::test]
async fn days_off_have_no_lessons() {
    let (app, owner) = TestApp::with_owner().await;
    let c = centre(&app, 127).await;
    let today = app.state.now().date();
    app.add_user("desk", "secret1", Role::Reception).await;
    let desk = app.login("desk", "secret1").await;

    let r = app
        .post(
            "/settings/days-off",
            &[("day", &iso_date(today)), ("reason", "Navruz")],
            Some(&desk),
        )
        .await;
    assert_eq!(
        r.status,
        StatusCode::FORBIDDEN,
        "only the owner sets days off"
    );
    let r = app
        .post(
            "/settings/days-off",
            &[("day", &iso_date(today)), ("reason", "Navruz")],
            Some(&owner),
        )
        .await;
    assert_eq!(r.location(), "/settings/days-off?ok=notice.saved");
    let again = app
        .post(
            "/settings/days-off",
            &[("day", &iso_date(today)), ("reason", "")],
            Some(&owner),
        )
        .await;
    assert!(again.body.contains("That day is already a day off."));

    let day = app.get("/attendance", Some(&desk)).await;
    assert!(day.body.contains("Navruz"));
    assert!(!day.body.contains(&lesson_url(c.group_a, today)));
    assert_eq!(
        app.get(&lesson_url(c.group_a, today), Some(&desk))
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    app.post(
        &format!("/settings/days-off/{}/delete", iso_date(today)),
        &[],
        Some(&owner),
    )
    .await;
    assert_eq!(
        app.get(&lesson_url(c.group_a, today), Some(&desk))
            .await
            .status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn cancelled_lessons_cannot_be_marked_until_restored() {
    let (app, owner) = TestApp::with_owner().await;
    let c = centre(&app, 127).await;
    let today = app.state.now().date();
    let url = lesson_url(c.group_a, today);
    let ali = format!("m{}", c.ali);

    let r = app.post(&format!("{url}/cancel"), &[], Some(&owner)).await;
    assert_eq!(r.location(), format!("{url}?ok=notice.lesson_cancelled"));
    let page = app.get(&url, Some(&owner)).await;
    assert!(page.body.contains("This lesson was not held."));
    let r = app.post(&url, &[(&ali, "present")], Some(&owner)).await;
    assert_eq!(r.location(), format!("{url}?err=notice.lesson_cancelled"));
    assert!(marks(&app, c.group_a, today).await.is_empty());
    assert!(
        app.get("/attendance", Some(&owner))
            .await
            .body
            .contains("Not held")
    );

    app.post(&format!("{url}/restore"), &[], Some(&owner)).await;
    let r = app.post(&url, &[(&ali, "present")], Some(&owner)).await;
    assert!(r.location().ends_with("ok=notice.attendance_saved"));
}

#[tokio::test]
async fn make_up_lessons_on_other_days() {
    let (app, owner) = TestApp::with_owner().await;
    let today = app.state.now().date();
    // The group meets only on tomorrow's weekday.
    let tomorrow = today + Duration::days(1);
    let bits = 1i64 << (tomorrow.weekday().number_from_monday() - 1);
    let c = centre(&app, bits).await;
    let extra_url = format!("/groups/{}/extra", c.group_a);

    assert_eq!(
        app.get(&lesson_url(c.group_a, today), Some(&owner))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    let r = app
        .post(&extra_url, &[("day", &iso_date(today))], Some(&owner))
        .await;
    assert_eq!(
        r.location(),
        format!("{}?ok=notice.extra_added", lesson_url(c.group_a, today))
    );
    assert_eq!(
        app.get(&lesson_url(c.group_a, today), Some(&owner))
            .await
            .status,
        StatusCode::OK
    );
    let day = app.get("/attendance", Some(&owner)).await;
    assert!(day.body.contains("make-up lesson"));

    // On a day the group meets anyway, the existing lesson opens.
    let r = app
        .post(&extra_url, &[("day", &iso_date(tomorrow))], Some(&owner))
        .await;
    assert_eq!(
        r.location(),
        format!(
            "{}?ok=notice.lesson_exists",
            lesson_url(c.group_a, tomorrow)
        )
    );
    // A day with no lesson at all stays "not found".
    let none = today + Duration::days(2);
    assert_eq!(
        app.get(&lesson_url(c.group_a, none), Some(&owner))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn the_month_grid_and_the_student_card_show_the_marks() {
    let (app, owner) = TestApp::with_owner().await;
    let c = centre(&app, 127).await;
    let today = app.state.now().date();
    let url = lesson_url(c.group_a, today);
    app.post(
        &url,
        &[
            (&format!("m{}", c.ali), "present"),
            (&format!("m{}", c.vali), "absent"),
        ],
        Some(&owner),
    )
    .await;

    let grid = app
        .get(
            &format!(
                "/groups/{}/attendance?month={}",
                c.group_a,
                iso_month(today)
            ),
            Some(&owner),
        )
        .await;
    assert_eq!(grid.status, StatusCode::OK);
    assert!(grid.body.contains("Ali") && grid.body.contains("Vali"));
    assert!(
        grid.body.contains("<td class=\"mark present\">+</td>"),
        "{}",
        grid.body
    );
    assert!(grid.body.contains("<td class=\"mark absent\">A</td>"));
    assert!(grid.body.contains("100%") && grid.body.contains("0%"));

    let card = app
        .get(&format!("/students/{}", c.vali), Some(&owner))
        .await;
    assert!(card.body.contains("mark-pill absent"));
    assert!(card.body.contains("<strong>1</strong> Absent"));
}

#[tokio::test]
async fn settings_show_the_address_for_phones() {
    let (app, owner) = TestApp::with_owner().await;
    let page = app.get("/settings", Some(&owner)).await;
    assert!(
        page.body.contains("Teachers&#39; phones") || page.body.contains("Teachers&#x27; phones")
    );
    // With a network: the address and its QR code; without one: a note.
    let has_address =
        page.body.contains("http://") && page.body.contains(":8090") && page.body.contains("<svg");
    let has_note = page.body.contains("is not connected to a network");
    assert!(has_address || has_note, "{}", page.body);
}
