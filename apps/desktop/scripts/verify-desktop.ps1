[CmdletBinding()]
param(
    [switch]$SkipE2E
)

$ErrorActionPreference = 'Stop'
$desktopRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
Push-Location $desktopRoot
try {
    Write-Host '=== MultiLink Desktop Typecheck ==='
    & npm run typecheck
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    Write-Host '=== MultiLink Desktop Unit Tests ==='
    & npm run test
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    Write-Host '=== MultiLink Desktop Production Build ==='
    & npm run build
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    if (-not $SkipE2E) {
        Write-Host '=== MultiLink Desktop Playwright E2E ==='
        & npm run test:e2e
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

        Write-Host '=== MultiLink Desktop Built-Bundle Smoke Test ==='
        & npm run test:smoke
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    }

    Write-Host 'Desktop verification passed.'
} finally {
    Pop-Location
}
