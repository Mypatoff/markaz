//! Importing students from an Excel file (owner): download the template, upload the filled file,
//! check the preview (each row OK or with its problems), then add the good rows.
//!
//! Columns, in this order, the first row being the headers: full name, phone, parent's name,
//! parent's phone, group (optional, by name), first day in the group (optional, today if empty).

use std::collections::HashSet;
use std::io::Cursor;

use askama::Template;
use axum::extract::{Form, Multipart, State};
use axum::response::Response;
use calamine::{Data, Reader};
use serde::{Deserialize, Serialize};
use time::{Date, Duration, Month};

use super::excel::{self, Cell, Sheet};
use super::students::enrol_student;
use super::{Page, render};
use crate::auth::{CurrentUser, RequireOwner};
use crate::error::AppResult;
use crate::format;
use crate::i18n::{self, Lang};
use crate::state::AppState;
use crate::store::groups::{Filter, Group, GroupStatus};
use crate::store::students::StudentInput;
use crate::{audit, store};

/// The most rows one file may have.
pub const MAX_ROWS: usize = 2000;
/// The largest file accepted (5 MB is thousands of rows).
pub const MAX_FILE_BYTES: usize = 5 * 1024 * 1024;

/// One row of the file, as text.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ImportRow {
    /// The row number in the file, for the messages.
    pub line: usize,
    pub full_name: String,
    pub phone: String,
    pub parent_name: String,
    pub parent_phone: String,
    pub group: String,
    pub first_day: String,
}

/// A row after checking: what will be saved, or why not.
pub struct CheckedRow {
    pub row: ImportRow,
    /// i18n keys of the problems; empty when the row is fine.
    pub problems: Vec<&'static str>,
    pub group_id: Option<i64>,
    pub first_day: Option<Date>,
}

impl CheckedRow {
    pub fn is_ok(&self) -> bool {
        self.problems.is_empty()
    }
}

// ---------------------------------------------------------------------------------- reading the file

/// Excel stores dates as days since 30 December 1899.
fn excel_serial_to_date(serial: f64) -> Option<Date> {
    let base = Date::from_calendar_date(1899, Month::December, 30).ok()?;
    let days = serial.floor();
    if !(0.0..200_000.0).contains(&days) {
        return None;
    }
    base.checked_add(Duration::days(days as i64))
}

/// A cell as text: numbers without ".0" (phone numbers are often stored as numbers), dates as
/// `YYYY-MM-DD`.
fn cell_text(cell: &Data) -> String {
    match cell {
        Data::String(s) => s.trim().to_owned(),
        Data::Int(i) => i.to_string(),
        Data::Float(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{}", *f as i64),
        Data::Float(f) => f.to_string(),
        Data::DateTime(dt) => excel_serial_to_date(dt.as_f64())
            .map(format::iso_date)
            .unwrap_or_default(),
        Data::DateTimeIso(s) => s.chars().take(10).collect(),
        Data::Bool(_) | Data::Error(_) | Data::DurationIso(_) | Data::Empty => String::new(),
    }
}

/// The rows of the first sheet, without the header row and without empty rows.
pub fn read_rows(bytes: &[u8]) -> Result<Vec<ImportRow>, &'static str> {
    let mut book = calamine::open_workbook_auto_from_rs(Cursor::new(bytes.to_vec()))
        .map_err(|_| "import.err_not_excel")?;
    let range = book
        .worksheet_range_at(0)
        .ok_or("import.err_empty")?
        .map_err(|_| "import.err_not_excel")?;
    let mut rows = vec![];
    for (i, cells) in range.rows().enumerate().skip(1) {
        let text = |col: usize| cells.get(col).map(cell_text).unwrap_or_default();
        let row = ImportRow {
            line: i + 1,
            full_name: text(0),
            phone: text(1),
            parent_name: text(2),
            parent_phone: text(3),
            group: text(4),
            first_day: text(5),
        };
        let empty = row.full_name.is_empty()
            && row.phone.is_empty()
            && row.parent_phone.is_empty()
            && row.group.is_empty();
        if !empty {
            rows.push(row);
        }
    }
    if rows.is_empty() {
        return Err("import.err_empty");
    }
    if rows.len() > MAX_ROWS {
        return Err("import.err_too_many");
    }
    Ok(rows)
}

/// `2026-12-15` or `15.12.2026`.
fn parse_day(text: &str) -> Option<Date> {
    format::parse_date(text).or_else(|| {
        let mut parts = text.trim().split('.');
        let (d, m, y) = (parts.next()?, parts.next()?, parts.next()?);
        format::parse_date(&format!("{y}-{m:0>2}-{d:0>2}"))
    })
}

/// A key that finds the same student twice: lower-case name + phone digits.
fn same_student_key(name: &str, phone: &str) -> String {
    let digits: String = phone.chars().filter(char::is_ascii_digit).collect();
    format!("{}|{digits}", name.trim().to_lowercase())
}

