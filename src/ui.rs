//! The app window: custom title bar, sidebar, wallpaper library, now-playing bar,
//! settings and about pages. Platform work goes through [`Backend`].

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};

use eframe::egui::{
    self, pos2, text::LayoutJob, vec2, Align, Align2, Color32, FontId, Frame, Image, Layout,
    Margin, Rect, RichText, Rounding, ScrollArea, Sense, Stroke, TextFormat, TextureHandle,
    TextureOptions, ViewportCommand,
};

use crate::config::{Config, PlayOptions};
use crate::fit::FitMode;
use crate::icon;
use crate::player;
use crate::splash::{self, Splash};
use crate::theme::{self, ACCENT, ACCENT_2, BG, BORDER, DANGER, MUTED, SUCCESS, SURFACE, SURFACE_2, TEXT, WARNING};
use crate::thumbs::Thumbs;

pub const TITLE: &str = "Live Wallpaper";
pub const TAGLINE: &str = "Your desktop, alive.";
pub const MAIN_SIZE: [f32; 2] = [980.0, 640.0];

const TITLE_BAR_H: f32 = 44.0;
const SIDEBAR_W: f32 = 212.0;
const CARD_W: f32 = 210.0;
const CARD_GAP: f32 = 16.0;

#[derive(Clone, Copy)]
pub struct PlayState {
    pub running: bool,
    pub paused: bool,
    /// A wallpaper is being set up in the background.
    pub busy: bool,
}

/// Everything the UI needs from the operating system.
pub trait Backend {
    /// Start a wallpaper without blocking the UI; the outcome arrives on the receiver.
    fn apply(&mut self, path: &Path, opts: PlayOptions) -> Receiver<Result<(), String>>;
    fn stop(&mut self);
    fn set_paused(&mut self, paused: bool);
    fn state(&self) -> PlayState;
    fn pick_files(&mut self) -> Vec<PathBuf>;
    fn pick_folder(&mut self) -> Option<PathBuf>;
    fn set_autostart(&mut self, on: bool) -> Result<(), String>;
    /// Called when the window is closed. Return true if the app keeps running in the tray.
    fn hide_to_tray(&mut self) -> bool;
    /// A way to bring the window back from another thread.
    fn window_shower(&self) -> Box<dyn Fn() + Send> {
        Box::new(|| {})
    }
    fn reveal(&mut self, path: &Path);
    /// Open the folder that holds the diagnostics logs.
    fn open_logs(&mut self) {}
    /// The startup animation finished and the window became the main window.
    fn splash_done(&mut self) {}
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Library,
    Settings,
    About,
}

struct Toast {
    text: String,
    error: bool,
    since: f64,
}

pub struct App<B: Backend> {
    pub backend: B,
    config: Config,
    thumbs: Thumbs,
    logo: TextureHandle,
    pub page: Page,
    toast: Option<Toast>,
    mpv_found: bool,
    splash: Option<Splash>,
    pending: Option<Pending>,
}

/// A wallpaper the background thread is still setting up.
struct Pending {
    path: PathBuf,
    result: Receiver<Result<(), String>>,
    welcome: bool,
}

enum CardAction {
    None,
    Set,
    Reveal,
    Remove,
}

impl<B: Backend> App<B> {
    /// `with_splash`: the window starts small and transparent and plays the startup
    /// animation first (see [`splash_window`]).
    pub fn new(ctx: &egui::Context, config: Config, backend: B, start_hidden: bool, with_splash: bool) -> Self {
        theme::apply(ctx);
        let size = 96;
        let logo = ctx.load_texture(
            "logo",
            egui::ColorImage::from_rgba_unmultiplied([size, size], &icon::rgba(size as u32)),
            TextureOptions::LINEAR,
        );
        let mut app = App {
            backend,
            config,
            thumbs: Thumbs::new(ctx.clone()),
            logo,
            page: Page::Library,
            toast: None,
            mpv_found: player::find_mpv().is_some(),
            splash: with_splash.then(Splash::new),
            pending: None,
        };
        // With the splash, the saved wallpaper is restored when its progress bar gets there.
        if !with_splash {
            // When starting hidden in the tray, pop the window up if restoring fails.
            app.restore_saved(ctx, start_hidden);
        }
        app
    }

    /// Whether the app should open with the startup animation.
    pub fn wants_splash(config: &Config, start_hidden: bool) -> bool {
        !start_hidden && !config.skip_splash
    }

    /// Transparent while the splash floats over the desktop, solid afterwards.
    pub fn clear_color(&self) -> [f32; 4] {
        if self.splash.is_some() {
            [0.0, 0.0, 0.0, 0.0]
        } else {
            egui::Rgba::from(BG).to_array()
        }
    }

    fn restore_saved(&mut self, ctx: &egui::Context, show_on_error: bool) {
        if !self.config.active {
            return;
        }
        if let Some(path) = self.config.path.clone() {
            self.start(ctx, path, true, show_on_error);
        }
    }

