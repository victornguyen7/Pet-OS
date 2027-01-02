//! Study Pet's history, brought in once, when the user asks for it in Settings. Study Pet's own file is only ever read:
//! it is copied first, with the journal a crash may have left beside it, and only the copy is opened. What happens where
//! both apps have something is in docs/architecture.md, "Moving the history".

use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rusqlite::{Connection, OptionalExtension, Params};
use serde_json::{json, Map, Value};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::classifier::{model, Model, Own};
use crate::db::{copy_beside, init_db, lock, setting, DataDir, Db};
use crate::monitor::PRIVATE_APPS;
use crate::rules::labels::mixed_site;

/// The setting that says it is done, with what was brought in.
const DONE: &str = "study_pet";
/// The copy that is read, beside pet.db, and what SQLite may have beside it.
const COPY: &str = "pet.db.import";
const PARTS: [&str; 3] = ["", "-journal", "-wal"];

const ALREADY: &str = "Study Pet's history is already in Pet Agent.";
const BUSY: &str = "It is being brought in already.";
const OPEN: &str = "Study Pet is open, or another program is using its history. Quit Study Pet, then try again.";
const MISSING: &str = "There is no Study Pet history on this Mac.";
const LOCKED: &str = "Pet Agent may not read Study Pet's history. If macOS asked and you did not allow it, allow it in System Settings, Privacy & Security, then try again.";
const UNREADABLE: &str = "Study Pet's history could not be copied. Check that your disk is not full, then try again.";
const DAMAGED: &str = "Study Pet's history is damaged, so nothing was taken from it.";
const UNKNOWN: &str = "Study Pet's history is from a version that Pet Agent does not know.";
/// Study Pet's tables that are read here, in the order in which its versions got them. None was ever taken away.
const TABLES: [&str; 10] = [
    "session", "setting", "task", "task_source_link", "activity_span", "app_span", "mode_declaration", "app_rule", "audio_span", "day_total",
];
const FAILED: &str = "Nothing was changed in Pet Agent. Check that your disk is not full, then try again.";

fn beside(file: &Path, end: &str) -> PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push(end);
    name.into()
}

/// Whether any program has the file open, as Study Pet has all the time it runs. macOS looks for it, so this also finds a
/// Study Pet that was not started as an app. "Could not tell" counts as open.
fn in_use(file: &Path) -> bool {
    use std::{ffi::{c_char, c_void, CString}, os::unix::ffi::OsStrExt};
    extern "C" {
        fn proc_listpidspath(kind: u32, info: u32, path: *const c_char, flags: u32, pids: *mut c_void, size: i32) -> i32;
    }
    let Ok(path) = CString::new(file.as_os_str().as_bytes()) else { return true };
    let mut pids = [0i32; 16];
    // PROC_ALL_PIDS, and PROC_LISTPIDSPATH_EXCLUDE_EVTONLY: not those that only wait for changes, such as Spotlight
    unsafe { proc_listpidspath(1, 0, path.as_ptr(), 2, pids.as_mut_ptr().cast(), size_of_val(&pids) as i32) != 0 }
}

/// Removes the copy, which has Study Pet's names in it. Also called at the start, after a crash in the middle.
pub(crate) fn forget_copy(dir: &Path) {
    for end in PARTS.into_iter().chain(["-shm"]) {
        let _ = fs::remove_file(beside(&dir.join(COPY), end));
    }
    let _ = fs::remove_file(dir.join("pet.db.part")); // from copy_beside in db.rs
}

/// What to tell the user when the copy cannot be used: SQLite knows whether it was the disk.
fn words(e: rusqlite::Error) -> &'static str {
    use rusqlite::ErrorCode::{CannotOpen, DiskFull, ReadOnly, SystemIoFailure};
    match e.sqlite_error_code() {
        Some(CannotOpen | DiskFull | ReadOnly | SystemIoFailure) => UNREADABLE,
        _ => DAMAGED,
    }
}

/// On how many days Study Pet has something, and how many rows of each table could not be understood.
type Found = (i64, Map<String, Value>);

/// Copies Study Pet's file and brings the copy up to date with the same steps as any older pet.db.
fn read(from: &Path, copy: &Path) -> Result<Found, &'static str> {
    match fs::metadata(from) {
        Err(e) if e.kind() == ErrorKind::PermissionDenied => return Err(LOCKED),
        Ok(file) if file.is_file() => {}
        _ => return Err(MISSING),
    }
    let state = || PARTS.map(|end| fs::metadata(beside(from, end)).ok().map(|f| (f.len(), f.modified().ok())));
    let before = state();
    if in_use(from) {
        return Err(OPEN);
    }
    for end in PARTS {
        match fs::File::open(beside(from, end)) {
            Err(e) if e.kind() == ErrorKind::NotFound && !end.is_empty() => continue,
            Err(e) if e.kind() == ErrorKind::PermissionDenied => return Err(LOCKED),
            _ => {}
        }
        fs::copy(beside(from, end), beside(copy, end)).map_err(|_| UNREADABLE)?;
    }
    if in_use(from) || state() != before {
        return Err(OPEN); // opened meanwhile: the copy may be half old and half new
    }
    let conn = Connection::open(copy).map_err(words)?;
    let whole: String = conn.query_row("PRAGMA integrity_check(1)", [], |r| r.get(0)).map_err(words)?;
    let there = TABLES.map(|table| conn.table_exists(None, table));
    // a table of a later version without one of an earlier was not made by Study Pet
    if whole != "ok" || !matches!(there[..2], [Ok(true), Ok(true)]) || there.windows(2).any(|pair| matches!(pair, [Ok(false), Ok(true)] | [_, Err(_)])) {
        return Err(DAMAGED);
    }
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).map_err(words)?;
    if !(0..=3).contains(&version) {
        return Err(UNKNOWN);
    }
    bring_up_to_date(&conn).and_then(|found| Ok((found, lacks_a_column(&conn)?))).map_err(words).and_then(|(found, lacks)| if lacks { Err(DAMAGED) } else { Ok(found) })
}

/// Whether a column is not there that every file of this version has.
fn lacks_a_column(conn: &Connection) -> rusqlite::Result<bool> {
    let columns = |conn: &Connection| -> rusqlite::Result<BTreeSet<String>> {
        conn.prepare("SELECT s.name || '.' || c.name FROM sqlite_schema s JOIN pragma_table_info(s.name) c WHERE s.type = 'table'")?.query_map([], |r| r.get(0))?.collect()
    };
    let new = Connection::open_in_memory()?;
    init_db(&new)?;
    Ok(!columns(&new)?.is_subset(&columns(conn)?))
}

/// Gives every time the form "2026-10-05T14:00:00Z". Study Pet's first timer (October 3 to 13, 2026) wrote the same with
/// "+00:00" at the end. A row with any other time is not guessed at: it stays out. Returns how many, by table.
fn read_times(tx: &Connection) -> rusqlite::Result<Map<String, Value>> {
    let mut unread = Map::new();
    for table in ["app_span", "activity_span", "audio_span", "mode_declaration", "session"] {
        // SQLite also takes "now", "10:00" and February 31: what it makes of a time must be the same again
        let good = |time: &str| format!("coalesce(strftime('%Y-%m-%dT%H:%M:%S', {time}) = substr({time}, 1, 19) AND substr({time}, 20) IN ('Z', '+00:00'), 0)");
        let bad = tx.execute(&format!("DELETE FROM {table} WHERE NOT ({} AND (ended_at IS NULL OR {}))", good("started_at"), good("ended_at")), [])?;
        if bad > 0 {
            unread.insert(table.into(), json!(bad));
        }
        tx.execute(
            &format!("UPDATE {table} SET started_at = substr(started_at, 1, 19) || 'Z', ended_at = substr(ended_at, 1, 19) || 'Z' WHERE started_at LIKE '%+00:00' OR ended_at LIKE '%+00:00'"),
            [],
        )?;
    }
    Ok(unread)
}

