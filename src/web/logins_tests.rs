//! Tests of made-up logins and slips, the student's own page, pairing teachers with groups and
//! teachers recording payments on their phones.

use axum::http::StatusCode;
use time::Duration;

use crate::testing::TestApp;

/// Two teachers (Dilnoza, Jasur) with one group each, A and B, both every day at 9:00 in
/// different rooms, started 60 days ago. Ali and Vali are in A, Other is in B. Nobody has a login.
struct Centre {
    dilnoza: i64,
    jasur: i64,
    group_a: i64,
    group_b: i64,
    ali: i64,
    other: i64,
}

async fn exec(app: &TestApp, sql: &str) -> i64 {
    sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(&app.state.db)
        .await
        .unwrap()
        .last_insert_rowid()
}

async fn centre(app: &TestApp) -> Centre {
    let start = app.state.now().date() - Duration::days(60);
    exec(
        app,
        "INSERT INTO courses (name, default_price) VALUES ('English', 400000)",
    )
    .await;
    exec(app, "INSERT INTO rooms (name) VALUES ('Room 1')").await;
    exec(app, "INSERT INTO rooms (name) VALUES ('Room 2')").await;
    let dilnoza = exec(
        app,
        "INSERT INTO teachers (full_name, created_at) VALUES ('Dilnoza Karimova', 0)",
    )
    .await;
    let jasur = exec(
        app,
        "INSERT INTO teachers (full_name, created_at) VALUES ('Jasur Aliyev', 0)",
    )
    .await;
    let mut groups = vec![];
    for (name, teacher, room) in [("A", dilnoza, 1), ("B", jasur, 2)] {
        let sql = format!(
            "INSERT INTO study_groups (name, course_id, teacher_id, room_id, monthly_price, weekdays,
                 start_minute, length_minutes, start_date, created_at)
             VALUES ('{name}', 1, {teacher}, {room}, 400000, 127, 540, 90, '{start}', 0)"
        );
        groups.push(exec(app, &sql).await);
    }
    let mut students = vec![];
    for (name, group) in [
        ("Ali Valiyev", groups[0]),
        ("Vali Aliyev", groups[0]),
        ("Other Kid", groups[1]),
    ] {
        let student = exec(
            app,
            &format!(
                "INSERT INTO students (full_name, search_key, created_at) VALUES ('{name}', '', 0)"
            ),
        )
        .await;
        exec(
            app,
            &format!(
                "INSERT INTO enrollments (student_id, group_id, joined_on, created_at)
                 VALUES ({student}, {group}, '{start}', 0)"
            ),
        )
        .await;
        students.push(student);
    }
    Centre {
        dilnoza,
        jasur,
        group_a: groups[0],
        group_b: groups[1],
        ali: students[0],
        other: students[2],
    }
}

/// The login and made-up password of a teacher's or student's user (`column` = teacher_id or
/// student_id).
async fn login_of(app: &TestApp, column: &str, id: i64) -> (String, Option<String>) {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT login, starter_password FROM users WHERE {column} = ?"
    )))
    .bind(id)
    .fetch_one(&app.state.db)
    .await
    .unwrap()
}

