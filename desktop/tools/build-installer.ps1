# Build the Windows installer (NSIS, per-user, no admin prompt).
#
#   powershell -File desktop/tools/build-installer.ps1
#
# Uses the Tauri CLI through npm. npx.ps1 cannot run under the default PowerShell
# execution policy on this machine, so this calls npx.cmd directly.
#
# The first run downloads NSIS (~3 MB) into %LOCALAPPDATA%\tauri.

param(
    [switch]$Debug,
    [switch]$NoBundle
)

$ErrorActionPreference = 'Stop'
$desktop = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$npx = Join-Path $env:ProgramFiles 'nodejs\npx.cmd'
if (-not (Test-Path $npx)) { throw "npx.cmd not found at $npx (is Node installed?)" }

# The GNU toolchain needs its linker and gcc on PATH for the Rust build.
$mingw = Join-Path $env:TEMP 'tg-rust\mingw\mingw64\bin'
if (Test-Path $mingw) { $env:PATH = "$env:USERPROFILE\.cargo\bin;$mingw;$env:PATH" }
else { $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH" }

$env:TAURI_CLI_NO_ANALYTICS = '1'
$cliArgs = @('--yes', '@tauri-apps/cli@^2', 'build')
if ($Debug) { $cliArgs += '--debug' }
if ($NoBundle) { $cliArgs += '--no-bundle' }

Write-Host "Building in $desktop" -ForegroundColor DarkGray
Push-Location $desktop
try {
    & $npx @cliArgs
    $code = $LASTEXITCODE
}
finally {
    Pop-Location
}

if ($code -ne 0) { throw "tauri build failed with exit code $code" }

$bundle = Join-Path $desktop 'src-tauri\target\release\bundle'
if (Test-Path $bundle) {
    Get-ChildItem $bundle -Recurse -File -Include *.exe, *.msi |
        Select-Object FullName, @{n = 'MB'; e = { [math]::Round($_.Length / 1MB, 2) } } |
        Format-Table -AutoSize
}
