//! Tests of the phase 5 pages: the dashboard, the owner's reports and teacher pay, Excel
//! downloads (read back with the same library the import uses), and importing students.

use std::io::Cursor;

use axum::http::StatusCode;
use calamine::{Data, Reader};
use rust_xlsxwriter::Workbook;

use crate::auth::Role;
use crate::format::iso_date;
use crate::testing::TestApp;

/// Two teachers (40% and 50 000 per lesson), each with one group meeting every day:
/// A (teacher 1, 400 000) with Ali, B (teacher 2, 300 000) with Vali. Returns the reception cookie.
struct Centre {
    app: TestApp,
    owner: String,
    desk: String,
    group_b: i64,
    ali: (i64, i64),
    vali: (i64, i64),
}

async fn centre() -> Centre {
    let (app, owner) = TestApp::with_owner().await;
    let today = app.state.now().date();
    let db = &app.state.db;
    for sql in [
        "INSERT INTO courses (name, default_price) VALUES ('English', 400000)",
        "INSERT INTO rooms (name) VALUES ('Room 1')",
        "INSERT INTO rooms (name) VALUES ('Room 2')",
        "INSERT INTO teachers (full_name, pay_kind, pay_value, created_at) VALUES ('Dilnoza', 'percent', 40, 0)",
        "INSERT INTO teachers (full_name, pay_kind, pay_value, created_at) VALUES ('Jasur', 'per_lesson', 50000, 0)",
    ] {
        sqlx::query(sql).execute(db).await.unwrap();
    }
    let mut ids = vec![];
    for (name, teacher, room, price, student) in
        [("A", 1, 1, 400_000, "Ali"), ("B", 2, 2, 300_000, "Vali")]
    {
        let group = sqlx::query(
            "INSERT INTO study_groups (name, course_id, teacher_id, room_id, monthly_price, weekdays,
                 start_minute, length_minutes, start_date, created_at)
             VALUES (?, 1, ?, ?, ?, 127, 540, 90, ?, 0)",
        )
        .bind(name)
        .bind(teacher)
        .bind(room)
        .bind(price)
        .bind(today - time::Duration::days(400))
        .execute(db)
        .await
        .unwrap()
        .last_insert_rowid();
        let student = sqlx::query(
            "INSERT INTO students (full_name, phone, search_key, created_at) VALUES (?, '+998 90 111 22 33', ?, 0)",
        )
        .bind(student)
        .bind(student.to_lowercase())
        .execute(db)
        .await
        .unwrap()
        .last_insert_rowid();
        let enrollment = sqlx::query(
            "INSERT INTO enrollments (student_id, group_id, joined_on, created_at) VALUES (?, ?, ?, 0)",
        )
        .bind(student)
        .bind(group)
        .bind(today - time::Duration::days(400))
        .execute(db)
        .await
        .unwrap()
        .last_insert_rowid();
        ids.push((group, student, enrollment));
    }
    app.add_user("desk", "secret1", Role::Reception).await;
    let desk = app.login("desk", "secret1").await;
    Centre {
        group_b: ids[1].0,
        ali: (ids[0].1, ids[0].2),
        vali: (ids[1].1, ids[1].2),
        app,
        owner,
        desk,
    }
}

impl Centre {
    async fn pay(&self, (student, enrollment): (i64, i64), amount: &str) {
        let r = self
            .app
            .post(
                &format!("/students/{student}/pay"),
                &[
                    ("enrollment_id", &enrollment.to_string()),
                    ("amount", amount),
                    ("method", "cash"),
                    ("note", ""),
                ],
                Some(&self.desk),
            )
            .await;
        assert!(
            r.location().contains("ok=notice.payment_taken"),
            "{}",
            r.body
        );
    }
}

fn read_xlsx(bytes: &[u8]) -> Vec<(String, Vec<Vec<String>>)> {
    let mut book = calamine::open_workbook_auto_from_rs(Cursor::new(bytes.to_vec())).unwrap();
    let names = book.sheet_names().to_vec();
    names
        .into_iter()
        .map(|name| {
            let range = book.worksheet_range(&name).unwrap();
            let rows = range
                .rows()
                .map(|r| {
                    r.iter()
                        .map(|c| match c {
                            Data::String(s) => s.clone(),
                            Data::Float(f) => format!("{f}"),
                            other => other.to_string(),
                        })
                        .collect()
                })
                .collect();
            (name, rows)
        })
        .collect()
}

