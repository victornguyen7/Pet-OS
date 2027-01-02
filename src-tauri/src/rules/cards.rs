//! The cards (N-3 to N-5): which ones there should be, which one may open now, and what each says.
//! Storing them and telling the windows is in cards.rs; drawing them in src/card.ts.

use chrono::{NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::labels::Mode;
use crate::tasks::{minutes_text, Task};

/// An open card shrinks into the notch after this long.
pub(crate) const OPEN_SECS: i64 = 15;
/// At most so many page-label cards a day, and never more than these waiting.
pub(crate) const PAGES: usize = 3;
/// "Once at 8 PM", and what the button offers.
const EVENING: u32 = 20;
/// "When the day's first activity is noted": a task that comes later in the day (typed at noon, say) gets no
/// morning card, but one from the first sync does.
const MORNING_SECS: i64 = 60 * 60;
const LATER_SECS: i64 = 60 * 60;
/// "Did you submit it?" opens at most once in this long; the others wait in the count.
pub(crate) const ASK_AGAIN_SECS: i64 = 60 * 60;
/// "Tasks left" shows so many tasks, then how many more there are.
const SHOWN: usize = 3;
/// The drift card has no row in the database, so its id is one SQLite never gives.
pub(crate) const DRIFT: i64 = 0;

/// In the order of N-4: the first goes first.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Kind {
    Drift,
    Due,
    Tasks,
    Submitted,
    Page,
}

/// Why there should be a card. `key` is unique, so there is one card per reason, also after a crash.
#[derive(Debug, PartialEq)]
pub(crate) struct Reason {
    pub(crate) key: String,
    pub(crate) kind: Kind,
    pub(crate) about: Option<i64>, // a task's id
    pub(crate) new: bool,          // false: it only keeps a card that is there already
}

fn overdue(t: &Task) -> bool {
    t.left_min.is_some_and(|left| left <= 0.0)
}

/// The card's tasks: what is still due today, the most urgent first, then what is overdue, the newest first. So
/// today's work is never behind old tasks, and the oldest end up in "+4 more". Without tasks that are gone from
/// their source: they stay in the app's list, and would be here every day until the user ticks them.
fn tasks_left(tasks: &[Task], today: NaiveDate) -> Vec<&Task> {
    let today = today.to_string();
    let mut left: Vec<&Task> = tasks.iter().filter(|t| !t.done && !t.removed && t.due.as_ref().is_some_and(|due| *due <= today)).collect();
    left.sort_by(|a, b| {
        let minutes = |t: &Task| t.left_min.unwrap_or(0.0).abs();
        overdue(a).cmp(&overdue(b)).then(minutes(a).total_cmp(&minutes(b)))
    });
    left
}

/// Every reason the tasks give at `now`, in local time. `active` is how long ago the day's first activity was noted.
/// A waiting card whose reason is not among them goes.
pub(crate) fn reasons(tasks: &[Task], now: NaiveDateTime, active: Option<i64>) -> Vec<Reason> {
    let today = now.date();
    let mut out = Vec::new();
    for t in tasks {
        let (kind, key) = if t.soon && !t.removed {
            (Kind::Due, format!("due:{}:{today}", t.id))
        } else if t.ask_submitted && !t.asked_since_due {
            // a new due time that passes is a new question
            (Kind::Submitted, format!("submitted:{}:{}", t.id, t.due_at.as_ref().or(t.due.as_ref()).map_or("", |d| d)))
        } else {
            continue;
        };
        out.push(Reason { key, kind, about: Some(t.id), new: true });
    }
    if !tasks_left(tasks, today).is_empty() {
        // the evening's card takes the morning's place, so "Remind me at 8 PM" has nothing else to do
        let (key, new) = if now.hour() >= EVENING {
            (format!("tasks:{today}:evening"), true)
        } else {
            (format!("tasks:{today}:morning"), active.is_some_and(|secs| secs < MORNING_SECS))
        };
        out.push(Reason { key, kind: Kind::Tasks, about: None, new });
    }
    out
}

/// A stored card that waits for an answer.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Waiting {
    pub(crate) id: i64,
    pub(crate) kind: Kind,
    pub(crate) about: Option<String>, // a task's id, the key of an app or site, or a page as `page_of` in cards.rs reads it
    pub(crate) opened: bool,          // it has opened by itself once; now it sits in the notch
}

