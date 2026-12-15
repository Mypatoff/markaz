//! Money pages: taking a payment and its receipt, cancelling (owner), refunds and adjustments
//! (owner), the day's cash and the debtors list. The rules are in `billing.rs` and `money.rs`.

use askama::Template;
use axum::extract::{Form, Path, Query, State};
use axum::response::Response;
use serde::Deserialize;
use time::{Date, Duration, OffsetDateTime};

use super::{
    Choice, Notice, NoticeQuery, Page, not_found_page, redirect_err, redirect_ok, render,
    safe_back_path,
};
use crate::auth::{CurrentUser, RequireOwner, RequireStaff};
use crate::error::AppResult;
use crate::format;
use crate::i18n;
use crate::money::{self, Debtor, GroupBalance};
use crate::state::AppState;
use crate::store::groups::{Filter, GroupStatus};
use crate::store::payments::{Method, NewPayment, Payment};
use crate::store::students::Student;
use crate::{audit, store, telegram};

/// `15.12.2026 14:05` in the centre's time zone.
fn local_time(state: &AppState, unix: i64) -> String {
    let at = OffsetDateTime::from_unix_timestamp(unix)
        .unwrap_or(OffsetDateTime::UNIX_EPOCH)
        .to_offset(state.offset);
    format!(
        "{} {:02}:{:02}",
        format::date(at.date()),
        at.hour(),
        at.minute()
    )
}

pub struct MethodOption {
    pub code: &'static str,
    pub label: &'static str,
    pub checked: bool,
}

pub(super) fn method_options(lang: crate::i18n::Lang, checked: &str) -> Vec<MethodOption> {
    Method::ALL
        .iter()
        .map(|m| MethodOption {
            code: m.code(),
            label: i18n::get(lang, m.label_key()),
            checked: m.code() == checked,
        })
        .collect()
}

// ---------------------------------------------------------------------------------- take a payment

#[derive(Deserialize, Default)]
pub struct PayForm {
    #[serde(default)]
    enrollment_id: String,
    #[serde(default)]
    amount: String,
    #[serde(default)]
    method: String,
    #[serde(default)]
    note: String,
}

#[derive(Template)]
#[template(path = "money/pay.html")]
struct PayPage {
    p: Page,
    student: Student,
    groups: Vec<Choice>,
    methods: Vec<MethodOption>,
    form: PayForm,
    total_debt: i64,
    errors: Vec<String>,
}

/// The groups a student can pay for, with what is owed in each, the biggest debt first.
async fn payable_groups(
    state: &AppState,
    p: &Page,
    student_id: i64,
    selected: &str,
) -> AppResult<(Vec<Choice>, Vec<GroupBalance>)> {
    let mut balances = money::student_balances(&state.db, student_id, p.today).await?;
    balances.retain(|b| b.current || b.balance() != 0);
    balances.sort_by_key(|b| std::cmp::Reverse(b.balance()));
    let choices = balances
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let label = if b.balance() > 0 {
                format!(
                    "{} \u{b7} {}: {}",
                    b.group_name,
                    p.t("money.owes"),
                    p.money(b.balance())
                )
            } else {
                b.group_name.clone()
            };
            let is_selected = if selected.is_empty() {
                i == 0
            } else {
                b.enrollment_id.to_string() == selected
            };
            Choice::new(b.enrollment_id, label, is_selected)
        })
        .collect();
    Ok((choices, balances))
}

async fn pay_page(
    state: &AppState,
    user: &CurrentUser,
    student: Student,
    form: PayForm,
    errors: Vec<String>,
) -> AppResult<Response> {
    let path = format!("/students/{}/pay", student.id);
    let p = Page::for_user(state, user, "students", &path).await?;
    let (groups, balances) = payable_groups(state, &p, student.id, &form.enrollment_id).await?;
    let total_debt = balances
        .iter()
        .map(GroupBalance::balance)
        .sum::<i64>()
        .max(0);
    let methods = method_options(
        p.lang,
        if form.method.is_empty() {
            "cash"
        } else {
            &form.method
        },
    );
    render(PayPage {
        p,
        student,
        groups,
        methods,
        form,
        total_debt,
        errors,
    })
}

