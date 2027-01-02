//! What the pet looks like, what it says, and whether it is in the notch or in the middle of the screen.
//! The windows only draw the answer (src/pet/main.ts).

use serde::Serialize;

use super::cards::{drift_card, Card, Kind, Next, OPEN_SECS};
use super::drift::{DriftState, Watch};
use super::labels::Mode;

/// How long "welcome back" and the words about looking away stay, until the next look after it (monitor.rs).
const NOTE_SECS: i64 = 5;
/// "Take a break?" goes by itself: left up, it would be there for as long as the user kept working.
const BREAK_SECS: i64 = 60;
/// Ladder step 2: after this much drift the small card opens.
const CARD_AFTER: i64 = 120;
/// Ladder step 3: after this much drift the pet is in the middle, for a minute.
const MIDDLE_AFTER: i64 = 300;
const MIDDLE_SECS: i64 = 60;
/// "Back to ..." is taken at its word for so long.
const BACK_SECS: i64 = 120;
/// A card stays open under the pointer: until after the next look, 5 seconds later.
const HOLD_SECS: i64 = 6;

#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Pose {
    #[default]
    Idle, // eyes shut; only Watching, Nudging and Happy have them open
    Watching,
    Relaxing,
    Nudging,
    Happy,
}

/// The "pet" event (`Look` in src/pet/main.ts).
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub(crate) struct Look {
    pose: Pose,
    headphones: bool,                // over any pose
    glance: bool,                    // ladder step 1
    pub(crate) middle: bool,         // in the middle of the screen with its card, not in the notch
    urgent: bool,                    // the warm light: a drift, something is due, or a card waits
    pub(crate) text: String,         // words without buttons; empty: none
    pub(crate) card: Option<Card>,   // the open card; never with `text`
    waiting: usize,                  // how many more cards there are
    on_break: bool,                  // for the app window; the pet only keeps quiet
}

/// What the pet has been told.
#[derive(Default)]
pub(crate) struct Pet {
    front: Option<(i64, Watch, bool)>, // the last sample: when, the keeper's answer, and whether sound was on
    welcome_until: i64,
    away_note: (i64, &'static str), // until when, and the words
    break_note: (i64, String),
    drift_until: i64, // until when the small drift card is open in the notch
    hushed: i64,      // "Back to ...": quiet until the drift is this long, then the pet speaks again
    pub(crate) break_until: i64, // "I'm on a break": until the keeper is on again, or the end of the day
    pub(crate) next: Option<Next>, // the task to go back to
    pub(crate) open: Option<(Card, i64)>, // the stored card that is open, and until when
    pub(crate) waiting: usize,     // stored cards without an answer, with the open one
}

impl Pet {
    /// Each sample of the front app, already judged by the keeper.
    pub(crate) fn sampled(&mut self, now: i64, watch: Watch, sound: bool) {
        let Watch { drift: before, on: was_on, .. } = self.front.take().map_or(Watch::default(), |(_, watch, _)| watch);
        let drift = &watch.drift;
        if watch.on && !was_on {
            self.break_until = 0; // back in Study or Work
        }
        if drift.returned {
            self.welcome_until = now + NOTE_SECS; // coming back is always rewarded
        }
        if drift.seconds == 0 {
            self.hushed = 0; // not while the ladder only stands still
        }
        // ladder step 2, when "Back to ..." did not help, and once more when the pet is back from the middle
        let passed = |secs: i64| before.seconds < secs && drift.seconds >= secs;
        if passed(CARD_AFTER) || passed(self.hushed) || passed(self.middle().end) {
            self.drift_until = now + OPEN_SECS;
        }
        self.front = Some((now, watch, sound));
    }

    pub(crate) fn suggest_break(&mut self, now: i64, after_min: i64) {
        self.break_note = (now + BREAK_SECS, format!("You've been at it for {after_min} minutes. Take a break?"));
    }

    /// The user told the pet to look away, or back.
    pub(crate) fn told_to_look(&mut self, now: i64, away: bool) {
        let words = if away { "Looking away for 15 minutes. Same keys to bring me back." } else { "I'm watching again." };
        self.away_note = (now + NOTE_SECS, words);
    }

