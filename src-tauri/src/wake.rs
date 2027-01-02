use std::sync::atomic::{AtomicI64, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;
use std::time::Duration;

use crate::browser::GAP_SECS;
use crate::db::lock;

// ---- Sleep and wake (A-9): the loops in lib.rs go on at once, and time asleep is not noted ----

/// When the Mac last went to sleep (epoch seconds).
static SLEPT_AT: AtomicI64 = AtomicI64::new(0);

/// One for each loop that wants to know. They are never dropped, so a loop's wait always lasts its time.
static LOOPS: Mutex<Vec<Sender<()>>> = Mutex::new(Vec::new());

pub(crate) fn slept_at() -> i64 {
    SLEPT_AT.load(Relaxed)
}

/// Gets a word each time the Mac wakes.
pub(crate) fn on_wake() -> Receiver<()> {
    let (tell, woken) = channel();
    lock(&LOOPS).push(tell);
    woken
}

/// Waits for `limit`, or until the Mac wakes: true if it did. Several wakes missed meanwhile count as one.
pub(crate) fn wait(woken: &Receiver<()>, limit: Duration) -> bool {
    let woke = woken.recv_timeout(limit).is_ok();
    while woken.try_recv().is_ok() {}
    woke
}

/// Whether a sample at `now` is too close to falling asleep at `slept_at`. Samples up to GAP_SECS apart are
/// joined, so dropping these keeps the time before a sleep and after it apart, however short the sleep was.
pub(crate) fn just_slept(now: i64, slept_at: i64) -> bool {
    (slept_at..=slept_at + GAP_SECS).contains(&now)
}

#[cfg(target_os = "macos")]
objc2::define_class!(
    #[unsafe(super(objc2::runtime::NSObject))]
    #[name = "PetAgentSleepWatch"]
    struct SleepWatch;

    impl SleepWatch {
        #[unsafe(method(slept:))]
        fn slept(&self, _: &objc2::runtime::AnyObject) {
            SLEPT_AT.store(chrono::Utc::now().timestamp(), Relaxed);
        }

        #[unsafe(method(woke:))]
        fn woke(&self, _: &objc2::runtime::AnyObject) {
            for tell in lock(&LOOPS).iter() {
                let _ = tell.send(());
            }
        }
    }
);

/// Asks macOS to say when the Mac goes to sleep and when it is awake again.
#[cfg(target_os = "macos")]
pub(crate) fn start() {
    use objc2::{msg_send, rc::Retained, sel, ClassType};
    use objc2_app_kit::{NSWorkspace, NSWorkspaceDidWakeNotification, NSWorkspaceWillSleepNotification};
    let center = NSWorkspace::sharedWorkspace().notificationCenter();
    // safe: both methods exist above and take the notification, and the watch is never freed
    unsafe {
        let watch: Retained<SleepWatch> = msg_send![SleepWatch::class(), new];
        center.addObserver_selector_name_object(&watch, sel!(slept:), Some(NSWorkspaceWillSleepNotification), None);
        center.addObserver_selector_name_object(&watch, sel!(woke:), Some(NSWorkspaceDidWakeNotification), None);
        std::mem::forget(watch);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wait_ends_when_the_mac_wakes() {
        let (tell, woken) = channel();
        assert!(!wait(&woken, Duration::ZERO));
        // two wakes during one long sync are one reason to sync again
        tell.send(()).unwrap();
        tell.send(()).unwrap();
        assert!(wait(&woken, Duration::from_secs(60)) && !wait(&woken, Duration::ZERO));
    }

    #[test]
    fn samples_around_a_sleep_are_never_joined() {
        let slept_at = 1000;
        let kept: Vec<i64> = [995, 1000, 1005, 1015, 1016, 9999].into_iter().filter(|now| !just_slept(*now, slept_at)).collect();
        assert_eq!(kept, [995, 1016, 9999]);
        assert!(1016 - slept_at > GAP_SECS); // the newest sample before the sleep is no later than it
        assert!(!just_slept(1000, 0)); // not since the start
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn no_span_holds_time_asleep() {
        // a sample every 5 s, except while the lid is closed: for 8 seconds, and for a night
        for asleep in [8, 8 * 60 * 60] {
            let conn = rusqlite::Connection::open_in_memory().unwrap();
            crate::db::init_db(&conn).unwrap();
            let (slept_at, woke) = (1012, 1012 + asleep);
            for now in [1000, 1005, 1010].into_iter().chain((woke..=woke + 30).step_by(5)).filter(|now| !just_slept(*now, slept_at)) {
                crate::monitor::record_app(&conn, "Preview", None, now).unwrap();
                crate::monitor::record_audio(&conn, now).unwrap();
                crate::browser::record_page(&conn, None, "https://example.com/", "A", now).unwrap();
            }
            for table in ["app_span", "audio_span", "activity_span"] {
                let sql = format!("SELECT count(*), max(unixepoch(started_at) < {woke} AND unixepoch(ended_at) > {slept_at}) FROM {table}");
                assert_eq!(conn.query_row(&sql, [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap(), (2, 0), "{table}, {asleep} s");
            }
        }
    }
}