/// The card that opens by itself now, if any: each does so once.
/// `focused`: the keeper is on, the user is on a break, or an app is in full screen. `busy`: the pet is showing or
/// saying something. `asked`: a "Did you submit it?" has opened within ASK_AGAIN_SECS.
pub(crate) fn opens(waiting: &[Waiting], focused: bool, busy: bool, somebody_there: bool, asked: bool) -> Option<i64> {
    if busy || !somebody_there {
        return None;
    }
    // a question adds to a count that is there already: a pile of them must not open one after the other
    let quiet = waiting.iter().any(|w| w.opened);
    let may = |w: &&Waiting| !w.opened && (w.kind <= Kind::Due || (!focused && (w.kind == Kind::Tasks || !quiet) && !(asked && w.kind == Kind::Submitted)));
    waiting.iter().filter(may).min_by_key(|w| (w.kind, w.id)).map(|w| w.id)
}

/// The card a click on the notch brings back: the most urgent, whatever the user is doing.
pub(crate) fn first(waiting: &[Waiting]) -> Option<i64> {
    waiting.iter().min_by_key(|w| (w.kind, w.id)).map(|w| w.id)
}

/// "Remind me later": in an hour, or in half the time that is left if that is sooner.
pub(crate) fn later_secs(left_min: Option<f64>) -> i64 {
    left_min.map_or(LATER_SECS, |left| LATER_SECS.min((left * 30.0) as i64))
}

// ---- What a card says ----

#[derive(Serialize, Clone, Debug, PartialEq)]
pub(crate) struct Button {
    pub(crate) answer: String, // the only thing a window sends back, with the card's id
    pub(crate) text: String,
}

fn button(answer: impl Into<String>, text: impl Into<String>) -> Button {
    Button { answer: answer.into(), text: text.into() }
}

/// A card as the windows draw it (`Card` in src/card.ts). The first button is the main one, except on a page label.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub(crate) struct Card {
    pub(crate) id: i64,
    pub(crate) kind: Kind,
    pub(crate) top: String, // beside the camera
    pub(crate) title: String,
    pub(crate) sub: String,
    pub(crate) left: String,                // the time left, on the right
    pub(crate) late: bool,                  // `sub` is about something overdue
    pub(crate) rows: Vec<(String, String, bool)>, // the other tasks, when each is due, and whether it is overdue
    pub(crate) buttons: Vec<Button>,
    pub(crate) key: String,         // on a label for a whole app or site: its key, as in app_rule
    pub(crate) guess: Option<Mode>, // on a label for one page: the button to outline
}

impl Card {
    pub(crate) fn has(&self, answer: &str) -> bool {
        self.buttons.iter().any(|b| b.answer == answer)
    }
}

/// "MATH 101 Homework 5": the course first, unless the title has it already.
fn full_name(t: &Task) -> String {
    match &t.course {
        Some(course) if !t.title.to_lowercase().contains(&course.to_lowercase()) => format!("{course} {}", t.title),
        _ => t.title.clone(),
    }
}

/// "tonight at 11:59 PM", "tomorrow", "on Fri, Jan 8 at 5:00 PM".
// shortcut: always a 12-hour clock, as in the app's own words; format it in the page if that bothers someone
fn when(t: &Task, today: NaiveDate) -> String {
    let time = t.due_time.as_ref().and_then(|time| NaiveTime::parse_from_str(time, "%H:%M").ok());
    let Some(day) = t.due.as_ref().and_then(|day| day.parse::<NaiveDate>().ok()) else { return String::new() };
    let day = match (day - today).num_days() {
        0 if time.is_some_and(|time| time.hour() >= 18) => "tonight".into(),
        0 => "today".into(),
        1 => "tomorrow".into(),
        -1 => "yesterday".into(),
        _ => day.format("on %a, %b %-d").to_string(),
    };
    time.map_or(day.clone(), |time| format!("{day} at {}", time.format("%-I:%M %p")))
}

fn capital(text: &str) -> String {
    let mut rest = text.chars();
    rest.next().map_or(String::new(), |first| first.to_uppercase().chain(rest).collect())
}

/// The same with the day first: "Tonight at 11:59 PM", "Overdue: yesterday at 5:00 PM".
fn when_or_overdue(t: &Task, today: NaiveDate) -> String {
    if overdue(t) { format!("Overdue: {}", when(t, today)) } else { capital(&when(t, today)) }
}