#[tokio::test]
async fn reports_exports_and_import_are_for_the_owner() {
    let c = centre().await;
    for path in [
        "/reports",
        "/reports/pay",
        "/reports/attendance",
        "/reports/students",
        "/reports/export.xlsx",
        "/export/students.xlsx",
        "/export/debtors.xlsx",
        "/export/payments.xlsx",
        "/students/import",
        "/students/import/template.xlsx",
    ] {
        assert_eq!(
            c.app.get(path, Some(&c.desk)).await.status,
            StatusCode::FORBIDDEN,
            "{path}"
        );
        assert_eq!(
            c.app.get(path, Some(&c.owner)).await.status,
            StatusCode::OK,
            "{path}"
        );
    }
}

#[tokio::test]
async fn income_and_teacher_pay_for_the_month() {
    let c = centre().await;
    c.pay(c.ali, "400000").await;
    c.pay(c.vali, "300000").await;
    // One lesson of group B held today (teacher 2 is paid per lesson).
    let today = c.app.state.now().date();
    let url = format!("/attendance/{}/{}", c.group_b, iso_date(today));
    c.app
        .post(
            &url,
            &[(&format!("m{}", c.vali.0), "present")],
            Some(&c.desk),
        )
        .await;

    let income = c.app.get("/reports", Some(&c.owner)).await;
    assert!(
        income.body.contains("700\u{a0}000"),
        "total income: {}",
        income.body
    );
    assert!(income.body.contains("<svg class=\"chart\""));
    assert!(
        income.body.contains("<title>"),
        "every bar has a hover title"
    );

    let pay = c.app.get("/reports/pay", Some(&c.owner)).await;
    // Dilnoza: 40% of 400 000; Jasur: 1 lesson x 50 000.
    assert!(pay.body.contains("160\u{a0}000"), "{}", pay.body);
    assert!(pay.body.contains("40% of payments"));
    assert!(
        pay.body.contains("50\u{a0}000\u{a0}so&#39;m per lesson")
            || pay.body.contains("50\u{a0}000\u{a0}so&#x27;m per lesson"),
        "{}",
        pay.body
    );
    assert!(pay.body.contains("210\u{a0}000"), "the total");

    let attendance = c.app.get("/reports/attendance", Some(&c.owner)).await;
    assert!(attendance.body.contains("100%"));

    let students = c.app.get("/reports/students", Some(&c.owner)).await;
    assert_eq!(students.status, StatusCode::OK);
}

#[tokio::test]
async fn the_dashboard_shows_today_and_money() {
    let c = centre().await;
    c.pay(c.ali, "150000").await;
    let owner = c.app.get("/dashboard", Some(&c.owner)).await;
    assert!(owner.body.contains("Cash today"));
    assert!(owner.body.contains("150\u{a0}000"));
    assert!(
        owner.body.contains("Income this month"),
        "the owner sees income"
    );
    assert!(owner.body.contains("Students in groups"));
    let desk = c.app.get("/dashboard", Some(&c.desk)).await;
    assert!(
        !desk.body.contains("Income this month"),
        "reception does not"
    );
    assert!(desk.body.contains("Lessons today"));
}

#[tokio::test]
async fn excel_downloads_open_and_hold_the_data() {
    let c = centre().await;
    c.pay(c.ali, "100000").await;

    let (status, headers, bytes) = c.app.get_bytes("/export/students.xlsx", &c.owner).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        headers["content-type"]
            .to_str()
            .unwrap()
            .contains("spreadsheetml")
    );
    assert!(
        headers["content-disposition"]
            .to_str()
            .unwrap()
            .contains("attachment; filename=\"students-")
    );
    let sheets = read_xlsx(&bytes);
    let rows = &sheets[0].1;
    assert_eq!(rows[0][0], "Full name");
    assert!(rows.iter().any(|r| r[0] == "Ali"));

    let (_, _, bytes) = c.app.get_bytes("/export/debtors.xlsx", &c.owner).await;
    let debtors = read_xlsx(&bytes);
    assert!(debtors[0].1.iter().any(|r| r[0] == "Vali"));

    let (_, _, bytes) = c.app.get_bytes("/export/payments.xlsx", &c.owner).await;
    let payments = read_xlsx(&bytes);
    assert!(
        payments[0]
            .1
            .iter()
            .any(|r| r.contains(&"Ali".to_owned()) && r.contains(&"100000".to_owned()))
    );

    let (_, _, bytes) = c.app.get_bytes("/reports/export.xlsx", &c.owner).await;
    let report = read_xlsx(&bytes);
    let names: Vec<&str> = report.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        vec!["Income", "Teacher pay", "Attendance", "Students"]
    );
}

