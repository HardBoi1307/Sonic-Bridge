param(
    [string]$Version = "9.3.0",
    [switch]$SkipTests
)

$ErrorActionPreference = "Stop"

$RootDir = Split-Path -Parent $PSScriptRoot
Set-Location $RootDir

Write-Host "=== Sonic Bridge v$Version — Native Windows x86_64 Builder ===" -ForegroundColor Cyan

if (-not $SkipTests) {
    Write-Host "1. Running Rust workspace unit tests..." -ForegroundColor Yellow
    cargo test --workspace
}

Write-Host "2. Building SonicBridge.exe (release, x86_64)..." -ForegroundColor Yellow
cargo build --release -p sonicbridge-gui

$ExePath = Join-Path $RootDir "target\release\SonicBridge.exe"
if (-not (Test-Path $ExePath)) {
    throw "Expected executable not found at $ExePath"
}

$OutDir = Join-Path $RootDir "dist\windows"
$StageDir = Join-Path $OutDir "SonicBridge-v$Version-Windows-x86_64"
$ZipPath = Join-Path $OutDir "SonicBridge-v$Version-Windows-x86_64.zip"

if (Test-Path $StageDir) { Remove-Item $StageDir -Recurse -Force }
if (Test-Path $ZipPath) { Remove-Item $ZipPath -Force }
New-Item -ItemType Directory -Path $StageDir -Force | Out-Null

Copy-Item $ExePath -Destination (Join-Path $StageDir "SonicBridge.exe")
if (Test-Path (Join-Path $RootDir "WINDOWS_BUILD_AND_RELEASE.md")) {
    Copy-Item (Join-Path $RootDir "WINDOWS_BUILD_AND_RELEASE.md") -Destination (Join-Path $StageDir "README.txt")
}

Write-Host "3. Packaging $ZipPath..." -ForegroundColor Yellow
Compress-Archive -Path "$StageDir\*" -DestinationPath $ZipPath -CompressionLevel Optimal

$SizeMB = [Math]::Round((Get-Item $ExePath).Length / 1MB, 2)
Write-Host ""
Write-Host "Build complete!" -ForegroundColor Green
Write-Host "  Executable : $ExePath ($SizeMB MB)"
Write-Host "  ZIP archive: $ZipPath"