fn bring_up_to_date(conn: &Connection) -> rusqlite::Result<Found> {
    init_db(conn)?;
    let tx = conn.unchecked_transaction()?;
    let unread = read_times(&tx)?;
    let titles: Vec<(i64, String)> = tx.prepare("SELECT id, title FROM activity_span")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    for (id, title) in titles {
        let kept = crate::browser::one_space(&title);
        if kept != title {
            tx.execute("UPDATE activity_span SET title = ?1 WHERE id = ?2", (kept, id))?;
        }
    }
    // "Right now I'm ..." left on when Study Pet was quit says nothing about the time after it
    crate::modes::expire(&tx)?;
    tx.execute(
        "UPDATE mode_declaration SET ended_at = max(started_at, coalesce((SELECT max(ended_at) FROM (SELECT ended_at FROM app_span UNION ALL SELECT ended_at FROM activity_span)), started_at))
         WHERE ended_at IS NULL",
        [],
    )?;
    tx.commit()?;
    let days = conn.query_row(
        "SELECT count(*) FROM (SELECT date(started_at, 'localtime') FROM app_span UNION SELECT date(started_at, 'localtime') FROM activity_span UNION SELECT date(started_at, 'localtime') FROM session)",
        [],
        |r| r.get(0),
    )?;
    Ok((days, unread))
}

// ---- Times, as (start, end) in epoch seconds ----

type Times = Vec<(i64, i64)>;

/// What `from` covers, in order and without overlaps.
fn times(conn: &Connection, from: &str, with: impl Params) -> rusqlite::Result<Times> {
    let mut all: Times = conn
        .prepare(&format!("SELECT unixepoch(started_at), unixepoch(coalesce(ended_at, 'now')) FROM {from}"))?
        .query_map(with, |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    all.retain(|(start, end)| start < end);
    all.sort();
    let mut out = Times::new();
    for (start, end) in all {
        match out.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => out.push((start, end)),
        }
    }
    Ok(out)
}

/// The ones in `busy` that share time with a stretch.
fn shared((start, end): (i64, i64), busy: &Times) -> &[(i64, i64)] {
    let from = busy.partition_point(|b| b.1 <= start);
    let to = busy.partition_point(|b| b.0 < end);
    if from < to { &busy[from..to] } else { &[] }
}

/// What is left of a stretch without the time in `busy`.
fn without((mut start, end): (i64, i64), busy: &Times) -> Times {
    let mut out = Times::new();
    for &(from, to) in shared((start, end), busy) {
        if start < from {
            out.push((start, from));
        }
        start = to;
    }
    if start < end {
        out.push((start, end));
    }
    out
}

// ---- Joining the two histories. `old` is the copy of Study Pet's, attached to the connection ----

/// Brings in the rows of one table, without the time that is in `busy`: no minute is there twice. `columns` are those after
/// the times, `picked` is what they become, and ?1 is the keys of everything Private. The rows keep their order below
/// Pet Agent's own, in numbers below 0, because the newest row has to be Pet Agent's. Returns the days on which one was cut.
fn bring(tx: &Connection, table: &str, columns: &str, picked: &str, keep: &str, private: &str, busy: &Times) -> rusqlite::Result<BTreeSet<String>> {
    let all: Vec<(i64, i64, i64)> = tx
        .prepare(&format!("SELECT id, unixepoch(started_at), unixepoch(ended_at) FROM old.{table} ORDER BY id"))?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let shift = all.last().map_or(0, |last| last.0) + 1;
    let cut: Vec<&(i64, i64, i64)> = all.iter().filter(|(_, start, end)| !shared((*start, *end), busy).is_empty()).collect();
    let ids: Vec<i64> = cut.iter().map(|row| row.0).collect();
    tx.execute(
        &format!(
            "INSERT INTO main.{table} (id, started_at, ended_at{columns}) SELECT id - ?2, started_at, ended_at{picked} FROM old.{table}
             WHERE {keep} AND id NOT IN (SELECT value FROM json_each(?3)) ORDER BY id"
        ),
        (private, shift, json!(ids).to_string()),
    )?;
    let at = |secs: &str| format!("strftime('%Y-%m-%dT%H:%M:%SZ', {secs}, 'unixepoch')");
    let mut piece = tx.prepare(&format!(
        "INSERT INTO main.{table} (id, started_at, ended_at{columns}) SELECT ?2, {}, {}{picked} FROM old.{table} WHERE {keep} AND id = ?5",
        at("?3"),
        at("?4")
    ))?;
    let mut day = tx.prepare("SELECT date(?1, 'unixepoch', 'localtime')")?;
    let (mut next, mut days) = (all.first().map_or(0, |first| first.0) - shift, BTreeSet::new());
    for &(id, start, end) in cut {
        days.insert(day.query_row([start], |r| r.get(0))?);
        for (start, end) in without((start, end), busy) {
            next -= 1;
            piece.execute((private, next, start, end, id))?;
            days.insert(day.query_row([start], |r| r.get(0))?);
        }
    }
    Ok(days)
}

/// Joins the tasks: the same one in both apps stays Pet Agent's. Returns how many are new.
fn bring_tasks(tx: &Connection) -> rusqlite::Result<usize> {
    let ids = |sql: &str| -> rusqlite::Result<Vec<i64>> { tx.prepare(sql)?.query_map([], |r| r.get(0))?.collect() };
    let last: i64 = tx.query_row("SELECT coalesce(max(id), 0) FROM main.task", [], |r| r.get(0))?;
    let shift = last - ids("SELECT coalesce(min(id), 1) FROM old.task")?[0] + 1;
    let (mut taken, mut new) = (Vec::new(), 0);
    for old in ids("SELECT id FROM old.task ORDER BY id")? {
        let same: Option<i64> = tx
            .prepare_cached(
                "SELECT l.task_id FROM main.task_source_link l JOIN old.task_source_link o ON o.source = l.source AND o.source_uid = l.source_uid WHERE o.task_id = ?1
                 UNION ALL
                 -- typed twice: the same words, course and due time. Without a due time only if both are still to do, or
                 -- last month's \"Laundry\" would tick off today's
                 SELECT t.id FROM main.task t JOIN old.task o ON o.id = ?1 AND lower(t.title) = lower(o.title) AND t.course IS o.course AND t.due_at IS o.due_at AND t.due_date IS o.due_date
                 WHERE t.id <= ?2 AND t.id NOT IN (SELECT value FROM json_each(?3)) AND (coalesce(o.due_at, o.due_date) IS NOT NULL OR t.status = 'todo' AND o.status = 'todo')
                   AND NOT EXISTS (SELECT 1 FROM main.task_source_link WHERE task_id = t.id) AND NOT EXISTS (SELECT 1 FROM old.task_source_link WHERE task_id = o.id)
                 ORDER BY 1 LIMIT 1",
            )?
            .query_row((old, last, json!(taken).to_string()), |r| r.get(0))
            .optional()?;
        let id = same.unwrap_or(old + shift);
        if same.is_some() {
            taken.push(id);
            // done or deleted in one of them is done or deleted
            tx.execute(
                "UPDATE main.task SET done_at = iif(task.status = 'done', task.done_at, o.done_at), status = iif(o.status = 'done', 'done', task.status), hidden_at = coalesce(task.hidden_at, o.hidden_at),
                     estimate_min = coalesce(task.estimate_min, o.estimate_min), planned_for = coalesce(task.planned_for, o.planned_for),
                     reminded_at = coalesce(task.reminded_at, o.reminded_at), created_at = min(task.created_at, o.created_at)
                 FROM old.task o WHERE o.id = ?1 AND task.id = ?2",
                (old, id),
            )?;
        } else {
            // overdue already: no card asks "Did you submit it?" (asked_since_due in tasks.rs), or old ones would come for hours
            new += tx.execute(
                "INSERT INTO main.task (id, title, course, due_at, due_date, estimate_min, status, done_at, planned_for, created_at, reminded_at, hidden_at)
                 SELECT ?2, title, course, due_at, due_date, estimate_min, status, done_at, planned_for, created_at,
                     iif(julianday(coalesce(due_at, datetime(due_date, '+1 day', 'utc'))) <= julianday('now'), strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), reminded_at), hidden_at
                 FROM old.task WHERE id = ?1",
                (old, id),
            )?;
        }
        // with its number at the source, so the first sync meets this row
        tx.execute(
            "INSERT OR IGNORE INTO main.task_source_link (task_id, source, source_uid, last_seen_at, removed_at)
             SELECT ?2, source, source_uid, last_seen_at, removed_at FROM old.task_source_link WHERE task_id = ?1",
            (old, id),
        )?;
        tx.execute(
            "INSERT INTO main.session (started_at, ended_at, planned_min, break_min, label, task_id)
             SELECT started_at, ended_at, planned_min, break_min, label, ?2 FROM old.session WHERE task_id = ?1",
            (old, id),
        )?;
    }
    tx.execute(
        "INSERT INTO main.session (started_at, ended_at, planned_min, break_min, label) SELECT started_at, ended_at, planned_min, break_min, label FROM old.session
         WHERE task_id IS NULL OR task_id NOT IN (SELECT id FROM old.task)",
        [],
    )?;
    Ok(new)
}

