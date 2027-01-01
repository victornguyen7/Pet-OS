//! Labels (spec "Activity modes"): every stretch of time is Study, Work, Relax or Private.
//!
//! Signals, strongest first: a Private app (the gate already took its name), the user's declaration,
//! a learned rule, the category of the app or site, then context (an old focus block was running).
//! A label changes only after about 3 minutes; shorter detours keep the label they interrupt.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const SMOOTH_SECS: i64 = 180;
pub(crate) const GAP_SECS: i64 = 15; // as in browser.rs: two spans further apart than this are not neighbors
const ASK_SECS: i64 = 180; // an app or site nothing knows is asked about once it has had this long in front today

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Mode {
    Study,
    Work,
    Relax,
    Private,
}

/// Where a label came from (the spec's label source). `Music` is a music app or site, which has no mode.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Source {
    Declared,
    Learned,
    Rule,
    Context,
    Smoothed,
    Music,
}

/// The user's answers, by `Thing::key`.
pub(crate) type Rules = BTreeMap<String, Mode>;

/// What is in front: a page (with a domain) or an app.
#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
pub(crate) struct Thing {
    pub(crate) app: Option<String>,
    pub(crate) bundle_id: Option<String>,
    pub(crate) domain: Option<String>,
}

impl Thing {
    fn site(&self) -> Option<&str> {
        self.domain.as_deref().filter(|d| !d.is_empty())
    }
    /// What a rule is about: the page's site, else the app's bundle ID, else its name.
    fn key(&self) -> String {
        self.site().or(self.bundle_id.as_deref()).or(self.app.as_deref()).unwrap_or_default().to_lowercase()
    }
    pub(crate) fn name(&self) -> &str {
        self.site().or(self.app.as_deref()).unwrap_or_default()
    }
}

// shortcut: a short fixed list, by bundle ID or site in lower case (a site also covers its subdomains).
// Anything else is unknown until the user is asked ("ask once and remember"). YouTube is left out on
// purpose: a lecture and a vlog share the site.
const STUDY: &[&str] = &[
    "edu", "instructure.com", "gradescope.com", "piazza.com", "khanacademy.org", "coursera.org",
    "edx.org", "quizlet.com", "overleaf.com", "wolframalpha.com", "net.ankiweb.dtop",
];
const WORK: &[&str] = &["linkedin.com", "indeed.com", "joinhandshake.com", "glassdoor.com"];
const RELAX: &[&str] = &[
    "netflix.com", "twitch.tv", "tiktok.com", "instagram.com", "facebook.com", "x.com",
    "twitter.com", "reddit.com", "hulu.com", "disneyplus.com", "primevideo.com",
    "com.valvesoftware.steam", "com.apple.tv", "com.epicgames.launcher",
];
// Background audio: a music app or site never changes the mode. In front it has no label of its own,
// so it takes the label around it, and it is never asked about.
const MUSIC: &[&str] = &[
    "com.spotify.client", "com.apple.music", "open.spotify.com", "music.youtube.com", "soundcloud.com",
    "music.apple.com",
];
// never asked about: a browser is whatever page is in it
const BROWSERS: &[&str] = &[
    "com.google.chrome", "com.apple.safari", "org.mozilla.firefox", "com.microsoft.edgemac",
    "company.thebrowser.browser", "com.brave.browser",
];

#[derive(Clone, Copy)]
enum Category {
    Is(Mode),
    Music,
}

fn category(thing: &Thing) -> Option<Category> {
    let listed = |key: &str| {
        if STUDY.contains(&key) {
            Some(Category::Is(Mode::Study))
        } else if WORK.contains(&key) {
            Some(Category::Is(Mode::Work))
        } else if RELAX.contains(&key) {
            Some(Category::Is(Mode::Relax))
        } else if MUSIC.contains(&key) {
            Some(Category::Music)
        } else {
            None
        }
    };
    let key = thing.key();
    if thing.site().is_none() {
        return listed(&key);
    }
    // "canvas.school.edu" tries itself, then "school.edu", then "edu"
    let mut rest = Some(key.as_str());
    while let Some(site) = rest {
        if let Some(found) = listed(site) {
            return Some(found);
        }
        rest = site.split_once('.').map(|(_, parent)| parent);
    }
    None
}

