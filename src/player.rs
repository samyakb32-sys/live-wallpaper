//! Runs `mpv.exe` inside one of our wallpaper windows.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::fit::FitMode;

const IMAGE_EXTS: &[&str] = &["jpg", "jpeg", "png", "bmp", "webp", "tif", "tiff", "jfif", "avif"];

/// File types offered in the "choose file" dialog.
pub const PICKER_EXTS: &[&str] = &[
    "mp4", "mkv", "webm", "mov", "avi", "wmv", "m4v", "gif", "jpg", "jpeg", "png", "bmp", "webp",
    "tif", "tiff", "jfif", "avif",
];

/// Whether `path` looks like a video or image we can use as a wallpaper.
pub fn is_wallpaper_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| PICKER_EXTS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

/// Every video and image inside `dir`, including sub-folders (up to a few levels
/// deep), sorted by path. Hidden files and folders are skipped.
pub fn find_wallpapers(dir: &Path) -> Vec<PathBuf> {
    const MAX_DEPTH: usize = 6;
    const MAX_FILES: usize = 5000;
    let mut found = Vec::new();
    let mut stack = vec![(dir.to_path_buf(), 0usize)];
    while let Some((d, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let hidden = path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with('.'));
            if hidden {
                continue;
            }
            match entry.file_type() {
                Ok(t) if t.is_dir() && depth < MAX_DEPTH => stack.push((path, depth + 1)),
                Ok(t) if t.is_file() && is_wallpaper_file(&path) => found.push(path),
                _ => {}
            }
            if found.len() >= MAX_FILES {
                break;
            }
        }
    }
    found.sort();
    found
}

pub fn is_image(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| IMAGE_EXTS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

/// Full mpv command line for playing `path` inside window `wid`, with or without its
/// audio. `layered`: the window is the layered kind the Windows 11 24H2 desktop needs.
pub fn mpv_args(path: &Path, fit: FitMode, wid: isize, ipc_name: &str, sound: bool, layered: bool) -> Vec<OsString> {
    let mut args: Vec<OsString> = [
        "--no-config",
        "--loop-file=inf",
        "--no-osc",
        "--osd-level=0",
        "--no-input-default-bindings",
        "--input-cursor=no",
        "--cursor-autohide=no",
        "--hwdec=auto-safe",
        "--really-quiet",
        "--terminal=no",
        // Light: the classic renderer with its fast scaling profile, and nothing we
        // never show (subtitles, stats, web streams).
        "--vo=gpu",
        "--profile=fast",
        "--sid=no",
        "--sub-auto=no",
        "--audio-file-auto=no",
        "--ytdl=no",
        "--load-stats-overlay=no",
        // It's a wallpaper, not a movie: don't keep the screen awake or block sleep.
        "--stop-screensaver=no",
        // Smooth: keep ~10 s of video in memory (capped at 64 MiB) instead of mpv's
        // ~1 s default for local files, so a busy disk while an app opens can't
        // starve playback. Normal priority, so a CPU spike doesn't freeze it.
        "--cache=yes",
        "--cache-secs=10",
        "--demuxer-readahead-secs=10",
        "--demuxer-max-bytes=64MiB",
        "--demuxer-max-back-bytes=0",
    ]
    .iter()
    .map(OsString::from)
    .collect();

    args.push(if sound { "--volume=100" } else { "--no-audio" }.into());
    if layered {
        // Classic (bit-blt) presentation: the flip model renders black inside layered
        // windows. Only used there, since it costs an extra copy per frame.
        args.push("--d3d11-flip=no".into());
    }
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

/// Whether an `mpv --list-options` listing contains `--name`.
pub fn listing_has_option(listing: &str, name: &str) -> bool {
    let flag = format!("--{name}");
    listing.lines().any(|l| l.split_whitespace().next() == Some(flag.as_str()))
}

/// mpv options that save a single frame of `path` as a PNG into `out_dir`.
pub fn thumbnail_args(path: &Path, out_dir: &Path) -> Vec<OsString> {
    let mut args: Vec<OsString> = [
        "--no-config",
        "--no-audio",
        "--hwdec=no",
        "--start=15%",
        "--frames=1",
        "--vo=image",
        "--vo-image-format=png",
        "--really-quiet",
        "--terminal=no",
        "--stop-screensaver=no",
    ]
    .iter()
    .map(OsString::from)
    .collect();
    let mut outdir = OsString::from("--vo-image-outdir=");
    outdir.push(out_dir.as_os_str());
    args.push(outdir);
    args.push("--".into());
    args.push(path.as_os_str().to_owned());
    args
}

/// Find the mpv executable: next to our exe, in an `mpv` sub-folder, or on PATH.
pub fn find_mpv() -> Option<PathBuf> {
    let name = format!("mpv{}", std::env::consts::EXE_SUFFIX);
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_owned)) {
        dirs.push(dir.join("mpv"));
        dirs.insert(0, dir);
    }
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    dirs.into_iter().map(|d| d.join(&name)).find(|p| p.is_file())
}

