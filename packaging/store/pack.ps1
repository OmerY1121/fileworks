# Run from the checkout root. The upload must never contain a test signature.
param([Parameter(Mandatory)][string]$Binary)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$version = (Get-Content VERSION -Raw).Trim()
$base = Join-Path (Get-Location) 'store-output'
$layout = Join-Path $base 'layout'
$assets = Join-Path $layout 'Assets'
$upload = Join-Path $base 'upload'
if (Test-Path $base) { throw 'Use a clean output directory' }
New-Item -ItemType Directory -Path $assets, $upload | Out-Null
Copy-Item -LiteralPath $Binary -Destination "$layout/Fileonaut.exe"
Copy-Item -LiteralPath "$PSScriptRoot/AppxManifest.xml" -Destination $layout
$kit = Get-ChildItem "${env:ProgramFiles(x86)}/Windows Kits/10/bin/10.*/x64/makeappx.exe" |
    Sort-Object { [version]$_.Directory.Parent.Name } -Descending | Select-Object -First 1
if (!$kit) { throw 'Install the Windows SDK packaging tools' }
Add-Type -AssemblyName System.Drawing
$source = [Drawing.Image]::FromFile((Resolve-Path 'desktop/src-tauri/icons/icon.png').Path)
try {
    foreach ($side in @(44, 50, 150)) {
        $name = if ($side -eq 50) { 'StoreLogo' } else { "Square${side}x${side}Logo" }
        $destination = [Drawing.Bitmap]::new($side, $side)
        try {
            $graphics = [Drawing.Graphics]::FromImage($destination)
            try {
                $graphics.InterpolationMode = 'HighQualityBicubic'
                $graphics.PixelOffsetMode = 'HighQuality'
                $graphics.DrawImage($source, 0, 0, $side, $side)
            } finally { $graphics.Dispose() }
            $destination.Save("$assets/$name.png", [Drawing.Imaging.ImageFormat]::Png)
        } finally { $destination.Dispose() }
    }
} finally { $source.Dispose() }
$package = "$upload/Fileonaut-${version}-x64.msix"
& $kit.FullName pack /d $layout /p $package /h SHA256
if ($LASTEXITCODE) { throw 'MakeAppx pack failed' }
& $kit.FullName unpack /p $package /d "$base/unpacked"
if ($LASTEXITCODE) { throw 'MakeAppx unpack failed' }
if ((Get-FileHash $Binary).Hash -ne (Get-FileHash "$base/unpacked/Fileonaut.exe").Hash) { throw 'Application mismatch after unpacking' }
python "$PSScriptRoot/verify.py" $package
if ($LASTEXITCODE) { throw 'Store package check failed' }
Get-FileHash $package
