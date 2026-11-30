//! Owns the running wallpaper: one window + one mpv per monitor.
//!
//! All of it lives on a dedicated "wallpaper thread" with its own Win32 message
//! loop. That thread owns our wallpaper windows, so when Windows ties their input
//! queue to Explorer and to mpv (which it does for cross-process child windows),
//! a busy mpv can only stall that thread and never the app window. The UI talks
//! to it through [`apply`], [`stop`], [`set_paused`] and reads [`status`].

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, PeekMessageW, PostThreadMessageW, TranslateMessage, MSG,
    PM_NOREMOVE, PM_REMOVE, WM_APP,
};

use crate::config::PlayOptions;
use crate::desktop;
use crate::log::log;
use crate::player::Player;

/// What the UI can see about the wallpaper, updated by the wallpaper thread.
#[derive(Clone, Copy, Default, Debug)]
pub struct Status {
    pub running: bool,
    pub paused: bool,
    /// A wallpaper is being set up right now.
    pub busy: bool,
}

static STATUS: Mutex<Status> = Mutex::new(Status { running: false, paused: false, busy: false });

pub fn status() -> Status {
    *STATUS.lock().unwrap_or_else(|e| e.into_inner())
}

enum Cmd {
    Apply { path: PathBuf, opts: PlayOptions, reply: Sender<Result<(), String>> },
    Stop { done: Option<Sender<()>> },
    SetPaused(bool),
    TogglePause,
}

/// Start (or switch) the wallpaper. Returns at once; the result arrives on the receiver.
pub fn apply(path: &Path, opts: PlayOptions) -> Receiver<Result<(), String>> {
    let (reply, rx) = channel();
    set_status(|s| s.busy = true);
    send(Cmd::Apply { path: path.to_owned(), opts, reply });
    rx
}

pub fn stop() {
    send(Cmd::Stop { done: None });
}

/// Stop and wait (briefly) until the normal wallpaper is back. Used when quitting.
pub fn stop_and_wait(timeout: Duration) {
    let (done, rx) = channel();
    send(Cmd::Stop { done: Some(done) });
    let _ = rx.recv_timeout(timeout);
}

pub fn set_paused(paused: bool) {
    send(Cmd::SetPaused(paused));
}

pub fn toggle_pause() {
    send(Cmd::TogglePause);
}

// ----- the wallpaper thread -------------------------------------------------------

struct Worker {
    tx: Sender<Cmd>,
    thread_id: u32,
}

fn worker() -> &'static Worker {
    static WORKER: OnceLock<Worker> = OnceLock::new();
    WORKER.get_or_init(|| {
        let (tx, rx) = channel::<Cmd>();
        let (id_tx, id_rx) = channel();
        std::thread::Builder::new()
            .name("wallpaper".into())
            .spawn(move || {
                unsafe {
                    // Make sure this thread has a message queue before anyone posts to it.
                    let mut msg = MSG::default();
                    let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
                    let _ = id_tx.send(windows::Win32::System::Threading::GetCurrentThreadId());
                }
                run(rx);
            })
            .expect("could not start the wallpaper thread");
        let thread_id = id_rx.recv().unwrap_or(0);
        Worker { tx, thread_id }
    })
}

fn send(cmd: Cmd) {
    let w = worker();
    if w.tx.send(cmd).is_ok() {
        // Wake the thread's message loop so it picks the command up.
        unsafe {
            let _ = PostThreadMessageW(w.thread_id, WM_APP, WPARAM(0), LPARAM(0));
        }
    }
}

thread_local! {
    static ENGINE: RefCell<Engine> = const { RefCell::new(Engine::new()) };
}

