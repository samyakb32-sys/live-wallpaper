# Live Wallpaper (Windows 10/11)

Ek chhota sa Rust app jo aapke desktop par **live wallpaper** lagata hai: chalta hua video ya ek still image. Video **apne aap screen me fit** ho jata hai, har monitor par alag se. Desktop icons upar hi rehte hain aur kaam karte rehte hain.

A tiny Rust app that sets a looping video or a still image as your Windows desktop wallpaper, automatically fitted to every screen.

## Download aur chalana

1. GitHub par is repo ka **Actions** tab kholo, sabse naya green build chuno, aur neeche se **LiveWallpaper-windows-x64** download karo. (Agar `v…` tag wali Release bani hai, toh wahan se zip lo.)
2. Zip ko kisi folder me unzip karo. Usme `live-wallpaper.exe` aur `mpv.exe` dono hone chahiye. **Dono ek hi folder me rakho.**
3. `live-wallpaper.exe` chalao.
4. **"Video / Image chuno…"** dabao aur file chuno. Wallpaper turant lag jayega.

Windows SmartScreen "unknown publisher" bole toh **More info → Run anyway** dabao (app signed nahi hai).

## Fit modes

| Mode | Kya karta hai |
| --- | --- |
| **Fill** (default) | Poori screen dhak leta hai, jo kinare bahar jaate hain woh crop ho jaate hain. Koi kaali patti nahi. |
| **Fit** | Poora video dikhta hai. Aspect ratio alag ho toh side ya upar-neeche kaali patti aati hai. |
| **Stretch** | Video ko screen ke size me kheench deta hai (thoda tedha dikh sakta hai). |

Resolution badlo, monitor lagao/hatao, ya Explorer restart ho, toh wallpaper apne aap dobara fit ho jata hai.

## Aur features

- **Tray icon:** window band karne par app tray (ghadi ke paas) me chalta rehta hai. Right-click karne par Open, Pause / Resume, Stop aur Quit milte hain.
- **Stop / Quit:** aapka normal Windows wallpaper wapas aa jata hai.
- **Windows ke saath start karo:** checkbox lagao, toh login par app chupchaap tray me shuru hoga aur pichla wallpaper laga dega.
- **Formats:** mp4, mkv, webm, mov, avi, wmv, gif, jpg, png, webp, bmp, avif aur aur bhi (mpv jo chala sake). Video bina awaaz ke loop hota hai, hardware decoding ke saath, taaki CPU kam lage.
- Command line: `live-wallpaper.exe "C:\Videos\rain.mp4"` seedha woh file laga deta hai.

Settings yahan save hoti hain: `%APPDATA%\live-wallpaper\config.json`.

## Khud build karna

```bash
cargo build --release
```

Phir `target\release\live-wallpaper.exe` ke saath [mpv](https://mpv.io/installation/) ka `mpv.exe` (Windows build, jaise [shinchiro/mpv-winbuild-cmake](https://github.com/shinchiro/mpv-winbuild-cmake/releases)) usi folder me rakho.

## Kaise kaam karta hai

- `src/desktop.rs`: Explorer ko `0x052C` message bhej kar icons ke peeche wali `WorkerW` window banwata hai, aur har monitor ke liye ek kaali child window usme lagata hai. Windows 11 24H2 ke naye layout (jisme WorkerW, `Progman` ke andar hota hai) ko bhi handle karta hai.
- `src/player.rs`: har window me `mpv.exe --wid=<window>` chalata hai. Fit mode ke hisaab se `--panscan` / `--keepaspect` set hota hai.
- `src/engine.rs`: windows aur mpv processes ko manage karta hai, aur screen badalne par sab dobara bana deta hai.
- `src/app.rs`: egui wali chhoti window aur tray icon.

mpv apne license (GPLv2+/LGPL) ke saath alag program ke roop me bundle hota hai.
