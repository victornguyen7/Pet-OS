use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager, State};

use crate::classifier::{model, Model, Own};
use crate::db::{lock, Db};
use crate::rules::labels::{classify, label_day, open_site, Guess, Mode, Rules, Source, Thing};

// ---- Modes: the rules are in rules/labels.rs; today's spans and the user's declarations come from here ----

/// A declaration ends at the local midnight after it was made, so "Relax" left on in the evening does
/// not label the next morning. Every reader calls this first, since the app may have been shut overnight.
pub(crate) fn expire(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE mode_declaration SET ended_at = strftime('%Y-%m-%dT%H:%M:%SZ', date(started_at, 'localtime', '+1 day'), 'utc')
         WHERE ended_at IS NULL AND date(started_at, 'localtime') < date('now', 'localtime')",
        [],
    )?;
    Ok(())
}

/// Ends the declaration in force, and starts a new one unless `mode` is None ("decide for me").
pub(crate) fn declare(conn: &Connection, mode: Option<&str>) -> rusqlite::Result<()> {
    expire(conn)?;
    // the new one first: a mode the table refuses must leave the old declaration in force
    let new = match mode {
        Some(mode) => {
            conn.execute("INSERT INTO mode_declaration (started_at, mode) VALUES (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), ?1)", [mode])?;
            conn.last_insert_rowid()
        }
        None => 0,
    };
    conn.execute(
        "UPDATE mode_declaration SET ended_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now') WHERE ended_at IS NULL AND id != ?1",
        [new],
    )?;
    Ok(())
}

pub(crate) fn declared(conn: &Connection) -> rusqlite::Result<Option<String>> {
    expire(conn)?;
    conn.query_row("SELECT mode FROM mode_declaration WHERE ended_at IS NULL", [], |r| r.get(0)).optional()
}

/// Rows that started on one local day: `?1` is "YYYY-MM-DD", or NULL for today. A string that is no
/// day matches nothing. The two days around it are for the index on started_at, which is in UTC: years of history
/// need not be read for one day.
pub(crate) const ON_DAY: &str = "date(started_at, 'localtime') = coalesce(?1, date('now', 'localtime'))
    AND started_at >= date(coalesce(?1, date('now', 'localtime')), '-1 day') AND started_at < date(coalesce(?1, date('now', 'localtime')), '+2 days')";

/// Pages, each with the user's fix for it, if any.
const PAGES: &str = "activity_span LEFT JOIN (SELECT domain AS d, title AS t, mode AS fix FROM mode_fix) ON d = domain AND t = title";
/// What was saved with a page, as `Guess` in rules/labels.rs.
const GUESS: &str = "CASE WHEN sure < least THEN 'unsure' ELSE guess END";

/// What label_day in rules/labels.rs needs for one local day (today when `day` is None), with times as
/// epoch seconds.
pub(crate) fn mode_input(conn: &Connection, day: Option<&str>) -> rusqlite::Result<Value> {
    // SQLite writes each list as JSON text
    let list = |fields: &str, from: &str| -> rusqlite::Result<Value> {
        let text: String = conn.query_row(
            &format!("SELECT json_group_array(json_object({fields})) FROM (SELECT * FROM {from} ORDER BY id)"),
            [day],
            |r| r.get(0),
        )?;
        Ok(serde_json::from_str(&text).unwrap_or_default())
    };
    expire(conn)?;
    let span = "'start', unixepoch(started_at), 'end', unixepoch(ended_at)";
    Ok(json!({
        "apps": list(&format!("{span}, 'app', app, 'bundle_id', bundle_id"), &format!("app_span WHERE {ON_DAY}"))?,
        "pages": list(&format!("{span}, 'domain', domain, 'fix', fix, 'guess', {GUESS}"), &format!("{PAGES} WHERE {ON_DAY}"))?,
        "sessions": list(span, &format!("session WHERE ended_at IS NOT NULL AND {ON_DAY}"))?,
        "rules": rule_map(conn)?,
        // a declaration ends by the midnight after it was made (expire), so it belongs to the day it
        // started on; one still in force runs until now
        "declarations": list(
            "'start', unixepoch(started_at), 'end', unixepoch(coalesce(ended_at, 'now')), 'mode', mode",
            &format!("mode_declaration WHERE {ON_DAY}"),
        )?,
    }))
}

/// The answered rules as { key: mode }, the shape rules/labels.rs takes.
pub(crate) fn rule_map(conn: &Connection) -> rusqlite::Result<Value> {
    conn.query_row("SELECT json_group_object(key, mode) FROM app_rule WHERE mode IS NOT NULL", [], |r| r.get::<_, String>(0))
        .map(|text| serde_json::from_str(&text).unwrap_or_default())
}

/// One local day ("YYYY-MM-DD"; today when `day` is None): its labeled stretches, the seconds per
/// mode, what to ask about, and the time per app and site, with every site by name (R-5).
#[tauri::command(async)]
pub(crate) fn modes_day(app: AppHandle, day: Option<String>) -> Result<Value, String> {
    let input = mode_input(&lock(&app.state::<Db>().0), day.as_deref()).map_err(|e| e.to_string())?;
    let mut labeled = label_day(&serde_json::from_value(input).map_err(|e| e.to_string())?);
    // the model file may say more about a site now than when its pages were noted
    if let (Some(model), Some(asks)) = (model(), labeled["unknown"].as_array_mut()) {
        asks.retain(|ask| ask["site"] != true || model.own(ask["key"].as_str().unwrap_or_default()).is_none());
    }
    name_sites(&mut labeled);
    Ok(labeled)
}

/// The mode the user has declared, if any. Pass `set` to change it: "study", "work", "relax", "life", or "" for none.
#[tauri::command]
pub(crate) fn declared_mode(db: State<Db>, set: Option<String>) -> Result<Option<String>, String> {
    let conn = lock(&db.0);
    if let Some(mode) = set {
        declare(&conn, Some(mode.as_str()).filter(|m| !m.is_empty())).map_err(|e| e.to_string())?;
    }
    declared(&conn).map_err(|e| e.to_string())
}

// ---- Learned rules (PR-2): what the user said an app or site is for. Asked once, kept in app_rule. ----

/// Whether the user has made this app (by bundle ID, or by name if it has none) or site Private.
pub(crate) fn is_private(conn: &Connection, key: &str) -> rusqlite::Result<bool> {
    conn.query_row("SELECT EXISTS (SELECT 1 FROM app_rule WHERE key = lower(?1) AND mode = 'private')", [key], |r| r.get(0))
}

