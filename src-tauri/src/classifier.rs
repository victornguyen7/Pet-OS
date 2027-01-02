//! The author's own classifier (B-2): plain weights from training/export_json.py, read once at the start. It sees
//! a page's site, its title and the names of what was open before, and never the database. Without a model file,
//! or with a broken one, the app runs on its rules alone.

use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;
use serde::Deserialize;

use crate::rules::labels::Mode;

/// The format of model.json this app knows (VERSION in training/export_json.py).
const VERSION: i64 = 1;
/// The author's file is under 3 MB.
const MAX_BYTES: u64 = 30_000_000;

/// Word, letters or earlier word -> its idf, then a weight for each mode.
type Terms = HashMap<String, [f64; 5]>;

#[derive(Deserialize)]
pub(crate) struct Model {
    made: chrono::NaiveDate,
    /// How sure it must be to be believed.
    pub(crate) cutoff: f64,
    modes: [Mode; 4], // the order of the weights
    bias: [f64; 4],
    domains: HashMap<String, [f64; 4]>,
    words: Terms,
    letters: Terms,
    near: Terms,
    sites: Sites,
}

/// The author's own sites, which are private and so never in the code. They act as the lists in rules/labels.rs do.
#[derive(Deserialize)]
struct Sites {
    mixed: Vec<String>,
    life: Vec<String>,
    study: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Own {
    Mixed,
    Is(Mode),
}

static MODEL: OnceLock<Result<Model, &'static str>> = OnceLock::new();

/// Reads model.json in the data folder. Called once, before any page can arrive.
pub(crate) fn start(dir: &Path) {
    let _ = MODEL.set(load(&dir.join("model.json")));
}

pub(crate) fn model() -> Option<&'static Model> {
    MODEL.get()?.as_ref().ok()
}

/// For Settings: whether a model is in use, in words.
#[tauri::command]
pub(crate) fn model_status() -> String {
    match MODEL.get() {
        Some(Ok(model)) => format!(
            "In use: your classifier from {}. It answers only when it is at least {:.0}% sure.",
            model.made.format("%B %-d, %Y"),
            model.cutoff * 100.0
        ),
        Some(Err(why)) => format!("Not in use: {why} The rules decide, and the rest is unknown."),
        None => "Not in use.".into(),
    }
}

/// The error is for the user. It never quotes the file, which holds words from page titles.
fn load(path: &Path) -> Result<Model, &'static str> {
    const DAMAGED: &str = "the model file is damaged.";
    let failed = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::NotFound => "there is no model file.",
        _ => "the model file could not be opened.",
    };
    // looked at first: opening a pipe would wait for ever
    if !std::fs::metadata(path).map_err(failed)?.is_file() {
        return Err("model.json is not a file.");
    }
    let file = std::fs::File::open(path).map_err(failed)?;
    let mut text = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut text).map_err(|_| "the model file could not be read.")?;
    if text.len() as u64 > MAX_BYTES {
        return Err("the model file is too big.");
    }
    #[derive(Deserialize)]
    struct Version {
        version: i64,
    }
    // first, because a file of another version may look different in every other way
    if serde_json::from_slice::<Version>(&text).map_err(|_| DAMAGED)?.version != VERSION {
        return Err("the model file is from another version of Pet Agent.");
    }
    let model: Model = serde_json::from_slice(&text).map_err(|_| DAMAGED)?;
    let each_once = [Mode::Study, Mode::Work, Mode::Relax, Mode::Life].iter().all(|mode| model.modes.contains(mode));
    if each_once && (0.0..=1.0).contains(&model.cutoff) { Ok(model) } else { Err(DAMAGED) }
}

// ---- The features, character for character as scikit-learn makes them in training/train.py ----

/// Words of two or more letters, digits or "_": its `\b\w\w+\b`. The plain `\w` of this crate also has accents
/// that stand alone, which Python's has not.
fn words(text: &str) -> Vec<&str> {
    static WORD: OnceLock<Regex> = OnceLock::new();
    WORD.get_or_init(|| Regex::new(r"[\p{L}\p{N}_]{2,}").expect("a fixed pattern")).find_iter(text).map(|m| m.as_str()).collect()
}

/// Python's white space has four control characters more than Rust's.
pub(crate) fn space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// Runs of 3 to 5 characters inside each word, with a space on both sides of it ("char_wb").
fn letters(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for word in text.split(space).filter(|w| !w.is_empty()) {
        let padded: Vec<char> = [' '].into_iter().chain(word.chars()).chain([' ']).collect();
        for size in 3..=5 {
            out.extend(padded.windows(size).map(|run| run.iter().collect::<String>()));
        }
    }
    out
}

