use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, Wry};
use tauri_nspanel::objc2_app_kit::{NSApplicationDidChangeScreenParametersNotification, NSScreen};
use tauri_nspanel::{tauri_panel, CollectionBehavior, ManagerExt, PanelBuilder, PanelHandle, PanelLevel, StyleMask};

use crate::browser::paused;
use crate::db::{lock, setting, Db};
use crate::rules::pet::{Look, Pet};

// ---- The pet's windows (N-1, N-2): the strip in the notch, and in the middle of the screen a card and the pet ----
//
// The only code that talks to AppKit about them. None ever takes the keyboard. The pet in the middle has a window
// of its own, which lets every click through: the card's window is black all over, so nothing see-through is in
// the way of the app below.

const NOTCH: &str = "notch";
const DRIFT: &str = "drift";
const SLIME: &str = "slime";

/// How far the black shape curves outward at the top of the screen, on each side.
const SHOULDER: f64 = 10.0;
/// What the strip adds to the notch at rest: on each side, and below.
const SIDE: f64 = 48.0;
const LIP: f64 = 2.0;
/// Where a screen has no notch.
const NO_NOTCH: NSSize = NSSize { width: 185.0, height: 32.0 };
/// In the middle of the screen: the card, a gap, and the pet (264 x 176) below it, with room to rock and hop
/// (src/pet/pet.css).
const CARD: NSSize = NSSize { width: 420.0, height: 156.0 };
const PET: NSSize = NSSize { width: 300.0, height: 188.0 };
/// The pet's way home, before its window closes: `leave` in src/pet/pet.css, and some room.
const LEAVE: Duration = Duration::from_millis(450);

// this macro also imports MainThreadMarker, NSPoint, NSRect, NSSize and a few more
tauri_panel! {
    panel!(PetPanel {
        config: {
            can_become_key_window: false,
            can_become_main_window: false,
            is_floating_panel: true
        }
    })
}

// ---- Where: plain functions of what macOS says about the screens. Its points count up from the bottom left of
// the main screen, so a screen left of it or below it has negative ones ----

#[derive(Clone, Copy, Debug)]
struct Screen {
    frame: NSRect,
    top: f64,   // the notch's height, 0 without one
    left: f64,  // the width beside the notch
    right: f64,
}

/// The screen with a notch, or else the main one (the first in macOS's list).
fn pick(screens: &[Screen]) -> Option<&Screen> {
    screens.iter().find(|s| s.top > 0.0).or(screens.first())
}

/// The size of the notch and the middle of it, across.
fn notch(s: &Screen) -> (NSSize, f64) {
    let width = s.frame.size.width - s.left - s.right;
    if s.top > 0.0 && s.left > 0.0 && s.right > 0.0 && width > 0.0 {
        (NSSize::new(width, s.top), s.frame.origin.x + s.left + width / 2.0)
    } else {
        (NO_NOTCH, s.frame.origin.x + s.frame.size.width / 2.0)
    }
}

/// The black shape, without its shoulders: at least the strip at rest, `below` the notch as far as asked, and
/// never more than the screen. Whole points, so nothing is blurred on an ordinary screen;
/// rounded down, so a screen left of the main one gets the same place.
fn shape(s: &Screen, width: f64, below: f64) -> NSRect {
    let (notch, middle) = notch(s);
    let screen = s.frame;
    let w = width.max(notch.width + 2.0 * SIDE).min(screen.size.width - 2.0 * SHOULDER).round();
    let h = (notch.height + below.max(LIP)).min(screen.size.height).round();
    NSRect::new(NSPoint::new((middle - w / 2.0).floor(), screen.origin.y + screen.size.height - h), NSSize::new(w, h))
}

/// The window for a shape: exactly as big, so clicks beside it reach the app below.
fn window(shape: NSRect) -> NSRect {
    let NSRect { origin, size } = shape;
    NSRect::new(NSPoint::new(origin.x - SHOULDER, origin.y), NSSize::new(size.width + 2.0 * SHOULDER, size.height))
}

