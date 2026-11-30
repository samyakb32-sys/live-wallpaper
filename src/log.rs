//! A small diagnostics log at `%LOCALAPPDATA%\live-wallpaper\logs\live-wallpaper.log`
//! (mpv writes `mpv.log` next to it). It helps explain problems that only show up
//! on a particular Windows build or graphics driver.

use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_BYTES: u64 = 512 * 1024;

pub fn dir() -> Option<PathBuf> {
    dirs::data_local_dir().map(|d| d.join("live-wallpaper").join("logs"))
}

pub fn file() -> Option<PathBuf> {
    dir().map(|d| d.join("live-wallpaper.log"))
}

/// Start a fresh section; the file is cleared once it gets large.
pub fn start(header: &str) {
    if let Some(f) = file() {
        if std::fs::metadata(&f).map(|m| m.len() > MAX_BYTES).unwrap_or(false) {
            let _ = std::fs::remove_file(&f);
        }
    }
    log(&format!("===== {header} ====="));
}

pub fn log(msg: &str) {
    let Some(f) = file() else {
        return;
    };
    if let Some(d) = f.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    if let Ok(mut out) = std::fs::OpenOptions::new().create(true).append(true).open(f) {
        let _ = writeln!(out, "[{}] {msg}", clock(secs));
    }
}

/// UTC `HH:MM:SS` from a Unix timestamp (no date crate needed for a log).
fn clock(secs: u64) -> String {
    let s = secs % 86_400;
    format!("{:02}:{:02}:{:02}Z", s / 3600, (s % 3600) / 60, s % 60)
}

#[cfg(test)]
mod tests {
    #[test]
    fn clock_formats_utc_time() {
        assert_eq!(super::clock(0), "00:00:00Z");
        assert_eq!(super::clock(86_400 + 3_661), "01:01:01Z");
    }
}
