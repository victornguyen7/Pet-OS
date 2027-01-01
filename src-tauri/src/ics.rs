//! Turns a calendar into rows for sync_feed (feeds.rs) to store: `parse_feed` reads .ics text and
//! `google_events` reads what Google's API sends. No network and no clock here.
//!
//! Repeats are worked out in wall-clock time (a 10:00 lecture stays at 10:00 when the clocks change)
//! and each one is turned into UTC afterwards.

use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::LazyLock;

use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, Offset, TimeDelta, TimeZone, Utc};
use regex::Regex;
use rrule::{RRule, RRuleSet, Unvalidated};
use serde_json::Value;
use tauri::Url;

use crate::feeds::FeedItem;

// ---- The file: lines, then components inside components ----

struct Prop {
    name: String,
    params: Vec<(String, String)>,
    value: String,
}

#[derive(Default)]
struct Component {
    name: String,
    props: Vec<Prop>,
    children: Vec<Component>,
}

/// `NAME;PARAM=x;PARAM="y:z":value`. A quoted part may hold the ; and : that end the others.
fn read_line(line: &str) -> Option<Prop> {
    let (mut quoted, mut from, mut head) = (false, 0, Vec::new());
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ';' | ':' if !quoted => {
                head.push(&line[from..i]);
                from = i + 1;
                if c == ':' {
                    let params = head[1..].iter().filter_map(|p| p.split_once('='));
                    let params = params.map(|(k, v)| (k.to_uppercase(), v.trim_matches('"').to_string())).collect();
                    return Some(Prop { name: head[0].to_uppercase(), params, value: line[from..].to_string() });
                }
            }
            _ => {}
        }
    }
    None
}

/// The VCALENDAR in `ics`, or None if there is not exactly one whole calendar. A download cut short has
/// no END line, and must not pass for a calendar with fewer assignments in it.
fn read(ics: &str) -> Option<Component> {
    // a long line is folded: it goes on after a line break and a space
    let text = ics.trim_start_matches('\u{feff}').replace("\r\n", "\n").replace("\n ", "").replace("\n\t", "");
    let mut open: Vec<Component> = Vec::new();
    let mut calendar = None;
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        if calendar.is_some() {
            return None; // something after the end
        }
        let prop = read_line(line);
        match prop {
            Some(p) if p.name == "BEGIN" => {
                let name = p.value.trim().to_uppercase();
                if open.is_empty() && name != "VCALENDAR" {
                    return None;
                }
                open.push(Component { name, ..Default::default() });
            }
            Some(p) if p.name == "END" => {
                let done = open.pop()?;
                if done.name != p.value.trim().to_uppercase() {
                    return None;
                }
                match open.last_mut() {
                    Some(parent) => parent.children.push(done),
                    None => calendar = Some(done),
                }
            }
            Some(p) => open.last_mut()?.props.push(p),
            None if open.is_empty() => return None,
            None => {} // one line nobody can read does not spoil the rest
        }
    }
    calendar
}

impl Component {
    fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Prop> {
        self.props.iter().filter(move |p| p.name == name)
    }
    fn get(&self, name: &str) -> Option<&Prop> {
        self.props.iter().find(|p| p.name == name)
    }
    fn text(&self, name: &str) -> Option<String> {
        self.get(name).map(|p| unescape(&p.value))
    }
}

fn unescape(text: &str) -> String {
    let (mut out, mut chars) = (String::new(), text.chars());
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('n' | 'N') => out.push('\n'),
                Some(c @ ('\\' | ';' | ',')) => out.push(c),
                Some(c) => out.extend(['\\', c]),
                None => out.push('\\'),
            },
            c => out.push(c),
        }
    }
    out
}

// ---- Times ----

#[derive(Clone, PartialEq)]
enum Zone {
    /// No zone was given: wall time wherever this laptop is.
    Floating,
    Utc,
    Named(chrono_tz::Tz),
    /// A zone only the file itself defines: from each time on, seconds ahead of UTC. In time order.
    Defined(Rc<Vec<(NaiveDateTime, i64)>>),
}

