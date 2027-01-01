// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // the app starts itself again like this for the network (fetcher.rs)
    if std::env::args().nth(1).as_deref() == Some("--fetch") {
        pet_agent_lib::fetch()
    } else {
        pet_agent_lib::run()
    }
}
