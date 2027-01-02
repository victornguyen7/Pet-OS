use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};

use rusqlite::{Connection, OptionalExtension};
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

use crate::classifier::Model;
use crate::db::{lock, setting, Db};
use crate::modes::{fixed_title, guess_page, uncounted};
use crate::wake::{just_slept, slept_at};

// ---- Pages from the Chrome extension (C-1): address, title and time, for pages the user allowed ----
//
// The extension (extension/) asks once per site and sends a sample every 5 s for an allowed
// page in front. Chrome starts a native-messaging host for it; that host is a two-line script that
// hands the bytes to the socket below, so nothing is recorded unless this app is running.

/// Two samples further apart than this are not joined: Chrome lost focus, or the laptop slept.
pub(crate) const GAP_SECS: i64 = 15;

/// PR-1, PR-11: what each connected copy of the extension last said, by link: (when, private, audio).
/// There is one copy per Chrome profile. A copy says "private" for an incognito window, a page showing
/// a password field, and whenever no window it can see has the keyboard, which is also true while
/// Chrome is behind another app or another profile's window is in front.
static SAID: std::sync::Mutex<BTreeMap<u64, (i64, bool, bool)>> = std::sync::Mutex::new(BTreeMap::new());
static NEXT_LINK: AtomicU64 = AtomicU64::new(0);

/// The allowed page in front in Chrome, as (when it was sent, site, address). The drift check reads it.
static FRONT_PAGE: std::sync::Mutex<Option<(i64, String, String)>> = std::sync::Mutex::new(None);

/// The site and address of the page in front in Chrome, if the extension named one in the last two samples.
pub(crate) fn front_page(now: i64) -> Option<(String, String)> {
    lock(&FRONT_PAGE).clone().filter(|(at, ..)| now - at <= 10).map(|(_, domain, url)| (domain, url))
}

/// PR-3: until when (epoch seconds) the pet looks away. Nothing is noted before then.
static AWAY_UNTIL: AtomicI64 = AtomicI64::new(0);
const AWAY_SECS: i64 = 15 * 60;

/// Nothing is noted while the pet has been told to look away.
pub(crate) fn paused(now: i64) -> bool {
    // never more than 15 minutes ahead: a clock set back must not blind the pet for days
    let limit = now + AWAY_SECS;
    now < AWAY_UNTIL.fetch_min(limit, Ordering::Relaxed).min(limit)
}

/// With no key, click or pointer move for this long, nobody is taken to be at the laptop.
// ponytail: one fixed limit. Something watched without input outside Chrome (a lecture in Zoom, a film
// in the TV app) stops counting after it; ask macOS who is holding the display awake if that hurts.
const IDLE_SECS: f64 = 5.0 * 60.0;

/// Seconds since the last key, click or pointer move.
pub(crate) fn idle_secs() -> f64 {
    #[cfg(target_os = "macos")]
    {
        #[link(name = "CoreGraphics", kind = "framework")]
        extern "C" {
            fn CGEventSourceSecondsSinceLastEventType(state: i32, event: u32) -> f64;
        }
        // kCGEventSourceStateCombinedSessionState, kCGAnyInputEventType
        unsafe { CGEventSourceSecondsSinceLastEventType(0, u32::MAX) }
    }
    #[cfg(not(target_os = "macos"))]
    0.0
}

/// Whether a sample should be dropped because nobody is there: `idle` seconds without input, unless
/// Chrome is in front playing sound (`watching`), since a lecture video has no input either.
pub(crate) fn nobody_there(idle: f64, watching: bool) -> bool {
    idle >= IDLE_SECS && !watching
}

/// The look-away shortcut and menu item: 15 minutes from `now`, or back to watching if it was already looking away.
/// Returns until when, 0 when watching again.
pub(crate) fn look_away(now: i64) -> i64 {
    let until = if now < AWAY_UNTIL.load(Ordering::Relaxed) { 0 } else { now + AWAY_SECS };
    AWAY_UNTIL.store(until, Ordering::Relaxed);
    until
}

