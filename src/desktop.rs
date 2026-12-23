//! Win32 plumbing: finding the window that sits behind the desktop icons, creating
//! our wallpaper windows inside it, and putting the normal wallpaper back.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::OnceLock;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{BOOL, COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, EndPaint,
    EnumDisplayMonitors, GetDC, GetStockObject, InvalidateRect, ReleaseDC, SelectObject,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLACK_BRUSH, DIB_RGB_COLORS, HBITMAP, HBRUSH, HDC,
    HMONITOR, PAINTSTRUCT, SRCCOPY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::geometry::Rect;

const CLASS: PCWSTR = w!("LiveWallpaperHost");
const RELAYOUT_TIMER: usize = 1;
/// Marks windows the built-in video player draws into.
const VIDEO_WINDOW: isize = 1;

static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

/// A still image painted by a wallpaper window: (bitmap handle, width, height).
#[derive(Clone, Copy)]
struct Picture {
    bitmap: isize,
    w: i32,
    h: i32,
}

thread_local! {
    // Wallpaper windows live on the wallpaper thread, so their pictures do too.
    static PICTURES: RefCell<HashMap<isize, Picture>> = RefCell::new(HashMap::new());
}

fn picture(hwnd: HWND) -> Option<Picture> {
    PICTURES.with(|p| p.borrow().get(&from_hwnd(hwnd)).copied())
}

/// Show a still image (already scaled to the window's size) in a wallpaper window,
/// without any video player.
pub fn set_picture(hwnd: HWND, img: &image::RgbaImage) -> Result<(), String> {
    let (w, h) = (img.width() as i32, img.height() as i32);
    unsafe {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down rows
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let screen = GetDC(None);
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let bitmap = CreateDIBSection(screen, &info, DIB_RGB_COLORS, &mut bits, None, 0);
        ReleaseDC(None, screen);
        let bitmap = bitmap.map_err(|e| format!("Could not create the picture: {}", e.message()))?;
        if bits.is_null() {
            let _ = DeleteObject(bitmap);
            return Err("Could not create the picture.".into());
        }
        // RGBA -> BGRA, straight into the bitmap's memory.
        let dst = std::slice::from_raw_parts_mut(bits as *mut u8, (w * h * 4) as usize);
        let (dst_px, _) = dst.as_chunks_mut::<4>();
        let (src_px, _) = img.as_raw().as_chunks::<4>();
        for (d, s) in dst_px.iter_mut().zip(src_px) {
            *d = [s[2], s[1], s[0], 255];
        }
        clear_picture(hwnd);
        PICTURES.with(|p| p.borrow_mut().insert(from_hwnd(hwnd), Picture { bitmap: bitmap.0 as isize, w, h }));
        let _ = InvalidateRect(hwnd, None, false);
    }
    Ok(())
}

fn clear_picture(hwnd: HWND) {
    if let Some(old) = PICTURES.with(|p| p.borrow_mut().remove(&from_hwnd(hwnd))) {
        unsafe {
            let _ = DeleteObject(HBITMAP(old.bitmap as *mut _));
        }
    }
}

unsafe fn paint_picture(hwnd: HWND, pic: Picture) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mem = CreateCompatibleDC(hdc);
    let old = SelectObject(mem, HBITMAP(pic.bitmap as *mut _));
    let _ = BitBlt(hdc, 0, 0, pic.w, pic.h, mem, 0, 0, SRCCOPY);
    SelectObject(mem, old);
    let _ = DeleteDC(mem);
    let _ = EndPaint(hwnd, &ps);
}

pub fn to_hwnd(h: isize) -> HWND {
    HWND(h as *mut _)
}

pub fn from_hwnd(h: HWND) -> isize {
    h.0 as isize
}

/// Where our wallpaper windows get parented.
pub struct Parent {
    pub hwnd: HWND,
    /// Windows 11 24H2+ layout: icons (`SHELLDLL_DefView`) and `WorkerW` are both
    /// children of `Progman`, and our window must be slotted between them.
    pub raised_desktop: Option<(HWND, HWND)>, // (defview, workerw)
}

