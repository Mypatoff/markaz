//! The money service: making each month's charges, recalculating them when a student leaves or
//! gets a new discount, and working out balances and debtors. The rules themselves are in
//! `billing.rs`.

use std::collections::HashMap;
use std::time::Duration;

use sqlx::SqlitePool;
use time::Date;

use crate::billing::{self, ChargeLine};
use crate::format;
use crate::schedule::month_bounds;
use crate::state::AppState;
use crate::store;

pub const DEFAULT_ROUNDING_STEP: i64 = 1000;

pub async fn rounding_step(db: &SqlitePool) -> sqlx::Result<i64> {
    Ok(store::settings::get(db)
        .await?
        .map_or(DEFAULT_ROUNDING_STEP, |s| s.rounding_step))
}

/// The first day of the month after the one that starts on `first`.
fn next_month(first: Date) -> Date {
    month_bounds(first)
        .1
        .next_day()
        .expect("a real month has a next one")
}

/// Makes the missing monthly charges of every enrolment, from the month the student joined up to
/// this month (never for later months). Safe to run any number of times. Returns how many it made.
pub async fn ensure_charges(db: &SqlitePool, today: Date, now: i64) -> sqlx::Result<usize> {
    let step = rounding_step(db).await?;
    let existing = store::charges::monthly_keys(db).await?;
    let mut made = 0;
    for e in store::enrollments::all(db).await? {
        let Some(period) = e.period() else { continue };
        let base = e.base_price();
        let mut month = month_bounds(e.joined_on).0;
        let mut last = month_bounds(today).0;
        if let Some(left) = e.left_on {
            last = last.min(month_bounds(left).0);
        }
        while month <= last {
            let key = format::iso_month(month);
            if !existing.contains(&(e.id, key.clone())) {
                let amount = billing::monthly_charge(base, &period, month, step);
                if amount > 0 {
                    store::charges::insert_monthly(db, e.id, &key, base, amount, now).await?;
                    made += 1;
                }
            }
            month = next_month(month);
        }
    }
    Ok(made)
}

/// Recalculates an enrolment's monthly charges from the month of `from` on, after the student
/// left the group (`fresh_price` false: the price each charge was made with stays) or got a new
/// discount (`fresh_price` true: today's price and discount). A charge that becomes nothing goes.
pub async fn recalculate(
    db: &SqlitePool,
    enrollment_id: i64,
    from: Date,
    fresh_price: bool,
) -> sqlx::Result<()> {
    let step = rounding_step(db).await?;
    let Some(e) = store::enrollments::get(db, enrollment_id).await? else {
        return Ok(());
    };
    let Some(period) = e.period() else {
        return Ok(());
    };
    let from_month = format::iso_month(from);
    for charge in store::charges::monthly_from(db, enrollment_id, &from_month).await? {
        let Some(month) = format::parse_month(&charge.month) else {
            continue;
        };
        let base = if fresh_price {
            e.base_price()
        } else {
            charge.base_amount
        };
        let amount = billing::monthly_charge(base, &period, month, step);
        if amount == 0 {
            store::charges::delete_monthly(db, charge.id).await?;
        } else if amount != charge.amount || base != charge.base_amount {
            store::charges::set_monthly_amount(db, charge.id, base, amount).await?;
        }
    }
    Ok(())
}

/// One student's money in one group.
pub struct GroupBalance {
    pub enrollment_id: i64,
    pub group_name: String,
    pub current: bool,
    pub charged: i64,
    pub paid: i64,
}

impl GroupBalance {
    /// Positive: owes this much. Negative: paid this much ahead.
    pub fn balance(&self) -> i64 {
        self.charged - self.paid
    }
}