/// The same, stored for the next start, and the pet says so.
pub(crate) fn toggle_away(app: &AppHandle) -> tauri::Result<()> {
    let until = look_away(chrono::Utc::now().timestamp());
    if let Err(e) = save_until(&lock(&app.state::<Db>().0), "away_until", until) {
        eprintln!("looking away is not stored: {e}"); // it still holds until the app ends
    }
    #[cfg(target_os = "macos")]
    crate::notch::tell(app, |pet, now| pet.told_to_look(now, until != 0));
    Ok(())
}

/// Stores under `key` when something ends, for the next start; 0: it is over.
pub(crate) fn save_until(conn: &Connection, key: &str, until: i64) -> rusqlite::Result<()> {
    if until == 0 {
        conn.execute("DELETE FROM setting WHERE key = ?1", [key])?;
    } else {
        conn.execute("INSERT OR REPLACE INTO setting (key, value) VALUES (?1, ?2)", (key, until.to_string()))?;
    }
    Ok(())
}

/// What is left at `now` of a look-away stored as `saved`: until when, 0 if it is over. At most 15 minutes.
fn still_away(saved: Option<&str>, now: i64) -> i64 {
    let until = saved.and_then(|s| s.parse().ok()).unwrap_or(0);
    if until > now { until.min(now + AWAY_SECS) } else { 0 }
}

/// A-10: looks away again if the last run ended while it did. Called before anything can note something.
pub(crate) fn resume_away(conn: &Connection, now: i64) -> rusqlite::Result<()> {
    let until = still_away(setting(conn, "away_until")?.as_deref(), now);
    AWAY_UNTIL.store(until, Ordering::Relaxed);
    save_until(conn, "away_until", until) // without a time that was too far away, or one that is over
}

/// The app's end of the link to the extension, for the one thing the app says after hello.
static EXTENSION: std::sync::Mutex<Option<UnixStream>> = std::sync::Mutex::new(None);

/// Ladder step 4: asks the extension to cover every page on `site` for `minutes`.
// ponytail: one link is kept, so with two Chrome profiles connected only the last one hears it.
pub(crate) fn block(site: &str, minutes: i64) {
    let frame = json!({ "block": site, "minutes": minutes }).to_string();
    if let Some(stream) = lock(&EXTENSION).as_mut() {
        let _ = stream.write_all(&(frame.len() as u32).to_ne_bytes()).and_then(|_| stream.write_all(frame.as_bytes()));
    }
}

/// One sample from the copy of the extension on `link`. Never which tab is playing sound.
pub(crate) fn note_sample(link: u64, private: bool, audio: bool, now: i64) {
    lock(&SAID).insert(link, (now, private, audio));
}

/// An answer older than two samples is not trusted: that copy of the extension may be gone.
fn fresh(now: i64) -> Vec<(i64, bool, bool)> {
    lock(&SAID).values().filter(|(at, ..)| now - at <= 10).copied().collect()
}

/// Whether audio is on in Chrome: some copy of the extension said so in its last two samples.
pub(crate) fn audio_on(now: i64) -> bool {
    fresh(now).iter().any(|&(_, _, audio)| audio)
}

/// Whether Chrome, when it is the app in front, is showing something private: every copy of the
/// extension that has spoken says so. One copy that can see the front window settles it, since the
/// other profiles' copies say "private" only because their windows are behind.
pub(crate) fn chrome_private(now: i64) -> bool {
    let said = fresh(now);
    !said.is_empty() && said.iter().all(|&(_, private, _)| private)
}

/// Fixed by the `key` in extension/manifest.json.
const EXTENSION_ID: &str = "mcpmeeedcfnaaimdopcllibocmomoeln";

/// An http(s) address as its site and itself, without the #fragment.
fn clean(url: &str) -> Option<(String, String)> {
    if url.len() > 2000 {
        return None;
    }
    let mut url = tauri::Url::parse(url).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    url.set_fragment(None);
    Some((url.host_str()?.to_string(), url.into()))
}

