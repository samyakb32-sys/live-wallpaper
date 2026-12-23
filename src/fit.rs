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

    /// Which part of a video to show and where, for a video with display size
    /// `video` on a screen of `screen` pixels.
    pub fn layout(self, video: (u32, u32), screen: (u32, u32)) -> Layout {
        let (vw, vh) = (video.0.max(1) as f64, video.1.max(1) as f64);
        let (sw, sh) = (screen.0.max(1) as f64, screen.1.max(1) as f64);
        let whole = Layout { src: [0.0, 0.0, 1.0, 1.0], dst: [0, 0, screen.0 as i32, screen.1 as i32] };
        match self {
            FitMode::Stretch => whole,
            FitMode::Fill => {
                // The part of the video (0..1) that has the screen's shape.
                let scale = (sw / vw).max(sh / vh);
                let (w, h) = (sw / (vw * scale), sh / (vh * scale));
                let (x, y) = ((1.0 - w) / 2.0, (1.0 - h) / 2.0);
                Layout { src: [x as f32, y as f32, (x + w) as f32, (y + h) as f32], ..whole }
            }
            FitMode::Fit => {
                let scale = (sw / vw).min(sh / vh);
                let (w, h) = ((vw * scale).round() as i32, (vh * scale).round() as i32);
                let (x, y) = ((screen.0 as i32 - w) / 2, (screen.1 as i32 - h) / 2);
                Layout { dst: [x, y, x + w, y + h], ..whole }
            }
        }
    }
}

/// `src`: left, top, right, bottom of the visible part of the video, 0 to 1.
/// `dst`: the same in screen pixels; anything outside it stays black.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    pub src: [f32; 4],
    pub dst: [i32; 4],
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
    fn fill_crops_the_long_side_evenly() {
        // 4:3 video on 16:9: full width, a quarter of the height cut away.
        let l = FitMode::Fill.layout((640, 480), (1920, 1080));
        assert_eq!(l.dst, [0, 0, 1920, 1080]);
        assert_eq!(l.src, [0.0, 0.125, 1.0, 0.875]);
    }

    #[test]
    fn fit_centres_with_bars() {
        let l = FitMode::Fit.layout((640, 480), (1920, 1080));
        assert_eq!(l.dst, [240, 0, 1680, 1080]);
        assert_eq!(l.src, [0.0, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn matching_shapes_need_no_crop_or_bars() {
        for m in FitMode::ALL {
            let l = m.layout((3840, 2160), (1920, 1080));
            assert_eq!((l.src, l.dst), ([0.0, 0.0, 1.0, 1.0], [0, 0, 1920, 1080]), "{m:?}");
        }
    }

    #[test]
    fn default_is_fill() {
        assert_eq!(FitMode::default(), FitMode::Fill);
    }
}