/// Saves an answer. A Private one also takes the name off what was already recorded: the app's past
/// spans become "Private", and the site's pages and their fixes are deleted.
pub(crate) fn set_rule(conn: &Connection, key: &str, name: &str, mode: &str) -> rusqlite::Result<()> {
    // every finished day is labeled again with the new answer (days_to_total in db.rs)
    conn.execute("DELETE FROM day_total", [])?;
    conn.execute(
        "INSERT INTO app_rule (key, name, mode) VALUES (lower(?1), ?2, ?3) ON CONFLICT (key) DO UPDATE SET mode = ?3",
        (key, name, mode),
    )?;
    if mode == "private" {
        make_private(conn, key)?;
    }
    Ok(())
}

/// Takes the name of an app or site off everything noted so far.
pub(crate) fn make_private(conn: &Connection, key: &str) -> rusqlite::Result<()> {
    forget_private(conn, key)?;
    conn.execute("UPDATE app_span SET app = 'Private', bundle_id = NULL WHERE lower(coalesce(bundle_id, app)) = lower(?1)", [key])?;
    conn.execute("DELETE FROM activity_span WHERE lower(domain) = lower(?1)", [key])?;
    Ok(())
}

/// Forgets an answer, so the pet may ask again. The saved day totals go, as in set_rule.
pub(crate) fn forget_rule(conn: &Connection, key: &str) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM day_total", [])?;
    conn.execute("DELETE FROM app_rule WHERE key = ?1", [key])?;
    conn.execute("DELETE FROM card WHERE key = 'page:' || ?1", [key])?;
    Ok(())
}

pub(crate) fn rules(conn: &Connection) -> rusqlite::Result<Vec<Value>> {
    let mut rows: Vec<(String, String, String)> = conn
        .prepare("SELECT key, name, mode FROM app_rule WHERE mode IS NOT NULL")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (key, name, _) in &mut rows {
        // ponytail: a site answered before sites had names was stored under its address, and nothing in
        // the row says it is a site. An app with no bundle ID whose name has a dot in it is renamed too.
        if name.to_lowercase() == *key && key.contains('.') {
            *name = site_name(name);
        }
    }
    rows.sort_by_key(|(_, name, _)| name.to_lowercase());
    Ok(rows.into_iter().map(|(key, name, mode)| json!({ "key": key, "name": name, "mode": mode })).collect())
}

// ---- The classifier (B-2): asked here, never by a rule. What it reads is put together from the database ----

/// How long before a page still counts as near it, how many of those are read, and how long each was open at
/// least (training/pick_visits.py).
const NEAR_SECS: i64 = 600;
const NEAR_COUNT: usize = 3;
const NEAR_LEAST_SECS: i64 = 5;

/// What was open in the 10 minutes before a page that came to the front at `start`: the last 3 apps and pages, the
/// oldest first, as the classifier was trained to read them. A Private app is only the word "Private".
pub(crate) fn near_titles(conn: &Connection, domain: &str, title: &str, start: i64) -> rusqlite::Result<String> {
    let recent = |name: &str, from: &str| {
        format!(
            "SELECT started_at, ended_at, {name} AS name FROM {from}
             AND started_at >= strftime('%Y-%m-%dT%H:%M:%SZ', ?1 - ?2, 'unixepoch') AND started_at < strftime('%Y-%m-%dT%H:%M:%SZ', ?1, 'unixepoch')
             AND unixepoch(ended_at) - unixepoch(started_at) > ?3"
        )
    };
    let (apps, pages) = (recent("app", "app_span WHERE app <> 'Google Chrome'"), recent("title || ' (' || domain || ')'", "activity_span WHERE 1"));
    let mut stmt = conn.prepare_cached(&format!("{apps} UNION ALL {pages} ORDER BY started_at DESC, ended_at DESC, name DESC"))?;
    let me = format!("{title} ({domain})");
    let mut names: Vec<String> = Vec::new();
    for name in stmt.query_map((start, NEAR_SECS, NEAR_LEAST_SECS), |r| r.get::<_, String>(2))? {
        let name = name?;
        if name != me && !names.contains(&name) {
            names.push(name);
            if names.len() == NEAR_COUNT {
                break;
            }
        }
    }
    names.reverse();
    Ok(names.join(NEAR_JOIN))
}

const NEAR_JOIN: &str = " \n "; // as in training/train.py

/// What is saved with a page: the mode, how sure the model is, and how sure it has to be. Asked only on mixed sites
/// and on those without a rule. The author's own lists need no model: a mode, and nothing about how sure.
#[allow(clippy::type_complexity)]
pub(crate) fn guess_page(conn: &Connection, model: Option<&Model>, domain: &str, title: &str, start: i64) -> rusqlite::Result<(Option<String>, Option<f64>, Option<f64>)> {
    let Some(model) = model else { return Ok((None, None, None)) };
    let own = model.own(domain);
    if let Some(Own::Is(mode)) = own {
        return Ok((word(mode), None, None));
    }
    let answered = || conn.query_row("SELECT EXISTS (SELECT 1 FROM app_rule WHERE key = lower(?1) AND mode IS NOT NULL)", [domain], |r| r.get::<_, bool>(0));
    if (own.is_none() && !open_site(domain)) || answered()? {
        return Ok((None, None, None));
    }
    let (mode, sure) = model.guess(domain, title, &near_titles(conn, domain, title, start)?);
    if !sure.is_finite() {
        return Ok((None, None, None)); // SQLite would store it as nothing, which means "from the author's own list"
    }
    Ok((word(mode), Some(sure), Some(model.cutoff)))
}

/// "study", as in the database.
fn word(mode: Mode) -> Option<String> {
    json!(mode).as_str().map(Into::into)
}

/// A mode, or what was saved with a page, as the rules have it. None for anything else.
fn read<T: serde::de::DeserializeOwned>(word: Option<String>) -> Option<T> {
    serde_json::from_value(json!(word?)).ok()
}

/// How sure a guess of Relax must be to count as drift; below it the keeper hears "maybe". The day's labels do not use it.
const VERY_SURE: f64 = 0.85;

/// The fix for the page in front and the guess saved with it, for the keeper. None if that page was not the last one noted.
pub(crate) fn page_signals(conn: &Connection, url: &str) -> rusqlite::Result<(Option<Mode>, Option<Guess>)> {
    conn.query_row(
        "SELECT (SELECT mode FROM mode_fix f WHERE f.domain = a.domain AND f.title = a.title),
                 CASE WHEN sure < least THEN 'unsure' WHEN guess = 'relax' AND sure < ?2 THEN 'maybe' ELSE guess END FROM activity_span a WHERE id = (SELECT max(id) FROM activity_span) AND url = ?1",
        (url, VERY_SURE),
        |r| Ok((read(r.get(0)?), read(r.get(1)?))),
    )
    .optional()
    .map(Option::unwrap_or_default)
}

// ---- Fixes (L-1 to L-3): the user's word about one page. Only that is ever kept as a label, never a guess ----

