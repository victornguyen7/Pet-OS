use std::sync::atomic::{AtomicBool, AtomicI64, Ordering::Relaxed};
use std::sync::Mutex;

use tauri::image::Image;
use tauri::menu::{Menu, MenuEvent, MenuItem, MenuItemKind, PredefinedMenuItem};
use tauri::tray::{TrayIcon, TrayIconBuilder};
use tauri::{include_image, AppHandle, Manager, Wry};

use crate::browser::{paused, toggle_away, GAP_SECS};
use crate::cards::end_break;
use crate::db::{lock, Db};
use crate::feeds::feeds_failing;
use crate::launch::FEWER_PARTS;
use crate::notch;
use crate::windows::{hide_panel, open_panel};

// ---- Menu bar icon (A-8), and Cmd+Q (A-6) ----

/// When the monitor last stored a sample (epoch seconds), and whether its last try failed.
static NOTED_AT: AtomicI64 = AtomicI64::new(0);
static FAILED: AtomicBool = AtomicBool::new(false);

/// The monitor says how each sample went.
pub(crate) fn sampled(saved: bool, now: i64) {
    FAILED.store(!saved, Relaxed);
    if saved {
        NOTED_AT.store(now, Relaxed);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    Watching,
    Idle,
    OnBreak,
    Away,
    NotSaving,
    FewerParts,
    FeedsFailing,
}

/// What the icon shows. Looking away comes first: the user asked for it, and nothing is tried meanwhile.
fn state(away: bool, failed: bool, fewer_parts: bool, feeds_failing: bool, since_noted: i64, on_break: bool) -> State {
    if away {
        State::Away
    } else if failed {
        State::NotSaving
    } else if fewer_parts {
        State::FewerParts
    } else if feeds_failing {
        State::FeedsFailing
    } else if since_noted > GAP_SECS {
        State::Idle
    } else if on_break {
        State::OnBreak
    } else {
        State::Watching
    }
}

impl State {
    fn words(self) -> &'static str {
        match self {
            State::Watching => "Watching",
            State::Idle => "Idle: nothing is being noted",
            State::OnBreak => "On a break: no nudges until you study or work again",
            State::Away => "Looking away",
            State::NotSaving => "Trouble: your activity can't be saved",
            State::FewerParts => "Trouble: it kept crashing, so Chrome and syncing are off. Quit and reopen to retry",
            State::FeedsFailing => "Trouble: a calendar is not syncing, see Settings",
        }
    }

    /// The slime of src/pet in black on clear; macOS colors it for the menu bar. 24 x 18 points, at 2x.
    fn icon(self) -> Image<'static> {
        match self {
            State::Watching | State::OnBreak => include_image!("icons/tray/watching.png"),
            State::Idle => include_image!("icons/tray/idle.png"),
            State::Away => include_image!("icons/tray/away.png"),
            State::NotSaving | State::FewerParts | State::FeedsFailing => include_image!("icons/tray/trouble.png"),
        }
    }
}

struct Tray {
    icon: TrayIcon,
    menu: Menu<Wry>,
    end_break: MenuItem<Wry>, // in the menu only during a break
    state: MenuItem<Wry>,
    pet: MenuItem<Wry>,
    away: MenuItem<Wry>,
    shown: Mutex<Option<(State, bool, bool)>>, // the state, "the pet is visible" and "on a break" last drawn
}

