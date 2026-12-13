# Windows CI checks for the Vesper window frame and icon (run from launcher/, pwsh).
#
#   window-smoke.ps1 -Exe <path to vesper.exe> -Out <dir> -Part icon|frame
#
# 1. Icon embedding (strict): extracts the exe's icon with ExtractAssociatedIcon (32 px) and
#    Icon.ExtractIcon (256 px), saves PNGs, checks the pixels are ours (navy tile, white star), and
#    checks the VERSIONINFO product name.
# 2. Frame smoke test (best effort, the runner desktop has no GPU): starts Vesper with the software
#    renderer, finds its window, checks it is frameless but keeps the caption/size styles (snap, Win+arrows),
#    checks WM_NCHITTEST over the maximise button returns HTMAXBUTTON (snap layouts) and over the client
#    area HTCLIENT, takes screenshots (normal, cursor over maximise, cursor over close, maximised) and
#    closes it with WM_CLOSE.
param([string]$Exe, [string]$Out, [ValidateSet('icon', 'frame')][string]$Part = 'icon')
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Out | Out-Null
$Exe = (Resolve-Path $Exe).Path
Add-Type -AssemblyName System.Drawing

if ($Part -eq 'icon') {
# ---- 1. icon ----
$small = [System.Drawing.Icon]::ExtractAssociatedIcon($Exe).ToBitmap()
$small.Save((Join-Path $Out 'exe-icon-32.png'), [System.Drawing.Imaging.ImageFormat]::Png)
try {
    $big = [System.Drawing.Icon]::ExtractIcon($Exe, 0, 256)
    $big.ToBitmap().Save((Join-Path $Out 'exe-icon-256.png'), [System.Drawing.Imaging.ImageFormat]::Png)
} catch { Write-Host "::warning::256 px extraction not available: $_" }
$w = $small.Width
Write-Host "associated icon is ${w}x$($small.Height)"
$c = $small.GetPixel([int]($w / 2), [int]($w / 2))
$edge = $small.GetPixel([int]($w / 2), [int]($w / 8))
$side = $small.GetPixel([int]($w / 10), [int]($w * 0.28))
Write-Host "icon centre=$c top=$edge side=$side"
if (($c.R + $c.G + $c.B) -lt 600) { throw "exe icon centre is not the white star: $c" }
if (-not ($side.A -gt 200 -and $side.B -gt $side.R -and ($side.R + $side.G + $side.B) -lt 200)) {
    throw "exe icon background is not the navy tile: $side"
}
$vi = (Get-Item $Exe).VersionInfo
Write-Host "VersionInfo: product=$($vi.ProductName) description=$($vi.FileDescription) version=$($vi.ProductVersion)"
if ($vi.ProductName -ne 'Vesper') { throw "VERSIONINFO ProductName is '$($vi.ProductName)'" }
exit 0
}

# ---- 2. frame smoke test ----
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class W {
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
    public delegate bool EnumProc(IntPtr h, IntPtr p);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr p);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern int GetWindowLong(IntPtr h, int i);
    [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr c);
    public static IntPtr Find(uint pid) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, p) => { uint q; GetWindowThreadProcessId(h, out q);
            if (q == pid && IsWindowVisible(h)) { found = h; return false; } return true; }, IntPtr.Zero);
        return found;
    }
}
'@
[W]::SetProcessDpiAwarenessContext([IntPtr](-4)) | Out-Null  # per-monitor v2, physical coordinates