async fn enrollment_of(app: &TestApp, student: i64) -> i64 {
    sqlx::query_scalar("SELECT id FROM enrollments WHERE student_id = ?")
        .bind(student)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

/// Logs in and returns the cookie and where the login sent them.
async fn log_in(app: &TestApp, login: &str, password: &str) -> (String, String) {
    let response = app
        .post("/login", &[("login", login), ("password", password)], None)
        .await;
    let cookie = response
        .session_cookie()
        .unwrap_or_else(|| panic!("login {login:?} failed"));
    (cookie, response.location().to_owned())
}

#[tokio::test]
async fn a_teacher_login_in_one_click_with_a_slip() {
    let (app, owner) = TestApp::with_owner().await;
    let c = centre(&app).await;

    let made = app
        .post(
            &format!("/settings/teachers/{}/login", c.dilnoza),
            &[],
            Some(&owner),
        )
        .await;
    assert_eq!(made.status, StatusCode::SEE_OTHER);
    assert!(
        made.location()
            .starts_with(&format!("/settings/teachers/{}/slip", c.dilnoza))
    );
    let (login, password) = login_of(&app, "teacher_id", c.dilnoza).await;
    assert_eq!(login, "dilnoza.k");
    let password = password.expect("a made-up password is kept for the slip");

    // The slip shows both, and can be printed again later.
    let slip = app.get(made.location(), Some(&owner)).await;
    assert_eq!(slip.status, StatusCode::OK);
    assert!(slip.body.contains("dilnoza.k") && slip.body.contains(&password));
    let again = app
        .get(
            &format!("/settings/teachers/{}/slip", c.dilnoza),
            Some(&owner),
        )
        .await;
    assert!(again.body.contains(&password));
    // A second click does not make a second login.
    app.post(
        &format!("/settings/teachers/{}/login", c.dilnoza),
        &[],
        Some(&owner),
    )
    .await;
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE teacher_id = ?")
        .bind(c.dilnoza)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(count, 1);

    // The teacher logs in with the slip and lands on their phone pages.
    let (teacher, home) = log_in(&app, "dilnoza.k", &password).await;
    assert_eq!(home, "/t");
    assert_eq!(
        app.get("/t/groups", Some(&teacher)).await.status,
        StatusCode::OK
    );

    // They pick their own password: the made-up one is forgotten, the slip has nothing to show.
    let changed = app
        .post(
            "/account/password",
            &[
                ("current", &password),
                ("password", "my-own-1"),
                ("password2", "my-own-1"),
            ],
            Some(&teacher),
        )
        .await;
    assert_eq!(changed.status, StatusCode::SEE_OTHER, "{}", changed.body);
    assert_eq!(login_of(&app, "teacher_id", c.dilnoza).await.1, None);
    let slip = app
        .get(
            &format!("/settings/teachers/{}/slip", c.dilnoza),
            Some(&owner),
        )
        .await;
    assert!(!slip.body.contains(&password));
    assert!(slip.body.contains("own password") || slip.body.contains("o'z parol"));
    log_in(&app, "dilnoza.k", "my-own-1").await;

    // Forgotten: the owner makes a new one; the teacher's phone is logged out.
    app.post(
        &format!("/settings/teachers/{}/new-password", c.dilnoza),
        &[],
        Some(&owner),
    )
    .await;
    let fresh = login_of(&app, "teacher_id", c.dilnoza).await.1.unwrap();
    assert_ne!(fresh, password);
    assert_eq!(app.get("/t", Some(&teacher)).await.location(), "/login");
    let old = app
        .post(
            "/login",
            &[("login", "dilnoza.k"), ("password", "my-own-1")],
            None,
        )
        .await;
    assert!(old.session_cookie().is_none());
    log_in(&app, "dilnoza.k", &fresh).await;
}

#[tokio::test]
async fn new_students_get_a_login_and_see_only_their_own_page() {
    let (app, owner) = TestApp::with_owner().await;
    let c = centre(&app).await;
    let added = app
        .post(
            "/students/new",
            &[
                ("full_name", "Aziza Karimova"),
                ("phone", ""),
                ("parent_name", ""),
                ("parent_phone", ""),
                ("note", ""),
            ],
            Some(&owner),
        )
        .await;
    let id: i64 = added
        .location()
        .trim_start_matches("/students/")
        .split('?')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let (login, password) = login_of(&app, "student_id", id).await;
    assert_eq!(login, "aziza.k");
    let password = password.unwrap();
    // The card shows the login and a slip to print.
    let card = app.get(&format!("/students/{id}"), Some(&owner)).await;
    assert!(card.body.contains("aziza.k") && card.body.contains(&format!("/students/{id}/slip")));

    // Put her into group A, then log in as her (or her parent).
    let enrol_day = crate::format::iso_date(app.state.now().date());
    app.post(
        &format!("/students/{id}/enrol"),
        &[
            ("group_id", &c.group_a.to_string()),
            ("joined_on", &enrol_day),
        ],
        Some(&owner),
    )
    .await;
    let (student, home) = log_in(&app, "aziza.k", &password).await;
    assert_eq!(home, "/me");
    let page = app.get("/me", Some(&student)).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("Aziza Karimova"));
    assert!(
        page.body.contains("Dilnoza Karimova"),
        "her group's teacher"
    );
    assert!(!page.body.contains("Ali Valiyev"), "never another student");

    // Nothing of the desk or the teachers' pages.
    assert_eq!(
        app.get("/dashboard", Some(&student)).await.location(),
        "/me"
    );
    for path in [
        "/students".to_owned(),
        format!("/students/{}", c.ali),
        "/money".to_owned(),
        "/attendance".to_owned(),
        "/settings".to_owned(),
        "/groups".to_owned(),
        "/t".to_owned(),
        "/t/groups".to_owned(),
        format!("/groups/{}/slips", c.group_a),
    ] {
        assert_eq!(
            app.get(&path, Some(&student)).await.status,
            StatusCode::FORBIDDEN,
            "{path}"
        );
    }
    let pay = app
        .post(
            &format!("/t/pay/{}", enrollment_of(&app, c.ali).await),
            &[("amount", "1000"), ("method", "cash")],
            Some(&student),
        )
        .await;
    assert_eq!(pay.status, StatusCode::FORBIDDEN);
    // The Users tab stays about staff.
    let users = app.get("/settings/users", Some(&owner)).await;
    assert!(!users.body.contains("aziza.k"));
}

