# Bump the version, build the installer, commit, push, and publish the GitHub
# release with the setup file attached.
#
#   powershell -File desktop/tools/ship.ps1 -Version 2.1.1
#
# See PUSH.md at the repo root for when to run this.

param(
    [Parameter(Mandatory = $true)][string]$Version,
    [string]$NotesFile,
    [switch]$SkipBuild,
    [switch]$SkipPush
)

$ErrorActionPreference = 'Stop'

if ($Version -notmatch '^\d+\.\d+\.\d+$') {
    throw "Version must look like 2.1.1 (got '$Version')"
}

$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$tag = "v$Version"
Set-Location $root

# Refuse to reuse a tag: the updater compares versions, and a moved tag confuses
# every install in the wild.
$existing = git tag --list $tag
if ($existing) { throw "Tag $tag already exists. Bump to a new version instead." }

# 1. Bump every place that carries the version string.
$api = Join-Path $root 'desktop\src-tauri\src\api.rs'
$apiText = Get-Content $api -Raw
if ($apiText -notmatch 'pub const VERSION: &str = "[^"]+";') {
    throw "could not find the VERSION constant in $api"
}
$apiText = $apiText -replace 'pub const VERSION: &str = "[^"]+";', "pub const VERSION: &str = `"$Version`";"
Set-Content -Path $api -Value $apiText -NoNewline

$cargo = Join-Path $root 'desktop\src-tauri\Cargo.toml'
$cargoText = Get-Content $cargo -Raw
$cargoText = [regex]::Replace($cargoText, '(?m)^version = "[^"]+"', "version = `"$Version`"", 1)
Set-Content -Path $cargo -Value $cargoText -NoNewline

$conf = Join-Path $root 'desktop\src-tauri\tauri.conf.json'
$confText = Get-Content $conf -Raw
$confText = [regex]::Replace($confText, '("version":\s*)"[^"]+"', "`${1}`"$Version`"", 1)
Set-Content -Path $conf -Value $confText -NoNewline

Write-Host "Version bumped to $Version" -ForegroundColor Cyan

# 2. Build the installer (Rust release build + NSIS).
if (-not $SkipBuild) {
    & (Join-Path $PSScriptRoot 'build-installer.ps1')
    if ($LASTEXITCODE -ne 0) { throw "installer build failed" }
}

$setup = Join-Path $root "desktop\src-tauri\target\release\bundle\nsis\TokGlass_$($Version)_x64-setup.exe"
if (-not (Test-Path $setup)) { throw "installer not found: $setup" }
$sizeMb = [math]::Round((Get-Item $setup).Length / 1MB, 2)
Write-Host "Installer: $setup ($sizeMb MB)" -ForegroundColor Cyan

# 3. Release notes: what changed since the previous tag, unless one was given.
if (-not $NotesFile) {
    # `git describe` throws when no tag exists yet, and PowerShell 5.1 turns
    # native stderr into a terminating error, so list tags instead.
    $lastTag = (git tag --list --sort=-v:refname | Select-Object -First 1)
    $range = if ($lastTag) { "$lastTag..HEAD" } else { 'HEAD' }
    $commits = git log --pretty=format:'- %s' $range
    $NotesFile = Join-Path $env:TEMP "tokglass-$tag-notes.md"
    $body = "## What changed`n`n$commits`n`n## Install`n`nRun the setup file below. Windows 10 or 11, 64-bit.`n"
    Set-Content -Path $NotesFile -Value $body -Encoding utf8
}

# 4. Commit and push the source, so the release matches the repo.
git add -A
$staged = git diff --cached --name-only
if ($staged) {
    git commit -m "release $tag" | Out-Null
    Write-Host "Committed release $tag" -ForegroundColor Cyan
} else {
    Write-Host "Nothing to commit; releasing the current tree" -ForegroundColor DarkGray
}

if (-not $SkipPush) {
    git push origin HEAD
}

# 5. Publish the release with the installer attached.
gh release create $tag $setup --title "TokGlass $Version" --notes-file $NotesFile --latest
if ($LASTEXITCODE -ne 0) { throw "gh release create failed" }

Write-Host "`nPublished $tag" -ForegroundColor Green
$check = gh release view $tag --json tagName,isDraft,isPrerelease,assets | ConvertFrom-Json
"  tag: $($check.tagName)  draft: $($check.isDraft)  pre: $($check.isPrerelease)"
$check.assets | ForEach-Object { "  asset: $($_.name) $([math]::Round($_.size / 1MB, 2)) MB" }
