# Puts the parts of VLC that IPanaTV uses into a folder "vlc" (about 57 MB).
#   -To    where the folder goes, normally next to IPanaTV.exe
#   -From  an installed VLC to copy from. Without it, the official package is downloaded and checked.
param([Parameter(Mandatory)][string]$To, [string]$From)
$ErrorActionPreference = 'Stop'
# Not get.videolan.org: that one may answer with a web page.
$version = '3.0.24'
$sha256 = 'fcf30850371ad10c9373cc4f0f4501e7dee49e3e9ae9f20c72fb2661a1ca6323'

$temp = $null
if (-not $From) {
    $temp = Join-Path ([IO.Path]::GetTempPath()) "ipanatv-vlc-$PID"
    New-Item -ItemType Directory $temp | Out-Null
    $zip = Join-Path $temp 'vlc.zip'
    $ProgressPreference = 'SilentlyContinue'
    Invoke-WebRequest "https://download.videolan.org/pub/videolan/vlc/$version/win64/vlc-$version-win64.zip" -OutFile $zip -UseBasicParsing
    if ((Get-FileHash $zip -Algorithm SHA256).Hash -ne $sha256) { throw 'The VLC package does not have the expected checksum.' }
    Expand-Archive $zip $temp
    $From = Join-Path $temp "vlc-$version"
}
$vlc = Join-Path $To 'vlc'
foreach ($file in Get-Content (Join-Path $PSScriptRoot 'vlc-files.txt')) {
    $new = Join-Path $vlc $file
    New-Item -ItemType Directory -Force (Split-Path $new) | Out-Null
    Copy-Item -LiteralPath (Join-Path $From $file) $new
}
# The list of plugins, without which VLC opens every plugin at each start.
$run = Start-Process (Join-Path $From 'vlc-cache-gen.exe') "`"$(Join-Path $vlc 'plugins')`"" -Wait -PassThru -WindowStyle Hidden
if ($run.ExitCode -or -not (Test-Path (Join-Path $vlc 'plugins\plugins.dat'))) { throw 'Could not make the plugin list.' }
if ($temp) { Remove-Item $temp -Recurse -Force }