#[tokio::test]
async fn logins_for_everyone_and_a_groups_slips() {
    let (app, owner) = TestApp::with_owner().await;
    let c = centre(&app).await;
    let list = app.get("/students", Some(&owner)).await;
    assert!(
        list.body.contains("action=\"/students/logins\""),
        "3 students without a login"
    );

    let made = app.post("/students/logins", &[], Some(&owner)).await;
    assert_eq!(made.location(), "/students?ok=notice.logins_made");
    let ali = login_of(&app, "student_id", c.ali).await;
    let other = login_of(&app, "student_id", c.other).await;
    assert_eq!(ali.0, "ali.v");
    assert!(
        !app.get("/students", Some(&owner))
            .await
            .body
            .contains("action=\"/students/logins\"")
    );

    // Group A's slips: Ali and Vali, not Other from group B.
    let slips = app
        .get(&format!("/groups/{}/slips", c.group_a), Some(&owner))
        .await;
    assert_eq!(slips.status, StatusCode::OK);
    assert!(slips.body.contains("Ali Valiyev") && slips.body.contains(&ali.1.unwrap()));
    assert!(slips.body.contains("Vali Aliyev"));
    assert!(!slips.body.contains("Other Kid") && !slips.body.contains(&other.1.unwrap()));
    assert_eq!(slips.body.matches("class=\"slip\"").count(), 2);

    // Reception may print them too; a teacher may not.
    app.add_user("desk", "secret1", crate::auth::Role::Reception)
        .await;
    let desk = app.login("desk", "secret1").await;
    assert_eq!(
        app.get(&format!("/groups/{}/slips", c.group_a), Some(&desk))
            .await
            .status,
        StatusCode::OK
    );
    app.post(
        &format!("/settings/teachers/{}/login", c.dilnoza),
        &[],
        Some(&owner),
    )
    .await;
    let (login, password) = login_of(&app, "teacher_id", c.dilnoza).await;
    let (teacher, _) = log_in(&app, &login, &password.unwrap()).await;
    assert_eq!(
        app.get(&format!("/groups/{}/slips", c.group_a), Some(&teacher))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn archived_students_cannot_log_in_until_restored() {
    let (app, owner) = TestApp::with_owner().await;
    let c = centre(&app).await;
    app.post("/students/logins", &[], Some(&owner)).await;
    let (login, password) = login_of(&app, "student_id", c.ali).await;
    let password = password.unwrap();
    let (cookie, _) = log_in(&app, &login, &password).await;

    app.post(&format!("/students/{}/archive", c.ali), &[], Some(&owner))
        .await;
    assert_eq!(app.get("/me", Some(&cookie)).await.location(), "/login");
    let refused = app
        .post(
            "/login",
            &[("login", &login), ("password", &password)],
            None,
        )
        .await;
    assert!(refused.session_cookie().is_none());

    app.post(&format!("/students/{}/restore", c.ali), &[], Some(&owner))
        .await;
    log_in(&app, &login, &password).await;

    // The desk can also turn a login off and on.
    app.post(
        &format!("/students/{}/login-active", c.ali),
        &[("active", "0")],
        Some(&owner),
    )
    .await;
    assert!(
        app.post(
            "/login",
            &[("login", &login), ("password", &password)],
            None
        )
        .await
        .session_cookie()
        .is_none()
    );
    app.post(
        &format!("/students/{}/login-active", c.ali),
        &[("active", "1")],
        Some(&owner),
    )
    .await;
    log_in(&app, &login, &password).await;
}

#[tokio::test]
async fn the_owner_gives_a_teacher_a_group_when_they_are_free() {
    let (app, owner) = TestApp::with_owner().await;
    let c = centre(&app).await;
    let page = app
        .get(&format!("/settings/teachers/{}", c.jasur), Some(&owner))
        .await;
    assert!(page.body.contains(">B</a>"), "Jasur's own group is listed");

    // Group A meets at the same time as Jasur's group B: refused, nothing changes.
    let clash = app
        .post(
            &format!("/settings/teachers/{}/groups", c.jasur),
            &[("group_id", &c.group_a.to_string())],
            Some(&owner),
        )
        .await;
    assert_eq!(clash.status, StatusCode::OK);
    assert!(clash.body.contains("class=\"alert error\"") || clash.body.contains("errors"));
    let teacher_of_a: i64 = sqlx::query_scalar("SELECT teacher_id FROM study_groups WHERE id = ?")
        .bind(c.group_a)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(teacher_of_a, c.dilnoza);

    // Move group B to the afternoon: now Dilnoza is free for it.
    exec(
        &app,
        &format!(
            "UPDATE study_groups SET start_minute = 900 WHERE id = {}",
            c.group_b
        ),
    )
    .await;
    let given = app
        .post(
            &format!("/settings/teachers/{}/groups", c.dilnoza),
            &[("group_id", &c.group_b.to_string())],
            Some(&owner),
        )
        .await;
    assert_eq!(
        given.location(),
        format!("/settings/teachers/{}?ok=notice.group_given", c.dilnoza)
    );
    let teacher_of_b: i64 = sqlx::query_scalar("SELECT teacher_id FROM study_groups WHERE id = ?")
        .bind(c.group_b)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(teacher_of_b, c.dilnoza);
    let bad = app
        .post(
            &format!("/settings/teachers/{}/groups", c.dilnoza),
            &[("group_id", "x")],
            Some(&owner),
        )
        .await;
    assert!(bad.location().contains("err=notice.pick_group"));
}

#[tokio::test]
async fn teachers_record_payments_only_for_their_own_groups() {
    let (app, owner) = TestApp::with_owner().await;
    let c = centre(&app).await;
    app.post(
        &format!("/settings/teachers/{}/login", c.dilnoza),
        &[],
        Some(&owner),
    )
    .await;
    let (login, password) = login_of(&app, "teacher_id", c.dilnoza).await;
    let (teacher, _) = log_in(&app, &login, &password.unwrap()).await;

    // Their group page: Ali owes this month's fee, and there is a Paid form for him.
    let ali_enrollment = enrollment_of(&app, c.ali).await;
    let page = app.get("/t/groups", Some(&teacher)).await;
    assert!(page.body.contains("Ali Valiyev"));
    assert!(
        page.body
            .contains(&format!("action=\"/t/pay/{ali_enrollment}\""))
    );
    assert!(!page.body.contains("Other Kid"));

    let paid = app
        .post(
            &format!("/t/pay/{ali_enrollment}"),
            &[("amount", "400 000"), ("method", "cash")],
            Some(&teacher),
        )
        .await;
    assert_eq!(paid.location(), "/t/groups?ok=notice.payment_taken");
    let (amount, taken_by): (i64, String) = sqlx::query_as(
        "SELECT p.amount, u.login FROM payments p JOIN users u ON u.id = p.taken_by
         WHERE p.enrollment_id = ?",
    )
    .bind(ali_enrollment)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!((amount, taken_by.as_str()), (400_000, "dilnoza.k"));
    let page = app.get("/t/groups", Some(&teacher)).await;
    assert!(
        page.body.contains("400"),
        "what they took today, to hand over"
    );
    // The desk sees it on the day's cash, under the teacher's name.
    let cash = app.get("/money", Some(&owner)).await;
    assert!(cash.body.contains("Dilnoza Karimova"));

    // Not for another teacher's group, and no silly amounts.
    let other = app
        .post(
            &format!("/t/pay/{}", enrollment_of(&app, c.other).await),
            &[("amount", "1000"), ("method", "cash")],
            Some(&teacher),
        )
        .await;
    assert_eq!(other.status, StatusCode::FORBIDDEN);
    for amount in ["0", "-5", "abc", "99 000 000"] {
        let wrong = app
            .post(
                &format!("/t/pay/{ali_enrollment}"),
                &[("amount", amount), ("method", "cash")],
                Some(&teacher),
            )
            .await;
        assert!(
            wrong.location().contains("err=notice.teacher_pay_invalid"),
            "{amount}"
        );
    }

    // The owner turns it off: no form, and the address refuses.
    let settings = app.get("/settings", Some(&owner)).await;
    assert!(
        settings
            .body
            .contains("name=\"teachers_take_payments\" checked")
    );
    app.post(
        "/settings",
        &[
            ("centre_name", "Ziyo"),
            ("language", "en"),
            ("currency", "so'm"),
            ("rounding_step", "1000"),
        ],
        Some(&owner),
    )
    .await;
    let page = app.get("/t/groups", Some(&teacher)).await;
    assert!(!page.body.contains("/t/pay/"));
    let refused = app
        .post(
            &format!("/t/pay/{ali_enrollment}"),
            &[("amount", "1000"), ("method", "cash")],
            Some(&teacher),
        )
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
}
