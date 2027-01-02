//! Drift ladder (spec "Focus keeper"): while the keeper is on, time on something that is Relax makes
//! the pet step in, a little more the longer it lasts.
//!
//! Step 1 after 30 s (a glance), step 2 after 2 min (a speech bubble), step 3 after 5 min (the pet sits
//! in the way), step 4 after 10 min (the app blocks the site for 5 minutes, if the user opted in).

use super::labels::{classify, Guess, Mode, Rules, Source, Thing, GAP_SECS};

const STEPS: [(i64, u8); 4] = [(30, 1), (120, 2), (300, 3), (600, 4)]; // seconds of drift -> step
const MUSIC_GRACE: i64 = 60; // a music app or tab may be in front this long, to skip a song, before it is drift
const ON_AFTER: i64 = 300; // seconds of Study or Work before the keeper turns on
const OFF_AFTER: i64 = 900; // this much Relax in a row was a break: the keeper turns off
const AWAY_SECS: i64 = 300; // no sample for this long (the lid was shut, or nobody was there) was a break too

/// Feed patterns on a site that is otherwise fine: YouTube's home page, its feeds and Shorts.
fn feed(url: Option<&str>) -> bool {
    let Some(url) = url.and_then(|u| tauri::Url::parse(u).ok()) else { return false };
    let youtube = url.host_str().is_some_and(|h| h == "youtube.com" || h.ends_with(".youtube.com"));
    youtube && (matches!(url.path(), "" | "/") || url.path().starts_with("/shorts") || url.path().starts_with("/feed"))
}

/// Life, unknown and Private things are not drift, except a mixed site that is mostly a feed (TEMPTING in labels.rs).
fn is_drift(front: &Thing, url: Option<&str>, rules: &Rules) -> bool {
    let (mode, source) = classify(front, None, rules, false);
    mode == Some(Mode::Relax) || source == Some(Source::Tempting) || feed(url)
}

/// A page the classifier takes for Relax without being very sure, and nothing else knows: it is time off, but no drift.
fn may_be_relax(front: &Thing, rules: &Rules) -> bool {
    front.guess == Some(Guess::MaybeRelax) && classify(front, None, rules, false).1.is_none()
}

/// A music app or site in front: fine for a minute, drift after that.
fn is_music(front: &Thing, rules: &Rules) -> bool {
    classify(front, None, rules, false).1 == Some(Source::Music)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct DriftState {
    pub(crate) step: u8,             // 0 to 4; 0 also while the ladder stands still
    pub(crate) seconds: i64,         // drift so far
    pub(crate) what: Option<String>, // its name
    pub(crate) returned: bool,       // true on the one update that ends drift the pet had spoken up about
}

#[derive(Default)]
struct Drift {
    since: Option<i64>,       // when this stretch of drift began, later by the time the ladder stood still
    relaxing: Option<i64>,    // when Relax "in a row" began: drift, and pages that may be Relax
    music_since: Option<i64>, // when a music app or tab came to the front
    last: Option<i64>,        // when update was last called
    step: u8,
}

impl Drift {
    /// Called with every sample of the front app. `music` is not drift until it has been in front for
    /// MUSIC_GRACE; the ladder starts there. `maybe`: a page that may be Relax. The ladder stands still on it, without a
    /// step, and goes on where it was when the drift does.
    // shortcut: one sample that is not drift ends the stretch, so a 5-second look at the notes starts
    // the ladder again from nothing. Let a short return keep the count if that gets gamed.
    fn update(&mut self, now: i64, drifting: bool, what: &str, music: bool, maybe: bool) -> DriftState {
        let gap = self.last.map_or(-1, |last| now - last);
        if !(0..=GAP_SECS).contains(&gap) {
            *self = Drift::default(); // a break, a closed lid or a clock set back: nothing carries across it
        }
        self.last = Some(now);
        self.music_since = music.then(|| self.music_since.unwrap_or(now));
        let drifting = drifting || self.music_since.is_some_and(|since| now - since >= MUSIC_GRACE);
        if !drifting && !maybe {
            let returned = self.step >= 2;
            (self.since, self.relaxing, self.step) = (None, None, 0);
            return DriftState { returned, ..Default::default() };
        }
        self.relaxing.get_or_insert(now);
        if !drifting {
            self.since = self.since.map(|since| since + gap);
            return DriftState { seconds: self.since.map_or(0, |since| now - since), ..Default::default() };
        }
        let seconds = now - *self.since.get_or_insert(now);
        self.step = STEPS.iter().rev().find(|(after, _)| seconds >= *after).map_or(0, |(_, step)| *step);
        DriftState { step: self.step, seconds, what: Some(what.to_string()), returned: false }
    }
}

/// What the pet follows (rules/pet.rs).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Watch {
    pub(crate) drift: DriftState,
    pub(crate) on: bool,           // the keeper is on
    pub(crate) mode: Option<Mode>, // of what is in front right now, not smoothed
    pub(crate) take_break: bool, // true on the one update that suggests a break
}

