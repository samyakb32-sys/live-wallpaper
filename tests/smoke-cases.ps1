$webm = Join-Path $media "colours.webm"
$gif = Join-Path $media "colours.gif"

# --- the window, closing it to the tray, and opening it again
Start-App $mp4 @{ fit = "Fill" }
Shot "01-window"
Measure-App "window open"
Close-Window
Shot "02-fill" -Quad; Start-Sleep 1; Shot "02-fill-later" -Quad
Measure-App "tray after closing the window"
Start-Process $App; Start-Sleep 4      # second copy: must open the first one's window
Write-Host "processes after starting again: $((Get-Process live-wallpaper).Count); window: $([W]::FindWindow([NullString]::Value, 'Live Wallpaper'))"
Shot "03-reopened"
Close-Window
if ((Get-Process live-wallpaper).Count -ne 1) { $script:failed += "second copy not handled" }
Write-Host "window after closing again: $([W]::FindWindow([NullString]::Value, 'Live Wallpaper')); running: $((Get-Process live-wallpaper).Count)"

# --- startup animation, then the main window in the same place; settings; pause
Start-App $mp4 @{ skip_splash = $false } -Wait 3
Shot "03a-splash"; Start-Sleep 6; Shot "03b-after-splash"
Click-App 90 118; Shot "03c-settings"
Click-App 840 586; Shot "03d-paused"; Start-Sleep 1; Shot "03d-paused-later"

# --- started at sign-in: tray only
Start-App $mp4 @{ fit = "Fit" } -Background;        Shot "04-fit" -Quad; powercfg /requests; Measure-App "built-in player, tray only"
Start-App $mp4 @{ fit = "Stretch" } -Background;    Shot "05-stretch" -Quad
Start-App $mp4 @{ sound = $true } -Background;      Shot "06-sound" -Quad
Start-App $mp4 @{ compat_mode = $true } -Background; Shot "07-compat" -Quad
Start-App $webm @{ fit = "Fill" } -Background;      Shot "08-webm" -Quad
Start-App $gif @{ fit = "Fill" } -Background;       Shot "09-gif" -Quad
Start-App (Join-Path $PSScriptRoot "..\docs\library.png") @{ fit = "Fit" } -Background; Shot "10-image"; Measure-App "still image, tray only"
Start-App $mp4 @{ use_mpv = $true; fit = "Fit" } -Background; Shot "11-mpv" -Quad; Measure-App "mpv, tray only"

# --- the screen resolution changes, then Explorer crashes and restarts
Start-App $mp4 @{} -Background
Set-DisplayResolution -Width 1280 -Height 720 -Force -ErrorAction Continue; Start-Sleep 6
Shot "11a-resolution" -Quad
Set-DisplayResolution -Width 1024 -Height 768 -Force -ErrorAction Continue; Start-Sleep 5
Get-Process explorer | Stop-Process -Force; Start-Sleep 4
if (-not (Get-Process explorer -ErrorAction SilentlyContinue)) { Start-Process explorer }
Start-Sleep 12; Shot "11b-explorer-restarted" -Quad
(New-Object -ComObject Shell.Application).MinimizeAll(); Start-Sleep 1

# --- a heavier video: 1080p at 30 frames per second
$big = "$env:TEMP\big.mp4"
& (Join-Path (Split-Path $App) "mpv.com") "av://lavfi:testsrc2=s=1920x1080:r=30:d=6" "--o=$big" --ovc=libx264 --ovcopts=preset=veryfast --vf=format=yuv420p --really-quiet 2>&1 | Out-Host
if (Test-Path $big) {
  Start-App $big @{} -Background; Shot "12-1080p"; Measure-App "1080p30, built-in player"
  Start-App $big @{ use_mpv = $true } -Background; Measure-App "1080p30, mpv"
}