/// A wall time in `tz` as UTC. When the clocks go back the first of the two is meant; a time they
/// skipped is read with the offset from before.
fn to_utc_in<T: TimeZone>(tz: &T, wall: NaiveDateTime) -> NaiveDateTime {
    let found = tz.from_local_datetime(&wall);
    // chrono's Local does not always put the earlier of two first, and gives two for the minute the clocks change
    let found = [found.clone().earliest(), found.latest()].into_iter().flatten().map(|t| t.naive_utc());
    if let Some(first) = found.filter(|utc| tz.from_utc_datetime(utc).naive_local() == wall).min() {
        return first;
    }
    let before = tz.from_local_datetime(&(wall - TimeDelta::hours(1))).earliest();
    before.map_or(wall, |t| wall - TimeDelta::seconds(t.offset().fix().local_minus_utc().into()))
}

impl Zone {
    fn to_utc(&self, wall: NaiveDateTime) -> NaiveDateTime {
        match self {
            Zone::Floating => to_utc_in(&Local, wall),
            Zone::Utc => wall,
            Zone::Named(tz) => to_utc_in(tz, wall),
            Zone::Defined(offsets) => wall - Self::offset(offsets, wall),
        }
    }
    fn to_wall(&self, utc: NaiveDateTime) -> NaiveDateTime {
        match self {
            Zone::Floating => Local.from_utc_datetime(&utc).naive_local(),
            Zone::Utc => utc,
            Zone::Named(tz) => tz.from_utc_datetime(&utc).naive_local(),
            Zone::Defined(offsets) => utc + Self::offset(offsets, utc + Self::offset(offsets, utc)),
        }
    }
    fn offset(offsets: &[(NaiveDateTime, i64)], wall: NaiveDateTime) -> TimeDelta {
        let after = offsets.partition_point(|(from, _)| *from <= wall);
        TimeDelta::seconds(offsets.get(after.saturating_sub(1)).map_or(0, |(_, secs)| *secs))
    }
}

/// A date or a time, as the file gives it.
#[derive(Clone)]
struct When {
    wall: NaiveDateTime,
    zone: Zone,
    date: bool, // a whole day: `wall` is its midnight, and the zone means nothing
}

impl When {
    /// "2026-09-11T20:00:00Z", or "2026-09-08" for a whole day.
    fn text(&self) -> String {
        if self.date {
            self.wall.date().to_string()
        } else {
            self.zone.to_utc(self.wall).format("%Y-%m-%dT%H:%M:%SZ").to_string()
        }
    }
    /// For the window alone: a time with no zone is close enough read as UTC.
    fn instant(&self) -> NaiveDateTime {
        if self.date || self.zone == Zone::Floating { self.wall } else { self.zone.to_utc(self.wall) }
    }
    /// What an EXDATE or RECURRENCE-ID can name this by: the instant, or the wall time with its zone left off.
    fn names(&self) -> [NaiveDateTime; 2] {
        [self.instant(), self.wall]
    }
    fn is(&self, other: &When) -> bool {
        self.names().iter().any(|n| other.names().contains(n))
    }
    /// `other` on this one's clock.
    fn wall_of(&self, other: &When) -> NaiveDateTime {
        if self.date || other.date || self.zone == other.zone || self.zone == Zone::Floating || other.zone == Zone::Floating {
            other.wall
        } else {
            self.zone.to_wall(other.zone.to_utc(other.wall))
        }
    }
}

fn read_time(text: &str, zone: &Zone) -> Option<When> {
    let text = text.trim();
    if text.len() == 8 {
        let wall = NaiveDate::parse_from_str(text, "%Y%m%d").ok()?.and_hms_opt(0, 0, 0)?;
        return Some(When { wall, zone: Zone::Floating, date: true });
    }
    let (text, zone) = match text.strip_suffix('Z') {
        Some(text) => (text, Zone::Utc),
        None => (text, zone.clone()),
    };
    Some(When { wall: NaiveDateTime::parse_from_str(text, "%Y%m%dT%H%M%S").ok()?, zone, date: false })
}

/// "P1DT2H30M", "-PT15M", "P2W".
fn read_duration(text: &str) -> Option<TimeDelta> {
    static DURATION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^([+-]?)P(?:([0-9]{1,6})W)?(?:([0-9]{1,6})D)?(?:T(?:([0-9]{1,6})H)?(?:([0-9]{1,6})M)?(?:([0-9]{1,6})S)?)?$").unwrap()
    });
    let parts = DURATION.captures(text.trim())?;
    let n = |i: usize| parts.get(i).map_or(0, |m| m.as_str().parse::<i64>().unwrap_or(0));
    let secs = ((n(2) * 7 + n(3)) * 24 + n(4)) * 3600 + n(5) * 60 + n(6);
    Some(TimeDelta::seconds(if &parts[1] == "-" { -secs } else { secs }))
}

