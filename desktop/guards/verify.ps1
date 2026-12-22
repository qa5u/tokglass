# Verify that the Rank / Video Maker page and the tracker engine sources are
# byte-for-byte unchanged since the baseline was recorded.
#
#   powershell -File desktop/guards/verify.ps1
#
# Exits 0 when every listed file matches, 1 otherwise.

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$baseline = Join-Path $PSScriptRoot 'protected.sha256'

if (-not (Test-Path $baseline)) {
    Write-Host "No baseline at $baseline" -ForegroundColor Red
    exit 1
}

$rows = Get-Content $baseline | Where-Object { $_ -match '\S' }
$fail = 0
$ok = 0

foreach ($row in $rows) {
    $hash, $rel = $row -split '\s+', 2
    $path = Join-Path $root ($rel -replace '/', '\')
    if (-not (Test-Path $path)) {
        Write-Host "MISSING  $rel" -ForegroundColor Red
        $fail++
        continue
    }
    $actual = (Get-FileHash $path -Algorithm SHA256).Hash.ToLower()
    if ($actual -eq $hash.ToLower()) {
        $ok++
    } else {
        Write-Host "CHANGED  $rel" -ForegroundColor Red
        Write-Host "         expected $hash" -ForegroundColor DarkGray
        Write-Host "         actual   $actual" -ForegroundColor DarkGray
        $fail++
    }
}

Write-Host ""
if ($fail -eq 0) {
    Write-Host "Protected files intact: $ok/$($rows.Count) match." -ForegroundColor Green
    exit 0
}

Write-Host "Protected files changed: $fail of $($rows.Count)." -ForegroundColor Red
exit 1
