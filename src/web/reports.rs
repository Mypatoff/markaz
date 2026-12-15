//! The owner's reports for one month: income, attendance, students who joined and left, and
//! teacher pay. Each can be downloaded as Excel (`/reports/export.xlsx`).

use std::collections::HashMap;

use askama::Template;
use axum::extract::{Query, State};
use axum::response::Response;
use serde::Deserialize;
use time::{Date, Duration};

use super::excel::{self, Cell, Sheet};
use super::{Page, render};
use crate::auth::RequireOwner;
use crate::billing;
use crate::error::AppResult;
use crate::format;
use crate::i18n::{self, Lang};
use crate::schedule::month_bounds;
use crate::state::AppState;
use crate::store::enrollments::Enrollment;
use crate::store::reports::{GroupAttendance, GroupIncome};
use crate::store::teachers::PayKind;
use crate::{money, store};

#[derive(Deserialize, Default)]
pub struct MonthQuery {
    #[serde(default)]
    month: String,
}

/// The month a report is about.
pub struct Month {
    pub first: Date,
    pub last: Date,
    /// `Dekabr 2026`.
    pub label: String,
    /// `2026-12`.
    pub iso: String,
    pub prev: String,
    pub next: String,
}

fn month_name(lang: Lang, day: Date) -> &'static str {
    i18n::get(lang, &format!("month.{}", u8::from(day.month())))
}

pub fn pick_month(text: &str, today: Date, lang: Lang) -> Month {
    let (first, last) = month_bounds(format::parse_month(text).unwrap_or(today));
    Month {
        label: format!("{} {}", month_name(lang, first), first.year()),
        iso: format::iso_month(first),
        prev: format::iso_month(first - Duration::days(1)),
        next: format::iso_month(last + Duration::days(1)),
        first,
        last,
    }
}

/// A name and a sum, for the "by course" and "by teacher" lists.
pub struct NamedSum {
    pub name: String,
    pub amount: i64,
    pub payments: i64,
}

/// Adds up the group lines by a key (course or teacher), the biggest first.
fn sum_by(groups: &[GroupIncome], key: impl Fn(&GroupIncome) -> String) -> Vec<NamedSum> {
    let mut sums: Vec<NamedSum> = vec![];
    for g in groups {
        let name = key(g);
        match sums.iter_mut().find(|s| s.name == name) {
            Some(s) => {
                s.amount += g.amount;
                s.payments += g.payments;
            }
            None => sums.push(NamedSum {
                name,
                amount: g.amount,
                payments: g.payments,
            }),
        }
    }
    sums.sort_by_key(|s| std::cmp::Reverse(s.amount));
    sums
}

// ---------------------------------------------------------------------------------- income

/// One column of the 12-month income chart (an SVG drawn by the template).
pub struct Bar {
    pub month: String,
    pub label: &'static str,
    pub title: String,
    pub amount: i64,
    /// SVG path of the bar: square at the baseline, 4 px rounded at the top.
    pub path: String,
    pub x_center: i64,
    pub top: i64,
    /// Print the value above this bar (the month picked, and the highest month).
    pub show_value: bool,
    pub selected: bool,
}

pub const CHART_HEIGHT: i64 = 200;
const SLOT: i64 = 52;
const BAR_WIDTH: i64 = 24;
const BASELINE: i64 = 168;
const PLOT_HEIGHT: i64 = 140;

/// The SVG path of one bar: from the baseline up to `top`, top corners rounded.
fn bar_path(x: i64, top: i64) -> String {
    let w = BAR_WIDTH;
    let r = 4.min((BASELINE - top) / 2);
    format!(
        "M{x},{BASELINE} V{} Q{x},{top} {},{top} H{} Q{},{top} {},{} V{BASELINE} Z",
        top + r,
        x + r,
        x + w - r,
        x + w,
        x + w,
        top + r
    )
}

fn bars(lang: Lang, months: &[(Date, i64)], selected: Date, currency: &str) -> Vec<Bar> {
    let highest = months.iter().map(|(_, a)| *a).max().unwrap_or(0).max(1);
    let selected_index = months.iter().position(|(first, _)| *first == selected);
    // Labels stay few: the picked month, and the (first) highest month unless it is right next
    // to the picked one (two long numbers side by side run into each other).
    let top_index = months
        .iter()
        .position(|(_, a)| *a == highest)
        .filter(|&i| selected_index.is_none_or(|s| i.abs_diff(s) > 1));
    months
        .iter()
        .enumerate()
        .map(|(i, &(first, amount))| {
            let height = amount.max(0) * PLOT_HEIGHT / highest;
            let x = i as i64 * SLOT + (SLOT - BAR_WIDTH) / 2;
            let top = BASELINE - height.max(if amount > 0 { 2 } else { 0 });
            Bar {
                month: format::iso_month(first),
                label: i18n::get(lang, &format!("month.short.{}", u8::from(first.month()))),
                title: format!(
                    "{} {}: {}\u{a0}{currency}",
                    month_name(lang, first),
                    first.year(),
                    format::money(amount)
                ),
                amount,
                path: bar_path(x, top),
                x_center: x + BAR_WIDTH / 2,
                top,
                show_value: amount > 0 && (Some(i) == selected_index || Some(i) == top_index),
                selected: first == selected,
            }
        })
        .collect()
}

