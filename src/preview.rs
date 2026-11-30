//! Design preview for non-Windows machines: the real UI with a pretend backend.
//! Used to check the design and take screenshots; it never touches the desktop.
//!
//! `live-wallpaper --preview [--page library|settings|about] [--screenshot out.png] [files…]`

use std::path::{Path, PathBuf};

use eframe::egui;

use crate::config::Config;
use crate::fit::FitMode;
use crate::ui::{self, Backend, Page, PlayState, TITLE};

#[derive(Default)]
struct FakeBackend {
    state: Option<PlayState>,
}

impl Backend for FakeBackend {
    fn apply(&mut self, path: &Path, _fit: FitMode) -> Result<(), String> {
        if path.is_file() {
            self.state = Some(PlayState { running: true, paused: false });
            Ok(())
        } else {
            Err(format!("File not found: {}", path.display()))
        }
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
        self.state.unwrap_or(PlayState { running: false, paused: false })
    }
    fn pick_files(&mut self) -> Vec<PathBuf> {
        Vec::new()
    }
    fn set_autostart(&mut self, _on: bool) -> Result<(), String> {
        Ok(())
    }
    fn hide_to_tray(&mut self) -> bool {
        false
    }
    fn show_window(&mut self) {}
    fn reveal(&mut self, _path: &Path) {}
}

struct PreviewApp {
    app: ui::App<FakeBackend>,
    screenshot: Option<PathBuf>,
    frames: u32,
}

impl eframe::App for PreviewApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.app.ui(ctx);
        let Some(out) = self.screenshot.clone() else {
            return;
        };
        self.frames += 1;
        ctx.request_repaint();
        if self.frames == 90 {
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
            f => files.push(PathBuf::from(f)),
        }
    }

    let mut config = Config::default();
    for f in files.iter().rev() {
        config.add_to_library(f.clone());
    }
    if let Some(first) = files.first() {
        config.path = Some(first.clone());
        config.active = true;
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(TITLE)
            .with_inner_size([980.0, 640.0])
            .with_resizable(false)
            .with_decorations(false),
        ..Default::default()
    };
    eframe::run_native(
        TITLE,
        options,
        Box::new(move |cc| {
            let mut app = ui::App::new(&cc.egui_ctx, config, FakeBackend::default(), false);
            app.page = page;
            Ok(Box::new(PreviewApp { app, screenshot, frames: 0 }))
        }),
    )
}
