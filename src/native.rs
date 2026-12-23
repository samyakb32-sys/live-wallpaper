//! The built-in video player: Windows' own decoder (Media Foundation) drawing
//! straight into our wallpaper windows with Direct3D 11.
//!
//! The graphics card decodes the video and scales each frame into the window's
//! back buffer, so frames never travel through normal memory and no separate
//! player process is needed. With several monitors the video is still decoded
//! only once. Formats Windows can't decode fall back to mpv (see [`crate::engine`]).
//!
//! Everything runs on one thread per wallpaper, away from the wallpaper windows'
//! message loop and from the app's interface.

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::core::{implement, s, w, Interface, BSTR, HRESULT, PCWSTR};
use windows::Win32::Foundation::{HMODULE, RECT, S_OK};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL};

use crate::desktop;
use crate::fit::FitMode;
use crate::log::log;

/// How long a file may take to show its first frame before we try mpv instead.
const START_TIMEOUT: Duration = Duration::from_secs(10);
/// Playback without any new frame for this long counts as broken.
const STALL_LIMIT: Duration = Duration::from_secs(10);

/// A wallpaper window to draw into.
#[derive(Clone, Copy, Debug)]
pub struct Screen {
    pub hwnd: isize,
    pub width: u32,
    pub height: u32,
    /// The window is the layered kind the Windows 11 24H2 desktop needs.
    pub layered: bool,
}

enum Msg {
    Pause(bool),
    Stop,
    Event(MF_MEDIA_ENGINE_EVENT, usize, u32),
}

pub struct NativePlayer {
    tx: Sender<Msg>,
    ready: Receiver<Result<(), String>>,
    thread: Option<JoinHandle<()>>,
    stopping: Arc<AtomicBool>,
}

impl NativePlayer {
    /// Start playing; [`Self::poll_ready`] tells when the first frame is up.
    /// `on_lost` is called if playback breaks later (e.g. a graphics driver reset).
    pub fn start(path: &Path, fit: FitMode, sound: bool, screens: Vec<Screen>, on_lost: impl FnOnce(String) + Send + 'static) -> Self {
        let (tx, rx) = channel();
        let (ready_tx, ready) = channel();
        let events = tx.clone();
        let stopping = Arc::new(AtomicBool::new(false));
        let stop_flag = stopping.clone();
        let path = path.to_owned();
        let thread = std::thread::Builder::new()
            .name("video".into())
            .spawn(move || {
                let mut started = false;
                let result = unsafe { play(&path, fit, sound, &screens, events, &rx, &ready_tx, &mut started, &stop_flag) };
                if let Err(e) = result {
                    if started {
                        on_lost(e);
                    } else {
                        let _ = ready_tx.send(Err(e));
                    }
                }
            })
            .ok();
        NativePlayer { tx, ready, thread, stopping }
    }

    /// `None` while still opening the file.
    pub fn poll_ready(&self) -> Option<Result<(), String>> {
        match self.ready.try_recv() {
            Ok(r) => Some(r),
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(_) => Some(Err("the video thread ended unexpectedly".into())),
        }
    }

    pub fn set_paused(&self, paused: bool) {
        let _ = self.tx.send(Msg::Pause(paused));
    }

    /// Ask the player to end. The caller keeps its windows alive (and their messages
    /// flowing) until [`Self::is_finished`], since Direct3D may still talk to them.
    pub fn request_stop(&self) {
        self.stopping.store(true, Ordering::Relaxed);
        let _ = self.tx.send(Msg::Stop);
    }

    pub fn is_finished(&self) -> bool {
        self.thread.as_ref().is_none_or(|t| t.is_finished())
    }
}

/// Forwards Media Foundation's callbacks to the video thread.
#[implement(IMFMediaEngineNotify)]
struct Notify(Sender<Msg>);

impl IMFMediaEngineNotify_Impl for Notify_Impl {
    fn EventNotify(&self, event: u32, param1: usize, param2: u32) -> windows::core::Result<()> {
        let _ = self.0.send(Msg::Event(MF_MEDIA_ENGINE_EVENT(event as i32), param1, param2));
        Ok(())
    }
}

/// The few functions we need from mfplat.dll, loaded at run time: "N" editions of
/// Windows ship without it, and the app must still start there (and use mpv).
struct MfPlat {
    create_attributes: CreateAttributes,
    create_dxgi_manager: CreateDxgiManager,
    create_file: CreateFile,
}

