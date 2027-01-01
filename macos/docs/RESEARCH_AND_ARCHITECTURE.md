# Phase 1: PairPlay Research & SonicBridge Architecture Report

## 1. PairPlay Feature Breakdown (Publicly Observable Behaviour)

Based on inspection of [getpairplay.com](https://getpairplay.com/) and the [Microsoft Store listing](https://apps.microsoft.com/detail/9phqf76sp888), PairPlay is a native Windows 10/11 desktop audio routing suite with the following core capabilities:

| # | Capability | Observed PairPlay Behavior | SonicBridge Design Improvement |
|---|---|---|---|
| 1 | **Multi-Device Audio Routing** | Driver-free streaming of Windows system audio to 2+ Bluetooth headphones, wired 3.5mm, USB headsets/DACs, and HDMI soundbars simultaneously (`<0.1%` claimed idle/light load). | Lock-free SPSC fan-out from WASAPI loopback to independent per-device MMCSS `"Pro Audio"` render threads with automatic hot-plug reconnection. |
| 2 | **Independent Output Controls** | Per-device volume slider, mute, connection status, L/R balance, 10-band EQ, preamp, limiter, and activity status. | Full lock-free per-device DSP chain (gain, mute, L/R balance, 10-band biquad EQ, soft limiter, real-time RMS/peak meters, format/sample-rate readout). |
| 3 | **Per-Device Latency Compensation** | Positive millisecond delay offset (`+0 ms` to `+500 ms`) to align faster wired/low-latency headsets with slower Bluetooth A2DP sinks (e.g., `+45 ms` offset). | Sample-accurate circular delay buffer with smooth crossfade, continuous clock-drift estimator, buffer underrun counter, saved per-device offsets, and acoustic/impulse calibration helper. |
| 4 | **Per-Application Routing** | Lists active Windows audio sessions (Spotify, Teams, Chrome, Discord, Netflix, games) with per-app volume, mute, and single- or multi-device output selection. | Combines `IAudioSessionManager2`/`ISimpleAudioVolume` with Windows 10 (20348+)/11 **Process Loopback Capture** (`ActivateAudioInterfaceAsync` + `AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS`) for true multi-output per-app routing without virtual cables. |
| 5 | **Audio Profiles & Presets** | One-click presets (Movie Night, Gaming, Late-Night Gaming, Focus Work, etc.) with hotkeys storing active devices, volumes, offsets, and routing. | Persistent SQLite profiles (7 built-in + unlimited custom), `Ctrl+1..7` hotkeys, duplicate/rename/edit, and JSON import/export. |
| 6 | **Real-Time Voice Changer** | Presets (Natural, Man, Woman, Child, Deep Radio, Robot, Anonymous, Walkie-Talkie) + Pitch, Formant, Effect Mix, custom presets, "Hear myself" monitor, and optional admin-installed Windows APO module to process the real microphone in place. | Native DSP voice engine (overlap-add pitch shifter, formant tilt/EQ, ring-mod robot, bandpass/clip walkie-talkie, anonymous mask, custom presets, live monitor) outputting to a virtual microphone endpoint (VB-Cable / Virtual Audio Cable) with clear driver detection & optional APO roadmap. |
| 7 | **Noise Suppression** | Built-in real-time noise suppression removing fans, typing, mouse clicks, and traffic before apps hear the mic. | Pure-Rust **RNNoise** (`nnnoiseless`) 48 kHz neural network denoiser (10 ms frames) with adjustable intensity, speech probability VAD readout, and live CPU telemetry. |
| 8 | **Cross-Computer Audio Bridge** | "DeviceMixer 2.0": local Wi-Fi auto-discovery, 4-digit PIN pairing, low-latency stereo streaming (~8–12 ms peak), independent volume, and **Spatial Ear Separation Mode** (Left = Work Laptop, Right = Personal PC). | UDP LAN discovery + 4-digit PIN HMAC-SHA256 authenticated handshake + ChaCha20-Poly1305 encrypted 10 ms UDP PCM frames + adaptive jitter buffer + auto-reconnect + Spatial Ear Separation (L/R, swapped, Stereo, Combined, balance). |

---

## 2. Application Architecture

SonicBridge enforces a strict separation between the **real-time native audio engine** and the **desktop user interface**:

```
┌─────────────────────────────────────────────────────────────────────────┐
│                Desktop UI (Tauri v2 + React 19 + TypeScript)            │
│  Dashboard | Devices | App Routing | Voice | Noise | Profiles | Bridge  │
└───────────────────────────────┬─────────────────────────────────────────┘
                                │ Tauri IPC Commands + 30Hz Telemetry Events
┌───────────────────────────────▼─────────────────────────────────────────┐
│             Native Controller & State Layer (Rust)                      │
│   ┌──────────────────┐   ┌────────────────────┐   ┌─────────────────┐  │
│   │  audio-storage   │   │    audio-engine    │   │  audio-bridge   │  │
│   │  (SQLite / CRUD) │   │ (WASAPI / Sessions)│   │ (UDP/PIN/AEAD)  │  │
│   └──────────────────┘   └─────────┬──────────┘   └────────┬────────┘  │
│                                    │ Lock-Free Ring Buffers │           │
│                          ┌─────────▼────────────────────────▼────────┐  │
│                          │            audio-dsp (No-Alloc RT)        │  │
│                          │ Resampler · Delay · 10-Band EQ · Limiter  │  │
│                          │ Pitch/Formant Voice · RNNoise · Ear-Split │  │
│                          └───────────────────────────────────────────┘  │
└─────────────────────────────────────────────────────────────────────────┘
```

### Expected Audio-Processing Pipeline
1. **System Capture**: WASAPI Loopback (`AUDCLNT_STREAMFLAGS_LOOPBACK`) captures the default render endpoint mix at native mix format (typically 48 kHz / 32-bit float stereo) into lock-free SPSC ring buffers—one per active output endpoint.
2. **Per-App Capture**: For applications routed to non-default or multiple outputs, Windows Process Loopback (`VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK`) isolates the target PID tree and routes frames into dedicated output mixers while muting the original session on the default endpoint via `ISimpleAudioVolume` to prevent double playback.
3. **Per-Output Render Thread** (MMCSS `"Pro Audio"`): Pulls frames from its lock-free ring buffer -> Hermite cubic sample-rate converter (if endpoint sample rate differs, e.g., 44.1 kHz vs 48 kHz) -> millisecond circular delay line -> 10-band biquad EQ -> L/R channel balance & volume gain -> soft limiter -> `IAudioRenderClient::GetBuffer/ReleaseBuffer`.
4. **Microphone Pipeline**: WASAPI `eCapture` -> Resample to 48 kHz mono -> RNNoise 480-sample neural denoiser -> Voice Changer DSP (pitch/formant/tone/distortion/robot/EQ) -> Render to virtual microphone sink (VB-Cable / Virtual Audio Cable) + optional local monitor bus.
5. **Cross-Computer Bridge**: Captures local loopback -> 10 ms stereo frames -> ChaCha20-Poly1305 AEAD encrypt -> UDP send to PIN-paired peer -> Receiver decrypts into adaptive jitter buffer -> Spatial Ear Separation mixer (Left/Right/Stereo/Combined) -> local render outputs.

---

## 3. Windows Audio APIs Required

- **Device Enumeration & Hot-Plug**: `IMMDeviceEnumerator`, `IMMDevice`, `IMMNotificationClient`, `IPropertyStore` (`PKEY_Device_FriendlyName`).
- **Audio Capture & Render**: `IAudioClient`, `IAudioClient3` (low-latency shared mode), `IAudioCaptureClient`, `IAudioRenderClient`, `AUDCLNT_STREAMFLAGS_LOOPBACK`, `AUDCLNT_STREAMFLAGS_EVENTCALLBACK`, `AUDCLNT_SHAREMODE_SHARED` / `AUDCLNT_SHAREMODE_EXCLUSIVE`.
- **Per-Application Routing**: `IAudioSessionManager2`, `IAudioSessionEnumerator`, `IAudioSessionControl2`, `ISimpleAudioVolume`, `IAudioSessionEvents`, and Windows 10 (Build 20348+)/11 `ActivateAudioInterfaceAsync` with `VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK` and `AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS`.
- **Real-Time Scheduling**: `AvSetMmThreadCharacteristicsW("Pro Audio")` / `AvRevertMmThreadCharacteristics` (MMCSS) to prevent audio glitches under gaming/CPU load.
- **Virtual Microphone Compatibility**: Virtual audio cable endpoint (e.g., VB-Cable / Virtual Audio Cable) for zero-kernel-signing compatibility, or an optional signed Windows Audio Processing Object (APO) DLL for in-place capture endpoint processing.

---

## 4. Recommended Stack & Libraries

- **Core Audio & DSP Engine**: **Rust** — memory-safe without GC pauses, zero-cost abstractions, direct Win32 COM bindings via Microsoft's official `windows` crate, lock-free real-time primitives.
- **DSP & Noise Suppression**: Custom zero-allocation Rust DSP crate (`audio-dsp`) + **`nnnoiseless`** (pure-Rust RNNoise neural denoiser).
- **Networking & Crypto**: Standard UDP sockets + **`chacha20poly1305`** + **`hmac`** + **`sha2`** + **`hkdf`** for authenticated PIN pairing and encrypted low-latency LAN audio.
- **Persistence**: **SQLite** via `rusqlite` (bundled) for atomic local persistence of profiles, per-device calibration, app routing, and voice presets.
- **Desktop UI**: **Tauri v2 + React 19 + TypeScript + Tailwind CSS** — uses Windows WebView2 (~30–50 MB RAM vs Electron's 200+ MB), native Rust IPC backend, and supports NSIS/MSI Windows installers.

---

## 5. Technical Limitations & Implementation Difficulty

| Area | Difficulty | Technical Limitations & Honest Mitigations |
|---|---|---|
| Multi-Device WASAPI Fan-Out | Medium | Bluetooth A2DP stacks introduce 120–250 ms latency and independent hardware clocks. Mitigated via positive delay offsets on faster devices and continuous clock-drift monitoring with gentle sample slip/resample compensation. |
| Per-Application Multi-Routing | High | Process Loopback requires Windows 10 Build 20348+ or Windows 11. Protected/DRM audio paths (e.g., hardware-protected PlayReady streams) block loopback capture by Windows OS design. |
| System-Wide Voice Changer | High | Modifying a physical mic in place (without a virtual mic) requires a signed Windows Capture APO DLL installed with Administrator privileges. SonicBridge supports any installed virtual audio cable (e.g., VB-Cable) out of the box and explicitly reports virtual mic status rather than faking system-wide injection. |
| Bluetooth Exclusive Mode | Low–Medium | Most Bluetooth A2DP endpoints do not support WASAPI Exclusive Mode; SonicBridge automatically falls back to Shared Mode and explains this in Advanced Settings. |
| Hardware-Dependent Testing | N/A | Full WASAPI hardware verification (physical AirPods/Sony/Bose Bluetooth headsets, USB DACs, HDMI soundbars) requires a physical Windows 10/11 host with those peripherals. |

---

## 6. Testing Strategy

1. **Automated Unit & Integration Tests (Linux & Windows via `cargo test`)**:
   - Lock-free ring buffer concurrency & underrun detection tests.
   - Sample-rate conversion accuracy (44.1 kHz <-> 48 kHz sine frequency preservation).
   - Millisecond delay compensation impulse-response verification (exact sample delay for 0 ms, 45 ms, 120 ms).
   - Multi-device independent gain, mute, L/R balance, 10-band EQ, and soft-limiter clipping tests.
   - Voice changer preset verification (all 7 presets + custom parameters + pitch/formant/robot/walkie-talkie signal transformation).
   - RNNoise real-time noise suppression SNR improvement test on noisy speech-like test signals.
   - Cross-computer bridge end-to-end loopback test: UDP discovery, 4-digit PIN handshake (valid PIN succeeds, wrong PIN rejected), ChaCha20-Poly1305 encrypted frame roundtrip, Spatial Ear Separation L/R isolation verification.
   - SQLite persistence test: profile CRUD, 7 defaults, JSON export/import, disconnected device retention across simulated restarts.
2. **Windows Cross-Compilation Verification**: `cargo build --release --target x86_64-pc-windows-gnu` verifying all Win32 WASAPI/Core Audio COM calls compile cleanly into a native Windows x64 executable.
3. **Manual Windows 10/11 Hardware Test Matrix** (documented in `docs/TESTING_REPORT.md`): 14 practical hardware scenarios (dual Bluetooth, 3+ outputs, BT+wired, BT+USB, HDMI soundbar, per-app routing, profiles, voice/RNNoise in Discord/OBS, dual-PC Wi-Fi bridge, hot-plug reconnect, restart persistence).
