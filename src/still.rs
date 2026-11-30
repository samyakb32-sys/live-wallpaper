//! Still-image wallpapers without a video player: the picture is scaled to each
//! monitor once (Fill / Fit / Stretch) and the wallpaper window just paints that
//! bitmap. No mpv process, no per-frame work, only one bitmap per screen in memory.

use std::path::Path;

use image::imageops::FilterType;
use image::{DynamicImage, Rgba, RgbaImage};

use crate::fit::FitMode;

/// Formats we decode ourselves; anything else (TIFF, AVIF…) still goes through mpv.
const OWN_FORMATS: &[&str] = &["png", "jpg", "jpeg", "jfif", "bmp", "webp"];

pub fn can_render(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| OWN_FORMATS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

pub fn load(path: &Path) -> Result<DynamicImage, String> {
    image::open(path).map_err(|e| format!("Could not open the image: {e}"))
}

/// Scale `img` to exactly `w` x `h` pixels the way the fit mode says.
pub fn fit_image(img: &DynamicImage, w: u32, h: u32, fit: FitMode) -> RgbaImage {
    let (w, h) = (w.max(1), h.max(1));
    match fit {
        FitMode::Fill => img.resize_to_fill(w, h, FilterType::Lanczos3).to_rgba8(),
        FitMode::Stretch => img.resize_exact(w, h, FilterType::Lanczos3).to_rgba8(),
        FitMode::Fit => {
            let inner = img.resize(w, h, FilterType::Lanczos3).to_rgba8();
            let mut canvas = RgbaImage::from_pixel(w, h, Rgba([0, 0, 0, 255]));
            let x = (w - inner.width()) / 2;
            let y = (h - inner.height()) / 2;
            image::imageops::overlay(&mut canvas, &inner, x.into(), y.into());
            canvas
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tall_red() -> DynamicImage {
        DynamicImage::ImageRgba8(RgbaImage::from_pixel(100, 400, Rgba([255, 0, 0, 255])))
    }

    #[test]
    fn every_mode_produces_the_screen_size() {
        for fit in FitMode::ALL {
            let out = fit_image(&tall_red(), 192, 108, fit);
            assert_eq!(out.dimensions(), (192, 108), "{fit:?}");
        }
    }

    #[test]
    fn fill_has_no_black_bars() {
        let out = fit_image(&tall_red(), 192, 108, FitMode::Fill);
        assert_eq!(out.get_pixel(0, 54)[0], 255, "left edge is image, not a bar");
    }

    #[test]
    fn fit_adds_black_bars_for_a_tall_image() {
        let out = fit_image(&tall_red(), 192, 108, FitMode::Fit);
        assert_eq!(out.get_pixel(0, 54), &Rgba([0, 0, 0, 255]), "left bar");
        assert_eq!(out.get_pixel(96, 54)[0], 255, "image in the middle");
    }

    #[test]
    fn knows_which_files_it_can_draw() {
        assert!(can_render(Path::new("a.JPG")));
        assert!(can_render(Path::new("a.webp")));
        assert!(!can_render(Path::new("a.mp4")));
        assert!(!can_render(Path::new("a.tiff")));
        assert!(!can_render(Path::new("a.gif")), "animated, so mpv plays it");
    }
}
