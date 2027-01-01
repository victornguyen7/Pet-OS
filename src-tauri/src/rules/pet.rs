//! What the pet looks like, what it says, and whether it is in the notch or in the middle of the screen.
//! The windows only draw the answer (src/pet/main.ts).

use serde::Serialize;

use super::drift::Watch;
use super::labels::Mode;

/// How long "welcome back" and the words about looking away stay, until the next look after it (monitor.rs).
const NOTE_SECS: i64 = 5;
/// "Take a break?" goes by itself: left up, it would be there for as long as the user kept working.
const BREAK_SECS: i64 = 60;
/// Ladder step 3: after this much drift the pet is in the middle, for a minute.
const MIDDLE: std::ops::Range<i64> = 300..360;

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
    headphones: bool,         // over any pose
    glance: bool,             // ladder step 1
    pub(crate) middle: bool,  // in the middle of the screen, not in the notch
    urgent: bool,             // the warm light: a drift, or something waits for the user
    pub(crate) text: String,  // empty: the pet says nothing
}

/// What the pet has been told.
#[derive(Default)]
pub(crate) struct Pet {
    front: Option<(i64, Watch, bool)>, // the last sample: when, the keeper's answer, and whether sound was on
    welcome_until: i64,
    away_note: (i64, &'static str), // until when, and the words
    break_note: (i64, String),
    /// A task that is due soon, one that may have been handed in, or a question about an app. It stays until
    /// the user clicks the notch or the keeper next turns on.
    pub(crate) waiting: String,
}

impl Pet {
    /// Each sample of the front app, already judged by the keeper.
    pub(crate) fn sampled(&mut self, now: i64, watch: Watch, sound: bool) {
        if watch.on && !self.front.as_ref().is_some_and(|(_, before, _)| before.on) {
            self.waiting.clear(); // back at work: an old line is out of date
        }
        if watch.drift.returned {
            self.welcome_until = now + NOTE_SECS; // coming back is always rewarded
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

    /// The pet at `now`, while it looks `away` or not, in the user's chosen `voice`.
    pub(crate) fn look(&self, now: i64, away: bool, voice: &str) -> Look {
        let nothing = (now, Watch::default(), false);
        let (at, watch, sound) = self.front.as_ref().unwrap_or(&nothing);
        let (on, drift) = (watch.on && !away, &watch.drift);
        let (welcome, nudging) = (now < self.welcome_until, on && drift.step >= 2);
        // counted on past the last sample: the samples stop while Pet Agent's own window is in front
        let middle = nudging && !welcome && drift.step >= 3 && MIDDLE.contains(&(drift.seconds + now - at));
        let text = if now < self.away_note.0 {
            self.away_note.1.into()
        } else if welcome {
            welcome_line(voice).into()
        } else if nudging {
            nudge_line(voice, middle, drift.seconds / 60, drift.what.as_deref().unwrap_or_default())
        } else if now < self.break_note.0 {
            self.break_note.1.clone()
        } else {
            self.waiting.clone()
        };
        let pose = match watch.mode {
            _ if welcome => Pose::Happy,
            _ if nudging => Pose::Nudging,
            Some(Mode::Relax) if !watch.on && !away => Pose::Relaxing,
            // P-2: shut again while something Private is in front
            mode if on && mode != Some(Mode::Private) => Pose::Watching,
            _ => Pose::Idle,
        };
        let urgent = pose == Pose::Nudging || (!text.is_empty() && text == self.waiting);
        Look { pose, headphones: *sound && !away, glance: on && drift.step == 1, middle, urgent, text }
    }
}

// The pet's voice (Settings, "Focus keeper"). Every line is about the time and what it went to; none says
// anything about the user.

fn nudge_line(voice: &str, middle: bool, min: i64, what: &str) -> String {
    match (voice, middle) {
        ("sassy", false) => format!("{what}, {min} min and counting. The work is still waiting."),
        ("sassy", true) => format!("{min} min on {what}, so this is my seat for a minute. The work misses you."),
        ("roast", false) => format!("{min} min of {what}? The work won't finish itself."),
        ("roast", true) => format!("{what} has had {min} min. I'm sitting here for a minute. The work could use a few."),
        (_, false) => format!("{min} min on {what}. Ready to get back to it?"),
        (_, true) => format!("{min} min on {what} now. I'll sit here for a minute. Ready to go back?"),
    }
}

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
            let mut watch = keeper.watch(now, &page(site), None, None, &Rules::new(), 50);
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

    #[test]
    fn the_ladder_from_the_notch_to_the_middle_and_home() {
        let (mut pet, mut keeper) = working();
        let mut until = |now: i64| run(&mut pet, &mut keeper, "www.reddit.com", (now - 5)..=now);
        let mut looks = std::collections::BTreeMap::new();
        for now in (310..=670).step_by(10) {
            looks.insert(now - 305, until(now));
        }
        assert_eq!([25, 35, 115].map(|s| (looks[&s].glance, looks[&s].pose)), [(false, Pose::Watching), (true, Pose::Watching), (true, Pose::Watching)]);
        assert_eq!((looks[&115].text.as_str(), looks[&125].text.as_str()), ("", "2 min on Reddit. Ready to get back to it?"));
        assert_eq!((looks[&125].pose, looks[&125].urgent), (Pose::Nudging, true));
        // five minutes in, for one minute
        assert_eq!([295, 305, 355, 365].map(|s| looks[&s].middle), [false, true, true, false]);
        assert_eq!(looks[&305].text, "5 min on Reddit now. I'll sit here for a minute. Ready to go back?");
        // then it speaks from the notch again
        assert_eq!((looks[&365].pose, looks[&365].text.as_str()), (Pose::Nudging, "6 min on Reddit. Ready to get back to it?"));
    }

    #[test]
    fn it_goes_home_when_the_user_is_back() {
        let (mut pet, mut keeper) = working();
        assert!(run(&mut pet, &mut keeper, "www.reddit.com", 305..=605).middle);
        let back = run(&mut pet, &mut keeper, "leetcode.com", 610..=610);
        assert_eq!((back.middle, back.pose, back.text.as_str(), back.urgent), (false, Pose::Happy, "Welcome back!", false));
        assert_eq!(pet.look(610 + NOTE_SECS, false, "gentle"), Look { pose: Pose::Watching, ..Default::default() });
    }

    #[test]
    fn it_never_stays_in_the_middle_without_samples() {
        let (mut pet, mut keeper) = working();
        assert!(run(&mut pet, &mut keeper, "www.reddit.com", 305..=605).middle);
        assert!(pet.look(664, false, "gentle").middle && !pet.look(665, false, "gentle").middle);
        // told to look away: home at once, eyes shut
        let away = pet.look(606, true, "gentle");
        assert_eq!((away.middle, away.pose, away.text.as_str()), (false, Pose::Idle, ""));
    }

    #[test]
    fn what_is_said_first() {
        let mut pet = Pet { waiting: "due".into(), ..Default::default() };
        let text = |pet: &Pet, now| pet.look(now, false, "gentle").text;
        assert_eq!((text(&pet, 0).as_str(), pet.look(0, false, "").urgent), ("due", true));
        pet.suggest_break(0, 50);
        assert_eq!((text(&pet, 59).as_str(), text(&pet, 60).as_str()), ("You've been at it for 50 minutes. Take a break?", "due"));
        assert!(!pet.look(59, false, "").urgent);
        pet.told_to_look(10, true);
        assert!(text(&pet, 14).starts_with("Looking away") && text(&pet, 15).starts_with("You've"));
        // the keeper turning on drops an old line, but one that comes while it is on stays
        let (on, off) = (Watch { on: true, ..Default::default() }, Watch::default());
        pet.sampled(100, off, false);
        assert_eq!(text(&pet, 100), "due");
        pet.sampled(105, on.clone(), false);
        assert_eq!(text(&pet, 105), "");
        pet.waiting = "new".into();
        pet.sampled(110, on, false);
        assert_eq!(text(&pet, 110), "new");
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
        let look = Look { pose: Pose::Nudging, middle: true, text: "a".into(), ..Default::default() };
        let expected = serde_json::json!({ "pose": "nudging", "headphones": false, "glance": false, "middle": true, "urgent": false, "text": "a" });
        assert_eq!(serde_json::to_value(look).unwrap(), expected);
    }

    #[test]
    fn every_voice_has_its_own_lines() {
        let lines: std::collections::BTreeSet<String> = ["gentle", "sassy", "roast"]
            .iter()
            .flat_map(|v| [nudge_line(v, false, 7, "Steam"), nudge_line(v, true, 7, "Steam"), welcome_line(v).into()])
            .collect();
        assert_eq!(lines.len(), 9);
        assert_eq!(lines.iter().filter(|l| l.contains("Steam") && l.contains("7 min")).count(), 6);
        // in the middle it says how long it stays (MIDDLE)
        assert!(["gentle", "sassy", "roast"].iter().all(|v| nudge_line(v, true, 7, "Steam").contains("for a minute")));
        assert_eq!(nudge_line("", false, 7, "Steam"), nudge_line("gentle", false, 7, "Steam")); // not chosen yet
    }
}