impl Watch {
    pub(crate) fn step(&self) -> u8 {
        self.drift.step
    }
    /// Changes the name of what the user drifted to, if they did.
    pub(crate) fn rename(&mut self, name: String) {
        if let Some(what) = &mut self.drift.what {
            *what = name;
        }
    }
}

/// Turns the focus keeper on and off by itself, and runs the ladder (Drift) while it is on.
///
/// On after ON_AFTER of Study or Work. Off after a break: OFF_AFTER of Relax in a row, AWAY_SECS
/// with no sample, or the user saying they are relaxing. A page that may be Relax counts toward that row.
/// A break is suggested once per run.
/// Life neither adds to a run nor ends it: the run waits. Like anything that is not drift, it ends Relax "in a row".
#[derive(Default)]
pub(crate) struct Keeper {
    drift: Drift,
    last: Option<i64>,     // when update was last called
    earned: i64,           // seconds of Study or Work since the keeper was last off
    on_since: Option<i64>, // None while the keeper is off
    suggested: bool,       // a break has been suggested in this run
}

/// One sample of the front app, already judged.
struct Sample<'a> {
    mode: Option<Mode>,
    drifting: bool,
    maybe: bool, // it may be Relax
    what: &'a str,
    music: bool,
    relax_declared: bool,
    break_after_min: i64, // 0 or less: never suggest one
}

impl Keeper {
    fn off(&mut self) {
        // a fresh ladder, so a break is not answered with "welcome back"
        *self = Keeper { last: self.last, ..Default::default() };
    }

    // shortcut: while the keeper is off, `earned` only goes up, so two minutes of work, an hour of
    // Relax with no gap, and three more minutes turn it on. Let Relax wear `earned` down if that
    // turns it on too easily.
    fn update(&mut self, now: i64, s: Sample) -> Watch {
        let gap = self.last.map_or(AWAY_SECS, |last| now - last);
        self.last = Some(now);
        let counts = (0..=GAP_SECS).contains(&gap); // not a nap, and not a clock that was set back
        if gap >= AWAY_SECS || s.relax_declared {
            self.off();
        } else if matches!(s.mode, Some(Mode::Study | Mode::Work)) && !s.drifting && !s.music && counts {
            self.earned += gap;
        }
        if !counts || s.mode == Some(Mode::Life) {
            // a nap or an errand does not bring the break suggestion closer, and a clock set back does not push it away
            self.on_since = self.on_since.map(|since| since + gap);
        }
        if self.on_since.is_none() && self.earned >= ON_AFTER {
            self.on_since = Some(now);
        }
        let on = self.on_since.is_some();
        let mut drift = self.drift.update(now, on && s.drifting, s.what, on && s.music, on && s.maybe);
        if self.drift.relaxing.is_some_and(|since| now - since >= OFF_AFTER) {
            self.off();
            drift = DriftState::default();
        }
        // the run began ON_AFTER before the keeper turned on
        let due = self.on_since.is_some_and(|since| now - since + ON_AFTER >= s.break_after_min * 60);
        let take_break = due && !self.suggested && s.break_after_min > 0;
        self.suggested |= take_break;
        Watch { drift, on: self.on_since.is_some(), mode: s.mode, take_break }
    }

