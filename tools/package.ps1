# Builds IPanaTV and makes dist\IPanaTV\ and dist\IPanaTV-<version>.zip, ready for any 64-bit Windows PC.
#   -Vlc     an installed VLC to copy the engine from, instead of downloading it
#   -Target  a Rust target, if it is not the default one
param([string]$Vlc, [string]$Target)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
Push-Location $root
try {
    $arguments = @('build', '--release', '--locked'); if ($Target) { $arguments += '--target', $Target }
    & cargo @arguments
    if ($LASTEXITCODE) { throw 'The build failed.' }
    $out = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }
    if ($Target) { $out = Join-Path $out $Target }
    $version = [regex]::Match((Get-Content Cargo.toml -Raw), '(?m)^version = "(.+?)"').Groups[1].Value
    $folder = Join-Path $root 'dist\IPanaTV'
    if (Test-Path $folder) { Remove-Item $folder -Recurse -Force }
    New-Item -ItemType Directory $folder | Out-Null
    Copy-Item (Join-Path $out 'release\ipanatv.exe') (Join-Path $folder 'IPanaTV.exe')
    Copy-Item LICENSE (Join-Path $folder 'LICENSE.txt')
    # The licences of all the libraries inside.
    $for = if ($Target) { $Target } else { [regex]::Match((& rustc -vV | Out-String), 'host: (\S+)').Groups[1].Value }
    & cargo run -q --locked --target $for -p ipanatv-core --example licences -- $for ipanatv (Join-Path $folder 'LICENCES.txt')
    if ($LASTEXITCODE) { throw 'The licences could not be collected.' }
    & (Join-Path $PSScriptRoot 'get-vlc.ps1') -To $folder -From $Vlc
    $zip = Join-Path $root "dist\IPanaTV-$version.zip"
    Compress-Archive $folder $zip -Force
    "Made $zip ($([math]::Round((Get-Item $zip).Length / 1MB)) MB)"
} finally { Pop-Location }
