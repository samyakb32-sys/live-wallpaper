//! Owns the running wallpaper: one window per monitor, drawn by the built-in video
//! player ([`crate::native`]), by mpv for formats Windows can't decode, or by the
//! window itself for still images.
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
use crate::desktop::{self, Parent};
use crate::geometry::Rect;
use crate::log::log;
use crate::native::{NativePlayer, Screen};
use crate::player::Player;

/// What the UI can see about the wallpaper, updated by the wallpaper thread.
#[derive(Clone, Copy, Default, Debug)]
pub struct Status {
    pub running: bool,
    pub paused: bool,
    /// A wallpaper is being set up right now.
    pub busy: bool,
    /// What is drawing the wallpaper; empty when nothing is running.
    pub player: &'static str,
}

static STATUS: Mutex<Status> = Mutex::new(Status { running: false, paused: false, busy: false, player: "" });

pub fn status() -> Status {
    *STATUS.lock().unwrap_or_else(|e| e.into_inner())
}

enum Cmd {
    Apply { path: PathBuf, opts: PlayOptions, reply: Sender<Result<(), String>> },
    Stop { done: Option<Sender<()>> },
    SetPaused(bool),
    TogglePause,
    /// The built-in player with this id broke down after it had started.
    NativeLost { id: u64, why: String },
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
            Cmd::NativeLost { id, why } => {
                if engine.native.as_ref().is_some_and(|(n, _)| *n == id) {
                    log(&format!("built-in player stopped: {why}"));
                    engine.recover();
                    publish(&engine, false);
                }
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
        s.player = engine.player_name();
    });
}

