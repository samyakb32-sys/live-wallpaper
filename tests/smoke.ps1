# Runs the real app on a Windows desktop: takes screenshots of the wallpaper and
# measures memory and CPU. Used by .github/workflows/smoke.yml.
param([string]$App, [string]$Out)
$ErrorActionPreference = "Continue"
$env:GALLIUM_DRIVER = "llvmpipe"  # Mesa: plain software drawing
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @"
using System; using System.Runtime.InteropServices;
public class W {
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string c, string t);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint x, uint y, uint d, IntPtr e);
  public struct RECT { public int L, T, R, B; }
}
"@
[W]::SetProcessDPIAware() | Out-Null
New-Item -ItemType Directory -Force $Out | Out-Null
$media = Join-Path $PSScriptRoot "media"
$config = "$env:APPDATA\live-wallpaper\config.json"

# -Quad: the wallpaper must show the test video's red, green, blue and yellow quarters
$script:failed = @()
function Shot($name, [switch]$Quad) {
  $b = [System.Windows.Forms.SystemInformation]::VirtualScreen
  $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  try { $g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size) } catch { Write-Host "screenshot failed: $_" }
  $bmp.Save("$Out\$name.png"); $g.Dispose()
  # colours near the corners of the screen (above the taskbar)
  $pts = @(); foreach ($p in @(@(0.3,0.2),@(0.85,0.2),@(0.3,0.8),@(0.85,0.8),@(0.15,0.55),@(0.98,0.4),@(0.5,0.03))) {
    $c = $bmp.GetPixel([int]($b.Width*$p[0]), [int]($b.Height*$p[1])); $pts += "($($c.R),$($c.G),$($c.B))" }
  if ($Quad) {
    $want = @(@(1,0,0),@(0,1,0),@(0,0,1),@(1,1,0)); $at = @(@(0.3,0.2),@(0.85,0.2),@(0.3,0.8),@(0.85,0.8))
    foreach ($i in 0..3) {
      $c = $bmp.GetPixel([int]($b.Width*$at[$i][0]), [int]($b.Height*$at[$i][1])); $white = $c.R -gt 200 -and $c.G -gt 200 -and $c.B -gt 200
      $got = @(($c.R -gt 128), ($c.G -gt 128), ($c.B -gt 128)) | % { [int]$_ }
      if (-not $white -and (Compare-Object $got $want[$i] -SyncWindow 0)) { $script:failed += "$name (quarter $($i+1): $c)" }
    }
  }
  Write-Host "[$name] pixels: $($pts -join ' ')"
  $bmp.Dispose()
}
function Procs { Get-Process live-wallpaper, mpv -ErrorAction SilentlyContinue }
function Measure-App($name, $seconds = 8) {
  $before = @{}; Procs | % { $before[$_.Id] = $_.TotalProcessorTime.TotalMilliseconds }
  Start-Sleep $seconds
  $cpu = 0; $ws = 0; $priv = 0; $n = 0
  Procs | % { $cpu += $_.TotalProcessorTime.TotalMilliseconds - $before[$_.Id]; $ws += $_.WorkingSet64; $priv += $_.PrivateMemorySize64; $n++ }
  Write-Host ("[{0}] processes={1} working-set={2:N0} MB private={3:N0} MB cpu={4:N1}% of one core" -f $name, $n, ($ws/1MB), ($priv/1MB), ($cpu/10/$seconds))
}
function Stop-App { Procs | Stop-Process -Force; Start-Sleep 1 }
# click at a position inside the app's window
function Click-App($x, $y) {
  $r = New-Object W+RECT; [W]::GetWindowRect([W]::FindWindow([NullString]::Value, "Live Wallpaper"), [ref]$r) | Out-Null
  [W]::SetCursorPos($r.L + $x, $r.T + $y) | Out-Null; Start-Sleep -Milliseconds 300
  [W]::mouse_event(2,0,0,0,[IntPtr]::Zero); Start-Sleep -Milliseconds 80; [W]::mouse_event(4,0,0,0,[IntPtr]::Zero); Start-Sleep 1
}
function Start-App($file, $settings, [switch]$Background, $Wait = 7) {
  Stop-App
  $c = @{ skip_splash = $true; active = $true; path = $file; library = @($file) }
  foreach ($k in $settings.Keys) { $c[$k] = $settings[$k] }
  New-Item -ItemType Directory -Force (Split-Path $config) | Out-Null
  [IO.File]::WriteAllText($config, ($c | ConvertTo-Json))
  $script:proc = if ($Background) { Start-Process $App -ArgumentList "--background" -PassThru } else { Start-Process $App -PassThru }
  $null = $script:proc.Handle
  Start-Sleep $Wait
  if ($script:proc.HasExited) { $script:failed += "app exited"; Write-Host ("APP EXITED with code 0x{0:X8}" -f $script:proc.ExitCode) }
}
function Close-Window { $h = [W]::FindWindow([NullString]::Value, "Live Wallpaper"); if ($h -ne [IntPtr]::Zero) { [W]::PostMessage($h, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null }; Start-Sleep 3 }

$os = Get-ItemProperty "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion"
Write-Host "OS: $($os.ProductName) build $($os.CurrentBuild).$($os.UBR); session $((Get-Process -Id $PID).SessionId)"
if ([W]::FindWindow("Progman", [NullString]::Value) -eq [IntPtr]::Zero) { Write-Host "starting explorer"; Start-Process explorer; Start-Sleep 8 }
Write-Host "Progman: $([W]::FindWindow('Progman', [NullString]::Value))"
(New-Object -ComObject Shell.Application).MinimizeAll(); Start-Sleep 2
Shot "00-desktop"

$mp4 = Join-Path $media "colours [test] #1.mp4"
. "$PSScriptRoot\smoke-cases.ps1"
Stop-App
Get-WinEvent -FilterHashtable @{ LogName = "Application"; ProviderName = "Application Error"; StartTime = (Get-Date).AddMinutes(-15) } -ErrorAction SilentlyContinue |
  Select-Object -First 3 | % { Write-Host "CRASH: $($_.Message)" }
Get-Content "$env:LOCALAPPDATA\live-wallpaper\logs\live-wallpaper.log" -ErrorAction SilentlyContinue | Tee-Object "$Out\live-wallpaper.log"
Copy-Item "$env:LOCALAPPDATA\live-wallpaper\logs\mpv.log" $Out -ErrorAction SilentlyContinue
if ($script:failed) { Write-Host "FAILED: $($script:failed -join '; ')"; exit 1 }
Write-Host "All checks passed"; exit 0