    /// Called with every sample: what is in front at `now` (epoch seconds), and its address if it is a page.
    /// `on_break`: the user said so on a drift card. The keeper turns off, and comes back on as it always does;
    /// that is what ends the break (rules/pet.rs).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn watch(&mut self, now: i64, front: &Thing, url: Option<&str>, declared: Option<Mode>, rules: &Rules, break_after_min: i64, on_break: bool) -> Watch {
        if on_break && self.on_since.is_some() {
            self.off();
        }
        // the user says it is an errand: nothing is drift, and a ladder that had begun ends without a "welcome back"
        let errand = declared == Some(Mode::Life);
        if errand {
            self.drift = Drift::default();
        }
        let sample = Sample {
            mode: classify(front, declared, rules, false).0,
            drifting: !errand && is_drift(front, url, rules),
            maybe: !errand && may_be_relax(front, rules),
            what: front.name(),
            music: !errand && is_music(front, rules),
            relax_declared: declared == Some(Mode::Relax),
            break_after_min,
        };
        self.update(now, sample)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn app(name: &str, bundle_id: Option<&str>) -> Thing {
        Thing { app: Some(name.into()), bundle_id: bundle_id.map(Into::into), ..Default::default() }
    }
    fn page(domain: &str) -> Thing {
        Thing { domain: Some(domain.into()), ..Default::default() }
    }
    fn state(step: u8, seconds: i64, what: Option<&str>, returned: bool) -> DriftState {
        DriftState { step, seconds, what: what.map(Into::into), returned }
    }

    #[test]
    fn what_counts_as_drift() {
        let none = Rules::new();
        let preview = app("Preview", Some("com.apple.Preview"));
        assert!(is_drift(&page("www.reddit.com"), Some("https://www.reddit.com/r/all"), &none));
        assert!(is_drift(&app("Steam", Some("com.valvesoftware.steam")), None, &none));
        assert!(!is_drift(&page("canvas.school.edu"), None, &none));
        // unknown and Private things are left alone
        assert!(!is_drift(&preview, None, &none) && !is_drift(&app("Private", None), None, &none));
        // Life never is; of the mixed sites only Reddit is, whatever page of it
        assert!(!is_drift(&page("www.linkedin.com"), None, &none) && !is_drift(&page("www.google.com"), None, &none));
        assert!(is_drift(&page("old.reddit.com"), Some("https://old.reddit.com/r/learnprogramming/comments/1"), &none));
        // the user's own answer decides, both ways
        assert!(!is_drift(&page("reddit.com"), None, &Rules::from([("reddit.com".into(), Mode::Study)])));
        assert!(is_drift(&preview, None, &Rules::from([("com.apple.preview".into(), Mode::Relax)])));
    }

    #[test]
    fn what_is_known_about_a_page_decides_on_reddit_too() {
        let none = Rules::new();
        let with = |site: &str, fix, guess| is_drift(&Thing { fix, guess, ..page(site) }, Some("https://www.reddit.com/r/all"), &none);
        assert!(!with("www.reddit.com", Some(Mode::Study), None) && !with("www.reddit.com", None, Some(Guess::Is(Mode::Work))));
        assert!(with("www.reddit.com", None, Some(Guess::Unsure)) && with("www.reddit.com", Some(Mode::Relax), Some(Guess::Is(Mode::Study))));
        // elsewhere: a page that is Relax is drift, and one nobody is sure of is left alone
        assert!(with("github.com", None, Some(Guess::Is(Mode::Relax))) && !with("github.com", None, Some(Guess::Unsure)));
        // a feed stays one
        assert!(is_drift(&Thing { fix: Some(Mode::Study), ..page("www.youtube.com") }, Some("https://www.youtube.com/"), &none));
    }

    #[test]
    fn youtube_feeds_but_not_videos() {
        for url in ["https://www.youtube.com/", "https://www.youtube.com", "https://www.youtube.com/shorts/abc", "https://m.youtube.com/feed/subscriptions"] {
            assert!(feed(Some(url)), "{url}");
        }
        for url in [Some("https://www.youtube.com/watch?v=abc"), Some("https://notyoutube.com/"), Some(""), None] {
            assert!(!feed(url), "{url:?}");
        }
        // Shorts are drift even when the user said YouTube is for study
        assert!(is_drift(&page("www.youtube.com"), Some("https://www.youtube.com/shorts/abc"), &Rules::from([("www.youtube.com".into(), Mode::Study)])));
    }

