# SonicBridge for Linux

**SonicBridge** is a native Linux audio manager, multi-output router, and hardware port retasking desktop application for PipeWire and PulseAudio systems.

> **Download the latest prebuilt Linux binary from the [Releases page](https://github.com/HardBoi1307/SonicBridge-Linux/releases).**

## Features

- **Multi-Output Routing & Simultaneous Wired Output** — Route system audio across outputs or mirror the same stereo stream across multiple wired jacks.
- **Hardware Port / Jack Retasking** — Analyze rear analog 3.5 mm motherboard jacks and switch jack functions (e.g., Headphone Output, Line In, Front Speaker Out) with persistence across reboots.
- **10-Band Equalizer & Profiles** — Enable and tune a 10-band equalizer with saved audio profiles and quick-switch shortcuts.
- **Per-App Audio Mixer** — Adjust individual running applications separately from a unified studio interface.
- **Device Bridge & Spatial Ear Separation** — Pair two computers over your local network using a 4-digit PIN to listen to both through one headset, either stereo-combined or split per ear.
- **Virtual Microphone & RNNoise** — Detect Linux PipeWire/PulseAudio virtual microphone sources paired with neural noise suppression.
- **Native Desktop Integration** — Lightweight Wayland/X11 GUI (`eframe`/`glow`) with Light, Dark, and OLED Dark themes, optional system tray integration, and `.desktop` launcher support.

## Download & Install

1. Download the latest archive (`SonicBridge-v9.3-Linux-x86_64.tar.gz`) from the [Releases page](https://github.com/HardBoi1307/SonicBridge-Linux/releases/tag/v1.0.0).
2. Extract the archive and run the installer script:

```bash
tar -xzf SonicBridge-v9.3-Linux-x86_64.tar.gz
cd SonicBridge-v9.3-Linux-x86_64
./install.sh
```

The installer copies:
- The `SonicBridge` executable to `~/.local/bin/SonicBridge`
- Desktop entry `sonicbridge.desktop` to `~/.local/share/applications/`
- Application icons to `~/.local/share/icons/hicolor/`

3. Launch **SonicBridge** from your application menu, or run directly from a terminal:

```bash
~/.local/bin/SonicBridge
```

### Running Directly Without Installing

You can also run the standalone executable directly after making it executable:

```bash
chmod +x SonicBridge
./SonicBridge
```

## System Requirements

- Linux x86-64 (GNU/Linux, glibc)
- PipeWire or PulseAudio audio server
- X11 or Wayland display server

## Repository Contents

Compiled binaries and archives are **not** stored in the `main` branch; they are distributed through [GitHub Releases](https://github.com/HardBoi1307/SonicBridge-Linux/releases). This repository contains:

- `install.sh` — User-level installation script (`~/.local`)
- `sonicbridge.desktop` — FreeDesktop launcher entry
- `icons/` — PNG (48–256 px) and scalable SVG application icons
- `LICENSE` — MIT License
- `.gitignore` — Excludes large binaries, release archives, and local environment files

## License

This project is licensed under the [MIT License](LICENSE).
