//! Settings saved to `%APPDATA%\live-wallpaper\config.json`.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::fit::FitMode;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// The current (or last) wallpaper.
    pub path: Option<PathBuf>,
    /// Every wallpaper the user has added, shown as cards in the Library.
    pub library: Vec<PathBuf>,
    pub fit: FitMode,
    /// Play the video's audio (off by default: wallpapers are silent).
    pub sound: bool,
    /// Whether the live wallpaper was running when the app last changed state.
    pub active: bool,
    pub autostart: bool,
    /// Turn off the startup animation.
    pub skip_splash: bool,
    /// Use the alternative way of attaching to the desktop (for PCs where the
    /// standard one shows a black or missing wallpaper).
    pub compat_mode: bool,
    /// Play every video with mpv instead of the built-in player.
    pub use_mpv: bool,
}

/// Everything that decides how a wallpaper is played.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayOptions {
    pub fit: FitMode,
    pub sound: bool,
    pub compat_mode: bool,
    pub use_mpv: bool,
}

impl Config {
    pub fn play_options(&self) -> PlayOptions {
        PlayOptions { fit: self.fit, sound: self.sound, compat_mode: self.compat_mode, use_mpv: self.use_mpv }
    }
}

pub fn config_file() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("live-wallpaper").join("config.json"))
}

impl Config {
    pub fn load() -> Self {
        config_file()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|s| Self::from_json(&s))
            .unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let Some(path) = config_file() else {
            return Ok(());
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, self.to_json())
    }

    pub fn from_json(s: &str) -> Self {
        let mut c: Self = serde_json::from_str(s).unwrap_or_default();
        // Older configs had no library: keep their wallpaper in it.
        if let Some(p) = c.path.clone() {
            c.add_to_library(p);
        }
        c
    }

    /// Add to the front of the library (most recent first), without duplicates.
    pub fn add_to_library(&mut self, path: PathBuf) {
        if !self.library.contains(&path) {
            self.library.insert(0, path);
        }
    }

    pub fn remove_from_library(&mut self, path: &std::path::Path) {
        self.library.retain(|p| p != path);
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }
}

/// Add or remove the `HKCU\...\Run` entry that starts the app (in the tray) at login.
#[cfg(windows)]
pub fn set_autostart(enable: bool) -> std::io::Result<()> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const VALUE: &str = "LiveWallpaper";

    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(RUN_KEY)?;
    if enable {
        let exe = std::env::current_exe()?;
        key.set_value(VALUE, &format!("\"{}\" --background", exe.display()))
    } else {
        match key.delete_value(VALUE) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let c = Config {
            path: Some(PathBuf::from(r"C:\Videos\rain.mp4")),
            library: vec![PathBuf::from(r"C:\Videos\rain.mp4")],
            fit: FitMode::Fit,
            sound: true,
            active: true,
            autostart: true,
            skip_splash: true,
            compat_mode: true,
            use_mpv: true,
        };
        assert_eq!(Config::from_json(&c.to_json()), c);
    }

    #[test]
    fn missing_fields_use_defaults() {
        let c = Config::from_json(r#"{"path":"a.mp4"}"#);
        assert_eq!(c.fit, FitMode::Fill);
        assert!(!c.active);
    }

    #[test]
    fn old_config_moves_path_into_library() {
        let c = Config::from_json(r#"{"path":"a.mp4"}"#);
        assert_eq!(c.library, vec![PathBuf::from("a.mp4")]);
    }

    #[test]
    fn library_has_no_duplicates_and_newest_first() {
        let mut c = Config::default();
        c.add_to_library("a.mp4".into());
        c.add_to_library("b.png".into());
        c.add_to_library("a.mp4".into());
        assert_eq!(c.library, vec![PathBuf::from("b.png"), PathBuf::from("a.mp4")]);
        c.remove_from_library(std::path::Path::new("b.png"));
        assert_eq!(c.library, vec![PathBuf::from("a.mp4")]);
    }

    #[test]
    fn garbage_gives_default() {
        assert_eq!(Config::from_json("not json"), Config::default());
    }
}