    #[test]
    fn ladder() {
        let mut drift = Drift::default();
        let steps: Vec<u8> = (1000..1320).step_by(5).map(|t| drift.update(t, true, "reddit.com", false, false).step).collect();
        // 30 s of grace, then a glance, a bubble at 2 min, sitting in the way at 5
        assert_eq!([steps[5], steps[6], steps[23], steps[24], steps[59], steps[60]], [0, 1, 1, 2, 2, 3]);
        assert_eq!(drift.update(1320, true, "netflix.com", false, false), state(3, 320, Some("netflix.com"), false));
        // step 4 at 10 min, for the opt-in block
        let later: Vec<u8> = (1325..1605).step_by(5).map(|t| drift.update(t, true, "netflix.com", false, false).step).collect();
        assert_eq!(later[later.len() - 2..], [3, 4]);
        // coming back is noticed once, and the next drift starts from nothing
        assert_eq!(drift.update(1605, false, "x", false, false), state(0, 0, None, true));
        assert!(!drift.update(1610, false, "x", false, false).returned);
        assert_eq!(drift.update(1615, true, "reddit.com", false, false).step, 0);
    }

    #[test]
    fn a_glance_is_not_celebrated_and_a_gap_resets() {
        let mut drift = Drift::default();
        let mut run = |from: i64, to: i64| (from..to).step_by(5).map(|t| drift.update(t, true, "x", false, false)).last().unwrap();
        assert_eq!(run(0, 45).step, 1);
        assert!(!drift.update(45, false, "x", false, false).returned);
        // 3 min of drift, then a break: nothing is left of it afterwards
        let mut run = |from: i64, to: i64| (from..to).step_by(5).map(|t| drift.update(t, true, "x", false, false)).last().unwrap();
        run(100, 285);
        assert_eq!(run(900, 905), state(0, 0, Some("x"), false));
        run(905, 1085);
        assert!(!drift.update(2000, false, "x", false, false).returned);
    }

    #[test]
    fn music_in_front_has_a_minute_of_grace() {
        let (spotify, none) = (app("Spotify", Some("com.spotify.client")), Rules::new());
        assert!(is_music(&spotify, &none) && is_music(&page("music.youtube.com"), &none));
        assert!(!is_drift(&spotify, None, &none) && !is_music(&page("www.youtube.com"), &none));
        // the user's answer makes it plain drift
        assert!(!is_music(&spotify, &Rules::from([("com.spotify.client".into(), Mode::Relax)])));
        let mut drift = Drift::default();
        // skipping a song: 55 s in front, then back, is nothing at all
        for t in (0..60).step_by(5) {
            assert_eq!(drift.update(t, false, "Spotify", true, false).step, 0);
        }
        assert_eq!(drift.update(60, false, "x", false, false), DriftState::default());
        // left in front: drift starts at 60 s, and the ladder's own steps count from there
        let steps: BTreeMap<i64, DriftState> = (0..185).step_by(5).map(|t| (t, drift.update(100 + t, false, "Spotify", true, false))).collect();
        assert_eq!([55, 60, 85, 90, 175, 180].map(|t| steps[&t].step), [0, 0, 0, 1, 1, 2]);
        assert_eq!((steps[&55].what.as_deref(), steps[&60].what.as_deref(), steps[&90].seconds), (None, Some("Spotify"), 30));
    }

    const STUDY: Sample = Sample { mode: Some(Mode::Study), drifting: false, maybe: false, what: "x", music: false, relax_declared: false, break_after_min: 50 };
    const RELAX: Sample = Sample { mode: Some(Mode::Relax), drifting: true, ..STUDY };