type Exported = unsafe extern "system" fn() -> isize;
type Startup = unsafe extern "system" fn(u32, u32) -> HRESULT;
type CreateAttributes = unsafe extern "system" fn(*mut *mut c_void, u32) -> HRESULT;
type CreateDxgiManager = unsafe extern "system" fn(*mut u32, *mut *mut c_void) -> HRESULT;
type CreateFile = unsafe extern "system" fn(MF_FILE_ACCESSMODE, MF_FILE_OPENMODE, MF_FILE_FLAGS, PCWSTR, *mut *mut c_void) -> HRESULT;

fn mfplat() -> Result<&'static MfPlat, String> {
    static MF: OnceLock<Result<MfPlat, String>> = OnceLock::new();
    MF.get_or_init(|| unsafe {
        let missing = |_| "Windows' media features are not installed".to_string();
        let dll = LoadLibraryW(w!("mfplat.dll")).map_err(missing)?;
        let find = |name| GetProcAddress(dll, name).ok_or_else(|| "mfplat.dll is incomplete".to_string());
        let startup = std::mem::transmute::<Exported, Startup>(find(s!("MFStartup"))?);
        startup(MF_VERSION, MFSTARTUP_FULL).ok().map_err(|e| format!("MFStartup: {e}"))?;
        Ok(MfPlat {
            create_attributes: std::mem::transmute::<Exported, CreateAttributes>(find(s!("MFCreateAttributes"))?),
            create_dxgi_manager: std::mem::transmute::<Exported, CreateDxgiManager>(find(s!("MFCreateDXGIDeviceManager"))?),
            create_file: std::mem::transmute::<Exported, CreateFile>(find(s!("MFCreateFile"))?),
        })
    })
    .as_ref()
    .map_err(Clone::clone)
}

/// Turn a failed Windows call into a readable message naming the step.
trait Step<T> {
    fn step(self, what: &str) -> Result<T, String>;
}

impl<T> Step<T> for windows::core::Result<T> {
    fn step(self, what: &str) -> Result<T, String> {
        self.map_err(|e| format!("{what}: {} (0x{:08X})", e.message().trim(), e.code().0))
    }
}

struct Com;

impl Drop for Com {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

/// Shuts the media engine down however the video thread ends.
struct Engine(IMFMediaEngine);

impl Drop for Engine {
    fn drop(&mut self) {
        unsafe {
            let _ = self.0.Shutdown();
        }
    }
}

/// One screen's swap chain and the size of its buffers.
struct Output {
    chain: IDXGISwapChain1,
    width: u32,
    height: u32,
}

unsafe fn create_device() -> Result<(ID3D11Device, ID3D11DeviceContext), String> {
    let create = |kind: D3D_DRIVER_TYPE| {
        let (mut device, mut context) = (None, None);
        D3D11CreateDevice(
            None,
            kind,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
        .map(|_| (device.unwrap(), context.unwrap()))
    };
    let (device, context) = match create(D3D_DRIVER_TYPE_HARDWARE) {
        Ok(d) => d,
        Err(e) => {
            log(&format!("no hardware video device ({}), using software rendering", e.message().trim()));
            create(D3D_DRIVER_TYPE_WARP).step("Direct3D device")?
        }
    };
    // Media Foundation decodes on its own threads with this same device.
    let shared: ID3D11Multithread = device.cast().step("Direct3D multithreading")?;
    let _ = shared.SetMultithreadProtected(true);
    Ok((device, context))
}

unsafe fn create_outputs(device: &ID3D11Device, screens: &[Screen]) -> Result<Vec<Output>, String> {
    let dxgi: IDXGIDevice1 = device.cast().step("DXGI device")?;
    let factory: IDXGIFactory2 = dxgi.GetAdapter().and_then(|a| a.GetParent()).step("DXGI factory")?;
    screens
        .iter()
        .map(|&screen| {
            let desc = |effect, buffers| DXGI_SWAP_CHAIN_DESC1 {
                Width: screen.width,
                Height: screen.height,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: buffers,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: effect,
                ..Default::default()
            };
            let hwnd = desktop::to_hwnd(screen.hwnd);
            // The flip model hands frames to the desktop without copying, but doesn't
            // show inside layered windows, so those use the classic copy.
            let desc = if screen.layered { desc(DXGI_SWAP_EFFECT_DISCARD, 1) } else { desc(DXGI_SWAP_EFFECT_FLIP_DISCARD, 2) };
            let chain = factory.CreateSwapChainForHwnd(device, hwnd, &desc, None, None).step("swap chain")?;
            let _ = factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER | DXGI_MWA_NO_WINDOW_CHANGES);
            Ok(Output { chain, width: screen.width, height: screen.height })
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
unsafe fn play(
    path: &Path,
    fit: FitMode,
    sound: bool,
    screens: &[Screen],
    events: Sender<Msg>,
    rx: &Receiver<Msg>,
    ready: &Sender<Result<(), String>>,
    started: &mut bool,
    stopping: &Arc<AtomicBool>,
) -> Result<(), String> {
    CoInitializeEx(None, COINIT_MULTITHREADED).ok().step("COM")?;
    let _com = Com;
    let mf = mfplat()?;
    // This thread does very little work per frame; keeping it slightly ahead of
    // normal programs stops the picture from stuttering while an app is starting.
    let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);

    let (device, context) = create_device()?;
    let mut outputs = create_outputs(&device, screens)?;

    let (mut token, mut raw) = (0u32, std::ptr::null_mut());
    (mf.create_dxgi_manager)(&mut token, &mut raw).ok().step("DXGI manager")?;
    let manager = IMFDXGIDeviceManager::from_raw(raw);
    manager.ResetDevice(&device, token).step("DXGI manager reset")?;

    let mut raw = std::ptr::null_mut();
    (mf.create_attributes)(&mut raw, 3).ok().step("attributes")?;
    let attributes = IMFAttributes::from_raw(raw);
    let notify: IMFMediaEngineNotify = Notify(events).into();
    attributes.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &notify).step("callback")?;
    attributes.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &manager).step("video device")?;
    attributes.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32).step("video format")?;