/// A title with its white space made one space, which the classifier reads the same: NEAR_JOIN in modes.rs has a line break.
pub(crate) fn one_space(title: &str) -> String {
    title.split(crate::classifier::space).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ")
}

/// Adds one sample at `now` (epoch seconds): the open span grows, or a new one starts where it ended. The classifier
/// is asked when a page is new or its title has changed, and its guess is saved with the page. A span keeps only its
/// last title, but one the user has labeled, or is being asked about, keeps its own, and its time: the next title
/// starts a new span.
/// False when the address is not a web page.
pub(crate) fn record_page(conn: &Connection, model: Option<&Model>, url: &str, title: &str, now: i64) -> rusqlite::Result<bool> {
    let Some((domain, url)) = clean(url) else { return Ok(false) };
    // PR-1: a site the user made Private is not kept, whatever the extension was told
    if crate::modes::is_private(conn, &domain)? {
        return Ok(false);
    }
    let title = one_space(&title.chars().take(300).collect::<String>());
    // kept under the title the user labeled, if only a counter in front differs
    let fixed = fixed_title(conn, &domain, &title)?;
    let kept = fixed.as_ref().unwrap_or(&title);
    let last: Option<(i64, String, String, i64, i64)> = conn
        .query_row("SELECT id, url, title, unixepoch(started_at), unixepoch(ended_at) FROM activity_span ORDER BY id DESC LIMIT 1", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })
        .optional()?;
    let last = last.filter(|(.., ended)| now - ended <= GAP_SECS);
    if let Some((id, last_url, last_title, started, _)) = &last {
        let renamed = || -> rusqlite::Result<bool> {
            Ok(fixed.is_none()
                && fixed_title(conn, &domain, last_title)?.is_none()
                && (uncounted(last_title) == uncounted(&title) || !crate::cards::asks_about(conn, *id)?))
        };
        if *last_url == url && (last_title == kept || renamed()?) {
            conn.execute("UPDATE activity_span SET ended_at = strftime('%Y-%m-%dT%H:%M:%SZ', ?1, 'unixepoch') WHERE id = ?2", (now, id))?;
            if last_title != kept {
                let (guess, sure, least) = guess_page(conn, model, &domain, &title, *started)?;
                conn.execute("UPDATE activity_span SET title = ?1, guess = ?2, sure = ?3, least = ?4 WHERE id = ?5", (kept, guess, sure, least, id))?;
            }
            return Ok(true);
        }
    }
    let started = last.map_or(now, |(.., ended)| ended);
    let (guess, sure, least) = guess_page(conn, model, &domain, &title, started)?;
    conn.execute(
        "INSERT INTO activity_span (started_at, ended_at, domain, url, title, guess, sure, least)
         VALUES (strftime('%Y-%m-%dT%H:%M:%SZ', ?1, 'unixepoch'), strftime('%Y-%m-%dT%H:%M:%SZ', ?2, 'unixepoch'), ?3, ?4, ?5, ?6, ?7, ?8)",
        (started, now, &domain, url, kept, guess, sure, least),
    )?;
    Ok(true)
}

/// Reads native-messaging frames (a 4-byte length, then JSON) until the other end closes or sends
/// something that is not ours.
pub(crate) fn read_frames(mut stream: impl Read, mut each: impl FnMut(Value)) {
    loop {
        let mut len = [0u8; 4];
        if stream.read_exact(&mut len).is_err() {
            return;
        }
        // an address and a title; anything bigger did not come from the extension
        let len = u32::from_ne_bytes(len) as usize;
        if len > 64 * 1024 {
            return;
        }
        let mut frame = vec![0; len];
        if stream.read_exact(&mut frame).is_err() {
            return;
        }
        match serde_json::from_slice(&frame) {
            Ok(message) => each(message),
            Err(_) => return,
        }
    }
}

