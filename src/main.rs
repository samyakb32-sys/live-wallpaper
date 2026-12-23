// No console window behind the app in release builds.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
// On other systems only the platform-independent modules are built (for unit tests).
#![cfg_attr(not(windows), allow(dead_code))]

mod config;
mod fit;
mod geometry;
mod icon;
mod log;
mod player;
mod still;

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod desktop;
#[cfg(windows)]
mod engine;
#[cfg(windows)]
mod native;
#[cfg(windows)]
mod splash;
#[cfg(windows)]
mod theme;
#[cfg(windows)]
mod thumbs;
#[cfg(windows)]
mod ui;

#[cfg(windows)]
fn main() {
    app::run()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Live Wallpaper runs on Windows 10/11.");
    std::process::exit(1);
}