/// Handle waiting window messages.
fn pump() {
    let mut msg = MSG::default();
    unsafe {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// Keep handling window messages until `done` or the time is up, instead of just
/// waiting: the players talk to our windows while they start and stop.
fn pump_until(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + limit;
    loop {
        pump();
        if done() {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Rebuild after a resolution/monitor change or an Explorer restart so the
/// wallpaper keeps fitting every screen. Runs on the wallpaper thread.
pub fn reapply() {
    ENGINE.with(|cell| {
        let Ok(mut engine) = cell.try_borrow_mut() else {
            return;
        };
        if engine.current.is_some() {
            log("screen layout or Explorer changed: re-attaching");
            engine.restart();
            publish(&engine, false);
        }
    });
}

// ----- the engine itself ----------------------------------------------------------

struct Host {
    hwnd: isize,
    /// Only when mpv plays the video.
    mpv: Option<Player>,
}

/// The windows and players that make up one wallpaper.
#[derive(Default)]
struct Show {
    hosts: Vec<Host>,
    native: Option<(u64, NativePlayer)>,
}

impl Show {
    fn end(mut self) {
        if let Some((_, player)) = self.native.take() {
            player.request_stop();
            // The windows must outlive the player that draws into them.
            if !pump_until(Duration::from_secs(5), || player.is_finished()) {
                log("the built-in player did not stop in time");
            }
        }
        for h in self.hosts.drain(..) {
            if let Some(p) = h.mpv {
                p.kill();
            }
            desktop::destroy(desktop::to_hwnd(h.hwnd));
        }
    }
}

struct Engine {
    hosts: Vec<Host>,
    native: Option<(u64, NativePlayer)>,
    next_id: u64,
    /// When the built-in player last broke down.
    last_loss: Option<Instant>,
    current: Option<(PathBuf, PlayOptions)>,
    paused: bool,
}

impl Engine {
    const fn new() -> Self {
        Engine { hosts: Vec::new(), native: None, next_id: 0, last_loss: None, current: None, paused: false }
    }

    fn is_running(&self) -> bool {
        !self.hosts.is_empty()
    }

    fn player_name(&self) -> &'static str {
        if self.native.is_some() {
            "built-in player"
        } else if self.hosts.iter().any(|h| h.mpv.is_some()) {
            "mpv"
        } else if self.is_running() {
            "still image"
        } else {
            ""
        }
    }

    fn apply(&mut self, path: &Path, opts: PlayOptions) -> Result<(), String> {
        // The old wallpaper stays on screen until the new one is showing, so
        // switching doesn't flash black.
        let old = Show { hosts: std::mem::take(&mut self.hosts), native: self.native.take() };
        self.current = None;
        self.paused = false;
        let result = self.build(path, opts, false);
        old.end();
        match result {
            Ok(new) => {
                self.hosts = new.hosts;
                self.native = new.native;
                self.current = Some((path.to_owned(), opts));
                log(&format!("wallpaper running ({})", self.player_name()));
                Ok(())
            }
            Err(e) => {
                desktop::restore_static_wallpaper();
                Err(e)
            }
        }
    }

    /// Set the current wallpaper up again, keeping it paused if it was.
    fn restart(&mut self) {
        if let Some((path, opts)) = self.current.clone() {
            let paused = self.paused;
            match self.apply(&path, opts) {
                Ok(()) if paused => self.set_paused(true),
                Ok(()) => {}
                Err(e) => {
                    log(&format!("could not restart the wallpaper: {e}"));
                    // Explorer may still be starting: its next message tries again.
                    self.current = Some((path, opts));
                }
            }
        }
    }

    /// The built-in player broke down: start again, or use mpv if it keeps happening.
    fn recover(&mut self) {
        let again = self.last_loss.replace(Instant::now()).is_some_and(|t| t.elapsed() < Duration::from_secs(120));
        let Some((path, opts)) = self.current.clone().filter(|_| again) else {
            return self.restart();
        };
        let old = Show { hosts: std::mem::take(&mut self.hosts), native: self.native.take() };
        let result = self.build(&path, opts, true);
        old.end();
        match result {
            Ok(new) => (self.hosts, self.native) = (new.hosts, new.native),
            Err(e) => {
                log(&format!("could not continue with mpv: {e}"));
                desktop::restore_static_wallpaper();
            }
        }
    }

    /// Create the windows and start whatever draws into them.
    fn build(&mut self, path: &Path, opts: PlayOptions, force_mpv: bool) -> Result<Show, String> {
        if !path.is_file() {
            return Err(format!("File not found: {}", path.display()));
        }
        log(&format!("apply {} {:?}", path.display(), opts));
        desktop::init()?;
        let parent = desktop::find_parent(opts.compat_mode)
            .ok_or("Could not find the desktop window. Is Explorer running?")?;
        let monitors = desktop::monitors();
        log(&format!("parent origin {:?}, monitors {monitors:?}", desktop::window_origin(parent.hwnd)));

        if crate::still::can_render(path) {
            return build_still(path, opts, &parent, &monitors);
        }
        // Windows has no decoder for animated GIFs.
        let gif = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("gif"));
        let mut why = None;
        if !opts.use_mpv && !force_mpv && !gif {
            self.next_id += 1;
            match build_native(self.next_id, path, opts, &parent, &monitors) {
                Ok(show) => return Ok(show),
                Err(e) => {
                    log(&format!("built-in player: {e}; trying mpv"));
                    why = Some(e);
                }
            }
        }
        build_mpv(path, opts, &parent, &monitors).map_err(|e| match why {
            Some(why) if crate::player::find_mpv().is_none() => format!("Could not play this file: {why}."),
            _ => e,
        })
    }

    fn stop(&mut self) {
        Show { hosts: std::mem::take(&mut self.hosts), native: self.native.take() }.end();
        self.current = None;
        self.paused = false;
        desktop::restore_static_wallpaper();
    }

    fn set_paused(&mut self, paused: bool) {
        for p in self.hosts.iter().filter_map(|h| h.mpv.as_ref()) {
            p.set_paused(paused);
        }
        if let Some((_, p)) = &self.native {
            p.set_paused(paused);
        }
        self.paused = paused && self.is_running();
    }
}

/// Still images are drawn by our own window: no video player at all.
fn build_still(path: &Path, opts: PlayOptions, parent: &Parent, monitors: &[Rect]) -> Result<Show, String> {
    let img = crate::still::load(path)?;
    let mut show = Show::default();
    for m in monitors {
        let scaled = crate::still::fit_image(&img, m.width() as u32, m.height() as u32, opts.fit);
        let result = add_host(&mut show, parent, m, false).and_then(|(hwnd, _)| desktop::set_picture(desktop::to_hwnd(hwnd), &scaled));
        if let Err(e) = result {
            show.end();
            return Err(e);
        }
    }
    Ok(show)
}

fn build_native(id: u64, path: &Path, opts: PlayOptions, parent: &Parent, monitors: &[Rect]) -> Result<Show, String> {
    let mut show = Show::default();
    let mut screens = Vec::new();
    for m in monitors {
        match add_host(&mut show, parent, m, true) {
            Ok((hwnd, layered)) => screens.push(Screen { hwnd, width: m.width() as u32, height: m.height() as u32, layered }),
            Err(e) => {
                show.end();
                return Err(e);
            }
        }
    }
    let player = NativePlayer::start(path, opts.fit, opts.sound, screens, move |why| send(Cmd::NativeLost { id, why }));
    let mut result = Err("no answer from the video thread".to_string());
    pump_until(Duration::from_secs(15), || match player.poll_ready() {
        Some(r) => {
            result = r;
            true
        }
        None => false,
    });
    show.native = Some((id, player));
    if let Err(e) = result {
        show.end();
        return Err(e);
    }
    for h in &show.hosts {
        desktop::show_video_window(h.hwnd);
    }
    Ok(show)
}

fn build_mpv(path: &Path, opts: PlayOptions, parent: &Parent, monitors: &[Rect]) -> Result<Show, String> {
    let mpv_log = crate::log::dir().map(|d| d.join("mpv.log"));
    let mut show = Show::default();
    for (i, m) in monitors.iter().enumerate() {
        // Only the first screen plays audio (otherwise it echoes) and writes the mpv log.
        let first = i == 0;
        let player = add_host(&mut show, parent, m, false).and_then(|(hwnd, layered)| {
            Player::spawn(path, opts.fit, hwnd, opts.sound && first, layered, mpv_log.as_deref().filter(|_| first))
        });
        match player {
            Ok(p) => show.hosts[i].mpv = Some(p),
            Err(e) => {
                show.end();
                return Err(e);
            }
        }
    }
    // Catch files mpv can't open instead of silently showing a black screen.
    let mut code = None;
    pump_until(Duration::from_millis(500), || {
        code = show.hosts.iter_mut().find_map(|h| h.mpv.as_mut().and_then(|p| p.exited()));
        code.is_some()
    });
    if let Some(code) = code {
        log(&format!("mpv exited early with code {code}"));
        show.end();
        return Err("This file could not be played. The format may be unsupported or the file may be damaged.".into());
    }
    Ok(show)
}

fn add_host(show: &mut Show, parent: &Parent, monitor: &Rect, hidden: bool) -> Result<(isize, bool), String> {
    let origin = desktop::window_origin(parent.hwnd);
    let (hwnd, layered) = desktop::create_host(parent, monitor.relative_to(origin), hidden)?;
    let hwnd = desktop::from_hwnd(hwnd);
    show.hosts.push(Host { hwnd, mpv: None });
    Ok((hwnd, layered))
}