    /// One sample every 5 s from `start` for `secs` seconds. -> { time: state }
    fn samples(keeper: &mut Keeper, start: i64, secs: i64, s: &Sample) -> BTreeMap<i64, Watch> {
        (start..=start + secs).step_by(5).map(|t| (t, keeper.update(t, Sample { ..*s }))).collect()
    }
    /// A keeper that turned on at t=300, after samples of Study from 0.
    fn on_keeper() -> Keeper {
        let mut keeper = Keeper::default();
        samples(&mut keeper, 0, 300, &STUDY);
        keeper
    }

    #[test]
    fn on_after_five_minutes_of_study_or_work() {
        for mode in [Mode::Study, Mode::Work] {
            let states = samples(&mut Keeper::default(), 0, 300, &Sample { mode: Some(mode), ..STUDY });
            assert_eq!((states[&295].on, states[&300].on), (false, true), "{mode:?}");
        }
    }

    #[test]
    fn what_does_not_earn() {
        // unknown, Private and Relax time never turn it on, and Relax is not drift while it is off
        for s in [Sample { mode: None, ..STUDY }, Sample { mode: Some(Mode::Private), ..STUDY }, RELAX, Sample { mode: None, music: true, ..STUDY }] {
            let last = &samples(&mut Keeper::default(), 0, 900, &s)[&900];
            assert_eq!((last.on, last.step()), (false, 0), "{:?}", s.mode);
        }
        // an unknown app in the middle neither adds nor takes away
        let mut keeper = Keeper::default();
        samples(&mut keeper, 0, 200, &STUDY);
        assert!(!samples(&mut keeper, 205, 195, &Sample { mode: None, ..STUDY })[&400].on);
        let states = samples(&mut keeper, 405, 95, &STUDY);
        assert_eq!((states[&495].on, states[&500].on), (false, true));
    }

    #[test]
    fn the_ladder_runs_only_while_on() {
        let mut keeper = on_keeper();
        let last = samples(&mut keeper, 305, 120, &RELAX).remove(&425).unwrap();
        assert_eq!((last.step(), last.on, last.drift.what.as_deref()), (2, true, Some("x")));
        let back = keeper.update(430, STUDY);
        assert_eq!((back.drift.returned, back.on, back.step()), (true, true, 0));
    }

    #[test]
    fn fifteen_minutes_of_relax_was_a_break() {
        let mut keeper = on_keeper();
        let states = samples(&mut keeper, 305, 900, &RELAX);
        assert_eq!((states[&1200].on, states[&1200].step()), (true, 4));
        // the keeper lets go without a "welcome back", and the five minutes are earned again
        assert_eq!(states[&1205], Watch { drift: DriftState::default(), on: false, mode: Some(Mode::Relax), take_break: false });
        let states = samples(&mut keeper, 1210, 295, &STUDY);
        assert_eq!((states[&1500].on, states[&1505].on), (false, true));
    }

    const MAYBE: Sample = Sample { mode: None, maybe: true, ..STUDY };

    #[test]
    fn a_page_that_may_be_relax_holds_the_ladder_and_counts_as_time_off() {
        // alone: no step, no words, and off after the same 15 minutes
        let mut keeper = on_keeper();
        let states = samples(&mut keeper, 305, 900, &MAYBE);
        assert!(states.values().all(|s| s.drift == DriftState::default()));
        assert_eq!((states[&1200].on, states[&1205].on), (true, false));
        // in the middle of a drift: the ladder stands still, goes on where it was, and the row is not broken
        let mut keeper = on_keeper();
        assert_eq!(samples(&mut keeper, 305, 200, &RELAX)[&505].drift, state(2, 200, Some("x"), false));
        assert!(samples(&mut keeper, 510, 55, &MAYBE).values().all(|s| s.drift == state(0, 200, None, false)));
        let states = samples(&mut keeper, 570, 635, &RELAX);
        assert_eq!((states[&570].drift.clone(), states[&670].step(), states[&1200].on, states[&1205].on), (state(2, 205, Some("x"), false), 3, true, false));
        // back in Study after one is a return, if there was something to return from
        for (drift, returned) in [(200, true), (60, false)] {
            let mut keeper = on_keeper();
            samples(&mut keeper, 305, drift, &RELAX);
            samples(&mut keeper, 310 + drift, 60, &MAYBE);
            assert_eq!(keeper.update(375 + drift, STUDY).drift, state(0, 0, None, returned));
        }
        // it starts no ladder, and an unknown page ends the row as before
        let mut keeper = on_keeper();
        samples(&mut keeper, 305, 595, &MAYBE);
        assert_eq!(samples(&mut keeper, 905, 30, &RELAX)[&905].drift, state(0, 0, Some("x"), false));
        keeper.update(940, Sample { mode: None, ..STUDY });
        assert!(samples(&mut keeper, 945, 895, &MAYBE)[&1840].on);
    }