    /// The pointer is over the notch: an open card does not go from under it.
    pub(crate) fn hold(&mut self, now: i64) {
        for until in [Some(&mut self.drift_until), self.open.as_mut().map(|(_, until)| until)].into_iter().flatten() {
            if now < *until {
                *until = (*until).max(now + HOLD_SECS);
            }
        }
    }

    pub(crate) fn on_break(&self, now: i64) -> bool {
        now < self.break_until
    }

    /// The drift during which the pet is in the middle: ladder step 3, or later if "Back to ..." held it back.
    fn middle(&self) -> std::ops::Range<i64> {
        let start = self.hushed.max(MIDDLE_AFTER);
        start..start + MIDDLE_SECS
    }

    /// The drift the pet has something to say about, from ladder step 2 on.
    fn nudge(&self, now: i64, away: bool) -> Option<&DriftState> {
        let (_, watch, _) = self.front.as_ref()?;
        let drift = &watch.drift;
        (watch.on && !away && drift.step >= 2 && drift.seconds >= self.hushed && !self.on_break(now)).then_some(drift)
    }

    /// The card about the drift, open or not.
    pub(crate) fn drift_card(&self, now: i64, away: bool, voice: &str) -> Option<Card> {
        let drift = self.nudge(now, away)?;
        Some(drift_card(voice, drift.seconds / 60, drift.what.as_deref().unwrap_or_default(), self.next.as_ref()))
    }

    /// A click on the notch: opens the drift card again, if there is one. "Take a break?" makes room for any card.
    pub(crate) fn clicked(&mut self, now: i64, away: bool) -> bool {
        self.break_note.0 = 0;
        let there = self.nudge(now, away).is_some();
        if there {
            self.drift_until = now + OPEN_SECS;
        }
        there
    }

    /// A button on the drift card. False if there is no such card or button (any more).
    /// `midnight`: the end of the day, when a break ends at the latest.
    pub(crate) fn answer_drift(&mut self, now: i64, away: bool, answer: &str, midnight: i64) -> bool {
        let (Some(card), Some(drift)) = (self.drift_card(now, away, ""), self.nudge(now, away)) else { return false };
        if !card.has(answer) {
            return false;
        }
        if answer == "break" {
            self.break_until = midnight;
        } else {
            self.hushed = drift.seconds + BACK_SECS;
        }
        true
    }

