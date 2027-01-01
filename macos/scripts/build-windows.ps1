$ErrorActionPreference = "Stop"

Write-Host "=== 1. Running Rust Workspace Tests ===" -ForegroundColor Cyan
cargo test --workspace

Write-Host "=== 2. Building Native Windows Audio Engine CLI ===" -ForegroundColor Cyan
cargo build --release --bin sonicbridge-engine

Write-Host "=== 3. Installing Frontend Dependencies & Building Tauri v2 Windows Installers (NSIS + MSI) ===" -ForegroundColor Cyan
Push-Location apps\desktop
npm ci
npm run build
npx @tauri-apps/cli build --bundles nsis,msi
Pop-Location

Write-Host "Build complete! Installers are in apps\desktop\src-tauri\target\release\bundle\" -ForegroundColor Green
