use std::sync::atomic::Ordering::Relaxed;
use std::sync::Mutex;

use chrono::{DateTime, Local, NaiveDate, Utc};
use rusqlite::{Connection, OptionalExtension};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::browser::{audio_on, idle_secs, nobody_there, paused, save_until};
use crate::db::{lock, setting, Db};
use crate::modes::{modes_day, save_fix, set_rule, site_name, uncounted, CHANGED, KEEPER_ON};
use crate::notch;
use crate::rules::cards::{first, later_secs, next_task, one_page_card, opens, page_card, reasons, task_card, Card, Kind, Waiting, ASK_AGAIN_SECS, DRIFT, OPEN_SECS, PAGES};
use crate::rules::labels::{mixed_site, Mode, ASK_SECS};
use crate::tasks::{open_task, set_done, tasks, Task};
use crate::windows::open_panel;

// ---- Cards (N-3 to N-5): stored here, decided in rules/cards.rs, shown by the pet (rules/pet.rs, notch.rs) ----

/// Held while a card is chosen, brought back or answered, so each of these sees what the one before did.
/// Taken before any other lock, and never on the main thread.
static TURN: Mutex<()> = Mutex::new(());

const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%SZ', ?1, 'unixepoch')";

// ---- The table ----

/// `about` of a card for one page: the id of one of its stretches in activity_span. It never holds the page's name.
/// The day's random page has a prefix of its own, because its answer is a test (L-4).
const SPAN: &str = "span:";
const TEST: &str = "test:"; // as long as SPAN: the queries below cut off 5 letters

/// The stretch a page card is about, and whether it is the day's random page. None: it is about a whole app or site.
fn page_of(about: &str) -> Option<(i64, bool)> {
    let of = |prefix, test| about.strip_prefix(prefix).and_then(|id| id.parse().ok()).map(|id| (id, test));
    of(SPAN, false).or(of(TEST, true))
}

/// Room for one more page label: ?1 is today, ?2 is PAGES.
const ROOM: &str = "(SELECT count(*) FROM card WHERE kind = 'page' AND (closed_at IS NULL OR date(opened_at, 'localtime') = ?1)) < ?2";

/// Each waiting card about one page, with that page.
pub(crate) const ON_PAGES: &str = "(SELECT c.id AS card, c.about LIKE 'test:%' AS test, p.domain AS site, p.title AS name FROM card c JOIN activity_span p ON p.id = CAST(substr(c.about, 6) AS INTEGER)
     WHERE c.closed_at IS NULL AND (c.about LIKE 'span:%' OR c.about LIKE 'test:%'))";

/// Whether a card about this stretch waits: it must go on being about the page it named.
pub(crate) fn asks_about(conn: &Connection, span: i64) -> rusqlite::Result<bool> {
    conn.query_row("SELECT EXISTS (SELECT 1 FROM card WHERE closed_at IS NULL AND about IN ('span:' || ?1, 'test:' || ?1))", [span], |r| r.get(0))
}

/// One random page of yesterday that the classifier was asked about, sure or not: fixes alone only show the mistakes
/// the user notices (L-4). Of yesterday, because then each page had the same chance; chosen once, and the first to
/// take one of the day's three places. Pages open for a moment only are left out, as in training, and so are those the
/// user has labeled: the guess was in view then, so that answer is no test.
fn pick_random_page(conn: &Connection, secs: i64, today: &str) -> rusqlite::Result<()> {
    let day: String = conn.query_row("SELECT date(?1, '-1 day')", [today], |r| r.get(0))?;
    conn.execute(
        &format!(
            "INSERT OR IGNORE INTO card (key, kind, about, show_at)
             SELECT '{TEST}' || ?3, 'page', '{TEST}' || max(id), strftime('%Y-%m-%dT%H:%M:%SZ', ?4, 'unixepoch') FROM activity_span
             WHERE date(started_at, 'localtime') = ?3 AND sure IS NOT NULL AND lower(domain) NOT IN (SELECT key FROM app_rule WHERE mode IS NOT NULL)
               AND (domain, title) NOT IN (SELECT domain, title FROM mode_fix) AND (domain, title) NOT IN (SELECT site, name FROM {ON_PAGES} WHERE test)
               AND '{TEST}' || ?3 NOT IN (SELECT key FROM card) AND {ROOM}
             GROUP BY domain, title HAVING sum(unixepoch(ended_at) - unixepoch(started_at)) > 5 ORDER BY random() LIMIT 1"
        ),
        (today, PAGES as i64, &day, secs),
    )?;
    Ok(())
}

/// One page waits on one card, also when a stretch took the title of a page that waits already: the day's test stays,
/// because it shows no guess, else the older card.
fn one_card_a_page(conn: &Connection, secs: i64) -> rusqlite::Result<()> {
    conn.execute(
        &format!(
            "UPDATE card SET closed_at = {NOW} WHERE id IN (
                 SELECT a.card FROM {ON_PAGES} a JOIN {ON_PAGES} b ON a.site = b.site AND a.name = b.name AND (a.test, -a.card) < (b.test, -b.card))"
        ),
        [secs],
    )?;
    Ok(())
}

