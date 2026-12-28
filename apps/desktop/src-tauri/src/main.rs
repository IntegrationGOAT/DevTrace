#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use tauri::Manager;

mod ipc_client;
mod lib;

use lib::DaemonState;

fn main() {
    tauri::Builder::default()
        .manage(DaemonState::default())
        .invoke_handler(tauri::generate_handler![
            lib::daemon_status,
            lib::incidents_list,
            lib::incidents_get,
            lib::events_search,
            lib::diagnosis_start,
            lib::settings_get,
            lib::settings_update,
        ])
        .setup(|app| {
            let _window = app.get_webview_window("main").unwrap();
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}