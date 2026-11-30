//! The small settings window and the system-tray icon.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::config::{self, Config};
use crate::desktop;
use crate::engine::ENGINE;
use crate::fit::FitMode;
use crate::icon;
use crate::player::PICKER_EXTS;

pub const TITLE: &str = "Live Wallpaper";

thread_local! {
    static TRAY: RefCell<Option<TrayIcon>> = const { RefCell::new(None) };
}

struct Args {
    background: bool,
    file: Option<PathBuf>,
}

fn parse_args() -> Args {
    let mut args = Args { background: false, file: None };
    for a in std::env::args_os().skip(1) {
        if a == "--background" {
            args.background = true;
        } else {
            args.file = Some(PathBuf::from(a));
        }
    }
    args
}

pub fn run() -> eframe::Result<()> {
    let args = parse_args();
    if !single_instance() {
        return Ok(());
    }
    unsafe {
        use windows::Win32::UI::HiDpi::*;
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let mut config = Config::load();
    if let Some(file) = args.file {
        config.path = Some(file);
        config.active = true;
    }

    let size = 64;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(TITLE)
            .with_inner_size([460.0, 340.0])
            .with_resizable(false)
            .with_maximize_button(false)
            .with_visible(!args.background)
            .with_icon(Arc::new(egui::IconData { rgba: icon::rgba(size), width: size, height: size })),
        ..Default::default()
    };
    let background = args.background;
    eframe::run_native(TITLE, options, Box::new(move |cc| Ok(Box::new(App::new(cc, config, background)))))
}

/// Returns false (after bringing the running copy to the front) if the app is already running.
fn single_instance() -> bool {
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;

    unsafe {
        let handle = CreateMutexW(None, false, w!("Local\\LiveWallpaper.SingleInstance"));
        if handle.is_ok() && GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(h) = FindWindowW(PCWSTR::null(), w!("Live Wallpaper")) {
                desktop::show_window(desktop::from_hwnd(h));
            }
            return false;
        }
        // Keep the mutex for the life of the process.
        std::mem::forget(handle);
    }
    true
}

