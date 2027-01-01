# SonicBridge — Open-Source Windows Audio Management Suite

SonicBridge is an original, clean-room Windows 10/11 audio management application built in **Rust** (native WASAPI Core Audio + zero-allocation DSP + RNNoise + ChaCha20-Poly1305 LAN Bridge + SQLite) and **Tauri v2 + React 19 + TypeScript**.

## Core Capabilities
- **Multi-Device WASAPI Output Engine**: Stream Windows system audio simultaneously to Bluetooth headphones, wired 3.5mm headsets, USB DACs, and HDMI soundbars via WASAPI Loopback (`AUDCLNT_STREAMFLAGS_LOOPBACK`) and independent MMCSS `"Pro Audio"` render threads.
- **Per-Device DSP & Sync**: Independent volume (0–150%), mute, L/R balance, 10-band parametric biquad EQ, soft limiter, millisecond latency compensation (`+0 ms` to `+500 ms`), clock-drift monitoring, underrun tracking, and cross-correlation delay calibration.
- **Per-Application Audio Routing**: Enumerates active Windows audio sessions (`IAudioSessionManager2` / `ISimpleAudioVolume`) with persistent per-app routing rules and volume/mute controls.
- **Audio Profiles & Hotkeys**: 7 built-in profiles (*Movie Night*, *Gaming*, *Late-Night Gaming*, *Music*, *Focus Work*, *Streaming*, *Custom Profile*), `Ctrl+1..7` shortcuts, duplicate/rename/delete, and JSON import/export backed by SQLite.
- **Real-Time Voice Changer & RNNoise**: Overlap-add pitch shifting, formant shaping, ring-mod Robot, Walkie-Talkie bandpass, Deep Radio, Anonymous, and Custom presets paired with pure-Rust **RNNoise** (`nnnoiseless`) neural noise suppression.
- **Cross-Computer Audio Bridge & Spatial Ear Separation**: Automatic UDP LAN discovery, 4-digit PIN HMAC-SHA256 authentication, ChaCha20-Poly1305 encrypted stereo UDP audio, jitter buffer, and Spatial Ear Separation (Left = Work Laptop, Right = Personal PC, Stereo Combined, or Swapped).

## Project Structure
```text
sonicbridge/
├── Cargo.toml                         # Rust workspace root
├── crates/
│   ├── audio-dsp/                     # Zero-alloc RT DSP (ringbuf, resampler, delay, 10-band EQ, RNNoise, voice, spatial)
│   ├── audio-bridge/                  # LAN discovery, 4-digit PIN auth, ChaCha20-Poly1305 UDP audio bridge
│   ├── audio-storage/                 # Bundled SQLite persistence (profiles, devices, app rules, voice presets)
│   ├── audio-engine/                  # Native Windows WASAPI Core Audio engine + state controller
│   └── sonicbridge-cli/               # Standalone CLI/diagnostics executable (sonicbridge-engine.exe)
├── apps/desktop/                      # Tauri v2 + React 19 + TypeScript + Tailwind desktop UI
│   ├── src/                           # 8-section dark/light studio interface
│   └── src-tauri/                     # Tauri v2 Rust IPC backend + NSIS/MSI installer config
├── scripts/build-windows.ps1          # Windows build & installer script
└── docs/
    ├── RESEARCH_AND_ARCHITECTURE.md   # Phase 1 PairPlay research & architecture report
    ├── TESTING_REPORT.md              # Automated & hardware testing report
    └── TROUBLESHOOTING.md             # Setup & troubleshooting guide
```

## Development Setup (Windows 10/11)
1. Install **Rust** (`rustup` stable MSVC toolchain), **Node.js 22+**, and **Visual Studio C++ Build Tools** (Desktop development with C++ + Windows 10/11 SDK).
2. Run Rust tests:
   ```powershell
   cargo test --workspace
   ```
3. Install frontend dependencies and launch the Tauri desktop app in dev mode:
   ```powershell
   cd apps\desktop
   npm install
   npx tauri dev
   ```
4. Build the production Windows executable and NSIS/MSI installers:
   ```powershell
   .\scripts\build-windows.ps1
   ```

## Virtual Microphone Setup (Voice Changer)
To expose processed microphone audio to Discord, Zoom, Google Meet, OBS, and games, install a Windows virtual audio cable such as **VB-Cable** (`vb-audio.com`). SonicBridge automatically detects the virtual audio endpoint and displays its live status in the Voice Changer view.
