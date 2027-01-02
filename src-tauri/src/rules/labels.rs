//! Labels (spec "Activity modes"): every stretch of time is Study, Work, Relax, Life or Private.
//!
//! Signals, strongest first: a Private app (the gate already took its name), the user's declaration, a fix for that
//! page, a learned rule, the category of the app or site, the classifier's guess, then context (an old focus block
//! was running). The fix and the guess are handed in with the page: nothing here asks the model or the database.
//! A label changes only after about 3 minutes; shorter detours keep the label they interrupt.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const SMOOTH_SECS: i64 = 180;
pub(crate) const GAP_SECS: i64 = 15; // as in browser.rs: two spans further apart than this are not neighbors
pub(crate) const ASK_SECS: i64 = 180; // an app, a site or a page nothing knows is asked about once it has had this long in front today

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Mode {
    Study,
    Work,
    Relax,
    Life, // errands: neutral, so no streak time and never drift (the keeper in drift.rs)
    Private,
}

/// What was saved with a page on a mixed site, or on one without a rule, when it was noted (record_page in browser.rs).
#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Guess {
    Unsure, // the classifier was asked, and not sure enough
    #[serde(rename = "maybe")]
    MaybeRelax, // for the keeper only (page_signals in modes.rs): Relax, sure enough for the day's label, not for a nudge
    #[serde(untagged)]
    Is(Mode),
}

/// Where a label came from (the spec's label source). `Music` is a music app or site, which has no mode, and
/// `Tempting` a site in TEMPTING, which has none either.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Source {
    Declared,
    Fixed, // the user's word about this page (L-1)
    Learned,
    Rule,
    Guess,
    Context,
    Smoothed,
    Music,
    Tempting,
}

/// The user's answers, by `Thing::key`.
pub(crate) type Rules = BTreeMap<String, Mode>;

/// What is in front: a page (with a domain) or an app.
#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
pub(crate) struct Thing {
    pub(crate) app: Option<String>,
    pub(crate) bundle_id: Option<String>,
    pub(crate) domain: Option<String>,
    pub(crate) fix: Option<Mode>,    // of a page
    pub(crate) guess: Option<Guess>, // of a page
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

// shortcut: a short fixed list, by bundle ID or site in lower case (a site also covers its subdomains), as
// docs/labeling.md decides. Only general sites: one person's school, home or bank never goes in here.
// A change here needs a step in db.rs that drops the saved totals of the days it touches.
// Anything else is unknown until the user is asked ("ask once and remember"). YouTube is left out on
// purpose: a lecture and a vlog share the site.
const STUDY: &[&str] = &[
    "edu", "instructure.com", "gradescope.com", "piazza.com", "khanacademy.org", "coursera.org",
    "edx.org", "quizlet.com", "overleaf.com", "wolframalpha.com", "net.ankiweb.dtop", "ratemyprofessors.com",
];
const WORK: &[&str] = &["indeed.com", "joinhandshake.com", "glassdoor.com", "leetcode.com", "neetcode.io", "devpost.com"];
const RELAX: &[&str] = &[
    "netflix.com", "twitch.tv", "tiktok.com", "instagram.com", "facebook.com", "x.com",
    "twitter.com", "hulu.com", "disneyplus.com", "primevideo.com", "ebay.com", "etsy.com",
    "com.valvesoftware.steam", "com.apple.tv", "com.epicgames.launcher",
];
pub(crate) const LIFE: &[&str] = &[
    "linkedin.com", "meet.google.com", "zoom.us", "webex.com", // meetings are Life
    "booking.com", "expedia.com", "kayak.com", "airbnb.com", "instacart.com", "doordash.com", "ubereats.com", "grubhub.com",
];
// The page decides here, not the site: the classifier's guess, else unknown. Never asked about as a site, because
// one answer for all of it would silence the classifier. MIXED in training/pick_visits.py, with TEMPTING.
const MIXED: &[&str] = &[
    "claude.ai", "chatgpt.com", "gemini.google.com", "www.google.com", "docs.google.com", "calendar.google.com", "github.com",
];
// Mixed too, but mostly a feed. Until a page on it is known to be something else it is drift, and a long stay
// keeps no label: it must be no way around the keeper, and no Study time after Study.
const TEMPTING: &[&str] = &["reddit.com"];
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
    Guessed(Mode),
    Music,
    Mixed,
    Tempting,
}

