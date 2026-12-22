# Capture the real window so the WebView2/GPU rendering can be inspected,
# not just the headless Chromium approximation.
#
#   powershell -File desktop/tools/screenshot.ps1 -Out C:\temp\tokglass.png
#   powershell -File desktop/tools/screenshot.ps1 -Out C:\temp\card.png -Foreground

param(
    [string]$Out = "$env:TEMP\tokglass-window.png",
    [string]$Title = "TokGlass",
    [switch]$Foreground,
    [switch]$FullScreen
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms

Add-Type @"
using System;
using System.Runtime.InteropServices;
public class Win {
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
}
"@

$rect = $null
$proc = Get-Process | Where-Object { $_.MainWindowTitle -like "*$Title*" } | Select-Object -First 1
if ($proc -and -not $FullScreen) {
    if ($Foreground) {
        [Win]::ShowWindow($proc.MainWindowHandle, 9) | Out-Null
        [Win]::SetForegroundWindow($proc.MainWindowHandle) | Out-Null
        Start-Sleep -Milliseconds 700
    }
    $r = New-Object Win+RECT
    if ([Win]::GetWindowRect($proc.MainWindowHandle, [ref]$r)) {
        $w = $r.Right - $r.Left
        $h = $r.Bottom - $r.Top
        if ($w -gt 100 -and $h -gt 100) {
            $rect = New-Object System.Drawing.Rectangle $r.Left, $r.Top, $w, $h
        }
    }
}

$bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
if (-not $rect) { $rect = New-Object System.Drawing.Rectangle 0, 0, $bounds.Width, $bounds.Height }

$bmp = New-Object System.Drawing.Bitmap $rect.Width, $rect.Height
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.CopyFromScreen($rect.Left, $rect.Top, 0, 0, $bmp.Size)
$g.Dispose()
$bmp.Save($Out, [System.Drawing.Imaging.ImageFormat]::Png)
$bmp.Dispose()
"wrote $Out ($($rect.Width)x$($rect.Height))"
