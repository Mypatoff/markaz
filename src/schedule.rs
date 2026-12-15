//! When groups meet, and whether two groups clash. Pure logic, no database.

use time::{Date, Weekday};

/// The days of the week a group meets. Stored as bits: bit 0 = Monday ... bit 6 = Sunday.
/// Days are numbered 1 = Monday ... 7 = Sunday (as `time::Weekday::number_from_monday`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Weekdays(u8);

impl Weekdays {
    pub fn from_bits(bits: i64) -> Option<Weekdays> {
        (1..=127).contains(&bits).then_some(Weekdays(bits as u8))
    }

    /// From day numbers 1..=7. `None` when empty or a number is out of range.
    pub fn from_days(days: &[u8]) -> Option<Weekdays> {
        let mut bits = 0u8;
        for &day in days {
            if !(1..=7).contains(&day) {
                return None;
            }
            bits |= 1 << (day - 1);
        }
        (bits != 0).then_some(Weekdays(bits))
    }

    pub fn bits(self) -> i64 {
        i64::from(self.0)
    }

    pub fn has_day(self, day: u8) -> bool {
        (1..=7).contains(&day) && self.0 & (1 << (day - 1)) != 0
    }

    pub fn has(self, weekday: Weekday) -> bool {
        self.has_day(weekday.number_from_monday())
    }

    /// The day numbers in order, for example `[1, 3, 5]` for Monday, Wednesday, Friday.
    pub fn days(self) -> Vec<u8> {
        (1..=7).filter(|&day| self.has_day(day)).collect()
    }

    pub fn shares_a_day_with(self, other: Weekdays) -> bool {
        self.0 & other.0 != 0
    }
}

/// When a group meets: which weekdays, at what time, between which dates.
#[derive(Clone, Copy, Debug)]
pub struct Slot {
    pub weekdays: Weekdays,
    /// Minutes after midnight.
    pub start_minute: i64,
    pub length_minutes: i64,
    pub start_date: Date,
    /// `None` while the group has no planned end.
    pub end_date: Option<Date>,
}

impl Slot {
    pub fn end_minute(&self) -> i64 {
        self.start_minute + self.length_minutes
    }

    /// True when both meet on the same weekday at overlapping times in overlapping date ranges.
    /// A lesson ending at 10:00 and one starting at 10:00 do not clash.
    pub fn clashes_with(&self, other: &Slot) -> bool {
        self.weekdays.shares_a_day_with(other.weekdays)
            && self.start_minute < other.end_minute()
            && other.start_minute < self.end_minute()
            && dates_overlap(
                self.start_date,
                self.end_date,
                other.start_date,
                other.end_date,
            )
    }
}

impl Slot {
    /// True when the group has a lesson on `day` by its timetable: the weekday is one of its days
    /// and the day is within its dates. (Days off are checked separately.)
    pub fn meets_on(&self, day: Date) -> bool {
        self.weekdays.has(day.weekday())
            && day >= self.start_date
            && self.end_date.is_none_or(|end| day <= end)
    }

    /// The timetable's lesson days from `from` to `to` (both included), leaving out `days_off`.
    pub fn lesson_days(&self, from: Date, to: Date, days_off: &[Date]) -> Vec<Date> {
        let mut days = vec![];
        let mut day = from;
        while day <= to {
            if self.meets_on(day) && !days_off.contains(&day) {
                days.push(day);
            }
            match day.next_day() {
                Some(next) => day = next,
                None => break,
            }
        }
        days
    }
}

/// The first and the last day of the month that `day` is in.
pub fn month_bounds(day: Date) -> (Date, Date) {
    let first = day.replace_day(1).expect("every month has a first day");
    let last = day
        .replace_day(day.month().length(day.year()))
        .expect("every month has a last day");
    (first, last)
}

fn dates_overlap(a_start: Date, a_end: Option<Date>, b_start: Date, b_end: Option<Date>) -> bool {
    a_end.is_none_or(|end| end >= b_start) && b_end.is_none_or(|end| end >= a_start)
}

#[cfg(test)]
mod tests {
    use time::macros::date;

    use super::*;

    fn slot(days: &[u8], start: i64, length: i64) -> Slot {
        Slot {
            weekdays: Weekdays::from_days(days).unwrap(),
            start_minute: start,
            length_minutes: length,
            start_date: date!(2026 - 01 - 01),
            end_date: None,
        }
    }