    /// Grow from the splash card into the main window, keeping the same centre.
    fn enter_main(&mut self, ctx: &egui::Context) {
        let center = ctx.input(|i| i.viewport().outer_rect).map(|r| r.center());
        let size = vec2(MAIN_SIZE[0], MAIN_SIZE[1]);
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
        if let Some(c) = center {
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(c - size / 2.0));
        }
        self.backend.splash_done();
        // Restart the toast timer so the welcome message is seen in the main window.
        let now = ctx.input(|i| i.time);
        if let Some(t) = &mut self.toast {
            t.since = now;
        }
    }

    fn notify(&mut self, ctx: &egui::Context, text: impl Into<String>, error: bool) {
        self.toast = Some(Toast { text: text.into(), error, since: ctx.input(|i| i.time) });
    }

    fn save(&mut self, ctx: &egui::Context) {
        if let Err(e) = self.config.save() {
            self.notify(ctx, format!("Could not save settings: {e}"), true);
        }
    }

    fn set_wallpaper(&mut self, ctx: &egui::Context, path: PathBuf) {
        self.config.add_to_library(path.clone());
        self.config.path = Some(path.clone());
        self.save(ctx);
        self.start(ctx, path, false, false);
    }

    /// Hand the wallpaper to the background thread; [`Self::poll_pending`] reports back.
    fn start(&mut self, ctx: &egui::Context, path: PathBuf, welcome: bool, show_on_error: bool) {
        let engine_result = self.backend.apply(&path, self.config.play_options());
        // A small relay thread wakes the UI as soon as the result is in, even if the
        // window is hidden in the tray (hidden windows don't run UI frames).
        let (tx, result) = std::sync::mpsc::channel();
        let show = show_on_error.then(|| self.backend.window_shower());
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let outcome = engine_result
                .recv()
                .unwrap_or_else(|_| Err("The wallpaper engine stopped unexpectedly.".into()));
            let failed = outcome.is_err();
            let _ = tx.send(outcome);
            if failed {
                if let Some(show) = show {
                    show();
                }
            }
            ctx.request_repaint();
        });
        self.pending = Some(Pending { path, result, welcome });
    }

    fn poll_pending(&mut self, ctx: &egui::Context) {
        let Some(p) = &self.pending else {
            return;
        };
        let outcome = match p.result.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                return;
            }
            Err(TryRecvError::Disconnected) => Err("The wallpaper engine stopped unexpectedly.".into()),
        };
        let p = self.pending.take().unwrap();
        // Ignore results for a wallpaper the user has already switched away from.
        if self.config.path.as_ref() != Some(&p.path) {
            return;
        }
        match outcome {
            Ok(()) => {
                self.config.active = true;
                let name = file_name(&p.path);
                let msg = if p.welcome {
                    format!("Welcome back. {name} is playing behind your icons.")
                } else if self.config.sound && !player::is_image(&p.path) {
                    format!("Wallpaper set with sound: {name}")
                } else {
                    format!("Wallpaper set: {name}")
                };
                self.notify(ctx, msg, false);
            }
            Err(e) => {
                self.config.active = false;
                self.notify(ctx, e, true);
            }
        }
        self.save(ctx);
    }

    fn stop(&mut self, ctx: &egui::Context) {
        self.backend.stop();
        self.config.active = false;
        self.notify(ctx, "Live wallpaper stopped. Your normal wallpaper is back.", false);
        self.save(ctx);
    }

    fn set_fit(&mut self, ctx: &egui::Context, fit: FitMode) {
        self.config.fit = fit;
        match (self.backend.state().running, self.config.path.clone()) {
            (true, Some(path)) => self.set_wallpaper(ctx, path),
            _ => self.save(ctx),
        }
    }

    /// Switch between the standard and the compatibility way of attaching to the desktop.
    fn set_compat(&mut self, ctx: &egui::Context, on: bool) {
        self.config.compat_mode = on;
        match (self.backend.state().running, self.config.path.clone()) {
            (true, Some(path)) => self.set_wallpaper(ctx, path),
            _ => self.save(ctx),
        }
    }

    /// Turn the wallpaper's audio on or off, restarting it if it is playing.
    fn set_sound(&mut self, ctx: &egui::Context, on: bool) {
        self.config.sound = on;
        match (self.backend.state().running, self.config.path.clone()) {
            // The "Wallpaper set" message that follows mentions the sound.
            (true, Some(path)) => self.set_wallpaper(ctx, path),
            _ => {
                self.save(ctx);
                let msg = if on { "Sound on. Wallpapers will play their audio." } else { "Sound off. Wallpapers will be silent." };
                self.notify(ctx, msg, false);
            }
        }
    }

    fn add_files(&mut self, ctx: &egui::Context) {
        let files = self.backend.pick_files();
        // Picking a single file usually means "use this one now".
        if let [only] = files.as_slice() {
            self.set_wallpaper(ctx, only.clone());
        } else {
            self.add_paths(ctx, files);
        }
    }

    fn add_folder(&mut self, ctx: &egui::Context) {
        if let Some(dir) = self.backend.pick_folder() {
            self.add_paths(ctx, vec![dir]);
        }
    }

    /// Add files and whole folders (searched recursively) to the library.
    fn add_paths(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let mut files = Vec::new();
        let mut folders = Vec::new();
        for p in paths {
            if p.is_dir() {
                files.extend(player::find_wallpapers(&p));
                folders.push(p);
            } else if player::is_wallpaper_file(&p) {
                files.push(p);
            }
        }
        let before = self.config.library.len();
        // Insert in reverse so the library shows them in name order, newest batch first.
        for f in files.iter().rev() {
            self.config.add_to_library(f.clone());
        }
        let added = self.config.library.len() - before;
        let from = match folders.as_slice() {
            [one] => format!(" from \"{}\"", file_name(one)),
            [] => String::new(),
            _ => format!(" from {} folders", folders.len()),
        };
        let (msg, error) = match (files.len(), added) {
            (0, _) => (format!("No videos or images found{from}."), true),
            (_, 0) => (format!("Everything{from} is already in your library."), false),
            (_, 1) => (format!("Added 1 wallpaper{from}."), false),
            (_, n) => (format!("Added {n} wallpapers{from}."), false),
        };
        self.notify(ctx, msg, error);
        self.save(ctx);
    }

    /// Files or folders dragged onto the window.
    fn handle_drops(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if !dropped.is_empty() {
            self.page = Page::Library;
            self.add_paths(ctx, dropped);
        }
        if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("drop")));
            let rect = ctx.screen_rect().shrink(10.0);
            painter.rect(rect, 18.0, theme::with_alpha(BG, 225), Stroke::new(2.0_f32, ACCENT));
            painter.text(rect.center() - vec2(0.0, 12.0), Align2::CENTER_CENTER, "Drop to add to your library", FontId::proportional(22.0), TEXT);
            painter.text(rect.center() + vec2(0.0, 18.0), Align2::CENTER_CENTER, "Videos, images, or whole folders", FontId::proportional(14.0), MUTED);
        }
    }

    fn close(&mut self, ctx: &egui::Context) {
        if self.backend.hide_to_tray() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        } else {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    // ----- frame -----------------------------------------------------------------

    pub fn ui(&mut self, ctx: &egui::Context) {
        if let Some(splash) = &mut self.splash {
            match splash.show(ctx, &self.logo) {
                splash::Event::Running => self.poll_pending(ctx),
                splash::Event::Attach => self.restore_saved(ctx, false),
                splash::Event::Finished => {
                    self.splash = None;
                    self.enter_main(ctx);
                }
            }
            return;
        }
        if ctx.input(|i| i.viewport().close_requested()) && self.backend.hide_to_tray() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
        self.handle_drops(ctx);
        self.poll_pending(ctx);
        let state = self.backend.state();
        // The tray menu can stop the wallpaper behind our back; keep settings in sync.
        if self.pending.is_none() && !state.busy {
            self.config.active = state.running;
        }

        self.background(ctx);
        self.title_bar(ctx);
        self.sidebar(ctx, state);
        self.now_playing(ctx, state);
        egui::CentralPanel::default()
            .frame(Frame::none().inner_margin(Margin { left: 28.0, right: 20.0, top: 20.0, bottom: 8.0 }))
            .show(ctx, |ui| match self.page {
                Page::Library => self.library(ui, state),
                Page::Settings => self.settings(ui),
                Page::About => self.about(ui),
            });
        self.toast(ctx);
    }

    fn background(&self, ctx: &egui::Context) {
        let painter = ctx.layer_painter(egui::LayerId::background());
        let screen = ctx.screen_rect();
        painter.rect_filled(screen, Rounding::ZERO, BG);
        theme::glow(&painter, pos2(screen.left() + 120.0, screen.top() + 20.0), 520.0, theme::with_alpha(ACCENT, 70));
        theme::glow(&painter, pos2(screen.right() - 60.0, screen.bottom() - 40.0), 480.0, theme::with_alpha(ACCENT_2, 60));
        // Thin accent line along the top edge.
        theme::gradient_rect(
            &painter,
            Rect::from_min_size(screen.min, vec2(screen.width(), 2.0)),
            ACCENT,
            ACCENT_2,
        );
        painter.rect_stroke(screen.shrink(0.5), Rounding::ZERO, Stroke::new(1.0_f32, BORDER));
    }

    fn title_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("title_bar")
            .exact_height(TITLE_BAR_H)
            .frame(Frame::none().inner_margin(Margin::symmetric(14.0, 0.0)))
            .show_separator_line(false)
            .show(ctx, |ui| {
                let bar = ui.max_rect();
                let drag = ui.interact(bar, ui.id().with("drag"), Sense::click_and_drag());
                if drag.drag_started() {
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }
                ui.horizontal_centered(|ui| {
                    ui.add(Image::new(&self.logo).fit_to_exact_size(vec2(20.0, 20.0)).rounding(5.0));
                    ui.label(RichText::new(TITLE).strong().size(14.0));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        if title_button(ui, TitleIcon::Close, DANGER).on_hover_text("Close to tray").clicked() {
                            self.close(ctx);
                        }
                        if title_button(ui, TitleIcon::Minimize, theme::SURFACE_3).on_hover_text("Minimize").clicked() {
                            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                        }
                    });
                });
            });
    }

    fn sidebar(&mut self, ctx: &egui::Context, state: PlayState) {
        egui::SidePanel::left("sidebar")
            .exact_width(SIDEBAR_W)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::none().inner_margin(Margin { left: 14.0, right: 6.0, top: 12.0, bottom: 16.0 }))
            .show(ctx, |ui| {
                for (page, icon, label) in [
                    (Page::Library, "🖼", "Library"),
                    (Page::Settings, "⚙", "Settings"),
                    (Page::About, "ℹ", "About"),
                ] {
                    if nav_item(ui, icon, label, self.page == page).clicked() {
                        self.page = page;
                    }
                }

                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    let (dot, text) = match (state.running, state.paused) {
                        (true, false) => (SUCCESS, "Running"),
                        (true, true) => (WARNING, "Paused"),
                        _ => (MUTED, "Stopped"),
                    };
                    Frame::none()
                        .fill(theme::with_alpha(SURFACE, 220))
                        .rounding(12.0)
                        .stroke(Stroke::new(1.0_f32, BORDER))
                        .inner_margin(Margin::symmetric(12.0, 10.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                                ui.painter().circle_filled(r.center(), 4.0, dot);
                                ui.label(RichText::new(text).color(TEXT).size(13.0));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(RichText::new(self.config.fit.label()).color(MUTED).size(12.0));
                                });
                            });
                        });
                });
            });
    }

    fn now_playing(&mut self, ctx: &egui::Context, state: PlayState) {
        egui::TopBottomPanel::bottom("now_playing")
            .exact_height(92.0)
            .show_separator_line(false)
            .frame(Frame::none().inner_margin(Margin { left: 20.0, right: 20.0, top: 4.0, bottom: 16.0 }))
            .show(ctx, |ui| {
                Frame::none()
                    .fill(theme::with_alpha(SURFACE, 235))
                    .rounding(16.0)
                    .stroke(Stroke::new(1.0_f32, BORDER))
                    .inner_margin(Margin::symmetric(12.0, 10.0))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_centered(|ui| {
                            let loading = self.pending.is_some() || state.busy;
                            let current = self.config.path.clone().filter(|_| state.running || loading);
                            let thumb_rect = ui.allocate_exact_size(vec2(96.0, 54.0), Sense::hover()).0;
                            match &current {
                                Some(p) => self.paint_thumb(ui, thumb_rect, p, 8.0),
                                None => {
                                    ui.painter().rect_filled(thumb_rect, 8.0, SURFACE_2);
                                    ui.painter().text(thumb_rect.center(), Align2::CENTER_CENTER, "⏹", FontId::proportional(18.0), MUTED);
                                }
                            }
                            ui.vertical(|ui| {
                                // Fixed width so the controls on the right never cover the name.
                                ui.set_width(160.0);
                                ui.add_space(4.0);
                                let label = match (state.running, state.paused) {
                                    _ if loading => "SETTING WALLPAPER…",
                                    (true, false) => "NOW PLAYING",
                                    (true, true) => "PAUSED",
                                    _ => "NOTHING PLAYING",
                                };
                                ui.label(RichText::new(label).color(MUTED).size(11.0).strong());
                                let name = current.as_deref().map(file_name).unwrap_or_else(|| "Pick a wallpaper from your library".into());
                                ui.add(egui::Label::new(RichText::new(name).color(TEXT).size(15.0).strong()).truncate());
                            });

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if loading {
                                    ui.add(egui::Spinner::new().size(22.0).color(ACCENT));
                                } else if state.running {
                                    if ui.add(theme::ghost_button("⏹  Stop")).on_hover_text("Restore your normal wallpaper").clicked() {
                                        self.stop(ctx);
                                    }
                                    // Still images never move, so there is nothing to pause.
                                    let is_video = self.config.path.as_deref().is_some_and(|p| !player::is_image(p));
                                    let (icon, tip) = if state.paused { ("▶  Resume", "Resume") } else { ("⏸  Pause", "Pause") };
                                    if is_video && ui.add(theme::primary_button(icon)).on_hover_text(tip).clicked() {
                                        self.backend.set_paused(!state.paused);
                                    }
                                } else if let Some(path) = self.config.path.clone() {
                                    if ui.add(theme::primary_button("▶  Play")).clicked() {
                                        self.set_wallpaper(ctx, path);
                                    }
                                }
                                ui.add_space(8.0);
                                let mut fit = self.config.fit;
                                if fit_selector(ui, &mut fit) {
                                    self.set_fit(ctx, fit);
                                }
                                if sound_button(ui, self.config.sound).clicked() {
                                    let on = !self.config.sound;
                                    self.set_sound(ctx, on);
                                }
                            });
                        });
                    });
            });
    }

    // ----- pages -----------------------------------------------------------------

    fn page_header(&mut self, ui: &mut egui::Ui, title: &str, subtitle: &str, add_button: bool) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(title).size(26.0).strong().color(TEXT));
                ui.label(RichText::new(subtitle).color(MUTED));
            });
            if add_button {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let ctx = ui.ctx().clone();
                    if ui.add(theme::primary_button("+  Add wallpaper")).clicked() {
                        self.add_files(&ctx);
                    }
                    if ui.add(theme::ghost_button("+  Add folder")).on_hover_text("Add every video and image in a folder").clicked() {
                        self.add_folder(&ctx);
                    }
                });
            }
        });
        ui.add_space(14.0);
    }

    fn library(&mut self, ui: &mut egui::Ui, state: PlayState) {
        let count = self.config.library.len();
        let subtitle = match count {
            0 => "Add a video or an image to get started.".to_string(),
            1 => "1 wallpaper  ·  Click to set it, right-click for more.".to_string(),
            n => format!("{n} wallpapers  ·  Click one to set it, right-click for more."),
        };
        self.page_header(ui, "Library", &subtitle, true);

        if count == 0 {
            self.empty_library(ui);
            return;
        }

        let columns = (((ui.available_width() + CARD_GAP) / (CARD_W + CARD_GAP)).floor() as usize).max(1);
        let mut action: Option<(PathBuf, CardAction)> = None;
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(4.0);
            let items = self.config.library.clone();
            for row in items.chunks(columns) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = CARD_GAP;
                    for path in row {
                        let active = state.running && self.config.path.as_ref() == Some(path);
                        match self.card(ui, path, active) {
                            CardAction::None => {}
                            a => action = Some((path.clone(), a)),
                        }
                    }
                });
                ui.add_space(CARD_GAP - 10.0);
            }
        });

        let ctx = ui.ctx().clone();
        match action {
            Some((path, CardAction::Set)) => self.set_wallpaper(&ctx, path),
            Some((path, CardAction::Reveal)) => self.backend.reveal(&path),
            Some((path, CardAction::Remove)) => {
                if state.running && self.config.path.as_ref() == Some(&path) {
                    self.stop(&ctx);
                }
                self.config.remove_from_library(&path);
                if self.config.path.as_ref() == Some(&path) {
                    self.config.path = None;
                }
                self.save(&ctx);
            }
            _ => {}
        }
    }

    fn card(&mut self, ui: &mut egui::Ui, path: &Path, active: bool) -> CardAction {
        let thumb_w = CARD_W - 12.0;
        let thumb_h = thumb_w * 9.0 / 16.0;
        let size = vec2(CARD_W, 6.0 + thumb_h + 46.0);
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
        let hover = ui.ctx().animate_bool(resp.id.with("hover"), resp.hovered());
        let rect = rect.translate(vec2(0.0, -3.0 * hover));
        let painter = ui.painter();

        let border = if active {
            Stroke::new(2.0_f32, ACCENT)
        } else {
            Stroke::new(1.0_f32, theme::mix(BORDER, theme::with_alpha(ACCENT, 200), hover))
        };
        if hover > 0.0 || active {
            let glow = theme::with_alpha(ACCENT, (40.0 * hover.max(active as u8 as f32)) as u8);
            painter.rect_filled(rect.expand(3.0), 16.0, glow);
        }
        painter.rect(rect, 14.0, theme::mix(SURFACE, SURFACE_2, hover * 0.5), border);

        let thumb_rect = Rect::from_min_size(rect.min + vec2(6.0, 6.0), vec2(thumb_w, thumb_h));
        self.paint_thumb(ui, thumb_rect, path, 10.0);
        let painter = ui.painter();

        if hover > 0.0 && !active {
            painter.rect_filled(thumb_rect, 10.0, Color32::from_black_alpha((110.0 * hover) as u8));
            painter.text(
                thumb_rect.center(),
                Align2::CENTER_CENTER,
                "▶  Set as wallpaper",
                FontId::proportional(14.0),
                theme::with_alpha(Color32::WHITE, (255.0 * hover) as u8),
            );
        }
        if active {
            theme::chip(painter, thumb_rect.min + vec2(8.0, 8.0), "ACTIVE", Color32::WHITE, theme::with_alpha(ACCENT, 230), Some(SUCCESS));
        }

        // Name (truncated) and type badge.
        let kind = if player::is_image(path) { "IMAGE" } else { "VIDEO" };
        let badge_w = 52.0;
        let text_y = thumb_rect.bottom() + 12.0;
        let mut job = LayoutJob::single_section(
            file_stem(path),
            TextFormat { font_id: FontId::proportional(14.0), color: TEXT, ..Default::default() },
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(CARD_W - 24.0 - badge_w);
        let galley = ui.fonts(|f| f.layout_job(job));
        painter.galley(pos2(rect.left() + 12.0, text_y), galley, TEXT);
        theme::chip(painter, pos2(rect.right() - badge_w - 8.0, text_y + 1.0), kind, MUTED, SURFACE_2, None);

        let resp = resp.on_hover_text(path.display().to_string());
        let mut action = if resp.clicked() && !active { CardAction::Set } else { CardAction::None };
        resp.context_menu(|ui| {
            ui.set_min_width(190.0);
            if ui.button("▶  Set as wallpaper").clicked() {
                action = CardAction::Set;
                ui.close_menu();
            }
            if ui.button("📂  Show in folder").clicked() {
                action = CardAction::Reveal;
                ui.close_menu();
            }
            ui.separator();
            if ui.button(RichText::new("🗑  Remove from library").color(DANGER)).clicked() {
                action = CardAction::Remove;
                ui.close_menu();
            }
        });
        action
    }

    fn paint_thumb(&mut self, ui: &egui::Ui, rect: Rect, path: &Path, rounding: f32) {
        let ctx = ui.ctx().clone();
        if let Some(tex) = self.thumbs.get(&ctx, path) {
            Image::new(tex).rounding(rounding).paint_at(ui, rect);
            return;
        }
        let painter = ui.painter();
        theme::gradient_rect(painter, rect.shrink(rounding * 0.3), theme::with_alpha(ACCENT, 70), theme::with_alpha(ACCENT_2, 70));
        painter.rect_stroke(rect, rounding, Stroke::new(1.0_f32, BORDER));
        let (glyph, size) = if self.thumbs.is_loading(path) { ("⏳", 18.0) } else if player::is_image(path) { ("🖼", 24.0) } else { ("🎞", 24.0) };
        painter.text(rect.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(size), theme::with_alpha(TEXT, 200));
    }

    fn empty_library(&mut self, ui: &mut egui::Ui) {
        let avail = ui.available_size();
        let rect = Rect::from_min_size(ui.cursor().min, vec2(avail.x, (avail.y - 8.0).max(200.0)));
        let painter = ui.painter();
        painter.rect(rect, 18.0, theme::with_alpha(SURFACE, 160), Stroke::new(1.5_f32, theme::with_alpha(ACCENT, 90)));
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(rect), |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(rect.height() / 2.0 - 110.0);
                ui.add(Image::new(&self.logo).fit_to_exact_size(vec2(64.0, 64.0)).rounding(16.0));
                ui.add_space(8.0);
                ui.label(RichText::new("No wallpapers yet").size(20.0).strong());
                ui.label(RichText::new("Add a video (MP4, MKV, WebM, GIF…) or an image.\nIt fits every screen automatically.").color(MUTED));
                ui.add_space(8.0);
                let ctx = ui.ctx().clone();
                // Two buttons, centred together.
                let width = 2.0 * 170.0 + 10.0;
                ui.allocate_ui_with_layout(vec2(width, 36.0), Layout::left_to_right(Align::Center), |ui| {
                    if ui.add(theme::primary_button("+  Add wallpapers").min_size(vec2(170.0, 34.0))).clicked() {
                        self.add_files(&ctx);
                    }
                    if ui.add(theme::ghost_button("+  Add a folder").min_size(vec2(170.0, 34.0))).clicked() {
                        self.add_folder(&ctx);
                    }
                });
                ui.add_space(4.0);
                ui.label(RichText::new("or drag files and folders into this window").color(MUTED).small());
            });
        });
    }

    fn settings(&mut self, ui: &mut egui::Ui) {
        self.page_header(ui, "Settings", "Make it yours.", false);
        let ctx = ui.ctx().clone();
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            setting_row(ui, "Scaling", self.config.fit.description(), |ui| {
                let mut fit = self.config.fit;
                if fit_selector(ui, &mut fit) {
                    self.set_fit(&ctx, fit);
                }
            });
            setting_row(
                ui,
                "Start with Windows",
                "Launch quietly in the tray when you sign in and restore your wallpaper.",
                |ui| {
                    let mut on = self.config.autostart;
                    if theme::toggle(ui, &mut on).changed() {
                        match self.backend.set_autostart(on) {
                            Ok(()) => {
                                self.config.autostart = on;
                                self.save(&ctx);
                            }
                            Err(e) => self.notify(&ctx, format!("Could not change startup setting: {e}"), true),
                        }
                    }
                },
            );
            setting_row(
                ui,
                "Wallpaper sound",
                "Play the video's audio. Off by default; with several screens only the main one plays sound.",
                |ui| {
                    let mut on = self.config.sound;
                    if theme::toggle(ui, &mut on).changed() {
                        self.set_sound(&ctx, on);
                    }
                },
            );
            setting_row(
                ui,
                "Desktop layer",
                "How the wallpaper attaches behind your icons. If it stays black or doesn't show up, try Compatibility.",
                |ui| {
                    let mut compat = self.config.compat_mode;
                    if theme::segmented(ui, &mut compat, &[(false, "Standard"), (true, "Compatibility")]) {
                        self.set_compat(&ctx, compat);
                    }
                },
            );
            setting_row(
                ui,
                "Troubleshooting",
                "Logs about your Windows build, desktop layout and the video player. Send them if something goes wrong.",
                |ui| {
                    if ui.add(theme::ghost_button("Open log folder")).clicked() {
                        self.backend.open_logs();
                    }
                },
            );
            setting_row(ui, "Startup animation", "Play the intro animation when the app opens.", |ui| {
                let mut on = !self.config.skip_splash;
                if theme::toggle(ui, &mut on).changed() {
                    self.config.skip_splash = !on;
                    self.save(&ctx);
                }
            });
            let (title, desc, ok) = if self.mpv_found {
                ("Video engine: ready", "mpv was found. Videos play with hardware decoding.", true)
            } else {
                ("Video engine: missing", "mpv.exe was not found. Keep it in the same folder as live-wallpaper.exe.", false)
            };
            setting_row(ui, title, desc, |ui| {
                let (color, text) = if ok { (SUCCESS, "Ready") } else { (DANGER, "Missing") };
                theme::status(ui, color, text);
            });
            setting_row(ui, "Library", "Remove every wallpaper from the library. Your files are not deleted.", |ui| {
                if ui.add(theme::ghost_button("Clear library")).clicked() {
                    self.config.library.clear();
                    if !self.backend.state().running {
                        self.config.path = None;
                    }
                    self.save(&ctx);
                }
            });
        });
    }

    fn about(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() / 2.0 - 170.0);
            ui.add(Image::new(&self.logo).fit_to_exact_size(vec2(88.0, 88.0)).rounding(22.0));
            ui.add_space(6.0);
            ui.label(RichText::new(TITLE).size(28.0).strong());
            ui.label(RichText::new(TAGLINE).size(16.0).color(theme::with_alpha(Color32::from_rgb(196, 181, 253), 255)));
            ui.label(RichText::new(format!("Version {}", env!("CARGO_PKG_VERSION"))).color(MUTED).small());
            ui.add_space(10.0);
            ui.label(
                RichText::new(
                    "Play any video or image behind your desktop icons.\nIt fits every monitor automatically and stays light on your CPU.",
                )
                .color(MUTED),
            );
            ui.add_space(12.0);
            ui.label(RichText::new("Made with Rust and egui  ·  Video playback by mpv").color(MUTED).small());
        });
    }

    fn toast(&mut self, ctx: &egui::Context) {
        let Some(toast) = &self.toast else {
            return;
        };
        let age = ctx.input(|i| i.time) - toast.since;
        const SHOW: f64 = 4.0;
        if age > SHOW + 0.4 {
            self.toast = None;
            return;
        }
        let alpha = if age > SHOW { (1.0 - (age - SHOW) / 0.4) as f32 } else { 1.0 };
        ctx.request_repaint();
        let accent = if toast.error { DANGER } else { SUCCESS };
        egui::Area::new(egui::Id::new("toast"))
            .anchor(Align2::RIGHT_BOTTOM, vec2(-24.0, -112.0))
            .interactable(false)
            .show(ctx, |ui| {
                ui.set_opacity(alpha);
                Frame::none()
                    .fill(SURFACE_2)
                    .rounding(12.0)
                    .stroke(Stroke::new(1.0_f32, theme::with_alpha(accent, 140)))
                    .shadow(egui::epaint::Shadow { offset: vec2(0.0, 6.0), blur: 20.0, spread: 0.0, color: Color32::from_black_alpha(140) })
                    .inner_margin(Margin::symmetric(14.0, 10.0))
                    .show(ui, |ui| {
                        ui.set_max_width(380.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(if toast.error { "⚠" } else { "✔" }).color(accent));
                            ui.label(RichText::new(&toast.text).color(TEXT));
                        });
                    });
            });
    }
}

