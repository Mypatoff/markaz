# Markaz

Learning centre manager (students, groups, attendance, monthly fees). Runs on the reception PC; teachers
use it from phones on the same Wi-Fi. Full spec: SPEC.md (read only the sections a task needs).

## Stack
Rust 2024. axum 0.8 + tokio, askama 0.16 templates (`templates/`), sqlx 0.9 with SQLite and embedded
migrations (`migrations/`), argon2, rust-embed for `static/`. Plain CSS and a little vanilla JS.
UI languages in `i18n/{uz,ru,en}.json`.

## Layout
- `src/main.rs` starts everything; `src/lib.rs` builds the router (`app()`), so tests can use it.
- `src/auth.rs` login, sessions, role extractors (`CurrentUser`, `RequireOwner`, `RequireStaff`,
  `RequireTeacher`, `RequireStudent`). A handler taking a bare `CurrentUser` must decide what each
  role may see itself: a student's login must never reach a desk page.
- Made-up passwords are kept readable in `users.starter_password` (for reprinting slips) and have no
  hash; check passwords only with `auth::password_ok`, never `verify_password` directly.
- `src/web/` request handlers, one file per area. `src/store/` database queries, one file per table group.
- Pure logic lives in its own modules without database access, with unit tests: `schedule.rs`
  (weekdays, clashes), `format.rs` (money, dates, phones), `billing.rs` (fee rules).
- `telegram.rs`: the bot (codes, `/start`, messages, daily jobs, outbox sender). Anything that should
  reach a parent goes through `store::telegram::enqueue` with a dedupe key, never straight to the API;
  tests use `send_waiting` with a fake send function.
- `money.rs` uses billing + the database: `ensure_charges` (idempotent, call it before showing money)
  and `recalculate` (after leaving / moving / archiving / a discount change).
- Template helpers are methods on `Page` (`p.money(..)`, `p.date(..)`, `p.days(..)`); askama passes
  their arguments by reference, so they take `&i64`, `&Date`.
- After a POST, redirect with `redirect_ok(path, "key")` / `redirect_err`, which shows `notice.<key>`.
- Template-struct methods can be called bare in templates (`{% if is_cancelled() %}`); a method's result
  is passed by value, a field by reference, so wrap such calls in a template-struct method if needed.
- `src/testing.rs` test helpers: an app on a fresh in-memory database, requests with cookies.

## Rules
- Work only on the current phase. Do not start the next phase.
- Keep code simple and readable; the owner is learning Rust.
- Money is whole so'm in `i64`; never floats. Billing logic must have tests.
- A schema change always ships with a new migration file in the same change; never edit a migration
  that has been released.
- Every user-visible text goes through i18n with a key in all three languages (a test checks this).
- Every page that changes data is a POST behind the right role extractor.
- If the same error happens twice, stop and explain instead of retrying.
- At the end of a phase: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`,
  click through the app, then a short summary (max 10 lines) and how to test by hand; update Progress.

## Dev
- `cargo run` serves on http://127.0.0.1:8090 (all interfaces, port `MARKAZ_PORT`), data in
  `~/.local/share/markaz` (`MARKAZ_DATA_DIR`), opens the browser unless `MARKAZ_NO_BROWSER=1`.
- Windows builds come from GitHub Actions (`.github/workflows/ci.yml`); this machine has no Windows target.
  `src/tray.rs`, the Windows parts of `src/desktop.rs` and `build.rs` (icon resource) only compile
  there: push a branch and read the "Test (windows-latest)" job.
- Releases: `.github/workflows/release.yml` (tag `vX.Y.Z` = Cargo.toml version, or a manual run for an
  artifact only). Update "New in this version" in `docs/release-notes.md` first: it is the page's text. The updater reads `github.com/<repo>/releases/latest`, so keep the asset names
  `Markaz-Setup.exe` and `SHA256SUMS.txt`.
- Inline `style="..."` attributes are blocked by the Content-Security-Policy; size things with CSS
  classes or SVG attributes (the income chart is an SVG drawn in `templates/reports/income.html`).
- A migration that rebuilds a table starts with `-- no-transaction` and turns foreign keys off
  itself (see `migrations/0008_logins.sql`). `build.rs` makes cargo rebuild when a migration changes.
- `cargo test` and clippy do not rebuild the program: run `cargo build` before trying it by hand.
- The in-memory test database cannot be backed up with `VACUUM INTO` (it copies into memory); backup
  tests use a real file in a temp folder.

## Progress
- [x] Phase 1: skeleton, database, languages, owner setup, login/logout, roles, settings
- [x] Phase 2: courses, rooms, teachers, users, groups + conflict check, students, enrolment, timetable, daily backup
- [x] Phase 3: attendance, days off, teacher phone pages, LAN address + QR
- [x] Phase 4: charges + proration, payments + receipt, cancel/refund/adjustment, debtors, cash today
- [x] Phase 5: dashboard, reports, teacher pay, Excel export/import
- [x] Phase 6: window + tray, single instance, backups page, password reset, updater, installer, release
- [x] Phase 7: Telegram bot
- [x] After 7: the public website at `/` (Settings > Website); the desk's start page moved to `/dashboard`
- [x] Website sections (why us, results, reviews, questions, trial-lesson band) with sample text in
      `site.sample.*` until the centre writes its own
- [x] Website redesign: own stylesheet `static/site.css` (never style.css) and a sliding banner of the
      "why us" items (`static/site.js`, pictures in `templates/public/art.html`)
- [x] Logins made by the program (`credentials.rs`, `web/logins.rs`, slips on A4), the Student role
      and its page `/me` (`web/me.rs`), giving a teacher a group from their page, teachers recording
      payments on their phones (`/t/pay`)
- [x] Ready for any centre: logo, banner photos and website colour (`store/images.rs`, pictures in
      the database), the owner's "Getting started" list, `docs/NEW-CENTRE.md`; release pages take
      their text from `docs/release-notes.md`