pub(crate) fn classify(thing: &Thing, declared: Option<Mode>, rules: &Rules, in_session: bool) -> (Option<Mode>, Option<Source>) {
    if thing.app.as_deref() == Some("Private") && thing.bundle_id.is_none() {
        return (Some(Mode::Private), Some(Source::Rule));
    }
    if declared.is_some() {
        return (declared, Some(Source::Declared));
    }
    if let Some(mode) = rules.get(&thing.key()) {
        return (Some(*mode), Some(Source::Learned));
    }
    match category(thing) {
        Some(Category::Is(mode)) => (Some(mode), Some(Source::Rule)),
        Some(Category::Music) => (None, Some(Source::Music)),
        None if in_session => (Some(Mode::Study), Some(Source::Context)),
        None => (None, None),
    }
}

/// An app or a page in front, from `start` to `end` (epoch seconds).
#[derive(Deserialize, Clone, Debug)]
pub(crate) struct Span {
    pub(crate) start: i64,
    pub(crate) end: i64,
    #[serde(flatten)]
    pub(crate) thing: Thing,
}

/// A stretch with no name: an old focus block, or a declaration (which has a mode).
#[derive(Deserialize, Clone, Debug)]
pub(crate) struct Interval {
    pub(crate) start: i64,
    pub(crate) end: i64,
    pub(crate) mode: Option<Mode>,
}

/// One local day, as `mode_input` in modes.rs reads it from the database.
#[derive(Deserialize, Debug, Default)]
pub(crate) struct DayInput {
    pub(crate) apps: Vec<Span>,
    pub(crate) pages: Vec<Span>,
    pub(crate) sessions: Vec<Interval>,
    pub(crate) declarations: Vec<Interval>,
    pub(crate) rules: Rules,
}

#[derive(Serialize, Clone, Debug)]
struct Labeled {
    start: i64,
    end: i64,
    mode: Option<Mode>,
    source: Option<Source>,
    what: Vec<String>, // the apps and sites in it
}

impl Labeled {
    /// Declared and Private time is never relabeled.
    fn fixed(&self) -> bool {
        self.source == Some(Source::Declared) || self.mode == Some(Mode::Private)
    }
}

/// One list in time order. A page wins over the browser it is in: the app's span is cut around it.
fn timeline(apps: &[Span], pages: &[Span]) -> Vec<Span> {
    let mut pages: Vec<Span> = pages.iter().filter(|p| p.end > p.start).cloned().collect();
    pages.sort_by_key(|p| p.start);
    let mut out = pages.clone();
    for app in apps {
        let mut start = app.start;
        for page in pages.iter().take_while(|p| p.start < app.end) {
            if page.end <= start {
                continue;
            }
            if page.start > start {
                out.push(Span { start, end: page.start, thing: app.thing.clone() });
            }
            start = start.max(page.end);
        }
        if start < app.end {
            out.push(Span { start, ..app.clone() });
        }
    }
    out.sort_by_key(|s| s.start);
    out
}

/// Splits spans where an interval starts or ends, so each piece is wholly inside it or outside.
fn cut(spans: &[Span], intervals: &[&[Interval]]) -> Vec<Span> {
    let edges: BTreeSet<i64> = intervals.iter().copied().flatten().flat_map(|i| [i.start, i.end]).collect();
    let mut out = Vec::new();
    for span in spans {
        let mut start = span.start;
        for &edge in &edges {
            if start < edge && edge < span.end {
                out.push(Span { start, end: edge, thing: span.thing.clone() });
                start = edge;
            }
        }
        out.push(Span { start, ..span.clone() });
    }
    out
}

fn covering<'a>(intervals: &'a [Interval], span: &Span) -> Option<&'a Interval> {
    intervals.iter().find(|i| i.start <= span.start && span.start < i.end)
}

/// Joins neighbors with the same label; the first one's source is kept, and every name in `what`.
fn merge(spans: Vec<Labeled>) -> Vec<Labeled> {
    let mut out: Vec<Labeled> = Vec::new();
    for s in spans {
        match out.last_mut() {
            Some(last) if last.mode == s.mode && last.fixed() == s.fixed() && s.start - last.end <= GAP_SECS => {
                last.end = s.end;
                for name in s.what {
                    if !last.what.contains(&name) {
                        last.what.push(name);
                    }
                }
            }
            _ => out.push(s),
        }
    }
    out
}

