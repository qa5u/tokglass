# Prove the native window lifecycle works, not just that the process starts.
#
#   powershell -File desktop/tools/window-test.ps1
#
# Checks: window appears, close goes to tray (process survives, window hides),
# show restores it, maximize/minimise behave, CPU stays near zero while hidden,
# and quit actually exits.

param(
    [string]$Exe = "",
    [int]$WaitSeconds = 25
)

$ErrorActionPreference = 'Stop'
$exe = if ($Exe) { $Exe } else { Join-Path $PSScriptRoot '..\src-tauri\target\release\TokGlass.exe' }
$exe = [IO.Path]::GetFullPath($exe)
if (-not (Test-Path $exe)) { throw "No build at $exe" }

Add-Type @"
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
public class TgWin {
    public delegate bool EnumProc(IntPtr hWnd, IntPtr lParam);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr lParam);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint pid);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT r);
    [DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr hWnd);
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }

    // The app window is the biggest top-level window the process owns. A 6x6
    // helper window also exists and must not be mistaken for it.
    public static IntPtr FindMain(uint target) {
        IntPtr best = IntPtr.Zero;
        long bestArea = 0;
        EnumWindows((h, l) => {
            uint pid; GetWindowThreadProcessId(h, out pid);
            if (pid != target) return true;
            RECT r; if (!GetWindowRect(h, out r)) return true;
            long area = (long)(r.Right - r.Left) * (r.Bottom - r.Top);
            if (area > bestArea) { bestArea = area; best = h; }
            return true;
        }, IntPtr.Zero);
        return best;
    }
}
"@

function Find-AppWindow([int]$processId) { [TgWin]::FindMain([uint32]$processId) }
function WindowVisible([IntPtr]$h) { $h -ne [IntPtr]::Zero -and [TgWin]::IsWindowVisible($h) }

function CpuOf([int]$processId) {
    $sum = 0.0
    $p = Get-Process -Id $processId -ErrorAction SilentlyContinue
    if ($p) { $sum += $p.CPU }
    foreach ($w in @(Get-CimInstance Win32_Process -Filter "Name = 'msedgewebview2.exe'" -ErrorAction SilentlyContinue)) {
        if ($w.CommandLine -and $w.CommandLine -match 'TokGlass') {
            $proc = Get-Process -Id $w.ProcessId -ErrorAction SilentlyContinue
            if ($proc) { $sum += $proc.CPU }
        }
    }
    return $sum
}

$fail = 0
function Check($ok, $label, $detail = "") {
    if ($ok) {
        Write-Host ("  PASS  " + $label + $(if ($detail) { "  ($detail)" } else { "" })) -ForegroundColor Green
    } else {
        Write-Host ("  FAIL  " + $label + $(if ($detail) { "  ($detail)" } else { "" })) -ForegroundColor Red
        $script:fail++
    }
}

if (Get-Process -Name TokGlass -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }) {
    throw "TokGlass is already running from this build. Close it first."
}

$sw = [Diagnostics.Stopwatch]::StartNew()
$app = Start-Process -FilePath $exe -PassThru
Write-Host "Launched pid $($app.Id)"

$port = 0
for ($i = 0; $i -lt $WaitSeconds; $i++) {
    Start-Sleep -Milliseconds 500
    $c = Get-NetTCPConnection -OwningProcess $app.Id -State Listen -ErrorAction SilentlyContinue |
        Where-Object { $_.LocalAddress -eq '127.0.0.1' } | Select-Object -First 1
    if (-not $c) { continue }
    try {
        $null = Invoke-RestMethod "http://127.0.0.1:$($c.LocalPort)/api/v1/bootstrap" -TimeoutSec 4
        $port = $c.LocalPort
        break
    } catch { }
}
if (-not $port) { $app.Kill(); throw "The app never answered on its loopback port." }
$base = "http://127.0.0.1:$port"
Write-Host ("First response after {0:N0} ms on port {1}" -f $sw.Elapsed.TotalMilliseconds, $port)
""
Write-Host "Window lifecycle"