/// A title without the counter in front of it: "(3) Chat" and "(99+) Chat" are "Chat". Four digits are a year.
pub(crate) fn uncounted(title: &str) -> &str {
    let Some((count, rest)) = title.strip_prefix('(').and_then(|t| t.split_once(") ")) else { return title };
    let digits = count.strip_suffix('+').unwrap_or(count);
    if (1..=3).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit()) { rest } else { title }
}

/// The title under which the user labeled this page, the newest if there are several: the same one, apart from a counter.
pub(crate) fn fixed_title(conn: &Connection, domain: &str, title: &str) -> rusqlite::Result<Option<String>> {
    let mut stmt = conn.prepare_cached("SELECT title FROM mode_fix WHERE domain = ?1 ORDER BY fixed_at DESC, id DESC")?;
    for fixed in stmt.query_map([domain], |r| r.get::<_, String>(0))? {
        let fixed = fixed?;
        if uncounted(&fixed) == uncounted(title) {
            return Ok(Some(fixed));
        }
    }
    Ok(None)
}

/// The days on which a page was open are counted again, past ones too; no other day changes.
fn recount(conn: &Connection, domain: &str, title: &str) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM day_total WHERE day IN (SELECT date(started_at, 'localtime') FROM activity_span WHERE domain = ?1 AND title = ?2)",
        (domain, title),
    )?;
    Ok(())
}