struct App {
    config: Config,
    hwnd: isize,
    status: Result<String, String>,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, config: Config, background: bool) -> Self {
        let hwnd = match cc.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
            _ => 0,
        };
        let mut app = App { config, hwnd, status: Ok(String::new()) };
        install_tray(hwnd, cc.egui_ctx.clone());

        if app.config.active && app.config.path.is_some() {
            app.apply();
            if background && app.status.is_err() {
                desktop::show_window(hwnd);
            }
        }
        app
    }

    fn apply(&mut self) {
        let Some(path) = self.config.path.clone() else {
            return;
        };
        let result = ENGINE.lock().unwrap().apply(&path, self.config.fit);
        self.status = match result {
            Ok(()) => {
                self.config.active = true;
                Ok("Wallpaper lag gaya ✔".into())
            }
            Err(e) => {
                self.config.active = false;
                Err(e)
            }
        };
        self.save();
    }

    fn stop(&mut self) {
        ENGINE.lock().unwrap().stop();
        self.config.active = false;
        self.status = Ok("Live wallpaper band. Normal wallpaper wapas aa gaya.".into());
        self.save();
    }

    fn save(&mut self) {
        if let Err(e) = self.config.save() {
            self.status = Err(format!("Settings save nahi hui: {e}"));
        }
    }

    fn choose_file(&mut self) {
        let mut dialog = rfd::FileDialog::new().add_filter("Video / Image", PICKER_EXTS);
        if let Some(dir) = self.config.path.as_ref().and_then(|p| p.parent()) {
            dialog = dialog.set_directory(dir);
        }
        if let Some(path) = dialog.pick_file() {
            self.config.path = Some(path);
            self.apply();
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Closing the window keeps the wallpaper running from the tray.
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            desktop::hide_window(self.hwnd);
        }

        let (running, paused) = {
            let e = ENGINE.lock().unwrap();
            (e.is_running(), e.is_paused())
        };
        // The tray menu can stop the wallpaper behind our back; keep settings in sync.
        self.config.active = running;

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 10.0;
            ui.heading("Live Wallpaper");
            ui.label("Video ya image chuno, woh screen me apne aap fit ho jayegi.");

            ui.group(|ui| {
                ui.set_width(ui.available_width());
                let name = self
                    .config
                    .path
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "(koi file nahi chuni)".into());
                ui.horizontal(|ui| {
                    ui.label("File:");
                    ui.strong(name);
                });
                if ui.button("📂  Video / Image chuno…").clicked() {
                    self.choose_file();
                }
            });

            ui.horizontal(|ui| {
                ui.label("Fit:");
                let before = self.config.fit;
                egui::ComboBox::from_id_salt("fit")
                    .width(300.0)
                    .selected_text(self.config.fit.label())
                    .show_ui(ui, |ui| {
                        for mode in FitMode::ALL {
                            ui.selectable_value(&mut self.config.fit, mode, mode.label());
                        }
                    });
                if self.config.fit != before {
                    if running {
                        self.apply();
                    } else {
                        self.save();
                    }
                }
            });

            ui.horizontal(|ui| {
                let has_file = self.config.path.is_some();
                if !running && ui.add_enabled(has_file, egui::Button::new("▶  Start")).clicked() {
                    self.apply();
                }
                if running {
                    let label = if paused { "▶  Resume" } else { "⏸  Pause" };
                    if ui.button(label).clicked() {
                        ENGINE.lock().unwrap().toggle_pause();
                    }
                    if ui.button("⏹  Stop (normal wallpaper)").clicked() {
                        self.stop();
                    }
                }
            });

            let mut autostart = self.config.autostart;
            if ui.checkbox(&mut autostart, "Windows ke saath start karo").changed() {
                match config::set_autostart(autostart) {
                    Ok(()) => {
                        self.config.autostart = autostart;
                        self.save();
                    }
                    Err(e) => self.status = Err(format!("Autostart set nahi hua: {e}")),
                }
            }

            match &self.status {
                Ok(msg) if !msg.is_empty() => {
                    ui.colored_label(egui::Color32::from_rgb(60, 170, 90), msg);
                }
                Err(msg) => {
                    ui.colored_label(egui::Color32::from_rgb(220, 70, 70), msg);
                }
                _ => {}
            }

            ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                ui.small("Window band karne par app tray me chalta rahega. Poori tarah band: tray icon → Quit.");
            });
        });
    }
}

fn install_tray(hwnd: isize, ctx: egui::Context) {
    let open = MenuItem::new("Open", true, None);
    let pause = MenuItem::new("Pause / Resume", true, None);
    let stop = MenuItem::new("Stop (normal wallpaper)", true, None);
    let quit_item = MenuItem::new("Quit", true, None);
    let menu = Menu::new();
    let _ = menu.append_items(&[&open, &pause, &stop, &PredefinedMenuItem::separator(), &quit_item]);

    let size = 32;
    let icon = tray_icon::Icon::from_rgba(icon::rgba(size), size, size).ok();
    let mut builder = TrayIconBuilder::new().with_menu(Box::new(menu)).with_tooltip(TITLE);
    if let Some(icon) = icon {
        builder = builder.with_icon(icon);
    }
    let Ok(tray) = builder.build() else {
        return;
    };
    TRAY.with(|t| *t.borrow_mut() = Some(tray));

    let (open_id, pause_id, stop_id, quit_id) =
        (open.id().clone(), pause.id().clone(), stop.id().clone(), quit_item.id().clone());
    let menu_ctx = ctx.clone();
    MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
        if e.id == open_id {
            desktop::show_window(hwnd);
        } else if e.id == pause_id {
            if let Ok(mut engine) = ENGINE.try_lock() {
                engine.toggle_pause();
            }
        } else if e.id == stop_id {
            if let Ok(mut engine) = ENGINE.try_lock() {
                engine.stop();
            }
            let mut c = Config::load();
            c.active = false;
            let _ = c.save();
        } else if e.id == quit_id {
            quit();
        }
        menu_ctx.request_repaint();
    }));

    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
            desktop::show_window(hwnd);
            ctx.request_repaint();
        }
    }));
}

fn quit() -> ! {
    if let Ok(mut engine) = ENGINE.lock() {
        engine.stop();
    }
    // Drop the tray icon so it disappears from the taskbar right away.
    let _ = TRAY.try_with(|t| t.borrow_mut().take());
    std::process::exit(0);
}