    #[test]
    fn what_is_known_beats_a_page_that_may_be_relax() {
        let maybe = |site: &str, fix, rules: &Rules| {
            let front = Thing { fix, guess: Some(Guess::MaybeRelax), ..page(site) };
            (is_drift(&front, None, rules), may_be_relax(&front, rules))
        };
        let none = Rules::new();
        assert_eq!(maybe("docs.google.com", None, &none), (false, true));
        assert_eq!(maybe("forum.example.com", None, &none), (false, true));
        assert_eq!(maybe("www.reddit.com", None, &none), (true, false)); // drift by its own rule
        assert_eq!(maybe("docs.google.com", Some(Mode::Study), &none), (false, false));
        assert_eq!(maybe("docs.google.com", Some(Mode::Relax), &none), (true, false));
        assert_eq!(maybe("forum.example.com", None, &Rules::from([("forum.example.com".into(), Mode::Life)])), (false, false));
        // on an errand nothing counts, so the row starts again after it
        let front = Thing { guess: Some(Guess::MaybeRelax), ..page("docs.google.com") };
        let mut keeper = on_keeper();
        let on = (305..=1500).step_by(5).map(|t| keeper.watch(t, &front, None, (t == 900).then_some(Mode::Life), &none, 0, false).on).last();
        assert_eq!(on, Some(true));
    }

    #[test]
    fn five_minutes_away_was_a_break() {
        // a shorter gap adds nothing and changes nothing
        assert!(on_keeper().update(595, STUDY).on);
        assert!(!on_keeper().update(600, STUDY).on);
        // and a keeper that was nudging does not welcome anyone back after it
        let mut keeper = on_keeper();
        samples(&mut keeper, 305, 300, &RELAX);
        assert!(!keeper.update(1000, STUDY).drift.returned);
    }

    #[test]
    fn a_clock_set_back_costs_nothing() {
        // four minutes of study, the clock goes back an hour, and one more minute turns it on
        let mut keeper = Keeper::default();
        samples(&mut keeper, 10_000, 240, &STUDY);
        let states = samples(&mut keeper, 10_240 - 3600, 60, &STUDY);
        assert_eq!((states[&6695].on, states[&6700].on), (false, true));
        // while it is on: the ladder starts again, and the break suggestion keeps its 50 minutes of work
        let mut keeper = Keeper::default();
        samples(&mut keeper, 10_000, 300, &STUDY);
        samples(&mut keeper, 10_305, 200, &RELAX);
        let states = samples(&mut keeper, 6_900, 120, &RELAX);
        assert_eq!((states[&6900].step(), states[&6930].step(), states[&7020].step()), (0, 1, 2));
        let breaks: Vec<i64> = samples(&mut keeper, 7_025, 3600, &STUDY).into_iter().filter(|(_, s)| s.take_break).map(|(t, _)| t).collect();
        assert_eq!(breaks, [6_900 + 3000 - 505]); // 505 s were over before the clock changed
    }