/// Register the window class and create a hidden top-level window that listens for
/// screen changes (resolution, monitors plugged in) and Explorer restarts.
pub fn init() -> Result<(), String> {
    static INIT: OnceLock<Result<(), String>> = OnceLock::new();
    INIT.get_or_init(|| unsafe {
        let hinst = GetModuleHandleW(None).map_err(|e| e.to_string())?;
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: hinst.into(),
            lpszClassName: CLASS,
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err("RegisterClassW failed".into());
        }
        TASKBAR_CREATED.store(RegisterWindowMessageW(w!("TaskbarCreated")), Ordering::Relaxed);
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            CLASS,
            w!("LiveWallpaperListener"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            hinst,
            None,
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })
    .clone()
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let taskbar_created = TASKBAR_CREATED.load(Ordering::Relaxed);
    if msg == WM_DISPLAYCHANGE || (taskbar_created != 0 && msg == taskbar_created) {
        // Wait a moment for the screen/Explorer to settle, then rebuild. Repeated
        // events just restart the timer.
        SetTimer(hwnd, RELAYOUT_TIMER, 1500, None);
        return LRESULT(0);
    }
    if msg == WM_ERASEBKGND && GetWindowLongPtrW(hwnd, GWLP_USERDATA) == VIDEO_WINDOW {
        return LRESULT(1); // the built-in player covers everything
    }
    if let Some(pic) = picture(hwnd) {
        if msg == WM_ERASEBKGND {
            return LRESULT(1); // the picture covers everything
        }
        if msg == WM_PAINT {
            paint_picture(hwnd, pic);
            return LRESULT(0);
        }
    }
    if msg == WM_TIMER && wp.0 == RELAYOUT_TIMER {
        let _ = KillTimer(hwnd, RELAYOUT_TIMER);
        crate::engine::reapply();
        return LRESULT(0);
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

fn find_child(parent: Option<HWND>, after: Option<HWND>, class: PCWSTR) -> Option<HWND> {
    unsafe {
        FindWindowExW(parent.unwrap_or_default(), after.unwrap_or_default(), class, PCWSTR::null())
            .ok()
            .filter(|h| !h.is_invalid())
    }
}

/// Ask Explorer to create the `WorkerW` layer behind the icons, then find it.
/// `compat`: on the 24H2 layout, go inside Explorer's own wallpaper layer
/// (`WorkerW`) instead of slotting a layered window between it and the icons.
pub fn find_parent(compat: bool) -> Option<Parent> {
    unsafe {
        let progman = FindWindowW(w!("Progman"), PCWSTR::null()).ok().filter(|h| !h.is_invalid())?;
        let mut result = 0usize;
        // Undocumented message that makes Explorer spawn a WorkerW behind the icons.
        for (wp, lp) in [(0xD, 0x1), (0, 0)] {
            let _ = SendMessageTimeoutW(
                progman,
                0x052C,
                WPARAM(wp),
                LPARAM(lp),
                SMTO_NORMAL,
                1000,
                Some(&mut result),
            );
        }

        // Windows 11 24H2 and newer.
        if let Some(workerw) = find_child(Some(progman), None, w!("WorkerW")) {
            if let Some(defview) = find_child(Some(progman), None, w!("SHELLDLL_DefView")) {
                if compat {
                    crate::log::log("desktop layout: 24H2, compatibility mode (inside WorkerW)");
                    return Some(Parent { hwnd: workerw, raised_desktop: None });
                }
                crate::log::log("desktop layout: 24H2, standard mode (layered, below icons)");
                return Some(Parent { hwnd: progman, raised_desktop: Some((defview, workerw)) });
            }
        }

        // Classic layout (Windows 10 / 11 before 24H2): the WorkerW right after the
        // top-level window that holds SHELLDLL_DefView.
        let mut found = HWND::default();
        let _ = EnumWindows(Some(enum_toplevel), LPARAM(&mut found as *mut HWND as isize));
        if !found.is_invalid() {
            crate::log::log("desktop layout: classic (WorkerW behind icons)");
            return Some(Parent { hwnd: found, raised_desktop: None });
        }
        crate::log::log("desktop layout: unknown, falling back to Progman");
        Some(Parent { hwnd: progman, raised_desktop: None })
    }
}

unsafe extern "system" fn enum_toplevel(hwnd: HWND, lp: LPARAM) -> BOOL {
    if find_child(Some(hwnd), None, w!("SHELLDLL_DefView")).is_some() {
        if let Some(workerw) = find_child(None, Some(hwnd), w!("WorkerW")) {
            *(lp.0 as *mut HWND) = workerw;
            return BOOL(0);
        }
    }
    BOOL(1)
}

/// Screen-space top-left of a window.
pub fn window_origin(hwnd: HWND) -> (i32, i32) {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(hwnd, &mut r);
    }
    (r.left, r.top)
}

/// Every monitor's rectangle in virtual-screen coordinates (physical pixels).
pub fn monitors() -> Vec<Rect> {
    unsafe extern "system" fn cb(_: HMONITOR, _: HDC, r: *mut RECT, lp: LPARAM) -> BOOL {
        let v = &mut *(lp.0 as *mut Vec<Rect>);
        let r = &*r;
        v.push(Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom });
        BOOL(1)
    }
    let mut v: Vec<Rect> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(cb), LPARAM(&mut v as *mut _ as isize));
    }
    if v.is_empty() {
        unsafe {
            let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
            v.push(Rect {
                left: x,
                top: y,
                right: x + GetSystemMetrics(SM_CXVIRTUALSCREEN),
                bottom: y + GetSystemMetrics(SM_CYVIRTUALSCREEN),
            });
        }
    }
    v
}