/// Saves the user's word about the page of one stretch, with what the classifier reads. It holds for every page with
/// this site and title. `test`: it answers the day's random question; that is settled by the first answer, because later the
/// guess or the first answer was in view. False if the page is gone, or its site is Private.
/// Call it inside a transaction.
pub(crate) fn save_fix(conn: &Connection, span: i64, mode: &str, test: bool) -> rusqlite::Result<bool> {
    let page: Option<(String, String, i64)> = conn
        .query_row("SELECT domain, title, unixepoch(started_at) FROM activity_span WHERE id = ?1", [span], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?;
    let Some((domain, title, start)) = page else { return Ok(false) };
    if is_private(conn, &domain)? {
        return Ok(false);
    }
    let near = near_titles(conn, &domain, &title, start)?;
    conn.execute(
        "INSERT INTO mode_fix (domain, title, near, mode, fixed_at, test) VALUES (?1, ?2, ?3, ?4, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), ?5)
         ON CONFLICT (domain, title) DO UPDATE SET near = ?3, mode = ?4, fixed_at = excluded.fixed_at",
        (&domain, &title, near, mode, test),
    )?;
    recount(conn, &domain, &title)?;
    Ok(true)
}

/// Takes back a fix. The pet may ask about the page again.
fn forget_fix(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    let page: Option<(String, String)> =
        conn.query_row("SELECT domain, title FROM mode_fix WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    let Some((domain, title)) = page else { return Ok(()) };
    conn.execute("DELETE FROM mode_fix WHERE id = ?1", [id])?;
    conn.execute(
        "DELETE FROM card WHERE about IN (SELECT 'span:' || id FROM activity_span WHERE domain = ?1 AND title = ?2)",
        (&domain, &title),
    )?;
    recount(conn, &domain, &title)
}

/// An app or site became Private: its fixes go, and its name goes from what was kept with the others.
fn forget_private(conn: &Connection, key: &str) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM mode_fix WHERE lower(domain) = lower(?1)", [key])?;
    let apps: Vec<String> = conn
        .prepare("SELECT DISTINCT app FROM app_span WHERE lower(coalesce(bundle_id, app)) = lower(?1)")?
        .query_map([key], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let site = format!(" ({})", key.to_lowercase());
    let all: Vec<(i64, String)> =
        conn.prepare("SELECT id, near FROM mode_fix WHERE near <> ''")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    for (id, near) in all {
        let kept: Vec<&str> = near
            .split(NEAR_JOIN)
            .filter(|name| !name.to_lowercase().ends_with(&site))
            .map(|name| if apps.iter().any(|app| app == name) { "Private" } else { name })
            .collect();
        conn.execute("UPDATE mode_fix SET near = ?1 WHERE id = ?2 AND near <> ?1", (kept.join(NEAR_JOIN), id))?;
    }
    Ok(())
}

/// A page of today, for the list in Day.
#[derive(Serialize, Debug, PartialEq)]
pub(crate) struct Page {
    id: i64, // its latest stretch
    pub(crate) title: String,
    site: String,
    mode: Option<Mode>, // of the page itself: not smoothed, and without "Right now I'm ..."
    source: Option<Source>,
    seconds: i64,
}

/// Without a page whose test card waits: its guess would be in view before the answer (L-4). The card is in Day too.
pub(crate) fn pages_on_day(conn: &Connection) -> rusqlite::Result<Vec<Page>> {
    let rules: Rules = serde_json::from_value(rule_map(conn)?).unwrap_or_default();
    // with max(id), SQLite takes the other columns from that row
    conn.prepare(&format!(
        "SELECT max(id), title, domain, fix, {GUESS}, sum(unixepoch(ended_at) - unixepoch(started_at)) FROM {PAGES}
         WHERE {} AND (domain, title) NOT IN (SELECT site, name FROM {} WHERE test) GROUP BY domain, title ORDER BY 1 DESC",
        ON_DAY.replace("?1", "NULL"),
        crate::cards::ON_PAGES
    ))?
    .query_map([], |r| {
        let domain: String = r.get(2)?;
        let thing = Thing { domain: Some(domain.clone()), fix: read(r.get(3)?), guess: read(r.get(4)?), ..Default::default() };
        let (mode, mut source) = classify(&thing, None, &rules, false);
        let id = r.get(0)?;
        if id < 0 && source == Some(Source::Guess) {
            source = Some(Source::Learned); // from Study Pet (import.rs): the user's answer about the site
        }
        Ok(Page { id, title: r.get(1)?, site: site_name(&domain), mode, source, seconds: r.get(5)? })
    })?
    .collect()
}

/// Today's pages, the newest first, each once. A Private site has none.
#[tauri::command(async)]
pub(crate) fn pages_today(db: State<Db>) -> Result<Vec<Page>, String> {
    pages_on_day(&lock(&db.0)).map_err(|e| e.to_string())
}

/// The stretch has another page's title by now, so the click was not about it.
pub(crate) const CHANGED: &str = "the page has changed";

/// Saves the mode picked for a page in Day, if it is still the page that was shown.
fn fix_shown(conn: &Connection, span: i64, title: &str, site: &str, mode: &str) -> Result<(), String> {
    const GONE: &str = "this page is not there any more";
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let (now, domain): (String, String) = tx
        .query_row("SELECT title, domain FROM activity_span WHERE id = ?1", [span], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
        .map_err(|e| e.to_string())?
        .ok_or(GONE)?;
    // the site too: SQLite gives the number of a deleted stretch again
    if uncounted(&now) != uncounted(title) || site_name(&domain) != site {
        return Err(CHANGED.into());
    }
    if !save_fix(&tx, span, mode, false).map_err(|e| e.to_string())? {
        return Err(GONE.into());
    }
    tx.commit().map_err(|e| e.to_string())
}

/// L-1: the user picks the mode of a page in Day. `span`, `title` and `site`: of the `Page` that was shown.
#[tauri::command(async)]
pub(crate) fn fix_page(db: State<Db>, span: i64, title: String, site: String, mode: String) -> Result<(), String> {
    fix_shown(&lock(&db.0), span, &title, &site, &mode)?;
    crate::cards::changed();
    Ok(())
}

/// L-2: every fix, the newest first. Pass `forget` to delete one.
#[tauri::command(async)]
pub(crate) fn fixes(db: State<Db>, forget: Option<i64>) -> Result<Vec<Value>, String> {
    let conn = lock(&db.0);
    if let Some(id) = forget {
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        forget_fix(&tx, id).and_then(|()| tx.commit()).map_err(|e| e.to_string())?;
        crate::cards::changed();
    }
    all_fixes(&conn).map_err(|e| e.to_string())
}

fn all_fixes(conn: &Connection) -> rusqlite::Result<Vec<Value>> {
    conn.prepare("SELECT id, title, domain, mode FROM mode_fix ORDER BY fixed_at DESC, id DESC")?
        .query_map([], |r| {
            let domain: String = r.get(2)?;
            Ok(json!({ "id": r.get::<_, i64>(0)?, "title": r.get::<_, String>(1)?, "site": site_name(&domain), "mode": r.get::<_, String>(3)? }))
        })?
        .collect()
}

// ---- R-5: a site is shown by its name, never by its address ----

// ponytail: a short fixed list; a site also covers its subdomains. Any other site is named after the
// first part of its address, which can be clumsy ("Blog"). Add a site here when its name annoys.
const SITE_NAMES: &[(&str, &str)] = &[
    ("youtube.com", "YouTube"),
    ("music.youtube.com", "YouTube Music"),
    ("google.com", "Google"),
    ("docs.google.com", "Google Docs"),
    ("drive.google.com", "Google Drive"),
    ("mail.google.com", "Gmail"),
    ("calendar.google.com", "Google Calendar"),
    ("classroom.google.com", "Google Classroom"),
    ("instructure.com", "Canvas"),
    ("gradescope.com", "Gradescope"),
    ("piazza.com", "Piazza"),
    ("khanacademy.org", "Khan Academy"),
    ("coursera.org", "Coursera"),
    ("edx.org", "edX"),
    ("quizlet.com", "Quizlet"),
    ("overleaf.com", "Overleaf"),
    ("wolframalpha.com", "WolframAlpha"),
    ("wikipedia.org", "Wikipedia"),
    ("github.com", "GitHub"),
    ("stackoverflow.com", "Stack Overflow"),
    ("chatgpt.com", "ChatGPT"),
    ("claude.ai", "Claude"),
    ("notion.so", "Notion"),
    ("linkedin.com", "LinkedIn"),
    ("indeed.com", "Indeed"),
    ("joinhandshake.com", "Handshake"),
    ("glassdoor.com", "Glassdoor"),
    ("leetcode.com", "LeetCode"),
    ("neetcode.io", "NeetCode"),
    ("ratemyprofessors.com", "Rate My Professors"),
    ("meet.google.com", "Google Meet"),
    ("zoom.us", "Zoom"),
    ("webex.com", "Webex"),
    ("doordash.com", "DoorDash"),
    ("ubereats.com", "Uber Eats"),
    ("ebay.com", "eBay"),
    ("netflix.com", "Netflix"),
    ("twitch.tv", "Twitch"),
    ("tiktok.com", "TikTok"),
    ("instagram.com", "Instagram"),
    ("facebook.com", "Facebook"),
    ("x.com", "X"),
    ("twitter.com", "X"),
    ("reddit.com", "Reddit"),
    ("hulu.com", "Hulu"),
    ("disneyplus.com", "Disney+"),
    ("primevideo.com", "Prime Video"),
    ("open.spotify.com", "Spotify"),
    ("soundcloud.com", "SoundCloud"),
    ("music.apple.com", "Apple Music"),
];

/// "www.youtube.com" -> "YouTube"; a site not on the list -> the first part of its address, capitalised.
pub(crate) fn site_name(domain: &str) -> String {
    let lower = domain.to_lowercase();
    let host = lower.strip_prefix("www.").unwrap_or(&lower);
    let parts: Vec<&str> = host.split('.').collect();
    // "en.wikipedia.org" tries itself, then "wikipedia.org", as category() in rules/labels.rs does
    for i in 0..parts.len() {
        let tail = parts[i..].join(".");
        if let Some((_, name)) = SITE_NAMES.iter().find(|(site, _)| *site == tail) {
            return name.to_string();
        }
    }
    // a bare word (localhost) or a number (127.0.0.1) has no name in it
    if parts.len() < 2 || !parts[0].chars().any(char::is_alphabetic) {
        return host.to_string();
    }
    let mut first = parts[0].chars();
    first.next().map(|c| c.to_uppercase().chain(first).collect()).unwrap_or_default()
}

/// Puts names in what label_day returns: each site in `unknown` is renamed, and `usage`
/// becomes [{ name, seconds }], longest first, with two addresses of one site added together.
pub(crate) fn name_sites(day: &mut Value) {
    let named = |row: &Value| {
        let name = row["name"].as_str().unwrap_or_default();
        if row["site"] == true { site_name(name) } else { name.to_string() }
    };
    for ask in day["unknown"].as_array_mut().into_iter().flatten() {
        let name = named(ask);
        ask["name"] = json!(name);
    }
    let mut totals: Vec<(String, i64)> = Vec::new();
    for row in day["usage"].as_array().into_iter().flatten() {
        let (name, seconds) = (named(row), row["seconds"].as_i64().unwrap_or(0));
        match totals.iter_mut().find(|(n, _)| *n == name) {
            Some(total) => total.1 += seconds,
            None => totals.push((name, seconds)),
        }
    }
    totals.sort_by_key(|(_, seconds)| -seconds);
    day["usage"] = totals.into_iter().map(|(name, seconds)| json!({ "name": name, "seconds": seconds })).collect();
}

/// Every answer the pet remembers. Pass `key`, `name` and `mode` to save one; an empty `mode` forgets it,
/// and the pet may then ask again.
#[tauri::command]
pub(crate) fn learned(db: State<Db>, key: Option<String>, name: Option<String>, mode: Option<String>) -> Result<Vec<Value>, String> {
    let conn = lock(&db.0);
    if let (Some(key), Some(mode)) = (key, mode) {
        if mode.is_empty() {
            forget_rule(&conn, &key)
        } else {
            set_rule(&conn, &key, name.as_deref().unwrap_or(&key), &mode)
        }
        .map_err(|e| e.to_string())?;
        crate::cards::changed();
    }
    rules(&conn).map_err(|e| e.to_string())
}

// ---- Focus keeper settings: the voice of the pet's lines, the opt-in block (ladder step 4), and
// how long a run of study or work is before the pet suggests a break ----

/// True while the keeper is on (Keeper in rules/drift.rs). The front-app monitor sets it with each sample.
pub(crate) static KEEPER_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Minutes of study or work before a break is suggested. 0 is never; 50 when unset or unreadable.
pub(crate) fn break_after(conn: &Connection) -> rusqlite::Result<i64> {
    Ok(crate::db::setting(conn, "break_after_min")?.and_then(|v| v.parse().ok()).unwrap_or(50))
}

/// { personality: "gentle" | "sassy" | "roast", block: bool, break_after: minutes }. Pass any to
/// change it; the pet reads its voice each time it looks for something to say.
#[tauri::command]
pub(crate) fn keeper(db: State<Db>, personality: Option<String>, block: Option<bool>, break_after: Option<i64>) -> Result<Value, String> {
    let conn = lock(&db.0);
    let set = |key: &str, value: &str| conn.execute("INSERT OR REPLACE INTO setting (key, value) VALUES (?1, ?2)", (key, value));
    if let Some(p) = personality.filter(|p| ["gentle", "sassy", "roast"].contains(&p.as_str())) {
        set("personality", &p).map_err(|e| e.to_string())?;
    }
    if let Some(on) = block {
        set("block_drift", if on { "1" } else { "0" }).map_err(|e| e.to_string())?;
    }
    // up to 10 hours; anything else is left as it was
    if let Some(minutes) = break_after.filter(|m| (0..=600).contains(m)) {
        set("break_after_min", &minutes.to_string()).map_err(|e| e.to_string())?;
    }
    let get = |key: &str| crate::db::setting(&conn, key).map_err(|e| e.to_string());
    Ok(json!({
        "personality": get("personality")?.unwrap_or_else(|| "gentle".into()),
        "block": get("block_drift")?.as_deref() == Some("1"),
        "break_after": self::break_after(&conn).map_err(|e| e.to_string())?,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::record_page;
    use crate::db::init_db;

    const T: i64 = 1_798_000_000;

    fn made_up() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        init_db(&conn).unwrap();
        conn
    }
    fn span(conn: &Connection, table: &str, start: i64, secs: i64, names: &[&str]) {
        let columns = if table == "app_span" { "app" } else { "domain, title, url" };
        let values: Vec<String> = names.iter().map(|n| format!("'{n}'")).collect();
        conn.execute(
            &format!("INSERT INTO {table} (started_at, ended_at, {columns}) VALUES (strftime('%Y-%m-%dT%H:%M:%SZ', ?1, 'unixepoch'), strftime('%Y-%m-%dT%H:%M:%SZ', ?1 + ?2, 'unixepoch'), {})", values.join(", ")),
            (start, secs),
        )
        .unwrap();
    }
    fn saved(conn: &Connection) -> Vec<(String, Option<String>, Option<f64>)> {
        conn.prepare("SELECT title, guess, sure FROM activity_span ORDER BY id").unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap()
            .collect::<rusqlite::Result<_>>().unwrap()
    }

    #[test]
    fn what_was_open_in_the_ten_minutes_before() {
        let conn = made_up();
        span(&conn, "activity_span", T - 601, 60, &["old.example", "Too early", ""]);
        span(&conn, "activity_span", T - 600, 60, &["a.example", "First", ""]);
        span(&conn, "app_span", T - 540, 60, &["Preview"]);
        span(&conn, "app_span", T - 480, 60, &["Google Chrome"]);
        span(&conn, "activity_span", T - 480, 60, &["b.example", "Me", ""]); // this page itself, earlier
        span(&conn, "activity_span", T - 420, 60, &["a.example", "First", ""]); // again: named once, where it was last
        span(&conn, "app_span", T - 360, 5, &["Glance"]); // not over 5 seconds
        span(&conn, "activity_span", T, 60, &["c.example", "After", ""]);
        assert_eq!(near_titles(&conn, "b.example", "Me", T).unwrap(), "Preview \n First (a.example)");
        span(&conn, "app_span", T - 300, 60, &["Private"]);
        span(&conn, "activity_span", T - 240, 60, &["c.example", "", ""]);
        assert_eq!(near_titles(&conn, "b.example", "Me", T).unwrap(), "First (a.example) \n Private \n  (c.example)"); // the last three
        assert_eq!(near_titles(&conn, "b.example", "Me", T - 2000).unwrap(), "");
    }

    #[test]
    fn a_page_is_guessed_once_and_again_when_its_title_changes() {
        let (conn, model) = (made_up(), crate::classifier::tests::model());
        let note = |url: &str, title: &str, at: i64| assert!(record_page(&conn, Some(&model), url, title, T + at).unwrap());
        note("https://github.com/a", "Standup", 0);
        let first = saved(&conn);
        assert!(first[0].1.as_deref() == Some("work") && first[0].2.unwrap() > 0.9);
        // not asked at each sample: a mark made by hand stays
        conn.execute("UPDATE activity_span SET sure = 0.123", []).unwrap();
        note("https://github.com/a", "Standup", 5);
        assert_eq!(saved(&conn)[0].2, Some(0.123));
        note("https://github.com/a", "Lecture", 10);
        assert_eq!((saved(&conn).len(), saved(&conn)[0].1.as_deref()), (1, Some("study")));
        // a site without a rule is asked about; one with a rule, or an answer, or from the author's own lists is not
        note("https://news.example.com/", "maybe", 15);
        note("https://canvas.school.edu/", "Sale", 20);
        conn.execute("INSERT INTO app_rule (key, name, mode) VALUES ('blog.example.com', 'Blog', 'relax')", []).unwrap();
        note("https://blog.example.com/", "Lecture", 25);
        note("https://dorm.example.edu/", "Lecture", 30);
        note("https://lab.example.edu/", "Sale", 35);
        let all = saved(&conn);
        assert!(all[1].2.is_some_and(|sure| sure < model.cutoff));
        assert_eq!((&all[2].1, &all[3].1, all[4].1.as_deref(), all[4].2, all[5].1.as_deref()), (&None, &None, Some("life"), None, Some("relax")));
        // what the day's labels and the keeper get to see
        let guesses: Vec<Value> = mode_input(&conn, Some(&day_of(&conn))).unwrap()["pages"].as_array().unwrap().iter().map(|p| p["guess"].clone()).collect();
        assert_eq!(guesses, [json!("study"), json!("unsure"), Value::Null, Value::Null, json!("life"), json!("relax")]);
        assert_eq!(page_signals(&conn, "https://lab.example.edu/").unwrap(), (None, Some(Guess::Is(Mode::Relax))));
        assert_eq!(page_signals(&conn, "https://github.com/a").unwrap(), (None, None)); // not the page in front
        // without a model the same pages are stored, and nothing else
        record_page(&conn, None, "https://github.com/b", "Lecture", T + 40).unwrap();
        assert_eq!(saved(&conn).last().unwrap(), &("Lecture".into(), None, None));
    }
    fn day_of(conn: &Connection) -> String {
        conn.query_row("SELECT date(started_at, 'localtime') FROM activity_span LIMIT 1", [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn a_later_model_changes_no_past_day() {
        let conn = made_up();
        record_page(&conn, Some(&crate::classifier::tests::model()), "https://github.com/a", "maybe", T).unwrap();
        record_page(&conn, None, "https://github.com/b", "b", T + 600).unwrap();
        conn.execute("UPDATE activity_span SET ended_at = strftime('%Y-%m-%dT%H:%M:%SZ', unixepoch(ended_at) + 300, 'unixepoch')", []).unwrap();
        let day = day_of(&conn);
        let totals = || label_day(&serde_json::from_value(mode_input(&conn, Some(&day)).unwrap()).unwrap())["totals"].clone();
        let before = totals();
        assert_eq!(before, json!({ "unknown": 600 }));
        // a model that believes itself sooner is used for a new page, and the old ones keep what they had to reach
        let mut eager = crate::classifier::tests::made_up();
        eager["cutoff"] = json!(0.0);
        let eager: Model = serde_json::from_value(eager).unwrap();
        record_page(&conn, Some(&eager), "https://github.com/c", "maybe", T + 10_000).unwrap();
        assert_eq!(totals(), before);
        assert_eq!(saved(&conn)[1], ("b".into(), None, None));
    }

    #[test]
    fn a_fix_holds_for_the_page_and_the_newest_wins() {
        let conn = made_up();
        let day = |back: i64| T - back * 86400;
        span(&conn, "activity_span", day(3), 600, &["github.com", "Repo", "u"]);
        span(&conn, "activity_span", day(2), 600, &["github.com", "Other", "u"]);
        span(&conn, "app_span", day(1) - 60, 60, &["Preview"]);
        span(&conn, "activity_span", day(1), 600, &["github.com", "Repo", "u"]);
        conn.execute("INSERT INTO day_total SELECT date(started_at, 'localtime'), 0, 0 FROM activity_span", []).unwrap();
        let totals = || conn.query_row("SELECT count(*) FROM day_total", [], |r| r.get::<_, i64>(0)).unwrap();
        assert!(save_fix(&conn, 3, "study", false).unwrap());
        // the two days with this page are counted again, and no other
        assert_eq!(totals(), 1);
        let input = |back| mode_input(&conn, Some(&conn.query_row("SELECT date(?1, 'unixepoch', 'localtime')", [day(back)], |r| r.get::<_, String>(0)).unwrap())).unwrap();
        assert_eq!([3, 2, 1].map(|back| input(back)["pages"][0]["fix"].clone()), [json!("study"), Value::Null, json!("study")]);
        assert!(save_fix(&conn, 1, "life", false).unwrap());
        let kept: Vec<(String, String, String, String)> = conn.prepare("SELECT domain, title, near, mode FROM mode_fix").unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap().collect::<rusqlite::Result<_>>().unwrap();
        assert_eq!(kept, [("github.com".into(), "Repo".into(), "".into(), "life".into())]); // with what was open before that stretch
        // the first answer settles whether it is a test: later ones were given with something in view
        let tests = || conn.query_row("SELECT group_concat(near || test) FROM mode_fix", [], |r| r.get::<_, String>(0)).unwrap();
        assert!(save_fix(&conn, 3, "work", true).unwrap());
        assert_eq!(tests(), "Preview0");
        assert!(save_fix(&conn, 2, "work", true).unwrap() && save_fix(&conn, 2, "study", false).unwrap());
        assert_eq!(tests(), "Preview0,1");
        conn.execute("DELETE FROM mode_fix WHERE title = 'Other'", []).unwrap();
        // no such page, no such mode
        assert!(!save_fix(&conn, 99, "study", false).unwrap() && save_fix(&conn, 3, "private", false).is_err() && save_fix(&conn, 3, "", false).is_err());
        // listed, and taken back: those days are counted once more
        let listed = all_fixes(&conn).unwrap();
        assert_eq!((listed.len(), &listed[0]["title"], &listed[0]["site"], &listed[0]["mode"]), (1, &json!("Repo"), &json!("GitHub"), &json!("work")));
        conn.execute("INSERT OR IGNORE INTO day_total SELECT date(started_at, 'localtime'), 0, 0 FROM activity_span", []).unwrap();
        forget_fix(&conn, listed[0]["id"].as_i64().unwrap()).unwrap();
        assert_eq!((all_fixes(&conn).unwrap().len(), totals(), input(1)["pages"][0]["fix"].clone()), (0, 1, Value::Null));
    }

    /// Each stretch: title, seconds, and its label in the day before smoothing.
    fn stretches(conn: &Connection) -> Vec<(String, i64, Option<Mode>)> {
        conn.prepare(&format!("SELECT title, unixepoch(ended_at) - unixepoch(started_at), domain, fix, {GUESS} FROM {PAGES} ORDER BY id")).unwrap()
            .query_map([], |r| {
                let thing = Thing { domain: r.get(2)?, fix: read(r.get(3)?), guess: read(r.get(4)?), ..Default::default() };
                Ok((r.get(0)?, r.get(1)?, classify(&thing, None, &Rules::new(), false).0))
            }).unwrap()
            .collect::<rusqlite::Result<_>>().unwrap()
    }

    #[test]
    fn a_fix_keeps_its_time_when_the_title_changes() {
        let (conn, model) = (made_up(), crate::classifier::tests::model());
        let url = "https://github.com/a";
        let note = |title: &str, from: i64, to: i64| (from..=to).step_by(5).for_each(|at| assert!(record_page(&conn, Some(&model), url, title, T + at).unwrap()));
        note("Sale", 0, 1800);
        assert_eq!(stretches(&conn), [("Sale".into(), 1800, Some(Mode::Relax))]);
        save_fix(&conn, 1, "study", false).unwrap();
        // a counter in front is the same page, for the keeper too, and comes and goes in one stretch
        for (i, title) in ["(1) Sale", "Sale", "(99+) Sale", "(2) Sale"].iter().enumerate() {
            note(title, 1805 + i as i64 * 5, 1805 + i as i64 * 5);
            assert_eq!(page_signals(&conn, url).unwrap().0, Some(Mode::Study), "{title}");
        }
        assert_eq!(stretches(&conn), [("Sale".into(), 1820, Some(Mode::Study))]);
        // another title is another page: a guess again, and the time before it stays Study
        note("Sale of lamps", 1825, 1900);
        note("Sale of chairs", 1905, 2000);
        assert_eq!(stretches(&conn), [("Sale".into(), 1820, Some(Mode::Study)), ("Sale of chairs".into(), 180, Some(Mode::Relax))]);
        assert_eq!(page_signals(&conn, url).unwrap(), (None, Some(Guess::Is(Mode::Relax))));
        // back to the labeled title: the other page does not get its mode
        note("(3) Sale", 2005, 2015);
        assert_eq!(stretches(&conn)[1..], [("Sale of chairs".into(), 180, Some(Mode::Relax)), ("Sale".into(), 15, Some(Mode::Study))]);
        // the same page on another visit, and the same title on another site
        record_page(&conn, Some(&model), url, "(7) Sale", T + 9000).unwrap();
        record_page(&conn, Some(&model), "https://claude.ai/a", "(7) Sale", T + 9005).unwrap();
        assert_eq!(stretches(&conn)[3..], [("Sale".into(), 0, Some(Mode::Study)), ("(7) Sale".into(), 5, Some(Mode::Relax))]);
        assert_eq!(all_fixes(&conn).unwrap().len(), 1);
    }

    #[test]
    fn a_timer_in_the_title_adds_one_stretch_and_no_more() {
        let conn = made_up();
        let note = |i: i64| record_page(&conn, None, "https://github.com/a", &format!("{i}:00 left"), T + i * 5).unwrap();
        (0..100).for_each(|i| assert!(note(i)));
        save_fix(&conn, 1, "study", false).unwrap();
        (100..300).for_each(|i| assert!(note(i)));
        assert_eq!(stretches(&conn), [("99:00 left".into(), 495, Some(Mode::Study)), ("299:00 left".into(), 1000, None)]);
    }

    #[test]
    fn only_a_counter_in_front_is_left_out() {
        for (title, page) in [("(1) Chat", "Chat"), ("(99+) Chat", "Chat"), ("(12) (3) Chat", "(3) Chat"), ("(2026) Report", "(2026) Report"), ("(1)", "(1)"), ("() Chat", "() Chat"), ("(+) Chat", "(+) Chat"), ("(a) Chat", "(a) Chat"), ("Chat (1) x", "Chat (1) x"), ("(1)Chat", "(1)Chat")] {
            assert_eq!(uncounted(title), page);
        }
    }

    #[test]
    fn of_two_labels_for_one_page_the_newest_wins() {
        let conn = made_up();
        for (i, title) in ["(1) Chat", "(2) Chat"].iter().enumerate() {
            span(&conn, "activity_span", T - 9000 + i as i64 * 1000, 600, &["github.com", title, "u"]);
        }
        save_fix(&conn, 2, "relax", false).unwrap();
        save_fix(&conn, 1, "study", false).unwrap();
        conn.execute("UPDATE mode_fix SET fixed_at = '2026-01-01T00:00:00Z' WHERE mode = 'relax'", []).unwrap();
        record_page(&conn, None, "https://github.com/a", "(2) Chat", T).unwrap();
        assert_eq!(page_signals(&conn, "https://github.com/a").unwrap().0, Some(Mode::Study));
    }

    #[test]
    fn white_space_in_a_title_is_one_space_and_changes_no_guess() {
        let (conn, model) = (made_up(), crate::classifier::tests::model());
        for (i, (title, kept)) in [("  Lecture \n  abc\t", "Lecture abc"), ("Standup\u{1c}\u{a0}notes", "Standup notes"), (" \n ", "")].iter().enumerate() {
            record_page(&conn, Some(&model), &format!("https://github.com/{i}"), title, T + i as i64 * 1000).unwrap();
            let (page, _, sure) = saved(&conn).pop().unwrap();
            assert_eq!((page.as_str(), sure), (*kept, Some(model.guess("github.com", title, "").1)));
            assert_eq!(model.guess("github.com", "", title), model.guess("github.com", "", kept));
        }
        // so a name in `near` can always be told from the next
        record_page(&conn, None, "https://bank.example/", "My \n balance", T + 9000).unwrap();
        record_page(&conn, None, "https://bank.example/", "My \n balance", T + 9010).unwrap();
        record_page(&conn, None, "https://github.com/z", "Repo", T + 9020).unwrap();
        save_fix(&conn, 5, "work", false).unwrap();
        set_rule(&conn, "bank.example", "Bank", "private").unwrap();
        assert_eq!(conn.query_row("SELECT near FROM mode_fix", [], |r| r.get::<_, String>(0)).unwrap(), "");
    }

    #[test]
    fn a_model_that_gives_no_number_gives_no_guess() {
        let conn = made_up();
        let mut broken = crate::classifier::tests::made_up();
        broken["words"]["lecture"] = json!([0, 0, 0, 5, 0]);
        let broken: Model = serde_json::from_value(broken).unwrap();
        record_page(&conn, Some(&broken), "https://github.com/a", "Lecture", T).unwrap();
        record_page(&conn, Some(&broken), "https://github.com/b", "Standup", T + 5).unwrap();
        assert_eq!(saved(&conn)[0], ("Lecture".into(), None, None));
        assert_eq!(saved(&conn)[1].1.as_deref(), Some("work"));
        assert_eq!(conn.query_row("SELECT least FROM activity_span WHERE id = 1", [], |r| r.get::<_, Option<f64>>(0)).unwrap(), None);
    }

    /// A page noted at T, with a guess that is this sure; none for one from the author's own lists.
    fn guessed(domain: &str, mode: &str, sure: Option<f64>) -> Connection {
        let conn = made_up();
        span(&conn, "activity_span", T, 600, &[domain, "Page", "u"]);
        conn.execute("UPDATE activity_span SET guess = ?1, sure = ?2, least = iif(?2 IS NULL, NULL, 0.6)", (mode, sure)).unwrap();
        conn
    }
    /// The step of the ladder after 5 minutes of Canvas and then 3 of the page.
    fn nudge(conn: &Connection, domain: &str) -> u8 {
        let mut keeper = crate::rules::drift::Keeper::default();
        let (fix, guess) = page_signals(conn, "u").unwrap();
        let page = |domain: &str, fix, guess| Thing { domain: Some(domain.into()), fix, guess, ..Default::default() };
        let mut watch = |at: i64, front: &Thing| keeper.watch(T + at, front, None, None, &Rules::new(), 0, false);
        assert!((0..=300).step_by(5).map(|at| watch(at, &page("canvas.school.edu", None, None)).on).last().unwrap());
        (305..=485).step_by(5).map(|at| watch(at, &page(domain, fix, guess)).step()).last().unwrap()
    }

    #[test]
    fn a_guess_of_relax_nudges_only_when_it_is_very_sure() {
        for (domain, steps) in [("docs.google.com", [0, 0, 2]), ("www.reddit.com", [2, 2, 2]), ("forum.example.com", [0, 0, 2])] {
            for (sure, step) in [0.6, 0.849, 0.85].into_iter().zip(steps) {
                let conn = guessed(domain, "relax", Some(sure));
                assert_eq!(nudge(&conn, domain), step, "{domain} {sure}");
                // the day is labeled from 60% on
                let day = day_of(&conn);
                assert_eq!(label_day(&serde_json::from_value(mode_input(&conn, Some(&day)).unwrap()).unwrap())["totals"], json!({ "relax": 600 }));
                // the user's word is no guess, whatever the model says
                save_fix(&conn, 1, "relax", false).unwrap();
                assert_eq!(nudge(&conn, domain), 2);
                save_fix(&conn, 1, "life", false).unwrap();
                assert_eq!(nudge(&conn, domain), 0);
            }
            assert_eq!(nudge(&guessed(domain, "relax", None), domain), 2); // the author's own list
            assert_eq!(nudge(&guessed(domain, "life", Some(0.6)), domain), 0);
        }
        // any other guess earns time from 60% on
        for mode in ["study", "work"] {
            assert_eq!(page_signals(&guessed("github.com", mode, Some(0.6)), "u").unwrap().1, read(Some(mode.into())));
        }
        assert_eq!(page_signals(&guessed("github.com", "study", Some(0.59)), "u").unwrap().1, Some(Guess::Unsure));
    }

    #[test]
    fn a_page_that_may_be_relax_counts_toward_the_fifteen_minutes() {
        let run = |sure: f64| {
            let (_, guess) = page_signals(&guessed("docs.google.com", "relax", Some(sure)), "u").unwrap();
            let mut keeper = crate::rules::drift::Keeper::default();
            (0..=1500).step_by(5).map(|at: i64| {
                let (domain, guess) = match at { 0..=300 => ("canvas.school.edu", None), 900..=930 => ("docs.google.com", guess), _ => ("netflix.com", None) };
                let front = Thing { domain: Some(domain.into()), guess, ..Default::default() };
                keeper.watch(T + at, &front, None, None, &Rules::new(), 0, false).on
            }).last().unwrap()
        };
        assert_eq!([0.59, 0.6, 0.849, 0.85].map(run), [true, false, false, false]); // below 60% it is an unknown page
    }

    #[test]
    fn nothing_private_stays_in_the_fixes() {
        let conn = made_up();
        conn.execute("INSERT INTO app_span (started_at, ended_at, app, bundle_id) VALUES (strftime('%Y-%m-%dT%H:%M:%SZ', ?1, 'unixepoch'), strftime('%Y-%m-%dT%H:%M:%SZ', ?1 + 60, 'unixepoch'), 'Diary', 'com.example.Diary')", [T - 300]).unwrap();
        span(&conn, "activity_span", T - 240, 60, &["bank.example", "My balance", "u"]);
        span(&conn, "activity_span", T - 180, 60, &["a.example", "Notes", "u"]);
        span(&conn, "activity_span", T, 600, &["github.com", "Repo", "u"]);
        assert!(save_fix(&conn, 1, "life", false).unwrap() && save_fix(&conn, 3, "work", false).unwrap());
        let near = || conn.query_row("SELECT near FROM mode_fix WHERE title = 'Repo'", [], |r| r.get::<_, String>(0)).unwrap();
        assert_eq!(near(), "Diary \n My balance (bank.example) \n Notes (a.example)");
        set_rule(&conn, "com.example.diary", "Diary", "private").unwrap();
        set_rule(&conn, "Bank.example", "Bank", "private").unwrap();
        assert_eq!((near().as_str(), all_fixes(&conn).unwrap().len()), ("Private \n Notes (a.example)", 1));
        assert!(!save_fix(&conn, 1, "life", false).unwrap());
    }

    #[test]
    fn the_pages_of_today_each_once() {
        let conn = made_up();
        let now = chrono::Utc::now().timestamp();
        let model = crate::classifier::tests::model();
        for (url, title, back) in [("https://github.com/a", "Standup", 4), ("https://canvas.school.edu/", "Essay", 3), ("https://github.com/b", "maybe", 2), ("https://github.com/a", "Standup", 1)] {
            record_page(&conn, Some(&model), url, title, now - back).unwrap();
        }
        let all = pages_on_day(&conn).unwrap();
        if all.iter().map(|p| p.seconds).sum::<i64>() < 3 {
            return; // it is midnight
        }
        let shown: Vec<_> = all.iter().map(|p| (p.id, p.title.as_str(), p.site.as_str(), p.mode, p.source)).collect();
        assert_eq!(shown, [
            (4, "Standup", "GitHub", Some(Mode::Work), Some(Source::Guess)),
            (3, "maybe", "GitHub", None, None),
            (2, "Essay", "Canvas", Some(Mode::Study), Some(Source::Rule)),
        ]);
        save_fix(&conn, 3, "life", false).unwrap();
        assert_eq!((pages_on_day(&conn).unwrap()[1].mode, pages_on_day(&conn).unwrap()[1].source), (Some(Mode::Life), Some(Source::Fixed)));
    }

    #[test]
    fn a_label_reaches_only_the_page_that_was_shown() {
        let conn = made_up();
        let note = |url: &str, title: &str, at: i64| assert!(record_page(&conn, None, url, title, T + at).unwrap());
        note("https://github.com/a", "Draft", 0);
        note("https://github.com/a", "Lecture", 5); // after the list was drawn
        assert_eq!(fix_shown(&conn, 1, "Draft", "GitHub", "life"), Err(CHANGED.into()));
        assert!(all_fixes(&conn).unwrap().is_empty());
        // a counter in front is the same page
        note("https://github.com/a", "(2) Lecture", 10);
        assert_eq!(fix_shown(&conn, 1, "(1) Lecture", "GitHub", "study"), Ok(()));
        assert_eq!(all_fixes(&conn).unwrap()[0]["title"], "(2) Lecture");
        assert!(fix_shown(&conn, 9, "Lecture", "GitHub", "study").is_err());
        // a site became Private, and another one's page with the same title got the number
        note("https://bank.example/", "Home", 100);
        set_rule(&conn, "bank.example", "Bank", "private").unwrap();
        note("https://forum.example.com/", "Home", 200);
        assert_eq!(fix_shown(&conn, 2, "Home", "Bank", "life"), Err(CHANGED.into()));
        assert_eq!(all_fixes(&conn).unwrap().len(), 1);
    }
}
