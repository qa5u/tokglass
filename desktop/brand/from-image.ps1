# Turn the source artwork into every icon size Windows asks for.
#
#   powershell -File desktop/brand/from-image.ps1 [-Source path\to\art.png]
#
# The source is a 1024px PNG with transparent corners. This writes the sizes the
# ICO needs (as 32-bit DIBs), the 256px PNG Windows uses in the shell, and the
# small PNGs the window and tray use.

param(
    [string]$Source = "$env:USERPROFILE\Downloads\tokglass-icon.png"
)

$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$out = Join-Path $here 'out'
New-Item -ItemType Directory -Force $out | Out-Null

if (-not (Test-Path $Source)) { throw "source not found: $Source" }

Add-Type -AssemblyName System.Drawing
$src = [System.Drawing.Image]::FromFile($Source)
if ($src.Width -ne $src.Height) { throw "source must be square, got $($src.Width)x$($src.Height)" }

# Render each size straight from the 1024px master.
foreach ($size in @(16, 24, 32, 48, 64, 128, 256, 1024)) {
    $png = Join-Path $out "icon-$size.png"
    $bmp = New-Object System.Drawing.Bitmap $size, $size, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CompositingMode = [System.Drawing.Drawing2D.CompositingMode]::SourceCopy
    $g.CompositingQuality = [System.Drawing.Drawing2D.CompositingQuality]::HighQuality
    $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::HighQuality
    $g.DrawImage($src, 0, 0, $size, $size)
    $g.Dispose()
    $bmp.Save($png, [System.Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
}
$src.Dispose()

# 32-bit DIBs for the ICO: the taskbar image lists handle them better than PNG.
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

Copy-Item (Join-Path $out 'icon-1024.png') (Join-Path $here 'icon-1024.png') -Force
Copy-Item (Join-Path $out 'icon-256.png') (Join-Path $here '..\src-tauri\icons\icon.png') -Force
Copy-Item (Join-Path $out 'icon-24.png') (Join-Path $here '..\src-tauri\icons\icon-24.png') -Force
Copy-Item (Join-Path $out 'icon-16.png') (Join-Path $here '..\src-tauri\icons\tray-16.png') -Force

node (Join-Path $here 'make-ico.mjs') (Join-Path $here '..\src-tauri\icons\icon.ico') `
  (Join-Path $out 'icon-256.png') (Join-Path $out 'icon-128.bmp') `
  (Join-Path $out 'icon-64.bmp') (Join-Path $out 'icon-48.bmp') `
  (Join-Path $out 'icon-32.bmp') (Join-Path $out 'icon-24.bmp') `
  (Join-Path $out 'icon-16.bmp')

Write-Output "icons rebuilt from $Source"