/// A stretch under 3 minutes, or one with no label, takes the label it interrupts.
fn smooth(spans: Vec<Labeled>) -> Vec<Labeled> {
    let (mut current, mut last_end) = (None, None);
    let mut out = Vec::new();
    for mut s in merge(spans) {
        if last_end.is_some_and(|end| s.start - end > GAP_SECS) {
            current = None; // a break or a closed lid: nothing carries across it
        }
        let short = s.mode.is_none() || s.end - s.start < SMOOTH_SECS;
        if s.fixed() {
            if s.source == Some(Source::Declared) {
                current = s.mode; // a glance at a Private app leaves the label as it was
            }
        } else if short && current.is_some() && s.mode != current {
            (s.mode, s.source) = (current, Some(Source::Smoothed));
        } else {
            current = s.mode;
        }
        last_end = Some(s.end);
        out.push(s);
    }
    merge(out)
}

/// One total per app and site, longest first. A page has already been cut out of its browser's span,
/// so no time is counted twice.
fn usage(spans: &[Span]) -> Vec<Value> {
    let mut totals: Vec<(&str, bool, i64)> = Vec::new();
    for s in spans {
        let (name, site) = (s.thing.name(), s.thing.site().is_some());
        match totals.iter_mut().find(|t| (t.0, t.1) == (name, site)) {
            Some(total) => total.2 += s.end - s.start,
            None => totals.push((name, site, s.end - s.start)),
        }
    }
    totals.sort_by_key(|t| -t.2);
    totals.into_iter().filter(|t| t.2 > 0).map(|(name, site, seconds)| json!({ "name": name, "site": site, "seconds": seconds })).collect()
}