function Shot([string]$name) {
    $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
    $bmp.Save((Join-Path $Out "$name.png"), [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
}
Add-Type -AssemblyName System.Windows.Forms

# The runner desktop is 1024x768, smaller than the window: make room so the controls are on screen.
try { Set-DisplayResolution -Width 1920 -Height 1080 -Force -ErrorAction Stop; Start-Sleep -Seconds 2 }
catch { Write-Host "::warning::Set-DisplayResolution failed: $_" }

$env:SLINT_BACKEND = 'winit-software'
$p = Start-Process -FilePath $Exe -PassThru
$h = [IntPtr]::Zero
for ($i = 0; $i -lt 40 -and $h -eq [IntPtr]::Zero; $i++) { Start-Sleep -Milliseconds 500; $h = [W]::Find($p.Id) }
if ($h -eq [IntPtr]::Zero) { throw "no Vesper window appeared" }
[W]::SetForegroundWindow($h) | Out-Null
Start-Sleep -Seconds 3

$wr = New-Object W+RECT; [W]::GetWindowRect($h, [ref]$wr) | Out-Null
$cr = New-Object W+RECT; [W]::GetClientRect($h, [ref]$cr) | Out-Null
$style = [W]::GetWindowLong($h, -16)
$dpi = [W]::GetDpiForWindow($h); $sf = $dpi / 96.0
Write-Host ("window {0},{1} {2}x{3}  client {4}x{5}  style=0x{6:X8}  dpi={7}" -f $wr.L, $wr.T, ($wr.R - $wr.L), ($wr.B - $wr.T), $cr.R, $cr.B, $style, $dpi)
$WS_CAPTION = 0x00C00000; $WS_THICKFRAME = 0x00040000; $WS_MAXIMIZEBOX = 0x00010000
if (($style -band $WS_THICKFRAME) -eq 0 -or ($style -band $WS_MAXIMIZEBOX) -eq 0) { throw "missing WS_THICKFRAME/WS_MAXIMIZEBOX: snap and Win+arrows need them" }
# Frameless: the client area covers the whole window (winit's WM_NCCALCSIZE for undecorated windows).
if (($wr.R - $wr.L) - $cr.R -gt 2) { throw "native frame still present (window wider than client)" }
Shot 'win-frame-normal'

# Maximise button centre (frame.slint / app.slint at 1280x800, s = 1): right edge - 116, y 38 (logical).
$cw = $cr.R / $sf
$s = [Math]::Max(1.0, [Math]::Min($cw / 1280.0, ($cr.B / $sf) / 800.0)); $s = [Math]::Min($s, 1.35)
$right = $cw - 56 * $s + 9 * $s
$maxCx = $right - (42 + 6 + 21) * $s
$closeCx = $right - 21 * $s
$cy = 38 * $s
$mx = [int]($wr.L + $maxCx * $sf); $my = [int]($wr.T + $cy * $sf)
$hit = [W]::SendMessage($h, 0x84, [IntPtr]::Zero, [IntPtr](($my -shl 16) -bor ($mx -band 0xFFFF)))
$cx = [int]($wr.L + ($cw / 2) * $sf); $cyy = [int]($wr.T + 400 * $sf)
$hitClient = [W]::SendMessage($h, 0x84, [IntPtr]::Zero, [IntPtr](($cyy -shl 16) -bor ($cx -band 0xFFFF)))
Write-Host "WM_NCHITTEST max button ($mx,$my) = $hit (want 9 HTMAXBUTTON); client = $hitClient (want 1)"
$ok = ($hit.ToInt64() -eq 9) -and ($hitClient.ToInt64() -eq 1)

[W]::SetCursorPos($mx, $my) | Out-Null; Start-Sleep -Milliseconds 1800
Shot 'win-frame-hover-max'
[W]::SetCursorPos([int]($wr.L + $closeCx * $sf), $my) | Out-Null; Start-Sleep -Milliseconds 800
Shot 'win-frame-hover-close'
[W]::SetCursorPos($cx, $cyy) | Out-Null
[W]::ShowWindow($h, 3) | Out-Null; Start-Sleep -Seconds 2   # SW_MAXIMIZE
Shot 'win-frame-maximized'
[W]::ShowWindow($h, 9) | Out-Null; Start-Sleep -Seconds 1   # SW_RESTORE

[W]::PostMessage($h, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null  # WM_CLOSE
if (-not $p.WaitForExit(10000)) { $p.Kill(); throw "Vesper did not exit on WM_CLOSE" }
Write-Host "closed cleanly, exit code $($p.ExitCode)"
if (-not $ok) { throw "hit-test check failed" }
