$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent $PSScriptRoot
$srcTauriDir = Join-Path $repoRoot 'src-tauri'
$cargoConfigDir = Join-Path $srcTauriDir '.cargo'
$cargoConfigPath = Join-Path $cargoConfigDir 'config.toml'

if (-not (Get-Command link.exe -ErrorAction SilentlyContinue)) {
    $vcvars = 'D:\App\Microsoft Visual Studio\2022\Community\VC\Auxiliary\Build\vcvars64.bat'
    if (-not (Test-Path $vcvars)) {
        Write-Error "vcvars64.bat not found at $vcvars"
        exit 1
    }
    $envLines = cmd.exe /c "`"$vcvars`" > nul 2>&1 && set"
    if ($LASTEXITCODE -ne 0) {
        Write-Error "vcvars64.bat failed with exit code $LASTEXITCODE"
        exit $LASTEXITCODE
    }
    foreach ($line in $envLines) {
        if ($line -match '^([^=]+)=(.*)$') {
            [System.Environment]::SetEnvironmentVariable($matches[1], $matches[2], 'Process')
        }
    }
}

$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
$registrySrcRoot = Join-Path $cargoHome 'registry\src'
$indexDir = $null
if (Test-Path $registrySrcRoot) {
    $found = Get-ChildItem -Path $registrySrcRoot -Directory -Filter 'index.crates.io-*' | Select-Object -First 1
    if ($found) {
        $indexDir = $found.FullName
    }
}
if (-not $indexDir) {
    $indexDir = Join-Path $registrySrcRoot 'index.crates.io-1949cf8c6b5b557f'
}
$indexBase = $indexDir.Replace('\', '/')

$expectedConfig = @"
[build]
rustflags = ["-C", "target-feature=+crt-static"]

[patch.crates-io]
serde = { path = "$indexBase/serde-1.0.229" }
serde_core = { path = "$indexBase/serde_core-1.0.229" }
serde_derive = { path = "$indexBase/serde_derive-1.0.229" }
"@

if (-not (Test-Path $cargoConfigDir)) {
    New-Item -ItemType Directory -Path $cargoConfigDir -Force | Out-Null
}
$needsWrite = $true
if (Test-Path $cargoConfigPath) {
    $currentConfig = Get-Content -Path $cargoConfigPath -Raw
    $normalizedCurrent = $currentConfig.Replace("`r`n", "`n").TrimEnd("`n")
    $normalizedExpected = $expectedConfig.Replace("`r`n", "`n").TrimEnd("`n")
    if ($normalizedCurrent -eq $normalizedExpected) {
        $needsWrite = $false
    }
}
if ($needsWrite) {
    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllText($cargoConfigPath, ($expectedConfig.Replace("`r`n", "`n") + "`n"), $utf8NoBom)
}

Push-Location $srcTauriDir
try {
    & cargo @args
    $cargoExit = $LASTEXITCODE
}
finally {
    Pop-Location
}
exit $cargoExit