/// Asks about pages on mixed sites that the classifier was not sure of and no card waits for, each once, after as
/// long in front as an unknown site needs.
fn ask_about_pages(conn: &Connection, secs: i64, today: &str) -> rusqlite::Result<()> {
    let unsure: Vec<(i64, String)> = conn
        .prepare(&format!(
            "SELECT max(id), domain FROM activity_span a WHERE date(started_at, 'localtime') = ?1 AND sure < least
               AND lower(domain) NOT IN (SELECT key FROM app_rule WHERE mode IS NOT NULL)
               AND NOT EXISTS (SELECT 1 FROM mode_fix f WHERE f.domain = a.domain AND f.title = a.title)
               AND (domain, title) NOT IN (SELECT site, name FROM {ON_PAGES})
             GROUP BY domain, title HAVING sum(unixepoch(ended_at) - unixepoch(started_at)) >= ?2 ORDER BY 1"
        ))?
        .query_map((today, ASK_SECS), |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (span, domain) in unsure {
        if !mixed_site(&domain) && !crate::classifier::model().is_some_and(|m| m.own(&domain).is_some()) {
            continue; // a site without a rule is asked about as a whole
        }
        // the key names the first stretch of this page ever, so it is the same on another day; those from Study Pet, which
        // have numbers below 0 (import.rs), came later
        conn.execute(
            &format!(
                "INSERT OR IGNORE INTO card (key, kind, about, show_at)
                 SELECT '{SPAN}' || min(a.id), 'page', '{SPAN}' || ?3, strftime('%Y-%m-%dT%H:%M:%SZ', ?4, 'unixepoch')
                 FROM activity_span a JOIN activity_span b ON a.domain = b.domain AND a.title = b.title WHERE b.id = ?3 AND a.id >= 0 AND {ROOM}
                 HAVING min(a.id) IS NOT NULL"
            ),
            (today, PAGES as i64, span, secs),
        )?;
    }
    Ok(())
}

/// Adds the cards there is a new reason for, and closes those whose reason is gone. `unknown` is from label_day.
fn update(conn: &Connection, tasks: &[Task], unknown: &Value, now: DateTime<Local>) -> rusqlite::Result<()> {
    let (secs, today) = (now.timestamp(), now.date_naive().to_string());
    let tx = conn.unchecked_transaction()?;
    let active: Option<i64> =
        tx.query_row("SELECT min(unixepoch(started_at)) FROM app_span WHERE date(started_at, 'localtime') = ?1", [&today], |r| r.get(0))?;
    let all = reasons(tasks, now.naive_local(), active.map(|at| secs - at));
    for r in all.iter().filter(|r| r.new) {
        // one that went by itself comes back with its reason: a task ticked off by mistake, say
        tx.execute(
            &format!(
                "INSERT INTO card (key, kind, about, show_at) VALUES (?2, ?3, ?4, {NOW})
                 ON CONFLICT (key) DO UPDATE SET closed_at = NULL WHERE answer IS NULL AND closed_at IS NOT NULL"
            ),
            (secs, &r.key, json!(r.kind).as_str(), r.about),
        )?;
    }
    pick_random_page(&tx, secs, &today)?;
    let keys: Vec<&str> = all.iter().map(|r| r.key.as_str()).collect();
    tx.execute(
        &format!(
            "UPDATE card SET closed_at = {NOW} WHERE closed_at IS NULL AND CASE kind
                WHEN 'page' THEN about IN (SELECT key FROM app_rule WHERE mode IS NOT NULL) -- answered in the app
                    OR date(show_at, 'localtime') < date(?3, '-1 day') -- or made before yesterday: room for newer ones
                    -- or about one page that is gone, or that the user has labeled, by itself or with its site
                    OR (about LIKE '{SPAN}%' OR about LIKE '{TEST}%') AND NOT EXISTS (
                        SELECT 1 FROM activity_span a WHERE a.id = CAST(substr(about, 6) AS INTEGER)
                          AND lower(domain) NOT IN (SELECT key FROM app_rule WHERE mode IS NOT NULL)
                          AND NOT EXISTS (SELECT 1 FROM mode_fix f WHERE f.domain = a.domain AND f.title = a.title))
                ELSE key NOT IN (SELECT value FROM json_each(?2)) END"
        ),
        (secs, json!(keys).to_string(), &today),
    )?;
    one_card_a_page(&tx, secs)?;
    // an app or site nothing knows, asked about once. One with a row in app_rule was answered, or asked by a bubble
    for key in unknown.as_array().into_iter().flatten().filter_map(|ask| ask["key"].as_str()) {
        tx.execute(
            &format!(
                "INSERT OR IGNORE INTO card (key, kind, about, show_at)
                 SELECT 'page:' || ?3, 'page', ?3, strftime('%Y-%m-%dT%H:%M:%SZ', ?4, 'unixepoch') WHERE ?3 NOT IN (SELECT key FROM app_rule) AND {ROOM}"
            ),
            (&today, PAGES as i64, key, secs),
        )?;
    }
    ask_about_pages(&tx, secs, &today)?;
    tx.commit()
}

/// Every card without an answer, except one put off until later.
fn waiting(conn: &Connection, now: i64) -> rusqlite::Result<Vec<Waiting>> {
    conn.prepare("SELECT id, kind, about, opened_at IS NOT NULL FROM card WHERE closed_at IS NULL AND unixepoch(show_at) <= ?1")?
        .query_map([now], |r| {
            let kind = serde_json::from_value(json!(r.get::<_, String>(1)?)).map_err(|_| rusqlite::Error::InvalidQuery)?;
            Ok(Waiting { id: r.get(0)?, kind, about: r.get(2)?, opened: r.get(3)? })
        })?
        .collect()
}

/// What a card says now: built each time, from the task itself, so a new title or due time is never missed.
fn card(conn: &Connection, w: &Waiting, tasks: &[Task], now: DateTime<Local>) -> rusqlite::Result<Option<Card>> {
    let about = w.about.as_deref().unwrap_or_default();
    if w.kind != Kind::Page {
        return Ok(task_card(w.id, w.kind, about.parse().ok(), tasks, now.naive_local()));
    }
    if let Some((span, test)) = page_of(about) {
        let page = conn
            .query_row("SELECT title, domain, guess, date(started_at, 'localtime') FROM activity_span WHERE id = ?1", [span], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, String>(3)?))
            })
            .optional()?;
        return Ok(page.map(|(title, domain, guess, day)| {
            let guess = guess.and_then(|guess| serde_json::from_value::<Mode>(json!(guess)).ok());
            one_page_card(w.id, &title, &site_name(&domain), guess, day.parse::<NaiveDate>().ok().filter(|_| test).map(|day| (day, now.date_naive())))
        }));
    }
    let app = app_name(conn, about)?;
    Ok(Some(page_card(w.id, about, &app.clone().unwrap_or_else(|| site_name(about)), app.is_none())))
}

/// The name of the app behind a key of rules/labels.rs; None for a site.
fn app_name(conn: &Connection, key: &str) -> rusqlite::Result<Option<String>> {
    conn.query_row("SELECT app FROM app_span WHERE lower(coalesce(bundle_id, app)) = ?1 ORDER BY id DESC LIMIT 1", [key], |r| r.get(0)).optional()
}

fn opened(conn: &Connection, id: i64, now: i64) -> rusqlite::Result<()> {
    conn.execute(&format!("UPDATE card SET opened_at = coalesce(opened_at, {NOW}) WHERE id = ?2"), (now, id))?;
    Ok(())
}

/// Whether a "Did you submit it?" has opened within ASK_AGAIN_SECS, answered since or not.
fn asked(conn: &Connection, now: i64) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM card WHERE kind = 'submitted' AND unixepoch(opened_at) BETWEEN ?1 - ?2 + 1 AND ?1)",
        (now, ASK_AGAIN_SECS),
        |r| r.get(0),
    )
}

