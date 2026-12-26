<#
.SYNOPSIS
    Sniplet Windows one-click packaging script (Vue 3 + TypeScript + Tauri v2 + Rust static CRT).

.DESCRIPTION
    Steps:
      1. Build Vue 3 + TypeScript frontend (vue-tsc + vite build -> frontend/dist)
      2. Optionally run frontend Vitest and Rust cargo tests (-RunTests)
      3. Build Rust Release static-CRT executable via scripts/cargo-env.ps1
      4. Optionally run binary smoke check (--smoke-test-exit)
      5. Copy release executable directly to release\Sniplet.exe

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts/package.ps1
    powershell -ExecutionPolicy Bypass -File scripts/package.ps1 -RunTests
    powershell -ExecutionPolicy Bypass -File scripts/package.ps1 -OutDir D:\Artifacts
#>
[CmdletBinding()]
param(
    [switch]$RunTests,
    [switch]$SkipSmokeTest,
    [switch]$SkipFrontendInstall,
    [switch]$Online,
    [string]$OutDir = ''
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$repoRoot = Split-Path -Parent $PSScriptRoot
$frontendDir = Join-Path $repoRoot 'frontend'
$srcTauriDir = Join-Path $repoRoot 'src-tauri'
$cargoEnvScript = Join-Path $PSScriptRoot 'cargo-env.ps1'
$tauriConfPath = Join-Path $srcTauriDir 'tauri.conf.json'

if (-not (Test-Path $tauriConfPath)) {
    throw "Tauri config not found: $tauriConfPath"
}

$tauriConf = Get-Content -Path $tauriConfPath -Raw -Encoding UTF8 | ConvertFrom-Json
$productName = if ($tauriConf.productName) { [string]$tauriConf.productName } else { 'Sniplet' }
$version = if ($tauriConf.version) { [string]$tauriConf.version } else { '0.1.0' }

if (-not $OutDir) {
    $OutDir = Join-Path $repoRoot 'release'
}

$cargoOfflineArgs = if ($Online) { @() } else { @('--offline') }

function Write-Step([string]$Message) {
    Write-Host ""
    Write-Host "==> $Message" -ForegroundColor Cyan
}

# 1. Frontend dependencies & build
$nodeModulesDir = Join-Path $frontendDir 'node_modules'
if (-not $SkipFrontendInstall -and -not (Test-Path $nodeModulesDir)) {
    Write-Step "Installing frontend dependencies (pnpm install)"
    & pnpm --dir $frontendDir install
    if ($LASTEXITCODE -ne 0) {
        throw "Frontend dependency install failed (exit code $LASTEXITCODE)"
    }
}

Write-Step "Building frontend (vue-tsc + vite build)"
& pnpm --dir $frontendDir build
if ($LASTEXITCODE -ne 0) {
    throw "Frontend build failed (exit code $LASTEXITCODE)"
}

# 2. Optional test suite
if ($RunTests) {
    Write-Step "Running frontend unit tests (Vitest)"
    & pnpm --dir $frontendDir test
    if ($LASTEXITCODE -ne 0) {
        throw "Frontend tests failed (exit code $LASTEXITCODE)"
    }

    Write-Step "Running Rust unit and integration tests (cargo test)"
    $cargoTestArgs = @('test') + $cargoOfflineArgs
    & $cargoEnvScript @cargoTestArgs
    if ($LASTEXITCODE -ne 0) {
        throw "Rust tests failed (exit code $LASTEXITCODE)"
    }
}

# 3. Rust Release build
Write-Step "Building Rust Release executable ($productName v$version)"
$cargoBuildArgs = @('build', '--release') + $cargoOfflineArgs
& $cargoEnvScript @cargoBuildArgs
if ($LASTEXITCODE -ne 0) {
    throw "Rust Release build failed (exit code $LASTEXITCODE)"
}

$builtExe = Join-Path $srcTauriDir 'target\release\sniplet.exe'
if (-not (Test-Path $builtExe)) {
    throw "Release binary not found: $builtExe"
}

# 4. Binary smoke verification
if (-not $SkipSmokeTest) {
    Write-Step "Running Release binary smoke check (--smoke-test-exit)"
    & $builtExe --smoke-test-exit
    if ($LASTEXITCODE -ne 0) {
        throw "Binary smoke check failed (exit code $LASTEXITCODE)"
    }
}

# 5. Copy release executable directly to OutDir
Write-Step "Copying release executable to $OutDir"
if (-not (Test-Path $OutDir)) {
    New-Item -ItemType Directory -Path $OutDir -Force | Out-Null
}

$targetExeName = "$productName.exe"
$outputExePath = Join-Path $OutDir $targetExeName
Copy-Item -LiteralPath $builtExe -Destination $outputExePath -Force

$exeHash = (Get-FileHash -LiteralPath $outputExePath -Algorithm SHA256).Hash.ToLowerInvariant()
$exeSizeMb = [Math]::Round((Get-Item -LiteralPath $outputExePath).Length / 1MB, 2)

Write-Host ""
Write-Host "Package complete!" -ForegroundColor Green
Write-Host "  Version: $productName v$version (Windows x64)"
Write-Host "  Output:  $outputExePath ($exeSizeMb MB)"
Write-Host "  SHA256:  $exeHash"
