//! Tests of the phase 6 pages: the health answer a second start looks for, and Settings >
//! Program (backups: make, list, download, upload, restore checks). Restarting itself and
//! updating are not run in tests (`can_restart` is off there).

use axum::http::StatusCode;

use crate::auth::Role;
use crate::testing::TestApp;

#[tokio::test]
async fn health_says_it_is_markaz() {
    let app = TestApp::new().await;
    let health = app.get("/health", None).await;
    assert_eq!(health.status, StatusCode::OK);
    assert_eq!(health.body, format!("markaz {}", env!("CARGO_PKG_VERSION")));
}

#[tokio::test]
async fn the_program_tab_is_for_the_owner() {
    let (app, owner) = TestApp::with_owner().await;
    app.add_user("desk", "secret1", Role::Reception).await;
    let desk = app.login("desk", "secret1").await;
    assert_eq!(
        app.get("/settings/program", Some(&desk)).await.status,
        StatusCode::FORBIDDEN
    );
    let r = app.post("/settings/backups/now", &[], Some(&desk)).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let page = app.get("/settings/program", Some(&owner)).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains(env!("CARGO_PKG_VERSION")));
    assert!(page.body.contains("No backups yet."));
    assert!(page.body.contains("reset-password"));
}

#[tokio::test]
async fn backups_are_made_listed_and_downloaded() {
    let (app, owner) = TestApp::with_owner().await;
    // The in-memory test database cannot be copied with VACUUM INTO; put a real backup file in
    // the folder instead (made from a file database, as the program does).
    let source_dir = tempfile::tempdir().unwrap();
    let source = crate::db::open(&source_dir.path().join("markaz.db"))
        .await
        .unwrap();
    sqlx::query("INSERT INTO settings (id, centre_name) VALUES (1, 'Old')")
        .execute(&source)
        .await
        .unwrap();
    let name =
        crate::backup::backup_now(&source, &app.state.backups_dir(), app.state.now(), "manual")
            .await
            .unwrap();

    let page = app.get("/settings/program", Some(&owner)).await;
    assert!(page.body.contains(&name), "{}", page.body);
    let (status, headers, bytes) = app
        .get_bytes(&format!("/settings/backups/file/{name}"), &owner)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        headers["content-disposition"]
            .to_str()
            .unwrap()
            .contains(&name)
    );
    assert!(bytes.starts_with(b"SQLite format 3\0"));

    // Names that are not backups (or try to leave the folder) are not found.
    for bad in ["markaz.db", "..%2Fmarkaz.db", "markaz-x.txt"] {
        let (status, _, _) = app
            .get_bytes(&format!("/settings/backups/file/{bad}"), &owner)
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{bad}");
    }

    // An uploaded copy is checked: rubbish is refused, a real backup is added.
    let junk = app
        .post_file(
            "/settings/backups/upload",
            "file",
            b"not a database",
            Some(&owner),
        )
        .await;
    assert!(junk.location().ends_with("err=notice.backup_not_usable"));
    let real = app
        .post_file("/settings/backups/upload", "file", &bytes, Some(&owner))
        .await;
    assert!(
        real.location().ends_with("ok=notice.backup_uploaded"),
        "{}",
        real.location()
    );
    assert_eq!(
        crate::backup::list(&app.state.backups_dir()).unwrap().len(),
        2
    );
}

#[tokio::test]
async fn restoring_asks_for_confirmation_and_checks_the_file() {
    let (app, owner) = TestApp::with_owner().await;
    let dir = app.state.backups_dir();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("markaz-2026-01-01.db"), "not a database").unwrap();

    let r = app
        .post(
            "/settings/backups/restore",
            &[("name", "markaz-2026-01-01.db")],
            Some(&owner),
        )
        .await;
    assert!(r.location().ends_with("err=notice.restore_needs_confirm"));
    let r = app
        .post(
            "/settings/backups/restore",
            &[("name", "markaz-2026-01-01.db"), ("confirm", "on")],
            Some(&owner),
        )
        .await;
    assert!(r.location().ends_with("err=notice.backup_not_usable"));
    let r = app
        .post(
            "/settings/backups/restore",
            &[("name", "../markaz.db"), ("confirm", "on")],
            Some(&owner),
        )
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // A good backup gets as far as restarting, which tests do not do.
    let source_dir = tempfile::tempdir().unwrap();
    let source = crate::db::open(&source_dir.path().join("markaz.db"))
        .await
        .unwrap();
    sqlx::query("INSERT INTO settings (id, centre_name) VALUES (1, 'Old')")
        .execute(&source)
        .await
        .unwrap();
    let name = crate::backup::backup_now(&source, &dir, app.state.now(), "manual")
        .await
        .unwrap();
    let r = app
        .post(
            "/settings/backups/restore",
            &[("name", &name), ("confirm", "on")],
            Some(&owner),
        )
        .await;
    assert!(
        r.location().ends_with("err=notice.restart_not_possible"),
        "{}",
        r.location()
    );
}

#[tokio::test]
async fn updating_is_refused_where_the_program_cannot_restart() {
    let (app, owner) = TestApp::with_owner().await;
    let r = app
        .post("/settings/program/update", &[], Some(&owner))
        .await;
    assert!(r.location().ends_with("err=notice.update_windows_only"));
}
