//! Settings saved to `%APPDATA%\live-wallpaper\config.json`.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::fit::FitMode;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// The last chosen video or image.
    pub path: Option<PathBuf>,
    pub fit: FitMode,
    /// Whether the live wallpaper was running when the app last changed state.
    pub active: bool,
    pub autostart: bool,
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
        serde_json::from_str(s).unwrap_or_default()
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
            fit: FitMode::Fit,
            active: true,
            autostart: true,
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
    fn garbage_gives_default() {
        assert_eq!(Config::from_json("not json"), Config::default());
    }
}
