//! Owns the running wallpaper: one window + one mpv per monitor.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use crate::desktop;
use crate::fit::FitMode;
use crate::player::Player;

struct Host {
    hwnd: isize,
    player: Player,
}

pub struct Engine {
    hosts: Vec<Host>,
    current: Option<(PathBuf, FitMode)>,
    paused: bool,
}

pub static ENGINE: Mutex<Engine> = Mutex::new(Engine::new());

impl Engine {
    const fn new() -> Self {
        Engine { hosts: Vec::new(), current: None, paused: false }
    }

    pub fn is_running(&self) -> bool {
        !self.hosts.is_empty()
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    pub fn apply(&mut self, path: &Path, fit: FitMode) -> Result<(), String> {
        if !path.is_file() {
            return Err(format!("File not found: {}", path.display()));
        }
        self.teardown();
        desktop::init()?;
        let parent = desktop::find_parent().ok_or("Could not find the desktop window. Is Explorer running?")?;
        let origin = desktop::window_origin(parent.hwnd);

        for (i, monitor) in desktop::monitors().into_iter().enumerate() {
            let hwnd = desktop::create_host(&parent, monitor.relative_to(origin))?;
            match Player::spawn(path, fit, desktop::from_hwnd(hwnd), i) {
                Ok(player) => self.hosts.push(Host { hwnd: desktop::from_hwnd(hwnd), player }),
                Err(e) => {
                    desktop::destroy(hwnd);
                    self.teardown();
                    return Err(e);
                }
            }
        }

        // Catch files mpv can't open instead of silently showing a black screen.
        std::thread::sleep(Duration::from_millis(400));
        if self.hosts.iter_mut().any(|h| h.player.exited().is_some()) {
            self.teardown();
            desktop::restore_static_wallpaper();
            return Err("This file could not be played. The format may be unsupported or the file may be damaged.".into());
        }

        self.current = Some((path.to_owned(), fit));
        self.paused = false;
        Ok(())
    }

    pub fn stop(&mut self) {
        self.teardown();
        self.current = None;
        self.paused = false;
        desktop::restore_static_wallpaper();
    }

    pub fn set_paused(&mut self, paused: bool) {
        for h in &self.hosts {
            h.player.set_paused(paused);
        }
        self.paused = paused && self.is_running();
    }

    pub fn toggle_pause(&mut self) {
        self.set_paused(!self.paused);
    }

    fn teardown(&mut self) {
        for h in self.hosts.drain(..) {
            h.player.kill();
            desktop::destroy(desktop::to_hwnd(h.hwnd));
        }
    }
}

/// Rebuild after a resolution/monitor change or an Explorer restart so the
/// wallpaper keeps fitting every screen.
pub fn reapply() {
    let Ok(mut engine) = ENGINE.try_lock() else {
        return;
    };
    if let Some((path, fit)) = engine.current.clone() {
        let paused = engine.paused;
        if engine.apply(&path, fit).is_ok() && paused {
            engine.set_paused(true);
        }
    }
}
