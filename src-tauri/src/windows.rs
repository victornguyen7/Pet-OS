use tauri::{AppHandle, Manager};

// ---- Windows ----

#[cfg(target_os = "macos")]
pub(crate) fn move_to_active_space(window: &tauri::WebviewWindow) {
    use objc2_app_kit::{NSWindow, NSWindowCollectionBehavior};
    if let Ok(ptr) = window.ns_window() {
        let ns_window = unsafe { &*(ptr as *const NSWindow) };
        let behavior = ns_window.collectionBehavior();
        ns_window.setCollectionBehavior(behavior | NSWindowCollectionBehavior::MoveToActiveSpace);
    }
}

#[tauri::command]
pub(crate) fn toggle_panel(app: AppHandle) -> tauri::Result<()> {
    let panel = app.get_webview_window("panel").expect("panel window in tauri.conf.json");
    if panel.is_visible()? {
        hide_panel(&app)
    } else {
        open_panel(&app)
    }
}

/// A-6: hides the app window and gives the keyboard back to the app used before.
pub(crate) fn hide_panel(app: &AppHandle) -> tauri::Result<()> {
    app.get_webview_window("panel").expect("panel window in tauri.conf.json").hide()?;
    // the pet is still a window of this app, so macOS would keep the app in front and give the pet the keys
    #[cfg(target_os = "macos")]
    if let Some(main) = objc2::MainThreadMarker::new() {
        let app = objc2_app_kit::NSApplication::sharedApplication(main);
        // not in front (the close button was clicked from another app): nothing to give back
        if app.isActive() {
            app.hide(None);
            app.unhideWithoutActivation(); // a pet the user hid stays hidden
        }
    }
    Ok(())
}

/// Shows the app window on the current Space and gives it the keyboard.
pub(crate) fn open_panel(app: &AppHandle) -> tauri::Result<()> {
    let panel = app.get_webview_window("panel").expect("panel window in tauri.conf.json");
    #[cfg(target_os = "macos")]
    app.show()?; // after Cmd+H
    panel.unminimize()?; // set_focus does nothing to a minimized window
    panel.show()?;
    panel.set_focus()
}

/// P-1: hides the pet, or shows it again.
pub(crate) fn toggle_pet(app: &AppHandle) -> tauri::Result<()> {
    let pet = app.get_webview_window("pet").expect("pet window in tauri.conf.json");
    if pet.is_visible()? {
        pet.hide()
    } else {
        pet.show()
    }
}

/// Shows a message and waits for OK. macOS draws it, not this app's own event loop: at start the pet's
/// page must not get to call commands while the message is up, because there is no database for them.
#[cfg(target_os = "macos")]
pub(crate) fn alert(title: &str, text: &str) {
    use core_foundation::{base::TCFType, string::{CFString, CFStringRef}};
    use std::{ffi::c_void, ptr::null};
    extern "C" {
        fn CFUserNotificationDisplayAlert(
            timeout: f64, // 0: waits until answered
            flags: usize, // 0: the "stop" kind
            icon: *const c_void,
            sound: *const c_void,
            localization: *const c_void,
            header: CFStringRef,
            message: CFStringRef,
            default_button: CFStringRef, // null: "OK"
            alternate_button: CFStringRef,
            other_button: CFStringRef,
            response: *mut usize,
        ) -> i32;
    }
    let (title, text, mut response) = (CFString::new(title), CFString::new(text), 0);
    unsafe {
        CFUserNotificationDisplayAlert(
            0.0, 0, null(), null(), null(),
            title.as_concrete_TypeRef(), text.as_concrete_TypeRef(), null(), null(), null(),
            &mut response,
        );
    }
}
