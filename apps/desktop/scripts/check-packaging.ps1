[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$desktopRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$srcTauri = Join-Path $desktopRoot 'src-tauri'
$iconsDir = Join-Path $srcTauri 'icons'

function Check-Item {
    param(
        [string]$Name,
        [bool]$Present,
        [string]$Detail
    )
    $state = if ($Present) { 'OK' } else { 'MISSING' }
    Write-Output ("[{0,-7}] {1}: {2}" -f $state, $Name, $Detail)
}

Write-Output "=== MultiLink Desktop Packaging Prerequisites Check ==="
Write-Output "Workspace: $desktopRoot"
Write-Output ""

$nodeCmd = Get-Command node -ErrorAction SilentlyContinue
$cargoCmd = Get-Command cargo -ErrorAction SilentlyContinue
$rustcCmd = Get-Command rustc -ErrorAction SilentlyContinue
$distIndex = Join-Path $desktopRoot 'dist\index.html'
$signtool = 'C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\signtool.exe'
$webviewKey = Get-ItemProperty 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}' -ErrorAction SilentlyContinue
if (-not $webviewKey) {
    $webviewKey = Get-ItemProperty 'HKCU:\SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}' -ErrorAction SilentlyContinue
}

$msvcPresent = (Test-Path 'C:\Program Files (x86)\Microsoft Visual Studio\2022') -or (Test-Path 'C:\Program Files\Microsoft Visual Studio\2022')
$makensis = Get-Command makensis -ErrorAction SilentlyContinue
$wix = Get-Command wix -ErrorAction SilentlyContinue
$candle = Get-Command candle -ErrorAction SilentlyContinue
$tauriLocalCache = Join-Path $env:LOCALAPPDATA 'tauri'
$nsisCached = Test-Path (Join-Path $tauriLocalCache 'NSIS\makensis.exe')
$wixCached = (Test-Path (Join-Path $tauriLocalCache 'WixTools314\candle.exe')) -or (Test-Path (Join-Path $tauriLocalCache 'WixTools\candle.exe'))

Check-Item -Name 'Node.js' -Present ([bool]$nodeCmd) -Detail ($(if ($nodeCmd) { & node --version } else { 'Not found on PATH' }))
Check-Item -Name 'Frontend dist' -Present (Test-Path $distIndex) -Detail ($(if (Test-Path $distIndex) { $distIndex } else { 'Run npm run build' }))
Check-Item -Name 'Rust / Cargo' -Present ([bool]($cargoCmd -and $rustcCmd)) -Detail ($(if ($rustcCmd) { & rustc --version } else { 'Not found on PATH' }))
Check-Item -Name 'MSVC Build Tools' -Present $msvcPresent -Detail ($(if ($msvcPresent) { 'VS 2022 installation detected' } else { 'Install Desktop development with C++ workload' }))
Check-Item -Name 'Windows SDK signtool' -Present (Test-Path $signtool) -Detail ($(if (Test-Path $signtool) { $signtool } else { 'Windows SDK 10.0.26100.0 x64 signtool not found' }))
Check-Item -Name 'WebView2 Runtime' -Present ([bool]$webviewKey.pv) -Detail ($(if ($webviewKey.pv) { "Evergreen $($webviewKey.pv)" } else { 'WebView2 registry version not found' }))

$requiredIcons = @('32x32.png', '128x128.png', '128x128@2x.png', 'icon.ico')
foreach ($icon in $requiredIcons) {
    $p = Join-Path $iconsDir $icon
    $len = if (Test-Path $p) { (Get-Item $p).Length } else { 0 }
    Check-Item -Name "Icon $icon" -Present ($len -gt 500) -Detail "$len bytes"
}

Check-Item -Name 'NSIS (makensis)' -Present ([bool]$makensis -or $nsisCached) -Detail ($(if ($makensis) { $makensis.Source } elseif ($nsisCached) { 'Cached under %LOCALAPPDATA%\tauri\NSIS' } else { 'Not installed locally; Tauri downloads or requires NSIS for .exe installer' }))
Check-Item -Name 'WiX Toolset' -Present ([bool]($wix -or $candle) -or $wixCached) -Detail ($(if ($wix) { $wix.Source } elseif ($candle) { $candle.Source } elseif ($wixCached) { 'Cached under %LOCALAPPDATA%\tauri\WixTools*' } else { 'Not installed locally; Tauri downloads or requires WiX for .msi installer' }))
Check-Item -Name 'src-tauri Cargo.lock' -Present (Test-Path (Join-Path $srcTauri 'Cargo.lock')) -Detail 'Committed; every build and license check uses --locked'
Check-Item -Name 'Tauri Host IPC (PR 1-3)' -Present $true -Detail 'src-tauri links multilink-core and multilink-control; daemon settings/path IPC (CM-013) and G3 service remain pending'
Check-Item -Name 'Code Signing Cert (G5)' -Present $false -Detail 'Pending G5 release approval; no certificateThumbprint configured in tauri.conf.json'

Write-Output ""
Write-Output "Note: VBSCRIPT optional Windows capability check requires elevation (skipped as standard user); required only for MSI installers, not NSIS."