fn run(rx: Receiver<Cmd>) {
    let mut msg = MSG::default();
    loop {
        while let Ok(cmd) = rx.try_recv() {
            handle(cmd);
        }
        let got = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if got.0 <= 0 {
            break;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn handle(cmd: Cmd) {
    ENGINE.with(|cell| {
        let Ok(mut engine) = cell.try_borrow_mut() else {
            return;
        };
        match cmd {
            Cmd::Apply { path, opts, reply } => {
                let result = engine.apply(&path, opts);
                if let Err(e) = &result {
                    log(&format!("apply failed: {e}"));
                }
                publish(&engine, false);
                let _ = reply.send(result);
            }
            Cmd::Stop { done } => {
                engine.stop();
                publish(&engine, false);
                if let Some(d) = done {
                    let _ = d.send(());
                }
            }
            Cmd::SetPaused(p) => {
                engine.set_paused(p);
                publish(&engine, false);
            }
            Cmd::TogglePause => {
                let p = !engine.paused;
                engine.set_paused(p);
                publish(&engine, false);
            }
        }
    });
}

fn set_status(f: impl FnOnce(&mut Status)) {
    let mut s = STATUS.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut s);
}

fn publish(engine: &Engine, busy: bool) {
    set_status(|s| {
        s.running = engine.is_running();
        s.paused = engine.paused;
        s.busy = busy;
    });
}

/// Keep handling window messages for a while instead of sleeping, so mpv can
/// finish attaching to our windows while we wait for it.
fn pump_for(d: Duration) {
    let end = Instant::now() + d;
    let mut msg = MSG::default();
    while Instant::now() < end {
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

/// Rebuild after a resolution/monitor change or an Explorer restart so the
/// wallpaper keeps fitting every screen. Runs on the wallpaper thread.
pub fn reapply() {
    ENGINE.with(|cell| {
        let Ok(mut engine) = cell.try_borrow_mut() else {
            return;
        };
        if let Some((path, opts)) = engine.current.clone() {
            log("screen layout or Explorer changed: re-attaching");
            let paused = engine.paused;
            if engine.apply(&path, opts).is_ok() && paused {
                engine.set_paused(true);
            }
            publish(&engine, false);
        }
    });
}

// ----- the engine itself ----------------------------------------------------------

struct Host {
    hwnd: isize,
    /// `None` for still images, which the window paints itself.
    player: Option<Player>,
}

struct Engine {
    hosts: Vec<Host>,
    current: Option<(PathBuf, PlayOptions)>,
    paused: bool,
}

impl Engine {
    const fn new() -> Self {
        Engine { hosts: Vec::new(), current: None, paused: false }
    }

    fn is_running(&self) -> bool {
        !self.hosts.is_empty()
    }

    fn apply(&mut self, path: &Path, opts: PlayOptions) -> Result<(), String> {
        if !path.is_file() {
            return Err(format!("File not found: {}", path.display()));
        }
        log(&format!("apply {} {:?}", path.display(), opts));
        self.teardown();
        desktop::init()?;
        let parent = desktop::find_parent(opts.compat_mode)
            .ok_or("Could not find the desktop window. Is Explorer running?")?;
        let origin = desktop::window_origin(parent.hwnd);
        let monitors = desktop::monitors();
        log(&format!("parent origin {origin:?}, monitors {monitors:?}"));
        let mpv_log = crate::log::dir().map(|d| d.join("mpv.log"));

        // Still images are drawn by our own window: no video player at all.
        if crate::still::can_render(path) {
            let img = crate::still::load(path)?;
            for monitor in monitors {
                let hwnd = desktop::create_host(&parent, monitor.relative_to(origin))?;
                self.hosts.push(Host { hwnd: desktop::from_hwnd(hwnd), player: None });
                let scaled = crate::still::fit_image(&img, monitor.width() as u32, monitor.height() as u32, opts.fit);
                if let Err(e) = desktop::set_picture(hwnd, &scaled) {
                    self.teardown();
                    return Err(e);
                }
            }
            log("still image drawn without mpv");
            self.current = Some((path.to_owned(), opts));
            self.paused = false;
            return Ok(());
        }

        for (i, monitor) in monitors.into_iter().enumerate() {
            let hwnd = desktop::create_host(&parent, monitor.relative_to(origin))?;
            // Only the first screen plays audio (otherwise it echoes) and writes the mpv log.
            let log_file = if i == 0 { mpv_log.as_deref() } else { None };
            let layered = parent.raised_desktop.is_some();
            match Player::spawn(path, opts.fit, desktop::from_hwnd(hwnd), i, opts.sound && i == 0, layered, log_file) {
                Ok(player) => self.hosts.push(Host { hwnd: desktop::from_hwnd(hwnd), player: Some(player) }),
                Err(e) => {
                    desktop::destroy(hwnd);
                    self.teardown();
                    return Err(e);
                }
            }
        }

        // Catch files mpv can't open instead of silently showing a black screen.
        pump_for(Duration::from_millis(500));
        if let Some(code) = self.hosts.iter_mut().find_map(|h| h.player.as_mut().and_then(|p| p.exited())) {
            log(&format!("mpv exited early with code {code}"));
            self.teardown();
            desktop::restore_static_wallpaper();
            return Err("This file could not be played. The format may be unsupported or the file may be damaged.".into());
        }

        log("wallpaper running");
        self.current = Some((path.to_owned(), opts));
        self.paused = false;
        Ok(())
    }

    fn stop(&mut self) {
        self.teardown();
        self.current = None;
        self.paused = false;
        desktop::restore_static_wallpaper();
    }

    fn set_paused(&mut self, paused: bool) {
        for p in self.hosts.iter().filter_map(|h| h.player.as_ref()) {
            p.set_paused(paused);
        }
        self.paused = paused && self.is_running();
    }

    fn teardown(&mut self) {
        for h in self.hosts.drain(..) {
            if let Some(p) = h.player {
                p.kill();
            }
            desktop::destroy(desktop::to_hwnd(h.hwnd));
        }
    }
}
