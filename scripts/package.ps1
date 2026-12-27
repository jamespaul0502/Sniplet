<#
.SYNOPSIS
    Sniplet Windows NSIS installer packaging script (Vue 3 + TypeScript + Tauri v2 + Rust).

.DESCRIPTION
    Steps:
      1. Install frontend dependencies if missing (including @tauri-apps/cli)
      2. Optionally run frontend typecheck, Vitest, and Rust cargo tests (-RunTests)
      3. Load MSVC build environment and run `tauri build --bundles nsis`
      4. Optionally run binary smoke checks (--smoke-test-exit & --smoke-pin-test)
      5. Copy the generated NSIS .exe installer directly to release\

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
$version = if ($tauriConf.version) { [string]$tauriConf.version } else { '1.2.0' }

if (-not $OutDir) {
    $OutDir = Join-Path $repoRoot 'release'
}

$cargoOfflineArgs = if ($Online) { @() } else { @('--offline') }

function Write-Step([string]$Message) {
    Write-Host ""
    Write-Host "==> $Message" -ForegroundColor Cyan
}

# 1. Ensure frontend dependencies (including @tauri-apps/cli) are installed
$tauriBin = Join-Path $frontendDir 'node_modules\.bin\tauri.cmd'
if (-not $SkipFrontendInstall -and -not (Test-Path $tauriBin)) {
    Write-Step "Installing frontend dependencies (pnpm install)"
    & pnpm --dir $frontendDir install
    if ($LASTEXITCODE -ne 0) {
        throw "Frontend dependency install failed (exit code $LASTEXITCODE)"
    }
}
if (-not (Test-Path $tauriBin)) {
    throw "Tauri CLI not found at $tauriBin. Run 'pnpm --dir frontend install' first."
}

