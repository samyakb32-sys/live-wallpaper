$webm = Join-Path $media "quadrants.webm"
$gif = Join-Path $media "quadrants.gif"

# --- the window, closing it to the tray, and opening it again
Start-App $mp4 @{ fit = "Fill" }
Shot "01-window"
Measure-App "window open"
Close-Window
Shot "02-fill"; Start-Sleep 1; Shot "02-fill-later"
Measure-App "tray after closing the window"
Start-Process $App; Start-Sleep 4      # second copy: must open the first one's window
Write-Host "processes after starting again: $((Get-Process live-wallpaper).Count); window: $([W]::FindWindow([NullString]::Value, 'Live Wallpaper'))"
Shot "03-reopened"
Close-Window
Write-Host "window after closing again: $([W]::FindWindow([NullString]::Value, 'Live Wallpaper')); running: $((Get-Process live-wallpaper).Count)"
powercfg /requests

# --- started at sign-in: tray only
Start-App $mp4 @{ fit = "Fit" } -Background;        Shot "04-fit"; Measure-App "built-in player, tray only"
Start-App $mp4 @{ fit = "Stretch" } -Background;    Shot "05-stretch"
Start-App $mp4 @{ sound = $true } -Background;      Shot "06-sound"
Start-App $mp4 @{ compat_mode = $true } -Background; Shot "07-compat"
Start-App $webm @{ fit = "Fill" } -Background;      Shot "08-webm"
Start-App $gif @{ fit = "Fill" } -Background;       Shot "09-gif"
Start-App (Join-Path $PSScriptRoot "..\docs\library.png") @{ fit = "Fit" } -Background; Shot "10-image"; Measure-App "still image, tray only"
Start-App $mp4 @{ use_mpv = $true; fit = "Fit" } -Background; Shot "11-mpv"; Measure-App "mpv, tray only"

# --- a heavier video: 1080p at 30 frames per second
$big = "$env:TEMP\big.mp4"
& (Join-Path (Split-Path $App) "mpv.com") "av://lavfi:testsrc2=s=1920x1080:r=30:d=6" "--o=$big" --ovc=libx264 --ovcopts=preset=veryfast --vf=format=yuv420p --really-quiet 2>&1 | Out-Host
if (Test-Path $big) {
  Start-App $big @{} -Background; Shot "12-1080p"; Measure-App "1080p30, built-in player"
  Start-App $big @{ use_mpv = $true } -Background; Measure-App "1080p30, mpv"
}
