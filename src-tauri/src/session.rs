use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager};

use crate::db::{days_to_total, lock, save_day_total, setting, streak_input, Db};
use crate::rules::streaks::{streak as count_streak, Streak};

// ---- Sounds: a macOS system sound when the pet suggests a break ----

pub(crate) fn play_sound(app: &AppHandle, name: &str) {
    let off = setting(&lock(&app.state::<Db>().0), "sounds").ok().flatten().as_deref() == Some("0");
    if off {
        return;
    }
    let file = format!("/System/Library/Sounds/{name}.aiff");
    // its own thread: afplay runs for as long as the sound, and the timer must keep ticking
    std::thread::spawn(move || {
        if let Err(e) = std::process::Command::new("afplay").arg(file).status() {
            eprintln!("sound failed: {e}");
        }
    });
}

/// Whether sounds are on. Pass `on` to change it.
#[tauri::command(async)]
pub(crate) fn sounds(app: AppHandle, on: Option<bool>) -> Result<bool, String> {
    let db = app.state::<Db>();
    let conn = lock(&db.0);
    if let Some(on) = on {
        conn.execute("INSERT OR REPLACE INTO setting (key, value) VALUES ('sounds', ?1)", [if on { "1" } else { "0" }])
            .map_err(|e| e.to_string())?;
    }
    Ok(setting(&conn, "sounds").map_err(|e| e.to_string())?.as_deref() != Some("0"))
}

// ---- Streak: logic in rules/streaks.rs ----

/// Minutes per day for the streak and the heatmap. Each finished day is labeled once, by
/// rules/labels.rs, and kept in day_total; today is labeled now.
fn day_input(app: &AppHandle) -> Result<Value, String> {
    let db = app.state::<Db>();
    let days = days_to_total(&lock(&db.0)).map_err(|e| e.to_string())?;
    for day in days {
        // modes_day takes the database lock itself, so none is held across it. A day that fails
        // is skipped, not saved, so it counts as 0 for now and is tried again next minute.
        match crate::modes::modes_day(app.clone(), Some(day.clone())) {
            Ok(labeled) => save_day_total(&lock(&db.0), &day, &labeled["totals"]).map_err(|e| e.to_string())?,
            Err(e) => eprintln!("labeling {day} failed: {e}"),
        }
    }
    let today = crate::modes::modes_day(app.clone(), None)?;
    let input = streak_input(&lock(&db.0), &today["totals"]).map_err(|e| e.to_string())?;
    Ok(input)
}

/// What the panel's heatmap shows: { minutes, modes, today, threshold }.
#[tauri::command(async)]
pub(crate) fn day(app: AppHandle) -> Result<Value, String> {
    day_input(&app)
}

/// The streak from what streak_input in db.rs returns.
pub(crate) fn streak_of(mut input: Value) -> Result<Streak, String> {
    let bad = |e: serde_json::Error| e.to_string();
    let minutes = serde_json::from_value(input["minutes"].take()).map_err(bad)?;
    let today = serde_json::from_value(input["today"].take()).map_err(bad)?;
    Ok(count_streak(&minutes, today, serde_json::from_value(input["threshold"].take()).map_err(bad)?))
}

/// Computes the streak and broadcasts it to every window as a "streak" event.
pub(crate) fn streak_state(app: &AppHandle) -> Result<Streak, String> {
    let state = streak_of(day_input(app)?)?;
    app.emit("streak", &state).map_err(|e| e.to_string())?;
    Ok(state)
}

#[tauri::command(async)]
pub(crate) fn streak(app: AppHandle) -> Result<Streak, String> {
    streak_state(&app)
}

#[tauri::command(async)]
pub(crate) fn set_streak_threshold(app: AppHandle, minutes: f64) -> Result<Streak, String> {
    if !(minutes >= 1.0 && minutes <= 24.0 * 60.0) {
        return Err("threshold must be between 1 minute and 24 hours".into());
    }
    lock(&app.state::<Db>().0)
        .execute(
            "INSERT OR REPLACE INTO setting (key, value) VALUES ('streak_threshold_min', ?1)",
            [minutes],
        )
        .map_err(|e| e.to_string())?;
    streak_state(&app)
}
