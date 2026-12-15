//! Turning money, dates, times and phone numbers into text and back. No database, no web.

use time::Date;
use time::macros::format_description;

/// The most a single price or payment may be (one billion so'm), to catch typing mistakes.
pub const MAX_MONEY: i64 = 1_000_000_000;

/// `1200000` -> `1 200 000` (with non-breaking spaces, so a sum never wraps).
pub fn money(amount: i64) -> String {
    let digits = amount.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('\u{a0}');
        }
        out.push(c);
    }
    if amount < 0 { format!("-{out}") } else { out }
}

/// Reads a sum typed by a person: `1200000`, `1 200 000` or `1'200'000`. Only whole so'm from 0 to
/// `MAX_MONEY`; anything else (letters, decimals, minus) is `None`.
pub fn parse_money(text: &str) -> Option<i64> {
    let digits: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '\'' && *c != '_')
        .collect();
    if digits.is_empty() || digits.len() > 12 || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let amount: i64 = digits.parse().ok()?;
    (amount <= MAX_MONEY).then_some(amount)
}

/// A whole number typed by a person, within `min..=max`.
pub fn parse_int(text: &str, min: i64, max: i64) -> Option<i64> {
    let number: i64 = text.trim().parse().ok()?;
    (min..=max).contains(&number).then_some(number)
}

/// Minutes after midnight -> `09:30`.
pub fn hhmm(minute: i64) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

/// `09:30` or `9:30` -> 570.
pub fn parse_hhmm(text: &str) -> Option<i64> {
    let (hours, minutes) = text.trim().split_once(':')?;
    let hours: i64 = hours.parse().ok()?;
    let minutes: i64 = minutes.parse().ok()?;
    ((0..24).contains(&hours) && (0..60).contains(&minutes)).then_some(hours * 60 + minutes)
}

/// `2026-12-15`, the form of `<input type="date">` and of the database.
pub fn iso_date(date: Date) -> String {
    date.format(format_description!("[year]-[month]-[day]"))
        .expect("a date can always be formatted")
}

pub fn parse_date(text: &str) -> Option<Date> {
    Date::parse(text.trim(), format_description!("[year]-[month]-[day]")).ok()
}

/// `2026-12`, the month of a date (for links and `<input type="month">`).
pub fn iso_month(date: Date) -> String {
    date.format(format_description!("[year]-[month]"))
        .expect("a date can always be formatted")
}

/// `2026-12` -> 1 December 2026.
pub fn parse_month(text: &str) -> Option<Date> {
    parse_date(&format!("{}-01", text.trim()))
}

/// `15.12.2026`, how dates are written in Uzbekistan.
pub fn date(date: Date) -> String {
    date.format(format_description!("[day].[month].[year]"))
        .expect("a date can always be formatted")
}

/// A phone number as typed, trimmed: digits and `+ - ( )` and spaces, 7 to 15 digits.
/// Empty stays empty (`Some("")`); anything else is `None`.
pub fn clean_phone(text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() {
        return Some(String::new());
    }
    let allowed = text
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | '(' | ')' | ' '));
    let digits = text.chars().filter(char::is_ascii_digit).count();
    (allowed && (7..=15).contains(&digits) && text.len() <= 25).then(|| text.to_owned())
}

#[cfg(test)]
mod tests {
    use time::macros::date;

    use super::*;

    #[test]
    fn money_has_thousands_separators() {
        assert_eq!(money(0), "0");
        assert_eq!(money(999), "999");
        assert_eq!(money(1000), "1\u{a0}000");
        assert_eq!(money(1_200_000), "1\u{a0}200\u{a0}000");
        assert_eq!(money(-45_000), "-45\u{a0}000");
    }

    #[test]
    fn typed_money() {
        assert_eq!(parse_money("350000"), Some(350_000));
        assert_eq!(parse_money(" 1 200 000 "), Some(1_200_000));
        assert_eq!(parse_money("1\u{a0}200\u{a0}000"), Some(1_200_000));
        assert_eq!(parse_money("1'200'000"), Some(1_200_000));
        assert_eq!(parse_money("0"), Some(0));
        assert_eq!(parse_money(""), None);
        assert_eq!(parse_money("-5"), None);
        assert_eq!(parse_money("12.5"), None);
        assert_eq!(parse_money("abc"), None);
        assert_eq!(parse_money("1000000001"), None);
        assert_eq!(parse_money("99999999999999999999"), None);
    }

    #[test]
    fn times_of_day() {
        assert_eq!(hhmm(570), "09:30");
        assert_eq!(hhmm(0), "00:00");
        assert_eq!(parse_hhmm("09:30"), Some(570));
        assert_eq!(parse_hhmm("9:05"), Some(545));
        assert_eq!(parse_hhmm("24:00"), None);
        assert_eq!(parse_hhmm("12:60"), None);
        assert_eq!(parse_hhmm("noon"), None);
    }

    #[test]
    fn dates() {
        let d = date!(2026 - 03 - 09);
        assert_eq!(iso_date(d), "2026-03-09");
        assert_eq!(date(d), "09.03.2026");
        assert_eq!(parse_date("2026-03-09"), Some(d));
        assert_eq!(parse_date("2026-02-30"), None);
        assert_eq!(parse_date("09.03.2026"), None);
    }

    #[test]
    fn months() {
        assert_eq!(iso_month(date!(2026 - 03 - 09)), "2026-03");
        assert_eq!(parse_month("2026-03"), Some(date!(2026 - 03 - 01)));
        assert_eq!(parse_month("2026-13"), None);
        assert_eq!(parse_month("march"), None);
    }

    #[test]
    fn phones() {
        assert_eq!(
            clean_phone(" +998 90 123-45-67 "),
            Some("+998 90 123-45-67".to_owned())
        );
        assert_eq!(clean_phone(""), Some(String::new()));
        assert_eq!(clean_phone("123"), None);
        assert_eq!(clean_phone("call me"), None);
    }
}
