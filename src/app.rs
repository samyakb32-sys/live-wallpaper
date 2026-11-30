//! Windows entry point: window setup, the real [`Backend`], and the tray icon.

use std::cell::RefCell;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::sync::Arc;

use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::config::{self, Config, PlayOptions};
use crate::desktop;
use crate::engine;
use crate::icon;
use crate::player::PICKER_EXTS;
use crate::ui::{self, Backend, PlayState, TITLE};

thread_local! {
    static TRAY: RefCell<Option<TrayIcon>> = const { RefCell::new(None) };
}

struct Args {
    background: bool,
    uninstall: bool,
    file: Option<PathBuf>,
}

fn parse_args() -> Args {
    let mut args = Args { background: false, uninstall: false, file: None };
    for a in std::env::args_os().skip(1) {
        if a == "--background" {
            args.background = true;
        } else if a == "--uninstall" {
            args.uninstall = true;
        } else {
            args.file = Some(PathBuf::from(a));
        }
    }
    args
}

pub fn run() -> eframe::Result<()> {
    let args = parse_args();
    if args.uninstall {
        // Run by the uninstaller (after it has closed the app): undo what we
        // changed outside our own folder.
        let _ = config::set_autostart(false);
        desktop::restore_static_wallpaper();
        return Ok(());
    }
    if !single_instance() {
        return Ok(());
    }
    crate::log::start(&format!("Live Wallpaper {} on {}", env!("CARGO_PKG_VERSION"), windows_version()));
    unsafe {
        use windows::Win32::UI::HiDpi::*;
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let mut config = Config::load();
    // Keep the login entry pointing at this exe, e.g. after an update or a move.
    if config.autostart {
        let _ = config::set_autostart(true);
    }
    if let Some(file) = args.file {
        config.add_to_library(file.clone());
        config.path = Some(file);
        config.active = true;
    }

    let size = 64;
    let background = args.background;
    let with_splash = ui::App::<WinBackend>::wants_splash(&config, background);
    let options = eframe::NativeOptions {
        viewport: ui::initial_viewport(with_splash)
            .with_visible(!background)
            .with_icon(Arc::new(egui::IconData { rgba: icon::rgba(size), width: size, height: size })),
        centered: true,
        ..Default::default()
    };
    eframe::run_native(
        TITLE,
        options,
        Box::new(move |cc| {
            let hwnd = match cc.window_handle().map(|h| h.as_raw()) {
                Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
                _ => 0,
            };
            desktop::make_borderless(hwnd);
            if !with_splash {
                round_corners(hwnd);
            }
            install_tray(hwnd, cc.egui_ctx.clone());
            if background {
                // Started hidden in the tray: once startup has settled, give the UI's memory back.
                std::thread::spawn(|| {
                    std::thread::sleep(std::time::Duration::from_secs(8));
                    trim_memory();
                });
            }
            let backend = WinBackend { hwnd };
            Ok(Box::new(WinApp(ui::App::new(&cc.egui_ctx, config, backend, background, with_splash))))
        }),
    )
}

struct WinApp(ui::App<WinBackend>);

impl eframe::App for WinApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.0.ui(ctx);
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        self.0.clear_color()
    }
}

struct WinBackend {
    hwnd: isize,
}

impl Backend for WinBackend {
    fn apply(&mut self, path: &Path, opts: PlayOptions) -> Receiver<Result<(), String>> {
        engine::apply(path, opts)
    }

    fn stop(&mut self) {
        engine::stop();
    }

    fn set_paused(&mut self, paused: bool) {
        engine::set_paused(paused);
    }

    fn state(&self) -> PlayState {
        let s = engine::status();
        PlayState { running: s.running, paused: s.paused, busy: s.busy }
    }

    fn pick_files(&mut self) -> Vec<PathBuf> {
        rfd::FileDialog::new()
            .set_title("Add wallpapers")
            .add_filter("Videos and images", PICKER_EXTS)
            .pick_files()
            .unwrap_or_default()
    }

    fn pick_folder(&mut self) -> Option<PathBuf> {
        rfd::FileDialog::new().set_title("Add a folder of wallpapers").pick_folder()
    }

    fn set_autostart(&mut self, on: bool) -> Result<(), String> {
        config::set_autostart(on).map_err(|e| e.to_string())
    }

    fn hide_to_tray(&mut self) -> bool {
        desktop::hide_window(self.hwnd);
        trim_memory();
        true
    }

    fn window_shower(&self) -> Box<dyn Fn() + Send> {
        let hwnd = self.hwnd;
        Box::new(move || desktop::show_window(hwnd))
    }

    fn splash_done(&mut self) {
        round_corners(self.hwnd);
    }

    fn open_logs(&mut self) {
        if let Some(dir) = crate::log::dir() {
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::process::Command::new("explorer.exe").arg(dir).spawn();
        }
    }

    fn reveal(&mut self, path: &Path) {
        let _ = std::process::Command::new("explorer.exe")
            .raw_arg(format!("/select,\"{}\"", path.display()))
            .spawn();
    }
}

/// Hand memory the hidden window no longer touches back to Windows, so the app
/// sitting in the tray stays small. Pages come back on demand if it is reopened.
fn trim_memory() {
    use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
    unsafe {
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

/// e.g. "Windows 11 24H2 (build 26100.2605)", read from the registry for the log.
fn windows_version() -> String {
    use winreg::enums::HKEY_LOCAL_MACHINE;
    let Ok(key) = winreg::RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion") else {
        return "unknown Windows".into();
    };
    let get = |name: &str| key.get_value::<String, _>(name).unwrap_or_default();
    let build = get("CurrentBuild");
    let ubr: u32 = key.get_value("UBR").unwrap_or(0);
    let name = if build.parse::<u32>().unwrap_or(0) >= 22000 { "Windows 11" } else { "Windows 10" };
    format!("{name} {} (build {build}.{ubr})", get("DisplayVersion"))
}

/// Windows 11 rounded corners and a dark frame for our borderless window.
fn round_corners(hwnd: isize) {
    use windows::Win32::Graphics::Dwm::*;
    let hwnd = desktop::to_hwnd(hwnd);
    unsafe {
        let pref = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const _ as *const _,
            std::mem::size_of_val(&pref) as u32,
        );
        let dark: i32 = 1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const _ as *const _,
            std::mem::size_of_val(&dark) as u32,
        );
    }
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

fn install_tray(hwnd: isize, ctx: egui::Context) {
    let open = MenuItem::new("Open Live Wallpaper", true, None);
    let pause = MenuItem::new("Pause / Resume", true, None);
    let stop = MenuItem::new("Stop live wallpaper", true, None);
    let quit_item = MenuItem::new("Quit", true, None);
    let menu = Menu::new();
    let _ = menu.append_items(&[
        &open,
        &PredefinedMenuItem::separator(),
        &pause,
        &stop,
        &PredefinedMenuItem::separator(),
        &quit_item,
    ]);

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
            engine::toggle_pause();
        } else if e.id == stop_id {
            engine::stop();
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
    // Wait a moment so mpv is closed and the normal wallpaper is back before we exit.
    engine::stop_and_wait(std::time::Duration::from_secs(3));
    // Drop the tray icon so it disappears from the taskbar right away.
    let _ = TRAY.try_with(|t| t.borrow_mut().take());
    std::process::exit(0);
}
