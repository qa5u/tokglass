# Measure what the app actually uses, instead of claiming a number.
#
#   powershell -File desktop/tools/measure.ps1                     # measure running app
#   powershell -File desktop/tools/measure.ps1 -Launch -Cold       # relaunch for a cold scan
#
# Reports, sampled once a second:
#   * TokGlass.exe working set and private bytes
#   * every WebView2 process that belongs to this app, and their sum
#   * CPU seconds burned during the sample window
#
# The legacy .NET tracker uses the same process name, so every lookup here is
# filtered by the executable path; otherwise this would measure the wrong app.

param(
    [int]$Seconds = 10,
    [switch]$Launch,
    [switch]$Cold,
    [string]$Exe = ""
)

$ErrorActionPreference = 'Stop'
$exe = if ($Exe) { $Exe } else { Join-Path $PSScriptRoot '..\src-tauri\target\release\TokGlass.exe' }
$exe = [IO.Path]::GetFullPath($exe)

function Get-AppHosts([string]$path) {
    @(Get-Process -Name TokGlass -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $path })
}

# Every msedgewebview2 process whose command line points at this app's user data
# folder, plus anything parented to the host (belt and braces).
function Get-WebViewKids([int]$hostId) {
    $all = @(Get-CimInstance Win32_Process -Filter "Name = 'msedgewebview2.exe'" -ErrorAction SilentlyContinue)
    if (-not $all) { return @() }
    $keep = @{}
    foreach ($p in $all) {
        if ($p.CommandLine -and ($p.CommandLine -match 'TokGlass|com\.tokglass')) { $keep[$p.ProcessId] = $true }
        if ($p.ParentProcessId -eq $hostId) { $keep[$p.ProcessId] = $true }
    }
    # Walk children so helper processes start under a helper are counted too.
    for ($round = 0; $round -lt 3; $round++) {
        foreach ($p in $all) {
            if ($keep.ContainsKey($p.ParentProcessId)) { $keep[$p.ProcessId] = $true }
        }
    }
    @($all | Where-Object { $keep.ContainsKey($_.ProcessId) } |
        ForEach-Object { Get-Process -Id $_.ProcessId -ErrorAction SilentlyContinue })
}

if ($Launch) {
    if (-not (Test-Path $exe)) { throw "No build at $exe. Run: cargo build --release" }
    if (Get-AppHosts $exe) { throw "This build is already running. Close it first." }
    $scanArgs = @()
    if ($Cold) { $scanArgs += '--scan' }
    $started = Get-Date
    $p = if ($scanArgs.Count -gt 0) {
        Start-Process -FilePath $exe -ArgumentList $scanArgs -PassThru
    } else {
        Start-Process -FilePath $exe -PassThru
    }
    Start-Sleep -Milliseconds 900
    if ($Cold) {
        Write-Host "Waiting for the headless scan to finish..." -ForegroundColor DarkGray
        $p.WaitForExit()
        "Cold scan wall clock: {0:N0} ms" -f ((Get-Date) - $started).TotalMilliseconds
        exit 0
    }
    # Give the first paint time to settle before sampling.
    Start-Sleep -Seconds 4
}

$hosts = Get-AppHosts $exe
if (-not $hosts) { throw "This build is not running. Start it, or pass -Launch." }
$hostId = $hosts[0].Id

$samples = @()
for ($i = 0; $i -lt $Seconds; $i++) {
    $hosts = Get-AppHosts $exe
    if (-not $hosts) { break }
    $ws = ($hosts | Measure-Object WorkingSet64 -Sum).Sum
    $priv = ($hosts | Measure-Object PrivateMemorySize64 -Sum).Sum
    $hostCpu = ($hosts | Measure-Object CPU -Sum).Sum

    $kids = Get-WebViewKids $hostId
    $kidWs = 0
    $kidCpu = 0.0
    foreach ($k in $kids) { $kidWs += $k.WorkingSet64; $kidCpu += $k.CPU }

    $samples += [pscustomobject]@{
        Tick    = $i
        HostMB  = [math]::Round($ws / 1MB, 1)
        HostPri = [math]::Round($priv / 1MB, 1)
        WebView = @($kids).Count
        WvMB    = [math]::Round($kidWs / 1MB, 1)
        TotalMB = [math]::Round(($ws + $kidWs) / 1MB, 1)
        Cpu     = [math]::Round($hostCpu + $kidCpu, 2)
    }
    Start-Sleep -Seconds 1
}

if (-not $samples) { throw "The app exited before any sample was taken." }

""
$samples | Format-Table -AutoSize

$first = $samples | Select-Object -First 1
$last = $samples | Select-Object -Last 1
$cpuSeconds = [math]::Round($last.Cpu - $first.Cpu, 2)
$wall = [math]::Max(1, $samples.Count - 1)

""
"Host (TokGlass.exe) working set : {0,7:N1} MB" -f $last.HostMB
"Host private bytes              : {0,7:N1} MB" -f $last.HostPri
"WebView2 processes              : {0,7}" -f $last.WebView
"WebView2 working set            : {0,7:N1} MB" -f $last.WvMB
"Total working set               : {0,7:N1} MB" -f $last.TotalMB
"CPU over {0}s idle              : {1,7:N2} s  ({2:N1}% of one core)" -f $wall, $cpuSeconds, (100 * $cpuSeconds / $wall)
""
"Idle means the window is open and nothing is animating: charts and the"
"backdrop only draw when something changes, so CPU should stay near zero."