/// An Excel file like the template, with these rows under the headers.
fn import_file(rows: &[[&str; 6]]) -> Vec<u8> {
    let mut book = Workbook::new();
    let ws = book.add_worksheet();
    let headers = [
        "Full name",
        "Phone",
        "Parent",
        "Parent phone",
        "Group",
        "First day",
    ];
    for (col, h) in headers.iter().enumerate() {
        ws.write_string(0, col as u16, *h).unwrap();
    }
    for (r, row) in rows.iter().enumerate() {
        for (col, value) in row.iter().enumerate() {
            // Phone numbers typed without spaces are saved by Excel as numbers.
            match value.parse::<f64>() {
                Ok(number) if col == 1 || col == 3 => {
                    ws.write_number(r as u32 + 1, col as u16, number)
                }
                _ => ws.write_string(r as u32 + 1, col as u16, *value),
            }
            .unwrap();
        }
    }
    book.save_to_buffer().unwrap()
}

fn unescape(html: &str) -> String {
    html.replace("&#34;", "\"")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

#[tokio::test]
async fn importing_students_from_excel() {
    let c = centre().await;
    let today = c.app.state.now().date();
    let day = format!(
        "{:02}.{:02}.{}",
        today.day(),
        u8::from(today.month()),
        today.year()
    );
    let file = import_file(&[
        [
            "Malika Tosheva",
            "+998 93 222 33 44",
            "Dilfuza",
            "+998 93 765 43 21",
            "a",
            &day,
        ],
        ["Sardor Rahimov", "", "", "998901234567", "", ""],
        ["Bad Phone", "12", "", "", "", ""],
        ["Ali", "+998 90 111 22 33", "", "", "", ""],
        ["No Group", "", "", "", "Z9", ""],
    ]);

    let preview = c
        .app
        .post_file("/students/import", "file", &file, Some(&c.owner))
        .await;
    assert_eq!(preview.status, StatusCode::OK, "{}", preview.body);
    assert!(preview.body.contains("A phone number has 7 to 15 digits"));
    assert!(
        preview.body.contains("already in the program"),
        "Ali is already there"
    );
    assert!(preview.body.contains("No active group with this name."));
    assert!(preview.body.contains("Add 2 students"), "{}", preview.body);
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM students")
        .fetch_one(&c.app.state.db)
        .await
        .unwrap();
    assert_eq!(count, 2, "nothing is added before confirming");

    let start =
        preview.body.find("name=\"data\" value=\"").unwrap() + "name=\"data\" value=\"".len();
    let end = start + preview.body[start..].find('"').unwrap();
    let data = unescape(&preview.body[start..end]);
    let done = c
        .app
        .post(
            "/students/import/confirm",
            &[("data", &data)],
            Some(&c.owner),
        )
        .await;
    assert_eq!(done.status, StatusCode::OK);
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM students")
        .fetch_one(&c.app.state.db)
        .await
        .unwrap();
    assert_eq!(count, 4);
    let in_group: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM enrollments e JOIN students s ON s.id = e.student_id WHERE s.full_name = 'Malika Tosheva'",
    )
    .fetch_one(&c.app.state.db)
    .await
    .unwrap();
    assert_eq!(
        in_group, 1,
        "the group name matches whatever its letter case"
    );

    // Sending the same rows again adds nobody (they are duplicates now).
    c.app
        .post(
            "/students/import/confirm",
            &[("data", &data)],
            Some(&c.owner),
        )
        .await;
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM students")
        .fetch_one(&c.app.state.db)
        .await
        .unwrap();
    assert_eq!(count, 4);

    // Not an Excel file.
    let junk = c
        .app
        .post_file("/students/import", "file", b"hello", Some(&c.owner))
        .await;
    assert!(junk.body.contains("This is not an Excel file."));
}
