use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use tauri::{Manager, WindowEvent};

mod rules;

mod ics;

mod fetcher;

mod db;
use db::{lock, DataDir, Db, Syncing};

mod keychain;

mod windows;

#[cfg(target_os = "macos")]
mod launch;

#[cfg(unix)]
mod browser;

#[cfg(target_os = "macos")]
mod monitor;

#[cfg(target_os = "macos")]
mod notch;

#[cfg(target_os = "macos")]
mod tray;

mod modes;

mod session;
use session::streak_state;

mod tasks;
use tasks::take_reminder;

mod feeds;
use feeds::move_feed_urls_to_keychain;

mod wake;

/// What the binary does with `--fetch`: one download, in a process of its own.
pub fn fetch() {
    fetcher::main()
}

/// The user opened the app: macOS gets to run it, if it is to stay on, and this copy only asks that one to
/// show its window (launch.rs).
pub fn open() {
    #[cfg(target_os = "macos")]
    launch::launcher(&context().config().identifier);
    run()
}

fn context() -> tauri::Context {
    tauri::generate_context!()
}

/// dev builds keep pet.db in the project root, where it is easy to inspect; release builds use the OS app data dir
fn data_dir(app: &tauri::AppHandle) -> tauri::Result<PathBuf> {
    if cfg!(debug_assertions) {
        return Ok(Path::new(env!("CARGO_MANIFEST_DIR")).join(".."));
    }
    app.path().app_data_dir()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    #[cfg(target_os = "macos")]
    let resident = std::env::args().any(|arg| arg == launch::RESIDENT);
    #[cfg(target_os = "macos")]
    let builder = builder
        // A-7: first, so a second copy ends here, before it opens anything
        .plugin(tauri_plugin_single_instance::init(|app, args, _| {
            if launch::asks_for_window(&args) {
                let handle = app.clone();
                // in turn on the main thread: this copy may only just be starting, with no window yet
                let _ = app.run_on_main_thread(move || drop(windows::open_panel(&handle)));
            }
        }))
        .plugin(tauri_nspanel::init())
        // macOS started it, maybe after a crash: it must not take the keyboard; see also the activation policy
        .activate_ignoring_other_apps(!resident);
    #[allow(unused_mut)]
    let mut app = builder
        .plugin(tauri_plugin_opener::init())
        .manage(Syncing::default())
        .setup(move |app| {
            // the app window is made by now; see the end of this function
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            let dir = data_dir(app.handle())?;
            let file = dir.join("pet.db");
            let opened = std::fs::create_dir_all(&dir).map_err(Into::into).and_then(|()| db::open(&file));
            let conn = opened.unwrap_or_else(|e| {
                eprintln!("could not open the database: {e}");
                #[cfg(target_os = "macos")]
                {
                    launch::forget_starts(&dir); // not a crash
                    windows::message("Pet Agent can't open your data", &db::open_failed_text(&*e, &file), None);
                }
                std::process::exit(0) // any other code makes launchd start the app again, in a loop
            });
            #[cfg(target_os = "macos")]
            let fewer_parts = launch::FEWER_PARTS.load(std::sync::atomic::Ordering::Relaxed);
            #[cfg(not(target_os = "macos"))]
            let fewer_parts = false;
            // from here on an error is logged and the app carries on: ending now would make launchd start it
            // again, to fail the same way
            if let Err(e) = move_feed_urls_to_keychain(&conn, &app.config().identifier) {
                eprintln!("feed addresses not moved to the Keychain: {e}");
            }
            // A-10: before the Chrome link and the monitor, which would note something
            #[cfg(unix)]
            if let Err(e) = browser::resume_away(&conn, chrono::Utc::now().timestamp()) {
                eprintln!("stored look-away not read: {e}");
            }
            app.manage(Db(Mutex::new(conn)));
            // if macOS no longer allows such a window, the menu bar icon still opens the app
            #[cfg(target_os = "macos")]
            if let Err(e) = notch::start(app.handle()) {
                eprintln!("the pet's window failed: {e}");
            }
            #[cfg(target_os = "macos")]
            wake::start();
            // pages from the Chrome extension; the pet works without them
            #[cfg(unix)]
            if !fewer_parts {
                let home = app.path().home_dir().map_err(std::io::Error::other);
                if let Err(e) = home.and_then(|home| browser::start(app.handle().clone(), &dir, &home)) {
                    eprintln!("browser extension link failed: {e}");
                }
            }
            app.manage(DataDir(dir));
            #[cfg(target_os = "macos")]
            if let Err(e) = tray::start(app.handle()) {
                eprintln!("menu bar icon failed: {e}");
            }
            #[cfg(target_os = "macos")]
            monitor::start(app.handle().clone());

            // once a minute, and as the Mac wakes: reminders, questions, and the streak, so "today" rolls over at midnight
            // while the pet stays open
            let handle = app.handle().clone();
            let woken = wake::on_wake();
            std::thread::spawn(move || loop {
                wake::wait(&woken, Duration::from_secs(60));
                #[cfg(target_os = "macos")]
                let say = |text: String| notch::tell(&handle, |pet, _| pet.waiting = text);
                #[cfg(not(target_os = "macos"))]
                let say = |text: String| eprintln!("{text}");
                // a task that has become due soon is mentioned by the pet, but never while the keeper
                // is on: it waits, unmarked, and the first check after the user stops picks it up
                if !modes::KEEPER_ON.load(std::sync::atomic::Ordering::Relaxed) {
                    let text = take_reminder(&lock(&handle.state::<Db>().0));
                    match text {
                        Ok(Some(text)) => say(text),
                        // nothing due: an app or site the pet cannot place is asked about, once each
                        Ok(None) => match modes::question(&handle) {
                            Ok(Some(text)) => say(text),
                            Ok(None) => {}
                            Err(e) => eprintln!("mode question failed: {e}"),
                        },
                        Err(e) => eprintln!("reminder check failed: {e}"),
                    }
                }
                if let Err(e) = streak_state(&handle) {
                    eprintln!("streak refresh failed: {e}");
                }
            });

            // import the saved feeds at launch, then every half hour and as the Mac wakes (A-9). Just after a
            // wake, or a login, the network may not be back: a feed that cannot be reached then is tried
            // again a few times, and only the last try can show an error
            let handle = app.handle().clone();
            let woken = wake::on_wake();
            std::thread::spawn(move || {
                let mut tried = 0;
                while !fewer_parts {
                    let again = feeds::sync(&handle, tried < feeds::SETTLED).unwrap_or_else(|e| {
                        eprintln!("feed sync failed: {e}");
                        false
                    });
                    let (wait, next) = feeds::next_sync(again, tried);
                    tried = if wake::wait(&woken, wait) { 0 } else { next };
                }
            });

            // P-1: one shortcut hides/shows the pet. PR-3: another makes it look away for 15 minutes.
            #[cfg(desktop)]
            let shortcuts = app.handle().plugin(
                tauri_plugin_global_shortcut::Builder::new()
                    .with_handler(|app, shortcut, event| {
                        if event.state != tauri_plugin_global_shortcut::ShortcutState::Pressed {
                            return;
                        }
                        let _ = match shortcut.key {
                            #[cfg(unix)]
                            tauri_plugin_global_shortcut::Code::KeyL => browser::toggle_away(app),
                            #[cfg(target_os = "macos")]
                            _ => notch::toggle(app),
                            #[cfg(not(target_os = "macos"))]
                            _ => Ok(()),
                        };
                        #[cfg(target_os = "macos")]
                        tray::refresh(app);
                    })
                    .build(),
            );
            // another program, or a second copy of this app, may hold either key already: the pet
            // starts without that one
            #[cfg(desktop)]
            match shortcuts {
                Ok(()) => {
                    for keys in ["alt+shift+p", "alt+shift+l"] {
                        use tauri_plugin_global_shortcut::GlobalShortcutExt;
                        if let Err(e) = app.global_shortcut().register(keys) {
                            eprintln!("shortcut {keys} not available: {e}");
                        }
                    }
                }
                Err(e) => eprintln!("shortcuts failed: {e}"),
            }

            #[cfg(target_os = "macos")]
            if let Some(panel) = app.get_webview_window("panel") {
                windows::move_to_active_space(&panel);
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // A-6: closing the app window, the only one that can be closed, just hides it; logging out does
            // not come through here
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = windows::hide_panel(window.app_handle());
            }
        })
        .invoke_handler(tauri::generate_handler![
            session::day,
            session::streak,
            session::set_streak_threshold,
            session::sounds,
            tasks::add_task,
            tasks::list_tasks,
            tasks::set_task_done,
            tasks::delete_task,
            tasks::merge_task,
            tasks::open_task,
            tasks::list_courses,
            tasks::set_course,
            feeds::feeds,
            feeds::set_feed,
            feeds::set_feed_file,
            feeds::connect_google,
            feeds::sync_now,
            feeds::list_events,
            windows::open_app,
            #[cfg(target_os = "macos")]
            notch::pet,
            #[cfg(target_os = "macos")]
            notch::place_notch,
            modes::modes_day,
            modes::declared_mode,
            modes::learned,
            modes::keeper,
            monitor::audio_time,
            #[cfg(target_os = "macos")]
            monitor::accessibility,
            #[cfg(target_os = "macos")]
            launch::stay_on
        ])
        .build(context())
        .expect("error while running tauri application");
    // A-11: a second copy has ended by now, and the windows are not made yet, so a crash there counts too. A dev
    // build is stopped and started all the time, so it counts only when started as launchd would
    #[cfg(target_os = "macos")]
    if let (true, Ok(dir)) = (resident || !cfg!(debug_assertions), data_dir(app.handle())) {
        let _ = std::fs::create_dir_all(&dir); // db::open says what is wrong
        let count = launch::count_start(&dir, chrono::Utc::now().timestamp());
        if count >= launch::GIVE_UP {
            launch::forget_starts(&dir); // opening it again is a fresh try
            windows::message(
                "Pet Agent keeps crashing",
                "It kept ending by itself soon after it started, so it has stopped.\n\nOpen it again to try once more. If this goes on, install the newest Pet Agent.",
                None,
            );
            std::process::exit(0) // any other code makes launchd start it again
        }
        if count >= launch::TOO_MANY {
            eprintln!("started again and again: the Chrome link and the sync stay off");
            launch::FEWER_PARTS.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }
    // no Dock icon: the pet and the menu bar icon are the way in. Set before the app runs, or it would flash.
    // Each new web view brings its app to the front (wry), and macOS refuses that only to an app that is
    // "prohibited". So one that macOS started is, until the windows are made: the keyboard stays where the user types
    #[cfg(target_os = "macos")]
    app.set_activation_policy(if resident { tauri::ActivationPolicy::Prohibited } else { tauri::ActivationPolicy::Accessory });
    app.run(|_app, event| match event {
        // a double-click while the app runs: macOS may only wake this copy instead of starting another (A-7)
        #[cfg(target_os = "macos")]
        tauri::RunEvent::Reopen { .. } => drop(windows::open_panel(_app)),
        // Quit, or the user logs out
        #[cfg(target_os = "macos")]
        tauri::RunEvent::Exit => {
            if let Some(dir) = _app.try_state::<DataDir>() {
                launch::forget_starts(&dir.0);
            }
        }
        _ => {}
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;
    use std::collections::BTreeMap;
    use serde_json::{json, Value};
    use db::{init_db, setting, streak_input};
    use fetcher::{run, web, Request};
    use rules::quick_add::{parse_quick_add, NewTask};
    use feeds::*;
    use keychain::{keychain_delete, keychain_get, keychain_set};
    use tasks::*;

    /// A finished focus block from before recording was automatic, `secs` long, from epoch second `start`.
    fn old_block(conn: &Connection, start: i64, secs: i64, task_id: Option<i64>) {
        conn.execute(
            // the subquery turns a task that is gone into "no task", as the timer's own insert did
            "INSERT INTO session (started_at, ended_at, planned_min, break_min, task_id)
             VALUES (strftime('%Y-%m-%dT%H:%M:%SZ', ?1, 'unixepoch'), strftime('%Y-%m-%dT%H:%M:%SZ', ?1 + ?2, 'unixepoch'), 50, 10,
                     (SELECT id FROM task WHERE id = ?3))",
            (start, secs, task_id),
        )
        .unwrap();
    }

    #[test]
    fn sites_are_shown_by_name() {
        use modes::{name_sites, rules, set_rule, site_name};
        for (domain, name) in [
            ("www.youtube.com", "YouTube"),
            ("m.youtube.com", "YouTube"),
            ("music.youtube.com", "YouTube Music"), // the longest match wins
            ("WWW.GitHub.com", "GitHub"),
            ("en.wikipedia.org", "Wikipedia"),
            ("docs.google.com", "Google Docs"),
            ("netflix.com", "Netflix"), // not "X", though it ends in "x.com"
            // nothing on the list: the first part of the address
            ("canvas.auckland.ac.nz", "Canvas"),
            ("example.com", "Example"),
            ("ünï.example", "Ünï"),
            // no name in it: left as it is
            ("localhost", "localhost"),
            ("127.0.0.1", "127.0.0.1"),
            ("", ""),
        ] {
            assert_eq!(site_name(domain), name, "{domain}");
        }

        let mut day = json!({
            "unknown": [
                { "key": "news.example.com", "name": "news.example.com", "site": true, "seconds": 300 },
                { "key": "com.apple.preview", "name": "Preview", "site": false, "seconds": 200 },
            ],
            "usage": [
                { "name": "www.youtube.com", "site": true, "seconds": 600 },
                { "name": "Google Chrome", "site": false, "seconds": 500 },
                { "name": "m.youtube.com", "site": true, "seconds": 100 },
                { "name": "example.com", "site": false, "seconds": 50 }, // an app named like a site keeps its name
            ],
        });
        name_sites(&mut day);
        assert_eq!((day["unknown"][0]["name"].clone(), day["unknown"][1]["name"].clone()), (json!("News"), json!("Preview")));
        // two addresses of one site are one row
        assert_eq!(
            day["usage"],
            json!([{ "name": "YouTube", "seconds": 700 }, { "name": "Google Chrome", "seconds": 500 }, { "name": "example.com", "seconds": 50 }])
        );
        // a day with nothing noted
        let mut empty = json!({ "unknown": [], "usage": [] });
        name_sites(&mut empty);
        assert_eq!(empty, json!({ "unknown": [], "usage": [] }));

        // an answer saved before sites had names is stored under its address; an app keeps its name
        let conn = Connection::open_in_memory().unwrap();
        init_db(&conn).unwrap();
        set_rule(&conn, "www.reddit.com", "www.reddit.com", "relax").unwrap();
        set_rule(&conn, "com.apple.preview", "Preview", "study").unwrap();
        assert_eq!(
            rules(&conn).unwrap(),
            [
                json!({ "key": "com.apple.preview", "name": "Preview", "mode": "study" }),
                json!({ "key": "www.reddit.com", "name": "Reddit", "mode": "relax" }),
            ]
        );
    }

    #[test]
    fn pages_join_into_spans_and_only_web_addresses_are_kept() {
        use browser::{read_frames, record_page};
        let conn = Connection::open_in_memory().unwrap();
        init_db(&conn).unwrap();
        let now: i64 = conn.query_row("SELECT unixepoch('now')", [], |r| r.get(0)).unwrap();
        let t = now - 1000;
        // 10 s on one page (a #fragment is the same page), 5 s on another, then a sample after a gap
        assert!(record_page(&conn, "https://canvas.edu/a", "A", t).unwrap());
        assert!(record_page(&conn, "https://canvas.edu/a#top", "A", t + 5).unwrap());
        assert!(record_page(&conn, "https://canvas.edu/a", "A, renamed", t + 10).unwrap());
        assert!(record_page(&conn, "https://docs.rs/b?q=1", "B", t + 15).unwrap());
        assert!(record_page(&conn, "https://docs.rs/b?q=1", "B", t + 600).unwrap());
        for other in ["chrome://settings", "file:///etc/passwd", "not an address"] {
            assert!(!record_page(&conn, other, "", t + 600).unwrap());
        }
        let rows: Vec<(String, String)> = conn
            .prepare("SELECT url, title FROM activity_span ORDER BY id").unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap()
            .collect::<rusqlite::Result<_>>().unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0], ("https://canvas.edu/a".into(), "A, renamed".into()));

        // PR-1: the extension's "private" holds for two samples, and a "not private" ends it at once
        use browser::{audio_on, chrome_private, note_sample};
        assert!(!chrome_private(t));
        note_sample(0, true, false, t);
        assert!(chrome_private(t + 10) && !chrome_private(t + 11));
        note_sample(0, false, false, t + 5);
        assert!(!chrome_private(t + 6));
        // two Chrome profiles: the one behind says "private" and has no sound, and must not win
        note_sample(1, true, false, t + 6);
        assert!(!chrome_private(t + 7));
        note_sample(0, false, true, t + 7);
        note_sample(1, true, false, t + 8);
        assert!(audio_on(t + 9) && !chrome_private(t + 9));
        // an incognito window in front: now both say "private"
        note_sample(0, true, false, t + 10);
        assert!(chrome_private(t + 11));

        // the break length: 50 minutes unless the user set one, and 0 is kept as "never"
        let conn = Connection::open_in_memory().unwrap();
        init_db(&conn).unwrap();
        assert_eq!(modes::break_after(&conn).unwrap(), 50);
        for (stored, minutes) in [("0", 0), ("90", 90), ("soon", 50), ("", 50)] {
            conn.execute("INSERT OR REPLACE INTO setting (key, value) VALUES ('break_after_min', ?1)", [stored]).unwrap();
            assert_eq!(modes::break_after(&conn).unwrap(), minutes, "{stored:?}");
        }
        // PR-11: audio is on for two samples after the extension last said so
        assert!(!browser::audio_on(t + 100));

        // PR-3: the shortcut starts 15 minutes of looking away, and pressing it again ends them
        assert!(!browser::paused(t));
        assert_eq!(browser::look_away(t), t + 900);
        assert!(browser::paused(t + 899) && !browser::paused(t + 900));
        assert_eq!(browser::look_away(t + 10), 0);
        assert!(!browser::paused(t + 11));

        // A-10: a crash in the middle: the next start looks away for what is left
        let stored = || setting(&conn, "away_until").unwrap();
        browser::save_away(&conn, t + 900).unwrap();
        browser::resume_away(&conn, t + 300).unwrap();
        assert!(browser::paused(t + 899) && !browser::paused(t + 900));
        // the clock was set back by days, before the start or while it runs: 15 minutes at most
        browser::save_away(&conn, t + 500_000).unwrap();
        browser::resume_away(&conn, t).unwrap();
        assert_eq!(stored(), Some((t + 900).to_string()));
        assert!(browser::paused(t - 500_000) && !browser::paused(t - 500_000 + 900));
        // over since, damaged, or turned off: it watches, and nothing stays stored
        for saved in [(t - 1).to_string(), "soon".into(), "0".into()] {
            conn.execute("INSERT OR REPLACE INTO setting (key, value) VALUES ('away_until', ?1)", [&saved]).unwrap();
            browser::resume_away(&conn, t).unwrap();
            assert_eq!((browser::paused(t), stored()), (false, None), "{saved}");
        }

        // nobody at the keyboard for 5 minutes ends the noting, unless Chrome is in front playing sound
        assert!(!browser::nobody_there(299.0, false) && browser::nobody_there(300.0, false));
        assert!(!browser::nobody_there(3600.0, true));
        assert!(browser::idle_secs() >= 0.0);

        // frames as Chrome sends them; an oversized length ends the reading
        let frame = |body: &str| [&(body.len() as u32).to_ne_bytes()[..], body.as_bytes()].concat();
        let bytes = [frame(r#"{"url":"u"}"#), frame("{}"), u32::MAX.to_ne_bytes().to_vec(), frame("{}")].concat();
        let mut seen = vec![];
        read_frames(&bytes[..], |m| seen.push(m));
        assert_eq!(seen, [json!({ "url": "u" }), json!({})]);
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn front_app_samples_join_into_spans() {
        use monitor::{audio_time_on, gate, record_app, record_audio};
        // PR-1: a Private app is stored without its name or bundle ID, whatever the case of the ID
        let app = |name: &str, id: Option<&str>| gate((name.to_string(), id.map(Into::into)));
        assert_eq!(app("Messages", Some("com.apple.MobileSMS")), ("Private".into(), None));
        assert_eq!(app("Mail", Some("com.apple.Mail")), ("Private".into(), None));
        assert_eq!(app("Preview", Some("com.apple.Preview")), ("Preview".into(), Some("com.apple.Preview".into())));
        assert_eq!(app("a.out", None), ("a.out".into(), None));
        let conn = Connection::open_in_memory().unwrap();
        init_db(&conn).unwrap();
        let now: i64 = conn.query_row("SELECT unixepoch('now')", [], |r| r.get(0)).unwrap();
        let t = now - 1000;
        // 10 s in one app, 5 s in the next (counted from where the first ended), then a sample after a gap
        for (app, at) in [("Preview", 0), ("Preview", 5), ("Preview", 10), ("Code", 15), ("Code", 600)] {
            record_app(&conn, app, Some("com.example"), t + at).unwrap();
        }
        let spans: Vec<(String, i64)> = conn
            .prepare("SELECT app, unixepoch(ended_at) - unixepoch(started_at) FROM app_span ORDER BY id").unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap()
            .collect::<rusqlite::Result<_>>().unwrap();
        assert_eq!(spans, [("Preview".into(), 10), ("Code".into(), 5), ("Code".into(), 0)]);
        // run just after local midnight, the spans fall on yesterday and today's list is empty
        let today: bool = conn.query_row("SELECT date(?1, 'unixepoch', 'localtime') = date('now', 'localtime')", [t], |r| r.get(0)).unwrap();

        // PR-11: samples of sound join the same way, and only the time is kept
        for at in [0, 5, 10, 600, 605] {
            record_audio(&conn, t + at).unwrap();
        }
        let spans: i64 = conn.query_row("SELECT count(*) FROM audio_span", [], |r| r.get(0)).unwrap();
        assert_eq!(spans, 2);
        if today {
            assert_eq!(audio_time_on(&conn, None).unwrap(), 15);
        }
        // a day with nothing noted, and a string that is no day
        assert_eq!((audio_time_on(&conn, Some("2000-01-01")).unwrap(), audio_time_on(&conn, Some("not a day")).unwrap()), (0, 0));
    }

    /// Asks macOS for the app really in front, from a thread as the monitor does:
    ///   cargo test real_front_app -- --ignored --nocapture
    #[test]
    #[cfg(target_os = "macos")]
    #[ignore = "needs a desktop session with an app in front"]
    fn real_front_app() {
        let front = std::thread::spawn(monitor::front_app).join().unwrap();
        println!("accessibility allowed: {}", monitor::accessibility(false)); // only checks, never asks
        println!("password field has the keyboard: {}", monitor::password_field_focused());
        println!("sound output in use: {}", monitor::audio_running());
        println!("{front:?}");
        assert!(front.is_some_and(|(name, _)| !name.is_empty()));
    }

    #[test]
    fn todays_spans_are_labeled_by_the_rules() {
        use modes::{declare, declared, is_private, mode_input, rules, set_rule, take_question};
        let conn = Connection::open_in_memory().unwrap();
        init_db(&conn).unwrap();
        assert_eq!(mode_input(&conn, None).unwrap(), json!({ "apps": [], "pages": [], "sessions": [], "declarations": [], "rules": {} }));
        // 20 min ago: 10 min on a course site in Chrome, then 5 min in an app nothing knows
        let now: i64 = conn.query_row("SELECT unixepoch('now')", [], |r| r.get(0)).unwrap();
        let t = now - 1200;
        let at = |secs: i64| chrono::DateTime::from_timestamp(secs, 0).unwrap().format("%Y-%m-%dT%H:%M:%SZ").to_string();
        conn.execute("INSERT INTO app_span (started_at, ended_at, app, bundle_id) VALUES (?1, ?2, 'Google Chrome', 'com.google.Chrome'), (?2, ?3, 'Preview', NULL)", (at(t), at(t + 600), at(t + 900))).unwrap();
        conn.execute("INSERT INTO activity_span (started_at, ended_at, domain, url, title) VALUES (?1, ?2, 'canvas.school.edu', 'https://canvas.school.edu/', 'Canvas')", (at(t), at(t + 600))).unwrap();

        // only one declaration is in force at a time, and a mode that does not exist is refused
        declare(&conn, Some("relax")).unwrap();
        declare(&conn, Some("life")).unwrap();
        assert_eq!(declared(&conn).unwrap().as_deref(), Some("life"));
        declare(&conn, Some("study")).unwrap();
        assert!(declare(&conn, Some("nap")).is_err());
        assert_eq!(declared(&conn).unwrap().as_deref(), Some("study"));
        let input = mode_input(&conn, None).unwrap();
        assert_eq!((input["apps"][1]["bundle_id"].clone(), input["declarations"].as_array().unwrap().len()), (Value::Null, 3));
        // R-2: any local day can be asked for. One with nothing noted, or a string that is no day, is empty
        let that_day: String = conn.query_row("SELECT date(?1, 'unixepoch', 'localtime')", [t], |r| r.get(0)).unwrap();
        assert_eq!(mode_input(&conn, Some(&that_day)).unwrap()["pages"].as_array().unwrap().len(), 1);
        for day in ["2000-01-01", "not a day", ""] {
            let empty = mode_input(&conn, Some(day)).unwrap();
            assert_eq!((empty["apps"].clone(), empty["pages"].clone(), empty["declarations"].clone()), (json!([]), json!([]), json!([])), "{day:?}");
        }

        // run just after local midnight, the spans fall on yesterday and there is nothing to label
        let today: bool = conn.query_row("SELECT date(?1, 'unixepoch', 'localtime') = date('now', 'localtime')", [t], |r| r.get(0)).unwrap();
        if today {
            let day = rules::labels::label_day(&serde_json::from_value(input).unwrap());
            // the 5 unknown minutes take the label they follow
            assert_eq!(day["totals"], json!({ "study": 900 }));
            assert_eq!(day["spans"][0]["source"], "rule");
            // the time per app and site, with the site by name
            let mut day = day;
            modes::name_sites(&mut day);
            assert_eq!(day["usage"], json!([{ "name": "Canvas", "seconds": 600 }, { "name": "Preview", "seconds": 300 }]));
        }
        declare(&conn, None).unwrap();
        assert_eq!(declared(&conn).unwrap(), None);

        // one left on yesterday ended at the midnight after it was made, and labels nothing today
        conn.execute("INSERT INTO mode_declaration (started_at, mode) VALUES (?1, 'relax')", [at(now - 86400)]).unwrap();
        assert_eq!(declared(&conn).unwrap(), None);
        let ended_next_day: bool = conn
            .query_row(
                "SELECT date(ended_at, 'localtime') = date(started_at, 'localtime', '+1 day') AND time(ended_at, 'localtime') = '00:00:00'
                 FROM mode_declaration ORDER BY id DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(ended_next_day);

        // PR-2: each unknown is brought up once, and stays out of the rules until it is answered
        let unknown = json!([{ "key": "preview", "name": "Preview", "seconds": 300 }, { "key": "canvas.school.edu", "name": "canvas.school.edu", "seconds": 200 }]);
        assert_eq!(take_question(&conn, &unknown).unwrap().as_deref(), Some("What is Preview for? Open the panel and tell me."));
        assert_eq!(take_question(&conn, &unknown).unwrap().as_deref(), Some("What is canvas.school.edu for? Open the panel and tell me."));
        assert_eq!(take_question(&conn, &unknown).unwrap(), None);
        assert_eq!((rules(&conn).unwrap().len(), mode_input(&conn, None).unwrap()["rules"].clone()), (0, json!({})));
        set_rule(&conn, "Preview", "Preview", "study").unwrap();
        set_rule(&conn, "preview", "Preview", "work").unwrap(); // a second answer replaces the first
        assert!(set_rule(&conn, "preview", "Preview", "nap").is_err());
        assert_eq!(mode_input(&conn, None).unwrap()["rules"], json!({ "preview": "work" }));
        assert_eq!(rules(&conn).unwrap(), [json!({ "key": "preview", "name": "Preview", "mode": "work" })]);
        // Private takes the name off what is already stored, and the gate keeps new samples out
        set_rule(&conn, "preview", "Preview", "private").unwrap();
        set_rule(&conn, "canvas.school.edu", "canvas.school.edu", "private").unwrap();
        let apps: Vec<String> = conn.prepare("SELECT app FROM app_span ORDER BY id").unwrap().query_map([], |r| r.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap();
        let pages: i64 = conn.query_row("SELECT count(*) FROM activity_span", [], |r| r.get(0)).unwrap();
        assert_eq!((apps, pages), (vec!["Google Chrome".to_string(), "Private".to_string()], 0));
        assert!(is_private(&conn, "Preview").unwrap() && !is_private(&conn, "com.google.Chrome").unwrap());
        assert!(!browser::record_page(&conn, "https://canvas.school.edu/a", "A", now).unwrap());
    }

    #[test]
    fn task_tables_block_duplicates_and_follow_deletes() {
        let conn = Connection::open_in_memory().unwrap();
        init_db(&conn).unwrap();
        init_db(&conn).unwrap();
        conn.execute("INSERT INTO task (title) VALUES ('HW3')", []).unwrap();
        let link = "INSERT INTO task_source_link (task_id, source, source_uid, last_seen_at) VALUES (1, 'canvas', 'a1', '2026-01-01T00:00:00Z')";
        conn.execute(link, []).unwrap();
        assert!(conn.execute(link, []).is_err());
        assert!(conn.execute("UPDATE task SET status = 'nope'", []).is_err());

        conn.execute("INSERT INTO session (started_at, planned_min, break_min, task_id) VALUES ('2026-01-01T00:00:00Z', 25, 5, 1)", []).unwrap();
        conn.execute("DELETE FROM task", []).unwrap();
        let links: i64 = conn.query_row("SELECT count(*) FROM task_source_link", [], |r| r.get(0)).unwrap();
        let task_id: Option<i64> = conn.query_row("SELECT task_id FROM session", [], |r| r.get(0)).unwrap();
        assert_eq!((links, task_id), (0, None));
    }

    #[test]
    fn task_list_orders_by_due_and_keeps_todays_done() {
        let conn = Connection::open_in_memory().unwrap();
        init_db(&conn).unwrap();
        let add = |title: &str, due: Option<&str>| {
            let t = NewTask { title: title.into(), course: None, due_date: due.map(Into::into), estimate_min: None };
            insert_task(&conn, &t).unwrap()
        };
        let (undated, late, soon) = (add("undated", None), add("late", Some("2026-12-01")), add("soon", Some("2026-11-01")));
        let order = || tasks(&conn).unwrap().iter().map(|t| (t.id, t.done)).collect::<Vec<_>>();
        assert_eq!(order(), [(soon, false), (late, false), (undated, false)]);

        assert_eq!(set_done(&conn, soon, true).unwrap(), 1);
        assert_eq!(order(), [(late, false), (undated, false), (soon, true)]);
        // done on an earlier day: off the list
        conn.execute("UPDATE task SET done_at = '2020-01-01T00:00:00Z' WHERE id = ?1", [soon]).unwrap();
        assert_eq!(order(), [(late, false), (undated, false)]);

        set_done(&conn, soon, false).unwrap();
        assert_eq!(order()[0], (soon, false));
        assert_eq!(set_done(&conn, 99, true).unwrap(), 0);
    }

    #[test]
    fn feed_sync_updates_in_place_and_flags_removed() {
        let conn = Connection::open_in_memory().unwrap();
        init_db(&conn).unwrap();
        // the shape ics.rs returns
        let feed = |v: Value| serde_json::from_value::<Vec<FeedItem>>(v).unwrap();
        let hw = |title: &str, due_at: &str| {
            json!({ "kind": "task", "source": "canvas", "uid": "event-assignment-1", "title": title,
                    "course": "MATHEMTC 102", "due_at": due_at, "due_date": null, "url": format!("https://canvas.example.com/{}", title.len()) })
        };
        let all_day = |uid: &str, due: &str| {
            json!({ "kind": "task", "source": "canvas", "uid": uid, "title": uid, "course": null, "due_at": null, "due_date": due })
        };
        let event = |title: &str| {
            json!({ "kind": "event", "source": "canvas", "uid": "event-calendar-event-1", "title": title,
                    "start_at": "2026-10-06T14:00:00Z", "end_at": "2026-10-06T15:00:00Z", "all_day": false })
        };
        // "long ago" was due before the first sync, so it is never imported
        let first = feed(json!([hw("Homework 1", "2026-10-09T20:00:00Z"), all_day("quiz", "2026-10-12"), all_day("old", "2026-09-08"),
                                all_day("long ago", "2026-08-01"), event("Office hours")]));
        sync_feed(&conn, "canvas", &first, "2026-09-01T12:00:00Z").unwrap();
        sync_feed(&conn, "canvas", &first, "2026-10-04T12:30:00Z").unwrap();
        let count = |table: &str| conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!((count("task"), count("task_source_link"), count("calendar_event")), (3, 3, 1));
        // its page is kept, and follows the feed; a task without one, or with an address that is not https, has nothing to open
        assert_eq!(task_page(&conn, 1).unwrap(), "https://canvas.example.com/10");
        assert!(task_page(&conn, 2).is_err() && task_page(&conn, 99).is_err());
        assert_eq!(tasks(&conn).unwrap().iter().map(|t| (t.id, t.page)).collect::<BTreeMap<_, _>>(), BTreeMap::from([(1, true), (2, false), (3, false)]));
        for url in ["file:///etc/passwd", "https://user:pw@canvas.example.com/1"] {
            conn.execute("UPDATE task SET url = ?1 WHERE id = 2", [url]).unwrap();
            assert!(task_page(&conn, 2).is_err());
        }

        // checked off here, then edited at the source; "quiz" and "old" leave the feed
        set_done(&conn, 1, true).unwrap();
        let second = feed(json!([hw("Homework 1 (revised)", "2026-10-16T20:00:00Z"), event("Office hours, moved")]));
        sync_feed(&conn, "canvas", &second, "2026-10-04T13:00:00Z").unwrap();
        let row: (String, String, String) = conn
            .query_row("SELECT title, due_at, status FROM task WHERE id = 1", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap();
        assert_eq!(row, ("Homework 1 (revised)".into(), "2026-10-16T20:00:00Z".into(), "done".into()));
        assert_eq!(task_page(&conn, 1).unwrap(), "https://canvas.example.com/20");
        let removed = |uid: &str| {
            conn.query_row("SELECT removed_at FROM task_source_link WHERE source_uid = ?1", [uid], |r| r.get::<_, Option<String>>(0))
                .unwrap()
        };
        assert_eq!(removed("event-assignment-1"), None);
        assert_eq!(removed("quiz"), Some("2026-10-04T13:00:00Z".into()));
        assert_eq!(removed("old"), None); // already past: the feed aged it out
        let title: String = conn.query_row("SELECT title FROM calendar_event", [], |r| r.get(0)).unwrap();
        assert_eq!((count("task"), title), (3, "Office hours, moved".into()));
        let listed = tasks(&conn).unwrap();
        let quiz = listed.iter().find(|t| t.title == "quiz").unwrap();
        assert_eq!((quiz.source.as_deref(), quiz.removed), (Some("canvas"), true));

        // back in the feed: the flag clears
        sync_feed(&conn, "canvas", &first, "2026-10-04T14:00:00Z").unwrap();
        assert_eq!((removed("quiz"), count("task")), (None, 3));

        // another source's feed leaves these alone
        sync_feed(&conn, "google", &[], "2026-10-04T15:00:00Z").unwrap();
        assert_eq!((removed("quiz"), count("calendar_event")), (None, 1));
    }

    #[test]
    fn feed_sync_compares_local_days() {
        let conn = Connection::open_in_memory().unwrap();
        init_db(&conn).unwrap();
        // the first and last minute of the local day, as the UTC stamps a feed and a sync carry;
        // away from UTC the two fall on different UTC days
        let at = |time: &str| -> String {
            conn.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%SZ', date('now', 'localtime') || ?1, 'utc')", [time], |r| r.get(0)).unwrap()
        };
        let (morning, night) = (at(" 00:01:00"), at(" 23:59:00"));
        let feed: Vec<FeedItem> = serde_json::from_value(json!([
            { "kind": "task", "source": "canvas", "uid": "today", "title": "Due this morning", "course": null, "due_at": morning, "due_date": null }
        ]))
        .unwrap();
        // due earlier today: still imported in the evening
        sync_feed(&conn, "canvas", &feed, &night).unwrap();
        assert_eq!(tasks(&conn).unwrap().len(), 1);
        // and flagged when it leaves the feed that same day
        sync_feed(&conn, "canvas", &[], &at(" 23:59:30")).unwrap();
        assert!(tasks(&conn).unwrap()[0].removed);
    }

    #[test]
    fn failed_sync_keeps_the_last_good_time() {
        let conn = Connection::open_in_memory().unwrap();
        init_db(&conn).unwrap();
        let status = || json!(feed_list(&conn).unwrap())[0]["status"].clone();
        save_feed_status(&conn, "canvas", json!({ "at": "T0", "error": "offline" })).unwrap();
        assert_eq!(status().get("ok_at"), None); // never synced
        save_feed_status(&conn, "canvas", json!({ "at": "T1", "tasks": 1, "events": 0 })).unwrap();
        save_feed_status(&conn, "canvas", json!({ "at": "T2", "error": "offline" })).unwrap();
        save_feed_status(&conn, "canvas", json!({ "at": "T3", "error": "offline" })).unwrap();
        assert_eq!(status(), json!({ "at": "T3", "error": "offline", "ok_at": "T1" }));
        // the menu bar icon shows trouble only after a day without a good sync, or with none at all
        let day = 24 * 60 * 60;
        let failing = |status: Value, now: i64| {
            conn.execute("INSERT OR REPLACE INTO setting (key, value) VALUES ('feed_status_canvas', ?1)", [status.to_string()]).unwrap();
            feeds_failing(&conn, now).unwrap()
        };
        let offline = json!({ "at": "T3", "error": "offline", "ok_at": "1970-01-01T00:00:00Z" });
        assert!(!failing(offline.clone(), day - 1) && failing(offline, day));
        assert!(failing(json!({ "at": "T0", "error": "offline" }), 0));
        assert!(!failing(json!({ "at": "1970-01-01T00:00:00Z", "tasks": 1, "events": 0 }), 9 * day));
    }

    #[test]
    fn failed_download_stores_nothing_and_deleted_import_stays_gone() {
        let conn = Connection::open_in_memory().unwrap();
        init_db(&conn).unwrap();
        let now = "2026-10-04T12:00:00Z";
        let ok = json!({ "ok": [
            { "kind": "task", "source": "canvas", "uid": "event-assignment-1", "title": "Quiz", "course": null, "due_at": null, "due_date": "2026-10-12" }
        ] });
        assert_eq!(store_feed(&conn, "canvas", &ok, now), json!({ "at": now, "tasks": 1, "events": 0 }));

        // a failed download is reported and flags nothing as removed
        let failed = store_feed(&conn, "canvas", &json!({ "error": "the server answered 404" }), "2026-10-04T13:00:00Z");
        assert_eq!(failed["error"], "the server answered 404");
        assert_eq!(store_feed(&conn, "canvas", &Value::Null, now)["error"], "the fetcher sent nothing for this feed");
        assert!(!tasks(&conn).unwrap()[0].removed);

        // deleting an imported task hides it, and the next sync does not bring it back
        remove_task(&conn, 1).unwrap();
        store_feed(&conn, "canvas", &ok, "2026-10-04T14:00:00Z");
        let rows: i64 = conn.query_row("SELECT count(*) FROM task", [], |r| r.get(0)).unwrap();
        assert_eq!((tasks(&conn).unwrap().len(), rows), (0, 1));
        // a typed task is really deleted
        let typed = insert_task(&conn, &NewTask { title: "typed".into(), course: None, due_date: None, estimate_min: None }).unwrap();
        remove_task(&conn, typed).unwrap();
        assert_eq!(conn.query_row("SELECT count(*) FROM task", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    }

    #[test]
    fn feed_addresses_and_todays_events() {
        let conn = Connection::open_in_memory().unwrap();
        init_db(&conn).unwrap();
        // addresses go to the real login Keychain, under a service name only this test uses
        let kc = "com.hiennguyen.petagent.test-feeds";
        let urls = |conn: &Connection| feed_urls(conn, kc).unwrap();
        let secret = "https://example.com/secret.ics?user=a&key=b%20c";
        assert!(save_feed_url(&conn, kc, "canvas", "file:///etc/passwd").is_err());
        assert!(save_feed_url(&conn, kc, "nope", "https://example.com/a.ics").is_err());
        save_feed_url(&conn, kc, "google", secret).unwrap();
        assert_eq!(urls(&conn), [("google", Ok(secret.to_string()))]);
        // the database holds a marker, never the address
        assert_eq!(setting(&conn, "feed_url_google").unwrap().as_deref(), Some(IN_KEYCHAIN));

        // an address an older build left in the database still works, and is moved at launch
        conn.execute("INSERT INTO setting (key, value) VALUES ('feed_url_canvas', 'https://example.com/old.ics')", []).unwrap();
        assert_eq!(urls(&conn)[0], ("canvas", Ok("https://example.com/old.ics".to_string())));
        move_feed_urls_to_keychain(&conn, kc).unwrap();
        assert_eq!(setting(&conn, "feed_url_canvas").unwrap().as_deref(), Some(IN_KEYCHAIN));
        assert_eq!(urls(&conn)[0], ("canvas", Ok("https://example.com/old.ics".to_string())));
        // a value that is not text cannot be moved or synced: an error for the log and the menu bar icon
        conn.execute("UPDATE setting SET value = 5 WHERE key = 'feed_url_canvas'", []).unwrap();
        assert!(move_feed_urls_to_keychain(&conn, kc).is_err() && feeds_failing(&conn, 0).is_err());
        conn.execute("UPDATE setting SET value = ?1 WHERE key = 'feed_url_canvas'", [IN_KEYCHAIN]).unwrap();
        // a marker with nothing behind it is that feed's error, not a crash
        keychain_delete(kc, "feed_url_canvas");
        assert_eq!(urls(&conn)[0], ("canvas", Err("the address is missing from the Keychain; paste it again".to_string())));
        save_feed_url(&conn, kc, "canvas", "").unwrap();
        // Settings is told a feed is saved, never its address
        let list = json!(feed_list(&conn).unwrap());
        assert_eq!(
            list,
            json!([
                { "source": "canvas", "set": false, "file": false, "account": false, "signed_in_at": null, "status": null },
                { "source": "google", "set": true, "file": false, "account": false, "signed_in_at": null, "status": null }
            ])
        );
        // an uploaded file takes the address's place, and an address takes it back
        assert!(save_feed_file(&conn, "google", "  ").is_err());
        assert!(save_feed_file(&conn, "google", &"x".repeat(fetcher::MAX_BYTES + 1)).is_err());
        save_feed_file(&conn, "google", "BEGIN:VCALENDAR").unwrap();
        assert_eq!((urls(&conn).len(), feed_files(&conn).unwrap()), (0, vec![("google", "BEGIN:VCALENDAR".to_string())]));
        assert_eq!(json!(feed_list(&conn).unwrap())[1], json!({ "source": "google", "set": true, "file": true, "account": false, "signed_in_at": null, "status": null }));
        // signing in takes the file's place: a source holds one of address, file or account
        replace_feed(&conn, "google", "feed_account_", "1").unwrap();
        assert_eq!(json!(feed_list(&conn).unwrap())[1], json!({ "source": "google", "set": true, "file": false, "account": true, "signed_in_at": null, "status": null }));
        assert_eq!((urls(&conn).len(), feed_files(&conn).unwrap().len()), (0, 0));
        save_feed_url(&conn, kc, "google", secret).unwrap();
        assert_eq!((urls(&conn).len(), feed_files(&conn).unwrap().len()), (1, 0));
        assert_eq!(json!(feed_list(&conn).unwrap())[1]["account"], false);

        // starts now, so it lands on today whatever the local time is
        let now = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
        let today: String = conn.query_row("SELECT date('now', 'localtime')", [], |r| r.get(0)).unwrap();
        let add = |uid: &str, start: &str, end: &str, all_day: bool| {
            conn.execute(
                "INSERT INTO calendar_event (source, uid, title, start_at, end_at, all_day) VALUES ('google', ?1, ?1, ?2, ?3, ?4)",
                (uid, start, end, all_day),
            )
            .unwrap();
        };
        add("lecture", &now, &now, false);
        add("holiday", &today, &today, true);
        add("last year", "2025-01-01T10:00:00Z", "2025-01-01T11:00:00Z", false);
        add("old all-day", "2025-01-01", "2025-01-01", true);
        let titles: Vec<Value> = events_today(&conn).unwrap().iter().map(|e| e["title"].clone()).collect();
        assert_eq!(titles, ["holiday", "lecture"]);

        // forgetting a feed drops its events
        save_feed_url(&conn, kc, "google", "").unwrap();
        let events: i64 = conn.query_row("SELECT count(*) FROM calendar_event", [], |r| r.get(0)).unwrap();
        assert_eq!((urls(&conn).len(), events), (0, 0));
        assert_eq!(keychain_get(kc, "feed_url_google"), Ok(None)); // and the Keychain item with it
        // disconnecting clears an account too, and until then the list says when it was signed in
        replace_feed(&conn, "google", "feed_account_", "2026-10-08T15:00:00Z").unwrap();
        assert_eq!(json!(feed_list(&conn).unwrap())[1]["signed_in_at"], "2026-10-08T15:00:00Z");
        save_feed_url(&conn, kc, "google", "").unwrap();
        assert_eq!(json!(feed_list(&conn).unwrap())[1], json!({ "source": "google", "set": false, "file": false, "account": false, "signed_in_at": null, "status": null }));

        // an uploaded file goes through the same fetcher, with no download
        let file = Request::File { source: "google".into(), ics: ics::tests::GOOGLE.into() };
        let reply = run(&file, chrono::Utc::now(), &web);
        // the fixture's dates may be outside the window by now, so only the shape is checked
        assert!(store_feed(&conn, "google", &reply, &now).get("error").is_none());
    }

    /// The whole import against a real feed, into a throwaway database:
    ///   CANVAS_ICS_URL=https://... cargo test -- --ignored
    #[test]
    #[ignore = "needs the network and CANVAS_ICS_URL"]
    fn real_canvas_feed_round_trip() {
        let url = std::env::var("CANVAS_ICS_URL").expect("set CANVAS_ICS_URL to a Canvas calendar feed address");
        let conn = Connection::open_in_memory().unwrap();
        init_db(&conn).unwrap();
        let now = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
        let fetch = |url: String| run(&Request::Feed { source: "canvas".into(), url }, chrono::Utc::now(), &web);
        assert!(fetch("https://example.com/missing.ics".into())["error"].is_string());
        let reply = fetch(url);
        for _ in 0..2 {
            let status = store_feed(&conn, "canvas", &reply, &now);
            assert_eq!(status.get("error"), None);
            println!("{status}, {} of them listed", tasks(&conn).unwrap().len());
        }
    }

    #[test]
    fn minutes_per_day_join_old_blocks_and_recorded_time() {
        use db::{days_to_total, save_day_total};
        let conn = Connection::open_in_memory().unwrap();
        init_db(&conn).unwrap();
        // a new database starts counting recorded time today
        let today: String = conn.query_row("SELECT date('now', 'localtime')", [], |r| r.get(0)).unwrap();
        assert_eq!(setting(&conn, "auto_since").unwrap().as_deref(), Some(today.as_str()));
        // here the switch was three days ago
        conn.execute("UPDATE setting SET value = date('now', 'localtime', '-3 days') WHERE key = 'auto_since'", []).unwrap();
        let day = |back: i64| -> String {
            conn.query_row("SELECT date('now', 'localtime', ?1)", [format!("-{back} days")], |r| r.get(0)).unwrap()
        };
        // local noon `back` days ago and half an hour later, as the UTC text the tables hold
        let noon = |back: i64| -> (String, String) {
            conn.query_row(
                "SELECT strftime('%Y-%m-%dT%H:%M:%SZ', noon), strftime('%Y-%m-%dT%H:%M:%SZ', noon, '+30 minutes')
                 FROM (SELECT datetime(date('now', 'localtime', ?1) || ' 12:00:00', 'utc') AS noon)",
                [format!("-{back} days")],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap()
        };
        let block = |back: i64| conn.execute("INSERT INTO session (started_at, ended_at, planned_min, break_min) VALUES (?1, ?2, 25, 5)", noon(back)).unwrap();
        let app = |back: i64| conn.execute("INSERT INTO app_span (started_at, ended_at, app) VALUES (?1, ?2, 'Preview')", noon(back)).unwrap();

        block(5); // before the switch: its 30 minutes count, as Study
        block(2); // after it: a block no longer counts
        app(5); // before the switch: never labeled
        app(2);
        app(1);
        app(0); // today is labeled live, never saved
        assert_eq!(days_to_total(&conn).unwrap(), [day(2), day(1)]);
        // totals as label_day gives them: seconds per mode
        save_day_total(&conn, &day(2), &json!({ "study": 600, "work": 1800.0, "relax": 9999 })).unwrap();
        save_day_total(&conn, &day(1), &json!({ "relax": 500 })).unwrap(); // a day of Relax only
        assert!(days_to_total(&conn).unwrap().is_empty()); // neither is labeled again
        // a span that began yesterday and is still growing: its day is totalled again until it stops
        conn.execute("INSERT INTO app_span (started_at, ended_at, app) VALUES (?1, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), 'Preview')", [noon(1).0]).unwrap();
        assert_eq!(days_to_total(&conn).unwrap(), [day(1)]);
        conn.execute("UPDATE app_span SET ended_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-5 minutes') WHERE id = last_insert_rowid()", []).unwrap();
        assert!(days_to_total(&conn).unwrap().is_empty());

        let input = streak_input(&conn, &json!({ "study": 1200.0, "work": 300 })).unwrap();
        assert_eq!(
            input["minutes"],
            json!({ (day(5)): 30.0, (day(2)): 40.0, (day(0)): 25.0 })
        );
        assert_eq!(input["modes"], json!({ (day(5)): "study", (day(2)): "work", (day(0)): "study" }));
        assert_eq!((input["today"].as_str(), input["threshold"].as_f64()), (Some(today.as_str()), Some(25.0)));
        // a tie is Study; nothing recorded today is no entry at all; a stale row for today is not read
        assert_eq!(streak_input(&conn, &json!({ "study": 300, "work": 300 })).unwrap()["modes"][&today], "study");
        save_day_total(&conn, &today, &json!({ "study": 99999 })).unwrap();
        for nothing in [json!({}), json!(null), json!({ "relax": 4000, "unknown": 50 })] {
            assert_eq!(streak_input(&conn, &nothing).unwrap()["minutes"].get(&today), None, "{nothing}");
        }

        // the streak rule takes the minutes as they are
        let state = session::streak_of(input).unwrap();
        assert_eq!((state.today_minutes, state.today_counted), (25, true));

        // an answer about an app, or forgetting one, throws the saved totals away so they are rebuilt
        let saved = || conn.query_row("SELECT count(*) FROM day_total", [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!(saved(), 3);
        modes::set_rule(&conn, "preview", "Preview", "study").unwrap();
        assert_eq!((saved(), days_to_total(&conn).unwrap()), (0, vec![day(2), day(1)]));
        save_day_total(&conn, &day(2), &json!({ "study": 1800 })).unwrap();
        modes::forget_rule(&conn, "preview").unwrap();
        assert_eq!((saved(), modes::rules(&conn).unwrap().len()), (0, 0));
    }

    #[test]
    fn a_lock_survives_a_panic_while_it_was_held() {
        let db = std::sync::Arc::new(Mutex::new(1));
        let held = db.clone();
        let _ = std::thread::spawn(move || {
            let _guard = held.lock().unwrap();
            panic!("on purpose");
        })
        .join();
        assert!(db.lock().is_err());
        assert_eq!(*lock(&db), 1);
    }

    #[test]
    fn a_typed_line_becomes_a_row() {
        let task = parse_quick_add("MATH 101 HW3 2026-10-23 2h", "2026-10-20".parse().unwrap()).unwrap();
        let conn = Connection::open_in_memory().unwrap();
        init_db(&conn).unwrap();
        assert_eq!(insert_task(&conn, &task).unwrap(), 1);
        let row: (String, String, String, i64, String) = conn
            .query_row("SELECT title, course, due_date, estimate_min, status FROM task", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .unwrap();
        assert_eq!(row, ("HW3".into(), "MATH 101".into(), "2026-10-23".into(), 120, "todo".into()));
    }

    /// Writes to the real login Keychain under a service name of its own, then removes it.
    #[test]
    #[cfg(target_os = "macos")]
    fn keychain_round_trip_and_client_file() {
        let service = "com.hiennguyen.petagent.test";
        let get = || keychain_get(service, GOOGLE_TOKEN);
        keychain_delete(service, GOOGLE_TOKEN);
        assert_eq!(get(), Ok(None));
        keychain_set(service, GOOGLE_TOKEN, "1//0g-Abc_def.123").unwrap();
        keychain_set(service, GOOGLE_TOKEN, "1//second").unwrap(); // a new sign-in replaces the old token
        assert_eq!(get(), Ok(Some("1//second".into())));
        // a secret may hold anything a command line would choke on
        let awkward = r#"https://x.example/a.ics?b=1&c="d" $HOME;e"#;
        keychain_set(service, GOOGLE_TOKEN, awkward).unwrap();
        assert_eq!(get(), Ok(Some(awkward.into())));
        // a name may not: nothing that could add a second command to the line
        for bad in ["", "a b", "a\nadd-generic-password", "a\"b", "a;b"] {
            assert!(keychain_set(service, bad, "x").is_err(), "{bad:?}");
            assert!(keychain_set(bad, GOOGLE_TOKEN, "x").is_err(), "{bad:?}");
        }
        assert!(keychain_set(service, GOOGLE_TOKEN, "").is_err());
        assert_eq!(get(), Ok(Some(awkward.into())));
        keychain_delete(service, GOOGLE_TOKEN);
        assert_eq!(get(), Ok(None));

        let dir = std::env::temp_dir().join("pet-agent-google-client-test");
        std::fs::create_dir_all(&dir).unwrap();
        let _ = std::fs::remove_file(dir.join("google_client.json"));
        assert!(google_client(&dir).err().unwrap().starts_with("put the Google client file at "));
        std::fs::write(dir.join("google_client.json"), r#"{"web":{"client_id":"id"}}"#).unwrap();
        assert!(google_client(&dir).err().unwrap().ends_with("is not a \"Desktop app\" client file"));
        std::fs::write(dir.join("google_client.json"), r#"{"installed":{"client_id":"id","client_secret":"s","project_id":"p"}}"#).unwrap();
        assert_eq!(json!(google_client(&dir).ok().unwrap()), json!({ "client_id": "id", "client_secret": "s" }));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn sessions_tie_to_tasks_typed_merges_into_imported_and_courses_hide() {
        let conn = Connection::open_in_memory().unwrap();
        init_db(&conn).unwrap();
        let typed = |title: &str, course: Option<&str>, due: Option<&str>, estimate: Option<i64>| {
            let t = NewTask { title: title.into(), course: course.map(Into::into), due_date: due.map(Into::into), estimate_min: estimate };
            insert_task(&conn, &t).unwrap()
        };
        let feed: Vec<FeedItem> = serde_json::from_value(json!([
            { "kind": "task", "uid": "event-assignment-1", "title": "Homework 3", "course": "MATHEMTC 101", "due_at": null, "due_date": "2030-01-11" },
            { "kind": "task", "uid": "event-assignment-2", "title": "Lab 2", "course": "ART 103", "due_at": null, "due_date": "2030-01-11" },
            { "kind": "task", "uid": "event-assignment-3", "title": "Quiz A", "course": "HISTORY 200", "due_at": null, "due_date": "2030-01-12" },
            { "kind": "task", "uid": "event-assignment-4", "title": "Quiz B", "course": "HISTORY 200", "due_at": null, "due_date": "2030-01-12" }
        ]))
        .unwrap();
        sync_feed(&conn, "canvas", &feed, "2030-01-01T00:00:00Z").unwrap();
        let hw = typed("HW3", Some("MATH 101"), Some("2030-01-11"), Some(120));
        let other_day = typed("HW4", Some("MATH 101"), Some("2030-01-18"), None);
        let no_course = typed("read chapter", None, Some("2030-01-11"), None);
        let two_matches = typed("quiz", Some("HIST 200"), Some("2030-01-12"), None);
        let find = |id: i64| tasks(&conn).unwrap().into_iter().find(|t| t.id == id);
        let canvas_hw = tasks(&conn).unwrap().into_iter().find(|t| t.title == "Homework 3").unwrap().id;

        // a block from the old timer still counts toward its task; one for a task that is gone was kept, untied
        let block = |task_id: Option<i64>| old_block(&conn, 0, 45 * 60, task_id);
        block(Some(hw));
        block(Some(9999));
        block(None);
        assert_eq!(find(hw).unwrap().spent_min.round(), 45.0);
        assert_eq!(conn.query_row("SELECT count(*) FROM session WHERE task_id IS NULL", [], |r| r.get::<_, i64>(0)).unwrap(), 2);

        // same due day and course number: suggested, and only then
        assert_eq!(find(hw).unwrap().same_as.map(|s| (s.id, s.title, s.source)), Some((canvas_hw, "Homework 3".into(), "canvas".into())));
        for id in [other_day, no_course, two_matches, canvas_hw] {
            assert!(find(id).unwrap().same_as.is_none(), "{id}");
        }

        // only a typed task merges into an imported one
        assert!(merge_tasks(&conn, canvas_hw, hw).is_err());
        assert!(merge_tasks(&conn, hw, other_day).is_err());
        merge_tasks(&conn, hw, canvas_hw).unwrap();
        assert!(find(hw).is_none());
        let merged = find(canvas_hw).unwrap();
        assert_eq!((merged.title.as_str(), merged.estimate_min, merged.spent_min.round(), merged.source.as_deref()), ("Homework 3", Some(120), 45.0, Some("canvas")));
        // the next sync updates the merged task in place and does not import a second copy
        let before = tasks(&conn).unwrap().len();
        sync_feed(&conn, "canvas", &feed, "2030-01-02T00:00:00Z").unwrap();
        assert_eq!((tasks(&conn).unwrap().len(), find(canvas_hw).unwrap().estimate_min), (before, Some(120)));

        // reminders: due date against the work left, each task once a day
        assert!(!due_soon(None, 60.0) && !due_soon(Some(-5.0), 60.0) && !due_soon(Some(120.0), 60.0) && due_soon(Some(119.0), 60.0));
        assert_eq!((work_left(None, 0.0), work_left(Some(120), 45.0), work_left(Some(30), 50.0)), (60.0, 75.0, 15.0));
        assert_eq!((minutes_text(150.0), minutes_text(45.4), minutes_text(120.0), minutes_text(0.2)), ("2 h 30 min".into(), "45 min".into(), "2 h".into(), "1 min".into()));
        assert_eq!(take_reminder(&conn).unwrap(), None); // everything so far is due in 2030
        let due_in = |title: &str, minutes: i64, estimate: Option<i64>| {
            let id = typed(title, None, None, estimate);
            let at = (chrono::Utc::now() + chrono::Duration::minutes(minutes)).format("%Y-%m-%dT%H:%M:%SZ").to_string();
            conn.execute("UPDATE task SET due_at = ?2 WHERE id = ?1", (id, at)).unwrap();
            id
        };
        let essay = due_in("Essay", 150, Some(120)); // 2 h 30 min left for 2 h of work
        let later = due_in("Reading", 150, None); // 2 h 30 min left for an assumed hour: not yet
        let passed = due_in("Missed", -10, Some(120));
        let done = due_in("Done already", 30, None);
        set_done(&conn, done, true).unwrap();
        assert_eq!([essay, later, passed, done].map(|id| find(id).unwrap().soon), [true, false, false, false]);
        assert_eq!(take_reminder(&conn).unwrap().as_deref(), Some("“Essay” is due in 2 h 30 min and needs about 2 h. Start now?"));
        assert_eq!(take_reminder(&conn).unwrap(), None); // said once today
        assert!(find(essay).unwrap().soon); // the mark on its row stays
        // time spent on the task shrinks the work left, and two at once are counted
        conn.execute("UPDATE task SET reminded_at = '2020-01-01T00:00:00Z'", []).unwrap();
        block(Some(essay));
        due_in("A very long title that would not fit in the pet's little speech bubble", 20, None);
        assert_eq!(
            take_reminder(&conn).unwrap().as_deref(),
            Some("“A very long title that would not fit in…” is due in 20 min and needs about 1 h. Start now? 1 more is due soon.")
        );
        assert_eq!(find(essay).unwrap().work_min.round(), 75.0);

        // "Did you submit it?": asked once when an imported task's due time has passed; a typed one is never asked about
        let lab = tasks(&conn).unwrap().into_iter().find(|t| t.title == "Lab 2").unwrap().id;
        assert_eq!([lab, passed, essay].map(|id| find(id).unwrap().ask_submitted), [false, false, false]);
        conn.execute("UPDATE task SET due_date = '2021-03-04' WHERE id = ?1", [lab]).unwrap();
        assert!(find(lab).unwrap().ask_submitted);
        assert_eq!(take_reminder(&conn).unwrap().as_deref(), Some("“Lab 2” was due. Did you submit it?"));
        assert_eq!(take_reminder(&conn).unwrap(), None);
        assert!(find(lab).unwrap().ask_submitted); // the question stays on its row until it is answered
        // a new due date that passes is a new question, and a due-soon reminder goes first
        // (the first question is back-dated to just after the old due date, as it would be in real use)
        conn.execute(
            "UPDATE task SET due_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-1 minute'), due_date = NULL, reminded_at = '2021-03-06T00:00:00Z' WHERE id = ?1",
            [lab],
        )
        .unwrap();
        let quiz = tasks(&conn).unwrap().into_iter().find(|t| t.title == "Quiz A").unwrap().id;
        conn.execute("UPDATE task SET due_at = '2021-03-04T10:00:00Z', due_date = NULL WHERE id = ?1", [quiz]).unwrap();
        due_in("Problem set", 30, None);
        assert_eq!(take_reminder(&conn).unwrap().as_deref(), Some("“Problem set” is due in 30 min and needs about 1 h. Start now?"));
        assert_eq!(take_reminder(&conn).unwrap().as_deref(), Some("“Lab 2” was due. Did you submit it? 1 more to check."));
        set_done(&conn, lab, true).unwrap();
        assert!(!find(lab).unwrap().ask_submitted);

        // unticking a course hides its imported tasks only, and ticking it brings them back
        let shown = || json!(courses(&conn).unwrap());
        assert_eq!(shown()[0], json!({ "course": "HISTORY 200", "open": 2, "hidden": false })); // the lab is done, so ART 103 has nothing open
        set_course_shown(&conn, "HISTORY 200", false).unwrap();
        set_course_shown(&conn, "HISTORY 200", false).unwrap();
        let typed_200 = typed("my own", Some("HISTORY 200"), None, None);
        assert_eq!(shown()[0], json!({ "course": "HISTORY 200", "open": 2, "hidden": true }));
        let titles = || tasks(&conn).unwrap().into_iter().map(|t| t.title).collect::<Vec<_>>();
        assert!(!titles().contains(&"Quiz A".to_string()) && find(typed_200).is_some());
        set_course_shown(&conn, "HISTORY 200", true).unwrap();
        assert!(titles().contains(&"Quiz A".to_string()) && titles().contains(&"Quiz B".to_string()));
    }
}