    let factory: IMFMediaEngineClassFactory =
        CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER).step("media engine factory")?;
    // Forced mute also keeps silent wallpapers out of the volume mixer.
    let flags = if sound { 0 } else { MF_MEDIA_ENGINE_FORCEMUTE.0 as u32 };
    let engine = Engine(factory.CreateInstance(flags, &attributes).step("media engine")?);
    let engine = &engine.0;

    // Open the file ourselves rather than as a URL, so names with # or % work.
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut raw = std::ptr::null_mut();
    (mf.create_file)(MF_ACCESSMODE_READ, MF_OPENMODE_FAIL_IF_NOT_EXIST, MF_FILEFLAGS_NONE, PCWSTR(wide.as_ptr()), &mut raw)
        .ok()
        .step("open file")?;
    let stream = IMFByteStream::from_raw(raw);
    engine.SetLoop(true).step("loop")?;
    engine.SetAutoPlay(true).step("autoplay")?;
    // The name only tells Windows the file type.
    let ext = path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
    engine
        .cast::<IMFMediaEngineEx>()
        .and_then(|ex| ex.SetSourceFromByteStream(&stream, &BSTR::from(format!("wallpaper.{ext}"))))
        .step("open video")?;

    let opened = Instant::now();
    let mut size = (0, 0);
    let mut paused = false;
    let mut wait = Duration::ZERO;
    let mut frame_time = Duration::from_millis(33);
    let mut last_pts = 0i64;
    let mut stalled = Duration::ZERO;
    let mut last_loop = Instant::now();
    let mut frames = 0u32;
    let mut report_at = None;

    loop {
        // While paused there is nothing to do until the next message.
        let msg = if paused && *started { rx.recv().map_err(|_| RecvTimeoutError::Disconnected) } else { rx.recv_timeout(wait) };
        wait = Duration::ZERO;
        match msg {
            Ok(Msg::Stop) | Err(RecvTimeoutError::Disconnected) => return Ok(()),
            Ok(Msg::Pause(p)) => {
                paused = p;
                stalled = Duration::ZERO;
                let _ = if p { engine.Pause() } else { engine.Play() };
                continue;
            }
            Ok(Msg::Event(MF_MEDIA_ENGINE_EVENT_ERROR, code, hr)) => {
                return Err(format!("Windows can't play this file (error {code}, 0x{hr:08X})"));
            }
            Ok(Msg::Event(MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA, ..)) => {
                if !engine.HasVideo().as_bool() {
                    return Err("Windows found no video it can decode in this file".into());
                }
                continue;
            }
            Ok(Msg::Event(..)) => continue,
            Err(RecvTimeoutError::Timeout) => {}
        }
        let since_last = last_loop.elapsed().min(Duration::from_millis(500)); // sleeping PC: don't count
        last_loop = Instant::now();

        // S_OK: a new frame is due. S_FALSE: not yet. (The safe wrapper hides which.)
        let mut pts = 0i64;
        let tick = (Interface::vtable(engine).OnVideoStreamTick)(Interface::as_raw(engine), &mut pts);
        if tick != S_OK {
            if !*started && opened.elapsed() > START_TIMEOUT {
                return Err("the video took too long to start".into());
            }
            stalled += since_last;
            if *started && stalled > STALL_LIMIT {
                return Err("the video stopped moving".into());
            }
            next_refresh();
            continue;
        }
        stalled = Duration::ZERO;

        if size == (0, 0) {
            let (mut aw, mut ah) = (0, 0);
            engine.GetNativeVideoSize(Some(&mut size.0), Some(&mut size.1)).step("video size")?;
            // Videos with non-square pixels: use the shape they are meant to be shown in.
            if engine.GetVideoAspectRatio(Some(&mut aw), Some(&mut ah)).is_ok() && aw > 0 && ah > 0 {
                size.0 = (size.1 as u64 * aw as u64 / ah as u64).max(1) as u32;
            }
            if fit == FitMode::Stretch {
                // Media Foundation always keeps the video's shape. So draw into buffers
                // of that shape and let the swap chain stretch them over the window.
                for out in &mut outputs {
                    out.height = (out.width as u64 * size.1 as u64 / size.0 as u64).clamp(1, 16384) as u32;
                    out.chain.ResizeBuffers(0, out.width, out.height, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0)).step("stretch")?;
                }
            }
        }
        for out in &outputs {
            draw(engine, &device, &context, out, fit, size)?;
        }
        frames += 1;
        if report_at.is_some_and(|(at, _)| Instant::now() >= at) {
            let (_, since) = report_at.take().unwrap();
            log(&format!("playing smoothly? {:.1} frames per second shown, video has {:.1}", frames as f64 / Instant::now().duration_since(since).as_secs_f64(), 1.0 / frame_time.as_secs_f64()));
        }

        if !*started {
            *started = true;
            frames = 0;
            report_at = Some((Instant::now() + Duration::from_secs(5), Instant::now()));
            log(&format!("built-in player: {}x{} video on {} screen(s), first frame after {} ms", size.0, size.1, outputs.len(), opened.elapsed().as_millis()));
            let _ = ready.send(Ok(()));
            keep_file_in_cache(path.to_owned(), stopping.clone());
        }

        // Sleep through most of the time until the next frame, then follow the
        // screen's refresh: fewer wake-ups than polling, without late frames.
        let delta = pts - last_pts;
        if delta > 0 && delta < 2_000_000 {
            frame_time = Duration::from_nanos(delta as u64 * 100);
        }
        last_pts = pts;
        wait = frame_time.mul_f32(0.55);
    }
}