fn start(t: &Task) -> Button {
    button(format!("start:{}", t.id), format!("Start {}", t.title))
}

/// None once its task, or the last of its tasks, is no longer there.
pub(crate) fn task_card(id: i64, kind: Kind, about: Option<i64>, tasks: &[Task], now: NaiveDateTime) -> Option<Card> {
    let today = now.date();
    let all = if kind == Kind::Tasks { tasks_left(tasks, today) } else { tasks.iter().filter(|t| Some(t.id) == about).collect() };
    let t = all.first()?;
    let (due, late) = (when(t, today), overdue(t));
    let left = if late { String::new() } else { minutes_text(t.left_min.unwrap_or(0.0)) };
    let (title, later, key, guess) = (full_name(t), button("later", "Remind me later"), String::new(), None);
    Some(match kind {
        Kind::Tasks => Card {
            top: format!("{} task{} left", all.len(), if all.len() == 1 { "" } else { "s" }),
            sub: if late { format!("Overdue: was due {due}") } else { format!("Due {due}") },
            left,
            late,
            rows: {
                let more = all.get(SHOWN..).unwrap_or_default();
                let old = more.iter().filter(|t| overdue(t)).count();
                let shown = all[1..].iter().take(SHOWN - 1).map(|t| (full_name(t), when_or_overdue(t, today), overdue(t)));
                let count = if old > 0 { format!("{old} overdue") } else { String::new() };
                shown.chain((!more.is_empty()).then(|| (format!("+{} more", more.len()), count, old > 0))).collect()
            },
            buttons: vec![start(t), if now.hour() < EVENING { button("evening", "Remind me at 8 PM") } else { later }],
            id, kind, title, key, guess,
        },
        Kind::Due => Card {
            top: "Due soon".into(),
            sub: format!("Due {due}. Needs about {}.", minutes_text(t.work_min)),
            left,
            late,
            rows: vec![],
            buttons: vec![start(t), later],
            id, kind, title, key, guess,
        },
        Kind::Submitted => Card {
            top: "Did you submit it?".into(),
            sub: format!("It was due {due}."),
            left: String::new(),
            late: false, // a question, not a warning
            rows: vec![],
            buttons: vec![button("yes", "Yes"), button("no", "Not yet")],
            id, kind, title, key, guess,
        },
        Kind::Drift | Kind::Page => return None,
    })
}

/// The question about an app or a site nothing knows; the answer holds for all of it.
pub(crate) fn page_card(id: i64, key: &str, name: &str, site: bool) -> Card {
    let what = if site { "site" } else { "app" };
    Card {
        id,
        kind: Kind::Page,
        top: format!("What is this {what} for?"),
        title: name.into(),
        sub: format!("I'll remember your answer for the whole {what}."),
        left: String::new(),
        late: false,
        rows: vec![],
        buttons: mode_buttons(),
        key: key.into(),
        guess: None,
    }
}

fn mode_buttons() -> Vec<Button> {
    ["Work", "Study", "Relax", "Life"].map(|mode| button(mode.to_lowercase(), mode)).into()
}

/// The question about one page. `guess`: the classifier's, when it was asked and not sure. `day`: when a random page
/// was open; that card never shows a guess, because its answer is to test the classifier and must not follow it.
pub(crate) fn one_page_card(id: i64, title: &str, site: &str, guess: Option<Mode>, day: Option<(NaiveDate, NaiveDate)>) -> Card {
    let looks = guess.and_then(|mode| json!(mode).as_str().map(|mode| format!("Looks like {mode} to me.")));
    let sub = match day {
        Some((day, today)) if (today - day).num_days() == 1 => format!("{site}, yesterday"),
        Some((day, _)) => format!("{site}, {}", day.format("on %a, %b %-d")),
        None => [Some(format!("{site}.")), looks].into_iter().flatten().collect::<Vec<_>>().join(" "),
    };
    Card {
        id,
        kind: Kind::Page,
        top: if day.is_some() { "What was this page for?".into() } else { "What is this page for?".into() },
        title: if title.is_empty() { site.into() } else { title.into() },
        sub,
        left: String::new(),
        late: false,
        rows: vec![],
        buttons: mode_buttons(),
        key: String::new(),
        guess: guess.filter(|_| day.is_none()),
    }
}

