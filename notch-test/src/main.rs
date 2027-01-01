//! Step 0 of docs/spec.md: does a card in the notch work without taking the keyboard?
//! Throwaway. Results go to the terminal; no app names or titles are read.
use objc2_app_kit::{NSRunningApplication, NSScreen};
use tauri::{AppHandle, Manager, WebviewUrl};
use tauri_nspanel::{tauri_panel, CollectionBehavior, PanelBuilder, PanelLevel, StyleMask};

const LABEL: &str = "notch";
const SHOULDER: f64 = 10.0;

// This macro also imports MainThreadMarker, NSWindow, NSPoint, NSRect and NSSize.
tauri_panel! {
    panel!(NotchPanel {
        config: {
            can_become_key_window: false,
            can_become_main_window: false,
            is_floating_panel: true
        }
    })
}

/// The screen to sit on, and its notch (width, height); a made-up one where there is none.
// shortcut: picks the screen on each open or close only, follow screen changes in step 3.
fn notch(mtm: MainThreadMarker) -> Option<(NSRect, f64, f64)> {
    let screens = NSScreen::screens(mtm);
    let screen = screens.iter().find(|s| s.safeAreaInsets().top > 0.0).or_else(|| NSScreen::mainScreen(mtm))?;
    let frame = screen.frame();
    let height = screen.safeAreaInsets().top;
    if height == 0.0 {
        return Some((frame, 185.0, 32.0));
    }
    let sides = screen.auxiliaryTopLeftArea().size.width + screen.auxiliaryTopRightArea().size.width;
    Some((frame, frame.size.width - sides, height))
}

fn on_main<T: Send + 'static>(app: &AppHandle, f: impl FnOnce(&NSWindow, MainThreadMarker) -> T + Send + 'static) -> Result<T, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let handle = app.clone();
    app.run_on_main_thread(move || {
        let window = handle.get_webview_window(LABEL).and_then(|w| w.ns_window().ok());
        if let (Some(ptr), Some(mtm)) = (window, MainThreadMarker::new()) {
            // SAFETY: a live NSWindow owned by Tauri, used on the main thread only.
            let _ = tx.send(f(unsafe { &*(ptr as *const NSWindow) }, mtm));
        }
    })
    .map_err(|e| e.to_string())?;
    rx.recv().map_err(|_| "the notch window is gone".into())
}

/// Sizes the window to the black shape, so clicks around it never reach us. Returns the notch size.
#[tauri::command(async)]
fn place(app: AppHandle, width: f64, height: f64) -> Result<(f64, f64), String> {
    on_main(&app, move |window, mtm| {
        let (screen, notch_w, notch_h) = notch(mtm).ok_or("no screen")?;
        let (w, h) = if width > 0.0 { (width, height) } else { (notch_w + 96.0, notch_h + 2.0) };
        let (left, top) = (screen.origin.x + (screen.size.width - w) / 2.0, screen.origin.y + screen.size.height);
        let frame = NSRect::new(
            NSPoint::new(left - SHOULDER, top - h),
            NSSize::new(w + 2.0 * SHOULDER, h),
        );
        window.setFrame_display(frame, true);
        window.orderFrontRegardless();
        let real = window.frame();
        println!("place: notch {notch_w}x{notch_h}, asked {:?} {:?}, got {:?} {:?}", frame.origin, frame.size, real.origin, real.size);
        Ok((notch_w, notch_h))
    })?
}

/// Asks macOS which window a click would hit, without clicking. It answers for the old size right after a resize.
#[tauri::command(async)]
fn probe(app: AppHandle) -> Result<(), String> {
    on_main(&app, |window, mtm| {
        let f = window.frame();
        let (left, right, bottom, middle) = (f.origin.x, f.origin.x + f.size.width, f.origin.y, f.origin.y + f.size.height / 2.0);
        for (name, x, y, want) in [
            ("on the shape", left + SHOULDER + 20.0, middle, true),
            ("left of it", left - 3.0, middle, false),
            ("right of it", right + 3.0, middle, false),
            ("below it", (left + right) / 2.0, bottom - 3.0, false),
        ] {
            let hit = NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(NSPoint::new(x, y), 0, mtm) == window.windowNumber();
            println!("  a click {name}: {}", if hit == want { "ok" } else { "WRONG WINDOW" });
        }
    })
}

/// Called after a click. True when the app in front kept the keyboard.
#[tauri::command(async)]
fn kept_focus(app: AppHandle, what: String) -> Result<bool, String> {
    on_main(&app, move |window, _| {
        let kept = !window.isKeyWindow() && !NSRunningApplication::currentApplication().isActive();
        println!("{what}: {}", if kept { "the other app kept the keyboard" } else { "WE TOOK THE KEYBOARD" });
        kept
    })
}

#[tauri::command]
fn quit(app: AppHandle) {
    app.exit(0);
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_nspanel::init())
        .invoke_handler(tauri::generate_handler![place, probe, kept_focus, quit])
        .setup(|app| {
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            PanelBuilder::<_, NotchPanel>::new(app.handle(), LABEL)
                .url(WebviewUrl::App("index.html".into()))
                .level(PanelLevel::Status)
                .collection_behavior(
                    CollectionBehavior::new().can_join_all_spaces().stationary().ignores_cycle().full_screen_auxiliary(),
                )
                .style_mask(StyleMask::empty().borderless().nonactivating_panel())
                .hides_on_deactivate(false)
                .has_shadow(false)
                .transparent(true)
                .no_activate(true)
                // Without focused(false), the web view activates the app and every click takes the keyboard.
                .with_window(|w| w.decorations(false).transparent(true).accept_first_mouse(true).resizable(false).focused(false))
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running the notch test");
}