pub async fn pay_form(
    State(state): State<AppState>,
    RequireStaff(user): RequireStaff,
    Path(student_id): Path<i64>,
) -> AppResult<Response> {
    let Some(student) = store::students::get(&state.db, student_id).await? else {
        return not_found_page(&state, &user).await;
    };
    money::ensure_charges(&state.db, state.now().date(), state.now_unix()).await?;
    // Suggest what is owed in the group with the biggest debt.
    let balances = money::student_balances(&state.db, student_id, state.now().date()).await?;
    let biggest = balances.iter().max_by_key(|b| b.balance());
    let form = PayForm {
        enrollment_id: biggest
            .map(|b| b.enrollment_id.to_string())
            .unwrap_or_default(),
        amount: biggest
            .filter(|b| b.balance() > 0)
            .map(|b| b.balance().to_string())
            .unwrap_or_default(),
        method: "cash".to_owned(),
        note: String::new(),
    };
    pay_page(&state, &user, student, form, vec![]).await
}

pub async fn pay(
    State(state): State<AppState>,
    RequireStaff(user): RequireStaff,
    Path(student_id): Path<i64>,
    Form(form): Form<PayForm>,
) -> AppResult<Response> {
    let Some(student) = store::students::get(&state.db, student_id).await? else {
        return not_found_page(&state, &user).await;
    };
    let lang = user.language;
    let mut errors = vec![];
    let enrollment = match form.enrollment_id.parse::<i64>() {
        Ok(id) => store::enrollments::get(&state.db, id)
            .await?
            .filter(|e| e.student_id == student_id),
        Err(_) => None,
    };
    if enrollment.is_none() {
        errors.push(i18n::get(lang, "money.err_group").to_owned());
    }
    let amount = format::parse_money(&form.amount).filter(|&a| a > 0);
    if amount.is_none() {
        errors.push(i18n::get(lang, "money.err_amount").to_owned());
    }
    let method = Method::from_code(&form.method);
    if method.is_none() {
        errors.push(i18n::get(lang, "money.err_method").to_owned());
    }
    let note = form.note.trim().to_owned();
    if note.chars().count() > 200 {
        errors.push(i18n::get(lang, "common.err_too_long").to_owned());
    }
    let (Some(enrollment), Some(amount), Some(method), true) =
        (enrollment, amount, method, errors.is_empty())
    else {
        return pay_page(&state, &user, student, form, errors).await;
    };

    let now = state.now_unix();
    let payment = NewPayment {
        student_id,
        enrollment_id: enrollment.id,
        amount,
        method,
        note: &note,
        taken_by: user.id,
        paid_at: now,
        paid_on: state.now().date(),
    };
    let id = store::payments::create(&state.db, &payment).await?;
    telegram::on_payment(&state.db, id, state.now().date(), now).await?;
    let details = format!(
        "{} {} ({}) {}",
        student.full_name,
        amount,
        method.code(),
        enrollment.group_name
    );
    audit::record(&state.db, now, Some(user.id), "payment.taken", &details).await?;
    Ok(redirect_ok(
        &format!("/payments/{id}/receipt"),
        "payment_taken",
    ))
}

// ---------------------------------------------------------------------------------- receipt

#[derive(Template)]
#[template(path = "money/receipt.html")]
struct ReceiptPage {
    p: Page,
    payment: Payment,
    when: String,
    method: &'static str,
    /// What the student owes in that group now (negative: paid ahead).
    balance_now: i64,
    /// "Telegram: @bot, code ABC123" for parents, when a bot is set up.
    telegram_line: Option<String>,
    notice: Option<Notice>,
}

/// An 80 mm receipt for the receipt printer (or any printer), with a Print button.
pub async fn receipt(
    State(state): State<AppState>,
    RequireStaff(user): RequireStaff,
    Path(id): Path<i64>,
    Query(query): Query<NoticeQuery>,
) -> AppResult<Response> {
    let Some(payment) = store::payments::get(&state.db, id).await? else {
        return not_found_page(&state, &user).await;
    };
    let p = Page::for_user(
        &state,
        &user,
        "students",
        &format!("/payments/{id}/receipt"),
    )
    .await?;
    let balance_now = money::student_balances(&state.db, payment.student_id, p.today)
        .await?
        .iter()
        .find(|b| b.enrollment_id == payment.enrollment_id)
        .map_or(0, GroupBalance::balance);
    let bot = store::telegram::get(&state.db).await?;
    let telegram_line = if bot.is_on() && !bot.bot_name.is_empty() {
        let code = crate::telegram::student_code(&state.db, payment.student_id).await?;
        Some(format!(
            "Telegram: @{} \u{2014} /start {code}",
            bot.bot_name
        ))
    } else {
        None
    };
    render(ReceiptPage {
        telegram_line,
        notice: query.notice(p.lang),
        when: local_time(&state, payment.paid_at),
        method: i18n::get(p.lang, payment.method.label_key()),
        p,
        payment,
        balance_now,
    })
}

