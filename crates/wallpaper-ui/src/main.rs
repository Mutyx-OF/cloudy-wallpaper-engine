//! Binary entry point for Cloudy Wallpaper Engine.

// Hide the console window in release builds; logs still go to file.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    wallpaper_ui_lib::run();
}