    #[test]
    fn life_neither_earns_nor_ends_a_run() {
        const LIFE: Sample = Sample { mode: Some(Mode::Life), ..STUDY };
        assert!(!samples(&mut Keeper::default(), 0, 3600, &LIFE)[&3600].on);
        // 200 s of study, ten minutes of errands, 100 s more: on, as if the errands were not there
        let mut keeper = Keeper::default();
        samples(&mut keeper, 0, 200, &STUDY);
        samples(&mut keeper, 205, 595, &LIFE);
        let states = samples(&mut keeper, 805, 95, &STUDY);
        assert_eq!((states[&895].on, states[&900].on), (false, true));
        // half an hour of it leaves the keeper on, and the break suggestion comes that much later
        let mut keeper = on_keeper();
        assert!(samples(&mut keeper, 305, 1795, &LIFE).values().all(|s| s.on && s.step() == 0 && !s.take_break));
        let breaks: Vec<i64> = samples(&mut keeper, 2105, 3600, &STUDY).into_iter().filter(|(_, s)| s.take_break).map(|(t, _)| t).collect();
        assert_eq!(breaks, [3000 + 1800]);
        // Relax "in a row" is counted from nothing after it
        let mut keeper = on_keeper();
        samples(&mut keeper, 305, 800, &RELAX);
        keeper.update(1110, LIFE);
        assert!(samples(&mut keeper, 1115, 895, &RELAX)[&2010].on);
    }

    #[test]
    fn life_declared_stops_the_nudges_only() {
        let (reddit, spotify, none) = (page("www.reddit.com"), app("Spotify", Some("com.spotify.client")), Rules::new());
        let mut keeper = on_keeper();
        let drifting = (305..=605).step_by(5).map(|t| keeper.watch(t, &reddit, None, None, &none, 50, false)).last().unwrap();
        assert_eq!(drifting.step(), 3);
        for t in (610..2000).step_by(5) {
            let front = if t < 1000 { &reddit } else { &spotify };
            let state = keeper.watch(t, front, None, Some(Mode::Life), &none, 50, false);
            assert_eq!((state.on, state.drift, state.mode), (true, DriftState::default(), Some(Mode::Life)), "{t}");
        }
    }

    #[test]
    fn a_break_turns_it_off_until_five_minutes_of_study() {
        let (reddit, leetcode, none) = (page("www.reddit.com"), page("leetcode.com"), Rules::new());
        let mut keeper = on_keeper();
        let mut run = |front: &Thing, from: i64, to: i64| -> Vec<Watch> {
            (from..=to).step_by(5).map(|t| keeper.watch(t, front, None, None, &none, 50, true)).collect()
        };
        // hours of it: no ladder, and nobody is welcomed back
        let quiet = |states: Vec<Watch>| states.iter().all(|s| !s.on && s.drift == DriftState::default() && !s.take_break);
        assert!(quiet(run(&reddit, 305, 9000)));
        assert!(quiet(run(&leetcode, 9005, 9295)));
        let back = run(&leetcode, 9300, 9300).remove(0);
        assert!(back.on && !back.drift.returned);
    }

    #[test]
    fn relax_declared_keeps_it_off() {
        let state = on_keeper().update(305, Sample { relax_declared: true, ..RELAX });
        assert_eq!((state.on, state.step()), (false, 0));
        assert!(!samples(&mut Keeper::default(), 0, 900, &Sample { relax_declared: true, ..RELAX })[&900].on);
    }

    #[test]
    fn a_break_is_suggested_once_per_run() {
        let breaks = |states: BTreeMap<i64, Watch>| states.into_iter().filter(|(_, s)| s.take_break).map(|(t, _)| t).collect::<Vec<_>>();
        let mut keeper = Keeper::default();
        assert_eq!(breaks(samples(&mut keeper, 0, 3600, &STUDY)), [3000]); // 50 minutes of work
        // away for a while, then a new run: suggested again, 50 minutes in
        assert_eq!(breaks(samples(&mut keeper, 4000, 3100, &STUDY)), [7000]);
        // four minutes asleep in the middle are no work: the break comes four minutes later
        let mut keeper = on_keeper();
        assert!(breaks(samples(&mut keeper, 305, 695, &STUDY)).is_empty());
        assert_eq!(breaks(samples(&mut keeper, 1240, 3000, &STUDY)), [3240]);
        for minutes in [0, -5] {
            assert!(breaks(samples(&mut Keeper::default(), 0, 7200, &Sample { break_after_min: minutes, ..STUDY })).is_empty(), "{minutes}");
        }
        // shorter than the time it takes to turn on: said as it turns on
        assert_eq!(breaks(samples(&mut Keeper::default(), 0, 600, &Sample { break_after_min: 1, ..STUDY })), [300]);
    }
}
