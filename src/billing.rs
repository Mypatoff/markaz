//! The fee rules, as plain functions (no database), so every case can be tested. See SPEC.md
//! section 5.
//!
//! A month's charge for one student in one group:
//! 1. the group's monthly price, minus the student's discount;
//! 2. if the student is in the group for only part of the month (joined or left during it, or the
//!    group itself starts or ends during it): that price x the lessons they are in the group for /
//!    all the lessons of the month, counted by the group's weekdays, rounded to the rounding step.
//!    Days off are not taken out of either count (they do not change fees).

use time::Date;

use crate::schedule::{Weekdays, month_bounds};
use crate::store::enrollments::DiscountKind;
use crate::store::teachers::PayKind;

/// The monthly price after the discount. Never below zero.
pub fn discounted_price(price: i64, kind: DiscountKind, value: i64) -> i64 {
    let after = match kind {
        DiscountKind::None => price,
        DiscountKind::Percent => price - price * value.clamp(0, 100) / 100,
        DiscountKind::Fixed => price - value,
    };
    after.max(0)
}

/// Rounds to the nearest multiple of `step` (halves go up). A step below 2 leaves it as it is.
pub fn round_to_step(amount: i64, step: i64) -> i64 {
    if step < 2 {
        return amount;
    }
    (amount + step / 2) / step * step
}

/// How many of `weekdays` fall from `from` to `to`, both included (0 when `from` > `to`).
pub fn count_lesson_days(weekdays: Weekdays, from: Date, to: Date) -> i64 {
    let mut count = 0;
    let mut day = from;
    while day <= to {
        if weekdays.has(day.weekday()) {
            count += 1;
        }
        match day.next_day() {
            Some(next) => day = next,
            None => break,
        }
    }
    count
}

/// Everything one month's charge depends on.
#[derive(Clone, Copy, Debug)]
pub struct Period {
    pub weekdays: Weekdays,
    pub group_start: Date,
    pub group_end: Option<Date>,
    pub joined_on: Date,
    /// The student's last day in the group, if they left.
    pub left_on: Option<Date>,
}

/// (lessons the student is in the group for, all lessons) in the month of `month_day`.
pub fn lesson_share(p: &Period, month_day: Date) -> (i64, i64) {
    let (first, last) = month_bounds(month_day);
    let all = count_lesson_days(p.weekdays, first, last);
    let from = first.max(p.joined_on).max(p.group_start);
    let mut to = last;
    if let Some(left) = p.left_on {
        to = to.min(left);
    }
    if let Some(end) = p.group_end {
        to = to.min(end);
    }
    (count_lesson_days(p.weekdays, from, to), all)
}

/// The charge for the month of `month_day`, from the full month's price (already discounted).
pub fn monthly_charge(base: i64, p: &Period, month_day: Date, step: i64) -> i64 {
    let (in_group, all) = lesson_share(p, month_day);
    if all == 0 || in_group == 0 {
        0
    } else if in_group >= all {
        base
    } else {
        round_to_step(base * in_group / all, step)
    }
}

/// One charge of a student in one group, oldest first, for working out how many months are unpaid.
pub struct ChargeLine {
    pub month: String,
    pub amount: i64,
}

/// How many monthly charges are not fully paid when payments cover the oldest charges first.
/// `charges` must be oldest first.
pub fn months_unpaid(charges: &[ChargeLine], paid: i64) -> i64 {
    let mut left = paid;
    let mut unpaid = 0;
    for charge in charges {
        if left >= charge.amount {
            left -= charge.amount;
        } else {
            left = 0;
            unpaid += 1;
        }
    }
    unpaid
}

/// A teacher's pay for a month: `percent`% of what their groups paid that month (never below 0,
/// refunds can make a month negative), or `per_lesson` x the lessons they held.
pub fn teacher_pay(kind: PayKind, value: i64, collected: i64, lessons_held: i64) -> i64 {
    match kind {
        PayKind::Percent => collected.max(0) * value.clamp(0, 100) / 100,
        PayKind::PerLesson => lessons_held * value.max(0),
    }
}

#[cfg(test)]
mod tests {
    use time::macros::date;

    use super::*;

    /// Mon/Wed/Fri. December 2026 has 13 such days (1 Dec is a Tuesday).
    fn mwf() -> Weekdays {
        Weekdays::from_days(&[1, 3, 5]).unwrap()
    }

    fn period(joined: Date, left: Option<Date>) -> Period {
        Period {
            weekdays: mwf(),
            group_start: date!(2026 - 09 - 01),
            group_end: None,
            joined_on: joined,
            left_on: left,
        }
    }

    const DEC: Date = date!(2026 - 12 - 01);

    #[test]
    fn discounts() {
        assert_eq!(discounted_price(400_000, DiscountKind::None, 0), 400_000);
        assert_eq!(
            discounted_price(400_000, DiscountKind::Percent, 15),
            340_000
        );
        assert_eq!(
            discounted_price(350_000, DiscountKind::Percent, 15),
            297_500
        );
        assert_eq!(discounted_price(400_000, DiscountKind::Percent, 100), 0);
        assert_eq!(
            discounted_price(400_000, DiscountKind::Fixed, 50_000),
            350_000
        );
        assert_eq!(discounted_price(400_000, DiscountKind::Fixed, 500_000), 0);
    }

    #[test]
    fn rounding() {
        assert_eq!(round_to_step(123_456, 1000), 123_000);
        assert_eq!(round_to_step(123_500, 1000), 124_000);
        assert_eq!(round_to_step(123_499, 1000), 123_000);
        assert_eq!(round_to_step(123_456, 500), 123_500);
        assert_eq!(round_to_step(123_456, 1), 123_456);
        assert_eq!(round_to_step(0, 1000), 0);
    }

