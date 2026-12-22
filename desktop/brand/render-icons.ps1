# Render the app icon at every size Windows asks for, then pack the ICO.
#
#   powershell -File desktop/brand/render-icons.ps1
#
# Headless Edge renders the SVG page at each viewport size, with a transparent
# background, so the small sizes are true 16/32/48px renders instead of
# downscales of a big image.

$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$edge = "C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"
if (-not (Test-Path $edge)) { throw "msedge.exe not found" }

$page = "file:///" + ((Join-Path $here 'icon.html') -replace '\\', '/')
$out = Join-Path $here 'out'
New-Item -ItemType Directory -Force $out | Out-Null

foreach ($size in @(16, 24, 32, 48, 64, 128, 256, 1024)) {
  $png = Join-Path $out "icon-$size.png"
  $profile = Join-Path $env:TEMP "tg-icon-$size"
  $edgeArgs = @(
    '--headless=new', '--disable-gpu', '--no-first-run', '--hide-scrollbars',
    "--user-data-dir=$profile", '--default-background-color=00000000',
    "--window-size=$size,$size", "--screenshot=$png", $page
  )
  Start-Process -FilePath $edge -ArgumentList $edgeArgs -Wait -WindowStyle Hidden
  if (-not (Test-Path $png)) { throw "render failed at $size" }
}

Copy-Item (Join-Path $out 'icon-1024.png') (Join-Path $here 'icon-1024.png') -Force
Copy-Item (Join-Path $out 'icon-256.png') (Join-Path $here '..\src-tauri\icons\icon.png') -Force

# Small ICO entries are stored as 32-bit DIBs: the taskbar image lists are much
# happier with them than with PNG-compressed icons.
Add-Type -AssemblyName System.Drawing
foreach ($size in @(16, 24, 32, 48, 64, 128)) {
  $png = Join-Path $out "icon-$size.png"
  $bmp = Join-Path $out "icon-$size.bmp"
  $img = [System.Drawing.Image]::FromFile($png)
  $bitmap = New-Object System.Drawing.Bitmap $size, $size, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
  $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
  $graphics.CompositingMode = [System.Drawing.Drawing2D.CompositingMode]::SourceCopy
  $graphics.DrawImage($img, 0, 0, $size, $size)
  $graphics.Dispose()
  $img.Dispose()
  $bitmap.Save($bmp, [System.Drawing.Imaging.ImageFormat]::Bmp)
  $bitmap.Dispose()
}

Copy-Item (Join-Path $out 'icon-24.png') (Join-Path $here '..\src-tauri\icons\icon-24.png') -Force

node (Join-Path $here 'make-ico.mjs') (Join-Path $here '..\src-tauri\icons\icon.ico') `
  (Join-Path $out 'icon-256.png') (Join-Path $out 'icon-128.bmp') `
  (Join-Path $out 'icon-64.bmp') (Join-Path $out 'icon-48.bmp') `
  (Join-Path $out 'icon-32.bmp') (Join-Path $out 'icon-24.bmp') `
  (Join-Path $out 'icon-16.bmp')

Write-Output "icons rendered and packed"