Start-Sleep -Seconds 2
$hwnd = Find-AppWindow $app.Id
Check ($hwnd -ne [IntPtr]::Zero) "window handle exists"
if ($hwnd -eq [IntPtr]::Zero) { $app.Kill(); exit 1 }

$r = New-Object TgWin+RECT
$null = [TgWin]::GetWindowRect($hwnd, [ref]$r)
$w = $r.Right - $r.Left
$h = $r.Bottom - $r.Top
Check ($w -gt 800 -and $h -gt 600) "window has a real size" "${w}x${h}"
Check (WindowVisible $hwnd) "window starts visible"

function Wait-IdleScan([string]$apiBase) {
    for ($i = 0; $i -lt 60; $i++) {
        try {
            $s = Invoke-RestMethod "$apiBase/api/v1/status" -TimeoutSec 5
            if (-not $s.scanning) { return $true }
        } catch { }
        Start-Sleep -Milliseconds 500
    }
    return $false
}
$idle = Wait-IdleScan $base
Check ($idle) "startup scan finished" "so CPU is not measured mid-import"
Start-Sleep -Seconds 2

# Baseline: visible, untouched.
$cpu0 = CpuOf $app.Id
Start-Sleep -Seconds 4
$cpu1 = CpuOf $app.Id
$visibleBurn = [math]::Round(($cpu1 - $cpu0) / 4 * 100, 2)
Write-Host ("        idle while visible: {0}% of one core" -f $visibleBurn) -ForegroundColor DarkGray

# Close must hide to the tray, not end the process.
Invoke-RestMethod "$base/api/v1/window?action=close" -Method Post -TimeoutSec 8 | Out-Null
Start-Sleep -Seconds 2
$app.Refresh()
Check (-not $app.HasExited) "close keeps the process alive (tray)"
Check (-not (WindowVisible $hwnd)) "close hides the window"

# Hidden means nothing should render: settle, then sample for eight seconds.
Start-Sleep -Seconds 3
$cpu0 = CpuOf $app.Id
Start-Sleep -Seconds 8
$cpu1 = CpuOf $app.Id
$burn = [math]::Round(($cpu1 - $cpu0) / 8 * 100, 2)
Check ($burn -lt 2) "CPU near idle while hidden" "$burn% of one core"

# Show it again.
Invoke-RestMethod "$base/api/v1/window?action=show" -Method Post -TimeoutSec 8 | Out-Null
Start-Sleep -Seconds 2
Check (WindowVisible $hwnd) "show restores the window"

# Maximise and restore.
Invoke-RestMethod "$base/api/v1/window?action=maximize" -Method Post -TimeoutSec 8 | Out-Null
Start-Sleep -Milliseconds 900
Check ([TgWin]::IsZoomed($hwnd)) "maximize works"
Invoke-RestMethod "$base/api/v1/window?action=maximize" -Method Post -TimeoutSec 8 | Out-Null
Start-Sleep -Milliseconds 900
Check (-not [TgWin]::IsZoomed($hwnd)) "restore works"

# Minimise.
Invoke-RestMethod "$base/api/v1/window?action=minimize" -Method Post -TimeoutSec 8 | Out-Null
Start-Sleep -Milliseconds 800
$app.Refresh()
Check (-not $app.HasExited) "minimize keeps the process alive"

# Quit must end it.
Invoke-RestMethod "$base/api/v1/window?action=show" -Method Post -TimeoutSec 8 | Out-Null
Start-Sleep -Milliseconds 600
Invoke-RestMethod "$base/api/v1/window?action=quit" -Method Post -TimeoutSec 8 | Out-Null
$exited = $app.WaitForExit(6000)
Check ($exited) "quit exits the process"
if (-not $exited) { $app.Kill() }

""
if ($fail -eq 0) {
    Write-Host "Window lifecycle: all checks passed." -ForegroundColor Green
    exit 0
}
Write-Host "Window lifecycle: $fail check(s) failed." -ForegroundColor Red
exit 1
