//! How the video/image is scaled to fill a monitor.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum FitMode {
    /// Cover the whole screen, cropping the edges that don't fit. No black bars.
    #[default]
    Fill,
    /// Show the whole video; black bars where the aspect ratio differs.
    Fit,
    /// Stretch to the exact screen size (may distort).
    Stretch,
}

impl FitMode {
    pub const ALL: [FitMode; 3] = [FitMode::Fill, FitMode::Fit, FitMode::Stretch];

    pub fn label(self) -> &'static str {
        match self {
            FitMode::Fill => "Fill",
            FitMode::Fit => "Fit",
            FitMode::Stretch => "Stretch",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            FitMode::Fill => "Covers the whole screen and crops the edges. No black bars.",
            FitMode::Fit => "Shows the whole wallpaper. May add black bars.",
            FitMode::Stretch => "Stretches to the exact screen size. May distort.",
        }
    }

    /// mpv options that implement this scaling mode.
    pub fn mpv_args(self) -> &'static [&'static str] {
        match self {
            FitMode::Fill => &["--keepaspect=yes", "--panscan=1.0"],
            FitMode::Fit => &["--keepaspect=yes", "--panscan=0"],
            FitMode::Stretch => &["--keepaspect=no"],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_crops_with_full_panscan() {
        assert_eq!(FitMode::Fill.mpv_args(), &["--keepaspect=yes", "--panscan=1.0"]);
    }

    #[test]
    fn stretch_ignores_aspect() {
        assert_eq!(FitMode::Stretch.mpv_args(), &["--keepaspect=no"]);
    }

    #[test]
    fn default_is_fill() {
        assert_eq!(FitMode::default(), FitMode::Fill);
    }
}
