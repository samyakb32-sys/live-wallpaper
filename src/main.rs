// No console window behind the app in release builds.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
// Desktop/playback helpers are only wired up in the Windows build; the preview build skips them.
#![cfg_attr(not(windows), allow(dead_code))]

mod config;
mod fit;
mod geometry;
mod icon;
mod log;
mod player;
mod splash;
mod still;
mod theme;
mod thumbs;
mod ui;

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod desktop;
#[cfg(windows)]
mod engine;
#[cfg(not(windows))]
mod preview;

#[cfg(windows)]
fn main() -> eframe::Result<()> {
    app::run()
}

/// Live wallpapers need Windows. Elsewhere the binary only offers a design preview.
#[cfg(not(windows))]
fn main() -> eframe::Result<()> {
    if std::env::args().nth(1).as_deref() == Some("--preview") {
        return preview::run();
    }
    eprintln!("Live Wallpaper runs on Windows 10/11. Use --preview to see the interface.");
    std::process::exit(1);
}
