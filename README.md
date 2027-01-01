# Sonic Bridge

Cross-platform simultaneous multi-device audio routing and latency synchronization for **Linux**, **macOS**, and **Windows**.

## Team & Contributors

| Name | GitHub | Role |
| :--- | :--- | :--- |
| **Aakash Aman** | [@HardBoi1307](https://github.com/HardBoi1307) | Developer |
| **Rishav Raj** | [@saysenophell-ui](https://github.com/saysenophell-ui) | Contributor (Core Ideation & Concept) |

> **Download the latest release assets from the [Releases page](https://github.com/HardBoi1307/Sonic-Bridge/releases).**

## Features

- **Simultaneous Multi-Device Output Routing** — Stream system audio across multiple output devices simultaneously (PipeWire/PulseAudio on Linux, native CoreAudio Multi-Output Aggregate Devices on macOS, and native WASAPI loopback/multi-endpoint playback on Windows).
- **Per-Device Latency Sync & Drift Compensation** — Synchronize wired, Bluetooth, and USB outputs with `0–500 ms` per-device latency compensation and automatic hardware clock-drift compensation.
- **10-Band Equalizer & Profiles** — Tune a 10-band equalizer with saved audio profiles and quick-switch hotkeys.
- **Per-App Audio Mixer** — Adjust running applications separately from a unified interface.
- **Hardware Port / Jack Retasking (Linux)** — Analyze rear analog 3.5 mm motherboard jacks and switch jack functions (e.g., Headphone Output, Line In, Front Speaker Out) with reboot persistence.
- **Device Bridge & Spatial Ear Separation** — Pair two computers over your local network using a 4-digit PIN to hear both through one headset, stereo-combined or split per ear.
- **Virtual Microphone & RNNoise** — Virtual microphone detection paired with neural noise suppression.
- **Native Desktop Experience** — Lightweight Rust GUI with Light, Dark, OLED Dark, and Liquid Glass / PrismVeil themes and optional system tray integration.

## Platform Support

| Platform | Status | Audio Backend |
| :--- | :--- | :--- |
| **Linux (x86-64)** | Available ([v9.3 Release](https://github.com/HardBoi1307/Sonic-Bridge/releases/tag/v9.3)) | PipeWire / PulseAudio |
| **macOS 12+ (Apple Silicon & Intel)** | Available ([v9.3 Release](https://github.com/HardBoi1307/Sonic-Bridge/releases/tag/v9.3) — Source & Builder) | CoreAudio |
| **Windows 10 & 11 (x86_64)** | Available ([v9.3 Release](https://github.com/HardBoi1307/Sonic-Bridge/releases/tag/v9.3)) | WASAPI |

## Download & Setup

Grab the latest packages directly from the [GitHub Releases page](https://github.com/HardBoi1307/Sonic-Bridge/releases/tag/v9.3).

### Windows (Windows 10 & 11, x86_64)

1. Download `SonicBridge-v9.3-Windows-x86_64.zip` (or the standalone `SonicBridge.exe`) from [Releases](https://github.com/HardBoi1307/Sonic-Bridge/releases/tag/v9.3).
2. If using the `.zip`, extract it anywhere (e.g., `C:\Program Files\SonicBridge\` or your Desktop).
3. Double-click **`SonicBridge.exe`** — no installer or extra runtime dependencies required.
   *(If Windows SmartScreen shows a one-time notice because the community build is unsigned, click **More info → Run anyway**.)*
4. Enable 2 or more outputs in **Home** or **Outputs** and adjust **Delay Sync (0–500 ms)** to eliminate echo between Bluetooth and wired devices.

See [`windows/WINDOWS_BUILD_AND_RELEASE.md`](windows/WINDOWS_BUILD_AND_RELEASE.md) for optional build-from-source instructions.

**Requirements:** Windows 10 or Windows 11 (64-bit `x86_64`).

### Linux (Prebuilt x86-64 Binary)

1. Download `SonicBridge-v9.3-Linux-x86_64.tar.gz` from [Releases](https://github.com/HardBoi1307/Sonic-Bridge/releases/tag/v9.3).
2. Extract and run the installer script:

```bash
tar -xzf SonicBridge-v9.3-Linux-x86_64.tar.gz
cd SonicBridge-v9.3-Linux-x86_64
./install.sh
```

This installs the `SonicBridge` binary to `~/.local/bin/SonicBridge`, the desktop entry to `~/.local/share/applications/`, and icons to `~/.local/share/icons/hicolor/`.

3. Launch **Sonic Bridge** from your application menu or run `~/.local/bin/SonicBridge`.

*(Alternatively, download the standalone `SonicBridge` executable from Releases and run `chmod +x SonicBridge && ./SonicBridge`.)*

**Requirements:** Linux x86-64 (GNU/Linux, glibc), PipeWire or PulseAudio, X11 or Wayland.

### macOS (Apple Silicon `arm64` & Intel `x86_64`)

The `v9.3` release includes `SonicBridge-v9.3-macOS-Source-and-Builder.zip`, and the extracted Rust source and builder scripts live in [`macos/`](macos/).

#### Option A: Build Locally on a Mac

Requires Xcode Command Line Tools (`xcode-select --install`) and [Rust](https://rustup.rs).

```bash
cd macos
chmod +x scripts/build-macos.sh

# Build Universal binary (Apple Silicon + Intel) + .app + .dmg + .zip
./scripts/build-macos.sh --arch universal

# Or target a single architecture:
./scripts/build-macos.sh --arch arm64
./scripts/build-macos.sh --arch x86_64
```

Outputs are generated in `macos/dist/macos/`. See [`macos/MACOS_BUILD_AND_RELEASE.md`](macos/MACOS_BUILD_AND_RELEASE.md) for full details.

#### Option B: Build via GitHub Actions

A macOS build workflow is provided at [`.github/workflows/build-macos.yml`](.github/workflows/build-macos.yml) to produce Universal, Apple Silicon (`arm64`), and Intel (`x86_64`) `.dmg` and `.zip` builds and attach them directly to GitHub Releases without needing a local Mac.

#### First-Launch Note (Ad-Hoc Signed Builds)

Because builds use ad-hoc code signing, macOS Gatekeeper may show an "unidentified developer" warning on first launch. Open the app once via **Right-click → Open**, or run:

```bash
xattr -cr "/Applications/Sonic Bridge.app"
```

**Requirements:** macOS 12 Monterey or newer (Apple Silicon or Intel).

## Repository Structure

Large compiled binaries and release archives are excluded from `main` via `.gitignore` and distributed through [GitHub Releases](https://github.com/HardBoi1307/Sonic-Bridge/releases).

```text
Sonic-Bridge/
├── linux/                 # Linux installer script, .desktop entry, and icons
├── macos/                 # Cross-platform Rust source, macOS CoreAudio engine, builder & docs
├── windows/               # Windows WASAPI source, build script, icon & docs
├── .github/workflows/     # GitHub Actions build workflow (macOS)
├── .gitignore             # Excludes binaries, archives, build outputs, and local secrets
├── LICENSE                # MIT License
└── README.md
```

## License

This project is licensed under the [MIT License](LICENSE).