const GONE: &str = "this card is not waiting any more";

/// Stores an answer together with what it changes. An error if the card does not wait, has no such button (now), or is
/// about one page and `title`, which the user saw on it, is another page's.
fn answer(conn: &Connection, id: i64, title: &str, answer: &str, now: DateTime<Local>) -> Result<(), String> {
    let (secs, tasks) = (now.timestamp(), tasks(conn).map_err(|e| e.to_string())?);
    let found = waiting(conn, secs).map_err(|e| e.to_string())?.into_iter().find(|w| w.id == id).ok_or(GONE)?;
    let shown = card(conn, &found, &tasks, now).map_err(|e| e.to_string())?.ok_or(GONE)?;
    if !shown.has(answer) {
        return Err("this card has no such button".into());
    }
    if found.about.as_deref().and_then(page_of).is_some() && uncounted(&shown.title) != uncounted(title) {
        return Err(CHANGED.into());
    }
    let store = || -> rusqlite::Result<()> {
        let tx = conn.unchecked_transaction()?;
        let about = found.about.as_deref().unwrap_or_default();
        if answer == "later" {
            // the task the card names: its own, or the most urgent of the day
            let task = about.parse().ok().or_else(|| next_task(&tasks, now.date_naive()).map(|t| t.id));
            let left = tasks.iter().find(|t| Some(t.id) == task).and_then(|t| t.left_min);
            tx.execute(&format!("UPDATE card SET show_at = {NOW}, opened_at = NULL WHERE id = ?2"), (secs + later_secs(left), id))?;
            return tx.commit();
        }
        tx.execute(&format!("UPDATE card SET answer = ?2, closed_at = {NOW} WHERE id = ?3"), (secs, answer, id))?;
        match (found.kind, answer) {
            (Kind::Submitted, "yes") => {
                set_done(&tx, about.parse().unwrap_or_default(), true)?;
            }
            (Kind::Page, mode) => match page_of(about) {
                Some((span, test)) => {
                    save_fix(&tx, span, mode, test)?;
                }
                None => set_rule(&tx, about, &shown.title, mode)?,
            },
            _ => {} // "start" and "evening" change nothing stored: the evening has a card of its own
        }
        tx.commit()
    };
    store().map_err(|e| e.to_string())
}

// ---- Showing them ----

/// Tells the pet what waits, and opens the card that `pick` names, if any; else the one that is open stays.
/// Returns whether one was opened. Call it with TURN held.
fn show(app: &AppHandle, pick: impl FnOnce(&[Waiting]) -> Option<i64>) -> rusqlite::Result<bool> {
    let (open, now) = (notch::showing(app).0, Local::now());
    let (new, shown, next, count) = {
        let db = app.state::<Db>();
        let conn = lock(&db.0);
        let (tasks, waiting) = (tasks(&conn)?, waiting(&conn, now.timestamp())?);
        let new = pick(&waiting);
        if let Some(id) = new {
            opened(&conn, id, now.timestamp())?;
        }
        let id = new.or(open);
        let shown = match waiting.iter().find(|w| Some(w.id) == id) {
            Some(w) => card(&conn, w, &tasks, now)?,
            None => None,
        };
        (new.is_some(), shown, next_task(&tasks, now.date_naive()), waiting.len())
    };
    let opens = new && shown.is_some();
    notch::tell(app, |pet, now| {
        let until = if new { now + OPEN_SECS } else { pet.open.as_ref().map_or(0, |(_, until)| *until) };
        (pet.open, pet.next, pet.waiting) = (shown.map(|card| (card, until)), next, count);
    });
    Ok(opens)
}

/// The setting with the end of "I'm on a break", for the next start.
pub(crate) const BREAK_UNTIL: &str = "break_until";

/// When the day of `now` ends.
fn midnight(now: DateTime<Local>) -> i64 {
    let next = now.date_naive().succ_opt().and_then(|day| day.and_hms_opt(0, 0, 0));
    // where the clocks change at midnight, there is no such time once a year
    next.and_then(|at| at.and_local_timezone(Local).earliest()).map_or(now.timestamp() + 24 * 60 * 60, |at| at.timestamp())
}

/// "End the break", in the menu bar icon's menu and the app window. The keeper comes back on by its own rule.
#[tauri::command(async)]
pub(crate) fn end_break(app: AppHandle) {
    notch::tell(&app, |pet, _| pet.break_until = 0);
    if let Err(e) = save_until(&lock(&app.state::<Db>().0), BREAK_UNTIL, 0) {
        eprintln!("the end of the break is not stored: {e}"); // the next start would bring it back, until midnight
    }
    crate::tray::refresh(&app);
    changed(); // what waited because of it may open
}

/// At the start: what waited before waits in the notch again, and a break goes on.
pub(crate) fn resume(app: &AppHandle) -> Result<(), String> {
    let _turn = lock(&TURN);
    let saved = setting(&lock(&app.state::<Db>().0), BREAK_UNTIL).map_err(|e| e.to_string())?;
    if let Some(until) = saved.and_then(|until| until.parse::<i64>().ok()) {
        // never past today: a clock set back must not make it longer
        notch::tell(app, |pet, _| pet.break_until = until.min(midnight(Local::now())));
    }
    show(app, |_| None).map_err(|e| e.to_string())?;
    Ok(())
}

/// Every minute, and when a task, a course or an answer has changed: what is there, and what may open.
/// Not on the main thread.
pub(crate) fn check(app: &AppHandle) -> Result<(), String> {
    // asked first: the main thread may be waiting for a lock
    let focused = KEEPER_ON.load(Relaxed) || notch::on_break(app, Utc::now().timestamp()) || notch::in_full_screen(app);
    let somebody_there = !nobody_there(idle_secs(), audio_on(Utc::now().timestamp()));
    let _turn = lock(&TURN);
    let unknown = modes_day(app.clone(), None)?["unknown"].take();
    let asked = {
        let (db, now) = (app.state::<Db>(), Local::now());
        let conn = lock(&db.0);
        let updated = tasks(&conn).and_then(|tasks| update(&conn, &tasks, &unknown, now));
        updated.and_then(|()| asked(&conn, now.timestamp())).map_err(|e| e.to_string())?
    };
    let busy = notch::showing(app).1;
    show(app, |waiting| opens(waiting, focused, busy, somebody_there, asked)).map_err(|e| e.to_string())?;
    Ok(())
}