/// Checks every row. `existing` holds the keys of students already in the program; a row that
/// repeats one (or an earlier row) is a duplicate.
pub fn check_rows(
    rows: Vec<ImportRow>,
    groups: &[Group],
    existing: &HashSet<String>,
    today: Date,
) -> Vec<CheckedRow> {
    let mut seen = existing.clone();
    rows.into_iter()
        .map(|row| {
            let mut problems = vec![];
            let name_len = row.full_name.chars().count();
            if name_len == 0 || name_len > 100 {
                problems.push("import.err_name");
            }
            if format::clean_phone(&row.phone).is_none()
                || format::clean_phone(&row.parent_phone).is_none()
            {
                problems.push("common.err_phone");
            }
            if row.parent_name.chars().count() > 100 {
                problems.push("common.err_too_long");
            }
            let group = if row.group.is_empty() {
                None
            } else {
                let found = groups
                    .iter()
                    .find(|g| g.name.to_lowercase() == row.group.to_lowercase());
                if found.is_none() {
                    problems.push("import.err_group");
                }
                found
            };
            let first_day = if row.first_day.is_empty() {
                Some(today)
            } else {
                parse_day(&row.first_day)
            };
            match (group, first_day) {
                (_, None) => problems.push("import.err_day"),
                (Some(g), Some(day))
                    if day < g.start_date || g.end_date.is_some_and(|end| day > end) =>
                {
                    problems.push("import.err_day_outside")
                }
                _ => {}
            }
            let key = same_student_key(&row.full_name, &row.phone);
            if !seen.insert(key) {
                problems.push("import.err_duplicate");
            }
            CheckedRow {
                group_id: group.map(|g| g.id),
                first_day,
                problems,
                row,
            }
        })
        .collect()
}

async fn active_groups(state: &AppState, today: Date) -> AppResult<Vec<Group>> {
    let filter = Filter {
        status: Some(GroupStatus::Active),
        ..Filter::default()
    };
    Ok(store::groups::list(&state.db, &filter, today).await?)
}

async fn existing_keys(state: &AppState, today: Date) -> AppResult<HashSet<String>> {
    let mut keys = HashSet::new();
    for archived in [false, true] {
        for s in store::students::search(&state.db, "", archived, today).await? {
            keys.insert(same_student_key(&s.full_name, &s.phone));
        }
    }
    Ok(keys)
}

// ---------------------------------------------------------------------------------- pages

#[derive(Template)]
#[template(path = "students/import.html")]
struct ImportPage {
    p: Page,
    error: Option<&'static str>,
}

pub async fn form(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
) -> AppResult<Response> {
    let p = Page::for_user(&state, &user, "students", "/students/import").await?;
    render(ImportPage { p, error: None })
}

/// An Excel file with the header row and one example row.
pub async fn template(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
) -> AppResult<Response> {
    let lang = user.language;
    let t = |key: &str| i18n::get(lang, key).to_owned();
    let today = state.now().date();
    let example_group = active_groups(&state, today)
        .await?
        .first()
        .map(|g| g.name.clone())
        .unwrap_or_default();
    let sheet = Sheet {
        name: t("nav.students"),
        headers: vec![
            t("field.full_name"),
            t("field.phone"),
            t("student.parent_name"),
            t("student.parent_phone"),
            t("group.name"),
            t("student.first_day"),
        ],
        rows: vec![vec![
            Cell::Text("Karimov Alisher".to_owned()),
            Cell::Text("+998 90 123 45 67".to_owned()),
            Cell::Text("Karimova Dilfuza".to_owned()),
            Cell::Text("+998 93 765 43 21".to_owned()),
            Cell::Text(example_group),
            Cell::Text(format::date(today)),
        ]],
    };
    let bytes = excel::workbook(&[sheet])?;
    Ok(excel::download(bytes, "students-template.xlsx"))
}

pub struct PreviewRow {
    pub line: usize,
    pub full_name: String,
    pub phone: String,
    pub parent_phone: String,
    pub group: String,
    pub first_day: String,
    pub problems: Vec<&'static str>,
}

#[derive(Template)]
#[template(path = "students/import_preview.html")]
struct PreviewPage {
    p: Page,
    rows: Vec<PreviewRow>,
    good: usize,
    bad: usize,
    /// The good rows as JSON, sent back by the confirm form (and checked again there).
    data: String,
}

fn preview_rows(lang: Lang, checked: &[CheckedRow]) -> Vec<PreviewRow> {
    checked
        .iter()
        .map(|c| PreviewRow {
            line: c.row.line,
            full_name: c.row.full_name.clone(),
            phone: c.row.phone.clone(),
            parent_phone: c.row.parent_phone.clone(),
            group: c.row.group.clone(),
            first_day: c
                .first_day
                .map(format::date)
                .unwrap_or_else(|| c.row.first_day.clone()),
            problems: c.problems.iter().map(|k| i18n::get(lang, k)).collect(),
        })
        .collect()
}