/// -> { "spans": [{ start, end, mode, source, what }], "totals": { mode or "unknown": seconds },
///      "unknown": [{ key, name, site, seconds }], longest first: what to ask the user about,
///      "usage": [{ name, site, seconds }], longest first: the time in each app and site }
pub(crate) fn label_day(day: &DayInput) -> Value {
    let pieces = timeline(&day.apps, &day.pages);
    let mut labeled = Vec::new();
    let mut unknown: Vec<(String, &str, bool, i64)> = Vec::new(); // key, name, site, seconds
    let cuts = cut(&pieces, &[&day.sessions, &day.declarations]);
    for span in &cuts {
        let declared = covering(&day.declarations, span).and_then(|d| d.mode);
        let (mode, source) = classify(&span.thing, declared, &day.rules, covering(&day.sessions, span).is_some());
        let name = span.thing.name();
        labeled.push(Labeled { start: span.start, end: span.end, mode, source, what: vec![name.to_string()] });
        // a guess from context is still a guess, so it is asked about too
        let guessed = matches!(source, None | Some(Source::Context | Source::Declared));
        let key = span.thing.key();
        if guessed && !BROWSERS.contains(&key.as_str()) && !day.rules.contains_key(&key) && category(&span.thing).is_none() {
            let seconds = span.end - span.start;
            match unknown.iter_mut().find(|u| u.0 == key) {
                Some(ask) => ask.3 += seconds,
                None => unknown.push((key, name, span.thing.site().is_some(), seconds)),
            }
        }
    }
    unknown.retain(|u| u.3 >= ASK_SECS);
    unknown.sort_by_key(|u| -u.3);
    let unknown: Vec<Value> =
        unknown.into_iter().map(|(key, name, site, seconds)| json!({ "key": key, "name": name, "site": site, "seconds": seconds })).collect();

    let spans = smooth(labeled);
    let mut totals: BTreeMap<String, i64> = BTreeMap::new();
    for s in &spans {
        let name = json!(s.mode).as_str().unwrap_or("unknown").to_string();
        *totals.entry(name).or_default() += s.end - s.start;
    }
    json!({ "spans": spans, "totals": totals, "unknown": unknown, "usage": usage(&pieces) })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: i64 = 60;
    const CHROME: Option<&str> = Some("com.google.Chrome");
    const STEAM: Option<&str> = Some("com.valvesoftware.steam");

    fn app(start: i64, end: i64, name: &str, bundle_id: Option<&str>) -> Span {
        let thing = Thing { app: Some(name.into()), bundle_id: bundle_id.map(Into::into), domain: None };
        Span { start: start * MIN, end: end * MIN, thing }
    }
    fn page(start: i64, end: i64, domain: &str) -> Span {
        Span { start: start * MIN, end: end * MIN, thing: Thing { domain: Some(domain.into()), ..Default::default() } }
    }
    fn day(apps: Vec<Span>, pages: Vec<Span>) -> DayInput {
        DayInput { apps, pages, ..Default::default() }
    }
    /// (start, end, mode, source) of each stretch, in minutes.
    fn labels(day: &Value) -> Value {
        day["spans"].as_array().unwrap().iter().map(|s| json!([s["start"].as_i64().unwrap() / MIN, s["end"].as_i64().unwrap() / MIN, s["mode"], s["source"]])).collect()
    }

    #[test]
    fn signals_strongest_first() {
        use Mode::*;
        let none = Rules::new();
        let (canvas, steam, unknown) = (page(0, 1, "canvas.school.edu").thing, app(0, 1, "Steam", STEAM).thing, app(0, 1, "Preview", Some("com.apple.Preview")).thing);
        assert_eq!(classify(&canvas, None, &none, false), (Some(Study), Some(Source::Rule)));
        assert_eq!(classify(&steam, None, &none, false), (Some(Relax), Some(Source::Rule)));
        assert_eq!(classify(&page(0, 1, "www.LinkedIn.com").thing, None, &none, false), (Some(Work), Some(Source::Rule)));
        assert_eq!(classify(&page(0, 1, "notreddit.com").thing, None, &none, false), (None, None)); // a whole name, not its ending
        assert_eq!(classify(&unknown, None, &none, false), (None, None));
        // context only fills in what nothing else knows
        assert_eq!(classify(&unknown, None, &none, true), (Some(Study), Some(Source::Context)));
        assert_eq!(classify(&steam, None, &none, true), (Some(Relax), Some(Source::Rule)));
        // a learned rule beats the category, a declaration beats both
        let rules = Rules::from([("com.valvesoftware.steam".into(), Work), ("canvas.school.edu".into(), Relax)]);
        assert_eq!(classify(&steam, None, &rules, false), (Some(Work), Some(Source::Learned)));
        assert_eq!(classify(&canvas, None, &rules, false), (Some(Relax), Some(Source::Learned)));
        assert_eq!(classify(&steam, Some(Study), &rules, true), (Some(Study), Some(Source::Declared)));
        // the gate's Private stays Private whatever is declared
        assert_eq!(classify(&app(0, 1, "Private", None).thing, Some(Study), &rules, true), (Some(Private), Some(Source::Rule)));
    }

    #[test]
    fn the_lists_are_in_lower_case() {
        // a key is lowercased before it is looked up, so an entry with a capital would never match
        for key in [STUDY, WORK, RELAX, MUSIC, BROWSERS].concat() {
            assert_eq!(key, key.to_lowercase());
        }
    }

    #[test]
    fn a_page_cuts_the_browser_span_around_it() {
        let spans = timeline(&[app(0, 10, "Chrome", CHROME), app(10, 12, "Preview", None)], &[page(2, 5, "a.edu"), page(5, 5, "b.edu")]);
        let shape: Vec<_> = spans.iter().map(|s| (s.start / MIN, s.end / MIN, s.thing.name())).collect();
        assert_eq!(shape, [(0, 2, "Chrome"), (2, 5, "a.edu"), (5, 10, "Chrome"), (10, 12, "Preview")]);
    }

    #[test]
    fn short_detours_keep_the_label() {
        // 10 min of Canvas, 2 min of Reddit, back for 10, then Netflix for 5, then time with no page
        let pages = vec![page(0, 10, "canvas.school.edu"), page(10, 12, "reddit.com"), page(12, 22, "canvas.school.edu"), page(22, 27, "netflix.com")];
        let out = label_day(&day(vec![app(0, 60, "Chrome", CHROME)], pages));
        assert_eq!(labels(&out), json!([[0, 22, "study", "rule"], [22, 60, "relax", "rule"]]));
        // each stretch names what was in it, the detour too
        assert_eq!((&out["spans"][0]["what"], &out["spans"][1]["what"]), (&json!(["canvas.school.edu", "reddit.com"]), &json!(["netflix.com", "Chrome"])));
        assert_eq!(out["totals"], json!({ "study": 22 * MIN, "relax": 38 * MIN }));
    }

    #[test]
    fn two_short_stretches_of_one_mode_add_up() {
        let out = label_day(&day(vec![], vec![page(0, 10, "a.edu"), page(10, 12, "reddit.com"), page(12, 14, "netflix.com")]));
        assert_eq!(labels(&out), json!([[0, 10, "study", "rule"], [10, 14, "relax", "rule"]]));
    }

    #[test]
    fn unknown_time_and_gaps() {
        // nothing known for 20 min, then study; after a gap the label does not carry over
        let out = label_day(&day(vec![app(0, 20, "Preview", None), app(40, 41, "Preview", None)], vec![page(20, 30, "a.edu")]));
        assert_eq!(labels(&out), json!([[0, 20, null, null], [20, 30, "study", "rule"], [40, 41, null, null]]));
        assert_eq!(out["totals"], json!({ "unknown": 21 * MIN, "study": 10 * MIN }));
    }

    #[test]
    fn declared_private_and_session_time() {
        let out = label_day(&DayInput {
            apps: vec![app(0, 10, "Preview", None), app(10, 11, "Private", None), app(11, 30, "Preview", None), app(30, 50, "Steam", STEAM)],
            sessions: vec![Interval { start: 0, end: 25 * MIN, mode: None }],
            declarations: vec![Interval { start: 40 * MIN, end: 50 * MIN, mode: Some(Mode::Study) }],
            ..Default::default()
        });
        let expected = json!([
            [0, 10, "study", "context"],
            [10, 11, "private", "rule"], // a minute in a Private app is not folded into study
            [11, 30, "study", "context"], // the unknown time after the block ends keeps its label
            [30, 40, "relax", "rule"],
            [40, 50, "study", "declared"],
        ]);
        assert_eq!(labels(&out), expected);
    }

    #[test]
    fn what_to_ask_about() {
        // Preview for 12 min (2 of them in a focus block), a glance at Notes, Chrome with no page, Steam
        let out = label_day(&DayInput {
            apps: vec![
                app(0, 12, "Preview", Some("com.apple.Preview")), app(12, 13, "Notes", Some("com.apple.Notes")), app(13, 30, "Google Chrome", CHROME),
                app(30, 40, "Steam", STEAM), app(40, 50, "Private", None), app(50, 60, "Zed", Some("dev.zed.Zed")),
            ],
            pages: vec![page(13, 18, "news.example.com"), page(18, 20, "a.edu")],
            sessions: vec![Interval { start: 0, end: 2 * MIN, mode: None }],
            rules: Rules::from([("dev.zed.zed".into(), Mode::Work)]),
            ..Default::default()
        });
        let expected = json!([
            { "key": "com.apple.preview", "name": "Preview", "site": false, "seconds": 12 * MIN },
            { "key": "news.example.com", "name": "news.example.com", "site": true, "seconds": 5 * MIN },
        ]);
        assert_eq!(out["unknown"], expected);
        assert_eq!(labels(&out).as_array().unwrap().last().unwrap(), &json!([50, 60, "work", "learned"]));
    }

    #[test]
    fn usage_is_one_total_per_app_and_site() {
        let apps = vec![app(0, 10, "Google Chrome", CHROME), app(10, 15, "Preview", None), app(20, 30, "Google Chrome", CHROME)];
        // the second page has no length, and is left out
        let out = label_day(&day(apps, vec![page(2, 5, "a.edu"), page(5, 5, "b.edu"), page(22, 30, "a.edu")]));
        // the browser's own row is only the time not under one of its pages, so every minute is counted once
        let expected = json!([
            { "name": "a.edu", "site": true, "seconds": 11 * MIN },
            { "name": "Google Chrome", "site": false, "seconds": 9 * MIN },
            { "name": "Preview", "site": false, "seconds": 5 * MIN },
        ]);
        assert_eq!(out["usage"], expected);
        // a day with nothing noted
        assert_eq!(label_day(&day(vec![], vec![])), json!({ "spans": [], "totals": {}, "unknown": [], "usage": [] }));
    }

    #[test]
    fn music_never_changes_the_mode() {
        let spotify = app(10, 20, "Spotify", Some("com.spotify.client"));
        let music = (None, Some(Source::Music));
        assert_eq!(classify(&spotify.thing, None, &Rules::new(), false), music);
        assert_eq!(classify(&spotify.thing, None, &Rules::new(), true), music);
        assert_eq!(classify(&page(0, 1, "open.spotify.com").thing, None, &Rules::new(), false), music);
        let rules = Rules::from([("com.spotify.client".into(), Mode::Relax)]);
        assert_eq!(classify(&spotify.thing, None, &rules, false), (Some(Mode::Relax), Some(Source::Learned)));
        // 10 min picking songs in the middle of study is still study, and the pet does not ask about it
        let out = label_day(&day(vec![spotify], vec![page(0, 10, "a.edu"), page(20, 30, "a.edu")]));
        assert_eq!((labels(&out), &out["unknown"]), (json!([[0, 30, "study", "rule"]]), &json!([])));
    }
}
