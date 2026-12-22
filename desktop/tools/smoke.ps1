# Launch the built app and prove it works end to end: window, loopback API,
# real numbers, agents, detection, and a screenshot.
#
#   powershell -File desktop/tools/smoke.ps1
#   powershell -File desktop/tools/smoke.ps1 -Stop      # close it afterwards
#
# Exits non-zero if the app does not come up or the API returns nothing.

param(
    [switch]$Stop,
    [string]$Exe = "",
    [string]$Shot = "$env:TEMP\tokglass-app.png",
    [int]$WaitSeconds = 25
)

$ErrorActionPreference = 'Stop'
$exe = if ($Exe) { $Exe } else { Join-Path $PSScriptRoot '..\src-tauri\target\release\TokGlass.exe' }
if (-not (Test-Path $exe)) { throw "No build at $exe" }

$running = $null
$port = 0

function Get-Port($proc, $tries = 20) {
    for ($i = 0; $i -lt $tries; $i++) {
        $c = Get-NetTCPConnection -OwningProcess $proc.Id -State Listen -ErrorAction SilentlyContinue |
            Where-Object { $_.LocalAddress -eq '127.0.0.1' } | Select-Object -First 1
        if ($c) { return $c.LocalPort }
        Start-Sleep -Milliseconds 300
    }
    return 0
}

# Only reuse an instance that answers the new API. The legacy .NET tracker uses
# the same process name and would otherwise be mistaken for this build.
foreach ($candidate in @(Get-Process -Name TokGlass -ErrorAction SilentlyContinue)) {
    $tryPort = Get-Port $candidate 3
    if (-not $tryPort) { continue }
    try {
        $null = Invoke-RestMethod "http://127.0.0.1:$tryPort/api/v1/bootstrap" -TimeoutSec 5
        $running = $candidate
        $port = $tryPort
        break
    } catch { }
}

if ($running) {
    Write-Host "Reusing the desktop build already running (pid $($running.Id), port $port)." -ForegroundColor DarkGray
} else {
    $started = Get-Date
    $running = Start-Process -FilePath $exe -PassThru
    Write-Host "Launched pid $($running.Id)" -ForegroundColor DarkGray
    for ($i = 0; $i -lt $WaitSeconds; $i++) {
        Start-Sleep -Seconds 1
        $tryPort = Get-Port $running 1
        if (-not $tryPort) { continue }
        try {
            $null = Invoke-RestMethod "http://127.0.0.1:$tryPort/api/v1/bootstrap" -TimeoutSec 5
            $port = $tryPort
            break
        } catch { }
    }
    if (-not $port) { throw "The app never answered on its local port." }
    "Launch to first response: {0:N0} ms" -f ((Get-Date) - $started).TotalMilliseconds
}
if (-not $port) { throw "The app never opened its local port." }
"Loopback port: $port"

$base = "http://127.0.0.1:$port"
function Get-Json($path) {
    try { Invoke-RestMethod "$base$path" -TimeoutSec 30 }
    catch { throw "GET $path failed: $($_.Exception.Message)" }
}

$boot = Get-Json "/api/v1/bootstrap"
""
"version          : $($boot.version)"
"empty            : $($boot.empty)"
"usage rows       : $($boot.rows)"
"database         : $([math]::Round($boot.db_bytes / 1MB, 2)) MB"
"history          : $($boot.first_day) -> $($boot.last_day)"
"sessions/models  : $($boot.counts.sessions) / $($boot.counts.models)"
"projects tracked : $($boot.counts.projects)"
"agents tracking  : $($boot.counts.agents)"
"scan (last)      : $($boot.scan.last_ms) ms, error='$($boot.scan.error)'"
"host memory      : $($boot.perf.rss_mb) MB"
""

$ov = Get-Json "/api/v1/overview?range=30d"
"last 30 days     : {0:N0} tokens, {1:N0} messages, `$$([math]::Round($ov.totals.cost,2))" -f $ov.totals.total, $ov.totals.messages
"cache hit rate   : {0:P1}" -f $ov.totals.cache_hit
"top model        : $($ov.top_model.key) ($([math]::Round($ov.top_model.total / 1e9, 2))B)"
"days returned    : $($ov.days.Count)"

$agents = Get-Json "/api/v1/agents"
""
"Agent status:"
$agents.agents | Where-Object { $_.status -ne 'not-installed' } |
    Select-Object @{n='id';e={$_.id}}, status, @{n='tokens';e={"{0:N0}" -f $_.tokens}}, @{n='cost';e={'$' + [math]::Round($_.cost,2)}} |
    Format-Table -AutoSize | Out-String | Write-Host

$detect = Get-Json "/api/v1/detection"
$found = @($detect.agents | Where-Object { $_.detected })
"Detected sources: $($found.Count)"
$found | ForEach-Object {
    $root = $_.roots | Where-Object { $_.exists } | Select-Object -First 1
    "  {0,-22} {1,7} files  {2,8} MB  {3}" -f $_.id, $root.files, [math]::Round($root.bytes / 1MB, 1), $root.path
}

# The Rank/Video page must be served byte-identical from the same origin.
$legacy = Invoke-WebRequest "$base/legacy/card" -UseBasicParsing -TimeoutSec 20
"Legacy card      : HTTP $($legacy.StatusCode), $([math]::Round($legacy.RawContentLength / 1KB, 1)) KB, has rank tab: $($legacy.Content -match 'tab-rank')"

foreach ($p in '/api/v1/analytics?range=30d', '/api/v1/sessions?range=30d', '/api/v1/models?range=30d', '/api/v1/projects?range=30d', '/api/v1/status', '/api/v1/settings', '/api/v1/pricing', '/api/v1/exports') {
    $r = Invoke-WebRequest "$base$p" -UseBasicParsing -TimeoutSec 30
    "  {0,-42} HTTP {1}  {2} KB" -f $p, $r.StatusCode, [math]::Round($r.RawContentLength / 1KB, 1)
}

& (Join-Path $PSScriptRoot 'screenshot.ps1') -Out $Shot -Foreground | Write-Host

if ($Stop) {
    $running.CloseMainWindow() | Out-Null
    Start-Sleep -Seconds 1
    if (-not $running.HasExited) { $running.Kill() }
    "Stopped."
}
