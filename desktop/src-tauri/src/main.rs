// No console window behind the app on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg_attr(not(windows), tauri_runtime_cef::cef_entry_point)]
fn main() {
    mash_desktop::run();
}
