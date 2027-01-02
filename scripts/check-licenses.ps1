#!/usr/bin/env pwsh
[CmdletBinding()]
param(
    [string]$Target = 'x86_64-pc-windows-msvc'
)

$ErrorActionPreference = 'Stop'
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
Push-Location $repoRoot
try {
    # Inventory the dependency graph that is actually built for the selected
    # target (normal, build and dev edges). Optional/target-fenced crates that
    # are present in Cargo.lock but never selected are not part of the build.
    $treeLines = @(& cargo tree --workspace --locked --target $Target --edges normal,build,dev --prefix none --format '{p}|{l}')
    if ($LASTEXITCODE -ne 0) {
        throw "cargo tree failed with exit code $LASTEXITCODE"
    }

    $packages = @{}
    foreach ($line in $treeLines) {
        if ([string]::IsNullOrWhiteSpace($line)) { continue }
        $match = [regex]::Match($line, '^(\S+) v([^ ]+)(?: \([^)]*\))?\|(.+)$')
        if (-not $match.Success) {
            throw "unexpected cargo tree line: $line"
        }
        $name = $match.Groups[1].Value
        $version = $match.Groups[2].Value
        $licenseExpression = $match.Groups[3].Value -replace ' \(\*\)$', ''
        $key = "$name`t$version"
        if (-not $packages.ContainsKey($key)) {
            $packages[$key] = [pscustomobject]@{
                name = $name
                version = $version
                license = $licenseExpression
            }
        }
    }
    $packages = @($packages.Values | Sort-Object name, version)
    if ($packages.Count -eq 0) {
        throw 'cargo tree returned no packages'
    }

    $metadataJson = (& cargo metadata --format-version 1 --locked --no-deps | Out-String)
    if ($LASTEXITCODE -ne 0) {
        throw "cargo metadata failed with exit code $LASTEXITCODE"
    }
    $metadata = $metadataJson | ConvertFrom-Json
    $workspaceIds = @($metadata.workspace_members)
    $workspacePackages = @{}
    foreach ($package in $metadata.packages) {
        if ($workspaceIds -contains $package.id) {
            $workspacePackages["$($package.name)`t$($package.version)"] = $true
        }
    }

    $allowed = @('MIT', 'Apache-2.0', 'Unlicense', 'Unicode-3.0', 'BSD-2-Clause', 'BSD-3-Clause')
    $allowedOperators = @('AND', 'OR', 'WITH')
    $failures = [System.Collections.Generic.List[string]]::new()

    foreach ($package in $packages) {
        $expression = $package.license
        if ([string]::IsNullOrWhiteSpace($expression)) {
            $failures.Add("$($package.name) $($package.version): missing license metadata")
            continue
        }
        $tokens = [regex]::Matches($expression, '[A-Za-z0-9][A-Za-z0-9.\-+]*') |
            ForEach-Object { $_.Value }
        foreach ($token in $tokens) {
            if ($allowedOperators -contains $token.ToUpperInvariant()) {
                continue
            }
            # Only the pinned fuzz harness bundles the NCSA-licensed LLVM runtime.
            if ($package.name -eq 'libfuzzer-sys' -and $package.version -eq '0.4.13' -and $token -eq 'NCSA') {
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
    $thirdParty = @($packages | Where-Object {
            -not $workspacePackages.ContainsKey("$($_.name)`t$($_.version)")
        })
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

    Write-Host "License check passed: $($packages.Count) packages ($($thirdParty.Count) third-party) use allowlisted licenses ($($allowed -join ', ')) for target $Target."
    Write-Host "THIRD_PARTY_NOTICES.md lists every third-party package version."
} finally {
    Pop-Location
}