    #[test]
    fn lesson_days_follow_the_weekdays_dates_and_days_off() {
        // Mon/Wed/Fri from Wednesday 2 December 2026 to Friday 18 December.
        let mut s = slot(&[1, 3, 5], 9 * 60, 90);
        s.start_date = date!(2026 - 12 - 02);
        s.end_date = Some(date!(2026 - 12 - 18));
        assert!(s.meets_on(date!(2026 - 12 - 02)));
        assert!(!s.meets_on(date!(2026 - 12 - 03))); // Thursday
        assert!(!s.meets_on(date!(2026 - 11 - 30))); // a Monday before the start
        assert!(!s.meets_on(date!(2026 - 12 - 21))); // a Monday after the end
        let days = s.lesson_days(
            date!(2026 - 12 - 01),
            date!(2026 - 12 - 31),
            &[date!(2026 - 12 - 07)],
        );
        assert_eq!(
            days,
            vec![
                date!(2026 - 12 - 02),
                date!(2026 - 12 - 04),
                date!(2026 - 12 - 09),
                date!(2026 - 12 - 11),
                date!(2026 - 12 - 14),
                date!(2026 - 12 - 16),
                date!(2026 - 12 - 18),
            ]
        );
    }

    #[test]
    fn month_bounds_know_month_lengths() {
        assert_eq!(
            month_bounds(date!(2026 - 12 - 15)),
            (date!(2026 - 12 - 01), date!(2026 - 12 - 31))
        );
        assert_eq!(
            month_bounds(date!(2028 - 02 - 10)),
            (date!(2028 - 02 - 01), date!(2028 - 02 - 29))
        );
        assert_eq!(
            month_bounds(date!(2027 - 02 - 28)),
            (date!(2027 - 02 - 01), date!(2027 - 02 - 28))
        );
    }

    #[test]
    fn weekdays_round_trip() {
        let mwf = Weekdays::from_days(&[1, 3, 5]).unwrap();
        assert_eq!(mwf.bits(), 0b10101);
        assert_eq!(mwf.days(), vec![1, 3, 5]);
        assert!(mwf.has(Weekday::Wednesday));
        assert!(!mwf.has(Weekday::Tuesday));
        assert_eq!(Weekdays::from_bits(mwf.bits()), Some(mwf));
        assert_eq!(Weekdays::from_days(&[]), None);
        assert_eq!(Weekdays::from_days(&[0]), None);
        assert_eq!(Weekdays::from_days(&[8]), None);
        assert_eq!(Weekdays::from_bits(0), None);
        assert_eq!(Weekdays::from_bits(128), None);
        assert!(Weekdays::from_days(&[7]).unwrap().has(Weekday::Sunday));
    }

    #[test]
    fn same_day_overlapping_time_clashes() {
        let a = slot(&[1, 3, 5], 9 * 60, 90); // 09:00-10:30
        let b = slot(&[5], 10 * 60, 60); // Friday 10:00-11:00
        assert!(a.clashes_with(&b));
        assert!(b.clashes_with(&a));
    }

    #[test]
    fn back_to_back_lessons_do_not_clash() {
        let a = slot(&[1], 9 * 60, 60); // 09:00-10:00
        let b = slot(&[1], 10 * 60, 60); // 10:00-11:00
        assert!(!a.clashes_with(&b));
    }

    #[test]
    fn different_days_do_not_clash() {
        let mwf = slot(&[1, 3, 5], 9 * 60, 90);
        let tts = slot(&[2, 4, 6], 9 * 60, 90);
        assert!(!mwf.clashes_with(&tts));
    }

    #[test]
    fn groups_in_different_months_do_not_clash() {
        let mut autumn = slot(&[1], 9 * 60, 90);
        autumn.start_date = date!(2026 - 09 - 01);
        autumn.end_date = Some(date!(2026 - 12 - 31));
        let mut spring = slot(&[1], 9 * 60, 90);
        spring.start_date = date!(2027 - 01 - 01);
        assert!(!autumn.clashes_with(&spring));
        // Sharing the last day is a clash.
        spring.start_date = date!(2026 - 12 - 31);
        assert!(autumn.clashes_with(&spring));
    }
}