/// The task a drift card leads back to: the open one that is due next.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Next {
    pub(crate) id: i64,
    title: String,
    due: String,
}

pub(crate) fn next_task(tasks: &[Task], today: NaiveDate) -> Option<Next> {
    let ahead = tasks.iter().filter(|t| !t.done && !t.removed && t.left_min.is_some_and(|left| left > 0.0));
    let t = ahead.min_by(|a, b| a.left_min.partial_cmp(&b.left_min).unwrap_or(std::cmp::Ordering::Equal))?;
    Some(Next { id: t.id, title: t.title.clone(), due: when(t, today) })
}

/// Ladder steps 2 and 3, in the user's chosen `voice`. Without a task there is nothing to go back to that the pet
/// knows, so there is only the break.
pub(crate) fn drift_card(voice: &str, min: i64, what: &str, task: Option<&Next>) -> Card {
    // the name last: it can be long, and is cut at its end
    let (title, line) = match voice {
        "sassy" => (format!("{min} minutes deep in {what}"), "The work is still waiting."),
        "roast" => (format!("{min} minutes of {what}?"), "The work won't finish itself."),
        _ => (format!("{min} minutes on {what}"), "Ready to get back to it?"),
    };
    let mut buttons = vec![button("break", "I'm on a break")];
    if let Some(t) = task {
        buttons.insert(0, button(format!("back:{}", t.id), format!("Back to {}", t.title)));
    }
    Card {
        id: DRIFT,
        kind: Kind::Drift,
        top: String::new(),
        title,
        sub: task.map_or(line.into(), |t| format!("Due {}: {}", t.due, t.title)),
        left: String::new(),
        late: false,
        rows: vec![],
        buttons,
        key: String::new(),
        guess: None,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn at(text: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M").unwrap()
    }
    /// A task due on Jan 4, 2027, or another day, seen at `now`.
    pub(crate) fn task(id: i64, title: &str, due: &str, time: Option<&str>, now: NaiveDateTime) -> Task {
        let until = match time {
            Some(time) => at(&format!("{due} {time}")),
            None => at(&format!("{due} 00:00")) + chrono::Days::new(1),
        };
        let left = (until - now).num_seconds() as f64 / 60.0;
        Task {
            id,
            title: title.into(),
            course: None,
            due: Some(due.into()),
            due_at: time.map(|time| format!("{due}T{time}:00Z")),
            due_time: time.map(Into::into),
            estimate_min: None,
            done: false,
            source: None,
            removed: false,
            spent_min: 0.0,
            page: false,
            same_as: None,
            left_min: Some(left),
            work_min: 60.0,
            soon: left > 0.0 && left < 120.0,
            ask_submitted: false,
            asked_since_due: false,
        }
    }
    /// Something for the pet's own tests to lead back to: task 1.
    pub(crate) fn next() -> Option<Next> {
        Some(Next { id: 1, title: "Lab".into(), due: "tomorrow".into() })
    }
    fn waiting(id: i64, kind: Kind, opened: bool) -> Waiting {
        Waiting { id, kind, about: None, opened }
    }
    fn keys(reasons: &[Reason]) -> Vec<(&str, bool)> {
        reasons.iter().map(|r| (r.key.as_str(), r.new)).collect()
    }

    #[test]
    fn tasks_left_in_the_morning_and_at_eight() {
        let day = |now: &str, active| {
            let now = at(now);
            let tasks = [
                task(1, "Essay", "2027-01-04", Some("23:59"), now), task(2, "Later", "2027-01-05", None, now),
                task(3, "Missed", "2027-01-03", None, now),
            ];
            reasons(&tasks, now, active)
        };
        assert_eq!(keys(&day("2027-01-04 08:00", Some(0))), [("tasks:2027-01-04:morning", true)]);
        // nothing noted yet, or long ago: no new card, but one that waits may stay
        assert_eq!(keys(&day("2027-01-04 08:00", None)), [("tasks:2027-01-04:morning", false)]);
        assert_eq!(keys(&day("2027-01-04 12:00", Some(3600))), [("tasks:2027-01-04:morning", false)]);
        assert_eq!(keys(&day("2027-01-04 19:59", Some(9999))), [("tasks:2027-01-04:morning", false)]);
        assert_eq!(keys(&day("2027-01-04 20:00", Some(9999))), [("tasks:2027-01-04:evening", true)]);
        // the next day has its own; tasks that are overdue count until they are done, tomorrow's and undated ones never
        assert_eq!(keys(&day("2027-01-05 00:01", Some(0))), [("tasks:2027-01-05:morning", true)]);
        assert_eq!(keys(&day("2027-02-01 09:00", Some(0))), [("tasks:2027-02-01:morning", true)]);
        let now = at("2027-01-04 20:00");
        let undated = Task { due: None, left_min: None, ..task(4, "Some day", "2027-01-04", None, now) };
        assert_eq!(reasons(&[undated, task(2, "Later", "2027-01-05", None, now)], now, Some(0)), []);
        let done = |t| Task { done: true, ..t };
        assert_eq!(reasons(&[done(task(1, "Essay", "2027-01-04", None, now)), done(task(3, "Missed", "2027-01-03", None, now))], now, Some(0)), []);
        // gone from its source: not a reason, and not in the count
        let gone = |t| Task { removed: true, ..t };
        assert_eq!(reasons(&[gone(task(1, "Essay", "2027-01-04", None, now)), gone(task(3, "Missed", "2027-01-03", None, now))], now, Some(0)), []);
        let both = [gone(task(1, "Essay", "2027-01-04", None, now)), task(3, "Missed", "2027-01-03", None, now)];
        assert_eq!(task_card(9, Kind::Tasks, None, &both, now).map(|card| (card.top, card.title)), Some(("1 task left".into(), "Missed".into())));
        // its time is past, but it is not done
        assert_eq!(keys(&reasons(&[task(2, "Quiz", "2027-01-04", Some("10:00"), now)], now, None)), [("tasks:2027-01-04:evening", true)]);
    }

    #[test]
    fn due_soon_once_a_day_and_submitted_once_per_due_time() {
        let now = at("2027-01-04 10:00");
        let soon = task(7, "Quiz", "2027-01-04", Some("11:30"), now);
        assert_eq!(reasons(&[soon], now, None)[0], Reason { key: "due:7:2027-01-04".into(), kind: Kind::Due, about: Some(7), new: true });
        let passed = |time| Task { ask_submitted: true, ..task(7, "Quiz", "2027-01-04", Some(time), now) };
        // not done, so it is among the tasks left too
        assert_eq!(keys(&reasons(&[passed("09:00")], now, None)), [("submitted:7:2027-01-04T09:00:00Z", true), ("tasks:2027-01-04:morning", false)]);
        assert_eq!(keys(&reasons(&[passed("09:30")], now, None))[0], ("submitted:7:2027-01-04T09:30:00Z", true));
        // asked by a bubble, before there were cards
        assert!(reasons(&[Task { asked_since_due: true, ..passed("09:00") }], now, None).iter().all(|r| r.kind == Kind::Tasks));
    }

    #[test]
    fn one_at_a_time_in_order() {
        use Kind::*;
        let all = [waiting(1, Page, false), waiting(2, Submitted, false), waiting(3, Tasks, false), waiting(4, Due, false), waiting(5, Due, false)];
        assert_eq!(opens(&all, false, false, true, false), Some(4));
        assert_eq!((opens(&all, false, true, true, false), opens(&all, false, false, false, false)), (None, None));
        // each opens once; then the next
        let mut left = all.to_vec();
        let mut order = vec![];
        while let Some(id) = opens(&left, false, false, true, false) {
            order.push(id);
            left.retain(|w| w.id != id); // answered at once
        }
        assert_eq!(order, [4, 5, 3, 2, 1]);
        assert_eq!((first(&all), first(&[])), (Some(4), None));
    }

    #[test]
    fn only_due_soon_while_focused() {
        use Kind::*;
        for kind in [Tasks, Submitted, Page] {
            assert_eq!(opens(&[waiting(1, kind, false)], true, false, true, false), None, "{kind:?}");
            assert_eq!(opens(&[waiting(1, kind, false), waiting(2, Due, false)], true, false, true, false), Some(2));
        }
    }

    #[test]
    fn a_pile_of_questions_does_not_open_one_after_the_other() {
        use Kind::*;
        let pile = [waiting(1, Submitted, true), waiting(2, Submitted, false), waiting(3, Page, false)];
        assert_eq!(opens(&pile, false, false, true, false), None);
        // what is due still opens, and so do the day's tasks
        assert_eq!(opens(&[waiting(1, Page, true), waiting(2, Tasks, false)], false, false, true, false), Some(2));
        assert_eq!(opens(&[waiting(1, Due, true), waiting(2, Due, false)], false, false, true, false), Some(2));
        assert_eq!(first(&pile), Some(1));
    }

    #[test]
    fn later_is_never_too_late() {
        assert_eq!([None, Some(600.0), Some(120.0), Some(30.0)].map(later_secs), [3600, 3600, 3600, 900]);
    }

    #[test]
    fn what_the_task_cards_say() {
        let now = at("2027-01-04 16:19");
        let math = Task { course: Some("MATH 101".into()), ..task(1, "Homework 5", "2027-01-04", Some("23:59"), now) };
        let quiz = Task { course: Some("Art 100".into()), ..task(2, "ART 100 quiz", "2027-01-04", Some("17:00"), now) };
        let all = [math, quiz, task(3, "Reading", "2027-01-04", None, now), task(4, "Lab", "2027-01-04", None, now)];
        let texts = |card: &Card| card.buttons.iter().map(|b| format!("{} {}", b.answer, b.text)).collect::<Vec<_>>();
        let card = task_card(9, Kind::Tasks, None, &all, now).unwrap();
        assert_eq!((card.top.as_str(), card.title.as_str(), card.sub.as_str(), card.left.as_str()), ("4 tasks left", "ART 100 quiz", "Due today at 5:00 PM", "41 min"));
        assert_eq!(card.rows, [("MATH 101 Homework 5".into(), "Tonight at 11:59 PM".into(), false), ("Reading".into(), "Today".into(), false), ("+1 more".into(), "".into(), false)]);
        assert_eq!(texts(&card), ["start:2 Start ART 100 quiz", "evening Remind me at 8 PM"]);
        let evening = task_card(9, Kind::Tasks, None, &all[2..3], at("2027-01-04 20:00")).unwrap();
        assert_eq!((evening.top.as_str(), texts(&evening)[1].as_str()), ("1 task left", "later Remind me later"));

        let due = task_card(9, Kind::Due, Some(1), &all, now).unwrap();
        assert_eq!((due.title.as_str(), due.sub.as_str(), due.left.as_str()), ("MATH 101 Homework 5", "Due tonight at 11:59 PM. Needs about 1 h.", "7 h 40 min"));
        let asked = task_card(9, Kind::Submitted, Some(2), &all, at("2027-01-06 09:00")).unwrap();
        assert_eq!((asked.sub.as_str(), texts(&asked)), ("It was due on Mon, Jan 4 at 5:00 PM.", vec!["yes Yes".into(), "no Not yet".into()]));
        assert!(asked.has("yes") && !asked.has("start:2") && !asked.has(""));
        // its task is gone
        assert_eq!((task_card(9, Kind::Due, Some(8), &all, now), task_card(9, Kind::Tasks, None, &[], now)), (None, None));
    }

    #[test]
    fn old_tasks_never_hide_what_is_due_today() {
        let now = at("2027-01-04 16:19");
        let row = |name: &str, due: &str, late| (name.to_string(), due.to_string(), late);
        let tasks = [
            task(1, "Ancient", "2026-09-01", None, now), task(2, "Old", "2027-01-01", Some("17:00"), now),
            task(3, "Yesterday", "2027-01-03", None, now), task(4, "Quiz", "2027-01-04", Some("10:00"), now),
            task(5, "Essay", "2027-01-04", Some("23:59"), now), task(6, "Tomorrow", "2027-01-05", None, now),
        ];
        let card = task_card(9, Kind::Tasks, None, &tasks, now).unwrap();
        assert_eq!((card.top.as_str(), card.title.as_str(), card.sub.as_str(), card.late), ("5 tasks left", "Essay", "Due tonight at 11:59 PM", false));
        assert_eq!(card.rows, [row("Quiz", "Overdue: today at 10:00 AM", true), row("Yesterday", "Overdue: yesterday", true), row("+2 more", "2 overdue", true)]);
        // only overdue ones: said in words on the first line too, and no time is left
        let card = task_card(9, Kind::Tasks, None, &tasks[..2], now).unwrap();
        assert_eq!((card.title.as_str(), card.sub.as_str(), card.left.as_str(), card.late), ("Old", "Overdue: was due on Fri, Jan 1 at 5:00 PM", "", true));
        assert_eq!(card.rows, [row("Ancient", "Overdue: on Tue, Sep 1", true)]);
        assert!(card.has("start:2"));
    }

    #[test]
    fn a_task_that_is_gone_is_never_due_soon_nor_led_back_to() {
        let now = at("2027-01-04 10:00");
        let soon = task(7, "Quiz", "2027-01-04", Some("11:30"), now);
        let gone = Task { removed: true, ..task(7, "Quiz", "2027-01-04", Some("11:30"), now) };
        assert!(reasons(&[soon], now, None).iter().any(|r| r.kind == Kind::Due));
        assert_eq!(reasons(&[gone], now, None), []); // so a card that waits for it closes too
        let all = [Task { removed: true, ..task(7, "Quiz", "2027-01-04", Some("11:30"), now) }, task(8, "Essay", "2027-01-05", None, now)];
        assert_eq!((next_task(&all, now.date()).map(|next| next.id), next_task(&all[..1], now.date())), (Some(8), None));
    }

    #[test]
    fn what_the_card_about_one_page_says() {
        let day = |text: &str| text.parse::<NaiveDate>().unwrap();
        let unsure = one_page_card(3, "Repo", "GitHub", Some(Mode::Work), None);
        assert_eq!((unsure.top.as_str(), unsure.title.as_str(), unsure.sub.as_str(), unsure.guess), ("What is this page for?", "Repo", "GitHub. Looks like work to me.", Some(Mode::Work)));
        assert!(unsure.has("life") && !unsure.has("private") && unsure.key.is_empty());
        assert_eq!(one_page_card(3, "", "GitHub", None, None).title, "GitHub"); // a page without a title
        // the random page: nothing on it shows what the classifier thinks
        let test = one_page_card(3, "Repo", "GitHub", Some(Mode::Work), Some((day("2027-01-03"), day("2027-01-04"))));
        assert_eq!((test.top.as_str(), test.sub.as_str(), test.guess), ("What was this page for?", "GitHub, yesterday", None));
        assert_eq!(test, one_page_card(3, "Repo", "GitHub", Some(Mode::Relax), Some((day("2027-01-03"), day("2027-01-04")))));
        assert_eq!(one_page_card(3, "Repo", "GitHub", None, Some((day("2027-01-03"), day("2027-01-05")))).sub, "GitHub, on Sun, Jan 3");
    }

    #[test]
    fn did_you_submit_it_opens_once_an_hour() {
        use Kind::*;
        let all = [waiting(1, Submitted, false), waiting(2, Submitted, false), waiting(3, Page, false)];
        assert_eq!((opens(&all, false, false, true, false), opens(&all[..2], false, false, true, true)), (Some(1), None));
        // the others are not held up by it, and a click brings it all the same
        assert_eq!((opens(&all, false, false, true, true), first(&all)), (Some(3), Some(1)));
        assert_eq!(opens(&[all[0].clone(), waiting(4, Tasks, false)], false, false, true, true), Some(4));
    }

    #[test]
    fn what_the_drift_and_page_cards_say() {
        let now = at("2027-01-04 16:19");
        let next = next_task(&[task(1, "Lab", "2027-01-05", None, now), task(2, "Old", "2027-01-03", None, now)], now.date()).unwrap();
        let card = drift_card("gentle", 5, "YouTube", Some(&next));
        assert_eq!((card.title.as_str(), card.sub.as_str()), ("5 minutes on YouTube", "Due tomorrow: Lab"));
        assert!(card.has("back:1") && card.has("break") && card.buttons[0].text == "Back to Lab");
        // nothing to go back to that the pet knows
        let alone = drift_card("gentle", 5, "YouTube", None);
        assert_eq!((alone.sub.as_str(), alone.buttons.len(), alone.has("break")), ("Ready to get back to it?", 1, true));
        let titles: std::collections::BTreeSet<String> = ["gentle", "sassy", "roast"].map(|v| drift_card(v, 5, "X", None).title).into();
        assert_eq!(titles.len(), 3);
        assert_eq!(drift_card("sassy", 5, "Instagram", None).title, "5 minutes deep in Instagram");
        let page = page_card(3, "com.apple.preview", "Preview", false);
        assert_eq!((page.top.as_str(), page.buttons.len()), ("What is this app for?", 4));
        assert!(page.has("life") && !page.has("private"));
    }
}