fn category(thing: &Thing) -> Option<Category> {
    // one that was guessed was on a mixed site or without a rule then, also where a list now says more: a list from
    // the author's model file can make a part of a school's site mixed
    match (thing.guess, listed(thing)) {
        (Some(Guess::Is(mode)), _) => Some(Category::Guessed(mode)),
        (Some(Guess::Unsure | Guess::MaybeRelax), Some(Category::Is(_))) => Some(Category::Mixed),
        (_, found) => found,
    }
}

/// The site decides nothing: the classifier may be asked about a page on it. `mixed`: one page says nothing about the rest.
pub(crate) fn open_site(domain: &str) -> bool {
    let site = Thing { domain: Some(domain.into()), ..Default::default() };
    mixed_site(domain) || listed(&site).is_none()
}

pub(crate) fn mixed_site(domain: &str) -> bool {
    let site = Thing { domain: Some(domain.into()), ..Default::default() };
    matches!(listed(&site), Some(Category::Mixed | Category::Tempting))
}

/// What the built-in lists say.
fn listed(thing: &Thing) -> Option<Category> {
    let listed = |key: &str| {
        if STUDY.contains(&key) {
            Some(Category::Is(Mode::Study))
        } else if WORK.contains(&key) {
            Some(Category::Is(Mode::Work))
        } else if RELAX.contains(&key) {
            Some(Category::Is(Mode::Relax))
        } else if LIFE.contains(&key) {
            Some(Category::Is(Mode::Life))
        } else if MUSIC.contains(&key) {
            Some(Category::Music)
        } else if MIXED.contains(&key) {
            Some(Category::Mixed)
        } else if TEMPTING.contains(&key) {
            Some(Category::Tempting)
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
    if thing.fix.is_some() {
        return (thing.fix, Some(Source::Fixed));
    }
    if let Some(mode) = rules.get(&thing.key()) {
        return (Some(*mode), Some(Source::Learned));
    }
    match category(thing) {
        Some(Category::Is(mode)) => (Some(mode), Some(Source::Rule)),
        Some(Category::Guessed(mode)) => (Some(mode), Some(Source::Guess)),
        Some(Category::Music) => (None, Some(Source::Music)),
        Some(Category::Tempting) => (None, Some(Source::Tempting)),
        Some(Category::Mixed) | None if in_session => (Some(Mode::Study), Some(Source::Context)),
        Some(Category::Mixed) | None => (None, None),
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
    /// The user's word about a page: it keeps its label however short it was, and adds to the same label around it.
    fn by_hand(&self) -> bool {
        self.source == Some(Source::Fixed)
    }
    fn tempting(&self) -> bool {
        self.source == Some(Source::Tempting)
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
            Some(last) if last.mode == s.mode && last.fixed() == s.fixed() && last.by_hand() == s.by_hand() && last.tempting() == s.tempting() && s.start - last.end <= GAP_SECS => {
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

/// A stretch under 3 minutes, or one with no label, takes the label it interrupts. TEMPTING sites count as
/// Relax here, so turns between the two are one stretch. Only what a long stay on one is called differs:
/// unknown, also to what follows it. A page the user fixed is one stretch with its neighbors of the same mode, but
/// never takes another label.
fn smooth(spans: Vec<Labeled>) -> Vec<Labeled> {
    // `current` is Some(None) after a TEMPTING site, and None when there is nothing to carry on
    let (mut current, mut last_end): (Option<Option<Mode>>, _) = (None, None);
    let mut out = Vec::new();
    let relaxing = |s: &Labeled| !s.fixed() && (s.tempting() || s.mode == Some(Mode::Relax));
    let same = |a: &Labeled, b: &Labeled| (a.by_hand() || b.by_hand()) && a.mode == b.mode && !a.fixed() && !b.fixed();
    for run in merge(spans).chunk_by(|a, b| (relaxing(a) && relaxing(b) || same(a, b)) && b.start - a.end <= GAP_SECS) {
        let (start, end) = (run[0].start, run[run.len() - 1].end);
        if last_end.is_some_and(|last| start - last > GAP_SECS) {
            current = None; // a break or a closed lid: nothing carries across it
        }
        last_end = Some(end);
        let detour = if end - start < SMOOTH_SECS { current } else { None };
        for s in run {
            let mut s = s.clone();
            let unknown = s.mode.is_none() && !s.tempting();
            if s.fixed() {
                if s.source == Some(Source::Declared) {
                    current = Some(s.mode); // a glance at a Private app leaves the label as it was
                }
            } else if s.by_hand() {
                if detour.is_none() {
                    current = Some(s.mode);
                }
            } else if let Some(mode) = if unknown { current } else { detour } {
                if s.mode != mode {
                    (s.mode, s.source) = (mode, Some(Source::Smoothed));
                }
            } else if !unknown {
                if s.tempting() && run.len() > 1 && s.end - s.start < SMOOTH_SECS {
                    (s.mode, s.source) = (Some(Mode::Relax), Some(Source::Smoothed)); // a short look between Relax sites
                }
                current = Some(s.mode);
            }
            out.push(s);
        }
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
        if guessed && span.thing.fix.is_none() && !BROWSERS.contains(&key.as_str()) && !day.rules.contains_key(&key) && category(&span.thing).is_none() {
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
        let thing = Thing { app: Some(name.into()), bundle_id: bundle_id.map(Into::into), domain: None, ..Default::default() };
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
        assert_eq!(classify(&page(0, 1, "www.LinkedIn.com").thing, None, &none, false), (Some(Life), Some(Source::Rule)));
        assert_eq!(classify(&page(0, 1, "notlinkedin.com").thing, None, &none, false), (None, None)); // a whole name, not its ending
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

    fn guessed(start: i64, end: i64, domain: &str, guess: Guess) -> Span {
        let page = page(start, end, domain);
        Span { thing: Thing { guess: Some(guess), ..page.thing }, ..page }
    }
    fn fixed(start: i64, end: i64, domain: &str, mode: Mode) -> Span {
        let page = page(start, end, domain);
        Span { thing: Thing { fix: Some(mode), ..page.thing }, ..page }
    }

    #[test]
    fn a_fix_then_an_answer_then_the_lists_then_the_guess() {
        use Mode::*;
        let none = Rules::new();
        let github = guessed(0, 1, "github.com", Guess::Is(Study)).thing;
        assert_eq!(classify(&github, None, &none, false), (Some(Study), Some(Source::Guess)));
        let learned = Rules::from([("github.com".into(), Work)]);
        assert_eq!(classify(&github, None, &learned, false), (Some(Work), Some(Source::Learned)));
        let fixed = Thing { fix: Some(Life), ..github.clone() };
        assert_eq!(classify(&fixed, None, &learned, false), (Some(Life), Some(Source::Fixed)));
        assert_eq!(classify(&fixed, Some(Relax), &learned, false), (Some(Relax), Some(Source::Declared)));
        // a fix beats the built-in list, also for a music site
        for site in ["canvas.school.edu", "open.spotify.com"] {
            assert_eq!(classify(&Thing { fix: Some(Life), ..page(0, 1, site).thing }, None, &none, false).0, Some(Life));
        }
        // not sure enough: as if nobody had been asked, and a feed stays a feed
        let unsure = |site| classify(&guessed(0, 1, site, Guess::Unsure).thing, None, &none, false);
        assert_eq!([unsure("github.com"), unsure("news.example.com"), unsure("reddit.com")], [(None, None), (None, None), (None, Some(Source::Tempting))]);
        assert_eq!(classify(&guessed(0, 1, "reddit.com", Guess::Is(Study)).thing, None, &none, false).0, Some(Study));
        // a part of a school's site that the author's own list calls mixed: what was saved with the page decides
        assert_eq!([unsure("lab.school.edu"), classify(&guessed(0, 1, "lab.school.edu", Guess::Is(Work)).thing, None, &none, false)], [(None, None), (Some(Work), Some(Source::Guess))]);
    }

    #[test]
    fn where_the_classifier_may_be_asked() {
        let open = ["github.com", "www.google.com", "old.reddit.com", "news.example.com", "www.youtube.com"];
        let clear = ["canvas.school.edu", "www.linkedin.com", "netflix.com", "open.spotify.com", "indeed.com"];
        assert!(open.iter().all(|site| open_site(site)) && !clear.iter().any(|site| open_site(site)));
        assert!(mixed_site("old.reddit.com") && !mixed_site("news.example.com") && !mixed_site("canvas.school.edu"));
    }

    #[test]
    fn a_guess_is_a_label_and_ends_the_question() {
        let sure = |start, end| guessed(start, end, "news.example.com", Guess::Is(Mode::Work));
        let out = label_day(&day(vec![], vec![page(0, 10, "a.edu"), sure(10, 12), page(12, 20, "a.edu"), sure(20, 30)]));
        assert_eq!(labels(&out), json!([[0, 20, "study", "rule"], [20, 30, "work", "guess"]])); // a short one is a detour
        assert_eq!(out["unknown"], json!([]));
        // only the time it was not sure of is asked about
        let out = label_day(&day(vec![], vec![sure(0, 30), guessed(30, 33, "news.example.com", Guess::Unsure)]));
        assert_eq!(out["unknown"][0]["seconds"], 3 * MIN);
        let out = label_day(&day(vec![], vec![sure(0, 30), guessed(30, 32, "news.example.com", Guess::Unsure), fixed(40, 50, "news.example.com", Mode::Life)]));
        assert_eq!(out["unknown"], json!([]));
    }

    #[test]
    fn a_fix_counts_at_once() {
        use Mode::*;
        // one minute in front after an hour of Relax: no three minutes for it, and nothing for what comes after
        let out = label_day(&day(vec![], vec![page(0, 60, "netflix.com"), fixed(60, 61, "github.com", Study), page(61, 62, "netflix.com")]));
        assert_eq!(labels(&out), json!([[0, 60, "relax", "rule"], [60, 61, "study", "fixed"], [61, 62, "relax", "rule"]]));
        // with its neighbors it is one stretch: two minutes of each are four
        let out = label_day(&day(vec![], vec![page(0, 60, "netflix.com"), fixed(60, 62, "github.com", Study), page(62, 64, "a.edu"), page(64, 65, "netflix.com")]));
        assert_eq!(out["totals"], json!({ "relax": 60 * MIN, "study": 5 * MIN }));
        // without the fix they were a detour, and so they were if the fix is for something else
        let out = label_day(&day(vec![], vec![page(0, 60, "netflix.com"), fixed(60, 62, "github.com", Life), page(62, 64, "a.edu"), page(64, 65, "netflix.com")]));
        assert_eq!(out["totals"], json!({ "relax": 63 * MIN, "life": 2 * MIN }));
        // unknown time goes on with the label around it, and a long fixed page is such a label
        let out = label_day(&day(vec![], vec![fixed(0, 10, "github.com", Work), page(10, 20, "docs.google.com")]));
        assert_eq!(out["totals"], json!({ "work": 20 * MIN }));
        // what the user declared is stronger still
        let out = label_day(&DayInput {
            pages: vec![fixed(0, 10, "github.com", Relax)],
            declarations: vec![Interval { start: 0, end: 10 * MIN, mode: Some(Work) }],
            ..Default::default()
        });
        assert_eq!(out["totals"], json!({ "work": 10 * MIN }));
    }

    #[test]
    fn a_page_as_the_database_has_it() {
        let read = |fix: &str, guess: &str| -> Thing {
            let span: Span = serde_json::from_str(&format!(r#"{{"start":0,"end":1,"domain":"a.b","fix":{fix},"guess":{guess}}}"#)).unwrap();
            span.thing
        };
        let plain = page(0, 1, "a.b").thing;
        assert_eq!(read("null", "null"), plain);
        assert_eq!(read("\"life\"", "\"unsure\""), Thing { fix: Some(Mode::Life), guess: Some(Guess::Unsure), ..plain.clone() });
        assert_eq!(read("null", "\"work\""), Thing { guess: Some(Guess::Is(Mode::Work)), ..plain });
    }

    #[test]
    fn the_lists_are_in_lower_case() {
        // a key is lowercased before it is looked up, so an entry with a capital would never match
        for key in [STUDY, WORK, RELAX, LIFE, MIXED, TEMPTING, MUSIC, BROWSERS].concat() {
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
    fn life_is_a_mode_of_its_own() {
        // a glance at LinkedIn is still study; a longer errand is Life, and a declared one is never relabeled
        let out = label_day(&DayInput {
            pages: vec![page(0, 10, "a.edu"), page(10, 12, "www.linkedin.com"), page(12, 20, "a.edu"), page(20, 30, "us02web.zoom.us"), page(30, 50, "a.edu")],
            declarations: vec![Interval { start: 40 * MIN, end: 42 * MIN, mode: Some(Mode::Life) }],
            ..Default::default()
        });
        assert_eq!(labels(&out), json!([[0, 20, "study", "rule"], [20, 30, "life", "rule"], [30, 40, "study", "rule"], [40, 42, "life", "declared"], [42, 50, "study", "rule"]]));
        assert_eq!(out["totals"], json!({ "study": 38 * MIN, "life": 12 * MIN }));
        // the longest name wins: a meeting on a site whose neighbors are mixed
        assert_eq!(classify(&page(0, 1, "meet.google.com").thing, None, &Rules::new(), false).0, Some(Mode::Life));
    }

    #[test]
    fn mixed_sites_are_unknown_and_never_asked_about() {
        let none = Rules::new();
        for site in ["www.google.com", "claude.ai", "gist.github.com"] {
            let thing = page(0, 1, site).thing;
            assert_eq!(classify(&thing, None, &none, false), (None, None), "{site}");
            // the user's word still counts
            assert_eq!(classify(&thing, Some(Mode::Work), &none, false).0, Some(Mode::Work));
            assert_eq!(classify(&thing, None, &Rules::from([(site.into(), Mode::Study)]), false), (Some(Mode::Study), Some(Source::Learned)));
        }
        let out = label_day(&day(vec![], vec![page(0, 10, "docs.google.com"), page(10, 20, "www.reddit.com"), page(20, 30, "news.example.com")]));
        assert_eq!(out["totals"], json!({ "unknown": 30 * MIN }));
        assert_eq!((out["unknown"].as_array().unwrap().len(), &out["unknown"][0]["key"]), (1, &json!("news.example.com")));
    }

    #[test]
    fn a_long_stay_on_reddit_is_no_study_time() {
        // like any unknown site, Docs takes the label it follows. Reddit does not, also right after something unknown
        let out = label_day(&day(vec![], vec![page(0, 10, "a.edu"), page(10, 20, "docs.google.com"), page(20, 50, "www.reddit.com"), page(50, 60, "a.edu")]));
        assert_eq!(labels(&out), json!([[0, 20, "study", "rule"], [20, 50, null, "tempting"], [50, 60, "study", "rule"]]));
        // the user's answer decides
        let rules = Rules::from([("www.reddit.com".into(), Mode::Study)]);
        assert_eq!(classify(&page(0, 1, "www.reddit.com").thing, None, &rules, false), (Some(Mode::Study), Some(Source::Learned)));
    }

    #[test]
    fn two_short_stretches_of_one_mode_add_up() {
        let out = label_day(&day(vec![], vec![page(0, 10, "a.edu"), page(10, 12, "tiktok.com"), page(12, 14, "netflix.com")]));
        assert_eq!(labels(&out), json!([[0, 10, "study", "rule"], [10, 14, "relax", "rule"]]));
    }

    #[test]
    fn reddit_and_relax_in_turns_add_up() {
        let out = label_day(&day(vec![], vec![page(0, 10, "a.edu"), page(10, 12, "reddit.com"), page(12, 14, "netflix.com")]));
        assert_eq!(labels(&out), json!([[0, 10, "study", "rule"], [10, 14, "relax", "smoothed"]]));
        // 20 minutes in 2-minute turns, whichever comes first
        for first in [0, 1] {
            let turns = (0..10).map(|i| page(10 + 2 * i, 12 + 2 * i, ["reddit.com", "tiktok.com"][(i as usize + first) % 2]));
            let out = label_day(&day(vec![], [page(0, 10, "a.edu")].into_iter().chain(turns).collect()));
            assert_eq!(out["totals"], json!({ "study": 10 * MIN, "relax": 20 * MIN }));
        }
        // under 3 minutes together is a detour; a long stay stays unknown, and a glance at Canvas in it starts no Study
        let out = label_day(&day(vec![], vec![
            page(0, 10, "a.edu"), page(10, 11, "reddit.com"), page(11, 12, "tiktok.com"), page(12, 20, "a.edu"),
            page(20, 22, "tiktok.com"), page(22, 30, "reddit.com"), page(30, 31, "a.edu"), page(31, 33, "reddit.com"), page(33, 40, "a.edu"),
        ]));
        assert_eq!(out["totals"], json!({ "study": 27 * MIN, "relax": 2 * MIN, "unknown": 11 * MIN }));
    }

    #[test]
    fn reddit_earns_what_any_relax_site_earns() {
        // made-up days: with TikTok in Reddit's place, the time in Study, Work and Life is the same
        let sites = ["reddit.com", "tiktok.com", "a.edu", "indeed.com", "zoom.us", "docs.google.com", "open.spotify.com"];
        let mut seed: u64 = 1;
        let mut random = |below: u64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((seed >> 33) % below) as i64
        };
        for _ in 0..2000 {
            let (mut at, mut input) = (0, DayInput::default());
            for _ in 0..25 {
                at += [0, 0, 0, 10, 60][random(5) as usize];
                let end = at + [20, 90, 170, 400][random(4) as usize];
                let (thing, pick) = (page(0, 1, sites[random(7) as usize]).thing, random(12));
                match pick {
                    0 => input.apps.push(Span { start: at, end, thing: app(0, 1, "Private", None).thing }),
                    _ => input.pages.push(Span { start: at, end, thing }),
                }
                if pick == 1 {
                    input.declarations.push(Interval { start: at, end, mode: Some([Mode::Study, Mode::Relax][random(2) as usize]) });
                }
                at = end;
            }
            let reddit = label_day(&input)["totals"].clone();
            for page in input.pages.iter_mut().filter(|p| p.thing.domain.as_deref() == Some("reddit.com")) {
                page.thing.domain = Some("tiktok.com".into());
            }
            let tiktok = label_day(&input)["totals"].clone();
            for mode in ["study", "work", "life"] {
                assert_eq!(reddit[mode], tiktok[mode], "{mode}: {input:?}");
            }
        }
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