/// Reads the uploaded file and shows what would be added.
pub async fn upload(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    mut multipart: Multipart,
) -> AppResult<Response> {
    let p = Page::for_user(&state, &user, "students", "/students/import").await?;
    let mut bytes = None;
    while let Ok(Some(field)) = multipart.next_field().await {
        if field.name() == Some("file") {
            bytes = field.bytes().await.ok();
            break;
        }
    }
    let rows = match bytes {
        Some(b) if !b.is_empty() => read_rows(&b),
        _ => Err("import.err_no_file"),
    };
    let rows = match rows {
        Ok(rows) => rows,
        Err(key) => {
            return render(ImportPage {
                p,
                error: Some(key),
            });
        }
    };
    let groups = active_groups(&state, p.today).await?;
    let existing = existing_keys(&state, p.today).await?;
    let checked = check_rows(rows, &groups, &existing, p.today);
    let good: Vec<&ImportRow> = checked
        .iter()
        .filter(|c| c.is_ok())
        .map(|c| &c.row)
        .collect();
    let data = serde_json::to_string(&good)?;
    let good = good.len();
    render(PreviewPage {
        rows: preview_rows(p.lang, &checked),
        bad: checked.len() - good,
        good,
        data,
        p,
    })
}

#[derive(Deserialize)]
pub struct ConfirmForm {
    data: String,
}

#[derive(Template)]
#[template(path = "students/import_done.html")]
struct DonePage {
    p: Page,
    added: usize,
    enrolled: usize,
    skipped: Vec<PreviewRow>,
}

/// Adds the rows of the preview, checking them again (the database may have changed meanwhile).
pub async fn confirm(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Form(form): Form<ConfirmForm>,
) -> AppResult<Response> {
    let p = Page::for_user(&state, &user, "students", "/students/import").await?;
    let Ok(rows) = serde_json::from_str::<Vec<ImportRow>>(&form.data) else {
        return render(ImportPage {
            p,
            error: Some("import.err_empty"),
        });
    };
    if rows.is_empty() || rows.len() > MAX_ROWS {
        return render(ImportPage {
            p,
            error: Some("import.err_empty"),
        });
    }
    let groups = active_groups(&state, p.today).await?;
    let existing = existing_keys(&state, p.today).await?;
    let checked = check_rows(rows, &groups, &existing, p.today);
    let (added, enrolled, skipped) = add_rows(&state, &user, &checked).await?;
    audit::record(
        &state.db,
        state.now_unix(),
        Some(user.id),
        "students.imported",
        &format!("{added} added, {enrolled} put into groups"),
    )
    .await?;
    let skipped = preview_rows(p.lang, &skipped);
    render(DonePage {
        p,
        added,
        enrolled,
        skipped,
    })
}

/// Saves the good rows; returns (students added, enrolments made, rows not added).
async fn add_rows(
    state: &AppState,
    user: &CurrentUser,
    checked: &[CheckedRow],
) -> AppResult<(usize, usize, Vec<CheckedRow>)> {
    let now = state.now_unix();
    let (mut added, mut enrolled, mut skipped) = (0, 0, vec![]);
    for c in checked {
        if !c.is_ok() {
            skipped.push(CheckedRow {
                row: c.row.clone(),
                problems: c.problems.clone(),
                group_id: c.group_id,
                first_day: c.first_day,
            });
            continue;
        }
        let phone = format::clean_phone(&c.row.phone).unwrap_or_default();
        let parent_phone = format::clean_phone(&c.row.parent_phone).unwrap_or_default();
        let input = StudentInput {
            full_name: c.row.full_name.trim(),
            phone: &phone,
            parent_name: c.row.parent_name.trim(),
            parent_phone: &parent_phone,
            note: "",
        };
        let student_id = store::students::create(&state.db, &input, now).await?;
        super::logins::make_for_student(state, student_id, input.full_name).await?;
        added += 1;
        if let (Some(group_id), Some(day)) = (c.group_id, c.first_day)
            && enrol_student(state, user, student_id, group_id, day)
                .await?
                .is_ok()
        {
            enrolled += 1;
        }
    }
    Ok((added, enrolled, skipped))
}

#[cfg(test)]
mod tests {
    use time::macros::date;

    use super::*;

    #[test]
    fn excel_dates_and_numbers_become_text() {
        assert_eq!(excel_serial_to_date(46006.0), Some(date!(2025 - 12 - 15)));
        assert_eq!(cell_text(&Data::Float(998_901_234_567.0)), "998901234567");
        assert_eq!(cell_text(&Data::Int(42)), "42");
        assert_eq!(cell_text(&Data::String("  Ali  ".into())), "Ali");
        assert_eq!(cell_text(&Data::Empty), "");
    }

    #[test]
    fn days_in_two_forms() {
        assert_eq!(parse_day("2026-12-15"), Some(date!(2026 - 12 - 15)));
        assert_eq!(parse_day("15.12.2026"), Some(date!(2026 - 12 - 15)));
        assert_eq!(parse_day("5.1.2027"), Some(date!(2027 - 01 - 05)));
        assert_eq!(parse_day("tomorrow"), None);
    }
}