    #[test]
    fn counting_lesson_days() {
        assert_eq!(
            count_lesson_days(mwf(), date!(2026 - 12 - 01), date!(2026 - 12 - 31)),
            13
        );
        assert_eq!(
            count_lesson_days(mwf(), date!(2026 - 12 - 15), date!(2026 - 12 - 31)),
            7
        );
        assert_eq!(
            count_lesson_days(mwf(), date!(2026 - 12 - 31), date!(2026 - 12 - 01)),
            0
        );
    }

    #[test]
    fn a_whole_month_is_the_full_price() {
        assert_eq!(
            monthly_charge(400_000, &period(date!(2026 - 10 - 10), None), DEC, 1000),
            400_000
        );
        // Joining on the 1st, or on the first lesson day, is still the whole month.
        assert_eq!(
            monthly_charge(400_000, &period(date!(2026 - 12 - 01), None), DEC, 1000),
            400_000
        );
        assert_eq!(
            monthly_charge(400_000, &period(date!(2026 - 12 - 02), None), DEC, 1000),
            400_000
        );
    }

    #[test]
    fn joining_mid_month_pays_for_the_lessons_left() {
        // From Tue 15 Dec: 7 of 13 lessons. 400 000 x 7 / 13 = 215 384.6 -> 215 000.
        let p = period(date!(2026 - 12 - 15), None);
        assert_eq!(lesson_share(&p, DEC), (7, 13));
        assert_eq!(monthly_charge(400_000, &p, DEC, 1000), 215_000);
        assert_eq!(monthly_charge(400_000, &p, DEC, 1), 215_384);
        // The next month is whole again.
        assert_eq!(
            monthly_charge(400_000, &p, date!(2027 - 01 - 01), 1000),
            400_000
        );
    }

    #[test]
    fn joining_after_the_last_lesson_costs_nothing_that_month() {
        // The last Mon/Wed/Fri of December 2026 is Wednesday the 30th.
        let p = period(date!(2026 - 12 - 31), None);
        assert_eq!(monthly_charge(400_000, &p, DEC, 1000), 0);
    }

    #[test]
    fn leaving_mid_month_pays_for_the_lessons_up_to_the_last_day() {
        // Last day Fri 11 Dec: 5 lessons (2, 4, 7, 9, 11). 400 000 x 5 / 13 = 153 846 -> 154 000.
        let p = period(date!(2026 - 10 - 01), Some(date!(2026 - 12 - 11)));
        assert_eq!(lesson_share(&p, DEC), (5, 13));
        assert_eq!(monthly_charge(400_000, &p, DEC, 1000), 154_000);
        // Left before the month: nothing.
        let gone = period(date!(2026 - 10 - 01), Some(date!(2026 - 11 - 30)));
        assert_eq!(monthly_charge(400_000, &gone, DEC, 1000), 0);
        // A move on the 1st: the old group's last day is 30 November.
        assert_eq!(lesson_share(&gone, DEC).0, 0);
    }

    #[test]
    fn joining_and_leaving_in_the_same_month() {
        // 7 to 18 December: 7, 9, 11, 14, 16, 18 = 6 lessons.
        let p = period(date!(2026 - 12 - 07), Some(date!(2026 - 12 - 18)));
        assert_eq!(lesson_share(&p, DEC), (6, 13));
        assert_eq!(monthly_charge(400_000, &p, DEC, 1000), 185_000);
    }

    #[test]
    fn a_group_starting_or_ending_mid_month_counts_only_its_own_lessons() {
        let mut p = period(date!(2026 - 12 - 01), None);
        p.group_start = date!(2026 - 12 - 14);
        // 14 to 31 December: 14, 16, 18, 21, 23, 25, 28, 30 = 8 lessons.
        assert_eq!(lesson_share(&p, DEC), (8, 13));
        p.group_start = date!(2026 - 09 - 01);
        p.group_end = Some(date!(2026 - 12 - 04));
        assert_eq!(lesson_share(&p, DEC), (2, 13));
    }

    #[test]
    fn teacher_pay_by_percent_or_by_lesson() {
        assert_eq!(teacher_pay(PayKind::Percent, 40, 2_000_000, 12), 800_000);
        assert_eq!(teacher_pay(PayKind::Percent, 40, 0, 12), 0);
        assert_eq!(teacher_pay(PayKind::Percent, 40, -300_000, 0), 0);
        assert_eq!(teacher_pay(PayKind::Percent, 33, 1_000_001, 0), 330_000);
        assert_eq!(
            teacher_pay(PayKind::PerLesson, 50_000, 2_000_000, 12),
            600_000
        );
        assert_eq!(teacher_pay(PayKind::PerLesson, 50_000, 0, 0), 0);
    }

    #[test]
    fn payments_cover_the_oldest_months_first() {
        let charges = [
            ChargeLine {
                month: "2026-10".into(),
                amount: 400_000,
            },
            ChargeLine {
                month: "2026-11".into(),
                amount: 400_000,
            },
            ChargeLine {
                month: "2026-12".into(),
                amount: 215_000,
            },
        ];
        assert_eq!(months_unpaid(&charges, 0), 3);
        assert_eq!(months_unpaid(&charges, 400_000), 2);
        assert_eq!(months_unpaid(&charges, 500_000), 2);
        assert_eq!(months_unpaid(&charges, 1_015_000), 0);
        assert_eq!(months_unpaid(&charges, 2_000_000), 0);
    }
}