// ---- Repeats ----

/// The starts a repeat rule gives between two wall times, and where the rule ends (UNTIL). None if the
/// rule makes no sense.
fn rule_starts(rule: &str, start: &When, from: NaiveDateTime, to: NaiveDateTime) -> Option<(Vec<NaiveDateTime>, Option<NaiveDateTime>)> {
    let (mut parts, mut until) = (Vec::new(), None);
    for part in rule.split(';').filter(|p| !p.is_empty()) {
        match part.split_once('=')? {
            (key, value) if key.eq_ignore_ascii_case("UNTIL") => {
                // on this event's own clock; a bare date for a timed event is that day's midnight in UTC
                until = Some(match read_time(value, &Zone::Utc)? {
                    u if start.date => u.wall.date().and_time(start.wall.time()),
                    u if start.zone == Zone::Floating => u.wall,
                    u => start.zone.to_wall(u.wall),
                });
            }
            (key, value) if key.eq_ignore_ascii_case("COUNT") && value.starts_with('-') => {}
            _ => parts.push(part),
        }
    }
    if until.is_some_and(|until| until < start.wall) {
        return Some((Vec::new(), until));
    }
    // the rule is run on the wall clock: UTC here only stands for "no clock changes"
    let wall = |time: NaiveDateTime| rrule::Tz::UTC.from_utc_datetime(&time);
    let mut rule: RRule<Unvalidated> = parts.join(";").parse().ok()?;
    if let Some(until) = until {
        rule = rule.until(wall(until));
    }
    let set = RRuleSet::new(wall(start.wall)).rrule(rule.validate(wall(start.wall)).ok()?);
    // all() also stops a rule that never matches, such as every February 31
    let starts = set.after(wall(from)).before(wall(to)).all(u16::MAX).dates;
    Some((starts.into_iter().map(|t| t.naive_utc()).collect(), until))
}

/// The zones the file defines, by TZID.
fn read_zones(calendar: &Component) -> HashMap<String, Zone> {
    let offset = |sub: &Component, name| {
        let text = sub.get(name)?.value.trim();
        let digits = |from: usize| text.get(from..from + 2).map_or(Some(0), |d| d.parse::<i64>().ok());
        let secs = digits(1)? * 3600 + digits(3)? * 60 + digits(5)?;
        Some(if text.starts_with('-') { -secs } else { secs })
    };
    let read = |zone: &Component| {
        let mut offsets = Vec::new();
        for sub in &zone.children {
            let start = read_time(&sub.get("DTSTART")?.value, &Zone::Floating)?;
            let (before, after) = (offset(sub, "TZOFFSETFROM")?, offset(sub, "TZOFFSETTO")?);
            offsets.push((NaiveDateTime::MIN, before));
            offsets.push((start.wall, after));
            let end = NaiveDate::from_ymd_opt(2100, 1, 1)?.and_hms_opt(0, 0, 0)?;
            for rule in sub.all("RRULE") {
                offsets.extend(rule_starts(&rule.value, &start, start.wall, end)?.0.into_iter().map(|t| (t, after)));
            }
            for rdate in sub.all("RDATE").flat_map(|p| p.value.split(',')) {
                offsets.push((read_time(rdate, &Zone::Floating)?.wall, after));
            }
        }
        offsets.sort();
        Some(Zone::Defined(Rc::new(offsets)))
    };
    let zones = calendar.children.iter().filter(|c| c.name == "VTIMEZONE");
    zones.filter_map(|z| Some((z.text("TZID")?, read(z)?))).collect()
}

struct Event {
    uid: String,
    title: String,
    start: When,
    end: When,
    sequence: i64,
    replaces: Option<When>, // RECURRENCE-ID: this is one repeat that was moved or renamed
    rules: Vec<String>,
    extra: Vec<When>,
    left_out: Vec<When>,
}