// ---------------------------------------------------------------------------------- owner only

#[derive(Deserialize)]
pub struct CancelForm {
    #[serde(default)]
    reason: String,
    #[serde(default)]
    back: String,
}

/// The owner cancels a payment (a mistake, a returned card payment...). It stays on the list,
/// struck through, and no longer counts.
pub async fn cancel(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Path(id): Path<i64>,
    Form(form): Form<CancelForm>,
) -> AppResult<Response> {
    let Some(payment) = store::payments::get(&state.db, id).await? else {
        return not_found_page(&state, &user).await;
    };
    let back = match safe_back_path(&form.back) {
        "/" => format!("/students/{}", payment.student_id),
        path => path.to_owned(),
    };
    let reason = form.reason.trim();
    if reason.is_empty() || reason.chars().count() > 200 {
        return Ok(redirect_err(&back, "cancel_needs_reason"));
    }
    if payment.cancelled {
        return Ok(redirect_err(&back, "already_cancelled"));
    }
    let now = state.now_unix();
    store::payments::cancel(&state.db, id, user.id, reason, now).await?;
    let details = format!(
        "receipt {} ({} {}): {reason}",
        payment.receipt_no, payment.student_name, payment.amount
    );
    audit::record(&state.db, now, Some(user.id), "payment.cancelled", &details).await?;
    Ok(redirect_ok(&back, "payment_cancelled"))
}

#[derive(Deserialize)]
pub struct RefundForm {
    enrollment_id: String,
    amount: String,
    method: String,
}

/// The owner gives back money a student paid ahead (a negative payment, with a receipt).
pub async fn refund(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Path(student_id): Path<i64>,
    Form(form): Form<RefundForm>,
) -> AppResult<Response> {
    let back = format!("/students/{student_id}");
    let today = state.now().date();
    let balances = money::student_balances(&state.db, student_id, today).await?;
    let balance = form
        .enrollment_id
        .parse::<i64>()
        .ok()
        .and_then(|id| balances.iter().find(|b| b.enrollment_id == id));
    let amount = format::parse_money(&form.amount).filter(|&a| a > 0);
    let method = Method::from_code(&form.method);
    let (Some(balance), Some(amount), Some(method)) = (balance, amount, method) else {
        return Ok(redirect_err(&back, "check_form"));
    };
    // Only what was paid ahead can be given back.
    if amount > -balance.balance() {
        return Ok(redirect_err(&back, "refund_too_big"));
    }
    let now = state.now_unix();
    let payment = NewPayment {
        student_id,
        enrollment_id: balance.enrollment_id,
        amount: -amount,
        method,
        note: "",
        taken_by: user.id,
        paid_at: now,
        paid_on: today,
    };
    let id = store::payments::create(&state.db, &payment).await?;
    let details = format!(
        "student {student_id}: {amount} back ({})",
        balance.group_name
    );
    audit::record(&state.db, now, Some(user.id), "payment.refund", &details).await?;
    Ok(redirect_ok(
        &format!("/payments/{id}/receipt"),
        "refund_made",
    ))
}

#[derive(Deserialize)]
pub struct AdjustForm {
    amount: String,
    #[serde(default)]
    reason: String,
}

