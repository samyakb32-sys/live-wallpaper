# Live Wallpaper (Windows 10/11)

Ek chhota sa Rust app jo aapke desktop par **live wallpaper** lagata hai: chalta hua video ya ek still image. Video **apne aap screen me fit** ho jata hai, har monitor par alag se. Desktop icons upar hi rehte hain aur kaam karte rehte hain.

A tiny Rust app that sets a looping video or a still image as your Windows desktop wallpaper, automatically fitted to every screen.

![Library](docs/library.png)

## Download

**[⬇ LiveWallpaper-Setup.exe](https://github.com/samyakb32-sys/live-wallpaper/releases/latest/download/LiveWallpaper-Setup.exe)** (hamesha sabse naya version), ya saari files [Releases](https://github.com/samyakb32-sys/live-wallpaper/releases/latest) page pe.

Naya version publish karna: GitHub pe **Actions → Build Windows app → Run workflow**, **publish** tick karo, **Run workflow** dabao. Version `Cargo.toml` se liya jaata hai, aur usi version ko dobara publish karne par uski files badal jaati hain.

## Install

**Installer (recommended):** `LiveWallpaper-Setup-<version>.exe` download karke chalao. Yeh app ko install karta hai, **Start menu** aur **Desktop** pe shortcut lagata hai, aur Windows Settings → Apps me uninstall ka option deta hai. Admin password nahi maangta (sirf aapke user ke liye install hota hai).

**Portable zip:** `LiveWallpaper-windows-x64.zip` unzip karo, `live-wallpaper.exe` aur `mpv.exe` ko ek hi folder me rakho, aur `live-wallpaper.exe` chalao. Isme Start menu shortcut nahi banta.

Dono file GitHub ke **Actions** tab me sabse naye green build ke neeche milti hain (aur Releases me, agar release bani ho).

**+ Add wallpaper** dabao aur ek ya zyada files chuno. Library me kisi bhi card par click karo, wallpaper turant lag jayega. Window band (✕) karne par app band nahi hota, **tray** (ghadi ke paas, `^` me) me chalta rehta hai.

Windows SmartScreen "unknown publisher" bole toh **More info → Run anyway** dabao (app signed nahi hai).

## Fit modes

| Mode | Kya karta hai |
| --- | --- |
| **Fill** (default) | Poori screen dhak leta hai, jo kinare bahar jaate hain woh crop ho jaate hain. Koi kaali patti nahi. |
| **Fit** | Poora video dikhta hai. Aspect ratio alag ho toh side ya upar-neeche kaali patti aati hai. |
| **Stretch** | Video ko screen ke size me kheench deta hai (thoda tedha dikh sakta hai). |

Resolution badlo, monitor lagao/hatao, ya Explorer restart ho, toh wallpaper apne aap dobara fit ho jata hai.

## Features

- **Startup animation:** app khulte hi ek glass card aapke asli desktop ke upar tairta hai (window transparent hoti hai). Logo, naam aur progress bar aate hain, aur isi dauraan pichla wallpaper wapas lag jata hai. Click karke skip kar sakte ho, ya Settings → *Startup animation* se band kar sakte ho. Windows ke saath auto-start hone par yeh nahi chalta.

  ![Startup](docs/splash.png)

- **Add folder / drag & drop:** *Add folder* se poora folder chuno, uske andar (sub-folders samet) saare videos aur images ek saath library me aa jaate hain. Files ya folders ko seedha window me drag karke bhi daal sakte ho.
- **Library:** saare wallpapers thumbnail cards ke grid me dikhte hain (videos ka thumbnail mpv se banta hai). Click karte hi wallpaper lag jata hai. Right-click karne par *Set as wallpaper*, *Show in folder* aur *Remove from library* milte hain.
- **Now playing bar:** neeche chal rahe wallpaper ka preview, Fill / Fit / Stretch, aur Pause / Stop.
- **Settings:** scaling, *Start with Windows* toggle, *Startup animation* toggle, video engine (mpv) ka status, aur *Clear library*.
- **Tray icon:** window band karne par app tray (ghadi ke paas) me chalta rehta hai. Right-click karne par Open, Pause / Resume, Stop aur Quit milte hain.
- **Stop / Quit:** aapka normal Windows wallpaper wapas aa jata hai.
- **Halka:** still images (JPG/PNG/WebP/BMP) bina video player ke dikhti hain, toh ~0% CPU lagta hai. Videos mpv ki halki settings (fast profile, chhota buffer, below-normal priority) ke saath chalte hain. Wallpaper kabhi apne aap nahi rukta, aur tray me jaate hi app apni UI memory Windows ko lauta deta hai.
- **Sirf wallpaper, media player nahi:** wallpaper Windows ke "Now playing" media session me nahi dikhta (Hitodama jaise media widgets use video nahi samajhte), aur screen ke band hone, screensaver ya sleep ko nahi rokta.
- **Formats:** mp4, mkv, webm, mov, avi, wmv, gif, jpg, png, webp, bmp, avif aur aur bhi (mpv jo chala sake). Video bina awaaz ke loop hota hai, hardware decoding ke saath.
- Command line: `live-wallpaper.exe "C:\Videos\rain.mp4"` seedha woh file laga deta hai.

![Settings](docs/settings.png)

Settings yahan save hoti hain: `%APPDATA%\live-wallpaper\config.json`.

## Wallpaper kaala dikhe ya na dikhe

1. **Settings → Desktop layer** me *Compatibility* chuno. Wallpaper turant naye tareeke se dobara lagega.
2. Phir bhi na chale toh **Settings → Troubleshooting → Open log folder** kholo, aur `live-wallpaper.log` aur `mpv.log` bhejo. Inme Windows build, desktop layout aur video player ki jaankari hoti hai.

## Khud build karna

```bash
cargo build --release
```

`target\release\live-wallpaper.exe` ke saath [mpv](https://mpv.io/installation/) ka `mpv.exe` (Windows build, jaise [shinchiro/mpv-winbuild-cmake](https://github.com/shinchiro/mpv-winbuild-cmake/releases)) usi folder me rakho.

## Kaise kaam karta hai

- `src/desktop.rs`: Explorer ko `0x052C` message bhej kar icons ke peeche wali `WorkerW` window banwata hai, aur har monitor ke liye ek kaali child window usme lagata hai. Windows 11 24H2 ke naye layout (jisme WorkerW, `Progman` ke andar hota hai) ko bhi handle karta hai.
- `src/player.rs`: har window me `mpv.exe --wid=<window>` chalata hai. Fit mode ke hisaab se `--panscan` / `--keepaspect` set hota hai.
- `src/engine.rs`: windows aur mpv processes ko manage karta hai, aur screen badalne par sab dobara bana deta hai.
- `src/ui.rs` + `src/theme.rs`: dark, glassy interface (custom title bar, sidebar, library cards, now-playing bar).
- `src/splash.rs`: startup animation (transparent window, glass card, progress jo asli startup kaam se juda hai).
- `src/thumbs.rs`: library thumbnails, background thread me bante hain aur disk par cache hote hain.
- `installer/live-wallpaper.iss`: Inno Setup installer (Start menu + Desktop shortcut, uninstaller).
- `build.rs` + `assets/app.ico`: exe me icon aur version info.
- `src/app.rs`: Windows window setup, tray icon, aur UI ko asli engine se jodta hai.

Startup card ka 😁 [Noto Emoji](https://github.com/googlefonts/noto-emoji) se hai (Apache License 2.0).

mpv apne license (GPLv2+/LGPL) ke saath alag program ke roop me bundle hota hai.