/// A student's balance in each of their groups (current ones first).
pub async fn student_balances(
    db: &SqlitePool,
    student_id: i64,
    today: Date,
) -> sqlx::Result<Vec<GroupBalance>> {
    let charged = store::charges::totals_by_enrollment(db).await?;
    let paid = store::payments::totals_by_enrollment(db).await?;
    Ok(store::enrollments::for_student(db, student_id)
        .await?
        .into_iter()
        .map(|e| GroupBalance {
            current: e.is_current(today),
            charged: charged.get(&e.id).copied().unwrap_or(0),
            paid: paid.get(&e.id).copied().unwrap_or(0),
            enrollment_id: e.id,
            group_name: e.group_name,
        })
        .collect())
}

pub struct Debtor {
    pub student_id: i64,
    pub name: String,
    pub phone: String,
    pub parent_phone: String,
    /// The groups the student owes for, comma separated.
    pub groups: String,
    pub debt: i64,
    /// Monthly charges not fully paid (payments cover the oldest first).
    pub months: i64,
}

/// Students who owe money, the biggest debt first. With a group or teacher given, only what is
/// owed for that group (or that teacher's groups) counts.
pub async fn debtors(
    db: &SqlitePool,
    group_id: Option<i64>,
    teacher_id: Option<i64>,
) -> sqlx::Result<Vec<Debtor>> {
    let charged = store::charges::totals_by_enrollment(db).await?;
    let adjusted = store::charges::adjustments_by_enrollment(db).await?;
    let paid = store::payments::totals_by_enrollment(db).await?;
    let mut lines: HashMap<i64, Vec<ChargeLine>> = HashMap::new();
    for (enrollment, month, amount) in store::charges::monthly_lines(db).await? {
        lines
            .entry(enrollment)
            .or_default()
            .push(ChargeLine { month, amount });
    }

    let mut by_student: Vec<Debtor> = vec![];
    for e in store::enrollments::all(db).await? {
        if group_id.is_some_and(|g| g != e.group_id)
            || teacher_id.is_some_and(|t| t != e.teacher_id)
        {
            continue;
        }
        let paid_here = paid.get(&e.id).copied().unwrap_or(0);
        let balance = charged.get(&e.id).copied().unwrap_or(0) - paid_here;
        if balance == 0 {
            continue;
        }
        // Adjustments are paid before the months (a negative one leaves more for them).
        let for_months = paid_here - adjusted.get(&e.id).copied().unwrap_or(0);
        let months = lines
            .get(&e.id)
            .map_or(0, |l| billing::months_unpaid(l, for_months));
        let index = match by_student.iter().position(|d| d.student_id == e.student_id) {
            Some(index) => index,
            None => {
                by_student.push(Debtor {
                    student_id: e.student_id,
                    name: e.student_name.clone(),
                    phone: e.student_phone.clone(),
                    parent_phone: e.parent_phone.clone(),
                    groups: String::new(),
                    debt: 0,
                    months: 0,
                });
                by_student.len() - 1
            }
        };
        let debtor = &mut by_student[index];
        debtor.debt += balance;
        if balance > 0 {
            debtor.months += months;
            if !debtor.groups.is_empty() {
                debtor.groups.push_str(", ");
            }
            debtor.groups.push_str(&e.group_name);
        }
    }
    let mut owing: Vec<Debtor> = by_student.into_iter().filter(|d| d.debt > 0).collect();
    owing.sort_by(|a, b| b.debt.cmp(&a.debt).then_with(|| a.name.cmp(&b.name)));
    Ok(owing)
}

/// Runs for as long as the program does: makes the month's charges at startup and then every
/// hour (so a new month starts on its own, even if nobody opens the money pages).
pub async fn run_hourly(state: AppState) {
    loop {
        match ensure_charges(&state.db, state.now().date(), state.now_unix()).await {
            Ok(0) => {}
            Ok(made) => tracing::info!("{made} monthly charges made"),
            Err(err) => tracing::error!("making the monthly charges failed: {err:#}"),
        }
        tokio::time::sleep(Duration::from_secs(60 * 60)).await;
    }
}
