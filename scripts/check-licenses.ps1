#!/usr/bin/env pwsh
[CmdletBinding()]
param(
    [string]$MetadataPath
)

$ErrorActionPreference = 'Stop'
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
Push-Location $repoRoot
try {
    if ($MetadataPath) {
        $raw = Get-Content -Raw -LiteralPath $MetadataPath
    } else {
        $raw = (& cargo metadata --format-version 1 --locked | Out-String)
        if ($LASTEXITCODE -ne 0) {
            throw "cargo metadata failed with exit code $LASTEXITCODE"
        }
    }
    $metadata = $raw | ConvertFrom-Json
    $packages = @($metadata.packages | Sort-Object name, version)
    if ($packages.Count -eq 0) {
        throw 'cargo metadata returned no packages'
    }

    $allowed = @('MIT', 'Apache-2.0', 'Unlicense', 'Unicode-3.0')
    $allowedOperators = @('AND', 'OR', 'WITH')
    $failures = [System.Collections.Generic.List[string]]::new()

    foreach ($package in $packages) {
        $expression = $package.license
        if ([string]::IsNullOrWhiteSpace($expression)) {
            if ([string]::IsNullOrWhiteSpace($package.license_file)) {
                $failures.Add("$($package.name) $($package.version): missing license metadata")
            } else {
                $failures.Add("$($package.name) $($package.version): only license_file is set; add an explicit allowlist decision")
            }
            continue
        }
        $tokens = [regex]::Matches($expression, '[A-Za-z0-9][A-Za-z0-9.\-+]*') |
            ForEach-Object { $_.Value }
        foreach ($token in $tokens) {
            if ($allowedOperators -contains $token.ToUpperInvariant()) {
                continue
            }
            if ($allowed -notcontains $token) {
                $failures.Add("$($package.name) $($package.version): license token '$token' in '$expression' is not allowlisted")
            }
        }
    }

    if ($failures.Count -gt 0) {
        foreach ($failure in $failures) {
            [Console]::Error.WriteLine("license check failed: $failure")
        }
        exit 1
    }

    $noticesPath = Join-Path $repoRoot 'THIRD_PARTY_NOTICES.md'
    if (-not (Test-Path -LiteralPath $noticesPath)) {
        throw 'THIRD_PARTY_NOTICES.md is missing'
    }
    $notices = Get-Content -Raw -LiteralPath $noticesPath
    $thirdParty = @($packages | Where-Object { -not [string]::IsNullOrWhiteSpace($_.source) })
    $missingNotices = [System.Collections.Generic.List[string]]::new()
    foreach ($package in $thirdParty) {
        $rowPrefix = '| `' + $package.name + '` | `' + $package.version + '` |'
        if ($notices -notmatch [regex]::Escape($rowPrefix)) {
            $missingNotices.Add("$($package.name) $($package.version)")
        }
    }
    if ($missingNotices.Count -gt 0) {
        foreach ($missing in $missingNotices) {
            [Console]::Error.WriteLine("THIRD_PARTY_NOTICES.md is missing: $missing")
        }
        exit 1
    }

    Write-Host "License check passed: $($packages.Count) packages ($($thirdParty.Count) third-party) use allowlisted licenses ($($allowed -join ', '))."
    Write-Host "THIRD_PARTY_NOTICES.md lists every third-party package version."
} finally {
    Pop-Location
}