// ----- small widgets ---------------------------------------------------------------

enum TitleIcon {
    Minimize,
    Close,
}

fn title_button(ui: &mut egui::Ui, icon: TitleIcon, hover_fill: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(38.0, 28.0), Sense::click());
    let t = ui.ctx().animate_bool(resp.id, resp.hovered());
    let painter = ui.painter();
    painter.rect_filled(rect, 8.0, theme::with_alpha(hover_fill, (220.0 * t) as u8));
    let stroke = Stroke::new(1.4_f32, theme::mix(MUTED, Color32::WHITE, t));
    let c = rect.center();
    let s = 5.0_f32;
    match icon {
        TitleIcon::Minimize => {
            painter.line_segment([c + vec2(-s, 0.0), c + vec2(s, 0.0)], stroke);
        }
        TitleIcon::Close => {
            painter.line_segment([c + vec2(-s, -s), c + vec2(s, s)], stroke);
            painter.line_segment([c + vec2(-s, s), c + vec2(s, -s)], stroke);
        }
    }
    resp
}

fn nav_item(ui: &mut egui::Ui, icon: &str, label: &str, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
    let hover = ui.ctx().animate_bool(resp.id, resp.hovered());
    let sel = ui.ctx().animate_bool(resp.id.with("sel"), selected);
    let painter = ui.painter();
    if sel > 0.0 {
        painter.rect_filled(rect, 10.0, theme::with_alpha(ACCENT, (60.0 * sel) as u8));
        let bar = Rect::from_center_size(pos2(rect.left() + 3.0, rect.center().y), vec2(3.0, 18.0 * sel));
        painter.rect_filled(bar, 2.0, Color32::from_rgb(167, 139, 250));
    } else if hover > 0.0 {
        painter.rect_filled(rect, 10.0, theme::with_alpha(SURFACE_2, (255.0 * hover) as u8));
    }
    let color = theme::mix(MUTED, TEXT, sel.max(hover));
    painter.text(pos2(rect.left() + 18.0, rect.center().y), Align2::LEFT_CENTER, icon, FontId::proportional(16.0), color);
    painter.text(pos2(rect.left() + 46.0, rect.center().y), Align2::LEFT_CENTER, label, FontId::proportional(14.5), color);
    resp
}