    /// The pet at `now`, while it looks `away` or not, in the user's chosen `voice`.
    pub(crate) fn look(&self, now: i64, away: bool, voice: &str) -> Look {
        let nothing = (now, Watch::default(), false);
        let (at, watch, sound) = self.front.as_ref().unwrap_or(&nothing);
        let (on, drift) = (watch.on && !away && !self.on_break(now), &watch.drift);
        let (welcome, nudging) = (now < self.welcome_until, self.nudge(now, away).is_some());
        // counted on past the last sample: the samples stop while Pet Agent's own window is in front
        let mut middle = nudging && drift.step >= 3 && self.middle().contains(&(drift.seconds + now - at));
        let (mut text, mut card) = (String::new(), None);
        if now < self.away_note.0 {
            text = self.away_note.1.into();
        } else if welcome {
            text = welcome_line(voice).into();
        } else if nudging && (middle || now < self.drift_until) {
            card = self.drift_card(now, away, voice);
        } else if now < self.break_note.0 {
            text = self.break_note.1.clone();
        } else {
            card = self.open.as_ref().filter(|(_, until)| now < *until).map(|(card, _)| card.clone());
        }
        middle &= card.is_some();
        let pose = match watch.mode {
            _ if welcome => Pose::Happy,
            _ if nudging => Pose::Nudging,
            Some(Mode::Relax) if !on && !away => Pose::Relaxing,
            // P-2: shut again while something Private is in front
            mode if on && mode != Some(Mode::Private) => Pose::Watching,
            _ => Pose::Idle,
        };
        let waiting = (self.waiting + nudging as usize).saturating_sub(card.is_some() as usize);
        let urgent = match &card {
            Some(card) => matches!(card.kind, Kind::Drift | Kind::Due | Kind::Tasks),
            None => pose == Pose::Nudging || (text.is_empty() && waiting > 0),
        };
        let glance = on && drift.step == 1;
        Look { pose, headphones: *sound && !away, glance, middle, urgent, text, card, waiting, on_break: self.on_break(now) }
    }
}

// The pet's voice (Settings, "Focus keeper"), also in drift_card. Every line is about the time and what it went to;
// none says anything about the user.

fn welcome_line(voice: &str) -> &'static str {
    match voice {
        "sassy" => "Look who's back. Let's go.",
        "roast" => "Finally. Back to it.",
        _ => "Welcome back!",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::{drift::Keeper, labels::{Rules, Thing}};

    fn page(domain: &str) -> Thing {
        Thing { domain: Some(domain.into()), ..Default::default() }
    }

    /// The real keeper and the pet, with a sample every 5 s of `site` at each time in `times`.
    fn run(pet: &mut Pet, keeper: &mut Keeper, site: &str, times: std::ops::RangeInclusive<i64>) -> Look {
        for now in times.clone().step_by(5) {
            let mut watch = keeper.watch(now, &page(site), None, None, &Rules::new(), 50, pet.on_break(now));
            watch.rename("Reddit".into());
            pet.sampled(now, watch, false);
        }
        pet.look(*times.end(), false, "gentle")
    }

    /// A pet whose keeper turned on at 300; Reddit is in front from 305, so the drift is `now - 305` long.
    fn working() -> (Pet, Keeper) {
        let (mut pet, mut keeper) = Default::default();
        assert_eq!(run(&mut pet, &mut keeper, "leetcode.com", 0..=295).pose, Pose::Idle);
        assert_eq!(run(&mut pet, &mut keeper, "leetcode.com", 300..=300).pose, Pose::Watching);
        (pet, keeper)
    }

    /// The open card's title, "" without one.
    fn title(look: &Look) -> &str {
        look.card.as_ref().map_or("", |card| &card.title)
    }

    #[test]
    fn the_ladder_from_the_notch_to_the_middle_and_home() {
        let (mut pet, mut keeper) = working();
        let mut until = |now: i64| run(&mut pet, &mut keeper, "www.reddit.com", (now - 5)..=now);
        let mut looks = std::collections::BTreeMap::new();
        for now in (310..=680).step_by(5) {
            looks.insert(now - 305, until(now));
        }
        assert_eq!([25, 35, 115].map(|s| (looks[&s].glance, looks[&s].pose)), [(false, Pose::Watching), (true, Pose::Watching), (true, Pose::Watching)]);
        // the small card opens at two minutes, and shrinks to a count after 15 seconds
        assert_eq!([115, 120, 130, 135].map(|s| (title(&looks[&s]), looks[&s].waiting)), [("", 0), ("2 minutes on Reddit", 0), ("2 minutes on Reddit", 0), ("", 1)]);
        assert!([120, 130, 135, 250].iter().all(|s| looks[s].pose == Pose::Nudging && looks[s].urgent));
        // five minutes in, for one minute, with its card all the time
        assert_eq!([295, 300, 355, 360].map(|s| looks[&s].middle), [false, true, true, false]);
        assert_eq!([300, 355].map(|s| (title(&looks[&s]), looks[&s].waiting)), [("5 minutes on Reddit", 0); 2]);
        // then from the notch again
        assert_eq!([360, 370, 375].map(|s| title(&looks[&s])), ["6 minutes on Reddit", "6 minutes on Reddit", ""]);
    }

    #[test]
    fn it_goes_home_when_the_user_is_back() {
        let (mut pet, mut keeper) = working();
        assert!(run(&mut pet, &mut keeper, "www.reddit.com", 305..=605).middle);
        let back = run(&mut pet, &mut keeper, "leetcode.com", 610..=610);
        assert_eq!((back.middle, back.pose, back.text.as_str(), back.urgent, back.card, back.waiting), (false, Pose::Happy, "Welcome back!", false, None, 0));
        assert_eq!(pet.look(610 + NOTE_SECS, false, "gentle"), Look { pose: Pose::Watching, ..Default::default() });
    }

    #[test]
    fn it_never_stays_in_the_middle_without_samples() {
        let (mut pet, mut keeper) = working();
        assert!(run(&mut pet, &mut keeper, "www.reddit.com", 305..=605).middle);
        assert!(pet.look(664, false, "gentle").middle && !pet.look(665, false, "gentle").middle);
        // told to look away: home at once, eyes shut
        let away = pet.look(606, true, "gentle");
        assert_eq!((away.middle, away.pose, away.text.as_str(), away.card), (false, Pose::Idle, "", None));
    }

    const MIDNIGHT: i64 = 80_000;

    #[test]
    fn a_break_is_quiet_until_the_user_is_back() {
        let (mut pet, mut keeper) = working();
        run(&mut pet, &mut keeper, "www.reddit.com", 305..=425);
        // only a button that is there, and only once
        assert!(!pet.answer_drift(425, false, "back:1", MIDNIGHT) && !pet.answer_drift(425, true, "break", MIDNIGHT));
        assert!(pet.answer_drift(425, false, "break", MIDNIGHT) && !pet.answer_drift(425, false, "break", MIDNIGHT));
        // at once, and an hour later: eyes shut, and not a word
        let quiet = Look { pose: Pose::Idle, on_break: true, ..Default::default() };
        assert_eq!(pet.look(425, false, "gentle"), quiet);
        for from in (430..4030).step_by(5) {
            assert_eq!(run(&mut pet, &mut keeper, "www.reddit.com", from..=from), quiet, "{from}");
        }
        // a look at the work is not yet work
        run(&mut pet, &mut keeper, "leetcode.com", 4030..=4320);
        assert!(pet.on_break(4320));
        assert_eq!(run(&mut pet, &mut keeper, "www.reddit.com", 4325..=5000), quiet);
        // nobody there for a while: counted from nothing
        run(&mut pet, &mut keeper, "leetcode.com", 6000..=6295);
        assert!(pet.on_break(6295));
        // five minutes of it are, by the keeper's own rule: no "welcome back", and the ladder is there again
        let back = run(&mut pet, &mut keeper, "leetcode.com", 6300..=6300);
        assert_eq!((pet.on_break(6300), back), (false, Look { pose: Pose::Watching, ..Default::default() }));
        assert_eq!(title(&run(&mut pet, &mut keeper, "www.reddit.com", 6305..=6425)), "2 minutes on Reddit");
    }

    #[test]
    fn a_break_ends_with_the_day_and_survives_a_sample_on_its_way() {
        let (mut pet, mut keeper) = working();
        run(&mut pet, &mut keeper, "www.reddit.com", 305..=425);
        // judged just before the click, told just after it: the keeper was on already, so nobody came back
        let late = keeper.watch(430, &page("www.reddit.com"), None, None, &Rules::new(), 50, false);
        assert!(pet.answer_drift(428, false, "break", MIDNIGHT));
        pet.sampled(430, late, false);
        assert!(pet.on_break(430) && pet.on_break(MIDNIGHT - 1) && !pet.on_break(MIDNIGHT));
        // after a restart the keeper starts from off, and ends it in the same way
        let (mut pet, mut keeper) = (Pet { break_until: MIDNIGHT, ..Default::default() }, Keeper::default());
        run(&mut pet, &mut keeper, "leetcode.com", 0..=295);
        assert!(pet.on_break(295));
        run(&mut pet, &mut keeper, "leetcode.com", 300..=300);
        assert!(!pet.on_break(300));
    }

    #[test]
    fn back_to_the_task_holds_for_two_minutes_each_time() {
        let (mut pet, mut keeper) = working();
        pet.next = crate::rules::cards::tests::next();
        // the look after this many seconds of drift
        let mut until = |pet: &mut Pet, from: i64, to: i64| {
            let looks: Vec<(i64, Look)> = (from..=to).step_by(5).map(|s| (s, run(pet, &mut keeper, "www.reddit.com", 305 + s..=305 + s))).collect();
            std::collections::BTreeMap::from_iter(looks)
        };
        let quiet = |looks: &std::collections::BTreeMap<i64, Look>| looks.values().all(|l| *l == Look { pose: Pose::Watching, ..Default::default() });
        until(&mut pet, 0, 125);
        assert!(!pet.answer_drift(430, false, "back:2", MIDNIGHT) && pet.answer_drift(430, false, "back:1", MIDNIGHT));
        assert!(!pet.clicked(430, false));
        // two minutes later it is the small card, for its 15 seconds, and at five minutes the middle
        assert!(quiet(&until(&mut pet, 130, 240)));
        let looks = until(&mut pet, 245, 305);
        assert_eq!([245, 255, 260, 295, 300].map(|s| (title(&looks[&s]), looks[&s].middle)),
            [("4 minutes on Reddit", false), ("4 minutes on Reddit", false), ("", false), ("", false), ("5 minutes on Reddit", true)]);
        // answered there, and there again: each time it is back in the middle after two minutes, for a minute
        for at in [305, 425, 545] {
            assert!(pet.answer_drift(305 + at, false, "back:1", MIDNIGHT), "{at}");
            assert!(quiet(&until(&mut pet, at + 5, at + 115)));
            assert!(until(&mut pet, at + 120, at + 120)[&(at + 120)].middle);
        }
        let looks = until(&mut pet, 670, 740);
        assert_eq!([720, 725, 735, 740].map(|s| (looks[&s].middle, looks[&s].card.is_some())), [(true, true), (false, true), (false, true), (false, false)]);
        // after fifteen minutes the keeper lets go, answered or not
        assert!(pet.answer_drift(1045, false, "back:1", MIDNIGHT));
        assert_eq!(until(&mut pet, 745, 900)[&900].pose, Pose::Idle);
    }

    #[test]
    fn back_to_the_task_just_before_the_middle_and_a_new_drift() {
        let (mut pet, mut keeper) = working();
        pet.next = crate::rules::cards::tests::next();
        run(&mut pet, &mut keeper, "www.reddit.com", 305..=555); // 250 s of drift
        assert!(pet.answer_drift(555, false, "back:1", MIDNIGHT));
        // two whole minutes, past the five: then the middle
        assert_eq!(run(&mut pet, &mut keeper, "www.reddit.com", 560..=670).card, None);
        assert!(run(&mut pet, &mut keeper, "www.reddit.com", 675..=675).middle);
        // back for a moment: the next drift has the plain ladder
        assert!(pet.answer_drift(675, false, "back:1", MIDNIGHT));
        run(&mut pet, &mut keeper, "leetcode.com", 680..=680);
        assert_eq!(title(&run(&mut pet, &mut keeper, "www.reddit.com", 685..=805)), "2 minutes on Reddit");
        assert!(run(&mut pet, &mut keeper, "www.reddit.com", 810..=985).middle);
    }

    #[test]
    fn a_page_that_may_be_relax_is_quiet_and_the_ladder_goes_on_after_it() {
        use crate::rules::labels::Guess;
        for (told, from) in [(false, 125), (true, 125), (false, 310)] {
            let (mut pet, mut keeper) = working();
            pet.next = crate::rules::cards::tests::next();
            assert_eq!(run(&mut pet, &mut keeper, "www.reddit.com", 305..=305 + from).pose, Pose::Nudging);
            assert!(!told || pet.answer_drift(305 + from, false, "back:1", MIDNIGHT));
            let maybe = Thing { guess: Some(Guess::MaybeRelax), ..page("docs.google.com") };
            for now in (310 + from..=365 + from).step_by(5) {
                pet.sampled(now, keeper.watch(now, &maybe, None, None, &Rules::new(), 50, false), false);
                let look = pet.look(now, false, "gentle");
                assert_eq!(look, Look { pose: Pose::Watching, ..Default::default() }, "{now}"); // nobody is welcomed back
            }
            // a minute later than without it, and no card twice: "Back to ..." holds too
            let mut at = |drift: i64| run(&mut pet, &mut keeper, "www.reddit.com", drift + 365..=drift + 365);
            let looks: std::collections::BTreeMap<i64, Look> = (from + 5..=365).step_by(5).map(|s| (s, at(s))).collect();
            let opened: Vec<i64> = looks.iter().filter(|(s, l)| l.card.is_some() && looks.get(&(*s - 5)).is_none_or(|l| l.card.is_none())).map(|(s, _)| *s).collect();
            assert_eq!(opened, match (told, from) { (true, _) => vec![245, 300], (_, 125) => vec![300], _ => vec![315] });
        }
    }

    #[test]
    fn a_click_ends_the_break_suggestion() {
        let card = crate::rules::cards::page_card(3, "com.apple.preview", "Preview", false);
        let mut pet = Pet { waiting: 1, ..Default::default() };
        pet.suggest_break(100, 50);
        assert!(!pet.clicked(110, false)); // no drift, so the stored card is next
        pet.open = Some((card, 125));
        assert_eq!((pet.look(110, false, "").text.as_str(), title(&pet.look(110, false, ""))), ("", "Preview"));
    }

    #[test]
    fn what_comes_first() {
        let card = crate::rules::cards::page_card(3, "com.apple.preview", "Preview", false);
        let mut pet = Pet { open: Some((card, 200)), waiting: 2, ..Default::default() };
        let shown = |pet: &Pet, now| {
            let look = pet.look(now, false, "gentle");
            (look.text.clone(), title(&look).to_string(), look.waiting, look.urgent)
        };
        // a question is no alarm; waiting in the notch, it has the warm light
        assert_eq!(shown(&pet, 185), ("".into(), "Preview".into(), 1, false));
        assert_eq!(shown(&pet, 200), ("".into(), "".into(), 2, true));
        pet.suggest_break(100, 50);
        assert_eq!(shown(&pet, 159), ("You've been at it for 50 minutes. Take a break?".into(), "".into(), 2, false));
        assert_eq!(shown(&pet, 160).1, "Preview");
        pet.told_to_look(160, true);
        assert!(shown(&pet, 164).0.starts_with("Looking away") && shown(&pet, 165).1 == "Preview");
        // a drift comes before a stored card, which waits
        let drift = DriftState { step: 2, seconds: 120, what: Some("X".into()), returned: false };
        pet.sampled(170, Watch { on: true, drift, ..Default::default() }, false);
        assert_eq!(shown(&pet, 170), ("".into(), "2 minutes on X".into(), 2, true));
    }

    #[test]
    fn a_card_stays_under_the_pointer() {
        let card = crate::rules::cards::page_card(3, "com.apple.preview", "Preview", false);
        let mut pet = Pet { open: Some((card, 15)), waiting: 1, ..Default::default() };
        let open = |pet: &Pet, now| pet.look(now, false, "").card.is_some();
        pet.hold(3); // early on it changes nothing
        assert!(open(&pet, 14) && !open(&pet, 15));
        pet.hold(13);
        pet.hold(18);
        assert!(open(&pet, 23) && !open(&pet, 24));
        pet.hold(24); // it does not open one that has shrunk
        assert!(!open(&pet, 24));
    }

    #[test]
    fn eyes_rest_and_headphones() {
        let pose = |on, mode, away| {
            let mut pet = Pet::default();
            pet.sampled(0, Watch { on, mode, ..Default::default() }, true);
            let look = pet.look(0, away, "gentle");
            (look.pose, look.headphones)
        };
        assert_eq!(pose(true, Some(Mode::Study), false), (Pose::Watching, true));
        assert_eq!(pose(true, Some(Mode::Private), false), (Pose::Idle, true));
        assert_eq!(pose(false, Some(Mode::Relax), false), (Pose::Relaxing, true));
        assert_eq!(pose(false, None, false), (Pose::Idle, true));
        assert_eq!(pose(true, Some(Mode::Study), true), (Pose::Idle, false));
    }

    #[test]
    fn the_event_the_windows_read() {
        let look = Look { pose: Pose::Nudging, middle: true, text: "a".into(), card: Some(crate::rules::cards::page_card(3, "com.apple.preview", "Preview", false)), ..Default::default() };
        let buttons = ["Work", "Study", "Relax", "Life"].map(|mode| serde_json::json!({ "answer": mode.to_lowercase(), "text": mode }));
        let card = serde_json::json!({
            "id": 3, "kind": "page", "top": "What is this app for?", "title": "Preview", "sub": "I'll remember your answer for the whole app.",
            "left": "", "late": false, "rows": [], "buttons": buttons, "key": "com.apple.preview", "guess": null,
        });
        let expected = serde_json::json!({
            "pose": "nudging", "headphones": false, "glance": false, "middle": true, "urgent": false, "text": "a", "card": card, "waiting": 0, "on_break": false,
        });
        assert_eq!(serde_json::to_value(look).unwrap(), expected);
    }

    #[test]
    fn every_voice_has_its_own_welcome() {
        assert_eq!(std::collections::BTreeSet::from(["gentle", "sassy", "roast"].map(welcome_line)).len(), 3);
    }
}
