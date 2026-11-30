//! Embed the app icon and version info into the Windows .exe, so Explorer, the
//! Start menu, the taskbar and "Apps & features" all show the Live Wallpaper logo.

fn main() {
    println!("cargo:rerun-if-changed=assets/app.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/app.ico")
        .set("ProductName", "Live Wallpaper")
        .set("FileDescription", "Live Wallpaper")
        .set("CompanyName", "Live Wallpaper")
        .set("LegalCopyright", "Live Wallpaper contributors");
    if let Err(e) = res.compile() {
        // A missing resource compiler only costs us the icon, not the build.
        println!("cargo:warning=could not embed the app icon: {e}");
    }
}