/// Adds the weights of the terms the model knows: each counts as (1 + ln of how often) x idf, and the list of them
/// has length 1.
fn add(totals: &mut [f64; 4], terms: &Terms, found: impl IntoIterator<Item = String>) {
    let mut counts: BTreeMap<String, f64> = BTreeMap::new();
    for term in found.into_iter().filter(|term| terms.contains_key(term)) {
        *counts.entry(term).or_default() += 1.0;
    }
    let values: Vec<(f64, &[f64; 5])> = counts.iter().map(|(term, count)| ((1.0 + count.ln()) * terms[term][0], &terms[term])).collect();
    let length = values.iter().map(|(value, _)| value * value).sum::<f64>().sqrt();
    for (value, weights) in values {
        for (total, weight) in totals.iter_mut().zip(&weights[1..]) {
            *total += value / length * weight;
        }
    }
}

impl Model {
    /// How likely each mode is, in the order of `modes`.
    fn odds(&self, domain: &str, title: &str, near: &str) -> [f64; 4] {
        let mut totals = self.bias;
        for (total, weight) in totals.iter_mut().zip(self.domains.get(domain).into_iter().flatten()) {
            *total += weight;
        }
        let (title, near) = (title.to_lowercase(), near.to_lowercase());
        let single = words(&title);
        let pairs = single.windows(2).map(|pair| pair.join(" "));
        add(&mut totals, &self.words, single.iter().map(|w| w.to_string()).chain(pairs));
        add(&mut totals, &self.letters, letters(&title));
        add(&mut totals, &self.near, words(&near).into_iter().map(Into::into));
        let most = totals.iter().copied().fold(f64::MIN, f64::max);
        let powers = totals.map(|total| (total - most).exp());
        let sum: f64 = powers.iter().sum();
        powers.map(|power| power / sum)
    }

    /// The most likely mode of a page, and how sure that is, from 0 to 1. `near`: near_titles in modes.rs.
    pub(crate) fn guess(&self, domain: &str, title: &str, near: &str) -> (Mode, f64) {
        let odds = self.odds(domain, title, near);
        let best = (0..4).max_by(|a, b| odds[*a].total_cmp(&odds[*b])).unwrap_or(0);
        (self.modes[best], odds[best])
    }