pub struct MethodSum {
    pub label: &'static str,
    pub amount: i64,
    pub payments: i64,
}

#[derive(Template)]
#[template(path = "reports/income.html")]
struct IncomePage {
    p: Page,
    tab: &'static str,
    m: Month,
    total: i64,
    charged: i64,
    by_method: Vec<MethodSum>,
    by_course: Vec<NamedSum>,
    by_teacher: Vec<NamedSum>,
    by_group: Vec<GroupIncome>,
    bars: Vec<Bar>,
    chart_width: i64,
    chart_height: i64,
    baseline: i64,
}

/// The 12 months up to the picked one, with what was taken in each.
async fn last_twelve_months(state: &AppState, m: &Month) -> AppResult<Vec<(Date, i64)>> {
    let mut firsts = vec![m.first];
    for _ in 0..11 {
        let before = month_bounds(firsts[0] - Duration::days(1)).0;
        firsts.insert(0, before);
    }
    let income: HashMap<String, i64> =
        store::reports::income_by_month(&state.db, firsts[0], m.last)
            .await?
            .into_iter()
            .collect();
    Ok(firsts
        .into_iter()
        .map(|first| {
            (
                first,
                income.get(&format::iso_month(first)).copied().unwrap_or(0),
            )
        })
        .collect())
}

pub async fn income(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Query(query): Query<MonthQuery>,
) -> AppResult<Response> {
    let p = Page::for_user(&state, &user, "reports", "/reports").await?;
    money::ensure_charges(&state.db, p.today, state.now_unix()).await?;
    let m = pick_month(&query.month, p.today, p.lang);
    let by_group = store::reports::income_by_group(&state.db, m.first, m.last).await?;
    let total = by_group.iter().map(|g| g.amount).sum();
    let charged = store::reports::charged_for_month(&state.db, &m.iso).await?;
    let by_method = store::reports::income_by_method(&state.db, m.first, m.last)
        .await?
        .into_iter()
        .map(|(method, amount, payments)| MethodSum {
            label: i18n::get(p.lang, method.label_key()),
            amount,
            payments,
        })
        .collect();
    let by_course = sum_by(&by_group, |g| g.course_name.clone());
    let by_teacher = sum_by(&by_group, |g| g.teacher_name.clone());
    let months = last_twelve_months(&state, &m).await?;
    let bars = bars(p.lang, &months, m.first, &p.currency);
    render(IncomePage {
        chart_width: SLOT * bars.len() as i64,
        chart_height: CHART_HEIGHT,
        baseline: BASELINE,
        p,
        tab: "income",
        m,
        total,
        charged,
        by_method,
        by_course,
        by_teacher,
        by_group,
        bars,
    })
}

// ---------------------------------------------------------------------------------- attendance

#[derive(Template)]
#[template(path = "reports/attendance.html")]
struct AttendancePage {
    p: Page,
    tab: &'static str,
    m: Month,
    rows: Vec<GroupAttendance>,
    held: i64,
    marks: i64,
    came: i64,
}

impl AttendancePage {
    fn percent(&self) -> i64 {
        if self.marks == 0 {
            0
        } else {
            self.came * 100 / self.marks
        }
    }
}

pub async fn attendance(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Query(query): Query<MonthQuery>,
) -> AppResult<Response> {
    let p = Page::for_user(&state, &user, "reports", "/reports/attendance").await?;
    let m = pick_month(&query.month, p.today, p.lang);
    let rows = store::reports::attendance_by_group(&state.db, m.first, m.last).await?;
    render(AttendancePage {
        held: rows.iter().map(|r| r.held).sum(),
        marks: rows.iter().map(|r| r.marks).sum(),
        came: rows.iter().map(|r| r.came).sum(),
        p,
        tab: "attendance",
        m,
        rows,
    })
}

// ---------------------------------------------------------------------------------- students

