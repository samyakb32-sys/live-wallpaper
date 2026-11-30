// No console window behind the app in release builds.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
// The pure modules are only used by the Windows build; on other OSes they exist for tests.
#![cfg_attr(not(windows), allow(dead_code))]

mod config;
mod fit;
mod geometry;
mod icon;
mod player;

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod desktop;
#[cfg(windows)]
mod engine;

#[cfg(windows)]
fn main() -> eframe::Result<()> {
    app::run()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Live Wallpaper sirf Windows 10/11 par chalta hai.");
    std::process::exit(1);
}
