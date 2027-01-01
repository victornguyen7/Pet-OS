//! Quick add (spec "Daily to-do list and integrations"): one typed line, such as
//! "MATH 101 HW3 Fri 2h", becomes the fields of a task row.

use std::sync::LazyLock;

use chrono::{Datelike, Days, NaiveDate};
use regex::Regex;
use serde::Serialize;

/// The fields of a new task; whatever the line does not give is None.
#[derive(Serialize, Debug, PartialEq)]
pub(crate) struct NewTask {
    pub(crate) title: String,
    pub(crate) course: Option<String>,
    pub(crate) due_date: Option<String>, // YYYY-MM-DD
    pub(crate) estimate_min: Option<i64>,
}

// words that only lead into a due date ("due on Friday", "by next Fri"); dropped along with it
const DUE_WORDS: [&str; 11] = ["due", "on", "by", "next", "this", "in", "at", "for", "before", "until", "till"];
static ESTIMATE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(?:([0-9]+(?:\.[0-9]+)?)h)?(?:([0-9]+)m)?$").unwrap());
static COURSE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^([a-z]{2,5})\s*([0-9]{2,4}[a-z]?) (.+)$").unwrap());
static MONTH_DAY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^([0-9]{1,2})/([0-9]{1,2})$").unwrap());

/// "2h", "30m", "1.5h" or "1h30m" -> minutes.
fn estimate(token: &str) -> Option<i64> {
    let parts = ESTIMATE.captures(token)?;
    let number = |i: usize| parts.get(i).map_or(Some(0.0), |m| m.as_str().parse::<f64>().ok());
    // a tie rounds to the even minute, as it always has
    let total = (number(1)? * 60.0).round_ties_even() + number(2)?;
    (1.0..1e9).contains(&total).then_some(total as i64)
}

/// 0 for Monday to 6 for Sunday, from the full name, its first three letters, or a usual in-between spelling.
fn weekday(word: &str) -> Option<u32> {
    match word {
        "tues" => return Some(1),
        "thur" | "thurs" => return Some(3),
        _ => {}
    }
    let names = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];
    names.iter().position(|day| word == *day || word == &day[..3]).map(|i| i as u32)
}

/// "today", "tomorrow", a weekday name, "10/23" or "2026-10-23".
fn due(token: &str, today: NaiveDate) -> Option<NaiveDate> {
    let word = token.to_lowercase();
    match word.as_str() {
        "today" | "tod" => return Some(today),
        "tomorrow" | "tmr" => return today.checked_add_days(Days::new(1)),
        _ => {}
    }
    if let Some(day) = weekday(&word) {
        // a weekday that is today means today: a task due in hours must not slip a week
        let ahead = (day + 7 - today.weekday().num_days_from_monday()) % 7;
        return today.checked_add_days(Days::new(ahead.into()));
    }
    if let Some(parts) = MONTH_DAY.captures(&word) {
        let (month, day) = (parts[1].parse().ok()?, parts[2].parse().ok()?);
        let this_year = NaiveDate::from_ymd_opt(today.year(), month, day)?;
        return if this_year >= today { Some(this_year) } else { NaiveDate::from_ymd_opt(today.year() + 1, month, day) };
    }
    // the length keeps "2026-1-2" out: it could as well be part of a title
    let format = match word.len() {
        10 => "%Y-%m-%d",
        8 => "%Y%m%d",
        _ => return None,
    };
    NaiveDate::parse_from_str(&word, format).ok()
}

