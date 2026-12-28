//! Search filters by time, such as `modified:<7d`.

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

const CREATED: &str = "COALESCE(CAST(strftime('%s', substr(json_extract(m.header_fields, '$.jira_created'), 1, 19)) AS INTEGER), m.created)";

/// Attributes every file has, whatever its frontmatter says.
pub const FILE_TIMES: [&str; 3] = ["modified", "updated", "created"];

/// Whether `key:value` can only mean a time: the value is compared (`<7d`) or
/// a `DateRange` like `last_week`, or the key is one of `FILE_TIMES`.
pub fn is_time(key: &str, value: &str) -> bool {
    FILE_TIMES.contains(&key.to_lowercase().as_str())
        || value.starts_with(['<', '>'])
        || DateRange::parse(value).is_some()
}

/// SQL on `markdown_data m` for files with attribute `key` in the time
/// `value`: an age (`<7d`: not older than 7 days, `>1y`: older than a year;
/// units h, d, w, m, y) or a day, month, year or `DateRange` (`2026-12`,
/// `>=2026-12-24`, `last_week`). Without a value yet, all match. `None` if it
/// is no time.
pub fn condition(key: &str, value: &str) -> Option<String> {
    if value.trim_start_matches(['<', '>', '=']).trim().is_empty() {
        return Some("1 = 1".to_string());
    }
    let now = Local::now();
    let (from, mut to) = bounds(value, now)?;
    // "In the last 7 days" leaves out a `due` in the future.
    let is_age = value.trim_end_matches(char::is_alphabetic).len() + 1 == value.len();
    if is_age && to.is_none() && !FILE_TIMES.contains(&key.to_lowercase().as_str()) {
        to = Some(now.timestamp() + 1);
    }
    let within = |time: &str| {
        let limits = [(">=", from), ("<", to)];
        let limits = limits.into_iter().filter_map(|(operator, limit)| Some(format!("{time} {operator} {}", limit?)));
        limits.collect::<Vec<_>>().join(" AND ")
    };
    Some(match key.to_lowercase().as_str() {
        "modified" | "updated" => within(changed_sql!()),
        "created" => within(CREATED),
        _ => {
            // Times are local unless they say that they are UTC.
            let time = "CAST(strftime('%s', substr(value, 1, 19), CASE WHEN value GLOB '*Z' OR value GLOB '*+00*' THEN '+0 days' ELSE 'utc' END) AS INTEGER)";
            let path = key.replace('\'', "''").replace('"', "");
            format!(
                "EXISTS (SELECT 1 FROM (SELECT REPLACE(REPLACE(value, '[[', ''), ']]', '') AS value
                   FROM json_each(m.header_fields, '$.\"{path}\"'))
                 WHERE value GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]*' AND {})",
                within(time)
            )
        }
    })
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
        assert_eq!(condition("due", "<").as_deref(), Some("1 = 1"));
        assert_eq!(condition("due", "soon"), None);
        let limits = |key: &str, value: &str| condition(key, value).unwrap().matches(" INTEGER) ").count();
        assert_eq!((limits("due", "<7d"), limits("due", ">7d"), limits("due", ">=today")), (2, 1, 1));
        assert!(is_time("due", "<soon") && is_time("Created", "2026") && is_time("due", "last_week"));
        assert!(!is_time("due", "2026-12"));
    }
}