fn serve(app: &AppHandle, mut stream: UnixStream) {
    // tells the extension the pet is really here; a failed start of the host looks the same as silence
    let hello = br#"{"hello":true}"#;
    if stream.write_all(&(hello.len() as u32).to_ne_bytes()).and_then(|_| stream.write_all(hello)).is_err() {
        return;
    }
    *lock(&EXTENSION) = stream.try_clone().ok();
    let link = NEXT_LINK.fetch_add(1, Ordering::Relaxed);
    read_frames(stream, |message| {
        let now = chrono::Utc::now().timestamp();
        let private = message["private"] == true;
        note_sample(link, private, message["audio"] == true, now);
        // a "private" may come from a profile whose windows are behind, and says nothing about the
        // page in front; chrome_private keeps that page from being used while Chrome really is private
        if !private {
            *lock(&FRONT_PAGE) = None; // until this sample names a page that may be kept
        }
        // a page is only sent while Chrome has the keyboard, so sound here is sound in the app in front
        if private || paused(now) || just_slept(now, slept_at()) || nobody_there(idle_secs(), audio_on(now)) {
            return;
        }
        let (Some(url), Some(title)) = (message["url"].as_str(), message["title"].as_str()) else { return };
        let saved = record_page(&lock(&app.state::<Db>().0), crate::classifier::model(), url, title, now);
        if let (Ok(true), Some((domain, url))) = (&saved, clean(url)) {
            *lock(&FRONT_PAGE) = Some((now, domain, url));
        }
        if let Err(e) = saved {
            eprintln!("page sample failed: {e}");
        }
    });
    lock(&SAID).remove(&link); // this copy is gone: its last answer must not outlive it
}

/// Opens the socket in the data folder and tells Chrome where the host is.
// ponytail: any program running as the user can write to the socket and add made-up pages, the same
// reach it has into the Keychain.
// The host is named after the app's identifier, so the dev and the everyday app each have their own
// and neither overwrites the other's; HOSTS in extension/background.js lists both, the everyday app first.
pub(crate) fn start(app: AppHandle, dir: &Path, home: &Path) -> std::io::Result<()> {
    let dir = dir.canonicalize()?;
    let name = app.config().identifier.clone();
    let socket = dir.join("ext.sock");
    let _ = fs::remove_file(&socket); // left by the last run
    let listener = UnixListener::bind(&socket)?;
    fs::set_permissions(&socket, fs::Permissions::from_mode(0o600))?;
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let app = app.clone();
            std::thread::spawn(move || serve(&app, stream));
        }
    });

    let chrome = home.join("Library/Application Support/Google/Chrome");
    if !chrome.is_dir() {
        return Ok(());
    }
    // the host: nc ends when the socket is gone, which is how the extension learns the pet has quit
    let host = dir.join("chrome-host.sh");
    fs::write(&host, format!("#!/bin/sh\nexec /usr/bin/nc -U '{}'\n", socket.display()))?;
    fs::set_permissions(&host, fs::Permissions::from_mode(0o755))?;
    let hosts = chrome.join("NativeMessagingHosts");
    fs::create_dir_all(&hosts)?;
    let manifest = json!({
        "name": name,
        "description": "Pet Agent",
        "path": host,
        "type": "stdio",
        "allowed_origins": [format!("chrome-extension://{EXTENSION_ID}/")],
    });
    fs::write(hosts.join(format!("{name}.json")), manifest.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;
    use sha2::{Digest, Sha256};

    /// Chrome makes an extension's ID from its key: 32 hex digits of a SHA-256, written a to p.
    #[test]
    fn the_extension_id_matches_its_key() {
        let manifest: Value = serde_json::from_str(include_str!("../../extension/manifest.json")).unwrap();
        let key = base64::engine::general_purpose::STANDARD.decode(manifest["key"].as_str().unwrap()).unwrap();
        let id: String = Sha256::digest(key)[..16].iter().flat_map(|b| [b >> 4, b & 15]).map(|d| (b'a' + d) as char).collect();
        assert_eq!(id, EXTENSION_ID);
    }
}
