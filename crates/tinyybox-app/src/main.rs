// Without this, Windows opens a console behind the app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::{Mutex, PoisonError};

use serde_json::Value;
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;
use tinyybox_app::Session;

/// Async so that slow imports do not freeze the window.
#[tauri::command(async)]
fn call(session: State<'_, Mutex<Session>>, cmd: String, args: Value) -> Result<Value, String> {
    session
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .call(&cmd, args)
        .map_err(|error| error.to_string())
}

/// Ask the user for a file. Returns `None` if they cancel.
#[tauri::command(async)]
fn pick(app: AppHandle, kind: String, name: Option<String>) -> Option<String> {
    let dialog = app.dialog().file();
    let file = match kind.as_str() {
        "sheet" => dialog
            .add_filter(
                "Spreadsheets",
                &["xlsx", "xlsm", "xls", "xlsb", "ods", "csv", "tsv", "txt"],
            )
            .blocking_pick_file(),
        "open" => dialog
            .add_filter("tinyybox files", &["tybx"])
            .blocking_pick_file(),
        _ => dialog
            .add_filter("tinyybox files", &["tybx"])
            .set_file_name(format!("{}.tybx", name.unwrap_or_default()))
            .blocking_save_file(),
    };
    let path = file?.into_path().ok()?;
    Some(path.to_string_lossy().into_owned())
}

fn main() {
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(Mutex::new(Session::default()))
        .invoke_handler(tauri::generate_handler![call, pick])
        .run(tauri::generate_context!());
    if let Err(error) = result {
        eprintln!("tinyybox could not start: {error}");
        std::process::exit(1);
    }
}
