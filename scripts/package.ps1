<#
.SYNOPSIS
    Sniplet Windows one-click packaging script (Vue 3 + TypeScript + Tauri v2 + Rust static CRT).

.DESCRIPTION
    Steps:
      1. Build Vue 3 + TypeScript frontend (vue-tsc + vite build -> frontend/dist)
      2. Optionally run frontend Vitest and Rust cargo tests (-RunTests)
      3. Build Rust Release static-CRT executable via scripts/cargo-env.ps1
      4. Optionally run binary smoke check (--smoke-test-exit)
      5. Assemble portable folder, ZIP archive, and SHA-256 checksums under release/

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

# 5. Assemble portable bundle, ZIP archive, and SHA-256 checksum file
Write-Step "Packaging portable Windows x64 bundle"
if (-not (Test-Path $OutDir)) {
    New-Item -ItemType Directory -Path $OutDir -Force | Out-Null
}

$bundleBaseName = "$productName-v$version-win64"
$stageDir = Join-Path $OutDir $bundleBaseName
$zipPath = Join-Path $OutDir "$bundleBaseName.zip"
$checksumPath = Join-Path $OutDir "$bundleBaseName.sha256.txt"

if (Test-Path $stageDir) {
    Remove-Item -LiteralPath $stageDir -Recurse -Force
}
New-Item -ItemType Directory -Path $stageDir -Force | Out-Null

$targetExeName = "$productName.exe"
Copy-Item -LiteralPath $builtExe -Destination (Join-Path $stageDir $targetExeName) -Force

$readmePath = Join-Path $repoRoot 'README.md'
if (Test-Path $readmePath) {
    Copy-Item -LiteralPath $readmePath -Destination (Join-Path $stageDir 'README.md') -Force
}

if (Test-Path $zipPath) {
    Remove-Item -LiteralPath $zipPath -Force
}
Compress-Archive -Path (Join-Path $stageDir '*') -DestinationPath $zipPath -CompressionLevel Optimal -Force

$exeHash = (Get-FileHash -LiteralPath (Join-Path $stageDir $targetExeName) -Algorithm SHA256).Hash.ToLowerInvariant()
$zipHash = (Get-FileHash -LiteralPath $zipPath -Algorithm SHA256).Hash.ToLowerInvariant()
$checksumContent = @(
    "$exeHash  $bundleBaseName/$targetExeName"
    "$zipHash  $bundleBaseName.zip"
) -join "`n"
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
[System.IO.File]::WriteAllText($checksumPath, ($checksumContent + "`n"), $utf8NoBom)

$exeSizeMb = [Math]::Round((Get-Item -LiteralPath (Join-Path $stageDir $targetExeName)).Length / 1MB, 2)
$zipSizeMb = [Math]::Round((Get-Item -LiteralPath $zipPath).Length / 1MB, 2)

Write-Host ""
Write-Host "Package complete!" -ForegroundColor Green
Write-Host "  Version:  $productName v$version (Windows x64)"
Write-Host "  Folder:   $stageDir"
Write-Host "  Binary:   $targetExeName ($exeSizeMb MB) | SHA256: $exeHash"
Write-Host "  Archive:  $zipPath ($zipSizeMb MB) | SHA256: $zipHash"
Write-Host "  Checksum: $checksumPath"
