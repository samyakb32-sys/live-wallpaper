//! Runs `mpv.exe` inside one of our wallpaper windows.

use std::ffi::OsString;
use std::path::Path;

use crate::fit::FitMode;

const IMAGE_EXTS: &[&str] = &["jpg", "jpeg", "png", "bmp", "webp", "tif", "tiff", "jfif", "avif"];

/// File types offered in the "choose file" dialog.
pub const PICKER_EXTS: &[&str] = &[
    "mp4", "mkv", "webm", "mov", "avi", "wmv", "m4v", "gif", "jpg", "jpeg", "png", "bmp", "webp",
    "tif", "tiff", "jfif", "avif",
];

pub fn is_image(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| IMAGE_EXTS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

/// Full mpv command line for playing `path` inside window `wid`.
pub fn mpv_args(path: &Path, fit: FitMode, wid: isize, ipc_name: &str) -> Vec<OsString> {
    let mut args: Vec<OsString> = [
        "--no-config",
        "--loop-file=inf",
        "--no-audio",
        "--no-osc",
        "--osd-level=0",
        "--no-input-default-bindings",
        "--input-cursor=no",
        "--cursor-autohide=no",
        "--hwdec=auto-safe",
        "--really-quiet",
        "--terminal=no",
        "--background-color=#000000",
    ]
    .iter()
    .map(OsString::from)
    .collect();

    if is_image(path) {
        args.push("--image-display-duration=inf".into());
    }
    args.extend(fit.mpv_args().iter().map(OsString::from));
    args.push(format!("--wid={wid}").into());
    args.push(format!("--input-ipc-server={ipc_name}").into());
    args.push("--".into());
    args.push(path.as_os_str().to_owned());
    args
}

#[cfg(windows)]
pub use self::win::Player;

#[cfg(windows)]
mod win {
    use std::io::Write;
    use std::os::windows::io::AsRawHandle;
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};
    use std::sync::OnceLock;

    use windows::core::PCWSTR;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    use crate::fit::FitMode;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    pub struct Player {
        child: Child,
        pipe: String,
    }

    impl Player {
        pub fn spawn(path: &Path, fit: FitMode, wid: isize, index: usize) -> Result<Self, String> {
            let pipe = format!(r"\\.\pipe\live-wallpaper-{}-{}", std::process::id(), index);
            let mpv = find_mpv();
            let child = Command::new(&mpv)
                .args(super::mpv_args(path, fit, wid, &pipe))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .map_err(|e| {
                    if e.kind() == std::io::ErrorKind::NotFound {
                        "mpv.exe nahi mila. mpv.exe ko live-wallpaper.exe wale folder me rakho."
                            .to_string()
                    } else {
                        format!("mpv start nahi hua ({}): {e}", mpv.display())
                    }
                })?;
            kill_with_us(&child);
            Ok(Player { child, pipe })
        }

        /// `Some(code)` if mpv already quit (e.g. the file could not be opened).
        pub fn exited(&mut self) -> Option<i32> {
            self.child.try_wait().ok().flatten().map(|s| s.code().unwrap_or(-1))
        }

        pub fn set_paused(&self, paused: bool) {
            let cmd = format!("{{\"command\":[\"set_property\",\"pause\",{paused}]}}\n");
            if let Ok(mut pipe) = std::fs::OpenOptions::new().write(true).open(&self.pipe) {
                let _ = pipe.write_all(cmd.as_bytes());
            }
        }

        pub fn kill(mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    /// mpv.exe next to our exe (or in an `mpv` sub-folder), otherwise whatever is on PATH.
    fn find_mpv() -> PathBuf {
        if let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_owned)) {
            for candidate in [dir.join("mpv.exe"), dir.join("mpv").join("mpv.exe")] {
                if candidate.is_file() {
                    return candidate;
                }
            }
        }
        PathBuf::from("mpv.exe")
    }

    /// Put mpv in a job object that is killed when our process ends, so a crash
    /// never leaves an orphaned mpv running.
    fn kill_with_us(child: &Child) {
        static JOB: OnceLock<Option<isize>> = OnceLock::new();
        let job = JOB.get_or_init(|| unsafe {
            let job = CreateJobObjectW(None, PCWSTR::null()).ok()?;
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
            .ok()?;
            Some(job.0 as isize)
        });
        if let Some(job) = job {
            unsafe {
                let _ = AssignProcessToJobObject(
                    HANDLE(*job as *mut _),
                    HANDLE(child.as_raw_handle() as *mut _),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn detects_images_case_insensitively() {
        assert!(is_image(Path::new("C:/a/b.JPG")));
        assert!(is_image(Path::new("x.webp")));
        assert!(!is_image(Path::new("x.mp4")));
        assert!(!is_image(Path::new("x.gif")), "gif is animated, treat as video");
        assert!(!is_image(Path::new("noext")));
    }

    #[test]
    fn video_args_fill() {
        let p = PathBuf::from("rain.mp4");
        let a = mpv_args(&p, FitMode::Fill, 1234, r"\\.\pipe\x");
        let s: Vec<String> = a.iter().map(|o| o.to_string_lossy().into_owned()).collect();
        assert!(s.contains(&"--wid=1234".to_string()));
        assert!(s.contains(&"--panscan=1.0".to_string()));
        assert!(s.contains(&"--loop-file=inf".to_string()));
        assert!(!s.iter().any(|x| x.starts_with("--image-display-duration")));
        // The file comes last, after `--`, so names starting with '-' are safe.
        assert_eq!(&s[s.len() - 2..], &["--".to_string(), "rain.mp4".to_string()]);
    }

    #[test]
    fn image_args_stay_forever() {
        let a = mpv_args(Path::new("sky.png"), FitMode::Fit, 1, "p");
        let s: Vec<String> = a.iter().map(|o| o.to_string_lossy().into_owned()).collect();
        assert!(s.contains(&"--image-display-duration=inf".to_string()));
        assert!(s.contains(&"--panscan=0".to_string()));
    }
}