/// The card and the pet under it, together in the middle of the screen.
fn centered(screen: NSRect) -> [(&'static str, NSRect); 2] {
    let x = |size: NSSize| (screen.origin.x + (screen.size.width - size.width) / 2.0).floor();
    let y = (screen.origin.y + (screen.size.height - CARD.height - PET.height) / 2.0).floor();
    [(DRIFT, NSRect::new(NSPoint::new(x(CARD), y + PET.height), CARD)), (SLIME, NSRect::new(NSPoint::new(x(PET), y), PET))]
}

fn screens(main: MainThreadMarker) -> Vec<Screen> {
    let screen = |s: Retained<NSScreen>| Screen {
        frame: s.frame(),
        top: s.safeAreaInsets().top,
        left: s.auxiliaryTopLeftArea().size.width,
        right: s.auxiliaryTopRightArea().size.width,
    };
    NSScreen::screens(main).iter().map(screen).collect()
}

/// The pet jumps to the screen with the keyboard: that is where the user is.
fn middle() -> Option<[(&'static str, NSRect); 2]> {
    Some(centered(NSScreen::mainScreen(MainThreadMarker::new()?)?.frame()))
}

/// Whether the app in front is in full screen. No permission is needed: macOS tells every app which parts of the
/// screen the one in front has taken. HideMenuBar: a slide show that covers the screen without a Space of its own.
/// On the main thread.
fn full_screen() -> bool {
    use objc2_app_kit::{NSApplication, NSApplicationPresentationOptions as Options};
    let Some(main) = MainThreadMarker::new() else { return false };
    let now = NSApplication::sharedApplication(main).currentSystemPresentationOptions();
    now.intersects(Options::FullScreen | Options::HideMenuBar)
}

/// The same, asked from another thread, which must hold no lock. If the main thread is busy for long, the cards
/// are held back: the next minute asks again.
pub(crate) fn in_full_screen(app: &AppHandle) -> bool {
    let (tell, answer) = std::sync::mpsc::channel();
    let _ = app.run_on_main_thread(move || {
        let _ = tell.send(full_screen());
    });
    answer.recv_timeout(Duration::from_secs(2)).unwrap_or(true)
}

// ---- The windows ----

/// The pet, and how it was last drawn.
#[derive(Default)]
struct Shown(Mutex<(Pet, Look)>);

pub(crate) static APP: OnceLock<AppHandle> = OnceLock::new();

objc2::define_class!(
    #[unsafe(super(objc2::runtime::NSObject))]
    #[name = "PetAgentScreenWatch"]
    struct ScreenWatch;

    impl ScreenWatch {
        #[unsafe(method(changed:))]
        fn changed(&self, _: &objc2::runtime::AnyObject) {
            if let Some(app) = APP.get() {
                screens_changed(app);
            }
        }
    }
);

/// A screen was plugged in, taken away or changed, or the lid moved.
fn screens_changed(app: &AppHandle) {
    let _ = app.emit_to(NOTCH, "screens", ()); // the page asks for its place again, with the size it needs
    for (label, frame) in middle().into_iter().flatten() {
        if let Ok(panel) = app.get_webview_panel(label) {
            panel.as_panel().setFrame_display(frame, true);
        }
    }
}

/// Makes the strip. Called once, on the main thread, when the database is there.
pub(crate) fn start(app: &AppHandle) -> Result<(), String> {
    app.manage(Shown::default());
    let _ = APP.set(app.clone());
    // safe: the method exists above and takes the notification, and the watch is never freed
    unsafe {
        let watch: Retained<ScreenWatch> = msg_send![ScreenWatch::class(), new];
        let center: Retained<AnyObject> = msg_send![objc2::class!(NSNotificationCenter), defaultCenter];
        let none: Option<&AnyObject> = None;
        let _: () = msg_send![&center, addObserver: &*watch, selector: objc2::sel!(changed:),
            name: NSApplicationDidChangeScreenParametersNotification, object: none];
        std::mem::forget(watch);
    }
    // without a screen it waits outside all of them, until macOS says that there is one
    let main = MainThreadMarker::new().ok_or("not on the main thread")?;
    let frame = pick(&screens(main)).map_or(NSRect::new(NSPoint::new(0.0, -999.0), NO_NOTCH), |s| window(shape(s, 0.0, 0.0)));
    panel(app, NOTCH, frame).map_err(|e| e.to_string())
}

/// The recipe of the notch test; each line is there for a reason in docs/architecture.md, "The notch window".
fn panel(app: &AppHandle, label: &str, frame: NSRect) -> tauri::Result<()> {
    let panel = PanelBuilder::<_, PetPanel>::new(app, label)
        .url(WebviewUrl::App("index.html".into()))
        .title("Pet")
        .level(PanelLevel::Status)
        .collection_behavior(CollectionBehavior::new().can_join_all_spaces().stationary().ignores_cycle().full_screen_auxiliary())
        .style_mask(StyleMask::empty().borderless().nonactivating_panel())
        .hides_on_deactivate(false)
        .has_shadow(false)
        .transparent(true)
        // no app can come to the front while this is made, so a start by macOS leaves the keyboard where it is. Not
        // for the middle: if the app window had the keyboard, it would lose it
        .no_activate(label == NOTCH)
        // without focused(false) the web view activates the app, and every click takes the keyboard
        .with_window(|w| w.decorations(false).transparent(true).accept_first_mouse(true).resizable(false).focused(false))
        .build()?;
    panel.as_panel().setCanHide(false); // Cmd+H and hide_panel are about the app window
    panel.as_panel().setIgnoresMouseEvents(label == SLIME);
    panel.as_panel().setFrame_display(frame, true);
    panel.show();
    Ok(())
}

#[derive(Serialize)]
pub(crate) struct Place {
    width: f64, // the black shape
    height: f64,
    camera: f64, // how far down the notch reaches: nothing is drawn behind it
}

/// Sizes the strip's window to the black shape: `width`, and `below` the notch; 0 and 0 for the strip at rest.
#[tauri::command]
pub(crate) fn place_notch(app: AppHandle, width: f64, below: f64) -> Result<Place, String> {
    let main = MainThreadMarker::new().ok_or("not on the main thread")?;
    let all = screens(main);
    let screen = pick(&all).ok_or("no screen")?;
    let shape = shape(screen, width, below);
    // not shown here: a pet the user hid stays hidden
    strip(&app).ok_or("no notch window")?.as_panel().setFrame_display(window(shape), true);
    Ok(Place { width: shape.size.width, height: shape.size.height, camera: notch(screen).0.height })
}

/// Sends the newest look to the pet's windows. Only on the main thread, so an older one never arrives last.
fn send(app: &AppHandle) {
    let look = lock(&app.state::<Shown>().0).1.clone();
    let _ = app.emit("pet", look);
}

/// A window that has just loaded asks for the look. Not answered on the spot: Tauri's own work of registering the
/// page's listener may still be in the main thread's queue, and the answer has to come after it.
#[tauri::command(async)]
pub(crate) fn pet(app: AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || send(&handle));
}

/// Tells the pet something, and shows what changed.
pub(crate) fn tell(app: &AppHandle, say: impl FnOnce(&mut Pet, i64)) {
    // read first: no other lock is waited for while the pet's is held
    let voice = setting(&lock(&app.state::<Db>().0), "personality").ok().flatten().unwrap_or_default();
    let now = chrono::Utc::now().timestamp();
    let speaks = {
        let shown = app.state::<Shown>();
        let (pet, last) = &mut *lock(&shown.0);
        say(pet, now);
        let look = pet.look(now, paused(now), &voice);
        if look == *last {
            return;
        }
        let id = |look: &Look| look.card.as_ref().map(|card| card.id);
        let speaks = (!look.text.is_empty() && look.text != last.text) || (look.card.is_some() && id(&look) != id(last));
        *last = look;
        speaks
    };
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        send(&handle);
        // something new to say brings a hidden pet back
        if let (true, Some(strip)) = (speaks, strip(&handle)) {
            strip.show();
        }
        follow(&handle);
    });
}