impl Event {
    fn read(c: &Component, zones: &HashMap<String, Zone>, calendar_zone: Option<&Zone>) -> Option<Event> {
        let times = |name| {
            c.all(name).flat_map(|p| {
                let zone = p.params.iter().find(|(k, _)| k == "TZID").and_then(|(_, id)| {
                    // the zone's own name first: it has every year's rules, and a file may give only one
                    id.trim_start_matches('/').parse().ok().map(Zone::Named).or_else(|| zones.get(id).cloned())
                });
                let zone = zone.unwrap_or(Zone::Floating);
                // an RDATE can be a "start/end" pair. shortcut: its end is dropped for the event's own length
                p.value.split(',').filter_map(move |v| read_time(v.split('/').next()?, &zone))
            })
            .map(|mut when| {
                // X-WR-TIMEZONE, which Google writes: UTC and zoneless times belong to that zone
                if let (Some(zone), false, Zone::Utc | Zone::Floating) = (calendar_zone, when.date, &when.zone) {
                    if when.zone == Zone::Utc {
                        when.wall = zone.to_wall(when.wall);
                    }
                    when.zone = zone.clone();
                }
                when
            })
            .collect::<Vec<_>>()
        };
        let mut start = times("DTSTART").into_iter().next()?;
        let length = c.get("DURATION").and_then(|p| read_duration(&p.value));
        let mut end = match (times("DTEND").into_iter().next(), length) {
            (Some(end), _) => end,
            (None, Some(length)) => {
                start.date &= length.num_seconds() % 86400 == 0;
                When { wall: start.wall + length, ..start.clone() }
            }
            (None, None) if start.date => When { wall: start.wall + TimeDelta::days(1), ..start.clone() },
            (None, None) => start.clone(),
        };
        if start.date != end.date {
            let zone = if start.date { end.zone.clone() } else { start.zone.clone() };
            for t in [&mut start, &mut end].into_iter().filter(|t| t.date) {
                (t.date, t.zone) = (false, zone.clone());
            }
        }
        if start.instant() > end.instant() {
            std::mem::swap(&mut start, &mut end);
        }
        Some(Event {
            uid: c.text("UID")?,
            title: c.text("SUMMARY").map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).unwrap_or("(no title)".into()),
            start,
            end,
            sequence: c.get("SEQUENCE").and_then(|p| p.value.trim().parse().ok()).unwrap_or(-1),
            replaces: times("RECURRENCE-ID").into_iter().next(),
            rules: c.all("RRULE").map(|p| p.value.clone()).collect(),
            extra: times("RDATE"),
            left_out: times("EXDATE"),
        })
    }

    fn leaves_out(&self, when: &When) -> bool {
        self.left_out.iter().any(|out| if out.date { out.wall.date() == when.wall.date() } else { out.is(when) })
    }

    /// Every (start, end) that may touch the window, before EXDATE.
    // shortcut: a rule nobody can read leaves the event's own date and drops its repeats
    fn repeats(&self, from: NaiveDateTime, to: NaiveDateTime) -> Vec<(When, When)> {
        // in one zone, a 10 to 11 event is 10 to 11 every time; across two, the true length is kept
        let one_zone = self.start.zone == self.end.zone;
        let length = if one_zone { self.end.wall - self.start.wall } else { self.end.instant() - self.start.instant() };
        let slack = TimeDelta::days(2); // more than any zone is from UTC
        let mut starts: BTreeSet<NaiveDateTime> = self.extra.iter().map(|w| self.start.wall_of(w)).collect();
        let mut last_until = None;
        for rule in &self.rules {
            if let Some((found, until)) = rule_starts(rule, &self.start, from - length - slack, to + slack) {
                starts.extend(found);
                last_until = last_until.max(until);
            }
        }
        if last_until.is_none_or(|until| self.start.wall <= until) {
            starts.insert(self.start.wall); // the first is there whether or not the rule gives it
        }
        let at = |wall| When { wall, ..self.start.clone() };
        starts.into_iter().map(|wall| (at(wall), at(wall + length))).collect()
    }
}

// ---- What the app stores ----

/// Canvas ends a summary with the course: "Homework 1 [MATHEMTC 102 (222222) FA26]" -> title, course.
fn split_course(title: &str) -> (String, Option<String>) {
    static SECTION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s*\([0-9]+\).*").unwrap());
    match title.strip_suffix(']').and_then(|t| t.rsplit_once('[')) {
        Some((title, course)) if !course.contains(']') => {
            let course = SECTION.replace_all(course, "").trim().to_string(); // the section number and term go
            (title.trim().to_string(), Some(course).filter(|c| !c.is_empty()))
        }
        _ => (title.to_string(), None),
    }
}