/// "Right now I'm ..." from Study Pet counts where Study Pet noted something, and never against the same in Pet Agent.
fn bring_declarations(tx: &Connection) -> rusqlite::Result<()> {
    let noted = times(tx, "(SELECT started_at, ended_at FROM main.app_span WHERE id > 0 UNION ALL SELECT started_at, ended_at FROM main.activity_span WHERE id > 0)", [])?;
    let declared = times(tx, "main.mode_declaration", [])?;
    let all: Vec<(i64, i64, String)> = tx
        .prepare("SELECT unixepoch(started_at), unixepoch(ended_at), mode FROM old.mode_declaration ORDER BY id")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (start, end, mode) in all {
        let parts = if shared((start, end), &noted).is_empty() {
            vec![(start, end)]
        } else {
            let here = "started_at < strftime('%Y-%m-%dT%H:%M:%SZ', ?2, 'unixepoch') AND started_at > strftime('%Y-%m-%dT%H:%M:%SZ', ?1 - 86400, 'unixepoch')";
            let there = times(tx, &format!("(SELECT started_at, ended_at FROM old.app_span WHERE {here} UNION ALL SELECT started_at, ended_at FROM old.activity_span WHERE {here})"), (start, end))?;
            shared((start, end), &there).iter().map(|(from, to)| (start.max(*from), end.min(*to))).collect()
        };
        for (start, end) in parts.into_iter().flat_map(|part| without(part, &declared)) {
            tx.execute(
                "INSERT INTO main.mode_declaration (started_at, ended_at, mode) VALUES (strftime('%Y-%m-%dT%H:%M:%SZ', ?1, 'unixepoch'), strftime('%Y-%m-%dT%H:%M:%SZ', ?2, 'unixepoch'), ?3)",
                (start, end, &mode),
            )?;
        }
    }
    Ok(())
}

const DAY: &str = "date(started_at, 'localtime')";
const APP_KEY: &str = "lower(coalesce(bundle_id, app))"; // as in rules/labels.rs

/// How many of each came in. `mixed`: Study Pet's answers about mixed sites, which did not.
struct Joined {
    tasks: usize,
    answers: usize,
    mixed: usize,
}

/// Everything, inside the caller's transaction.
fn join(tx: &Connection, model: Option<&Model>) -> rusqlite::Result<Joined> {
    // one left on in Pet Agent on an earlier day would count until now, and keep Study Pet's since then out
    crate::modes::expire(tx)?;
    let texts = |sql: &str, with: &str| -> rusqlite::Result<BTreeSet<String>> { tx.prepare(sql)?.query_map([with], |r| r.get(0))?.collect() };
    let text = |keys: &BTreeSet<String>| json!(keys).to_string();
    let in_list = "IN (SELECT value FROM json_each(?1))";

    // answers: Pet Agent's stay, Study Pet's fill what has none
    let ours = texts("SELECT r.key FROM main.app_rule r LEFT JOIN old.app_rule o ON o.key = r.key WHERE ?1 = '' AND r.mode IS NOT NULL AND o.mode IS NOT r.mode", "")?;
    // one answer for a mixed site would silence the classifier there. Its pages until now keep the mode, as a guess that
    // does not say how sure, so no later answer makes an old day lower. "Private" always comes in
    let mixed: BTreeSet<String> = texts("SELECT key FROM old.app_rule WHERE ?1 = '' AND mode <> 'private'", "")?
        .into_iter()
        .filter(|key| mixed_site(key) || model.is_some_and(|model| model.own(key) == Some(Own::Mixed)))
        .collect();
    tx.execute(&format!("UPDATE old.activity_span SET guess = (SELECT mode FROM old.app_rule WHERE key = lower(domain)) WHERE lower(domain) {in_list}"), [text(&mixed)])?;
    tx.execute(&format!("DELETE FROM old.app_rule WHERE key {in_list}"), [text(&mixed)])?;
    let theirs = texts("SELECT o.key FROM old.app_rule o LEFT JOIN main.app_rule r ON r.key = o.key WHERE ?1 = '' AND o.mode IS NOT NULL AND r.mode IS NULL", "")?;
    let builtin: BTreeSet<String> = PRIVATE_APPS.iter().map(|app| app.to_lowercase()).collect();

    // the days to count again: those with something in both apps, and those with an app or a page whose label differs
    let days = |history: &str| format!("SELECT {DAY} FROM {history}.app_span WHERE ?1 = '' UNION SELECT {DAY} FROM {history}.activity_span UNION SELECT {DAY} FROM {history}.mode_declaration");
    let named = |history: &str| format!("SELECT {DAY} FROM {history}.app_span WHERE {APP_KEY} {in_list} UNION SELECT {DAY} FROM {history}.activity_span WHERE lower(domain) {in_list}");
    let mut recount: BTreeSet<String> = texts(&days("main"), "")?.intersection(&texts(&days("old"), "")?).cloned().collect();
    recount.extend(texts(&named("main"), &text(&theirs))?);
    recount.extend(texts(&named("old"), &text(&ours.union(&builtin).cloned().collect()))?);
    recount.extend(texts(&format!("SELECT DISTINCT {DAY} FROM old.activity_span a JOIN main.mode_fix f ON ?1 = '' AND f.domain = a.domain AND f.title = a.title"), "")?);

    tx.execute(
        "INSERT INTO main.app_rule (key, name, mode, asked_at) SELECT key, name, mode, asked_at FROM old.app_rule WHERE true
         ON CONFLICT (key) DO UPDATE SET mode = excluded.mode WHERE app_rule.mode IS NULL",
        [],
    )?;
    // the privacy gate, in both directions: Private in either app, unless Pet Agent has another answer, is Private in both
    let mut private = texts("SELECT key FROM main.app_rule WHERE ?1 = '' AND mode = 'private'", "")?;
    for key in theirs.intersection(&private) {
        crate::modes::make_private(tx, key)?;
    }
    private.extend(builtin);
    let private = text(&private);

    let busy = times(tx, "main.app_span", [])?;
    let app = format!(", iif({APP_KEY} {in_list}, 'Private', app), iif({APP_KEY} {in_list}, NULL, bundle_id)");
    // a page is not named for time that Pet Agent calls Private
    let pages = times(tx, "(SELECT started_at, ended_at FROM main.activity_span UNION ALL SELECT started_at, ended_at FROM main.app_span WHERE app = 'Private' AND bundle_id IS NULL)", [])?;
    let sound = times(tx, "main.audio_span", [])?;
    recount.extend(bring(tx, "app_span", ", app, bundle_id", &app, "true", &private, &busy)?);
    recount.extend(bring(tx, "activity_span", ", domain, url, title, guess", ", domain, url, title, guess", &format!("lower(domain) NOT {in_list}"), &private, &pages)?);
    bring(tx, "audio_span", "", "", "?1 <> ''", &private, &sound)?;
    bring_declarations(tx)?;
    let tasks = bring_tasks(tx)?;

    tx.execute_batch(
        "UPDATE main.setting SET value = min(value, (SELECT value FROM old.setting WHERE key = 'auto_since')) WHERE key = 'auto_since';
         INSERT OR IGNORE INTO main.setting (key, value) SELECT key, value FROM old.setting
             WHERE key IN ('streak_threshold_min', 'personality', 'block_drift', 'break_after_min', 'sounds');
         INSERT OR REPLACE INTO main.setting (key, value) SELECT 'hidden_courses', json_group_array(value) FROM (
             SELECT j.value FROM main.setting s, json_each(s.value) j WHERE s.key = 'hidden_courses' AND json_valid(s.value)
             UNION SELECT j.value FROM old.setting s, json_each(s.value) j WHERE s.key = 'hidden_courses' AND json_valid(s.value)) HAVING count(*) > 0;
         INSERT OR IGNORE INTO main.day_total (day, study_secs, work_secs) SELECT day, study_secs, work_secs FROM old.day_total;",
    )?;
    tx.execute(&format!("DELETE FROM main.day_total WHERE day {in_list}"), [text(&recount)])?;
    Ok(Joined { tasks, answers: theirs.len(), mixed: mixed.len() })
}