/// Create one black wallpaper window covering `r` (in the parent's coordinates).
/// Also returns whether it is a layered window. With `hidden` it stays invisible
/// until [`show_video_window`], so nobody sees it before the first video frame.
pub fn create_host(parent: &Parent, r: Rect, hidden: bool) -> Result<(HWND, bool), String> {
    unsafe {
        let hinst = GetModuleHandleW(None).map_err(|e| e.to_string())?;
        let create = |ex: WINDOW_EX_STYLE| {
            CreateWindowExW(
                ex,
                CLASS,
                w!(""),
                WS_CHILD | WS_CLIPSIBLINGS | WS_CLIPCHILDREN | if hidden { WINDOW_STYLE(0) } else { WS_VISIBLE },
                r.left,
                r.top,
                r.width(),
                r.height(),
                parent.hwnd,
                None,
                hinst,
                None,
            )
        };
        // The 24H2 desktop wants a layered child window. If Windows refuses that,
        // a plain child window still works on most builds, so try it before giving up.
        let hwnd = match parent.raised_desktop {
            Some(_) => create(WS_EX_NOACTIVATE | WS_EX_LAYERED).or_else(|e| {
                crate::log::log(&format!("layered window refused ({}), using a plain one", e.message()));
                create(WS_EX_NOACTIVATE)
            }),
            None => create(WS_EX_NOACTIVATE),
        }
        .map_err(|e| {
            let layout = if parent.raised_desktop.is_some() { "new (24H2)" } else { "classic" };
            format!("Could not create the wallpaper window ({layout} desktop layout): {}", e.message())
        })?;

        if let Some((defview, workerw)) = parent.raised_desktop {
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
            // Icons on top, then us, then Explorer's own wallpaper layer.
            let _ = SetWindowPos(hwnd, defview, 0, 0, 0, 0, flags);
            let _ = SetWindowPos(workerw, hwnd, 0, 0, 0, 0, flags);
        }
        let layered = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_LAYERED.0 != 0;
        Ok((hwnd, layered))
    }
}

pub fn show_video_window(hwnd: isize) {
    let hwnd = to_hwnd(hwnd);
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, VIDEO_WINDOW);
        let _ = ShowWindow(hwnd, SW_SHOWNA);
    }
}

pub fn destroy(hwnd: HWND) {
    clear_picture(hwnd);
    unsafe {
        if IsWindow(hwnd).as_bool() {
            let _ = DestroyWindow(hwnd);
        }
    }
}

/// Re-set the current static wallpaper so Explorer repaints over where ours was.
pub fn restore_static_wallpaper() {
    let mut buf = [0u16; 1024];
    unsafe {
        if SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf.len() as u32,
            Some(buf.as_mut_ptr() as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
        {
            let _ = SystemParametersInfoW(
                SPI_SETDESKWALLPAPER,
                0,
                Some(buf.as_mut_ptr() as *mut _),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            );
        }
    }
}

pub fn show_window(hwnd: isize) {
    let h = to_hwnd(hwnd);
    unsafe {
        let _ = ShowWindow(h, SW_SHOW);
        let _ = ShowWindow(h, SW_RESTORE);
        let _ = SetForegroundWindow(h);
    }
    refresh_frame(hwnd);
}

/// Keep our borderless app window truly borderless.
///
/// winit keeps the title-bar styles on undecorated windows and hides them by
/// answering `WM_NCCALCSIZE`; on some Windows 10 setups that answer comes too late
/// and a white title-bar strip stays, pushing the interface down. A subclass that
/// always answers "no frame at all", plus a forced frame recalculation, fixes it.
pub fn make_borderless(hwnd: isize) {
    use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};

    unsafe extern "system" fn no_frame(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
        if msg == WM_NCCALCSIZE && wp.0 != 0 {
            // Client area = whole window: no caption, no borders.
            return LRESULT(0);
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }

    unsafe {
        if !SetWindowSubclass(to_hwnd(hwnd), Some(no_frame), 1, 0).as_bool() {
            crate::log::log("could not subclass the app window for borderless mode");
        }
    }
    refresh_frame(hwnd);
}

/// Ask Windows to recompute the window frame (sends WM_NCCALCSIZE again).
fn refresh_frame(hwnd: isize) {
    unsafe {
        let _ = SetWindowPos(
            to_hwnd(hwnd),
            None,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE,
        );
    }
}

/// Whether Explorer's desktop exists yet (it may not right after signing in).
pub fn is_ready() -> bool {
    unsafe { FindWindowW(w!("Progman"), PCWSTR::null()).is_ok_and(|h| !h.is_invalid()) }
}