/// An address the app may open: https, with no user name or password in it, and not over 2000 characters,
/// neither as given nor as stored (an "é" is stored as "%C3%A9").
pub(crate) fn https(url: &str) -> Option<Url> {
    let url = Some(url.trim()).filter(|url| url.len() <= 2000)?;
    let url = Url::parse(url).ok()?;
    (url.scheme() == "https" && url.username().is_empty() && url.password().is_none() && url.as_str().len() <= 2000).then_some(url)
}

/// The page of a Canvas assignment. The feed gives a calendar page,
/// ".../calendar?include_contexts=course_1&...#assignment_2": with both numbers, the assignment's own page is
/// known. Otherwise the feed's address is kept.
fn assignment_page(url: &str) -> Option<String> {
    let mut url = https(url)?;
    let number = |text: &str, before: &str| {
        text.strip_prefix(before).filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).map(str::to_string)
    };
    let course = url.query_pairs().find(|(key, _)| key == "include_contexts").and_then(|(_, value)| number(&value, "course_"));
    let assignment = url.fragment().and_then(|fragment| number(fragment, "assignment_"));
    if let (Some(course), Some(assignment)) = (course, assignment) {
        url.set_path(&format!("/courses/{course}/assignments/{assignment}"));
        url.set_query(None);
        url.set_fragment(None);
    }
    Some(url.into())
}

/// The feed's tasks and events, or None if `ics` is not a calendar (an empty list would flag every
/// upcoming task as removed).
///
/// A Canvas assignment becomes a task, whatever its date. Everything else becomes an event, and only the
/// ones between `from` and `to` are kept, with repeating events expanded.
pub(crate) fn parse_feed(ics: &str, source: &str, from: DateTime<Utc>, to: DateTime<Utc>) -> Option<Vec<FeedItem>> {
    let calendar = read(ics)?;
    let (from, to) = (from.naive_utc(), to.naive_utc());
    let zones = read_zones(&calendar);
    let own_zone = calendar.text("X-WR-TIMEZONE").and_then(|id| id.trim().parse().ok()).map(Zone::Named);
    let mut items = Vec::new();
    let mut series: Vec<Vec<Event>> = Vec::new(); // the events that share a UID
    let mut place: HashMap<String, usize> = HashMap::new();
    for c in calendar.children.iter().filter(|c| c.name == "VEVENT") {
        let assignment = source == "canvas" && c.text("UID").is_some_and(|uid| uid.starts_with("event-assignment-"));
        let Some(event) = Event::read(c, &zones, own_zone.as_ref().filter(|_| !assignment)) else { continue };
        if assignment {
            let (title, course) = split_course(&event.title);
            let (due, day) = (event.start.text(), event.start.date);
            let (due_at, due_date) = if day { (None, Some(due)) } else { (Some(due), None) };
            let url = c.get("URL").and_then(|p| assignment_page(&p.value));
            items.push(FeedItem::Task { uid: event.uid, title, course, due_at, due_date, url });
        } else {
            let i = *place.entry(event.uid.clone()).or_insert(series.len());
            if i == series.len() {
                series.push(Vec::new());
            }
            series[i].push(event);
        }
    }

    let mut keep = |event: &Event, start: &When, end: &When| {
        let (first, last) = (start.instant(), end.instant());
        if if first == last { from <= first && first < to } else { first < to && from < last } {
            let title = if source == "canvas" { split_course(&event.title).0 } else { event.title.clone() };
            // every repeat of an event shares one UID, so the start makes it unique
            let uid = format!("{}@{}", event.uid, start.text());
            items.push(FeedItem::Event { uid, title, start_at: start.text(), end_at: end.text(), all_day: start.date });
        }
    };
    for events in &series {
        // of two copies the higher SEQUENCE is the newer; the first of equals wins
        let newer = |a: &&Event, b: &&Event| a.sequence > b.sequence;
        let (changed, whole): (Vec<&Event>, Vec<&Event>) = events.iter().partition(|e| e.replaces.is_some());
        let whole = whole.into_iter().reduce(|best, e| if newer(&e, &best) { e } else { best });
        let mut changes: Vec<(&When, &Event)> = Vec::new();
        // shortcut: RANGE=THISANDFUTURE is read as a change to that one repeat
        for (when, event) in changed.into_iter().filter_map(|e| Some((e.replaces.as_ref()?, e))) {
            match changes.iter_mut().find(|(other, _)| other.names()[0] == when.names()[0]) {
                Some(old) if newer(&event, &old.1) => *old = (when, event),
                Some(_) => {}
                None => changes.push((when, event)),
            }
        }
        if let Some(whole) = whole {
            for (start, end) in whole.repeats(from, to) {
                if !whole.leaves_out(&start) && !changes.iter().any(|(when, _)| when.is(&start)) {
                    keep(whole, &start, &end);
                }
            }
        }
        for (when, event) in changes {
            if !whole.is_some_and(|w| w.left_out.iter().any(|out| out.is(when))) {
                keep(event, &event.start, &event.end);
            }
        }
    }
    Some(items)
}

