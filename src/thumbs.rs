//! Library card thumbnails. A background thread makes them (decoding images
//! directly, grabbing a frame from videos with mpv) and caches them on disk.

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use image::imageops::FilterType;
use image::DynamicImage;

use crate::player;

pub const THUMB_W: u32 = 384;
pub const THUMB_H: u32 = 216;

enum Thumb {
    Loading,
    Ready(TextureHandle),
    Missing,
}

pub struct Thumbs {
    requests: Sender<PathBuf>,
    results: Receiver<(PathBuf, Option<ColorImage>)>,
    cache: HashMap<PathBuf, Thumb>,
}

impl Thumbs {
    pub fn new(ctx: egui::Context) -> Self {
        let (req_tx, req_rx) = channel::<PathBuf>();
        let (res_tx, res_rx) = channel();
        std::thread::spawn(move || {
            for path in req_rx {
                let img = load(&path);
                if res_tx.send((path, img)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Thumbs { requests: req_tx, results: res_rx, cache: HashMap::new() }
    }

    /// The thumbnail for `path`, or `None` while it is being made or if it can't be.
    pub fn get(&mut self, ctx: &egui::Context, path: &Path) -> Option<&TextureHandle> {
        while let Ok((p, img)) = self.results.try_recv() {
            let thumb = match img {
                Some(img) => Thumb::Ready(ctx.load_texture(p.to_string_lossy(), img, TextureOptions::LINEAR)),
                None => Thumb::Missing,
            };
            self.cache.insert(p, thumb);
        }
        if !self.cache.contains_key(path) {
            self.cache.insert(path.to_owned(), Thumb::Loading);
            let _ = self.requests.send(path.to_owned());
        }
        match self.cache.get(path) {
            Some(Thumb::Ready(t)) => Some(t),
            _ => None,
        }
    }

    pub fn is_loading(&self, path: &Path) -> bool {
        matches!(self.cache.get(path), Some(Thumb::Loading))
    }
}

fn cache_dir() -> Option<PathBuf> {
    dirs::cache_dir().map(|d| d.join("live-wallpaper").join("thumbs"))
}

/// Cache key changes whenever the file is replaced or edited.
fn cache_key(path: &Path) -> String {
    let mut h = DefaultHasher::new();
    path.hash(&mut h);
    if let Ok(meta) = std::fs::metadata(path) {
        meta.len().hash(&mut h);
        if let Ok(modified) = meta.modified() {
            modified.hash(&mut h);
        }
    }
    format!("{:016x}.png", h.finish())
}

fn load(path: &Path) -> Option<ColorImage> {
    let cached = cache_dir().map(|d| d.join(cache_key(path)));
    if let Some(img) = cached.as_ref().and_then(|c| image::open(c).ok()) {
        return Some(to_color_image(&img));
    }
    let source = if player::is_image(path) { image::open(path).ok()? } else { video_frame(path)? };
    let thumb = DynamicImage::ImageRgba8(source.resize_to_fill(THUMB_W, THUMB_H, FilterType::Triangle).to_rgba8());
    if let Some(c) = cached {
        if let Some(dir) = c.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = thumb.save(c);
    }
    Some(to_color_image(&thumb))
}

fn to_color_image(img: &DynamicImage) -> ColorImage {
    let rgba = img.to_rgba8();
    ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw())
}

/// Grab one frame from a video with mpv (or ffmpeg, if that is what's installed).
fn video_frame(path: &Path) -> Option<DynamicImage> {
    let tmp = std::env::temp_dir().join(format!("live-wallpaper-thumb-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).ok()?;

    let mut cmd = if let Some(mpv) = player::find_mpv() {
        let mut c = Command::new(mpv);
        c.args(player::thumbnail_args(path, &tmp));
        c
    } else {
        let mut c = Command::new("ffmpeg");
        c.args(["-loglevel", "error", "-ss", "1", "-i"])
            .arg(path)
            .args(["-frames:v", "1"])
            .arg(tmp.join("frame.png"));
        c
    };
    player::no_window(&mut cmd).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());

    let frame = run_with_timeout(&mut cmd, Duration::from_secs(15))
        .then(|| first_png(&tmp))
        .flatten()
        .and_then(|p| image::open(p).ok());
    let _ = std::fs::remove_dir_all(&tmp);
    frame
}

fn first_png(dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .find(|p| p.extension().is_some_and(|e| e == "png"))
}

fn run_with_timeout(cmd: &mut Command, limit: Duration) -> bool {
    let Ok(mut child) = cmd.spawn() else {
        return false;
    };
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) if start.elapsed() < limit => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_a_16_by_9_thumbnail_from_an_image() {
        let dir = std::env::temp_dir().join(format!("lw-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("tall.png");
        image::RgbaImage::from_pixel(300, 900, image::Rgba([200, 30, 30, 255])).save(&src).unwrap();
        let img = load(&src).expect("thumbnail");
        assert_eq!(img.size, [THUMB_W as usize, THUMB_H as usize]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cache_key_differs_per_file() {
        assert_ne!(cache_key(Path::new("a.mp4")), cache_key(Path::new("b.mp4")));
    }
}
