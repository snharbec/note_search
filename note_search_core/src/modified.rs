//! The search filter `modified:`, by the time a file was changed.

use crate::search_criteria::DateRange;
use chrono::{DateTime, Duration, Local, Months, NaiveDate};
use regex::Regex;
use std::sync::LazyLock;

/// When a file was changed, SQL on `markdown_data m`. JIRA issues have the
/// time of their import as `updated`, but the real one in the frontmatter.
macro_rules! changed_sql {
    () => {
        "COALESCE(CAST(strftime('%s', substr(json_extract(m.header_fields, '$.jira_updated'), 1, 19)) AS INTEGER), m.updated)"
    };
}
pub(crate) use changed_sql;

/// SQL on `markdown_data m` for the value of `modified:`, either an age
/// (`<7d`: not older than 7 days, `>1y`: older than a year; units h, d, w, m,
/// y) or a day, month, year or `DateRange` (`2026-12`, `>=2026-12-24`,
/// `last_week`). `None` if there is no value yet; a wrong one matches nothing.
pub fn condition(value: &str) -> Option<String> {
    if value.trim_start_matches(['<', '>', '=']).trim().is_empty() {
        return None;
    }
    let Some((from, to)) = bounds(value, Local::now()) else {
        return Some("0 = 1".to_string());
    };
    let limits = [(">=", from), ("<", to)];
    let limits = limits
        .into_iter()
        .filter_map(|(operator, time)| Some(format!("{} {operator} {}", changed_sql!(), time?)));
    Some(limits.collect::<Vec<_>>().join(" AND "))
}

/// The first second that matches and the first one after it that doesn't.
fn bounds(value: &str, now: DateTime<Local>) -> Option<(Option<i64>, Option<i64>)> {
    static AGE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d{1,5})([hdwmy])$").unwrap());
    let value = value.trim().to_lowercase();
    let (operator, value) = [">=", "<=", ">", "<"]
        .into_iter()
        .find_map(|operator| Some((operator, value.strip_prefix(operator)?.trim())))
        .unwrap_or(("", &value));

    if let Some(age) = AGE.captures(value) {
        let number: u32 = age[1].parse().ok()?;
        let time = match &age[2] {
            "h" => now.checked_sub_signed(Duration::hours(number.into())),
            "d" => now.checked_sub_signed(Duration::days(number.into())),
            "w" => now.checked_sub_signed(Duration::weeks(number.into())),
            "m" => now.checked_sub_months(Months::new(number)),
            _ => now.checked_sub_months(Months::new(number * 12)),
        }?
        .timestamp();
        return Some(if operator.starts_with('>') { (None, Some(time)) } else { (Some(time), None) });
    }

    let (first, last) = days(value)?;
    let start = |day: NaiveDate| {
        Some(day.and_hms_opt(0, 0, 0)?.and_local_timezone(Local).earliest()?.timestamp())
    };
    let (from, to) = (start(first)?, start(last.succ_opt()?)?);
    Some(match operator {
        "<" => (None, Some(from)),
        "<=" => (None, Some(to)),
        ">" => (Some(to), None),
        ">=" => (Some(from), None),
        _ => (Some(from), Some(to)),
    })
}

/// The first and last day of a day, month, year or `DateRange`.
fn days(value: &str) -> Option<(NaiveDate, NaiveDate)> {
    let day = |text: &str| NaiveDate::parse_from_str(text, "%Y%m%d").ok();
    if let Some(range) = DateRange::parse(value) {
        let (first, last) = range.to_date_range();
        return Some((day(&first)?, day(&last)?));
    }
    static DATE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(\d{4})(?:-(\d{2})(?:-(\d{2}))?|(\d{2})(\d{2}))?$").unwrap());
    let date = DATE.captures(value)?;
    let part = |i: usize, j: usize| date.get(i).or(date.get(j)).map(|m| m.as_str());
    let (month, day_of_month) = (part(2, 4), part(3, 5));
    let first = day(&format!("{}{}{}", &date[1], month.unwrap_or("01"), day_of_month.unwrap_or("01")))?;
    let months = match (month, day_of_month) {
        (_, Some(_)) => return Some((first, first)),
        (Some(_), None) => 1,
        (None, None) => 12,
    };
    Some((first, first.checked_add_months(Months::new(months))?.pred_opt()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn time(text: &str) -> DateTime<Local> {
        let time = chrono::NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M").unwrap();
        time.and_local_timezone(Local).unwrap()
    }

    #[test]
    fn test_bounds() {
        let at = |text: &str| Some(time(text).timestamp());
        let bounds = |value: &str| bounds(value, time("2026-12-28 12:00"));
        for age in ["<7d", "<=7d", "7d", "<1w", "< 7D"] {
            assert_eq!(bounds(age), Some((at("2026-12-21 12:00"), None)), "{age}");
        }
        assert_eq!(bounds("<3h"), Some((at("2026-12-28 09:00"), None)));
        assert_eq!(bounds(">2m"), Some((None, at("2026-10-28 12:00"))));
        assert_eq!(bounds(">1y"), Some((None, at("2025-12-28 12:00"))));

        let (day, next) = (at("2026-12-24 00:00"), at("2026-12-25 00:00"));
        assert_eq!(bounds("2026-12-24"), Some((day, next)));
        assert_eq!(bounds("20261224"), Some((day, next)));
        assert_eq!(bounds("<2026-12-24"), Some((None, day)));
        assert_eq!(bounds("<=2026-12-24"), Some((None, next)));
        assert_eq!(bounds(">2026-12-24"), Some((next, None)));
        assert_eq!(bounds(">=2026-12-24"), Some((day, None)));
        assert_eq!(bounds("2026-12"), Some((at("2026-12-01 00:00"), at("2027-01-01 00:00"))));
        assert_eq!(bounds("2026"), Some((at("2026-01-01 00:00"), at("2027-01-01 00:00"))));
        assert!(super::bounds("last_week", Local::now()).is_some());

        for wrong in ["soon", "<7", "7x", "2026-13", "2026-02-30", "0 OR 1"] {
            assert_eq!(bounds(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn test_condition() {
        for unfinished in ["", "<", ">="] {
            assert_eq!(condition(unfinished), None);
        }
        assert_eq!(condition("soon").as_deref(), Some("0 = 1"));
        assert_eq!(condition("2026").unwrap().matches(" AND ").count(), 1);
    }
}