#[derive(Template)]
#[template(path = "reports/students.html")]
struct StudentsPage {
    p: Page,
    tab: &'static str,
    m: Month,
    active: i64,
    new_students: i64,
    left_students: i64,
    joined: Vec<Enrollment>,
    left: Vec<Enrollment>,
}

/// (joined in the month, left in the month), by date.
async fn moves_in_month(
    state: &AppState,
    m: &Month,
) -> AppResult<(Vec<Enrollment>, Vec<Enrollment>)> {
    let all = store::enrollments::all(&state.db).await?;
    let in_month = |d: Date| d >= m.first && d <= m.last;
    let mut joined: Vec<Enrollment> = all
        .iter()
        .filter(|e| in_month(e.joined_on))
        .cloned()
        .collect();
    let mut left: Vec<Enrollment> = all
        .into_iter()
        .filter(|e| e.left_on.is_some_and(in_month))
        .collect();
    joined.sort_by_key(|e| e.joined_on);
    left.sort_by_key(|e| e.left_on);
    Ok((joined, left))
}

pub async fn students(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Query(query): Query<MonthQuery>,
) -> AppResult<Response> {
    let p = Page::for_user(&state, &user, "reports", "/reports/students").await?;
    let m = pick_month(&query.month, p.today, p.lang);
    let end = m.last.min(p.today);
    let active = store::reports::active_students_on(&state.db, end).await?;
    let new_students = store::reports::new_students_between(&state.db, m.first, m.last).await?;
    let left_students =
        store::reports::students_who_left_between(&state.db, m.first, m.last).await?;
    let (joined, left) = moves_in_month(&state, &m).await?;
    render(StudentsPage {
        p,
        tab: "students",
        m,
        active,
        new_students,
        left_students,
        joined,
        left,
    })
}

// ---------------------------------------------------------------------------------- teacher pay

pub struct PayRow {
    pub name: String,
    pub rule: String,
    pub collected: i64,
    pub lessons: i64,
    pub pay: i64,
}

/// Every teacher's pay for the month (see `billing::teacher_pay`).
async fn pay_rows(
    state: &AppState,
    lang: Lang,
    currency: &str,
    m: &Month,
) -> AppResult<Vec<PayRow>> {
    let by_group = store::reports::income_by_group(&state.db, m.first, m.last).await?;
    let lessons: HashMap<i64, i64> =
        store::reports::lessons_held_by_teacher(&state.db, m.first, m.last)
            .await?
            .into_iter()
            .collect();
    let mut rows = vec![];
    for t in store::teachers::list(&state.db).await? {
        let collected: i64 = by_group
            .iter()
            .filter(|g| g.teacher_id == t.id)
            .map(|g| g.amount)
            .sum();
        let held = lessons.get(&t.id).copied().unwrap_or(0);
        if !t.active && collected == 0 && held == 0 {
            continue;
        }
        let rule = match t.pay_kind {
            PayKind::Percent => i18n::format(
                lang,
                "report.rule_percent",
                &[("value", &t.pay_value.to_string())],
            ),
            PayKind::PerLesson => {
                let value = format!("{}\u{a0}{currency}", format::money(t.pay_value));
                i18n::format(lang, "report.rule_per_lesson", &[("value", &value)])
            }
        };
        rows.push(PayRow {
            pay: billing::teacher_pay(t.pay_kind, t.pay_value, collected, held),
            name: t.full_name,
            rule,
            collected,
            lessons: held,
        });
    }
    Ok(rows)
}

#[derive(Template)]
#[template(path = "reports/pay.html")]
struct PayPage {
    p: Page,
    tab: &'static str,
    m: Month,
    rows: Vec<PayRow>,
    total: i64,
}

pub async fn pay(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Query(query): Query<MonthQuery>,
) -> AppResult<Response> {
    let p = Page::for_user(&state, &user, "reports", "/reports/pay").await?;
    let m = pick_month(&query.month, p.today, p.lang);
    let rows = pay_rows(&state, p.lang, &p.currency, &m).await?;
    render(PayPage {
        total: rows.iter().map(|r| r.pay).sum(),
        p,
        tab: "pay",
        m,
        rows,
    })
}

// ---------------------------------------------------------------------------------- Excel

