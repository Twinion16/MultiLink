#!/usr/bin/env pwsh
# License and notice check for the Tauri crate, which has its own lockfile.
# Run with -UpdateNotices after a dependency change to rewrite THIRD_PARTY_NOTICES.md.
[CmdletBinding()]
param(
    [string]$Target = 'x86_64-pc-windows-msvc',
    [switch]$UpdateNotices
)

$ErrorActionPreference = 'Stop'
$desktopRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$noticesPath = Join-Path $desktopRoot 'THIRD_PARTY_NOTICES.md'

$allowed = @('MIT', 'Apache-2.0', 'Unlicense', 'Unicode-3.0', 'BSD-2-Clause', 'BSD-3-Clause')
# Approved per crate, not per license. Keep in sync with src-tauri/deny.toml.
$exceptions = @{
    'cssparser'        = 'MPL-2.0'
    'cssparser-macros' = 'MPL-2.0'
    'dtoa-short'       = 'MPL-2.0'
    'option-ext'       = 'MPL-2.0'
    'selectors'        = 'MPL-2.0'
    'foldhash'         = 'Zlib'
}

# An AND expression needs every part allowed; an OR expression needs one.
function Test-LicenseExpression {
    param([string]$Expression, [string[]]$Accepted)
    $tokens = [regex]::Matches(($Expression -replace '/', ' OR '), '\(|\)|[A-Za-z0-9][A-Za-z0-9.\-+]*') |
        ForEach-Object {
            switch -CaseSensitive ($_.Value) {
                'AND' { '-and' }
                'OR' { '-or' }
                '(' { '(' }
                ')' { ')' }
                'WITH' { throw "WITH expressions need an explicit decision: $Expression" }
                default { if ($Accepted -ccontains $_) { '$true' } else { '$false' } }
            }
        }
    # SPDX binds AND tighter than OR; PowerShell gives them equal precedence.
    $text = $tokens -join ' '
    if ($text -match '-and' -and $text -match '-or' -and $text -notmatch '\(') {
        throw "Ambiguous license expression: $Expression"
    }
    return [bool](& ([scriptblock]::Create($text)))
}

Push-Location (Join-Path $desktopRoot 'src-tauri')
try {
    $treeLines = @(& cargo tree --color never --locked --target $Target --edges normal,build,dev --prefix none --format '{p}|{l}')
    if ($LASTEXITCODE -ne 0) {
        throw "cargo tree failed with exit code $LASTEXITCODE"
    }
} finally {
    Pop-Location
}

$packages = @{}
foreach ($line in $treeLines) {
    if ([string]::IsNullOrWhiteSpace($line)) { continue }
    $match = [regex]::Match($line, '^(\S+) v([^ ]+)(?: \([^)]*\))*\|(.*)$')
    if (-not $match.Success) {
        throw "unexpected cargo tree line: $line"
    }
    $name = $match.Groups[1].Value
    if ($name -eq 'multilink-desktop') { continue }
    $version = $match.Groups[2].Value
    $packages["$name $version"] = [pscustomobject]@{
        name    = $name
        version = $version
        license = ($match.Groups[3].Value -replace ' \(\*\)$', '').Trim()
    }
}
# Ordinal order, so Windows PowerShell and PowerShell 7 produce the same table.
$keys = [string[]]@($packages.Keys)
[Array]::Sort($keys, [System.StringComparer]::Ordinal)
$packages = @($keys | ForEach-Object { $packages[$_] })
if ($packages.Count -eq 0) {
    throw 'cargo tree returned no packages'
}

$failures = @(foreach ($package in $packages) {
        $accepted = $allowed
        if ($exceptions.ContainsKey($package.name)) { $accepted += $exceptions[$package.name] }
        if (-not $package.license) {
            "$($package.name) $($package.version): missing license metadata"
        } elseif (-not (Test-LicenseExpression $package.license $accepted)) {
            "$($package.name) $($package.version): '$($package.license)' is not allowed"
        }
    })
if ($failures.Count -gt 0) {
    $failures | ForEach-Object { [Console]::Error.WriteLine("license check failed: $_") }
    exit 1
}

$rows = @($packages | ForEach-Object { '| `{0}` | `{1}` | {2} |' -f $_.name, $_.version, $_.license })
$marker = '| --- | --- | --- |'
$notices = (Get-Content -Raw -LiteralPath $noticesPath) -replace "`r`n", "`n"
$header = $notices.Substring(0, $notices.IndexOf($marker) + $marker.Length)
$expected = $header + "`n" + ($rows -join "`n") + "`n"
if ($UpdateNotices) {
    [System.IO.File]::WriteAllText($noticesPath, $expected)
} elseif ($notices -cne $expected) {
    [Console]::Error.WriteLine('apps/desktop/THIRD_PARTY_NOTICES.md is out of date. Run scripts/check-licenses.ps1 -UpdateNotices.')
    exit 1
}

Write-Host "Desktop license check passed: $($packages.Count) third-party packages for $Target."
