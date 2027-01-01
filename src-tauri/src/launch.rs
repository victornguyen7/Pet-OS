use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

// ---- Starting and staying on (A-1 to A-5, A-7), and the crash counter (A-11) ----

/// What launchd passes: this copy is the app itself, not a user's double-click.
pub(crate) const RESIDENT: &str = "--resident";

/// The LaunchAgent, with which macOS starts the app at login and again after a crash. The file being
/// there is the "Stay on" setting (A-5); it is not stored anywhere else.
struct Agent {
    label: String,
    file: PathBuf,
    text: String,
}

impl Agent {
    /// None if macOS could not start this binary again later: it is not in an app, it runs from a disk
    /// image, or macOS runs it from a temporary copy because it was not moved after the download.
    fn new(home: &Path, label: &str, exe: &Path) -> Option<Agent> {
        let exe = exe.to_str()?;
        if !exe.contains(".app/Contents/MacOS/") || exe.contains("/AppTranslocation/") || exe.starts_with("/Volumes/") {
            return None;
        }
        let exe = exe.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        // SuccessfulExit false: started again after a crash, not after Quit, which ends with code 0.
        // Interactive: without it macOS slows the pet's processor and disk use down.
        let text = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>{label}</string>
	<key>ProgramArguments</key>
	<array>
		<string>{exe}</string>
		<string>{RESIDENT}</string>
	</array>
	<key>RunAtLoad</key>
	<true/>
	<key>KeepAlive</key>
	<dict>
		<key>SuccessfulExit</key>
		<false/>
	</dict>
	<key>ProcessType</key>
	<string>Interactive</string>
	<key>AssociatedBundleIdentifiers</key>
	<string>{label}</string>
</dict>
</plist>
"#
        );
        let file = home.join("Library/LaunchAgents").join(format!("{label}.plist"));
        Some(Agent { label: label.into(), file, text })
    }

    /// The one for this copy of the app. A dev build never has one.
    fn here(label: &str) -> Option<Agent> {
        if cfg!(debug_assertions) {
            return None;
        }
        Agent::new(&std::env::home_dir()?, label, &std::env::current_exe().ok()?)
    }

    /// The whole file or none of it: a part of it under this name would be read at the next login.
    fn write(&self) -> io::Result<()> {
        fs::create_dir_all(self.file.parent().expect("it is in LaunchAgents"))?;
        let part = self.file.with_extension("part");
        let mut file = fs::File::create(&part)?;
        file.write_all(self.text.as_bytes())?;
        file.set_permissions(fs::Permissions::from_mode(0o644))?; // launchd refuses one that others can change
        file.sync_all()?;
        fs::rename(&part, &self.file)
    }

    fn remove(&self) -> io::Result<()> {
        match fs::remove_file(&self.file) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

/// A-5: whether the app stays on, or None where it cannot. Pass `set` to change it. Turning it off does not
/// unload the job, because launchd would end the running app with it; the job is gone at the next login.
#[tauri::command]
pub(crate) fn stay_on(app: tauri::AppHandle, set: Option<bool>) -> Result<Option<bool>, String> {
    let Some(agent) = Agent::here(&app.config().identifier) else { return Ok(None) };
    match set {
        Some(true) => agent.write(),
        Some(false) => agent.remove(),
        None => Ok(()),
    }
    .map_err(|e| e.to_string())?;
    Ok(Some(agent.file.exists()))
}

/// A double-click. Makes sure that macOS runs the app, if the user wants it to stay on. The caller then
/// starts the app in the ordinary way: if a copy is running by now, the single-instance plugin asks that
/// one to show its window and ends this one, and if not (staying on is off, or macOS refused to start
/// it), this copy is the app. So a double-click always gives the user the pet, and never two of them.
pub(crate) fn launcher(label: &str) {
    let (Some(agent), Some(home)) = (Agent::here(label), std::env::home_dir()) else { return };
    let first = !home.join("Library/Application Support").join(label).join("pet.db").exists();
    let ask = || {
        crate::windows::message(
            "Pet Agent stays on all the time",
            "It starts each time you log in, and comes back by itself after a crash.\n\n\
             While it is open, it notes which apps you use and the Chrome pages you allow, so it can show you your day. \
             These notes stay on this Mac.\n\n\
             You can turn \"Stay on all the time\" off in Pet Agent's Settings.",
            Some(("OK", "Don't stay on")),
        )
    };
    if !wanted(&agent, first, ask) {
        return;
    }
    // where tauri-plugin-single-instance listens; connecting without a word is ignored there (asks_for_window)
    let socket = format!("/tmp/{}_si.sock", label.replace(['.', '-'], "_"));
    let handed_over = hand_over(&agent, launchctl, || UnixStream::connect(&socket).is_ok(), || std::thread::sleep(Duration::from_millis(100)));
    if let Err(e) = handed_over {
        eprintln!("Pet Agent cannot stay on: {e}");
        crate::windows::message(
            "Pet Agent can't stay on all the time",
            "The file that makes macOS start it could not be saved, so it will not start at login or come back after a crash. \
             Until you quit, it works as usual.\n\n\
             To try again, turn on \"Stay on all the time\" in Pet Agent's Settings.",
            None,
        );
    }
}

/// A-1: asked on the first start only. Later, no file means the user turned it off.
fn wanted(agent: &Agent, first_start: bool, ask: impl FnOnce() -> bool) -> bool {
    agent.file.exists() || (first_start && ask())
}

/// Gets the resident copy running and waits until it `answers`: 3 s for macOS to take the job, then 10 s.
fn hand_over(agent: &Agent, mut launchctl: impl FnMut(&[&str]) -> bool, answers: impl Fn() -> bool, pause: impl Fn()) -> io::Result<()> {
    let current = fs::read_to_string(&agent.file).is_ok_and(|text| text == agent.text);
    if current && answers() {
        return Ok(());
    }
    if !current {
        agent.write()?; // the first time, or the app has moved
    }
    let uid = {
        extern "C" {
            fn getuid() -> u32;
        }
        unsafe { getuid() }
    };
    let domain = format!("gui/{uid}");
    let job = format!("{domain}/{}", agent.label);
    // launchd may still hold the job as an older file described it, and keeps that one until it is told to
    // drop it. That ends a copy running from the old place, and takes a moment: hence the tries.
    launchctl(&["bootout", &job]);
    let file = agent.file.to_str().ok_or(io::ErrorKind::InvalidFilename)?;
    let taken = (0..30).any(|_| launchctl(&["bootstrap", &domain, file]) || {
        pause();
        false
    });
    if taken {
        launchctl(&["kickstart", &job]);
        let _ = (0..100).any(|_| answers() || {
            pause();
            false
        });
    }
    Ok(())
}

fn launchctl(args: &[&str]) -> bool {
    let run = Command::new("/bin/launchctl").args(args).stdout(Stdio::null()).stderr(Stdio::null()).status();
    run.is_ok_and(|status| status.success())
}

/// A-7: whether another copy, started with `args`, wants the window shown: the user's double-click does.
/// A copy started by launchd does not, nor does the launcher's look at the socket, which says nothing.
pub(crate) fn asks_for_window(args: &[String]) -> bool {
    args.first().is_some_and(|program| !program.is_empty()) && !args.iter().any(|arg| arg == RESIDENT)
}

// ---- Crash counter: how many times in a row the app started soon after the start before it ----
//
// The time is kept with the count, so nothing has to clear it after a healthy minute, and a forced kill or a
// restart of the Mac now and then never adds up. Quit clears it.

/// launchd starts a crashed app again at once, or 10 s after the last start: this is a minute, and some room.
const SOON_SECS: i64 = 90;
/// At this start in a row, the optional parts stay off.
pub(crate) const TOO_MANY: i64 = 3;
/// At this one the app gives up, with a message, instead of crashing every 10 seconds for ever.
pub(crate) const GIVE_UP: i64 = 10;

/// This run goes without the optional parts: the Chrome link and the feed sync.
pub(crate) static FEWER_PARTS: AtomicBool = AtomicBool::new(false);

/// The count with this start in it, from the file's "count time".
fn starts(saved: &str, now: i64) -> i64 {
    let mut numbers = saved.split_whitespace().map(|n| n.parse::<i64>().ok());
    match (numbers.next().flatten(), numbers.next().flatten()) {
        (Some(count), Some(at)) if (at..at.saturating_add(SOON_SECS)).contains(&now) => count.saturating_add(1),
        _ => 1,
    }
}

fn starts_file(dir: &Path) -> PathBuf {
    dir.join("pet.db.starts")
}

/// Counts this start: how many in a row it makes.
pub(crate) fn count_start(dir: &Path, now: i64) -> i64 {
    let file = starts_file(dir);
    let count = starts(&fs::read_to_string(&file).unwrap_or_default(), now);
    if let Err(e) = fs::write(&file, format!("{count} {now}")) {
        eprintln!("start not counted: {e}");
    }
    count
}

/// The app was ended on purpose.
pub(crate) fn forget_starts(dir: &Path) {
    let _ = fs::remove_file(starts_file(dir));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use std::cell::{Cell, RefCell};

    const EXE: &str = "/Applications/Pet Agent.app/Contents/MacOS/pet-agent";

    /// An empty home folder, so the real LaunchAgents folder is never touched.
    fn home(name: &str) -> PathBuf {
        let home = std::env::temp_dir().join(format!("pet-agent-launch-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        home
    }

    #[test]
    fn the_file_is_written_whole_and_macos_can_read_it() {
        let home = home("file");
        let exe = r#"/Users/a & b/<My> "Apps"/Pet Agent.app/Contents/MacOS/pet-agent"#;
        let agent = Agent::new(&home, "com.example.pet", Path::new(exe)).unwrap();
        agent.write().unwrap();
        agent.write().unwrap(); // over the old one
        let out = Command::new("/usr/bin/plutil").args(["-convert", "json", "-o", "-"]).arg(&agent.file).output().unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&out.stdout).unwrap(),
            json!({
                "Label": "com.example.pet",
                "ProgramArguments": [exe, "--resident"],
                "RunAtLoad": true,
                "KeepAlive": { "SuccessfulExit": false },
                "ProcessType": "Interactive",
                "AssociatedBundleIdentifiers": "com.example.pet",
            })
        );
        assert_eq!(fs::metadata(&agent.file).unwrap().permissions().mode() & 0o777, 0o644);
        let names: Vec<_> = fs::read_dir(home.join("Library/LaunchAgents")).unwrap().map(|f| f.unwrap().file_name()).collect();
        assert_eq!(names, ["com.example.pet.plist"]);
        agent.remove().unwrap();
        agent.remove().unwrap(); // already gone
        assert!(!agent.file.exists());
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn only_an_installed_app_can_stay_on() {
        let can = |exe: &str| Agent::new(Path::new("/nowhere"), "com.example.pet", Path::new(exe)).is_some();
        assert!(can(EXE) && can("/Users/a/Applications/Pet Agent.app/Contents/MacOS/pet-agent"));
        assert!(!can("/Users/a/PetAgent/src-tauri/target/release/pet-agent"));
        assert!(!can("/Volumes/Pet Agent/Pet Agent.app/Contents/MacOS/pet-agent"));
        assert!(!can("/private/var/folders/x/AppTranslocation/Y/d/Pet Agent.app/Contents/MacOS/pet-agent"));
        assert!(Agent::here("com.example.pet").is_none()); // a dev build, as these tests are
    }

    #[test]
    fn the_user_is_asked_on_the_first_start_only() {
        let home = home("ask");
        let agent = Agent::new(&home, "com.example.pet", Path::new(EXE)).unwrap();
        assert!(wanted(&agent, true, || true) && !wanted(&agent, true, || false));
        assert!(!wanted(&agent, false, || panic!("asked again"))); // turned off in Settings
        agent.write().unwrap();
        assert!(wanted(&agent, true, || panic!("asked again")) && wanted(&agent, false, || panic!("asked again")));
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn the_launcher_hands_over_to_the_copy_macos_runs() {
        let home = home("hand-over");
        let agent = Agent::new(&home, "com.example.pet", Path::new(EXE)).unwrap();
        let (asked, pauses) = (RefCell::new(vec![]), Cell::new(0));
        // macOS takes the job at try `takes`, and the app answers `after` pauses; gives launchctl's commands
        let run = |agent: &Agent, takes: usize, after: usize| {
            asked.borrow_mut().clear();
            pauses.set(0);
            let launchctl = |args: &[&str]| {
                asked.borrow_mut().push(args[0].to_string());
                args[0] != "bootstrap" || asked.borrow().iter().filter(|a| *a == "bootstrap").count() >= takes
            };
            hand_over(agent, launchctl, || pauses.get() >= after, || pauses.set(pauses.get() + 1)).unwrap();
            asked.borrow().join(" ")
        };
        // the first time; the old job takes a moment to go, then the app a moment to start
        assert_eq!(run(&agent, 3, 7), "bootout bootstrap bootstrap bootstrap kickstart");
        assert_eq!((pauses.get(), fs::read_to_string(&agent.file).unwrap()), (7, agent.text.clone()));
        // running already: nothing to do. Not running, after Quit: started
        assert_eq!(run(&agent, 1, 0), "");
        assert_eq!(run(&agent, 1, 2), "bootout bootstrap kickstart");
        // the app has moved: the file follows, and the copy at the old place is replaced
        let moved = Agent::new(&home, "com.example.pet", Path::new("/Users/a/Pet Agent.app/Contents/MacOS/pet-agent")).unwrap();
        assert_eq!(run(&moved, 1, 0), "bootout bootstrap kickstart");
        assert_eq!(fs::read_to_string(&agent.file).unwrap(), moved.text);
        // the app never answers, or macOS never takes the job: the waiting ends
        run(&moved, 1, usize::MAX);
        assert_eq!(pauses.get(), 100);
        run(&moved, usize::MAX, usize::MAX);
        assert_eq!(pauses.get(), 30);
        // the file cannot be written: an error for the user (#19), and macOS is not asked for anything
        fs::remove_dir_all(home.join("Library/LaunchAgents")).unwrap();
        fs::write(home.join("Library/LaunchAgents"), "in the way").unwrap();
        assert!(hand_over(&moved, |_| panic!("no file to start"), || false, || ()).is_err());
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn only_a_double_click_shows_the_window() {
        let asks = |args: &[&str]| asks_for_window(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        assert!(asks(&[EXE]) && !asks(&[EXE, RESIDENT]));
        assert!(!asks(&[""]) && !asks(&[])); // the launcher only looked whether anyone answers
    }

    #[test]
    fn only_starts_close_together_count_as_a_crash_loop() {
        assert_eq!((starts("", 1000), starts("1 1000", 1010), starts("2 1010", 1020)), (1, 2, 3));
        assert_eq!((starts("2 1000", 1089), starts("2 1000", 1090)), (3, 1)); // it ran well, or days went by
        assert_eq!((starts("2 1000", 999), starts("2", 1000), starts("x y", 1000)), (1, 1, 1)); // the clock went back; damaged

        let dir = home("starts");
        fs::create_dir_all(&dir).unwrap();
        // a crash every 10 seconds: fewer parts from the third start on, and the tenth gives up
        let counts: Vec<i64> = (0..10).map(|n| count_start(&dir, n * 10)).collect();
        assert_eq!((counts[1] < TOO_MANY, counts[2], counts[8] < GIVE_UP, counts[9]), (true, TOO_MANY, true, GIVE_UP));
        forget_starts(&dir); // Quit, or gave up
        assert_eq!(count_start(&dir, 100), 1);
        fs::remove_dir_all(&dir).unwrap();
    }
}
