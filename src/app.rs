//! Windows entry point: window setup, the real [`Backend`], and the tray icon.

use std::cell::RefCell;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, INFINITE};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MsgWaitForMultipleObjects, PeekMessageW, TranslateMessage, MSG, PM_REMOVE, QS_ALLINPUT,
};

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

pub fn run() {
    let args = parse_args();
    if args.uninstall {
        // Run by the uninstaller (after it has closed the app): undo what we
        // changed outside our own folder.
        let _ = config::set_autostart(false);
        desktop::restore_static_wallpaper();
        return;
    }
    if !single_instance() {
        return;
    }
    crate::log::start(&format!("Live Wallpaper {} on {}", env!("CARGO_PKG_VERSION"), windows_version()));
    // A crash leaves its reason in the log.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        crate::log::log(&format!("CRASH: {info}"));
        default_hook(info);
    }));
    unsafe {
        // If mpv can't start (say, a missing DLL), report it ourselves instead of
        // leaving a system error box on the screen. mpv inherits this setting.
        use windows::Win32::System::Diagnostics::Debug::{SetErrorMode, SEM_FAILCRITICALERRORS};
        SetErrorMode(SEM_FAILCRITICALERRORS);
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

    install_tray();
    let opener = open_request_event();
    if args.background {
        restore_in_background(&config);
    } else {
        WANT_UI.store(true, Ordering::Relaxed);
    }

    // Between windows only the tray icon and the wallpaper exist: the interface, with
    // its graphics context, fonts and thumbnails, is loaded when it is opened and
    // freed when it is closed.
    let mut first = !args.background;
    loop {
        if WANT_UI.swap(false, Ordering::Relaxed) {
            let config = if first { config.clone() } else { Config::load() };
            if let Err(e) = run_ui(config, std::mem::take(&mut first)) {
                crate::log::log(&format!("the window could not be opened: {e}"));
                // The wallpaper itself doesn't need the window's graphics.
                if !engine::status().running {
                    restore_in_background(&Config::load());
                }
                rfd::MessageDialog::new()
                    .set_title(TITLE)
                    .set_level(rfd::MessageLevel::Error)
                    .set_description(format!("The window could not be opened: {e}\n\nThe tray icon keeps working."))
                    .show();
            }
            UI_WINDOW.store(0, Ordering::Relaxed);
            *UI_CONTEXT.lock().unwrap() = None;
            trim_memory();
        }
        wait_for_work(opener);
    }
}

/// The open window (0: none), its context, and whether one should be opened.
static UI_WINDOW: AtomicIsize = AtomicIsize::new(0);
static UI_CONTEXT: Mutex<Option<egui::Context>> = Mutex::new(None);
static WANT_UI: AtomicBool = AtomicBool::new(false);
/// Something the next window should tell the user.
static NOTICE: Mutex<Option<String>> = Mutex::new(None);

/// Bring the window to the front, or have the main loop open one.
fn open_ui() {
    match UI_WINDOW.load(Ordering::Relaxed) {
        0 => {
            WANT_UI.store(true, Ordering::Relaxed);
            signal_open();
        }
        hwnd => desktop::show_window(hwnd),
    }
    repaint_ui();
}

fn repaint_ui() {
    if let Some(ctx) = UI_CONTEXT.lock().unwrap().as_ref() {
        ctx.request_repaint();
    }
}

/// Show the window until the user closes it.
fn run_ui(config: Config, first: bool) -> eframe::Result<()> {
    let size = 64;
    let with_splash = first && !config.skip_splash;
    let options = eframe::NativeOptions {
        viewport: ui::initial_viewport(with_splash)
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
            UI_WINDOW.store(hwnd, Ordering::Relaxed);
            *UI_CONTEXT.lock().unwrap() = Some(cc.egui_ctx.clone());
            desktop::make_borderless(hwnd);
            if !with_splash {
                round_corners(hwnd);
            }
            let notice = NOTICE.lock().unwrap().take();
            Ok(Box::new(WinApp(ui::App::new(&cc.egui_ctx, config, WinBackend { hwnd }, notice, with_splash))))
        }),
    )
}

/// Handle tray messages until there may be something to do.
fn wait_for_work(opener: HANDLE) {
    unsafe {
        if MsgWaitForMultipleObjects(Some(&[opener]), false, INFINITE, QS_ALLINPUT) == WAIT_OBJECT_0 {
            WANT_UI.store(true, Ordering::Relaxed);
        }
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// Started at sign-in: put the wallpaper back without opening a window, unless
/// something goes wrong.
fn restore_in_background(config: &Config) {
    let Some(path) = config.path.clone().filter(|_| config.active) else {
        return;
    };
    let opts = config.play_options();
    std::thread::spawn(move || {
        // Right after signing in, the desktop may not be there yet.
        for _ in 0..60 {
            if desktop::is_ready() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        if let Ok(Err(e)) = engine::apply(&path, opts).recv() {
            *NOTICE.lock().unwrap() = Some(e);
            open_ui();
        }
        trim_memory();
    });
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
        PlayState { running: s.running, paused: s.paused, busy: s.busy, player: s.player }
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

/// Hand memory that was only needed for starting up or for the closed window back to
/// Windows right away.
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

/// The signal other copies of the app (and the tray) use to ask for the window.
fn open_event() -> windows::core::Result<HANDLE> {
    unsafe { CreateEventW(None, false, false, w!("Local\\LiveWallpaper.Open")) }
}

fn signal_open() {
    if let Ok(event) = open_event() {
        unsafe {
            let _ = SetEvent(event);
            let _ = CloseHandle(event);
        }
    }
}

/// The main loop's own handle to [`open_event`], kept for the life of the process.
fn open_request_event() -> HANDLE {
    open_event().unwrap_or_default()
}

/// Returns false (after asking the running copy to show its window) if the app is already running.
fn single_instance() -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;

    unsafe {
        let handle = CreateMutexW(None, false, w!("Local\\LiveWallpaper.SingleInstance"));
        if handle.is_ok() && GetLastError() == ERROR_ALREADY_EXISTS {
            match FindWindowW(PCWSTR::null(), w!("Live Wallpaper")) {
                Ok(h) if !h.is_invalid() => desktop::show_window(desktop::from_hwnd(h)),
                _ => signal_open(), // it sits in the tray without a window
            }
            return false;
        }
        // Keep the mutex for the life of the process.
        std::mem::forget(handle);
    }
    true
}

fn install_tray() {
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
    MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
        if e.id == open_id {
            open_ui();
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
        repaint_ui();
    }));

    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
            open_ui();
        }
    }));
}

fn quit() -> ! {
    // Wait a moment so the player is closed and the normal wallpaper is back before we exit.
    engine::stop_and_wait(std::time::Duration::from_secs(3));
    // Drop the tray icon so it disappears from the taskbar right away.
    let _ = TRAY.try_with(|t| t.borrow_mut().take());
    std::process::exit(0);
}