/// The due date and estimate are read off the end of the line, in either order, so the same words
/// inside a title are left alone. "next Friday" is read as the coming Friday, the same as "Friday".
pub(crate) fn parse_quick_add(text: &str, today: NaiveDate) -> Result<NewTask, String> {
    let mut words: Vec<&str> = text.split_whitespace().collect();
    let (mut due_date, mut estimate_min) = (None, None);
    while let Some(&last) = words.last() {
        if let (None, Some(found)) = (due_date, due(last, today)) {
            due_date = Some(found);
            while words.len() > 1 && DUE_WORDS.contains(&words[words.len() - 2].to_lowercase().as_str()) {
                words.remove(words.len() - 2);
            }
        } else if let (None, Some(found)) = (estimate_min, estimate(last)) {
            estimate_min = Some(found);
        } else {
            break;
        }
        words.pop();
    }

    let line = words.join(" ");
    if line.is_empty() {
        return Err("a task needs a title".into());
    }
    // shortcut: a course is guessed from shape alone (letters then a number, at the start), so
    // "read 100 pages" becomes course READ 100. Match against the known courses if that annoys.
    let (title, course) = match COURSE.captures(&line) {
        Some(parts) => (parts[3].to_string(), Some(format!("{} {}", &parts[1], &parts[2]).to_uppercase())),
        None => (line, None),
    };
    Ok(NewTask { title, course, due_date: due_date.map(|d| d.to_string()), estimate_min })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn try_parse(text: &str) -> Result<NewTask, String> {
        parse_quick_add(text, "2026-10-20".parse().unwrap()) // a Tuesday
    }
    fn parse(text: &str) -> NewTask {
        try_parse(text).unwrap()
    }
    fn task(title: &str, course: Option<&str>, due: Option<&str>, estimate_min: Option<i64>) -> NewTask {
        NewTask { title: title.into(), course: course.map(Into::into), due_date: due.map(Into::into), estimate_min }
    }

    #[test]
    fn the_spec_example_and_a_bare_title() {
        assert_eq!(parse("MATH 101 HW3 Fri 2h"), task("HW3", Some("MATH 101"), Some("2026-10-23"), Some(120)));
        assert_eq!(parse("buy index cards"), task("buy index cards", None, None, None));
    }

    #[test]
    fn estimate_forms() {
        for (text, minutes) in [("30m", Some(30)), ("1.5h", Some(90)), ("1h30m", Some(90)), ("2H", Some(120)), ("0m", None), ("h", None)] {
            assert_eq!(parse(&format!("essay {text}")).estimate_min, minutes, "{text}");
        }
    }

    #[test]
    fn due_forms() {
        for (word, due) in [
            ("today", "2026-10-20"),
            ("tomorrow", "2026-10-21"),
            ("tue", "2026-10-20"), // today's weekday means today, not next week
            ("Monday", "2026-10-26"),
            ("thurs", "2026-10-22"),
            ("10/31", "2026-10-31"),
            ("1/5", "2027-01-05"), // already past this year
            ("2026-11-02", "2026-11-02"),
            ("20261102", "2026-11-02"),
        ] {
            assert_eq!(parse(&format!("essay {word}")).due_date.as_deref(), Some(due), "{word}");
        }
    }

    #[test]
    fn due_and_estimate_in_either_order_with_the_words_before_them() {
        assert_eq!(parse("essay 2h fri"), task("essay", None, Some("2026-10-23"), Some(120)));
        assert_eq!(parse("Math HW 5 next Friday"), task("Math HW 5", None, Some("2026-10-23"), None));
        assert_eq!(parse("essay due on next fri 2h"), task("essay", None, Some("2026-10-23"), Some(120)));
        assert_eq!(parse("essay 2h by tomorrow"), task("essay", None, Some("2026-10-21"), Some(120)));
        assert_eq!(parse("what comes next").title, "what comes next"); // no due date after it
    }

    #[test]
    fn only_the_end_of_the_line_is_read() {
        assert_eq!(parse("read Friday Night Lights sat"), task("read Friday Night Lights", None, Some("2026-10-24"), None));
        assert_eq!(parse("essay 13/40").title, "essay 13/40"); // not a date
        assert_eq!(parse("sunscreen").title, "sunscreen"); // not "sun"
    }

    #[test]
    fn course_forms() {
        assert_eq!(parse("art61a lab 4").course.as_deref(), Some("ART 61A"));
        assert_eq!(parse("math 101 hw3").course.as_deref(), Some("MATH 101"));
        assert_eq!(parse("HW3 fri"), task("HW3", None, Some("2026-10-23"), None));
        assert_eq!(parse("MATH 101"), task("MATH 101", None, None, None)); // nothing left to be the title
        assert_eq!(parse("abc123xyz notes").course, None);
    }

    #[test]
    fn needs_a_title() {
        for text in ["", "   ", "fri 2h", "due on fri"] {
            assert_eq!(try_parse(text), Err("a task needs a title".into()), "{text:?}");
        }
    }
}
