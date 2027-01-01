//! Streaks (spec "Timelapse and streaks"): a day counts once it has `threshold` minutes of study or work.
//! Two freezes a month each cover one missed day. Milestones at 7, 30 and 100 days.

use std::collections::{BTreeMap, HashMap};

use chrono::{Datelike, NaiveDate};
use serde::Serialize;

const FREEZES_PER_MONTH: u32 = 2;
const MILESTONES: [u32; 3] = [7, 30, 100];

/// The "streak" event; `StreakState` in src/streak.ts mirrors it.
#[derive(Serialize, Debug, PartialEq)]
pub(crate) struct Streak {
    pub(crate) days: u32,
    pub(crate) today_minutes: i64,
    pub(crate) today_counted: bool,
    pub(crate) threshold: f64,
    pub(crate) freezes_left: u32,
    pub(crate) milestone: u32,
}

/// `minutes` holds the minutes of each day that has any.
// shortcut: recomputed from the full history on every call, so changing the threshold re-judges past
// days. Store a per-day "counted" flag if that must stick.
pub(crate) fn streak(minutes: &BTreeMap<NaiveDate, f64>, today: NaiveDate, threshold: f64) -> Streak {
    let on = |day: NaiveDate| minutes.get(&day).copied().unwrap_or(0.0);
    let mut days = 0;
    let mut used: HashMap<(i32, u32), u32> = HashMap::new(); // (year, month) -> freezes spent

    // walk forward through every finished day, so a freeze is spent when the miss happens
    let first = minutes.keys().next().copied().unwrap_or(today);
    for day in first.iter_days().take_while(|day| *day < today) {
        let spent = used.entry((day.year(), day.month())).or_default();
        if on(day) >= threshold {
            days += 1;
        } else if days > 0 && *spent < FREEZES_PER_MONTH {
            *spent += 1; // the streak survives, but the day adds nothing
        } else {
            days = 0;
        }
    }

    // today isn't over: it extends the streak once counted, and never breaks it
    let today_counted = on(today) >= threshold;
    days += u32::from(today_counted);
    Streak {
        days,
        today_minutes: on(today) as i64,
        today_counted,
        threshold,
        freezes_left: FREEZES_PER_MONTH - used.get(&(today.year(), today.month())).copied().unwrap_or(0),
        milestone: MILESTONES.into_iter().filter(|m| days >= *m).max().unwrap_or(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Days;

    fn date(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }
    fn today() -> NaiveDate {
        date("2026-10-20")
    }
    /// One char per day ending today, "x" = 30 minutes, "." = missed.
    fn history(pattern: &str) -> BTreeMap<NaiveDate, f64> {
        let start = today() - Days::new(pattern.len() as u64 - 1);
        start.iter_days().zip(pattern.chars()).filter(|(_, c)| *c == 'x').map(|(day, _)| (day, 30.0)).collect()
    }
    fn of(pattern: &str) -> Streak {
        streak(&history(pattern), today(), 25.0)
    }

    #[test]
    fn no_history() {
        let none = Streak { days: 0, today_minutes: 0, today_counted: false, threshold: 25.0, freezes_left: 2, milestone: 0 };
        assert_eq!(streak(&BTreeMap::new(), today(), 25.0), none);
    }

    #[test]
    fn consecutive_days_and_a_today_that_is_not_done_yet() {
        assert_eq!((of("xxx").days, of("xxx.").days), (3, 3));
    }

    #[test]
    fn threshold() {
        for (minutes, threshold, days) in [(24.9, 25.0, 0), (25.0, 25.0, 1), (10.0, 10.0, 1)] {
            assert_eq!(streak(&BTreeMap::from([(today(), minutes)]), today(), threshold).days, days, "{minutes}");
        }
    }

    #[test]
    fn freezes_cover_two_misses_a_month() {
        assert_eq!((of("xx.xx").days, of("xx.xx").freezes_left), (4, 1));
        assert_eq!((of("xx..x").days, of("xx..x").freezes_left), (3, 0));
        assert_eq!(of("xx.x.x.xx").days, 2); // the third miss breaks it
    }

    #[test]
    fn freezes_refill_each_month() {
        // two misses in September, two in October
        let mut minutes = history(&"x".repeat(40));
        for day in ["2026-09-20", "2026-09-25", "2026-10-05", "2026-10-10"] {
            minutes.remove(&date(day));
        }
        assert_eq!(streak(&minutes, today(), 25.0).days, 36);
    }

    #[test]
    fn milestones() {
        for (n, milestone) in [(6, 0), (7, 7), (29, 7), (30, 30), (100, 100), (250, 100)] {
            assert_eq!(of(&"x".repeat(n)).milestone, milestone, "{n}");
        }
    }
}
