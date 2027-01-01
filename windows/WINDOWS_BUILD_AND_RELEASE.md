# Sonic Bridge v9.3 — Windows 10 & 11 (x86_64) Guide & GitHub Release

Sonic Bridge v9.3 runs natively on **Windows 10 and Windows 11 (64-bit `x86_64`)** using **Windows WASAPI** loopback capture and multi-endpoint playback — with simultaneous Bluetooth + wired output, `0–500 ms` per-device delay synchronization, drift compensation, 10-band EQ, App Mixer, System Tray, and all 8 themes (including GPU-accelerated Liquid Glass / PrismVeil).

---

## Quick Run (Pre-Built `SonicBridge.exe`)

1. Extract the `.zip` archive anywhere (e.g. `C:\Program Files\SonicBridge\` or your Desktop).
2. Double-click **`SonicBridge.exe`** — no installer or runtime dependencies required.
3. Toggle on 2 or more outputs (e.g., Bluetooth headphones + wired speakers) in **Home** or **Outputs**, then adjust **Delay Sync (0–500 ms)** on your wired output to eliminate echo.
4. Closing the window minimizes Sonic Bridge to the Windows System Tray (configure in **Settings -> General**).

*Note: Since GitHub community builds are unsigned, Windows SmartScreen may show a one-time notice on first launch — click **More info -> Run anyway**.*

---

## Option 1: Build Automatically via GitHub Actions (From Linux)

1. Push this repository to GitHub.
2. **Manual build:** Go to **Actions -> Build Sonic Bridge Windows (v9.3) -> Run workflow** to produce a native MSVC `SonicBridge.exe` and `SonicBridge-v9.3.0-Windows-x86_64.zip` on `windows-latest`.
3. **Publish to GitHub Releases:**
   ```bash
   git tag v9.3.0
   git push origin v9.3.0
   ```
   GitHub Actions will build and attach `SonicBridge.exe` and `SonicBridge-v9.3.0-Windows-x86_64.zip` directly to your Release alongside Linux and macOS builds.

---

## Option 2: Build Locally on Windows 10/11

Requires Rust (`https://rustup.rs`) with the MSVC toolchain:

```powershell
.\scripts\build-windows.ps1
```

Outputs are created in `target\release\SonicBridge.exe` and `dist\windows\SonicBridge-v9.3.0-Windows-x86_64.zip`.
