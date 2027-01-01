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
        panel.hide()
    } else {
        panel.show()?;
        panel.set_focus()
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