/// Speaker toggle for the wallpaper's audio: a drawn speaker with waves when on
/// (on an accent background) and a cross when muted.
fn sound_button(ui: &mut egui::Ui, on: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(44.0, 34.0), Sense::click());
    let hover = ui.ctx().animate_bool(resp.id, resp.hovered());
    let painter = ui.painter();
    let fill = if on { theme::mix(ACCENT, Color32::from_rgb(139, 92, 246), hover) } else { theme::mix(SURFACE_2, theme::SURFACE_3, hover) };
    painter.rect_filled(rect, 10.0, fill);
    let fg = if on { Color32::WHITE } else { theme::mix(MUTED, TEXT, hover) };

    // Speaker: a small box plus a cone.
    let c = pos2(rect.center().x - 4.0, rect.center().y);
    painter.rect_filled(Rect::from_center_size(c - vec2(4.0, 0.0), vec2(4.0, 6.0)), 1.0, fg);
    painter.add(egui::Shape::convex_polygon(
        vec![c + vec2(-2.0, -3.0), c + vec2(3.0, -7.0), c + vec2(3.0, 7.0), c + vec2(-2.0, 3.0)],
        fg,
        Stroke::NONE,
    ));
    let stroke = Stroke::new(1.6_f32, fg);
    if on {
        for r in [5.0_f32, 9.0] {
            let pts: Vec<_> = (0..=10)
                .map(|i| {
                    let a = -0.8 + 1.6 * i as f32 / 10.0;
                    c + vec2(3.0 + r * a.cos(), r * a.sin())
                })
                .collect();
            painter.add(egui::Shape::line(pts, stroke));
        }
    } else {
        let x = c + vec2(10.0, 0.0);
        painter.line_segment([x + vec2(-3.5, -3.5), x + vec2(3.5, 3.5)], stroke);
        painter.line_segment([x + vec2(-3.5, 3.5), x + vec2(3.5, -3.5)], stroke);
    }
    let tip = if on { "Wallpaper audio is on. Click to mute." } else { "Wallpaper is silent. Click to play its audio." };
    resp.on_hover_text(tip)
}

fn fit_selector(ui: &mut egui::Ui, fit: &mut FitMode) -> bool {
    let options: Vec<(FitMode, &str)> = FitMode::ALL.iter().map(|m| (*m, m.label())).collect();
    theme::segmented(ui, fit, &options)
}

fn setting_row(ui: &mut egui::Ui, title: &str, description: &str, control: impl FnOnce(&mut egui::Ui)) {
    theme::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.set_max_width(ui.available_width() - 260.0);
                ui.label(RichText::new(title).strong().size(15.0));
                ui.label(RichText::new(description).color(MUTED).size(13.0));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), control);
        });
    });
    ui.add_space(4.0);
}

fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string())
}

fn file_stem(path: &Path) -> String {
    path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| file_name(path))
}

/// Initial window settings: a small transparent window for the splash, or the main window.
pub fn initial_viewport(with_splash: bool) -> egui::ViewportBuilder {
    let size = if with_splash { splash::WINDOW_SIZE } else { MAIN_SIZE };
    egui::ViewportBuilder::default()
        .with_title(TITLE)
        .with_inner_size(size)
        .with_resizable(false)
        .with_decorations(false)
        .with_transparent(with_splash)
}
