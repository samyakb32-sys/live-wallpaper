**Live Wallpaper** sets a looping video or a still image as your Windows 10/11 desktop wallpaper. It plays behind your desktop icons and fits every screen automatically.

## Download

- **[LiveWallpaper-Setup.exe](https://github.com/samyakb32-sys/live-wallpaper/releases/latest/download/LiveWallpaper-Setup.exe)** (recommended): installs the app with Start menu and desktop shortcuts, and an uninstaller in Windows Settings → Apps. No admin password needed.
- **LiveWallpaper-windows-x64.zip** (portable): unzip it, keep `live-wallpaper.exe` and `mpv.exe` in the same folder, and run `live-wallpaper.exe`.

If Windows SmartScreen says "Windows protected your PC", click **More info → Run anyway**. The app is not code-signed.

## New in 0.2.0

- **New built-in video player.** Videos are decoded by Windows itself (Media Foundation, on the graphics card) and drawn straight onto the desktop with Direct3D 11. No separate player process, and with several monitors the video is decoded only once.
- mpv is still included, for formats Windows can't play (such as some WebM and GIF files). You can also choose it in **Settings → Video player**.
- **Much less memory in the tray.** Closing the window now unloads it completely.
- Switching wallpapers no longer flashes black.
- If the graphics driver restarts, the wallpaper comes back by itself.
- Fixed: a black wallpaper and an error about `vulkan-1.dll` on PCs with older graphics drivers.
- Fixed: at sign-in, the wallpaper waits until the desktop is ready.

## Features

- Video (MP4, MKV, WebM, MOV, GIF…) or image wallpapers behind your desktop icons.
- **Fill / Fit / Stretch** on every monitor; it re-fits itself when the resolution or monitors change.
- Library with thumbnails. Add single files, **whole folders**, or drag and drop them onto the window.
- Optional wallpaper sound (off by default), pause/resume, tray icon, Start with Windows.
- Light on resources: images need no video player, videos are decoded by the graphics card, and in the tray only the wallpaper itself stays loaded.
- A true wallpaper: it doesn't show up as "Now playing" media and doesn't keep your screen awake.
- Works on the classic desktop (Windows 10, Windows 11 21H2–23H2) and the Windows 11 24H2+ desktop. If the wallpaper stays black, try **Settings → Desktop layer → Compatibility**.

Made by Samyak Bhadke. Includes [mpv](https://mpv.io) and the [Vulkan loader](https://github.com/KhronosGroup/Vulkan-Loader), separate programs under their own licenses.