/// All four reports of a month in one workbook.
pub async fn export(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Query(query): Query<MonthQuery>,
) -> AppResult<Response> {
    let lang = user.language;
    let today = state.now().date();
    let m = pick_month(&query.month, today, lang);
    let t = |key: &str| i18n::get(lang, key).to_owned();
    let currency = store::settings::get(&state.db)
        .await?
        .map(|s| s.currency)
        .unwrap_or_default();

    let income = store::reports::income_by_group(&state.db, m.first, m.last).await?;
    let income_sheet = Sheet {
        name: t("report.tab_income"),
        headers: vec![
            t("group.name"),
            t("group.course"),
            t("group.teacher"),
            t("report.payments"),
            t("money.amount"),
        ],
        rows: income
            .iter()
            .map(|g| {
                vec![
                    Cell::Text(g.group_name.clone()),
                    Cell::Text(g.course_name.clone()),
                    Cell::Text(g.teacher_name.clone()),
                    Cell::Number(g.payments),
                    Cell::Money(g.amount),
                ]
            })
            .collect(),
    };
    let pay = pay_rows(&state, lang, &currency, &m).await?;
    let pay_sheet = Sheet {
        name: t("report.tab_pay"),
        headers: vec![
            t("group.teacher"),
            t("teacher.pay"),
            t("report.collected"),
            t("report.lessons_held"),
            t("report.pay"),
        ],
        rows: pay
            .iter()
            .map(|r| {
                vec![
                    Cell::Text(r.name.clone()),
                    Cell::Text(r.rule.clone()),
                    Cell::Money(r.collected),
                    Cell::Number(r.lessons),
                    Cell::Money(r.pay),
                ]
            })
            .collect(),
    };
    let attendance = store::reports::attendance_by_group(&state.db, m.first, m.last).await?;
    let attendance_sheet = Sheet {
        name: t("nav.attendance"),
        headers: vec![
            t("group.name"),
            t("group.teacher"),
            t("report.lessons_held"),
            t("attendance.cancelled"),
            t("report.marks"),
            t("mark.absent"),
            "%".to_owned(),
        ],
        rows: attendance
            .iter()
            .map(|r| {
                vec![
                    Cell::Text(r.group_name.clone()),
                    Cell::Text(r.teacher_name.clone()),
                    Cell::Number(r.held),
                    Cell::Number(r.cancelled),
                    Cell::Number(r.marks),
                    Cell::Number(r.absent),
                    Cell::Number(r.percent()),
                ]
            })
            .collect(),
    };
    let (joined, left) = moves_in_month(&state, &m).await?;
    let mut moves = vec![];
    for (rows, key) in [(&joined, "report.joined"), (&left, "report.left")] {
        for e in rows {
            let day = if key == "report.joined" {
                Some(e.joined_on)
            } else {
                e.left_on
            };
            moves.push(vec![
                Cell::Text(t(key)),
                Cell::Text(day.map(format::date).unwrap_or_default()),
                Cell::Text(e.student_name.clone()),
                Cell::Text(e.group_name.clone()),
            ]);
        }
    }
    let students_sheet = Sheet {
        name: t("nav.students"),
        headers: vec![
            t("money.what"),
            t("attendance.date"),
            t("money.student"),
            t("group.name"),
        ],
        rows: moves,
    };
    let bytes = excel::workbook(&[income_sheet, pay_sheet, attendance_sheet, students_sheet])?;
    Ok(excel::download(bytes, &format!("report-{}.xlsx", m.iso)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_are_square_at_the_baseline_and_round_on_top() {
        let path = bar_path(10, 100);
        assert!(
            path.starts_with("M10,168 V104 Q10,100 14,100 H30 Q34,100 34,104 V168 Z"),
            "{path}"
        );
        // A very short bar does not get corners taller than itself.
        assert_eq!(
            bar_path(0, 166),
            "M0,168 V167 Q0,166 1,166 H23 Q24,166 24,167 V168 Z"
        );
    }

    #[test]
    fn only_a_few_bars_get_a_value_label() {
        use time::macros::date;
        let months = [
            (date!(2026 - 09 - 01), 400),
            (date!(2026 - 10 - 01), 100),
            (date!(2026 - 11 - 01), 400),
            (date!(2026 - 12 - 01), 200),
        ];
        let labelled = |selected| {
            bars(Lang::En, &months, selected, "so'm")
                .iter()
                .map(|b| b.show_value)
                .collect::<Vec<_>>()
        };
        // December picked: its own value, and September (the first highest; November is its neighbour).
        assert_eq!(
            labelled(date!(2026 - 12 - 01)),
            vec![true, false, false, true]
        );
        // October picked: September is next to it, so only October.
        assert_eq!(
            labelled(date!(2026 - 10 - 01)),
            vec![false, true, false, false]
        );
        let b = bars(Lang::En, &months, date!(2026 - 12 - 01), "so'm");
        assert_eq!(b[0].top, BASELINE - PLOT_HEIGHT);
        assert!(b[3].selected);
    }
}