/// Something may have ended by the clock: a note, an open card, looking away, or the pet's minute in the middle. The
/// monitor calls it every 5 seconds, so a card is open for 15 to 20.
pub(crate) fn refresh(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        // macOS tells a page about the pointer only in the window with the keyboard, which this one never has
        let pointer: NSPoint = unsafe { msg_send![objc2::class!(NSEvent), mouseLocation] };
        let over = strip(&handle).is_some_and(|strip| contains(strip.as_panel().frame(), pointer));
        tell(&handle, |pet, now| if over { pet.hold(now) });
    });
}

fn contains(NSRect { origin, size }: NSRect, p: NSPoint) -> bool {
    // the top edge is in: that is where the pointer stops at the top of the screen
    (origin.x..origin.x + size.width).contains(&p.x) && (origin.y..=origin.y + size.height).contains(&p.y)
}

/// The card that is open, and whether the pet is showing or saying anything.
pub(crate) fn showing(app: &AppHandle) -> (Option<i64>, bool) {
    let now = chrono::Utc::now().timestamp();
    let shown = app.state::<Shown>();
    let (pet, look) = &*lock(&shown.0);
    (pet.open.as_ref().filter(|(_, until)| now < *until).map(|(card, _)| card.id), look.card.is_some() || !look.text.is_empty())
}