/// Hide the console window of a helper process on Windows.
pub fn no_window(cmd: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

#[cfg(windows)]
pub use self::win::{mpv_has_option, Player};

#[cfg(windows)]
mod win {
    use std::io::Write;
    use std::os::windows::io::AsRawHandle;
    use std::path::Path;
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

    pub struct Player {
        child: Child,
        pipe: String,
    }

    impl Player {
        pub fn spawn(
            path: &Path,
            fit: FitMode,
            wid: isize,
            sound: bool,
            layered: bool,
            log_file: Option<&Path>,
        ) -> Result<Self, String> {
            // The old wallpaper stays up until the new one runs, so names must not repeat.
            static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let pipe = format!(r"\\.\pipe\live-wallpaper-{}-{n}", std::process::id());
            let mpv = super::find_mpv().ok_or(
                "mpv.exe was not found. Keep mpv.exe in the same folder as live-wallpaper.exe.",
            )?;
            let mut args = super::mpv_args(path, fit, wid, &pipe, sound, layered);
            // Don't announce the wallpaper to Windows as playing media (the "Now playing"
            // session that media widgets such as Hitodama read). Only newer mpv builds
            // know this option, and an unknown option would stop mpv, so ask first.
            if mpv_has_option(&mpv, "media-controls") {
                args.insert(args.len() - 2, "--media-controls=no".into());
            }
            if let Some(log) = log_file {
                // Options must come before the "--" that precedes the file name.
                let mut opt = std::ffi::OsString::from("--log-file=");
                opt.push(log.as_os_str());
                args.insert(args.len() - 2, opt);
            }
            crate::log::log(&format!("mpv: {} (window {wid}, sound {sound})", mpv.display()));
            let child = super::no_window(&mut Command::new(&mpv))
                .args(args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("Could not start mpv ({}): {e}", mpv.display()))?;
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

    /// Whether this mpv build understands `--name` (its option list is read once).
    pub fn mpv_has_option(mpv: &Path, name: &str) -> bool {
        static LISTING: OnceLock<String> = OnceLock::new();
        super::listing_has_option(LISTING.get_or_init(|| list_options(mpv).unwrap_or_default()), name)
    }

    /// Ask mpv for its options, but never wait long: if mpv can't run here, nothing
    /// else may hang because of it.
    fn list_options(mpv: &Path) -> Option<String> {
        let mut child = super::no_window(&mut Command::new(mpv))
            .args(["--no-config", "--list-options"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut out = child.stdout.take()?;
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut text = Vec::new();
            let _ = std::io::Read::read_to_end(&mut out, &mut text);
            let _ = tx.send(text);
        });
        let text = rx.recv_timeout(std::time::Duration::from_secs(5));
        let _ = child.kill();
        let _ = child.wait();
        text.ok().map(|t| String::from_utf8_lossy(&t).into_owned())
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
        let a = mpv_args(&p, FitMode::Fill, 1234, r"\\.\pipe\x", false, false);
        let s: Vec<String> = a.iter().map(|o| o.to_string_lossy().into_owned()).collect();
        assert!(s.contains(&"--wid=1234".to_string()));
        assert!(s.contains(&"--panscan=1.0".to_string()));
        assert!(s.contains(&"--loop-file=inf".to_string()));
        assert!(s.contains(&"--no-audio".to_string()), "silent by default");
        assert!(!s.contains(&"--d3d11-flip=no".to_string()), "only for layered windows");
        assert!(!s.iter().any(|x| x.starts_with("--priority")), "normal priority, so it never stalls");
        for opt in ["--profile=fast", "--cache=yes", "--demuxer-readahead-secs=10", "--demuxer-max-bytes=64MiB"] {
            assert!(s.contains(&opt.to_string()), "{opt}");
        }
        assert!(!s.iter().any(|x| x.starts_with("--image-display-duration")));
        // The file comes last, after `--`, so names starting with '-' are safe.
        assert_eq!(&s[s.len() - 2..], &["--".to_string(), "rain.mp4".to_string()]);
    }

    #[test]
    fn finds_wallpapers_in_folder_and_subfolders() {
        let root = std::env::temp_dir().join(format!("lw-scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("nature/rain")).unwrap();
        std::fs::create_dir_all(root.join(".hidden")).unwrap();
        for f in ["b.MP4", "a.png", "notes.txt", "nature/rain/storm.webm", ".hidden/x.mp4", "nature/.y.jpg"] {
            std::fs::write(root.join(f), b"x").unwrap();
        }
        let found: Vec<String> = find_wallpapers(&root)
            .iter()
            .map(|p| p.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/"))
            .collect();
        assert_eq!(found, vec!["a.png", "b.MP4", "nature/rain/storm.webm"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn sound_keeps_the_audio_track() {
        let a = mpv_args(Path::new("rain.mp4"), FitMode::Fill, 1, "p", true, true);
        let s: Vec<String> = a.iter().map(|o| o.to_string_lossy().into_owned()).collect();
        assert!(!s.contains(&"--no-audio".to_string()));
        assert!(s.contains(&"--volume=100".to_string()));
        assert!(s.contains(&"--d3d11-flip=no".to_string()), "layered window");
    }

    #[test]
    fn wallpaper_never_keeps_the_screen_awake() {
        let a = mpv_args(Path::new("rain.mp4"), FitMode::Fill, 1, "p", false, false);
        assert!(a.iter().any(|o| o == "--stop-screensaver=no"));
    }

    #[test]
    fn reads_options_from_mpv_listing() {
        let listing = "Options:\n\n --media-controls                 Choices: yes player no (default: player)\n --stop-screensaver               Choices: no yes always (default: yes)\n";
        assert!(listing_has_option(listing, "media-controls"));
        assert!(listing_has_option(listing, "stop-screensaver"));
        assert!(!listing_has_option(listing, "media"), "whole names only");
        assert!(!listing_has_option("", "media-controls"));
    }

    #[test]
    fn thumbnail_args_write_one_png() {
        let a = thumbnail_args(Path::new("v.mp4"), Path::new("/tmp/out"));
        let s: Vec<String> = a.iter().map(|o| o.to_string_lossy().into_owned()).collect();
        assert!(s.contains(&"--frames=1".to_string()));
        assert!(s.contains(&"--vo-image-outdir=/tmp/out".to_string()));
        assert_eq!(s.last().unwrap(), "v.mp4");
    }

    #[test]
    fn image_args_stay_forever() {
        let a = mpv_args(Path::new("sky.png"), FitMode::Fit, 1, "p", false, false);
        let s: Vec<String> = a.iter().map(|o| o.to_string_lossy().into_owned()).collect();
        assert!(s.contains(&"--image-display-duration=inf".to_string()));
        assert!(s.contains(&"--panscan=0".to_string()));
    }
}