/// Adds the icon and its menu, and takes the ending of the app off Cmd+Q.
pub(crate) fn start(app: &AppHandle) -> tauri::Result<()> {
    let item = |id: &str, text: &str| MenuItem::with_id(app, id, text, true, None::<&str>);
    let state = MenuItem::new(app, State::Idle.words(), false, None::<&str>)?;
    let (pet, away) = (item("pet", "Hide pet")?, item("away", "Look away for 15 minutes")?);
    let line = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&state, &line, &item("open", "Open app")?, &pet, &away, &line, &item("quit", "Quit")?])?;
    let icon = TrayIconBuilder::new().icon_templated(State::Idle.icon()).menu(&menu).build(app)?;
    let end_break = item("break", "End the break")?;
    app.manage(Tray { icon, menu, end_break, state, pet, away, shown: Mutex::new(None) });
    app.on_menu_event(on_menu);
    refresh(app);

    // Tauri's ready-made Quit, the last item of its first menu, calls terminate: and cannot be stopped.
    // The rest of that menu bar stays, so copy, paste, Cmd+W and Cmd+H work as in any app.
    // Our own Quit has no shortcut; it is there because macOS can hide the menu bar icon.
    if let Some(first) = app.menu().and_then(|menu| menu.items().ok()?.first()?.as_submenu().cloned()) {
        let is_quit = |item: &MenuItemKind<Wry>| {
            item.as_predefined_menuitem().is_some_and(|item| item.text().is_ok_and(|text| text.starts_with("Quit")))
        };
        if let Some(at) = first.items()?.iter().rposition(is_quit) {
            first.remove_at(at)?;
            first.append(&MenuItem::with_id(app, "hide", "Hide Window", true, Some("Cmd+Q"))?)?;
            first.append(&item("quit", "Quit Pet Agent")?)?;
        } else {
            eprintln!("no ready-made Quit in the app menu: Cmd+Q may end the app");
        }
    }
    Ok(())
}

/// A click in either menu.
fn on_menu(app: &AppHandle, event: MenuEvent) {
    let done = match event.id().as_ref() {
        "open" => open_panel(app),
        "hide" => hide_panel(app),
        "pet" => notch::toggle(app),
        "away" => toggle_away(app),
        "break" => {
            end_break(app.clone());
            Ok(())
        }
        "quit" => return app.exit(0), // 0: macOS must not start it again (A-4)
        _ => return,
    };
    if let Err(e) = done {
        eprintln!("menu: {e}");
    }
    refresh(app);
}

/// Draws the icon and the menu again if what they show has changed. The monitor calls it with each sample.
pub(crate) fn refresh(app: &AppHandle) {
    let now = chrono::Utc::now().timestamp();
    // settings that cannot be read stop the sync too
    let feeds = feeds_failing(&lock(&app.state::<Db>().0), now).unwrap_or(true);
    let on_break = notch::on_break(app, now);
    let state = state(paused(now), FAILED.load(Relaxed), FEWER_PARTS.load(Relaxed), feeds, now - NOTED_AT.load(Relaxed), on_break);
    let handle = app.clone();
    // sent, not waited for: an open menu may hold the main thread up, and the monitor must go on
    let _ = app.run_on_main_thread(move || {
        let Some(tray) = handle.try_state::<Tray>() else { return };
        let pet = notch::visible(&handle);
        let before = lock(&tray.shown).replace((state, pet, on_break));
        if before == Some((state, pet, on_break)) {
            return;
        }
        let draw = || {
            tray.icon.set_icon_templated(Some(state.icon()))?;
            tray.icon.set_tooltip(Some(format!("{}: {}", handle.package_info().name, state.words())))?;
            tray.state.set_text(state.words())?;
            // under the first line; also while that line says something more urgent than the break
            match (before.is_some_and(|(.., on_break)| on_break), on_break) {
                (false, true) => tray.menu.insert(&tray.end_break, 1)?,
                (true, false) => tray.menu.remove(&tray.end_break)?,
                _ => {}
            }
            tray.pet.set_text(if pet { "Hide pet" } else { "Show pet" })?;
            tray.away.set_text(if state == State::Away { "Stop looking away" } else { "Look away for 15 minutes" })
        };
        if let Err(e) = draw() {
            eprintln!("menu bar icon: {e}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icon_shows_the_state_that_matters_most() {
        assert_eq!(state(false, false, false, false, 0, false), State::Watching);
        assert_eq!(state(false, false, false, false, GAP_SECS, false), State::Watching); // a sample may be late
        assert_eq!(state(false, false, false, false, GAP_SECS + 1, false), State::Idle);
        // on a break it still notes, so the icon stays; the words say why the pet is quiet
        assert_eq!(state(false, false, false, false, 0, true), State::OnBreak);
        assert_eq!(state(false, false, false, true, 0, true), State::FeedsFailing);
        // trouble is shown also while nobody is there: a lost sample first, then parts left off, then a feed
        assert_eq!(state(false, false, false, true, 9999, false), State::FeedsFailing);
        assert_eq!(state(false, false, true, true, 9999, false), State::FewerParts);
        assert_eq!(state(false, true, true, true, 9999, false), State::NotSaving);
        // looking away hides everything else
        assert_eq!(state(true, true, true, true, 0, false), State::Away);
    }
}
