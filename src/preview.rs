//! Design preview for non-Windows machines: the real UI with a pretend backend.
//! Used to check the design and take screenshots; it never touches the desktop.
//!
//! `live-wallpaper --preview [--page library|settings|about] [--splash] [--at SECONDS]
//!  [--backdrop desktop.png] [--screenshot out.png] [files…]`
//!
//! `--backdrop` paints an image behind everything to stand in for the real desktop
//! (a virtual X display has no compositor, so true transparency shows as black).

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

use eframe::egui;

use crate::config::Config;
use crate::fit::FitMode;
use crate::ui::{self, Backend, Page, PlayState};

#[derive(Default)]
struct FakeBackend {
    state: Option<PlayState>,
}

impl Backend for FakeBackend {
    fn apply(&mut self, path: &Path, _fit: FitMode, _sound: bool) -> Receiver<Result<(), String>> {
        let (tx, rx) = channel();
        let result = if path.is_file() {
            self.state = Some(PlayState { running: true, paused: false, busy: false });
            Ok(())
        } else {
            Err(format!("File not found: {}", path.display()))
        };
        let _ = tx.send(result);
        rx
    }
    fn stop(&mut self) {
        self.state = None;
    }
    fn set_paused(&mut self, paused: bool) {
        if let Some(s) = &mut self.state {
            s.paused = paused;
        }
    }
    fn state(&self) -> PlayState {
        self.state.unwrap_or(PlayState { running: false, paused: false, busy: false })
    }
    fn pick_files(&mut self) -> Vec<PathBuf> {
        Vec::new()
    }
    fn pick_folder(&mut self) -> Option<PathBuf> {
        None
    }
    fn set_autostart(&mut self, _on: bool) -> Result<(), String> {
        Ok(())
    }
    fn hide_to_tray(&mut self) -> bool {
        false
    }
    fn reveal(&mut self, _path: &Path) {}
}

struct PreviewApp {
    app: ui::App<FakeBackend>,
    screenshot: Option<PathBuf>,
    shoot_at: Option<f64>,
    backdrop: Option<egui::TextureHandle>,
    frames: u32,
    requested: bool,
}

impl eframe::App for PreviewApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        self.app.clear_color()
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(tex) = &self.backdrop {
            let screen = ctx.screen_rect();
            // Cover the window like a desktop wallpaper would, anchored to the centre.
            let size = tex.size_vec2();
            let scale = (screen.width() / size.x).max(screen.height() / size.y);
            let rect = egui::Rect::from_center_size(screen.center(), size * scale);
            ctx.layer_painter(egui::LayerId::background()).image(
                tex.id(),
                rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        }
        self.app.ui(ctx);
        let Some(out) = self.screenshot.clone() else {
            return;
        };
        self.frames += 1;
        ctx.request_repaint();
        let due = match self.shoot_at {
            Some(at) => ctx.input(|i| i.time) >= at,
            None => self.frames >= 90,
        };
        if due && !self.requested {
            self.requested = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot);
        }
        let shot = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(img) = shot {
            let [w, h] = img.size;
            let bytes: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
            if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, bytes) {
                let _ = buf.save(&out);
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

pub fn run() -> eframe::Result<()> {
    let mut page = Page::Library;
    let mut screenshot = None;
    let mut shoot_at = None;
    let mut splash = false;
    let mut sound = false;
    let mut backdrop: Option<PathBuf> = None;
    let mut files = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--preview" => {}
            "--page" => {
                page = match args.next().as_deref() {
                    Some("settings") => Page::Settings,
                    Some("about") => Page::About,
                    _ => Page::Library,
                }
            }
            "--screenshot" => screenshot = args.next().map(PathBuf::from),
            "--splash" => splash = true,
            "--at" => shoot_at = args.next().and_then(|v| v.parse().ok()),
            "--backdrop" => backdrop = args.next().map(PathBuf::from),
            "--sound" => sound = true,
            // A folder argument stands in for "Add folder".
            f if Path::new(f).is_dir() => files.extend(crate::player::find_wallpapers(Path::new(f))),
            f => files.push(PathBuf::from(f)),
        }
    }

    let mut config = Config { sound, ..Config::default() };
    for f in files.iter().rev() {
        config.add_to_library(f.clone());
    }
    if let Some(first) = files.first() {
        config.path = Some(first.clone());
        config.active = true;
    }

    let options = eframe::NativeOptions {
        viewport: ui::initial_viewport(splash),
        centered: true,
        ..Default::default()
    };
    eframe::run_native(
        ui::TITLE,
        options,
        Box::new(move |cc| {
            let mut app = ui::App::new(&cc.egui_ctx, config, FakeBackend::default(), false, splash);
            app.page = page;
            let backdrop = backdrop.and_then(|p| image::open(p).ok()).map(|img| {
                let rgba = img.to_rgba8();
                let size = [rgba.width() as usize, rgba.height() as usize];
                cc.egui_ctx.load_texture(
                    "backdrop",
                    egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()),
                    egui::TextureOptions::LINEAR,
                )
            });
            Ok(Box::new(PreviewApp { app, screenshot, shoot_at, backdrop, frames: 0, requested: false }))
        }),
    )
}