/// The same, soon, for commands: a card whose reason is gone should not stay until the next minute.
pub(crate) fn changed() {
    if let Some(app) = notch::APP.get().cloned() {
        std::thread::spawn(move || {
            if let Err(e) = check(&app) {
                eprintln!("card check failed: {e}");
            }
        });
    }
}

/// P-3: opens the most urgent card again. False if none waits. Not on the main thread.
pub(crate) fn bring_back(app: &AppHandle) -> Result<bool, String> {
    let _turn = lock(&TURN);
    let mut drift = false;
    notch::tell(app, |pet, now| drift = pet.clicked(now, paused(now)));
    Ok(drift || show(app, first).map_err(|e| e.to_string())?)
}

/// Every card that waits, the one about a drift first, for the app window (N-6).
#[tauri::command(async)]
pub(crate) fn cards(app: AppHandle, db: State<Db>) -> Result<Vec<Card>, String> {
    let (now, mut all) = (Local::now(), vec![]);
    let voice = setting(&lock(&db.0), "personality").ok().flatten().unwrap_or_default();
    notch::tell(&app, |pet, now| all.extend(pet.drift_card(now, paused(now), &voice)));
    let conn = lock(&db.0);
    let stored = || -> rusqlite::Result<Vec<Card>> {
        let (tasks, mut waiting) = (tasks(&conn)?, waiting(&conn, now.timestamp())?);
        waiting.sort_by_key(|w| (w.kind, w.id));
        Ok(waiting.iter().map(|w| card(&conn, w, &tasks, now)).collect::<rusqlite::Result<Vec<_>>>()?.into_iter().flatten().collect())
    };
    all.extend(stored().map_err(|e| e.to_string())?);
    Ok(all)
}