/// Events from Google's Calendar API (events.list with singleEvents) as the same rows. The uid is built
/// as in parse_feed, so an event stays itself when a calendar moves from an .ics file to an account.
pub(crate) fn google_events(items: &[Value]) -> Vec<FeedItem> {
    // {"dateTime": "2026-10-05T11:15:00-04:00"} or {"date": "2026-10-05"}
    let when = |value: &Value| match value["dateTime"].as_str() {
        Some(time) => DateTime::parse_from_rfc3339(time).ok().map(|t| (t.to_utc().format("%Y-%m-%dT%H:%M:%SZ").to_string(), false)),
        None => Some((value["date"].as_str()?.to_string(), true)),
    };
    let read = |item: &Value| {
        // a cancelled repeat comes with no start
        let (start_at, all_day) = when(&item["start"]).filter(|_| item["status"] != "cancelled")?;
        let title = item["summary"].as_str().unwrap_or_default().trim();
        Some(FeedItem::Event {
            uid: format!("{}@{start_at}", item["iCalUID"].as_str()?),
            title: if title.is_empty() { "(no title)" } else { title }.to_string(),
            end_at: when(&item["end"]).map_or(start_at.clone(), |(end, _)| end),
            start_at,
            all_day,
        })
    };
    items.iter().filter_map(read).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The shape of a real Canvas feed, with made-up ids: folded lines, escaped commas, all-day and timed items.
    pub(crate) const CANVAS: &str = include_str!("../fixtures/canvas.ics");
    /// The shape of a Google Calendar feed: a time zone, a repeating event with one date left out.
    pub(crate) const GOOGLE: &str = include_str!("../fixtures/google.ics");

    fn day(text: &str) -> DateTime<Utc> {
        format!("{text}T00:00:00Z").parse().unwrap()
    }
    /// The week from Monday the 5th.
    fn parse(ics: &str, source: &str) -> Vec<FeedItem> {
        parse_feed(ics, source, day("2026-10-05"), day("2026-10-12")).unwrap()
    }
    fn task(uid: &str, title: &str, course: Option<&str>, due_at: Option<&str>, due_date: Option<&str>, url: Option<&str>) -> FeedItem {
        FeedItem::Task { uid: uid.into(), title: title.into(), course: course.map(Into::into), due_at: due_at.map(Into::into), due_date: due_date.map(Into::into), url: url.map(Into::into) }
    }
    fn event(uid: &str, title: &str, start_at: &str, end_at: &str, all_day: bool) -> FeedItem {
        FeedItem::Event { uid: format!("{uid}@{start_at}"), title: title.into(), start_at: start_at.into(), end_at: end_at.into(), all_day }
    }
    /// The start of each event in a calendar with one VEVENT per entry of `events`.
    fn starts(events: &[&str], before: &str) -> Vec<String> {
        let events: String = events.iter().map(|e| format!("BEGIN:VEVENT\nUID:a\n{e}\nEND:VEVENT\n")).collect();
        let items = parse(&format!("BEGIN:VCALENDAR\n{before}{events}END:VCALENDAR"), "google");
        let mut starts: Vec<String> = items.into_iter().map(|i| match i { FeedItem::Event { start_at, .. } => start_at, _ => panic!() }).collect();
        starts.sort();
        starts
    }

    #[test]
    fn canvas_assignments_whatever_their_date() {
        // the fixture's items are all in September, before the window
        let expected = [
            task("event-assignment-100001", "Exit ticket 9/8", Some("MATHEMTC 101"), None, Some("2026-09-08"), Some("https://school.instructure.com/courses/1/assignments/100001")),
            task("event-assignment-100002", "Homework 1", Some("MATHEMTC 102"), Some("2026-09-11T20:00:00Z"), None, Some("https://school.instructure.com/courses/2/assignments/100002")),
        ];
        let items = parse(CANVAS, "canvas");
        assert_eq!((items.len(), &items[..2]), (3, &expected[..]));
        // folded and escaped
        let FeedItem::Task { title, course, .. } = &items[2] else { panic!() };
        assert_eq!((title.as_str(), course.as_deref()), ("🤖 3D Track, Project 2, Marble Run Builder - Part 1 (PROJECT ASSIGNMENT)", Some("HISTORY 200")));
        assert_eq!(parse(&CANVAS.replace('\n', "\r\n"), "canvas"), items);
        // other events only inside the window
        let september = parse_feed(CANVAS, "canvas", day("2026-09-14"), day("2026-09-21")).unwrap();
        assert_eq!(september[3..], [event("event-calendar-event-200001", "Office hours", "2026-09-15T14:00:00Z", "2026-09-15T15:15:00Z", false)]);
        // no course
        let feed = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:event-assignment-1\nDTSTART;VALUE=DATE;VALUE=DATE:20260908\nSUMMARY:Read chapter 2\nEND:VEVENT\nEND:VCALENDAR";
        assert_eq!(parse(feed, "canvas"), [task("event-assignment-1", "Read chapter 2", None, None, Some("2026-09-08"), None)]);
    }

    #[test]
    fn an_assignment_has_a_page_if_its_address_is_https() {
        let page = |url: &str| assignment_page(url);
        let calendar = "https://canvas.example.com/calendar?include_contexts=course_12&month=09&year=2026#assignment_34";
        assert_eq!(page(calendar).as_deref(), Some("https://canvas.example.com/courses/12/assignments/34"));
        // a number is missing, or is no number: the feed's own address
        for url in [
            "https://canvas.example.com/calendar?include_contexts=course_12",
            "https://canvas.example.com/calendar?month=09#assignment_34",
            "https://canvas.example.com/calendar?include_contexts=user_12#assignment_34",
            "https://canvas.example.com/calendar?include_contexts=course_1/../2#assignment_34",
            "https://canvas.example.com/calendar?include_contexts=course_#assignment_",
        ] {
            assert_eq!(page(url).as_deref(), Some(url));
        }
        for url in [calendar.replace("https", "http").as_str(), "file:///etc/passwd", "javascript:alert(1)", "/calendar", ""] {
            assert_eq!(page(url), None, "{url}");
        }
        for name in ["user:pw@", "user@", ":pw@"] {
            assert_eq!(page(&calendar.replace("canvas.", &format!("{name}canvas."))), None, "{name}");
        }
        // 2000 characters at most, also once "é" is written out
        let long = |end: &str, length: usize| format!("{:a<length$}{end}", "https://canvas.example.com/");
        assert_eq!(page(&long("", 2000)), Some(long("", 2000)));
        assert!(page(&long("", 2001)).is_none() && page(&long("é", 1996)).is_none());
    }

    #[test]
    fn not_a_calendar_is_an_error_not_an_empty_feed() {
        // an empty result would flag every upcoming task as removed; so would half a download
        let half = &CANVAS[..CANVAS.len() / 2];
        for text in ["", "<html>Please log in</html>", "BEGIN:VEVENT\nEND:VEVENT", half] {
            assert!(parse_feed(text, "canvas", day("2026-10-05"), day("2026-10-12")).is_none(), "{text:.30}");
        }
    }

    #[test]
    fn google_feed() {
        let mut items = parse(GOOGLE, "google");
        items.sort_by_key(json_start);
        // Tuesdays and Thursdays at 10:00 in New York (UTC-4 in October); Thursday the 8th is left out
        let expected = [
            event("lecture123@google.com", "MATH 101 lecture", "2026-10-06T14:00:00Z", "2026-10-06T15:15:00Z", false),
            event("dentist456@google.com", "Dentist", "2026-10-07T18:00:00Z", "2026-10-07T19:00:00Z", false),
            event("holiday789@google.com", "No classes", "2026-10-09", "2026-10-10", true),
        ];
        assert_eq!(items, expected);
    }
    fn json_start(item: &FeedItem) -> String {
        serde_json::json!(item)["start_at"].as_str().unwrap_or_default().to_string()
    }

    #[test]
    fn repeats() {
        let ny = "DTSTART;TZID=America/New_York:20260301T100000\nRRULE:FREQ=WEEKLY;BYDAY=TU,TH";
        // 10:00 in New York is 15:00 UTC in March and 14:00 in October
        assert_eq!(starts(&[ny], ""), ["2026-10-06T14:00:00Z", "2026-10-08T14:00:00Z"]);
        // one repeat moved, one taken out, one added
        let moved = "RECURRENCE-ID;TZID=America/New_York:20261006T100000\nDTSTART;TZID=America/New_York:20261007T120000";
        let edited = format!("{ny}\nEXDATE:20261008T140000Z\nRDATE;TZID=America/New_York:20261009T090000");
        assert_eq!(starts(&[&edited, moved], ""), ["2026-10-07T16:00:00Z", "2026-10-09T13:00:00Z"]);
        // the last day counts for a whole-day event, and a rule that ended gives nothing
        let daily = |until: &str| format!("DTSTART;VALUE=DATE:20261001\nRRULE:FREQ=DAILY;UNTIL={until}");
        assert_eq!(starts(&[&daily("20261006")], ""), ["2026-10-05", "2026-10-06"]);
        assert!(starts(&[&daily("20260901")], "").is_empty());
        // a rule that never matches ends, and one that makes no sense leaves the event itself
        assert_eq!(starts(&["DTSTART:20261006T100000Z\nRRULE:FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=31"], ""), ["2026-10-06T10:00:00Z"]);
        assert_eq!(starts(&["DTSTART:20261006T100000Z\nRRULE:FREQ=SOMETIMES"], ""), ["2026-10-06T10:00:00Z"]);
    }

    #[test]
    fn zones() {
        // a zone only the file defines, as Outlook writes it
        let outlook = "BEGIN:VTIMEZONE\nTZID:Custom Eastern\nBEGIN:STANDARD\nDTSTART:16010101T020000\nTZOFFSETFROM:-0400\nTZOFFSETTO:-0500\nRRULE:FREQ=YEARLY;BYDAY=1SU;BYMONTH=11\nEND:STANDARD\nBEGIN:DAYLIGHT\nDTSTART:16010101T020000\nTZOFFSETFROM:-0500\nTZOFFSETTO:-0400\nRRULE:FREQ=YEARLY;BYDAY=2SU;BYMONTH=3\nEND:DAYLIGHT\nEND:VTIMEZONE\n";
        assert_eq!(starts(&["DTSTART;TZID=\"Custom Eastern\":20260105T100000\nRRULE:FREQ=WEEKLY"], outlook), ["2026-10-05T14:00:00Z"]);
        // Google's calendar-wide zone: a UTC time repeats on that zone's clock
        assert_eq!(starts(&["DTSTART:20260105T150000Z\nRRULE:FREQ=WEEKLY"], "X-WR-TIMEZONE:America/New_York\n"), ["2026-10-05T14:00:00Z"]);
        // no zone: this laptop's
        let here = Local.with_ymd_and_hms(2026, 10, 7, 9, 0, 0).unwrap().to_utc().format("%Y-%m-%dT%H:%M:%SZ").to_string();
        assert_eq!(starts(&["DTSTART:20261007T090000"], ""), [here]);
        // 2:30 does not exist the day the clocks go forward, and comes twice the day they go back
        let ny: chrono_tz::Tz = "America/New_York".parse().unwrap();
        let at = |text: &str| to_utc_in(&ny, text.parse().unwrap()).to_string();
        assert_eq!((at("2026-03-08T02:30:00"), at("2026-11-01T01:30:00")), ("2026-03-08 07:30:00".into(), "2026-11-01 05:30:00".into()));
    }

    #[test]
    fn lengths() {
        let end = |lines: &str| match parse(&format!("BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:a\n{lines}\nEND:VEVENT\nEND:VCALENDAR"), "google").remove(0) {
            FeedItem::Event { end_at, title, .. } => (end_at, title),
            _ => panic!(),
        };
        assert_eq!(end("DTSTART:20261006T100000Z\nDURATION:PT1H30M"), ("2026-10-06T11:30:00Z".into(), "(no title)".into()));
        assert_eq!(end("DTSTART;VALUE=DATE:20261006\nDURATION:P2D").0, "2026-10-08");
        assert_eq!(end("DTSTART;VALUE=DATE:20261006\nSUMMARY:a\\, b\\nc"), ("2026-10-07".into(), "a, b\nc".into()));
        assert_eq!(end("DTSTART:20261006T100000Z").0, "2026-10-06T10:00:00Z");
    }
}
