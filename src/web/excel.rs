//! Excel (.xlsx) files: a small helper to turn tables into a workbook, and the owner's downloads
//! of students, debtors and a month's payments.

use axum::extract::{Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use rust_xlsxwriter::{Format, Workbook};
use serde::Deserialize;

use crate::auth::RequireOwner;
use crate::error::AppResult;
use crate::format;
use crate::i18n;
use crate::state::AppState;
use crate::{money, store};

pub enum Cell {
    Text(String),
    /// A sum of money, shown with thousands separators.
    Money(i64),
    Number(i64),
}

/// One worksheet: a bold header row, then the rows.
pub struct Sheet {
    pub name: String,
    pub headers: Vec<String>,
    pub rows: Vec<Vec<Cell>>,
}

/// Excel sheet names: at most 31 characters, none of `[]:*?/\`.
fn sheet_name(name: &str) -> String {
    name.chars()
        .filter(|c| !matches!(c, '[' | ']' | ':' | '*' | '?' | '/' | '\\'))
        .take(31)
        .collect()
}

pub fn workbook(sheets: &[Sheet]) -> anyhow::Result<Vec<u8>> {
    let mut book = Workbook::new();
    let bold = Format::new().set_bold();
    let money = Format::new().set_num_format("#,##0");
    for sheet in sheets {
        let ws = book.add_worksheet();
        ws.set_name(sheet_name(&sheet.name))?;
        for (col, header) in sheet.headers.iter().enumerate() {
            ws.write_string_with_format(0, col as u16, header, &bold)?;
        }
        for (i, row) in sheet.rows.iter().enumerate() {
            let r = i as u32 + 1;
            for (col, cell) in row.iter().enumerate() {
                let c = col as u16;
                match cell {
                    Cell::Text(text) => ws.write_string(r, c, text)?,
                    Cell::Money(amount) => {
                        ws.write_number_with_format(r, c, *amount as f64, &money)?
                    }
                    Cell::Number(n) => ws.write_number(r, c, *n as f64)?,
                };
            }
        }
        ws.set_freeze_panes(1, 0)?;
        ws.autofit();
    }
    Ok(book.save_to_buffer()?)
}

/// The file as a download.
pub fn download(bytes: Vec<u8>, file_name: &str) -> Response {
    (
        [
            (
                header::CONTENT_TYPE,
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet".to_owned(),
            ),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{file_name}\""),
            ),
        ],
        bytes,
    )
        .into_response()
}

// ---------------------------------------------------------------------------------- downloads

/// Every student (archived ones too), with their groups and what they owe.
pub async fn students(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
) -> AppResult<Response> {
    let lang = user.language;
    let t = |key: &str| i18n::get(lang, key).to_owned();
    let today = state.now().date();
    money::ensure_charges(&state.db, today, state.now_unix()).await?;
    let mut rows = vec![];
    for archived in [false, true] {
        for s in store::students::search(&state.db, "", archived, today).await? {
            rows.push(vec![
                Cell::Text(s.full_name),
                Cell::Text(s.phone),
                Cell::Text(s.parent_phone),
                Cell::Text(s.groups.unwrap_or_default()),
                Cell::Money(s.balance),
                Cell::Text(if archived {
                    t("student.archived")
                } else {
                    String::new()
                }),
            ]);
        }
    }
    let sheet = Sheet {
        name: t("nav.students"),
        headers: vec![
            t("field.full_name"),
            t("field.phone"),
            t("student.parent_phone"),
            t("nav.groups"),
            t("money.debt"),
            t("common.status"),
        ],
        rows,
    };
    let bytes = workbook(&[sheet])?;
    Ok(download(
        bytes,
        &format!("students-{}.xlsx", format::iso_date(today)),
    ))
}

pub async fn debtors(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
) -> AppResult<Response> {
    let lang = user.language;
    let t = |key: &str| i18n::get(lang, key).to_owned();
    let today = state.now().date();
    money::ensure_charges(&state.db, today, state.now_unix()).await?;
    let rows = money::debtors(&state.db, None, None)
        .await?
        .into_iter()
        .map(|d| {
            vec![
                Cell::Text(d.name),
                Cell::Text(d.groups),
                Cell::Text(d.phone),
                Cell::Text(d.parent_phone),
                Cell::Number(d.months),
                Cell::Money(d.debt),
            ]
        })
        .collect();
    let sheet = Sheet {
        name: t("money.tab_debtors"),
        headers: vec![
            t("money.student"),
            t("nav.groups"),
            t("field.phone"),
            t("student.parent_phone"),
            t("money.months"),
            t("money.debt"),
        ],
        rows,
    };
    let bytes = workbook(&[sheet])?;
    Ok(download(
        bytes,
        &format!("debtors-{}.xlsx", format::iso_date(today)),
    ))
}

#[derive(Deserialize, Default)]
pub struct MonthQuery {
    #[serde(default)]
    month: String,
}

/// Every payment of a month, cancelled ones marked.
pub async fn payments(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Query(query): Query<MonthQuery>,
) -> AppResult<Response> {
    let lang = user.language;
    let t = |key: &str| i18n::get(lang, key).to_owned();
    let m = super::reports::pick_month(&query.month, state.now().date(), lang);
    let mut rows = vec![];
    let mut day = m.first;
    while day <= m.last {
        for p in store::payments::on_day(&state.db, day).await? {
            rows.push(vec![
                Cell::Number(p.receipt_no),
                Cell::Text(format::date(p.paid_on)),
                Cell::Text(p.student_name),
                Cell::Text(p.group_name),
                Cell::Text(t(p.method.label_key())),
                Cell::Text(p.taken_by_name),
                Cell::Money(p.amount),
                Cell::Text(if p.cancelled {
                    format!("{}: {}", t("money.cancelled"), p.cancel_reason)
                } else {
                    String::new()
                }),
            ]);
        }
        day = match day.next_day() {
            Some(next) => next,
            None => break,
        };
    }
    let sheet = Sheet {
        name: t("money.tab_cash"),
        headers: vec![
            "\u{2116}".to_owned(),
            t("attendance.date"),
            t("money.student"),
            t("group.name"),
            t("money.method"),
            t("money.taken_by"),
            t("money.amount"),
            t("common.status"),
        ],
        rows,
    };
    let bytes = workbook(&[sheet])?;
    Ok(download(bytes, &format!("payments-{}.xlsx", m.iso)))
}