/// A button. It is stored first, then the card goes, then a page opens if the button is for that. `title`: the card's, as
/// it was shown.
#[tauri::command(async)]
pub(crate) fn answer_card(app: AppHandle, id: i64, title: String, answer: String) -> Result<(), String> {
    {
        let _turn = lock(&TURN);
        if id == DRIFT {
            let mut taken = false;
            let midnight = midnight(Local::now());
            notch::tell(&app, |pet, now| taken = pet.answer_drift(now, paused(now), &answer, midnight));
            if !taken {
                return Err(GONE.into());
            }
            if answer == "break" {
                if let Err(e) = save_until(&lock(&app.state::<Db>().0), BREAK_UNTIL, midnight) {
                    eprintln!("the break is not stored: {e}"); // it still holds until the app ends
                }
            }
        } else {
            let stored = self::answer(&lock(&app.state::<Db>().0), id, &title, &answer, Local::now());
            let shown = show(&app, |_| None); // a refused card too: as it is now
            if stored.as_ref().is_err_and(|e| e == CHANGED) {
                notch::tell(&app, |pet, _| {
                    if let Some((card, _)) = pet.open.as_mut().filter(|(card, _)| card.id == id) {
                        card.sub = format!("The page has changed. {}", card.sub);
                    }
                });
            }
            stored?;
            shown.map_err(|e| e.to_string())?;
        }
    }
    if let Some(task) = answer.strip_prefix("start:").or(answer.strip_prefix("back:")).and_then(|id| id.parse::<i64>().ok()) {
        // no page, or it could not be opened: the task in the app
        if open_task(app.state(), task).is_err() {
            let handle = app.clone();
            let _ = app.run_on_main_thread(move || {
                let _ = open_panel(&handle);
                let _ = handle.emit_to("panel", "task", task);
            });
        }
    } else if answer == "yes" {
        let _ = app.emit("tasks", ()); // the app window's list
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::init_db;

    /// An hour of today, in local time: tasks() itself goes by the real clock, so every task here is due by day.
    fn at(hour: u32) -> DateTime<Local> {
        Local::now().date_naive().and_hms_opt(hour, 0, 0).unwrap().and_local_timezone(Local).earliest().unwrap()
    }
    fn made_up(path: &str) -> Connection {
        let conn = Connection::open(path).unwrap();
        init_db(&conn).unwrap();
        conn
    }
    /// A task that is due today, or `days` from now.
    fn task(conn: &Connection, title: &str, days: i64) -> i64 {
        conn.execute("INSERT INTO task (title, due_date) VALUES (?1, date('now', 'localtime', ?2 || ' days'))", (title, days)).unwrap();
        conn.last_insert_rowid()
    }
    fn imported(conn: &Connection, title: &str, days: i64) -> i64 {
        let id = task(conn, title, days);
        conn.execute("INSERT INTO task_source_link (task_id, source, source_uid, last_seen_at) VALUES (?1, 'canvas', ?2, '')", (id, title)).unwrap();
        id
    }
    /// The day's first activity, noted at `hour`.
    fn active(conn: &Connection, hour: u32) {
        let at = at(hour).with_timezone(&Utc).format("%Y-%m-%dT%H:%M:%SZ").to_string();
        conn.execute("INSERT INTO app_span (started_at, ended_at, app, bundle_id) VALUES (?1, ?1, 'Preview', 'com.apple.Preview')", [at]).unwrap();
    }
    fn refresh(conn: &Connection, unknown: &Value, now: DateTime<Local>) -> Vec<Waiting> {
        // whether a task due today is "due soon" depends on the real hour: left out here, tested in rules/cards.rs
        let tasks: Vec<Task> = tasks(conn).unwrap().into_iter().map(|t| Task { soon: false, ..t }).collect();
        update(conn, &tasks, unknown, now).unwrap();
        waiting(conn, now.timestamp()).unwrap()
    }
    /// A click on a card as it is now.
    fn press(conn: &Connection, id: i64, button: &str, now: DateTime<Local>) -> Result<(), String> {
        let found = waiting(conn, now.timestamp()).unwrap().into_iter().find(|w| w.id == id);
        let title = found.and_then(|w| card(conn, &w, &tasks(conn).unwrap(), now).unwrap()).map_or(String::new(), |card| card.title);
        answer(conn, id, &title, button, now)
    }
    fn kinds(waiting: &[Waiting]) -> Vec<Kind> {
        waiting.iter().map(|w| w.kind).collect()
    }

    #[test]
    fn a_card_waits_through_a_restart_and_is_answered_once() {
        let file = std::env::temp_dir().join(format!("pet-agent-cards-test-{}.db", std::process::id()));
        let path = file.to_str().unwrap();
        let _ = std::fs::remove_file(&file);
        let conn = made_up(path);
        let lab = imported(&conn, "Lab", -1);
        let all = refresh(&conn, &json!([]), at(10));
        assert_eq!((kinds(&all), all[0].opened), (vec![Kind::Submitted], false));
        let id = all[0].id;
        opened(&conn, id, at(10).timestamp()).unwrap();
        drop(conn); // the app ends here, however it does

        let conn = made_up(path);
        let all = refresh(&conn, &json!([]), at(11));
        assert_eq!((all.len(), all[0].id, all[0].opened), (1, id, true)); // in the notch, and it does not open again
        assert_eq!(opens(&all, false, false, true, false), None);
        // only a card that waits, and only a button it has
        for (card, button) in [(id + 1, "yes"), (DRIFT, "break"), (id, "study"), (id, ""), (id, "start:1")] {
            assert!(press(&conn, card, button, at(11)).is_err(), "{card} {button}");
        }
        assert!(tasks(&conn).unwrap().iter().all(|t| !t.done));
        // two quick clicks are one answer, the first
        assert!(press(&conn, id, "yes", at(11)).is_ok());
        assert!(press(&conn, id, "no", at(11)).is_err() && press(&conn, id, "yes", at(11)).is_err());
        let row = || conn.query_row("SELECT answer, closed_at IS NOT NULL FROM card", [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?))).unwrap();
        assert_eq!(row(), ("yes".into(), true));
        assert!(tasks(&conn).unwrap().iter().any(|t| t.id == lab && t.done));
        // answered once is enough: the task is opened again in the app, and it is not asked again
        set_done(&conn, lab, false).unwrap();
        assert_eq!((refresh(&conn, &json!([]), at(12)), row()), (vec![], ("yes".into(), true)));
        drop(conn);
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn a_card_goes_with_its_reason_and_comes_back_with_it() {
        let conn = made_up(":memory:");
        let (lab, essay) = (imported(&conn, "Lab", -1), imported(&conn, "Essay", -2));
        let all = refresh(&conn, &json!([]), at(10));
        assert_eq!(all.len(), 2);
        set_done(&conn, lab, true).unwrap();
        crate::tasks::remove_task(&conn, essay).unwrap();
        assert_eq!(refresh(&conn, &json!([]), at(10)), []);
        assert!(press(&conn, all[0].id, "yes", at(10)).is_err());
        set_done(&conn, lab, false).unwrap(); // it was a mistake
        let back = refresh(&conn, &json!([]), at(10));
        assert_eq!((back.len(), back[0].id), (1, all.iter().find(|w| w.about == Some(lab.to_string())).unwrap().id));
    }

    #[test]
    fn tasks_left_twice_a_day() {
        let conn = made_up(":memory:");
        task(&conn, "Essay", 0);
        task(&conn, "Next week", 7);
        assert_eq!(refresh(&conn, &json!([]), at(9)), []); // nothing noted yet today
        active(&conn, 9);
        let morning = refresh(&conn, &json!([]), at(9));
        assert_eq!(kinds(&morning), [Kind::Tasks]);
        press(&conn, morning[0].id, "evening", at(9)).unwrap();
        for hour in [10, 19] {
            assert_eq!(refresh(&conn, &json!([]), at(hour)), []);
        }
        let evening = refresh(&conn, &json!([]), at(20));
        assert_eq!(kinds(&evening), [Kind::Tasks]);
        opened(&conn, evening[0].id, at(20).timestamp()).unwrap();
        // later: gone for an hour at most, then it opens by itself again
        press(&conn, evening[0].id, "later", at(20)).unwrap();
        assert_eq!(refresh(&conn, &json!([]), at(20)), []);
        assert!(press(&conn, evening[0].id, "later", at(20)).is_err()); // the second of two quick clicks
        let again = refresh(&conn, &json!([]), at(21));
        assert_eq!((again[0].id, again[0].opened), (evening[0].id, false));
        press(&conn, again[0].id, "start:1", at(21)).unwrap();
        assert_eq!(refresh(&conn, &json!([]), at(22)), []);
    }

    #[test]
    fn a_morning_card_nobody_answered_makes_room_at_eight() {
        let conn = made_up(":memory:");
        task(&conn, "Essay", 0);
        active(&conn, 9);
        let morning = refresh(&conn, &json!([]), at(9));
        assert_eq!(refresh(&conn, &json!([]), at(19)), morning);
        let evening = refresh(&conn, &json!([]), at(20));
        assert!(evening.len() == 1 && evening[0].id != morning[0].id);
    }

    #[test]
    fn three_page_questions_a_day_each_once() {
        let conn = made_up(":memory:");
        active(&conn, 9);
        let ask = |keys: &[&str]| json!(keys.iter().map(|key| json!({ "key": key })).collect::<Vec<_>>());
        // one was asked about by a bubble, before there were cards
        conn.execute("INSERT INTO app_rule (key, name, asked_at) VALUES ('old.example.com', 'Old', '2026-12-01T00:00:00Z')", []).unwrap();
        let keys = ["com.apple.preview", "old.example.com", "a.example.com", "b.example.com", "c.example.com"];
        let all = refresh(&conn, &ask(&keys), at(10));
        assert_eq!(all.iter().map(|w| w.about.as_deref().unwrap()).collect::<Vec<_>>(), ["com.apple.preview", "a.example.com", "b.example.com"]);
        let titles: Vec<_> = all.iter().map(|w| card(&conn, w, &[], at(10)).unwrap().unwrap()).map(|c| (c.top, c.title)).collect();
        assert_eq!(titles[..2], [("What is this app for?".into(), "Preview".into()), ("What is this site for?".into(), "A".into())]);
        // the answer is kept as any answer is, and one given in the app takes the card away
        for w in &all {
            opened(&conn, w.id, at(10).timestamp()).unwrap();
        }
        press(&conn, all[0].id, "study", at(10)).unwrap();
        set_rule(&conn, "a.example.com", "A", "private").unwrap();
        assert_eq!(crate::modes::rules(&conn).unwrap().iter().find(|r| r["key"] == "com.apple.preview").unwrap(), &json!({ "key": "com.apple.preview", "name": "Preview", "mode": "study" }));
        assert!(press(&conn, all[2].id, "private", at(10)).is_err()); // only in the app
        // three have opened today, so the fourth has to wait for another day
        assert_eq!(refresh(&conn, &ask(&keys), at(11)), [Waiting { opened: true, ..all[2].clone() }]);
        conn.execute("UPDATE card SET opened_at = '2026-12-01T00:00:00Z'", []).unwrap();
        assert_eq!(refresh(&conn, &ask(&keys), at(11)).len(), 2);
        // an answer that is forgotten may be asked for again
        crate::modes::forget_rule(&conn, "com.apple.preview").unwrap();
        assert!(refresh(&conn, &ask(&keys), at(11)).iter().any(|w| w.about.as_deref() == Some("com.apple.preview")));
    }

    #[test]
    fn a_new_task_never_meets_the_cards_of_a_deleted_one() {
        use crate::tasks::{merge_tasks, remove_task};
        let conn = made_up(":memory:");
        let due = |id: i64| {
            let all: Vec<Task> = tasks(&conn).unwrap().into_iter().map(|t| Task { soon: t.id == id, ..t }).collect();
            update(&conn, &all, &json!([]), at(10)).unwrap();
            waiting(&conn, at(10).timestamp()).unwrap().into_iter().filter(|w| w.kind == Kind::Due).collect::<Vec<_>>()
        };
        let lab = task(&conn, "Lab", 1);
        let first = due(lab).remove(0);
        conn.execute("UPDATE card SET answer = 'start:1', closed_at = show_at WHERE id = ?1", [first.id]).unwrap(); // answered
        conn.execute("INSERT INTO setting VALUES ('study_pet', '{}')", []).unwrap(); // from then on a typed task is really deleted
        remove_task(&conn, lab).unwrap();
        assert_eq!(task(&conn, "Lab again", 1), lab); // SQLite gives the number again
        let second = due(lab).remove(0);
        assert!(!second.opened && second.id != first.id);
        // one that was only ignored, and a task that is merged into its imported copy
        opened(&conn, second.id, at(10).timestamp()).unwrap();
        let copy = imported(&conn, "Lab from Canvas", 1);
        merge_tasks(&conn, lab, copy).unwrap();
        assert!(press(&conn, second.id, "later", at(10)).is_err());
        remove_task(&conn, copy).unwrap(); // only hidden: its number stays taken
        assert!(task(&conn, "Another", 1) > copy);
        conn.execute("INSERT INTO task (id, title, due_date) VALUES (?1, 'Third', '2027-01-04')", [lab]).unwrap();
        let third = due(lab).remove(0);
        assert!(!third.opened && third.id > second.id);
        // a delete that fails changes nothing
        conn.execute_batch("CREATE TRIGGER no BEFORE DELETE ON task BEGIN SELECT RAISE(FAIL, 'disk full'); END").unwrap();
        assert!(remove_task(&conn, lab).is_err());
        assert_eq!(due(lab), [third]);
    }

    #[test]
    fn an_old_page_question_makes_room() {
        let conn = made_up(":memory:");
        active(&conn, 9);
        let ask = |keys: &[&str]| json!(keys.iter().map(|key| json!({ "key": key })).collect::<Vec<_>>());
        let day = |days: u64| at(10) + chrono::Days::new(days);
        let about = |all: &[Waiting]| all.iter().map(|w| w.about.clone().unwrap()).collect::<Vec<_>>();
        let old = refresh(&conn, &ask(&["a.example.com", "b.example.com", "c.example.com"]), day(0));
        opened(&conn, old[0].id, day(0).timestamp()).unwrap();
        // all of the next day they wait, with their key for the app window, and no fourth is made
        assert_eq!(about(&refresh(&conn, &ask(&["d.example.com"]), day(1) + chrono::TimeDelta::hours(13))), ["a.example.com", "b.example.com", "c.example.com"]);
        assert_eq!(card(&conn, &old[0], &[], day(1)).unwrap().unwrap().key, "a.example.com");
        // then they go, asked once, and the new one has its turn
        assert_eq!(about(&refresh(&conn, &ask(&["a.example.com", "d.example.com"]), day(2))), ["d.example.com"]);
    }

    /// A page that was open for `secs` from `hour` on, `back` days ago, with what the classifier said, if anything.
    fn page(conn: &Connection, back: u64, hour: u32, secs: i64, domain: &str, title: &str, guess: Option<(&str, f64)>) -> i64 {
        let start = (at(hour) - chrono::Days::new(back)).timestamp();
        conn.execute(
            "INSERT INTO activity_span (started_at, ended_at, domain, url, title, guess, sure, least)
             VALUES (strftime('%Y-%m-%dT%H:%M:%SZ', ?1, 'unixepoch'), strftime('%Y-%m-%dT%H:%M:%SZ', ?1 + ?2, 'unixepoch'), ?3, '', ?4, ?5, ?6, iif(?5 IS NULL, NULL, 0.6))",
            (start, secs, domain, title, guess.map(|g| g.0), guess.map(|g| g.1)),
        ).unwrap();
        conn.last_insert_rowid()
    }
    fn fix_of(conn: &Connection, title: &str) -> Option<(String, bool)> {
        conn.query_row("SELECT mode, test FROM mode_fix WHERE title = ?1", [title], |r| Ok((r.get(0)?, r.get(1)?))).optional().unwrap()
    }

    #[test]
    fn an_unsure_page_is_asked_about_with_the_guess() {
        let conn = made_up(":memory:");
        let none = json!([]);
        page(&conn, 0, 9, 170, "github.com", "Short", Some(("work", 0.4)));
        page(&conn, 0, 9, 600, "github.com", "Sure", Some(("work", 0.9)));
        page(&conn, 0, 9, 600, "github.com", "From before", None);
        page(&conn, 0, 9, 600, "news.example.com", "Asked about as a site", Some(("work", 0.4)));
        assert_eq!(refresh(&conn, &none, at(10)), []);
        // the three minutes may come in parts, and the guess is the latest one
        page(&conn, 0, 9, 100, "www.reddit.com", "Thread", Some(("study", 0.3)));
        let last = page(&conn, 0, 9, 100, "www.reddit.com", "Thread", Some(("relax", 0.5)));
        let all = refresh(&conn, &none, at(10));
        assert_eq!((all.len(), all[0].kind, all[0].about.as_deref()), (1, Kind::Page, Some(format!("span:{last}").as_str())));
        let shown = card(&conn, &all[0], &[], at(10)).unwrap().unwrap();
        assert_eq!((shown.title.as_str(), shown.sub.as_str(), shown.guess), ("Thread", "Reddit. Looks like relax to me.", Some(Mode::Relax)));
        // the answer is a fix for the page, no rule for the site, and it is not asked again
        assert!(press(&conn, all[0].id, "private", at(10)).is_err());
        press(&conn, all[0].id, "study", at(10)).unwrap();
        assert!(press(&conn, all[0].id, "work", at(10)).is_err());
        assert_eq!((fix_of(&conn, "Thread"), crate::modes::rules(&conn).unwrap().len()), (Some(("study".into(), false)), 0));
        assert_eq!(refresh(&conn, &none, at(11)), []);
        // the guess itself is not a fix
        assert_eq!(conn.query_row("SELECT count(*) FROM mode_fix", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    }

    #[test]
    fn a_page_question_goes_when_the_page_is_labeled_or_gone() {
        let conn = made_up(":memory:");
        let spans = ["A", "B", "C", "D"].map(|title| page(&conn, 0, 9, 600, if title == "C" { "claude.ai" } else { "github.com" }, title, Some(("work", 0.4))));
        assert_eq!(refresh(&conn, &json!([]), at(10)).len(), 3); // three, as for apps and sites
        save_fix(&conn, spans[0], "life", false).unwrap();
        set_rule(&conn, "claude.ai", "Claude", "private").unwrap();
        let about = |all: Vec<Waiting>| all.into_iter().map(|w| w.about.unwrap()).collect::<Vec<_>>();
        assert_eq!(about(refresh(&conn, &json!([]), at(10))), [format!("span:{}", spans[1]), format!("span:{}", spans[3])]);
        set_rule(&conn, "github.com", "GitHub", "work").unwrap(); // one answer for the whole site
        assert_eq!(refresh(&conn, &json!([]), at(10)), []);
    }

    #[test]
    fn one_random_page_a_day_is_the_test() {
        let conn = made_up(":memory:");
        let none = json!([]);
        page(&conn, 1, 9, 5, "github.com", "A glance", Some(("work", 0.9)));
        page(&conn, 1, 9, 600, "canvas.school.edu", "A rule", None);
        page(&conn, 1, 9, 600, "dorm.example.edu", "Own list", None);
        page(&conn, 2, 9, 600, "github.com", "The day before", Some(("work", 0.9)));
        page(&conn, 0, 8, 600, "github.com", "Today", Some(("work", 0.9)));
        assert_eq!(refresh(&conn, &none, at(10)), []);
        page(&conn, 1, 9, 6, "github.com", "Yesterday", Some(("work", 0.9)));
        let all = refresh(&conn, &none, at(10));
        let shown = card(&conn, &all[0], &[], at(10)).unwrap().unwrap();
        assert_eq!((all.len(), shown.title.as_str(), shown.sub.as_str(), shown.guess), (1, "Yesterday", "GitHub, yesterday", None));
        press(&conn, all[0].id, "study", at(10)).unwrap();
        assert_eq!(fix_of(&conn, "Yesterday"), Some(("study".into(), true)));
        // one a day
        page(&conn, 1, 9, 600, "github.com", "Another", Some(("work", 0.9)));
        assert_eq!(refresh(&conn, &none, at(11)), []);
        assert_eq!(refresh(&conn, &none, at(10) + chrono::Days::new(1)).len(), 1); // about "Today"
    }

    #[test]
    fn an_answer_given_with_the_guess_in_view_is_never_the_test() {
        // before the day's page is chosen: that page is not asked about, and another one may be
        let conn = made_up(":memory:");
        let span = page(&conn, 1, 9, 600, "github.com", "Repo", Some(("work", 0.4)));
        save_fix(&conn, span, "life", false).unwrap();
        assert_eq!((refresh(&conn, &json!([]), at(10)), fix_of(&conn, "Repo")), (vec![], Some(("life".into(), false))));
        let other = page(&conn, 1, 9, 600, "github.com", "Other", Some(("work", 0.9)));
        let all = refresh(&conn, &json!([]), at(10));
        assert_eq!(all.iter().map(|w| w.about.clone().unwrap()).collect::<Vec<_>>(), [format!("test:{other}")]);
        // while its card waits: the card goes. A click on it in the same minute is no test either
        save_fix(&conn, other, "study", false).unwrap();
        press(&conn, all[0].id, "work", at(10)).unwrap();
        assert_eq!((refresh(&conn, &json!([]), at(10)), fix_of(&conn, "Other")), (vec![], Some(("work".into(), false))));
        page(&conn, 1, 9, 600, "github.com", "Third", Some(("work", 0.9)));
        assert_eq!(refresh(&conn, &json!([]), at(11)), []); // one a day
    }

    #[test]
    fn a_page_that_waits_as_the_test_is_not_asked_about_with_its_guess() {
        let conn = made_up(":memory:");
        let none = json!([]);
        let about = |all: &[Waiting]| all.iter().map(|w| w.about.clone().unwrap()).collect::<Vec<_>>();
        let first = page(&conn, 1, 9, 60, "github.com", "Repo", Some(("work", 0.4)));
        assert_eq!(about(&refresh(&conn, &none, at(9))), [format!("test:{first}")]);
        page(&conn, 0, 9, 600, "github.com", "Repo", Some(("work", 0.4)));
        for hour in [10, 20] {
            assert_eq!(about(&refresh(&conn, &none, at(hour))), [format!("test:{first}")]);
        }
        // the next day it waits still, so the page is not chosen a second time
        let next = at(9) + chrono::Days::new(1);
        let all = refresh(&conn, &none, next);
        assert_eq!(about(&all), [format!("test:{first}")]);
        assert_eq!(card(&conn, &all[0], &[], next).unwrap().unwrap().guess, None);
        press(&conn, all[0].id, "study", next).unwrap();
        assert_eq!((refresh(&conn, &none, next), fix_of(&conn, "Repo")), (vec![], Some(("study".into(), true))));
    }

    #[test]
    fn a_stretch_that_takes_the_title_of_a_waiting_page_leaves_one_card() {
        let conn = made_up(":memory:");
        let none = json!([]);
        for title in ["A", "B"] {
            page(&conn, 0, 9, 600, "github.com", title, Some(("work", 0.4)));
        }
        let all = refresh(&conn, &none, at(10));
        assert_eq!(all.len(), 2);
        conn.execute("UPDATE activity_span SET title = 'A'", []).unwrap();
        assert_eq!(refresh(&conn, &none, at(10)), [all[0].clone()]); // the older one
    }

    #[test]
    fn the_same_page_is_never_asked_about_twice_at_once() {
        let conn = made_up(":memory:");
        let span = page(&conn, 1, 9, 600, "github.com", "Repo", Some(("work", 0.4)));
        conn.execute("INSERT INTO card (key, kind, about, show_at) VALUES ('span:1', 'page', 'span:1', strftime('%Y-%m-%dT%H:%M:%SZ', ?1, 'unixepoch'))", [at(9).timestamp()]).unwrap();
        page(&conn, 0, 9, 600, "github.com", "Repo", Some(("work", 0.4)));
        let all = refresh(&conn, &json!([]), at(10));
        assert_eq!(all.iter().map(|w| w.about.clone().unwrap()).collect::<Vec<_>>(), [format!("test:{span}")]); // the one without a guess
    }

    #[test]
    fn a_random_page_has_the_first_of_the_three_places_and_every_page_the_same_chance() {
        let mut seen = std::collections::BTreeMap::<String, i32>::new();
        for _ in 0..300 {
            let conn = made_up(":memory:");
            for title in ["A", "B", "C"] {
                page(&conn, 1, 9, 600, "github.com", title, Some(("work", if title == "A" { 0.3 } else { 0.9 })));
            }
            for title in ["W", "X", "Y", "Z"] {
                page(&conn, 0, 9, 600, "github.com", title, Some(("work", 0.3)));
            }
            let all = refresh(&conn, &json!([]), at(10));
            assert!(all.len() == PAGES && all[0].about.as_ref().unwrap().starts_with(TEST));
            *seen.entry(card(&conn, &all[0], &[], at(10)).unwrap().unwrap().title).or_default() += 1;
        }
        assert!(seen.len() == 3 && seen.values().all(|n| (60..140).contains(n)), "{seen:?}");
    }

    #[test]
    fn did_you_submit_it_is_noted_for_an_hour() {
        let conn = made_up(":memory:");
        imported(&conn, "Lab", -1);
        let (id, now) = (refresh(&conn, &json!([]), at(10)).iter().find(|w| w.kind == Kind::Submitted).unwrap().id, at(10).timestamp());
        assert!(!asked(&conn, now).unwrap());
        opened(&conn, id, now).unwrap();
        press(&conn, id, "no", at(10)).unwrap(); // it counts answered too
        assert!(asked(&conn, now).unwrap() && asked(&conn, now + 3599).unwrap());
        // over, or the clock was set back
        assert!(!asked(&conn, now + 3600).unwrap() && !asked(&conn, now - 1).unwrap());
    }

    #[test]
    fn the_day_ends_at_midnight() {
        let end = midnight(at(10));
        assert_eq!(DateTime::from_timestamp(end, 0).unwrap().with_timezone(&Local).date_naive(), at(10).date_naive().succ_opt().unwrap());
        assert!(midnight(DateTime::from_timestamp(end - 1, 0).unwrap().with_timezone(&Local)) == end);
    }

    #[test]
    fn a_failed_answer_leaves_the_card() {
        let conn = made_up(":memory:");
        imported(&conn, "Lab", -1);
        let id = refresh(&conn, &json!([]), at(10))[0].id;
        conn.execute_batch("CREATE TRIGGER full BEFORE UPDATE ON task BEGIN SELECT RAISE(FAIL, 'disk full'); END").unwrap();
        assert!(press(&conn, id, "yes", at(10)).is_err());
        assert_eq!(waiting(&conn, at(10).timestamp()).unwrap().len(), 1);
    }

    #[test]
    fn a_page_that_is_asked_about_keeps_its_name() {
        use crate::browser::record_page;
        let file = std::env::temp_dir().join(format!("pet-agent-title-test-{}.db", std::process::id()));
        let path = file.to_str().unwrap();
        let _ = std::fs::remove_file(&file);
        let conn = made_up(path);
        let (model, now) = (crate::classifier::tests::model(), at(10).timestamp());
        let note = |conn: &Connection, title: &str, back: i64| assert!(record_page(conn, Some(&model), "https://github.com/a", title, now - back).unwrap());
        (20..=300).rev().step_by(5).for_each(|back| note(&conn, "maybe", back));
        let all = refresh(&conn, &json!([]), at(10));
        assert_eq!(all.len(), 1);
        drop(conn); // a restart, and the page is renamed
        let conn = made_up(path);
        note(&conn, "(1) maybe", 15); // a counter starts nothing new
        note(&conn, "Lecture", 10);
        note(&conn, "Lecture notes", 5); // and one not asked about is renamed as before
        let titles: String = conn.query_row("SELECT group_concat(title, '; ') FROM activity_span", [], |r| r.get(0)).unwrap();
        assert_eq!(titles, "(1) maybe; Lecture notes");
        assert_eq!(refresh(&conn, &json!([]), at(10)), all);
        // what was shown decides: another title is refused and the card waits on, a counter is no other title
        assert_eq!(answer(&conn, all[0].id, "Lecture", "life", at(10)), Err(CHANGED.into()));
        assert_eq!((refresh(&conn, &json!([]), at(10)).len(), fix_of(&conn, "(1) maybe")), (1, None));
        assert_eq!(answer(&conn, all[0].id, "maybe", "life", at(10)), Ok(()));
        assert_eq!((fix_of(&conn, "(1) maybe"), fix_of(&conn, "Lecture notes")), (Some(("life".into(), false)), None));
        drop(conn);
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn the_guess_about_a_page_is_not_in_day_while_its_test_waits() {
        let conn = made_up(":memory:");
        page(&conn, 1, 9, 600, "github.com", "Repo", Some(("work", 0.9)));
        page(&conn, 0, 0, 60, "github.com", "Repo", Some(("work", 0.9)));
        page(&conn, 0, 0, 60, "github.com", "Other", Some(("work", 0.9)));
        let listed = || crate::modes::pages_on_day(&conn).unwrap().into_iter().map(|p| p.title).collect::<Vec<_>>();
        assert_eq!(listed(), ["Other", "Repo"]);
        let all = refresh(&conn, &json!([]), at(10));
        assert!(all.len() == 1 && all[0].about.as_ref().unwrap().starts_with(TEST));
        assert_eq!(listed(), ["Other"]);
        press(&conn, all[0].id, "study", at(10)).unwrap();
        assert_eq!(listed(), ["Other", "Repo"]);
        // or the card went without an answer
        conn.execute("UPDATE card SET closed_at = NULL", []).unwrap();
        assert_eq!(listed(), ["Other"]);
        conn.execute("UPDATE card SET closed_at = show_at, answer = NULL", []).unwrap();
        assert_eq!(listed(), ["Other", "Repo"]);
    }
}