/// Brings the history at `from` into the pet.db in `dir`, all of it or nothing. The errors are words for the user.
/// Not twice at a time.
fn bring_in(db: &Mutex<Connection>, dir: &Path, from: &Path, model: Option<&Model>) -> Result<(), String> {
    if setting(&lock(db), DONE).map_err(|e| e.to_string())?.is_some() {
        return Err(ALREADY.into());
    }
    forget_copy(dir);
    let done = read(from, &dir.join(COPY)).map_err(String::from).and_then(|found| {
        // the slow part is over; from here on the pet's own notes wait
        let live = lock(db);
        store(&live, dir, found, model).map_err(|e| {
            eprintln!("Study Pet's history was not brought in: {e}");
            FAILED.into()
        })
    });
    forget_copy(dir);
    done
}

fn store(live: &Connection, dir: &Path, (days, unread): Found, model: Option<&Model>) -> Result<(), Box<dyn std::error::Error>> {
    let file = dir.join("pet.db");
    copy_beside(live, &file, "before-import")?;
    // a connection of its own, so nothing of this stays with the app's if it fails
    let conn = Connection::open(&file)?;
    conn.execute_batch("PRAGMA secure_delete = ON")?;
    conn.execute("ATTACH ?1 AS old", [dir.join(COPY).to_str().ok_or("the data folder's name is not valid text")?])?;
    let tx = conn.unchecked_transaction()?;
    let Joined { tasks, answers, mixed } = join(&tx, model)?;
    let at = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let done = json!({ "at": at, "days": days, "tasks": tasks, "answers": answers, "mixed": mixed, "unread": unread });
    tx.execute("INSERT INTO main.setting (key, value) VALUES (?1, ?2)", (DONE, done.to_string()))?; // refused if it is there
    Ok(tx.commit()?)
}