/// The user said so on a drift card: no nudge, no blocked site, and only "Due soon" cards.
pub(crate) fn on_break(app: &AppHandle, now: i64) -> bool {
    lock(&app.state::<Shown>().0).0.on_break(now)
}

fn strip(app: &AppHandle) -> Option<PanelHandle<Wry>> {
    app.get_webview_panel(NOTCH).ok()
}

/// Whether the user has not hidden the pet. On the main thread.
pub(crate) fn visible(app: &AppHandle) -> bool {
    strip(app).is_some_and(|strip| strip.is_visible())
}

/// P-1: hides the pet, wherever it is, or shows it again. On the main thread, as shortcuts and menus are.
pub(crate) fn toggle(app: &AppHandle) -> tauri::Result<()> {
    if let Some(strip) = strip(app) {
        if strip.is_visible() {
            strip.hide();
        } else {
            strip.show();
        }
        follow(app);
    }
    Ok(())
}

/// The pet sits in the middle only while it should, and not while it is hidden.
fn in_the_middle(app: &AppHandle) -> bool {
    visible(app) && lock(&app.state::<Shown>().0).1.middle
}

/// Makes the windows in the middle, or closes them once the pet has gone home. On the main thread.
fn follow(app: &AppHandle) {
    let sitting = [DRIFT, SLIME].iter().any(|label| app.get_webview_panel(label).is_ok());
    if in_the_middle(app) {
        for (label, frame) in middle().into_iter().flatten() {
            if app.get_webview_panel(label).is_err() {
                if let Err(e) = panel(app, label, frame) {
                    eprintln!("the pet could not come to the middle: {e}");
                }
            }
        }
    } else if sitting {
        let app = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(LEAVE);
            let handle = app.clone();
            let _ = app.run_on_main_thread(move || {
                if in_the_middle(&handle) {
                    return; // it was called back meanwhile
                }
                for label in [DRIFT, SLIME] {
                    // to_window makes it an ordinary window again, which Tauri knows how to end
                    if let Some(Err(e)) = handle.get_webview_panel(label).ok().and_then(|p| p.to_window()).map(|w| w.destroy()) {
                        eprintln!("the pet's window in the middle did not close: {e}");
                    }
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
        NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
    }
    fn plain(x: f64, y: f64, w: f64, h: f64) -> Screen {
        Screen { frame: rect(x, y, w, h), top: 0.0, left: 0.0, right: 0.0 }
    }
    /// The author's MacBook, with its lower left corner at `x`, `y`.
    fn macbook(x: f64, y: f64) -> Screen {
        Screen { top: 32.0, left: 663.5, right: 663.5, ..plain(x, y, 1512.0, 982.0) }
    }

    #[test]
    fn the_strip_sits_around_the_notch() {
        let strip = shape(&macbook(0.0, 0.0), 0.0, 0.0);
        assert_eq!(strip, rect(615.0, 948.0, 281.0, 34.0)); // 185 and 48 on each side; 2 below
        assert_eq!(window(strip), rect(605.0, 948.0, 301.0, 34.0));
        // its top is the top of the screen, and it covers the whole notch
        assert_eq!(strip.origin.y + strip.size.height, 982.0);
        assert!(strip.origin.x + SIDE <= 663.5 + 0.5 && strip.origin.x + strip.size.width - SIDE >= 1512.0 - 663.5 - 0.5);
        // a bigger notch that is not quite in the middle: around that one
        let other = Screen { top: 38.0, left: 700.0, right: 800.0, ..plain(0.0, 0.0, 1720.0, 1117.0) };
        assert_eq!(shape(&other, 0.0, 0.0), rect(652.0, 1077.0, 316.0, 40.0));
    }

    #[test]
    fn a_line_makes_it_grow_down_and_never_off_the_screen() {
        let mac = macbook(0.0, 0.0);
        assert_eq!(shape(&mac, 300.0, 50.0), rect(606.0, 900.0, 300.0, 82.0));
        assert_eq!(shape(&mac, 100.0, -5.0), shape(&mac, 0.0, 0.0)); // never smaller than at rest
        assert_eq!(window(shape(&mac, 1e9, 1e9)), rect(0.0, 0.0, 1512.0, 982.0));
    }

    #[test]
    fn every_card_hangs_from_the_top_and_fits() {
        // width and height below the camera of each card, as src/pet/pet.css draws it
        for (width, below) in [(560.0, 154.0), (560.0, 248.0), (560.0, 144.0), (420.0, 144.0)] {
            for screen in [macbook(0.0, 0.0), macbook(-1512.0, 98.0), plain(0.0, 0.0, 1920.0, 1080.0), plain(-1280.0, -720.0, 1280.0, 720.0)] {
                let (card, edge) = (shape(&screen, width, below), screen.frame);
                assert_eq!(card.size, NSSize::new(width, 32.0 + below)); // the notch, and a screen without one, are 32 high
                assert_eq!(card.origin.y + card.size.height, edge.origin.y + edge.size.height);
                assert_eq!(card.origin.x + width / 2.0, edge.origin.x + edge.size.width / 2.0);
                let around = window(card);
                assert!(contains(edge, around.origin) && around.size.width == width + 2.0 * SHOULDER);
            }
        }
        // the card in the middle touches the room the pet hops in, and both are on the smallest screen
        for screen in [rect(0.0, 0.0, 1512.0, 982.0), rect(-1024.0, 0.0, 1024.0, 640.0)] {
            let [(_, card), (_, pet)] = centered(screen);
            assert!(card.origin.y == pet.origin.y + pet.size.height && contains(screen, card.origin) && contains(screen, pet.origin));
        }
    }

    #[test]
    fn the_pointer_is_over_the_shape_up_to_the_top_edge() {
        let strip = window(shape(&macbook(0.0, 0.0), 0.0, 0.0));
        assert!(contains(strip, NSPoint::new(756.0, 982.0)) && contains(strip, NSPoint::new(605.0, 948.0)));
        assert!(!contains(strip, NSPoint::new(604.0, 970.0)) && !contains(strip, NSPoint::new(756.0, 947.0)));
    }

    #[test]
    fn a_screen_without_a_notch_gets_the_same_shape_at_the_top_center() {
        assert_eq!(shape(&plain(0.0, 0.0, 1920.0, 1080.0), 0.0, 0.0), rect(819.0, 1046.0, 281.0, 34.0));
        // macOS gives a height but no areas beside it: not a notch as wide as the screen
        let odd = Screen { top: 32.0, ..plain(0.0, 0.0, 1512.0, 982.0) };
        assert_eq!(shape(&odd, 0.0, 0.0).size, NSSize::new(281.0, 34.0));
    }

    #[test]
    fn screens_left_of_above_and_below_the_main_one() {
        for (x, y) in [(-1512.0, 0.0), (-1512.0, -300.0), (200.0, 1080.0), (1920.0, -982.0)] {
            // the notch wins wherever its screen is, also when another one is the main screen
            let all = [plain(0.0, 0.0, 1920.0, 1080.0), macbook(x, y)];
            assert_eq!(shape(pick(&all).unwrap(), 0.0, 0.0), rect(615.0 + x, 948.0 + y, 281.0, 34.0));
            // and the middle is the middle of the screen that is given
            assert_eq!(centered(all[1].frame), [(DRIFT, rect(546.0 + x, 507.0 + y, 420.0, 156.0)), (SLIME, rect(606.0 + x, 319.0 + y, 300.0, 188.0))]);
        }
        // no notch anywhere (the lid is closed): the main screen
        let all = [plain(0.0, 0.0, 1920.0, 1080.0), plain(-2560.0, 100.0, 2560.0, 1440.0)];
        assert_eq!(shape(pick(&all).unwrap(), 0.0, 0.0).origin, NSPoint::new(819.0, 1046.0));
        assert_eq!(shape(&all[1], 0.0, 0.0), rect(-1421.0, 1506.0, 281.0, 34.0));
        assert!(pick(&[]).is_none());
    }
}