    /// What the author's own lists say about a site; the longest name wins, as in rules/labels.rs.
    pub(crate) fn own(&self, domain: &str) -> Option<Own> {
        let domain = domain.to_lowercase();
        let mut rest = Some(domain.as_str());
        while let Some(site) = rest {
            let on = |list: &[String]| list.iter().any(|own| own.eq_ignore_ascii_case(site));
            if on(&self.sites.mixed) {
                return Some(Own::Mixed);
            }
            if on(&self.sites.life) {
                return Some(Own::Is(Mode::Life));
            }
            if on(&self.sites.study) {
                return Some(Own::Is(Mode::Study));
            }
            rest = site.split_once('.').map(|(_, parent)| parent);
        }
        None
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::{json, Value};

    /// A made-up model: "lecture" means study, "sale" relax, "invoice" life, "standup" work; "maybe" nothing much.
    pub(crate) fn made_up() -> Value {
        json!({
            "version": 1, "made": "2026-12-01", "cutoff": 0.6, "modes": ["life", "relax", "study", "work"],
            "bias": [0.0, 0.0, 0.0, 0.1],
            "domains": { "github.com": [0.0, 0.0, 0.0, 0.3] },
            "words": {
                "lecture": [1.0, 0.0, 0.0, 5.0, 0.0], "sale": [1.0, 0.0, 5.0, 0.0, 0.0], "invoice": [1.0, 5.0, 0.0, 0.0, 0.0],
                "standup": [1.0, 0.0, 0.0, 0.0, 5.0], "standup notes": [2.0, 0.0, 0.0, 0.0, 1.0],
            },
            "letters": { " ab": [1.5, 0.0, 1.0, 0.0, 0.0], "abc ": [1.0, 0.0, 0.0, 2.0, 0.0] },
            "near": { "syllabus": [1.0, 0.0, 0.0, 4.0, 0.0] },
            "sites": { "mixed": ["lab.example.edu"], "life": ["dorm.example.edu"], "study": ["course.example.org"] },
        })
    }
    pub(crate) fn model() -> Model {
        serde_json::from_value(made_up()).unwrap()
    }

    #[test]
    fn features_as_scikit_learn_makes_them() {
        assert_eq!(words("it's c++ & café_2 x² ٣٤ 機械学習 の"), ["it", "café_2", "x²", "٣٤", "機械学習"]);
        assert_eq!(words("e\u{301}a"), Vec::<&str>::new()); // an accent that stands alone ends a word in Python
        assert_eq!(letters("ab\u{1c}c"), [" ab", "ab ", " ab ", " c "]);
        assert_eq!(letters(" \t"), Vec::<String>::new());
    }

    #[test]
    fn a_score_by_hand() {
        let model = model();
        // nothing known: the bias alone
        let odds = model.odds("example.com", "", "");
        assert!((odds[3] - 0.1f64.exp() / (3.0 + 0.1f64.exp())).abs() < 1e-12);
        // "standup" twice and "standup notes" once: 1 + ln 2 and 2, made to length 1, then the weights
        let (a, b) = (1.0 + 2f64.ln(), 2.0);
        let length = (a * a + b * b).sqrt();
        let work = (0.1 + 0.3 + (5.0 * a + b) / length).exp();
        assert!((model.odds("github.com", "STANDUP notes: Standup", "")[3] - work / (3.0 + work)).abs() < 1e-12);
        assert_eq!(model.guess("example.com", "Lecture 3", "").0, Mode::Study);
        // what was open before counts too, and the title decides against it
        assert_eq!(model.guess("example.com", "", "Syllabus (school.example)").0, Mode::Study);
        assert!(model.guess("example.com", "maybe", "").1 < model.cutoff);
    }

    #[test]
    fn own_sites_cover_their_subdomains() {
        let model = model();
        let own = ["lab.example.edu", "www.DORM.example.edu", "a.course.example.org", "example.edu", "xlab.example.edu"].map(|site| model.own(site));
        assert_eq!(own, [Some(Own::Mixed), Some(Own::Is(Mode::Life)), Some(Own::Is(Mode::Study)), None, None]);
    }

    #[test]
    fn a_file_that_cannot_be_used_is_named_and_left_alone() {
        let path = std::env::temp_dir().join(format!("pet-agent-model-test-{}.json", std::process::id()));
        let why = |text: &str| {
            std::fs::write(&path, text).unwrap();
            load(&path).err()
        };
        assert_eq!(why(&made_up().to_string()), None);
        let with = |key: &str, value: Value| {
            let mut file = made_up();
            file[key] = value;
            file.to_string()
        };
        for damaged in [
            "", "[]", "{", "not json secretword", &made_up().to_string()[..300],
            &with("modes", json!(["life", "life", "study", "work"])), &with("modes", json!(["life", "private", "study", "work"])),
            &with("bias", json!([1, 2, 3])), &with("words", json!({ "secretword": [1, 2] })), &with("cutoff", json!(7)), &with("made", json!("secretword")),
        ] {
            assert_eq!(why(damaged), Some("the model file is damaged."));
        }
        // another version, whatever else is in it
        assert_eq!(why(r#"{ "version": 2, "layers": [] }"#), Some("the model file is from another version of Pet Agent."));
        std::fs::File::create(&path).unwrap().set_len(MAX_BYTES + 1).unwrap();
        assert_eq!(load(&path).err(), Some("the model file is too big."));
        std::fs::remove_file(&path).unwrap();
        assert_eq!(load(&path).err(), Some("there is no model file."));
        // a pipe, which nobody writes to, and a folder; a link to a file is fine
        assert!(std::process::Command::new("mkfifo").arg(&path).status().unwrap().success());
        assert_eq!(load(&path).err(), Some("model.json is not a file."));
        std::fs::remove_file(&path).unwrap();
        assert_eq!(load(&std::env::temp_dir()).err(), Some("model.json is not a file."));
        let real = path.with_extension("real");
        std::fs::write(&real, made_up().to_string()).unwrap();
        std::os::unix::fs::symlink(&real, &path).unwrap();
        assert_eq!(load(&path).err(), None);
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_file(&real).unwrap();
    }

    /// Counts only: the files hold the author's page titles.
    #[test]
    #[ignore = "needs the author's private data/model.json and data/model-check.json (training/export_json.py)"]
    fn same_answers_as_python() {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../data");
        let model = load(&data.join("model.json")).unwrap();
        #[derive(Deserialize)]
        struct Check {
            modes: [Mode; 4],
            pages: BTreeMap<String, Vec<(String, String, String, [f64; 4])>>,
        }
        let check: Check = serde_json::from_slice(&std::fs::read(data.join("model-check.json")).unwrap()).unwrap();
        assert!(check.modes == model.modes);
        let mut wrong = 0;
        for (group, pages) in &check.pages {
            let (start, mut gap, mut answers, mut same) = (std::time::Instant::now(), 0f64, 0, 0);
            for (domain, title, near, expected) in pages {
                let odds = model.odds(domain, title, near);
                gap = odds.iter().zip(expected).map(|(a, b)| (a - b).abs()).fold(gap, f64::max);
                let (mode, sure) = model.guess(domain, title, near);
                let best = (0..4).max_by(|a, b| expected[*a].total_cmp(&expected[*b])).unwrap();
                let answer = (expected[best] >= model.cutoff).then_some(check.modes[best]);
                answers += answer.is_some() as usize;
                same += ((sure >= model.cutoff).then_some(mode) == answer) as usize;
            }
            let each = start.elapsed().as_secs_f64() * 1000.0 / 2.0 / pages.len() as f64;
            println!("{group}: {} pages, largest gap {gap:.1e}, same answer {same}, sure enough {answers}, {each:.3} ms each", pages.len());
            wrong += (gap >= 1e-4) as usize + pages.len() - same;
        }
        assert_eq!(wrong, 0);
    }
}