/// What was brought in from Study Pet, and when; None before that. With `bring`, which only the user's click sends, it is
/// brought in now.
#[tauri::command(async)]
pub(crate) fn study_pet(app: AppHandle, db: State<Db>, bring: bool) -> Result<Option<Value>, String> {
    if bring {
        static ONE: Mutex<()> = Mutex::new(());
        let Ok(_one_at_a_time) = ONE.try_lock() else { return Err(BUSY.into()) };
        let home = app.path().data_dir().map_err(|e| e.to_string())?;
        bring_in(&db.0, &app.state::<DataDir>().0, &home.join("com.hiennguyen.pet/pet.db"), model())?;
        let _ = app.emit("tasks", ());
        crate::cards::changed();
    }
    Ok(setting(&lock(&db.0), DONE).map_err(|e| e.to_string())?.and_then(|done| serde_json::from_str(&done).ok()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{days_to_total, open, save_day_total, streak_input};
    use crate::modes::{mode_input, save_fix, set_rule};
    use crate::rules::labels::label_day;

    const T: i64 = 1_796_038_200; // 11:30 UTC on November 30, 2026: the same day in nearly every time zone

    /// Two made-up homes: Study Pet's file, as its own code makes it, without rows, and Pet Agent's.
    struct Homes {
        dir: PathBuf,
        study: PathBuf,
        live: Mutex<Connection>,
    }
    fn homes(name: &str) -> Homes {
        let root = std::env::temp_dir().join(format!("pet-agent-import-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (dir, study) = (root.join("agent"), root.join("study/pet.db"));
        fs::create_dir_all(&dir).unwrap();
        fs::create_dir_all(study.parent().unwrap()).unwrap();
        let old = Connection::open(&study).unwrap();
        old.execute_batch(include_str!("../fixtures/v3.sql")).unwrap();
        for table in ["activity_span", "app_rule", "app_span", "audio_span", "calendar_event", "day_total", "mode_declaration", "session", "task", "task_source_link"] {
            old.execute(&format!("DELETE FROM {table}"), []).unwrap();
        }
        let live = open(&dir.join("pet.db")).unwrap();
        live.execute("UPDATE setting SET value = '2026-11-20' WHERE key = 'auto_since'", []).unwrap();
        Homes { dir, study, live: Mutex::new(live) }
    }
    impl Homes {
        fn bring(&self) -> Result<(), String> {
            bring_in(&self.live, &self.dir, &self.study, None)
        }
        fn old(&self) -> Connection {
            Connection::open(&self.study).unwrap()
        }
    }
    impl Drop for Homes {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(self.dir.parent().unwrap());
        }
    }
    fn at(secs: i64) -> String {
        chrono::DateTime::from_timestamp(secs, 0).unwrap().format("%Y-%m-%dT%H:%M:%SZ").to_string()
    }
    fn app(conn: &Connection, start: i64, end: i64, name: &str, id: Option<&str>) {
        conn.execute("INSERT INTO app_span (started_at, ended_at, app, bundle_id) VALUES (?1, ?2, ?3, ?4)", (at(start), at(end), name, id)).unwrap();
    }
    fn page(conn: &Connection, start: i64, end: i64, site: &str, title: &str) {
        conn.execute("INSERT INTO activity_span (started_at, ended_at, domain, url, title) VALUES (?1, ?2, ?3, '', ?4)", (at(start), at(end), site, title)).unwrap();
    }
    fn declare(conn: &Connection, start: i64, end: Option<i64>, mode: &str) {
        conn.execute("INSERT INTO mode_declaration (started_at, ended_at, mode) VALUES (?1, ?2, ?3)", (at(start), end.map(at), mode)).unwrap();
    }
    fn list(conn: &Connection, sql: &str) -> Vec<String> {
        conn.prepare(sql).unwrap().query_map([], |r| r.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap()
    }
    /// The rows of a table with a name, as seconds after T: "0-60 Preview".
    fn spans(conn: &Connection, table: &str, name: &str) -> Vec<String> {
        list(conn, &format!("SELECT (unixepoch(started_at) - {T}) || '-' || (unixepoch(ended_at) - {T}) || ' ' || {name} FROM {table} ORDER BY started_at, id"))
    }
    fn totals(conn: &Connection, day: &str) -> Value {
        label_day(&serde_json::from_value(mode_input(conn, Some(day)).unwrap()).unwrap())["totals"].clone()
    }
    fn day(secs: i64) -> String {
        chrono::DateTime::from_timestamp(secs, 0).unwrap().with_timezone(&chrono::Local).date_naive().to_string()
    }
    fn everything(conn: &Connection) -> Vec<String> {
        let tables = list(conn, "SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name");
        tables.iter().flat_map(|table| {
            let columns = list(conn, &format!("SELECT 'quote(' || name || ')' FROM pragma_table_info('{table}')")).join(" || ',' || ");
            list(conn, &format!("SELECT '{table} ' || {columns} FROM {table} ORDER BY rowid"))
        }).collect()
    }

    #[test]
    fn no_minute_is_there_twice_and_pet_agents_rows_win() {
        let homes = homes("spans");
        let old = homes.old();
        app(&old, T, T + 1000, "Preview", None);
        app(&old, T + 1000, T + 1100, "Notes", None); // wholly in Pet Agent's time
        app(&old, T + 5000, T + 5060, "Google Chrome", Some("com.google.Chrome"));
        page(&old, T + 5000, T + 5060, "a.example", "Two \n words");
        page(&old, T + 800, T + 1000, "b.example", "While Private");
        old.execute("INSERT INTO audio_span (started_at, ended_at) VALUES (?1, ?2)", (at(T), at(T + 100))).unwrap();
        drop(old);
        {
            let live = lock(&homes.live);
            app(&live, T + 100, T + 200, "Code", None);
            app(&live, T + 900, T + 2000, "Private", None);
            live.execute("INSERT INTO audio_span (started_at, ended_at) VALUES (?1, ?2)", (at(T + 50), at(T + 60))).unwrap();
        }
        homes.bring().unwrap();
        let live = lock(&homes.live);
        assert_eq!(spans(&live, "app_span", "app"), ["0-100 Preview", "100-200 Code", "200-900 Preview", "900-2000 Private", "5000-5060 Google Chrome"]);
        assert_eq!(spans(&live, "activity_span", "title"), ["800-900 While Private", "5000-5060 Two words"]);
        assert_eq!(spans(&live, "audio_span", "''"), ["0-50 ", "50-60 ", "60-100 "]);
        // the newest row is still Pet Agent's, so its next sample goes on with that one
        assert_eq!(list(&live, "SELECT app FROM app_span ORDER BY id DESC LIMIT 1"), ["Private"]);
        assert_eq!(list(&live, "SELECT group_concat(id, ' ') FROM activity_span"), ["-3 -2"]);
        assert_eq!(list(&live, "SELECT coalesce(guess, 'none') || coalesce(sure, '') FROM activity_span GROUP BY 1"), ["none"]);
    }

    #[test]
    fn what_either_app_calls_private_has_no_name() {
        let homes = homes("private");
        let old = homes.old();
        for (i, (name, id)) in [("Diary", Some("com.example.Diary")), ("Mail", Some("com.apple.mail")), ("Chat", Some("com.example.chat")), ("Preview", None)].into_iter().enumerate() {
            app(&old, T + i as i64 * 100, T + i as i64 * 100 + 50, name, id);
        }
        page(&old, T, T + 50, "Bank.example", "My balance");
        page(&old, T + 100, T + 150, "forum.example", "Hello");
        old.execute_batch("INSERT INTO app_rule (key, name, mode) VALUES ('shop.example', 'Shop', 'private'), ('com.example.chat', 'Chat', 'private'), ('preview', 'Preview', 'private')").unwrap();
        drop(old);
        {
            let live = lock(&homes.live);
            page(&live, T + 9000, T + 9050, "shop.example", "Gifts");
            page(&live, T + 9100, T + 9200, "github.com", "Repo");
            save_fix(&live, 2, "work", false).unwrap();
            set_rule(&live, "com.example.diary", "Diary", "private").unwrap();
            set_rule(&live, "bank.example", "Bank", "private").unwrap();
            set_rule(&live, "com.example.chat", "Chat", "relax").unwrap(); // Pet Agent's answer wins
        }
        homes.bring().unwrap();
        let live = lock(&homes.live);
        assert_eq!(spans(&live, "app_span", "app || coalesce(bundle_id, '')"), ["0-50 Private", "100-150 Private", "200-250 Chatcom.example.chat", "300-350 Private"]);
        assert_eq!(spans(&live, "activity_span", "title"), ["100-150 Hello", "9100-9200 Repo"]);
        assert_eq!(list(&live, "SELECT near FROM mode_fix"), [""]);
        drop(live);
        // not even in the bytes of the file; the copy that was read is gone
        let bytes = fs::read(homes.dir.join("pet.db")).unwrap();
        for name in ["My balance", "Diary.app", "com.example.Diary", "Gifts"] {
            assert!(!bytes.windows(name.len()).any(|w| w == name.as_bytes()), "{name}");
        }
        assert!(!homes.dir.join(COPY).exists() && homes.dir.join("pet.db.before-import").exists());
    }

    #[test]
    fn answers_settings_and_declarations() {
        let homes = homes("answers");
        let old = homes.old();
        old.execute_batch(
            "INSERT INTO app_rule VALUES ('a.example', 'A', 'study', NULL), ('b.example', 'B', 'work', NULL), ('c.example', 'C', 'relax', NULL), ('d.example', 'D', NULL, '2026-11-01T00:00:00Z'), ('e.example', 'E', 'study', NULL);
             INSERT INTO setting VALUES ('personality', 'roast'), ('sounds', '0'), ('hidden_courses', '[\"ART 1\",\"ART 2\"]'), ('feed_url_canvas', 'keychain'),
                 ('feed_account_google', '1'), ('feed_status_canvas', '{}');",
        ).unwrap();
        let sites = ["a.example", "b.example", "c.example", "d.example", "e.example", "github.com"];
        for (i, site) in sites.iter().enumerate() {
            let start = T - (i as i64 + 10) * 86400;
            page(&old, start, start + 600, site, "Page");
            old.execute("INSERT INTO day_total VALUES (?1, 7, 7)", [day(start)]).unwrap();
        }
        // both apps ran from T on. Study Pet heard "studying", and was quit with it left on
        app(&old, T, T + 600, "Preview", None);
        app(&old, T + 3000, T + 3600, "Preview", None);
        declare(&old, T - 100, None, "study");
        drop(old);
        {
            let live = lock(&homes.live);
            live.execute_batch(
                "INSERT INTO app_rule VALUES ('a.example', 'A', 'study', NULL), ('b.example', 'B', 'life', NULL), ('c.example', 'C', NULL, '2026-12-01T00:00:00Z'), ('f.example', 'F', 'work', NULL);
                 INSERT INTO setting VALUES ('personality', 'sassy'), ('hidden_courses', '[\"ART 1\",\"ART 3\"]');",
            ).unwrap();
            app(&live, T + 300, T + 1000, "Code", None);
            app(&live, T + 3100, T + 3200, "Code", None);
            declare(&live, T + 3000, Some(T + 3100), "relax");
            page(&live, T - 86400, T - 86000, "c.example", "Ours");
            page(&live, T - 2 * 86400, T - 2 * 86400 + 60, "x.example", "Ours");
            live.execute("INSERT INTO day_total VALUES (?1, 5, 5), (?2, 5, 5)", (day(T - 86400), day(T - 2 * 86400))).unwrap();
            live.execute("INSERT INTO mode_fix (domain, title, near, mode, fixed_at) VALUES ('github.com', 'Page', '', 'study', '2026-12-01T00:00:00Z')", []).unwrap();
        }
        homes.bring().unwrap();
        let live = lock(&homes.live);
        assert_eq!(list(&live, "SELECT key || ' ' || coalesce(mode, '?') FROM app_rule ORDER BY key"), ["a.example study", "b.example life", "c.example relax", "d.example ?", "e.example study", "f.example work"]);
        let kept = list(&live, "SELECT key || ' ' || value FROM setting WHERE key NOT IN ('study_pet', 'streak_threshold_min') ORDER BY key");
        assert_eq!(kept, ["auto_since 2026-10-13", "hidden_courses [\"ART 1\",\"ART 2\",\"ART 3\"]", "personality sassy", "sounds 0"]);
        assert_eq!(streak_input(&live, &json!({})).unwrap()["threshold"], 40.0);
        // only the days whose label changed are counted again: b (another answer), github.com (a fix), c in Pet Agent (a new answer)
        let saved = list(&live, "SELECT day FROM day_total ORDER BY day DESC");
        assert_eq!(saved, [2, 10, 12, 13, 14].map(|back| day(T - back * 86400)));
        // Study Pet's word holds where it noted something and Pet Agent was told nothing
        assert_eq!(spans(&live, "mode_declaration", "mode"), ["0-600 study", "3000-3100 relax", "3100-3600 study"]);
        let done: Value = serde_json::from_str(&setting(&live, DONE).unwrap().unwrap()).unwrap();
        assert_eq!((&done["days"], &done["tasks"], &done["answers"]), (&json!(7), &json!(0), &json!(2)));
    }

    #[test]
    fn one_row_for_a_task_in_both_and_the_first_sync_finds_it() {
        let homes = homes("tasks");
        let old = homes.old();
        old.execute_batch(
            "INSERT INTO task (id, title, course, due_date, estimate_min, status, done_at, hidden_at, created_at) VALUES
                 (1, 'Homework 1', 'ART 1', '2030-01-10', 90, 'done', '2026-11-02T00:00:00Z', NULL, '2026-11-01T00:00:00Z'),
                 (2, 'Homework 2', 'ART 1', '2030-01-11', NULL, 'todo', NULL, NULL, '2026-11-01T00:00:00Z'),
                 (3, 'Essay', NULL, '2030-01-12', 30, 'done', '2026-11-03T00:00:00Z', NULL, '2026-11-01T00:00:00Z'),
                 (4, 'laundry', NULL, NULL, NULL, 'done', '2026-11-03T00:00:00Z', NULL, '2026-11-01T00:00:00Z'),
                 (5, 'Call home', NULL, NULL, NULL, 'todo', NULL, NULL, '2026-11-01T00:00:00Z'),
                 (6, 'Call home', NULL, NULL, NULL, 'todo', NULL, NULL, '2026-11-01T00:00:00Z'),
                 (7, 'Quiz', 'ART 1', '2030-01-13', NULL, 'todo', NULL, '2026-11-04T00:00:00Z', '2026-11-01T00:00:00Z');
             INSERT INTO task_source_link (task_id, source, source_uid, last_seen_at) VALUES (1, 'canvas', 'u1', '2026-11-05T00:00:00Z'), (2, 'canvas', 'u2', '2026-11-05T00:00:00Z'), (7, 'canvas', 'u7', '2026-11-05T00:00:00Z');
             INSERT INTO session (started_at, ended_at, planned_min, break_min, task_id) VALUES ('2026-10-01T00:00:00Z', '2026-10-01T00:50:00Z', 50, 10, 1), ('2026-10-02T00:00:00Z', '2026-10-02T00:50:00Z', 50, 10, 2), ('2026-10-03T00:00:00Z', NULL, 50, 10, NULL);",
        ).unwrap();
        drop(old);
        let feed = |uids: &[&str]| -> Vec<crate::feeds::FeedItem> {
            serde_json::from_value(uids.iter().map(|uid| json!({ "kind": "task", "uid": uid, "title": format!("New {uid}"), "course": "ART 1", "due_at": null, "due_date": "2030-01-10", "url": null })).collect()).unwrap()
        };
        {
            let live = lock(&homes.live);
            live.execute_batch("INSERT INTO task (title, due_date) VALUES ('essay', '2030-01-12'); INSERT INTO task (title) VALUES ('Laundry'), ('Call home')").unwrap();
            crate::feeds::sync_feed(&live, "canvas", &feed(&["u1", "u7"]), "2026-12-01T00:00:00Z").unwrap();
        }
        homes.bring().unwrap();
        let live = lock(&homes.live);
        let rows = || list(&live, "SELECT id || ' ' || title || ' ' || status || ' ' || coalesce(estimate_min, '-') || iif(hidden_at IS NULL, '', ' deleted') FROM task ORDER BY id");
        assert_eq!(rows(), ["1 essay done 30", "2 Laundry todo -", "3 Call home todo -", "4 New u1 done 90", "5 New u7 todo - deleted", "7 Homework 2 todo -", "9 laundry done -", "11 Call home todo -"]);
        assert_eq!(list(&live, "SELECT coalesce('' || task_id, 'none') FROM session ORDER BY started_at"), ["4", "7", "none"]);
        crate::feeds::sync_feed(&live, "canvas", &feed(&["u1", "u2", "u7"]), "2026-12-02T00:00:00Z").unwrap();
        assert_eq!((rows().len(), rows()[5].as_str(), rows()[3].as_str()), (8, "7 New u2 todo -", "4 New u1 done 90"));
        let done = setting(&live, DONE).unwrap().unwrap();
        assert!(done.contains("\"tasks\":3"), "{done}");
    }

    #[test]
    fn what_cannot_be_read_is_refused_in_words_and_nothing_changes() {
        let homes = homes("broken");
        let good = fs::read(&homes.study).unwrap();
        let before = everything(&lock(&homes.live));
        let refused = |words: &str| {
            let (state, names) = (fs::read(&homes.study).ok(), |dir: &Path| fs::read_dir(dir).unwrap().map(|f| f.unwrap().file_name()).collect::<BTreeSet<_>>());
            let folder = names(homes.study.parent().unwrap());
            assert_eq!(homes.bring().unwrap_err(), words);
            assert!(fs::read(&homes.study).ok() == state && names(homes.study.parent().unwrap()) == folder);
            assert!(everything(&lock(&homes.live)) == before && !homes.dir.join(COPY).exists());
        };
        // Study Pet runs
        let open = homes.old();
        refused(OPEN);
        drop(open);
        // other versions, and two that do not fit the tables
        for (version, words) in [(2, DAMAGED), (0, DAMAGED), (4, UNKNOWN), (7, UNKNOWN), (-1, UNKNOWN)] {
            homes.old().pragma_update(None, "user_version", version).unwrap();
            refused(words);
        }
        // damaged: empty, cut off, no database, another program's, without a table or a column, with bytes changed
        fs::write(&homes.study, "").unwrap();
        refused(DAMAGED);
        fs::write(&homes.study, &good[..good.len() / 2]).unwrap();
        refused(DAMAGED);
        fs::write(&homes.study, "no database at all. ".repeat(900)).unwrap();
        refused(DAMAGED);
        fs::remove_file(&homes.study).unwrap();
        homes.old().execute_batch("CREATE TABLE task (id); PRAGMA user_version = 3").unwrap();
        refused(DAMAGED);
        for lost in ["DROP TABLE app_rule", "ALTER TABLE task DROP COLUMN planned_for", "ALTER TABLE app_rule DROP COLUMN name"] {
            fs::write(&homes.study, &good).unwrap();
            homes.old().execute_batch(lost).unwrap();
            refused(DAMAGED);
        }
        let mut odd = good.clone();
        odd[4096..4200].fill(0xff);
        fs::write(&homes.study, odd).unwrap();
        refused(DAMAGED);
        // may not be read: the file, the journal beside it, the folder
        fs::write(&homes.study, &good).unwrap();
        let (folder, journal) = (homes.study.parent().unwrap(), beside(&homes.study, "-journal"));
        let allow = |path: &Path, mode| fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(mode)).unwrap();
        fs::write(&journal, "").unwrap();
        for (path, usual) in [(homes.study.as_path(), 0o644), (&journal, 0o644), (folder, 0o755)] {
            allow(path, 0);
            let told = homes.bring();
            allow(path, usual);
            assert_eq!(told.unwrap_err(), LOCKED);
            assert!(everything(&lock(&homes.live)) == before && !homes.dir.join(COPY).exists());
        }
        fs::remove_file(&journal).unwrap();
        // a folder in its place, and nothing
        fs::remove_file(&homes.study).unwrap();
        refused(MISSING);
        fs::create_dir(&homes.study).unwrap();
        assert_eq!(homes.bring().unwrap_err(), MISSING);
        fs::remove_dir(&homes.study).unwrap();
        // no room for the copy of Pet Agent's own data: not even begun. Then an error in the middle: undone
        fs::write(&homes.study, &good).unwrap();
        let kept = homes.dir.join("pet.db.before-import");
        fs::create_dir(&kept).unwrap();
        fs::write(kept.join("x"), "").unwrap();
        refused(FAILED);
        assert!(!homes.dir.join("pet.db.part").exists());
        fs::remove_dir_all(&kept).unwrap();
        homes.old().execute("INSERT INTO task (title) VALUES ('T')", []).unwrap();
        lock(&homes.live).execute_batch("CREATE TRIGGER stop BEFORE INSERT ON setting WHEN NEW.key = 'study_pet' BEGIN SELECT RAISE(ABORT, 'no'); END").unwrap();
        refused(FAILED);
        lock(&homes.live).execute_batch("DROP TRIGGER stop").unwrap();
        // and then it works, once
        homes.bring().unwrap();
        let after = everything(&lock(&homes.live));
        assert_eq!(homes.bring().unwrap_err(), ALREADY);
        assert!(everything(&lock(&homes.live)) == after && after.len() > before.len());
        // the copy beside it is the state before
        assert_eq!(everything(&Connection::open(&kept).unwrap()), before);
    }

    /// Files that Study Pet's own commits wrote, from the first one on.
    #[test]
    fn a_file_of_every_old_version_comes_in() {
        let files = [
            (include_str!("../fixtures/study_pet_v1.sql"), 1, 57, 0),
            (include_str!("../fixtures/study_pet_v2.sql"), 1, 82, 2),
            (include_str!("../fixtures/study_pet_v3_early.sql"), 3, 157, 4),
            (include_str!("../fixtures/study_pet_v3.sql"), 6, 232, 4),
        ];
        for (sql, days, minutes, tasks) in files {
            let homes = homes("versions");
            fs::remove_file(&homes.study).unwrap();
            homes.old().execute_batch(sql).unwrap();
            homes.bring().unwrap();
            let live = lock(&homes.live);
            let done: Value = serde_json::from_str(&setting(&live, DONE).unwrap().unwrap()).unwrap();
            assert_eq!((&done["days"], &done["tasks"], &done["unread"]), (&json!(days), &json!(tasks), &json!({})));
            assert_eq!(list(&live, "SELECT '' || (sum(unixepoch(ended_at) - unixepoch(started_at)) / 60) FROM session"), [minutes.to_string()]);
            // the blocks count toward the streak on the days before recorded time does
            let counted = streak_input(&live, &json!({})).unwrap();
            assert_eq!((&counted["minutes"]["2026-10-03"], &counted["threshold"]), (&json!(if minutes == 57 { 57.0 } else { 82.0 }), &json!(40.0)));
            assert!(list(&live, "SELECT started_at FROM session UNION ALL SELECT ended_at FROM session").iter().all(|at| at.ends_with('Z') && at.len() == 20));
        }
    }

    #[test]
    fn a_row_with_no_time_stays_out_and_is_counted() {
        let homes = homes("times");
        let old = homes.old();
        let bad = ["soon", "now", "10:00", "2026-11-01 10:00:00", "2026-11-01T10:00:00", "2026-11-01T10:00:00+02:00", "2026-13-41T10:00:00Z", "2026-02-31T10:00:00Z", ""];
        let good = "2026-11-01T10:00:00+00:00";
        for (table, more, value) in [("app_span", ", app", ", 'A'"), ("activity_span", ", domain, url, title", ", 'a.example', '', ''"), ("audio_span", "", ""), ("mode_declaration", ", mode", ", 'work'"), ("session", ", planned_min, break_min", ", 25, 5")] {
            for (start, end) in bad.iter().flat_map(|bad| [(good, *bad), (*bad, good)]).chain([(good, good)]) {
                old.execute(&format!("INSERT INTO {table} (started_at, ended_at{more}) VALUES (?1, ?2{value})"), (start, end)).unwrap();
            }
        }
        drop(old);
        homes.bring().unwrap();
        let live = lock(&homes.live);
        let done: Value = serde_json::from_str(&setting(&live, DONE).unwrap().unwrap()).unwrap();
        assert_eq!(done["unread"], json!({ "app_span": 18, "activity_span": 18, "audio_span": 18, "mode_declaration": 18, "session": 18 }));
        for table in ["app_span", "activity_span", "audio_span", "session"] {
            assert_eq!(list(&live, &format!("SELECT started_at || ended_at FROM {table}")), ["2026-11-01T10:00:00Z2026-11-01T10:00:00Z"]);
        }
    }

    #[test]
    fn answers_for_mixed_sites_stay_out_and_no_old_day_gets_lower() {
        let homes = homes("mixed");
        let old = homes.old();
        old.execute_batch(
            "INSERT INTO app_rule (key, name, mode) VALUES ('github.com', 'GitHub', 'study'), ('www.reddit.com', 'Reddit', 'work'), ('chatgpt.com', 'ChatGPT', 'relax'), ('docs.google.com', 'Docs', 'private'),
                 ('lab.example.edu', 'Lab', 'work'), ('claude.ai', 'Claude', 'study'), ('gemini.google.com', 'Gemini', 'work'), ('a.example', 'A', 'study')",
        ).unwrap();
        let sites = ["github.com", "www.reddit.com", "chatgpt.com", "lab.example.edu", "a.example", "gemini.google.com", "claude.ai", "x.example"];
        for back in 1..30 {
            for (i, site) in sites.iter().enumerate().filter(|(i, _)| (back as usize + i * i) % 3 != 0) {
                let start = T - back * 86400 + i as i64 * 400;
                page(&old, start, start + 100 + (back * 37 + i as i64 * 90) % 300, site, ["Page", "Other"][back as usize % 2]);
            }
        }
        page(&old, T, T + 50, "docs.google.com", "Secret");
        // as Study Pet counted them, with its answers
        let days = list(&old, "SELECT DISTINCT date(started_at, 'localtime') FROM activity_span WHERE domain <> 'docs.google.com'");
        {
            let alone = open(&{
                let path = homes.dir.join("alone.db");
                fs::copy(&homes.study, &path).unwrap();
                path
            }).unwrap();
            for d in &days {
                save_day_total(&old, d, &totals(&alone, d)).unwrap();
            }
        }
        drop(old);
        {
            let live = lock(&homes.live);
            set_rule(&live, "claude.ai", "Claude", "study").unwrap(); // the same answer, and another one: Pet Agent's stay
            set_rule(&live, "gemini.google.com", "Gemini", "relax").unwrap();
        }
        bring_in(&homes.live, &homes.dir, &homes.study, Some(&crate::classifier::tests::model())).unwrap();
        let live = lock(&homes.live);
        assert_eq!(list(&live, "SELECT key || ' ' || mode FROM app_rule ORDER BY key"), ["a.example study", "claude.ai study", "docs.google.com private", "gemini.google.com relax"]);
        let done: Value = serde_json::from_str(&setting(&live, DONE).unwrap().unwrap()).unwrap();
        assert_eq!((&done["answers"], &done["mixed"]), (&json!(2), &json!(6)));
        assert_eq!(list(&live, "SELECT title FROM activity_span WHERE domain = 'docs.google.com'"), Vec::<String>::new());
        assert_eq!(list(&live, "SELECT DISTINCT domain || ' ' || guess FROM activity_span WHERE guess IS NOT NULL AND sure IS NULL AND least IS NULL ORDER BY 1"),
            ["chatgpt.com relax", "claude.ai study", "gemini.google.com work", "github.com study", "lab.example.edu work", "www.reddit.com work"]);

        let counted = |conn: &Connection| list(conn, "SELECT day || ' ' || study_secs || ' ' || work_secs FROM day_total ORDER BY day");
        let (kept, saved) = (|| counted(&live), counted(&homes.old()));
        let recount = || {
            for d in days_to_total(&live).unwrap() {
                save_day_total(&live, &d, &totals(&live, &d)).unwrap();
            }
        };
        // counted again are only the days with Gemini, which has another answer in Pet Agent, and with Reddit (STEPS in db.rs)
        let other = list(&live, "SELECT DISTINCT date(started_at, 'localtime') FROM activity_span WHERE domain IN ('gemini.google.com', 'www.reddit.com')");
        let same: Vec<String> = saved.iter().filter(|row| !other.contains(&row[..10].to_string())).cloned().collect();
        assert!(same.len() > 5);
        assert_eq!(kept(), same);
        crate::modes::forget_rule(&live, "gemini.google.com").unwrap(); // deletes every total, as each later answer does
        recount();
        assert_eq!((kept().len(), kept()), (29, saved.clone()));
        set_rule(&live, "new.example", "New", "relax").unwrap();
        recount();
        assert_eq!(kept(), saved);
        // a page fix changes that page only, and taking it back brings the old day back
        let span: i64 = live.query_row("SELECT max(id) FROM activity_span WHERE domain = 'github.com'", [], |r| r.get(0)).unwrap();
        assert!(save_fix(&live, span, "study", false).unwrap());
        recount();
        assert_eq!(kept(), saved);
        live.execute_batch("DELETE FROM mode_fix; DELETE FROM day_total").unwrap();
        recount();
        assert_eq!(kept(), saved);
    }

    #[test]
    fn a_page_of_today_from_study_pet_is_the_users_word_and_no_test() {
        let homes = homes("today");
        let old = homes.old();
        let now = chrono::Utc::now().timestamp();
        page(&old, now - 1, now, "github.com", "Repo");
        old.execute("INSERT INTO app_rule (key, name, mode) VALUES ('github.com', 'GitHub', 'work')", []).unwrap();
        drop(old);
        homes.bring().unwrap();
        let live = lock(&homes.live);
        let pages = json!(crate::modes::pages_on_day(&live).unwrap());
        // just after midnight the page is yesterday's
        assert!(pages.as_array().unwrap().iter().all(|p| (&p["mode"], &p["source"]) == (&json!("work"), &json!("learned"))), "{pages}");
        assert_eq!(list(&live, "SELECT title FROM activity_span WHERE sure IS NOT NULL OR sure < least"), Vec::<String>::new());
    }

    #[test]
    fn typed_tasks_deleted_here_come_back_from_study_pet_and_nothing_is_lost() {
        let homes = homes("deleted");
        let old = homes.old();
        old.execute_batch(
            "INSERT INTO task (id, title, due_date) VALUES (1, 'Essay', '2030-01-10'), (2, 'Laundry', NULL), (3, 'Call home', NULL), (4, 'Old lab', '2026-10-20'), (5, 'Old quiz', '2026-10-21');
             INSERT INTO task_source_link (task_id, source, source_uid, last_seen_at) VALUES (4, 'canvas', 'u4', '2026-10-22T00:00:00Z');
             PRAGMA foreign_keys = OFF;
             INSERT INTO session (started_at, ended_at, planned_min, break_min, task_id) VALUES ('2026-10-04T10:00:00+00:00', '2026-10-04T10:25:00+00:00', 25, 5, 77), ('2026-10-05T10:00:00+00:00', '2026-10-05T10:25:00+00:00', 25, 5, 1)",
        ).unwrap();
        drop(old);
        {
            let live = lock(&homes.live);
            live.execute_batch("INSERT INTO task (title, due_date) VALUES ('essay', '2030-01-10'); INSERT INTO task (title) VALUES ('Laundry'), ('Laundry'), ('Mine')").unwrap();
            live.execute("INSERT INTO card (key, kind, about, show_at) VALUES ('due:4:2026-12-31', 'due', '4', '2026-12-31T20:00:00Z')", []).unwrap();
            for id in [1, 2, 4] {
                crate::tasks::remove_task(&live, id).unwrap();
            }
            // really deleted, and its number goes to a task of Study Pet's without its card
            assert_eq!(list(&live, "SELECT id || title FROM task"), ["3Laundry"]);
        }
        homes.bring().unwrap();
        let live = lock(&homes.live);
        // the Laundry that is still to do is the one that is joined
        assert_eq!(list(&live, "SELECT title FROM task ORDER BY id"), ["Laundry", "Essay", "Call home", "Old lab", "Old quiz"]);
        assert_eq!(list(&live, "SELECT id || title FROM task WHERE id = 4"), ["4Essay"]);
        assert_eq!(list(&live, "SELECT key FROM card WHERE about IS NULL AND key LIKE 'old:%' AND closed_at IS NOT NULL").len(), 1);
        assert!(setting(&live, DONE).unwrap().unwrap().contains("\"tasks\":4"));
        assert_eq!(list(&live, "SELECT (unixepoch(ended_at) - unixepoch(started_at)) || coalesce(task_id, '') FROM session"), ["15004", "1500"]);
        // overdue before the import: in Tasks, and no card asks about it
        let lab = crate::tasks::tasks(&live).unwrap().into_iter().find(|t| t.title == "Old lab").unwrap();
        assert!(lab.ask_submitted && lab.asked_since_due);
        assert!(crate::rules::cards::reasons(&[lab], chrono::Local::now().naive_local(), None).iter().all(|r| r.kind != crate::rules::cards::Kind::Submitted));
        // the user can delete it again
        crate::tasks::remove_task(&live, 4).unwrap();
        assert_eq!(list(&live, "SELECT title FROM task WHERE title = 'Essay'"), Vec::<String>::new());
    }

    #[test]
    fn a_declaration_left_on_in_pet_agent_ends_at_its_midnight() {
        let homes = homes("left-on");
        let old = homes.old();
        app(&old, T, T + 600, "Preview", None);
        declare(&old, T, Some(T + 600), "study");
        drop(old);
        declare(&lock(&homes.live), T - 5 * 86400, None, "relax");
        homes.bring().unwrap();
        let live = lock(&homes.live);
        assert_eq!(list(&live, "SELECT mode || ' ' || date(ended_at, 'localtime') FROM mode_declaration ORDER BY started_at"), [format!("relax {}", day(T - 4 * 86400)), format!("study {}", day(T + 600))]);
        assert_eq!(totals(&live, &day(T))["study"], 600);
    }

    #[test]
    fn what_a_crash_left_in_the_journal_is_undone_in_the_copy_only() {
        let homes = homes("journal");
        let old = homes.old();
        for i in 0..2000 {
            app(&old, T + i * 10, T + i * 10 + 10, "Kept", None);
        }
        // a change that did not end, already in the file, as after a forced kill: both files are copied while it is going on
        old.execute_batch("PRAGMA cache_size = 1; BEGIN; UPDATE app_span SET app = 'Half done, and longer than it was before'").unwrap();
        let (left, journal) = (homes.study.with_extension("left"), beside(&homes.study, "-journal"));
        fs::copy(&homes.study, &left).unwrap();
        let held = fs::read(&journal).unwrap();
        drop(old);
        fs::rename(&left, &homes.study).unwrap();
        fs::write(&journal, &held).unwrap();
        let bytes = fs::read(&homes.study).unwrap();
        assert!(held.len() > 512 && bytes.windows(9).any(|w| w == b"Half done"));
        homes.bring().unwrap();
        assert_eq!(list(&lock(&homes.live), "SELECT app || count(*) FROM app_span GROUP BY app"), ["Kept2000"]);
        assert!(fs::read(&homes.study).unwrap() == bytes && fs::read(&journal).unwrap() == held);
        assert_eq!(fs::read_dir(homes.study.parent().unwrap()).unwrap().count(), 2);
    }

    /// Random pairs: each day has the time of both apps together, no second more or less, and the days of Study Pet alone
    /// keep its totals and its streak.
    #[test]
    fn random_pairs_of_histories_add_up() {
        let mut seed = 7u64;
        let mut random = |n: i64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((seed >> 33) as i64) % n
        };
        for round in 0..12 {
            let homes = homes("random");
            let old = homes.old();
            let mut seconds: std::collections::BTreeMap<String, BTreeSet<i64>> = Default::default();
            let noon = |back: i64| (T - back * 86400) / 86400 * 86400 + 43200; // 12:00 UTC, so nothing here passes midnight in most zones
            let sites = ["canvas.school.edu", "indeed.com", "netflix.com", "news.example", "github.com"];
            {
                let live = lock(&homes.live);
                let tx = (old.unchecked_transaction().unwrap(), live.unchecked_transaction().unwrap());
                for back in 1..30 {
                    for (conn, ran) in [(&old, random(10) < 8), (&*live, back < 10 && random(10) < 8)] {
                        let (mut t, end) = (noon(back) + random(600), noon(back) + 3600 + random(3600));
                        while ran && t < end {
                            let (stop, start) = (t + 1 + random(900), t);
                            t = if random(4) == 0 { stop + random(300) } else { stop };
                            seconds.entry(day(start)).or_default().extend(start..stop);
                            match random(3) {
                                0 => app(conn, start, stop, ["Code", "Preview", "Private"][random(3) as usize], None),
                                _ => {
                                    app(conn, start, stop, "Google Chrome", Some("com.google.Chrome"));
                                    page(conn, start, (start + random(900)).min(stop), sites[random(5) as usize], "P");
                                }
                            }
                        }
                        if random(5) == 0 {
                            let from = noon(back) + random(3600);
                            declare(conn, from, Some(from + random(3600)), ["study", "work", "relax"][random(3) as usize]);
                        }
                    }
                }
                tx.0.commit().unwrap();
                tx.1.commit().unwrap();
            }
            // Study Pet's own totals; no site here has another label in Pet Agent
            let first = open(&{
                let path = homes.dir.join("alone.db");
                fs::copy(&homes.study, &path).unwrap();
                path
            }).unwrap();
            for d in days_to_total(&first).unwrap() {
                let t = totals(&first, &d);
                save_day_total(&first, &d, &t).unwrap();
                save_day_total(&old, &d, &t).unwrap();
            }
            let ours = list(&lock(&homes.live), "SELECT DISTINCT date(started_at, 'localtime') FROM app_span UNION SELECT date(started_at, 'localtime') FROM mode_declaration");
            drop(old);
            homes.bring().unwrap();
            let live = lock(&homes.live);
            let again = days_to_total(&live).unwrap();
            assert!(again.iter().all(|d| ours.contains(d)), "{round}");
            for (d, noted) in &seconds {
                // not from the totals: a stretch there has the gaps of up to 15 seconds in it
                let labeled = label_day(&serde_json::from_value(mode_input(&live, Some(d)).unwrap()).unwrap());
                let (used, t) = (labeled["usage"].as_array().unwrap().iter().map(|u| u["seconds"].as_i64().unwrap()).sum::<i64>(), &labeled["totals"]);
                assert_eq!(used, noted.len() as i64, "{round} {d} {t}");
                if again.contains(d) {
                    save_day_total(&live, d, t).unwrap();
                }
            }
            let streaks = [&first, &*live].map(|conn| streak_input(conn, &json!({})).unwrap()["minutes"].take());
            for (d, minutes) in streaks[0].as_object().unwrap().iter().filter(|(d, _)| !ours.contains(d)) {
                assert_eq!(&streaks[1][d], minutes);
            }
        }
    }
}