unsafe fn draw(engine: &IMFMediaEngine, device: &ID3D11Device, context: &ID3D11DeviceContext, out: &Output, fit: FitMode, video: (u32, u32)) -> Result<(), String> {
    let target: ID3D11Texture2D = out.chain.GetBuffer(0).step("back buffer")?;
    let layout = fit.layout(video, (out.width, out.height));
    let dst = RECT { left: layout.dst[0], top: layout.dst[1], right: layout.dst[2], bottom: layout.dst[3] };
    if layout.dst != [0, 0, out.width as i32, out.height as i32] {
        // Black bars around a video that doesn't fill the screen.
        let mut view = None;
        device.CreateRenderTargetView(&target, None, Some(&mut view)).step("black bars")?;
        if let Some(view) = view {
            context.ClearRenderTargetView(&view, &[0.0, 0.0, 0.0, 1.0]);
        }
    }
    let [left, top, right, bottom] = layout.src;
    let src = MFVideoNormalizedRect { left, top, right, bottom };
    engine.TransferVideoFrame(&target, Some(&src), &dst, Some(&MFARGB { rgbAlpha: 255, ..Default::default() })).step("draw frame")?;
    out.chain.Present(0, DXGI_PRESENT(0)).ok().step("show frame")
}

/// Wait for the desktop's next refresh.
fn next_refresh() {
    let start = Instant::now();
    let ok = unsafe { DwmFlush() }.is_ok();
    // Without a running compositor (or with the screen off) it returns at once.
    if !ok || start.elapsed() < Duration::from_millis(1) {
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Read a short video through once so Windows keeps it in its file cache: later
/// loops then need no disk access, and a busy hard disk can't interrupt them. The
/// cache is spare memory that Windows takes back whenever programs need it.
fn keep_file_in_cache(path: PathBuf, stopping: Arc<AtomicBool>) {
    use std::io::Read;
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(u64::MAX);
    let mut mem = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    let free = unsafe { GlobalMemoryStatusEx(&mut mem) }.map(|_| mem.ullAvailPhys).unwrap_or(0);
    if size > 512 << 20 || size > free / 4 {
        return;
    }
    let _ = std::thread::Builder::new().name("file cache".into()).stack_size(128 << 10).spawn(move || {
        let Ok(mut file) = std::fs::File::open(path) else {
            return;
        };
        let mut buf = vec![0u8; 256 << 10];
        while !stopping.load(Ordering::Relaxed) && file.read(&mut buf).is_ok_and(|n| n > 0) {
            std::thread::sleep(Duration::from_millis(2)); // stay out of everyone's way
        }
    });
}