/// The owner adds an extra charge (positive) or takes some off (negative), with a reason, to this
/// month of a student's group: for a pause, a one-off discount, a book...
pub async fn adjust(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Path(enrollment_id): Path<i64>,
    Form(form): Form<AdjustForm>,
) -> AppResult<Response> {
    let Some(e) = store::enrollments::get(&state.db, enrollment_id).await? else {
        return not_found_page(&state, &user).await;
    };
    let back = format!("/students/{}", e.student_id);
    let text = form.amount.trim();
    let (negative, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let amount = format::parse_money(digits)
        .filter(|&a| a > 0)
        .map(|a| if negative { -a } else { a });
    let reason = form.reason.trim();
    let (Some(amount), false) = (amount, reason.is_empty() || reason.chars().count() > 200) else {
        return Ok(redirect_err(&back, "adjust_needs_reason"));
    };
    let now = state.now_unix();
    let month = format::iso_month(state.now().date());
    store::charges::add_adjustment(
        &state.db,
        enrollment_id,
        &month,
        amount,
        reason,
        user.id,
        now,
    )
    .await?;
    let details = format!(
        "{} in {}: {amount} ({reason})",
        e.student_name, e.group_name
    );
    audit::record(&state.db, now, Some(user.id), "charge.adjusted", &details).await?;
    Ok(redirect_ok(&back, "adjusted"))
}

// ---------------------------------------------------------------------------------- the day's cash

#[derive(Deserialize, Default)]
pub struct DayQuery {
    #[serde(default)]
    date: String,
}

pub struct Total {
    pub label: String,
    pub amount: i64,
    pub count: usize,
}

pub struct CashRow {
    pub payment: Payment,
    pub time: String,
    pub method: &'static str,
}

#[derive(Template)]
#[template(path = "money/cash.html")]
struct CashPage {
    p: Page,
    tab: &'static str,
    day: Date,
    prev: Date,
    next: Date,
    rows: Vec<CashRow>,
    total: i64,
    by_method: Vec<Total>,
    by_person: Vec<Total>,
    notice: Option<Notice>,
}

/// Everything taken on one day, added up by method and by who took it (for handing over a shift).
pub async fn cash(
    State(state): State<AppState>,
    RequireStaff(user): RequireStaff,
    Query(query): Query<DayQuery>,
    Query(notice): Query<NoticeQuery>,
) -> AppResult<Response> {
    let p = Page::for_user(&state, &user, "money", "/money").await?;
    let day = format::parse_date(&query.date).unwrap_or(p.today);
    let payments = store::payments::on_day(&state.db, day).await?;

    let by_method = Method::ALL
        .iter()
        .map(|m| {
            let mine: Vec<&Payment> = payments
                .iter()
                .filter(|x| x.method == *m && !x.cancelled)
                .collect();
            Total {
                label: i18n::get(p.lang, m.label_key()).to_owned(),
                amount: mine.iter().map(|x| x.amount).sum(),
                count: mine.len(),
            }
        })
        .collect();
    let mut by_person: Vec<Total> = vec![];
    for x in payments.iter().filter(|x| !x.cancelled) {
        match by_person.iter_mut().find(|t| t.label == x.taken_by_name) {
            Some(t) => {
                t.amount += x.amount;
                t.count += 1;
            }
            None => by_person.push(Total {
                label: x.taken_by_name.clone(),
                amount: x.amount,
                count: 1,
            }),
        }
    }
    let total = payments.iter().map(Payment::counted).sum();
    let rows = payments
        .into_iter()
        .map(|payment| CashRow {
            time: local_time(&state, payment.paid_at)
                .rsplit(' ')
                .next()
                .unwrap_or_default()
                .to_owned(),
            method: i18n::get(p.lang, payment.method.label_key()),
            payment,
        })
        .collect();
    render(CashPage {
        notice: notice.notice(p.lang),
        p,
        tab: "cash",
        day,
        prev: day - Duration::days(1),
        next: day + Duration::days(1),
        rows,
        total,
        by_method,
        by_person,
    })
}

// ---------------------------------------------------------------------------------- debtors

#[derive(Deserialize, Default)]
pub struct DebtorsQuery {
    #[serde(default)]
    group: String,
    #[serde(default)]
    teacher: String,
}

#[derive(Template)]
#[template(path = "money/debtors.html")]
struct DebtorsPage {
    p: Page,
    tab: &'static str,
    debtors: Vec<Debtor>,
    total: i64,
    groups: Vec<Choice>,
    teachers: Vec<Choice>,
}

pub async fn debtors(
    State(state): State<AppState>,
    RequireStaff(user): RequireStaff,
    Query(query): Query<DebtorsQuery>,
) -> AppResult<Response> {
    let p = Page::for_user(&state, &user, "money", "/money/debtors").await?;
    money::ensure_charges(&state.db, p.today, state.now_unix()).await?;
    let group_id = query.group.parse::<i64>().ok();
    let teacher_id = query.teacher.parse::<i64>().ok();
    let debtors = money::debtors(&state.db, group_id, teacher_id).await?;
    let total = debtors.iter().map(|d| d.debt).sum();
    let filter = Filter {
        status: Some(GroupStatus::Active),
        ..Filter::default()
    };
    let groups = store::groups::list(&state.db, &filter, p.today)
        .await?
        .into_iter()
        .map(|g| Choice::new(g.id, g.name, Some(g.id) == group_id))
        .collect();
    let teachers = store::teachers::list(&state.db)
        .await?
        .into_iter()
        .filter(|t| t.active)
        .map(|t| Choice::new(t.id, t.full_name, Some(t.id) == teacher_id))
        .collect();
    render(DebtorsPage {
        p,
        tab: "debtors",
        debtors,
        total,
        groups,
        teachers,
    })
}
