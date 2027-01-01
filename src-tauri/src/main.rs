// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    match std::env::args().nth(1).as_deref() {
        // the app starts itself again like this for the network (fetcher.rs)
        Some("--fetch") => pet_agent_lib::fetch(),
        // macOS starts it like this, at login and after a crash (launch.rs)
        Some("--resident") => pet_agent_lib::run(),
        // the user's double-click
        _ => pet_agent_lib::open(),
    }
}