# 2. Optional test suite
if ($RunTests) {
    Write-Step "Running frontend typecheck (vue-tsc)"
    & pnpm --dir $frontendDir typecheck
    if ($LASTEXITCODE -ne 0) {
        throw "Frontend typecheck failed (exit code $LASTEXITCODE)"
    }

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

# 3. Load MSVC toolchain env & ensure .cargo/config.toml is synced
if (-not (Get-Command link.exe -ErrorAction SilentlyContinue)) {
    $vcvars = 'D:\App\Microsoft Visual Studio\2022\Community\VC\Auxiliary\Build\vcvars64.bat'
    if (-not (Test-Path $vcvars)) {
        throw "vcvars64.bat not found at $vcvars"
    }
    Write-Step "Loading MSVC x64 environment"
    $envLines = cmd.exe /c "`"$vcvars`" > nul 2>&1 && set"
    if ($LASTEXITCODE -ne 0) {
        throw "vcvars64.bat failed with exit code $LASTEXITCODE"
    }
    foreach ($line in $envLines) {
        if ($line -match '^([^=]+)=(.*)$') {
            [System.Environment]::SetEnvironmentVariable($matches[1], $matches[2], 'Process')
        }
    }
}

# 4. Run Tauri v2 NSIS build from repoRoot
Write-Step "Building Windows NSIS installer ($productName v$version)"
Push-Location $repoRoot
try {
    $tauriArgs = @('build', '--bundles', 'nsis')
    if (-not $Online) {
        $tauriArgs += @('--', '--offline')
    }
    & $tauriBin @tauriArgs
    if ($LASTEXITCODE -ne 0) {
        throw "Tauri NSIS build failed (exit code $LASTEXITCODE)"
    }
}
finally {
    Pop-Location
}

# 4b. Apply custom NSIS reinstall.nsh ("Do not uninstall" first & default on upgrade) and recompile NSIS installer
$customReinstallNsh = Join-Path $srcTauriDir 'nsis\reinstall.nsh'
$nsisWorkDir = Join-Path $srcTauriDir 'target\release\nsis\x64'
$nsisScript = Join-Path $nsisWorkDir 'installer.nsi'
if ((Test-Path $customReinstallNsh) -and (Test-Path $nsisScript)) {
    $tauriCacheDir = Join-Path $env:LOCALAPPDATA 'tauri'
    $makensisExe = Join-Path $tauriCacheDir 'NSIS\makensis.exe'
    if (-not (Test-Path $makensisExe) -and (Test-Path $tauriCacheDir)) {
        $foundMakensis = Get-ChildItem -Path $tauriCacheDir -Directory -Filter 'NSIS*' -ErrorAction SilentlyContinue |
            Sort-Object Name -Descending |
            ForEach-Object { Join-Path $_.FullName 'makensis.exe' } |
            Where-Object { Test-Path $_ } |
            Select-Object -First 1
        if ($foundMakensis) {
            $makensisExe = $foundMakensis
        }
    }
    if (-not (Test-Path $makensisExe)) {
        $makensisCmd = Get-Command makensis.exe -ErrorAction SilentlyContinue
        if ($makensisCmd) {
            $makensisExe = $makensisCmd.Source
        }
    }
    if (-not (Test-Path $makensisExe)) {
        throw "makensis.exe not found under $tauriCacheDir; cannot compile custom reinstall.nsh"
    }

    Write-Step "Applying custom NSIS reinstall.nsh (default: Do not uninstall) and recompiling installer"
    $targetReinstallNsh = Join-Path $nsisWorkDir 'pages\reinstall.nsh'
    Copy-Item -LiteralPath $customReinstallNsh -Destination $targetReinstallNsh -Force

    Push-Location $nsisWorkDir
    try {
        $pluginsRoot = Join-Path $tauriCacheDir 'NSIS-plugins'
        & $makensisExe /V2 "/DADDITIONALPLUGINSPATH=$pluginsRoot" 'installer.nsi'
        if ($LASTEXITCODE -ne 0) {
            throw "makensis.exe failed compiling custom reinstall.nsh (exit code $LASTEXITCODE)"
        }
    }
    finally {
        Pop-Location
    }

    $recompiledOutput = Join-Path $nsisWorkDir 'nsis-output.exe'
    if (-not (Test-Path $recompiledOutput)) {
        throw "Recompiled NSIS output not found: $recompiledOutput"
    }
    $bundleInstallerPath = Join-Path $srcTauriDir ("target\release\bundle\nsis\{0}_{1}_x64-setup.exe" -f $productName, $version)
    Copy-Item -LiteralPath $recompiledOutput -Destination $bundleInstallerPath -Force
    Write-Host "  Custom reinstall.nsh compiled into $bundleInstallerPath" -ForegroundColor Green
}

$builtExe = Join-Path $srcTauriDir 'target\release\sniplet.exe'
if (-not (Test-Path $builtExe)) {
    throw "Release binary not found: $builtExe"
}

# 4c. Verify embedded PE icon in sniplet.exe matches src-tauri\icons\icon.ico
$expectedIcoPath = Join-Path $srcTauriDir 'icons\icon.ico'
if (-not (Test-Path $expectedIcoPath)) {
    throw "Expected app icon not found: $expectedIcoPath"
}
Write-Step "Verifying embedded icon in sniplet.exe matches icons\icon.ico"
Add-Type -AssemblyName System.Drawing
$expectedIcon = New-Object System.Drawing.Icon($expectedIcoPath, 32, 32)
$exeIcon = [System.Drawing.Icon]::ExtractAssociatedIcon($builtExe)
try {
    $expectedBmp = $expectedIcon.ToBitmap()
    $exeBmp = $exeIcon.ToBitmap()
    try {
        if ($expectedBmp.Width -ne $exeBmp.Width -or $expectedBmp.Height -ne $exeBmp.Height) {
            throw "Embedded icon dimension mismatch: sniplet.exe=$($exeBmp.Width)x$($exeBmp.Height) vs icon.ico=$($expectedBmp.Width)x$($expectedBmp.Height)"
        }
        $diffPixels = 0
        for ($y = 0; $y -lt $expectedBmp.Height; $y++) {
            for ($x = 0; $x -lt $expectedBmp.Width; $x++) {
                $p1 = $expectedBmp.GetPixel($x, $y)
                $p2 = $exeBmp.GetPixel($x, $y)
                if ($p1.A -ne $p2.A -or $p1.R -ne $p2.R -or $p1.G -ne $p2.G -or $p1.B -ne $p2.B) {
                    $diffPixels++
                }
            }
        }
        if ($diffPixels -gt 0) {
            throw "Embedded icon in sniplet.exe does not match $expectedIcoPath ($diffPixels differing pixels in 32x32 bitmap). Check Cargo build.rs rerun-if-changed cache."
        }
        Write-Host "  Verified: sniplet.exe embedded 32x32 icon matches icons\icon.ico (0 differing pixels)" -ForegroundColor Green
    }
    finally {
        $expectedBmp.Dispose()
        $exeBmp.Dispose()
    }
}
finally {
    $expectedIcon.Dispose()
    $exeIcon.Dispose()
}

# 5. Binary smoke verification
if (-not $SkipSmokeTest) {
    $tmpExitReport = Join-Path ([System.IO.Path]::GetTempPath()) ("sniplet-smoke-exit-$PID-" + [guid]::NewGuid().ToString('N') + '.json')
    $tmpPinReport = Join-Path ([System.IO.Path]::GetTempPath()) ("sniplet-smoke-pin-$PID-" + [guid]::NewGuid().ToString('N') + '.json')
    try {
        Write-Step "Running Release binary smoke check (--smoke-test-exit)"
        $procExit = Start-Process -FilePath $builtExe -ArgumentList @('--smoke-test-exit', '--report-file', $tmpExitReport) -Wait -PassThru -NoNewWindow
        if ($procExit.ExitCode -ne 0) {
            throw "Binary smoke check (--smoke-test-exit) failed (exit code $($procExit.ExitCode))"
        }
        if (-not (Test-Path $tmpExitReport)) {
            throw "Smoke exit report file was not created: $tmpExitReport"
        }

        Write-Step "Running Release binary smoke check (--smoke-pin-test)"
        $procPin = Start-Process -FilePath $builtExe -ArgumentList @('--smoke-pin-test', '--report-file', $tmpPinReport) -Wait -PassThru -NoNewWindow
        if ($procPin.ExitCode -ne 0) {
            throw "Binary smoke check (--smoke-pin-test) failed (exit code $($procPin.ExitCode))"
        }
        if (-not (Test-Path $tmpPinReport)) {
            throw "Smoke pin report file was not created: $tmpPinReport"
        }
    }
    finally {
        Remove-Item -LiteralPath $tmpExitReport -Force -ErrorAction SilentlyContinue
        Remove-Item -LiteralPath $tmpPinReport -Force -ErrorAction SilentlyContinue
    }
}

# 6. Copy NSIS installer directly to OutDir
$nsisDir = Join-Path $srcTauriDir 'target\release\bundle\nsis'
$installerFile = Get-ChildItem -Path $nsisDir -Filter '*-setup.exe' -ErrorAction SilentlyContinue |
    Sort-Object LastWriteTime -Descending |
    Select-Object -First 1

if (-not $installerFile) {
    throw "NSIS installer (*-setup.exe) not found in $nsisDir"
}

Write-Step "Copying NSIS installer to $OutDir"
if (-not (Test-Path $OutDir)) {
    New-Item -ItemType Directory -Path $OutDir -Force | Out-Null
}

Get-ChildItem -Path $OutDir -Filter "$productName*_x64-setup.exe" -ErrorAction SilentlyContinue |
    Remove-Item -Force -ErrorAction SilentlyContinue

$outputInstallerPath = Join-Path $OutDir $installerFile.Name
Copy-Item -LiteralPath $installerFile.FullName -Destination $outputInstallerPath -Force
try {
    Start-Process ie4uinit.exe -ArgumentList '-show' -NoNewWindow -Wait -ErrorAction SilentlyContinue
} catch {
    # Ignore Explorer icon-cache refresh failures on headless/restricted shells
}

$installerHash = (Get-FileHash -LiteralPath $outputInstallerPath -Algorithm SHA256).Hash.ToLowerInvariant()
$installerSizeMb = [Math]::Round((Get-Item -LiteralPath $outputInstallerPath).Length / 1MB, 2)

Write-Host ""
Write-Host "Installer package complete!" -ForegroundColor Green
Write-Host "  Version:   $productName v$version (Windows x64 NSIS)"
Write-Host "  Installer: $outputInstallerPath ($installerSizeMb MB)"
Write-Host "  SHA256:    $installerHash"
