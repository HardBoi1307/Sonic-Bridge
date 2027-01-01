# Sonic Bridge v9.3 — macOS Build & GitHub Release Guide

Sonic Bridge v9.3 natively supports **macOS 12 Monterey and newer** on both **Apple Silicon (M1/M2/M3/M4 `arm64`)** and **Intel (`x86_64`)** Macs, powered by native **CoreAudio Multi-Output Aggregate Devices**, automatic hardware **Drift Compensation**, and zero-CPU-overhead **0–500 ms per-device latency synchronization**.

---

## Option 1: Build Automatically via GitHub Actions (No Mac Required)

Because macOS binaries must be linked against Apple's `CoreAudio.framework` and `CoreFoundation.framework`, the fastest way to produce ready-to-download `.dmg` and `.zip` releases is via the included GitHub Actions workflow (`.github/workflows/build-macos.yml`):

1. Push this updated repository to your GitHub repo.
2. **Manual test build:** Open your repo on GitHub -> **Actions** -> **Build Sonic Bridge macOS (v9.3)** -> **Run workflow**.
   - In ~4–6 minutes, download the `SonicBridge-macOS-v9.3.0` artifact containing:
     - `SonicBridge-v9.3.0-macOS-Universal.dmg` & `.zip` (runs natively on both Apple Silicon and Intel)
     - `SonicBridge-v9.3.0-macOS-AppleSilicon-arm64.dmg` & `.zip`
     - `SonicBridge-v9.3.0-macOS-Intel-x86_64.dmg` & `.zip`
3. **Publish directly to GitHub Releases:**
   ```bash
   git tag v9.3.0
   git push origin v9.3.0
   ```
   GitHub Actions will automatically build all 6 `.dmg` / `.zip` installers and attach them to the `v9.3.0` Release alongside your Linux release.

---

## Option 2: Build Locally on a MacBook

Requires Xcode Command Line Tools (`xcode-select --install`) and Rust (`https://rustup.rs`).

```bash
chmod +x scripts/build-macos.sh

# Build Universal binary (Apple Silicon + Intel) + .app + .dmg + .zip
./scripts/build-macos.sh --arch universal

# Or build for a single architecture:
./scripts/build-macos.sh --arch arm64
./scripts/build-macos.sh --arch x86_64
```

Outputs are created in `dist/macos/`:
- `Sonic Bridge.app`
- `SonicBridge-v9.3.0-macOS-Universal.dmg`
- `SonicBridge-v9.3.0-macOS-Universal.zip`

---

## First-Launch Note for Unnotarized GitHub Releases

Since the build script uses ad-hoc code signing (`codesign --sign -`), macOS Gatekeeper may show an "unidentified developer" notice on first launch for users who download the `.dmg` from GitHub. Users can open it once with:
- **Right-click `Sonic Bridge.app` -> Open -> Open**, or
- `xattr -cr "/Applications/Sonic Bridge.app"` in Terminal.
