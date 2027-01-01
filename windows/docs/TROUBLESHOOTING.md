# SonicBridge Troubleshooting Guide

## 1. Echo or Out-of-Sync Audio Between Two Bluetooth Headphones
- Bluetooth A2DP headsets buffer audio at different latencies (typically 60–220 ms depending on codec SBC/AAC/aptX).
- Open **Audio Devices** and increase the **Latency Offset (+ms)** slider on the *faster* device (e.g., wired headset or lower-latency earbuds) until both streams align cleanly.
- Check the **Drift / Underruns** readout on each device card. If underruns increase during heavy gaming, raise **Buffer Size** in **Advanced Settings** from `480 frames (10 ms)` to `960 frames (20 ms)`.

## 2. Bluetooth Exclusive Mode Falls Back to Shared Mode
- Most Windows Bluetooth A2DP drivers do not support WASAPI Exclusive Mode. SonicBridge automatically falls back to `AUDCLNT_SHAREMODE_SHARED` so playback continues without interruption. Reserve Exclusive Mode for USB DACs and wired audio interfaces.

## 3. Voice Changer Not Appearing in Discord / Zoom / OBS
- Check the **Virtual Microphone Status** banner at the top of the **Voice Changer** tab.
- If it reports *No virtual audio cable detected*, install **VB-Cable** (or another Windows virtual audio cable), restart SonicBridge, and select the virtual cable's microphone input inside Discord/Zoom/OBS.

## 4. Cross-Computer Audio Bridge Cannot Discover or Pair
- Confirm both Windows PCs are on the same local Wi-Fi/Ethernet subnet (Private network profile in Windows Firewall).
- Allow UDP ports **47890** (LAN discovery) and **47891** (encrypted audio stream) in Windows Defender Firewall.
- Verify the 4-digit PIN matches exactly; mismatched PINs are immediately rejected by HMAC-SHA256 authentication.

## 5. Disconnected Devices Still Appear in the Device List
- By design, SonicBridge retains volume, EQ, and latency compensation settings for disconnected devices in SQLite (`%LOCALAPPDATA%\SonicBridge\sonicbridge.sqlite`) so they restore automatically when you reconnect your headphones.
