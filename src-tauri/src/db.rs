use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use rusqlite::{Connection, OptionalExtension};
use serde_json::{json, Value};

// ---- SQLite store ----

pub(crate) struct Db(pub(crate) Mutex<Connection>);

/// Takes a lock, also after a thread panicked while holding it: each use of the connection is one
/// statement or one transaction, which rolls back, so nothing is left half done. Without this, one
/// panic would make every later call panic too.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

// ponytail: plain SQLite. Spec PR-4 wants encryption at rest: swap rusqlite's
// "bundled" feature for "bundled-sqlcipher" + a keychain key before Phase 4 stores captured text.
pub(crate) fn init_db(conn: &Connection) -> rusqlite::Result<()> {
    init_to(conn, &STEPS)
}

fn init_to(conn: &Connection, steps: &[&str]) -> rusqlite::Result<()> {
    // session is from the focus-block timer, which is gone: it is read only for days before `auto_since`
    // (streak_input) and old tasks' time (tasks.rs)
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS session (
            id INTEGER PRIMARY KEY,
            started_at TEXT NOT NULL,
            ended_at TEXT,
            planned_min INTEGER NOT NULL,
            break_min INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS setting (key TEXT PRIMARY KEY, value);
        CREATE TABLE IF NOT EXISTS task (
            id INTEGER PRIMARY KEY,
            title TEXT NOT NULL,
            course TEXT,
            due_at TEXT,   -- UTC timestamp, for items due at a time
            due_date TEXT, -- YYYY-MM-DD, for all-day items
            estimate_min INTEGER,
            status TEXT NOT NULL DEFAULT 'todo' CHECK (status IN ('todo', 'done')),
            done_at TEXT,
            planned_for TEXT, -- YYYY-MM-DD, the day it is on the Today list
            created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
            reminded_at TEXT,
            CHECK (due_at IS NULL OR due_date IS NULL)
        );
        CREATE TABLE IF NOT EXISTS task_source_link (
            id INTEGER PRIMARY KEY,
            task_id INTEGER NOT NULL REFERENCES task(id) ON DELETE CASCADE,
            source TEXT NOT NULL, -- such as 'canvas'
            source_uid TEXT NOT NULL,
            last_seen_at TEXT NOT NULL,
            removed_at TEXT,
            UNIQUE (source, source_uid)
        );
        CREATE TABLE IF NOT EXISTS calendar_event (
            id INTEGER PRIMARY KEY,
            source TEXT NOT NULL,
            uid TEXT NOT NULL,
            title TEXT NOT NULL,
            start_at TEXT NOT NULL, -- UTC timestamp, or YYYY-MM-DD when all_day
            end_at TEXT NOT NULL,
            all_day INTEGER NOT NULL DEFAULT 0,
            UNIQUE (source, uid)
        );
        CREATE TABLE IF NOT EXISTS activity_span (
            id INTEGER PRIMARY KEY,
            started_at TEXT NOT NULL, -- UTC timestamp
            ended_at TEXT NOT NULL,
            domain TEXT NOT NULL,
            url TEXT NOT NULL,        -- without its #fragment
            title TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS app_span (
            id INTEGER PRIMARY KEY,
            started_at TEXT NOT NULL, -- UTC timestamp
            ended_at TEXT NOT NULL,
            app TEXT NOT NULL,        -- the name the Dock shows
            bundle_id TEXT            -- such as 'com.apple.Safari'; some programs have none
        );
        CREATE TABLE IF NOT EXISTS audio_span (
            id INTEGER PRIMARY KEY,   -- PR-11: that sound was on, and when; never what was playing
            started_at TEXT NOT NULL, -- UTC timestamp
            ended_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS mode_declaration (
            id INTEGER PRIMARY KEY,
            started_at TEXT NOT NULL, -- UTC timestamp
            ended_at TEXT,            -- NULL while it is in force
            mode TEXT NOT NULL CHECK (mode IN ('study', 'work', 'relax'))
        );
        CREATE TABLE IF NOT EXISTS app_rule (
            key TEXT PRIMARY KEY,     -- a site, or an app's bundle ID (its name if it has none), in lower case
            name TEXT NOT NULL,       -- as shown to the user
            mode TEXT CHECK (mode IN ('study', 'work', 'relax', 'private')), -- NULL: asked, not answered yet
            asked_at TEXT             -- when the pet brought it up; NULL if the user answered unasked
        );
        CREATE TABLE IF NOT EXISTS day_total (
            day TEXT PRIMARY KEY,        -- a finished local day, YYYY-MM-DD
            study_secs INTEGER NOT NULL, -- as rules/labels.rs labeled it; every row goes when a rule changes
            work_secs INTEGER NOT NULL
        );
        -- the first day recorded time counts toward the streak; earlier days keep their focus blocks
        INSERT OR IGNORE INTO setting (key, value) VALUES ('auto_since', date('now', 'localtime'));",
    )?;
    for (done, step) in steps.iter().enumerate().skip(version(conn)? as usize) {
        let tx = conn.unchecked_transaction()?; // undone when dropped, if the step fails
        tx.execute_batch(step)?;
        tx.pragma_update(None, "user_version", done as i64 + 1)?;
        tx.commit()?;
    }
    Ok(())
}

/// What turns each version of the database into the next. Add to the end; never change one that has shipped.
const STEPS: [&str; 7] = [
    "ALTER TABLE session ADD COLUMN label TEXT",
    "ALTER TABLE session ADD COLUMN task_id INTEGER REFERENCES task(id) ON DELETE SET NULL",
    // set when the user deletes an imported task: the row stays, so the next sync cannot bring it back
    "ALTER TABLE task ADD COLUMN hidden_at TEXT",
    // from the focus-block timer, which is gone
    "DROP TABLE IF EXISTS preset",
    // Life as a mode (SQLite cannot edit a CHECK, so both tables are made again), a task's page, the cards, and
    // the built-in lists that follow docs/labeling.md: a finished day with a site whose label changed with them
    // is counted again
    "CREATE TABLE new_declaration (
        id INTEGER PRIMARY KEY,
        started_at TEXT NOT NULL, -- UTC timestamp
        ended_at TEXT,            -- NULL while it is in force
        mode TEXT NOT NULL CHECK (mode IN ('study', 'work', 'relax', 'life'))
    );
    INSERT INTO new_declaration (id, started_at, ended_at, mode) SELECT id, started_at, ended_at, mode FROM mode_declaration;
    DROP TABLE mode_declaration;
    ALTER TABLE new_declaration RENAME TO mode_declaration;
    CREATE TABLE new_rule (
        key TEXT PRIMARY KEY,     -- a site, or an app's bundle ID (its name if it has none), in lower case
        name TEXT NOT NULL,       -- as shown to the user
        mode TEXT CHECK (mode IN ('study', 'work', 'relax', 'life', 'private')), -- NULL: asked, not answered yet
        asked_at TEXT             -- when the pet brought it up; NULL if the user answered unasked
    );
    INSERT INTO new_rule (key, name, mode, asked_at) SELECT key, name, mode, asked_at FROM app_rule ORDER BY rowid;
    DROP TABLE app_rule;
    ALTER TABLE new_rule RENAME TO app_rule;
    ALTER TABLE task ADD COLUMN url TEXT; -- its page at the source, always https
    CREATE TABLE card (
        id INTEGER PRIMARY KEY,
        key TEXT NOT NULL UNIQUE,   -- 'due:42:2026-12-31': one card per reason
        kind TEXT NOT NULL CHECK (kind IN ('tasks', 'due', 'submitted', 'page')),
        about TEXT,                 -- a task's id, or the page's activity_span id
        show_at TEXT NOT NULL,      -- moved by \"Remind me later\"
        answer TEXT,                -- NULL while it waits
        closed_at TEXT              -- answered, or its reason is gone
    );
    WITH changed (site) AS (VALUES
        ('linkedin.com'), ('reddit.com'), ('meet.google.com'), ('zoom.us'), ('webex.com'), ('booking.com'), ('expedia.com'),
        ('kayak.com'), ('airbnb.com'), ('instacart.com'), ('doordash.com'), ('ubereats.com'), ('grubhub.com'), ('leetcode.com'),
        ('neetcode.io'), ('devpost.com'), ('ratemyprofessors.com'), ('ebay.com'), ('etsy.com'))
    DELETE FROM day_total WHERE day IN (
        SELECT date(started_at, 'localtime') FROM activity_span JOIN changed ON '.' || domain LIKE '%.' || site)",
    // when the card first opened by itself: it does so once, and sits in the notch from then on, also after a restart
    "ALTER TABLE card ADD COLUMN opened_at TEXT",
    // the classifier's answer about a page, saved with it, so neither a new model file nor none at all changes a past
    // day; and the user's fixes. No saved day total changes here: no old page has a guess
    "ALTER TABLE activity_span ADD COLUMN guess TEXT CHECK (guess IN ('study', 'work', 'relax', 'life')); -- NULL: not asked
    ALTER TABLE activity_span ADD COLUMN sure REAL;  -- from 0 to 1; NULL with a guess: from the author's own site lists
    ALTER TABLE activity_span ADD COLUMN least REAL; -- how sure the model had to be then; below it the page is unknown
    CREATE TABLE mode_fix (
        id INTEGER PRIMARY KEY,
        domain TEXT NOT NULL,
        title TEXT NOT NULL,
        near TEXT NOT NULL,         -- what was open in the 10 minutes before, as the classifier reads it
        mode TEXT NOT NULL CHECK (mode IN ('study', 'work', 'relax', 'life')),
        fixed_at TEXT NOT NULL,
        test INTEGER NOT NULL DEFAULT 0, -- 1: about the day's random page, so kept out of training (L-4)
        UNIQUE (domain, title)      -- the newest fix wins
    );
    CREATE INDEX activity_span_start ON activity_span (started_at); -- for the 10 minutes before a page
    CREATE INDEX app_span_start ON app_span (started_at);
    CREATE INDEX activity_span_page ON activity_span (domain, title) -- for a page's other stretches",
];

fn version(conn: &Connection) -> rusqlite::Result<i64> {
    conn.query_row("PRAGMA user_version", [], |r| r.get(0))
}

const NEWER: &str = "pet.db was made by a newer Pet Agent";

/// Opens pet.db and brings it up to date. A file from an older version is first copied beside itself,
/// as pet.db.v3 for version 3; if that copy cannot be made, the file is left as it was. A file from a
/// newer version is refused before anything is written to it.
pub(crate) fn open(path: &Path) -> Result<Connection, Box<dyn std::error::Error>> {
    let existed = path.exists();
    let conn = Connection::open(path)?;
    conn.execute_batch("PRAGMA secure_delete = ON")?; // a deleted name must not stay in the file's free space
    let version = version(&conn)?;
    if version > STEPS.len() as i64 {
        return Err(NEWER.into());
    }
    if existed && version < STEPS.len() as i64 {
        copy_beside(&conn, path, &format!("v{version}"))?;
    }
    init_db(&conn)?;
    Ok(conn)
}

/// Copies the open database at `path` beside itself, as pet.db.v3 for the `ending` "v3".
pub(crate) fn copy_beside(conn: &Connection, path: &Path, ending: &str) -> Result<(), Box<dyn std::error::Error>> {
    let (copy, part) = (path.with_extension(format!("db.{ending}")), path.with_extension("db.part"));
    // SQLite makes the copy, so work a crash left in the journal is in it; the rename keeps an
    // older good copy until the new one is whole
    let _ = std::fs::remove_file(&part);
    let made = || -> Result<(), Box<dyn std::error::Error>> {
        conn.execute("VACUUM main INTO ?1", [part.to_str().ok_or("the data folder's name is not valid text")?])?;
        Ok(std::fs::rename(&part, &copy)?)
    };
    made().inspect_err(|_| drop(std::fs::remove_file(&part))) // what a full disk left of it
}

/// What the user is told when `open` fails. The error itself goes to the log only: it can hold SQL.
pub(crate) fn open_failed_text(error: &dyn std::error::Error, file: &Path) -> String {
    let what = if error.to_string() == NEWER {
        "It was made by a newer Pet Agent. Install the newest Pet Agent, then open it again."
    } else {
        "It could not be opened, or could not be updated for this version. Check that your disk is not full, then open Pet Agent again."
    };
    // an upgrade that failed partway keeps the steps before it, so the file may have changed, but no row is lost
    let has_data = std::fs::metadata(file).is_ok_and(|f| f.is_file() && f.len() > 0);
    let place = if has_data { "Your data is still in this file:" } else { "Pet Agent keeps your data in this file:" };
    format!("{what}\n\n{place}\n{}", file.display())
}

/// Finished days since the switch that have something noted and no saved total yet, oldest first.
/// A day with a span that was still growing two minutes ago is listed again: work that runs past
/// midnight in one app belongs to the day it began, and that day's total has to follow it until it stops.
pub(crate) fn days_to_total(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    conn.prepare(
        "SELECT DISTINCT date(started_at, 'localtime') AS d
         FROM (SELECT started_at, ended_at FROM app_span UNION ALL SELECT started_at, ended_at FROM activity_span)
         WHERE d >= (SELECT value FROM setting WHERE key = 'auto_since') AND d < date('now', 'localtime')
           AND (d NOT IN (SELECT day FROM day_total) OR unixepoch(ended_at) > unixepoch('now') - 120)
         ORDER BY 1",
    )?
    .query_map([], |r| r.get(0))?
    .collect()
}

/// Saves one finished day from label_day's `totals` (seconds per mode). A day with no Study or Work
/// is saved too, as zeros, so it is not labeled again.
pub(crate) fn save_day_total(conn: &Connection, day: &str, totals: &Value) -> rusqlite::Result<()> {
    let secs = |mode: &str| totals[mode].as_f64().unwrap_or(0.0) as i64;
    conn.execute(
        "INSERT OR REPLACE INTO day_total (day, study_secs, work_secs) VALUES (?1, ?2, ?3)",
        (day, secs("study"), secs("work")),
    )?;
    Ok(())
}

/// What rules/streaks.rs and the heatmap need: recorded minutes per local day, each day's larger
/// mode, today's date, the threshold. A day before the switch has its focus blocks, as Study; a
/// finished day since has its row in day_total; today is `today_totals`, label_day's totals for it.
// ponytail: a block or a span that runs past midnight counts wholly toward the day it started.
pub(crate) fn streak_input(conn: &Connection, today_totals: &Value) -> rusqlite::Result<Value> {
    let (mut minutes, mut modes) = (serde_json::Map::new(), serde_json::Map::new());
    let mut stmt = conn.prepare(
        "SELECT date(started_at, 'localtime'), sum(unixepoch(ended_at) - unixepoch(started_at)) / 60.0, 'study'
         FROM session
         WHERE ended_at IS NOT NULL AND date(started_at, 'localtime') < (SELECT value FROM setting WHERE key = 'auto_since')
         GROUP BY 1
         UNION ALL
         SELECT day, (study_secs + work_secs) / 60.0, iif(work_secs > study_secs, 'work', 'study')
         FROM day_total
         WHERE day >= (SELECT value FROM setting WHERE key = 'auto_since') AND day < date('now', 'localtime')
           AND study_secs + work_secs > 0",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let day: String = row.get(0)?;
        minutes.insert(day.clone(), json!(row.get::<_, f64>(1)?));
        modes.insert(day, json!(row.get::<_, String>(2)?));
    }
    let today: String = conn.query_row("SELECT date('now', 'localtime')", [], |r| r.get(0))?;
    // as_f64: a block still running reaches label_day as a float time
    let secs = |mode: &str| today_totals[mode].as_f64().unwrap_or(0.0);
    if secs("study") + secs("work") > 0.0 {
        minutes.insert(today.clone(), json!((secs("study") + secs("work")) / 60.0));
        modes.insert(today.clone(), json!(if secs("work") > secs("study") { "work" } else { "study" }));
    }
    let threshold: Option<f64> = conn
        .query_row("SELECT value FROM setting WHERE key = 'streak_threshold_min'", [], |r| r.get(0))
        .optional()?;
    Ok(json!({ "minutes": minutes, "modes": modes, "today": today, "threshold": threshold.unwrap_or(25.0) }))
}

/// Held for a whole sync, so two never overlap and a feed is not changed in the middle of one.
#[derive(Default)]
pub(crate) struct Syncing(pub(crate) Mutex<()>);

pub(crate) fn setting(conn: &Connection, key: &str) -> rusqlite::Result<Option<String>> {
    conn.query_row("SELECT value FROM setting WHERE key = ?1", [key], |r| r.get(0)).optional()
}

/// Where pet.db lives; google_client.json sits beside it.
pub(crate) struct DataDir(pub(crate) PathBuf);

#[cfg(test)]
mod tests {
    use super::*;

    /// Every row of every table, as text, without `preset`.
    fn rows(conn: &Connection) -> Vec<String> {
        let tables: Vec<String> = conn
            .prepare("SELECT name FROM sqlite_schema WHERE type = 'table' AND name <> 'preset' ORDER BY name").unwrap()
            .query_map([], |r| r.get(0)).unwrap()
            .collect::<rusqlite::Result<_>>().unwrap();
        let mut all = vec![];
        for table in tables {
            let mut stmt = conn.prepare(&format!("SELECT * FROM {table} ORDER BY rowid")).unwrap();
            let columns = stmt.column_count();
            let mut found = stmt.query([]).unwrap();
            while let Some(row) = found.next().unwrap() {
                let values: Vec<rusqlite::types::Value> = (0..columns).map(|i| row.get(i).unwrap()).collect();
                all.push(format!("{table} {values:?}"));
            }
        }
        all
    }

    fn has_preset(conn: &Connection) -> bool {
        conn.query_row("SELECT count(*) FROM sqlite_schema WHERE name = 'preset'", [], |r| r.get::<_, i64>(0)).unwrap() > 0
    }

    /// Each table as it was made, without its line breaks.
    fn schema(conn: &Connection) -> Vec<String> {
        conn.prepare("SELECT sql FROM sqlite_schema WHERE sql IS NOT NULL ORDER BY name").unwrap()
            .query_map([], |r| r.get::<_, String>(0)).unwrap()
            .map(|sql| sql.unwrap().split_whitespace().collect::<Vec<_>>().join(" "))
            .collect()
    }

    #[test]
    fn a_version_4_file_learns_life_and_recounts_only_the_days_the_new_lists_change() {
        let dir = std::env::temp_dir().join(format!("pet-agent-life-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("pet.db");
        // as Pet Agent made it before this step
        let old = Connection::open(&file).unwrap();
        init_to(&old, &STEPS[..4]).unwrap();
        old.execute_batch(
            "UPDATE setting SET value = '2026-10-01' WHERE key = 'auto_since';
             INSERT INTO mode_declaration VALUES (3, '2026-11-01T10:00:00Z', '2026-11-01T11:00:00Z', 'relax'), (8, '2026-11-02T10:00:00Z', NULL, 'work');
             INSERT INTO app_rule VALUES ('example.com', 'Example', NULL, '2026-11-01T10:00:00Z'), ('com.apple.preview', 'Preview', 'study', NULL);
             INSERT INTO task (title) VALUES ('Lab 1');",
        ).unwrap();
        assert!(old.execute("UPDATE app_rule SET mode = 'life'", []).is_err());
        // one day per site: first those whose label changed, then those it did not change for
        let changed: Vec<&str> = crate::rules::labels::LIFE.iter().copied()
            .chain(["www.linkedin.com", "WWW.Reddit.com", "us02web.zoom.us", "leetcode.com", "neetcode.io", "devpost.com", "www.ratemyprofessors.com", "www.ebay.com", "etsy.com"])
            .collect();
        let same = ["canvas.school.edu", "www.google.com", "github.com", "netflix.com", "notlinkedin.com", "linkedin.com.example.com"];
        let day = |i: usize| (chrono::NaiveDate::from_ymd_opt(2026, 10, 2).unwrap() + chrono::Days::new(i as u64)).to_string();
        for (i, site) in changed.iter().chain(&same).enumerate() {
            old.execute(
                "INSERT INTO activity_span (started_at, ended_at, domain, url, title)
                 SELECT strftime('%Y-%m-%dT%H:%M:%SZ', noon), strftime('%Y-%m-%dT%H:%M:%SZ', noon, '+30 minutes'), ?2, '', ''
                 FROM (SELECT datetime(?1 || ' 12:00:00', 'utc') AS noon)",
                (day(i), site),
            ).unwrap();
            old.execute("INSERT INTO day_total VALUES (?1, 60, 1800)", [day(i)]).unwrap();
        }
        let keep = |rows: Vec<String>| rows.into_iter().filter(|r| !r.starts_with("day_total") && !r.starts_with("task [")).map(|r| r.replace(", Null, Null, Null]", "]")).collect::<Vec<_>>();
        let before = keep(rows(&old));
        drop(old);

        let conn = open(&file).unwrap();
        assert!(version(&conn).unwrap() == 7 && dir.join("pet.db.v4").exists());
        assert_eq!(keep(rows(&conn)), before);
        let fresh = Connection::open_in_memory().unwrap();
        init_db(&fresh).unwrap();
        assert_eq!(schema(&conn), schema(&fresh));
        conn.execute("UPDATE app_rule SET mode = 'life'", []).unwrap();
        conn.execute("UPDATE mode_declaration SET mode = 'life'", []).unwrap();
        assert!(conn.execute("UPDATE app_rule SET mode = 'nap'", []).is_err() && conn.execute("UPDATE mode_declaration SET mode = 'private'", []).is_err());
        let card = "INSERT INTO card (key, kind, show_at) VALUES ('due:1:2026-12-31', 'due', '2026-12-31T20:00:00Z')";
        assert!(conn.execute(card, []).is_ok() && conn.execute(card, []).is_err()); // one card per reason
        // the days that changed wait to be counted again, and LinkedIn's half hour is no longer Work
        assert_eq!(days_to_total(&conn).unwrap(), (0..changed.len()).map(day).collect::<Vec<_>>());
        let kept: i64 = conn.query_row("SELECT count(*) FROM day_total", [], |r| r.get(0)).unwrap();
        assert_eq!(kept as usize, same.len());
        let input = crate::modes::mode_input(&conn, Some(&day(0))).unwrap();
        assert_eq!(crate::rules::labels::label_day(&serde_json::from_value(input).unwrap())["totals"], json!({ "life": 1800 }));
        drop(conn);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_version_3_file_is_copied_then_upgraded_with_every_row_kept() {
        let dir = std::env::temp_dir().join(format!("pet-agent-upgrade-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (file, copy) = (dir.join("pet.db"), dir.join("pet.db.v3"));
        let old = Connection::open(&file).unwrap();
        old.execute_batch(include_str!("../fixtures/v3.sql")).unwrap();
        let before = rows(&old);
        assert!(before.len() == 14 && has_preset(&old) && version(&old).unwrap() == 3, "{before:?}");
        drop(old);

        std::fs::write(&copy, "left half written").unwrap(); // replaced by a whole one
        let conn = open(&file).unwrap();
        // every row as it was; a task has one more column, a page three
        let after: Vec<String> = before.iter().map(|r| match r.split_once(' ').unwrap().0 {
            "task" => r.replace(']', ", Null]"),
            "activity_span" => r.replace(']', ", Null, Null, Null]"),
            _ => r.clone(),
        }).collect();
        assert_eq!((rows(&conn), has_preset(&conn), version(&conn).unwrap()), (after.clone(), false, 7));
        let fresh = Connection::open_in_memory().unwrap();
        init_db(&fresh).unwrap();
        assert_eq!(schema(&conn), schema(&fresh));
        let kept = Connection::open(&copy).unwrap();
        assert_eq!((rows(&kept), has_preset(&kept), version(&kept).unwrap()), (before.clone(), true, 3));
        drop((conn, kept));

        // up to date: opened again with no new copy, and the same for a new file
        std::fs::remove_file(&copy).unwrap();
        assert_eq!(rows(&open(&file).unwrap()), after);
        assert_eq!(version(&open(&dir.join("new.db")).unwrap()).unwrap(), 7);
        let mut names: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|f| f.unwrap().file_name()).collect();
        names.sort();
        assert_eq!(names, ["new.db", "pet.db"]);

        // no copy, no upgrade
        let old = Connection::open(dir.join("old.db")).unwrap();
        old.execute_batch(include_str!("../fixtures/v3.sql")).unwrap();
        std::fs::create_dir(dir.join("old.db.v3")).unwrap(); // in the copy's way
        assert!(open(&dir.join("old.db")).is_err());
        assert!(version(&old).unwrap() == 3 && has_preset(&old));
        drop(old);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn every_older_version_learns_about_guesses_and_no_day_total_goes() {
        let fresh = Connection::open_in_memory().unwrap();
        init_db(&fresh).unwrap();
        for from in [4, 5, 6] {
            let conn = Connection::open_in_memory().unwrap();
            init_to(&conn, &STEPS[..from]).unwrap();
            conn.execute_batch(
                "INSERT INTO activity_span (started_at, ended_at, domain, url, title) VALUES
                     ('2026-11-01T10:00:00Z', '2026-11-01T10:30:00Z', 'github.com', '', 'Repo'), ('2026-11-02T10:00:00Z', '2026-11-02T10:30:00Z', 'example.com', '', '');
                 INSERT INTO app_span (started_at, ended_at, app) VALUES ('2026-11-01T10:00:00Z', '2026-11-01T10:30:00Z', 'Preview');
                 INSERT INTO app_rule (key, name, mode) VALUES ('example.com', 'Example', 'study');
                 INSERT INTO day_total VALUES ('2026-11-01', 60, 1800), ('2026-11-02', 1800, 0);",
            ).unwrap();
            let before = rows(&conn);
            init_db(&conn).unwrap();
            let after: Vec<String> = rows(&conn).into_iter().map(|r| if r.starts_with("activity_span") { r.replace(", Null, Null, Null]", "]") } else { r }).collect();
            assert_eq!((after, version(&conn).unwrap(), schema(&conn)), (before, 7, schema(&fresh)), "{from}");
            // a page from before has no guess; only a mode can be one
            assert!(conn.query_row("SELECT count(*) FROM activity_span WHERE guess IS NULL AND sure IS NULL", [], |r| r.get::<_, i64>(0)).unwrap() == 2);
            assert!(conn.execute("UPDATE activity_span SET guess = 'private'", []).is_err() && conn.execute("UPDATE activity_span SET guess = 'life'", []).is_ok());
            assert!(conn.execute("INSERT INTO mode_fix (domain, title, near, mode, fixed_at) VALUES ('a', 'b', '', 'private', '')", []).is_err());
        }
    }

    #[test]
    fn a_file_from_a_newer_app_is_refused_and_left_unchanged() {
        let dir = std::env::temp_dir().join(format!("pet-agent-newer-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("pet.db");
        let newer = Connection::open(&file).unwrap();
        newer.execute_batch(include_str!("../fixtures/v3.sql")).unwrap();
        newer.pragma_update(None, "user_version", STEPS.len() as i64 + 1).unwrap();
        drop(newer);
        let before = std::fs::read(&file).unwrap();

        let error = open(&file).unwrap_err();
        assert!(open_failed_text(&*error, &file).contains("made by a newer Pet Agent"));
        assert!(std::fs::read(&file).unwrap() == before);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1); // no copy, no journal

        // any other failure has its own words
        std::fs::write(&file, "not a database, and long enough for SQLite to look at it. ".repeat(20)).unwrap();
        let text = open_failed_text(&*open(&file).unwrap_err(), &file);
        assert!(text.contains("could not be opened") && text.contains("is still in this file"), "{text}");
        // no file, no data to speak of
        std::fs::remove_file(&file).unwrap();
        assert!(!open_failed_text(&rusqlite::Error::InvalidQuery, &file).contains("still"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_site_made_private_is_gone_from_the_bytes_of_the_file() {
        let dir = std::env::temp_dir().join(format!("pet-agent-private-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("pet.db");
        let conn = open(&file).unwrap();
        for i in 0..900 {
            let (url, title) = if i % 3 == 0 { ("https://bank.example/", "secretword") } else { ("https://github.com/", "Repo") };
            crate::browser::record_page(&conn, None, &format!("{url}{i}"), &format!("{title} {i}"), 1_798_000_000 + i * 10).unwrap();
        }
        crate::modes::save_fix(&conn, 1, "life", false).unwrap();
        crate::modes::save_fix(&conn, 2, "work", false).unwrap(); // the first is in its `near`
        let found = || std::fs::read(&file).unwrap().windows(10).filter(|w| w == b"secretword").count();
        assert!(found() > 300);
        crate::modes::set_rule(&conn, "bank.example", "Bank", "private").unwrap();
        assert_eq!(found(), 0);
        drop(conn);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_step_that_fails_leaves_the_version_before_it() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(include_str!("../fixtures/v3.sql")).unwrap();
        // version 1, but with step 3's column there already: step 2 goes through and step 3 cannot
        conn.execute_batch("ALTER TABLE session DROP COLUMN task_id; PRAGMA user_version = 1;").unwrap();
        let before = rows(&conn).len();
        assert!(init_db(&conn).is_err());
        assert!(conn.is_autocommit() && version(&conn).unwrap() == 2);
        assert!(rows(&conn).len() == before && has_preset(&conn));
    }
}
