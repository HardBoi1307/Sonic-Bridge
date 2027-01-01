#![cfg(target_os = "linux")]

use crate::types::{
    classify_device_kind, AppAudioSession, AudioDeviceInfo, DeviceKind, VirtualMicStatus,
};
use audio_dsp::{LevelMeter, OutputDspSettings, SyncTelemetry};
use serde_json::Value;
use std::collections::HashSet;
use std::path::PathBuf;
use std::process::Command;

pub const COMBINE_SINK_NAME: &str = "sonicbridge_multi";

fn run_pactl(args: &[&str]) -> Option<String> {
    let out = Command::new("pactl").args(args).output().ok()?;
    if out.status.success() {
        Some(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        None
    }
}

fn module_state_path() -> PathBuf {
    let dir = std::env::var("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    dir.join("sonicbridge-pw-modules.json")
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct TrackedModules {
    #[serde(default)]
    pub(crate) routing_ids: Vec<u64>,
}

fn load_tracked_modules() -> TrackedModules {
    std::fs::read_to_string(module_state_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_tracked_modules(m: &TrackedModules) {
    if let Ok(json) = serde_json::to_string(m) {
        let _ = std::fs::write(module_state_path(), json);
    }
}

fn find_sonicbridge_owned_sink_modules(prefixes: &[&str]) -> Vec<u64> {
    let mut mod_ids = HashSet::new();
    if let Some(json_text) = run_pactl(&["-f", "json", "list", "sinks"]) {
        if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&json_text) {
            for item in items {
                let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("");
                if prefixes.iter().any(|p| name.starts_with(p)) {
                    if let Some(om) = item.get("owner_module").and_then(|v| v.as_u64()) {
                        mod_ids.insert(om);
                    }
                }
            }
        }
    }
    mod_ids.into_iter().collect()
}

/// Cleans up any leftover virtual split sinks (`sonicbridge_jack_*`) left over from earlier builds.
pub fn cleanup_legacy_split_sinks() {
    let mut to_unload: HashSet<u64> = HashSet::new();
    for id in find_sonicbridge_owned_sink_modules(&["sonicbridge_jack_"]) {
        to_unload.insert(id);
    }
    if let Some(mods) = run_pactl(&["list", "short", "modules"]) {
        for line in mods.lines() {
            if line.contains("module-remap-sink") && line.contains("sonicbridge_jack_") {
                if let Some(Ok(id)) = line.split('\t').next().map(|s| s.trim().parse::<u64>()) {
                    to_unload.insert(id);
                }
            }
        }
    }
    for id in to_unload {
        let _ = run_pactl(&["unload-module", &id.to_string()]);
    }
}

/// Unloads ONLY SonicBridge-owned routing modules (`sonicbridge_multi`).
fn unload_routing_modules() {
    let mut to_unload: HashSet<u64> = HashSet::new();
    let mut tracked = load_tracked_modules();
    for id in tracked.routing_ids.drain(..) {
        to_unload.insert(id);
    }
    for id in find_sonicbridge_owned_sink_modules(&[COMBINE_SINK_NAME]) {
        to_unload.insert(id);
    }
    if let Some(mods) = run_pactl(&["list", "short", "modules"]) {
        for line in mods.lines() {
            let owned = (line.contains("module-combine-sink")
                || line.contains("module-null-sink")
                || line.contains("module-loopback"))
                && line.contains(COMBINE_SINK_NAME);
            if owned {
                if let Some(Ok(id)) = line.split('\t').next().map(|s| s.trim().parse::<u64>()) {
                    to_unload.insert(id);
                }
            }
        }
    }
    for id in to_unload {
        let _ = run_pactl(&["unload-module", &id.to_string()]);
    }
    save_tracked_modules(&tracked);
}

pub fn unload_all_sonicbridge_modules() {
    unload_routing_modules();
    cleanup_legacy_split_sinks();
}

fn get_default_sink_name(is_input: bool) -> String {
    let cmd = if is_input {
        "get-default-source"
    } else {
        "get-default-sink"
    };
    run_pactl(&[cmd])
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

fn parse_volume_fraction(vol_obj: &Value) -> f32 {
    if let Some(map) = vol_obj.as_object() {
        let mut sum = 0.0_f32;
        let mut count = 0usize;
        for ch in map.values() {
            if let Some(pct_str) = ch.get("value_percent").and_then(|v| v.as_str()) {
                if let Ok(pct) = pct_str.trim().trim_end_matches('%').parse::<f32>() {
                    sum += pct / 100.0;
                    count += 1;
                }
            }
        }
        if count > 0 {
            return (sum / count as f32).clamp(0.0, 1.5);
        }
    }
    1.0
}

fn parse_sample_spec(spec: &str) -> (u32, u16, u16) {
    let mut sr = 48_000u32;
    let mut ch = 2u16;
    let mut bits = 32u16;
    for tok in spec.split_whitespace() {
        if let Some(hz) = tok.strip_suffix("Hz") {
            if let Ok(v) = hz.parse::<u32>() {
                sr = v;
            }
        } else if let Some(c) = tok.strip_suffix("ch") {
            if let Ok(v) = c.parse::<u16>() {
                ch = v;
            }
        } else if tok.contains("16") {
            bits = 16;
        } else if tok.contains("24") {
            bits = 24;
        } else if tok.contains("32") || tok.contains("float") {
            bits = 32;
        }
    }
    (sr, ch, bits)
}

pub fn enumerate_devices(is_input: bool) -> Vec<AudioDeviceInfo> {
    let default_name = get_default_sink_name(is_input);
    let kind_arg = if is_input { "sources" } else { "sinks" };
    let mut seen_ids = HashSet::new();

    if let Some(json_text) = run_pactl(&["-f", "json", "list", kind_arg]) {
        if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&json_text) {
            let mut out = Vec::new();
            for item in items {
                let name = item
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                if name.is_empty()
                    || name.starts_with(COMBINE_SINK_NAME)
                    || name.starts_with("sonicbridge_jack_")
                    || !seen_ids.insert(name.clone())
                {
                    continue;
                }
                if is_input && name.ends_with(".monitor") {
                    continue;
                }
                let desc = item
                    .get("description")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&name)
                    .to_string();

                let spec = item
                    .get("sample_specification")
                    .and_then(|v| v.as_str())
                    .unwrap_or("float32le 2ch 48000Hz");
                let (sample_rate, channels, bits_per_sample) = parse_sample_spec(spec);
                let volume = item
                    .get("volume")
                    .map(parse_volume_fraction)
                    .unwrap_or(1.0);
                let muted = item.get("mute").and_then(|v| v.as_bool()).unwrap_or(false);
                let is_default = name == default_name;

                let mut dsp = OutputDspSettings::default();
                dsp.volume = volume;
                dsp.muted = muted;

                let hint = format!("{} {}", desc, name);
                out.push(AudioDeviceInfo {
                    id: name,
                    name: desc,
                    kind: classify_device_kind(&hint),
                    is_input,
                    is_default,
                    connected: true,
                    enabled: is_default,
                    sample_rate,
                    channels,
                    bits_per_sample,
                    format_label: format!(
                        "{} Hz / {}ch / {}-bit (PipeWire/Pulse)",
                        sample_rate, channels, bits_per_sample
                    ),
                    delay_ms: 0.0,
                    dsp,
                    meter: LevelMeter::default(),
                    sync: SyncTelemetry {
                        configured_delay_ms: 0.0,
                        estimated_drift_ms: 0.0,
                        estimated_skew_ppm: 0.0,
                        buffer_fill_ms: 0.0,
                        underrun_count: 0,
                        overrun_count: 0,
                        synced: true,
                    },
                });
            }
            if !out.is_empty() {
                return out;
            }
        }
    }

    // Fallback text parser for older PulseAudio without `-f json`
    let mut out = Vec::new();
    if let Some(short_text) = run_pactl(&["list", "short", kind_arg]) {
        for line in short_text.lines() {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() < 2 {
                continue;
            }
            let name = cols[1].trim().to_string();
            if name.is_empty()
                || name.starts_with(COMBINE_SINK_NAME)
                || name.starts_with("sonicbridge_jack_")
                || (is_input && name.ends_with(".monitor"))
                || !seen_ids.insert(name.clone())
            {
                continue;
            }
            let spec = cols.get(3).copied().unwrap_or("float32le 2ch 48000Hz");
            let (sample_rate, channels, bits_per_sample) = parse_sample_spec(spec);
            let is_default = name == default_name;
            let friendly = name
                .replace("alsa_output.", "")
                .replace("bluez_output.", "Bluetooth ")
                .replace('.', " ")
                .replace('_', " ");
            out.push(AudioDeviceInfo {
                id: name.clone(),
                name: friendly.clone(),
                kind: classify_device_kind(&format!("{} {}", friendly, name)),
                is_input,
                is_default,
                connected: true,
                enabled: is_default,
                sample_rate,
                channels,
                bits_per_sample,
                format_label: format!("{} Hz / {}ch / {}-bit", sample_rate, channels, bits_per_sample),
                delay_ms: 0.0,
                dsp: OutputDspSettings::default(),
                meter: LevelMeter::default(),
                sync: SyncTelemetry {
                    configured_delay_ms: 0.0,
                    estimated_drift_ms: 0.0,
                    estimated_skew_ppm: 0.0,
                    buffer_fill_ms: 0.0,
                    underrun_count: 0,
                    overrun_count: 0,
                    synced: true,
                },
            });
        }
    }
    out
}

pub fn set_endpoint_volume(device_id: &str, volume: f32, balance: f32, muted: bool) -> bool {
    let vol = volume.clamp(0.0, 1.5);
    let bal = balance.clamp(-1.0, 1.0);
    let left = (vol * (1.0 - bal.max(0.0)) * 100.0).round() as u32;
    let right = (vol * (1.0 - (-bal).max(0.0)) * 100.0).round() as u32;
    let l_str = format!("{left}%");
    let r_str = format!("{right}%");
    let mute_str = if muted { "1" } else { "0" };

    let v_ok = run_pactl(&["set-sink-volume", device_id, &l_str, &r_str]).is_some()
        || run_pactl(&[
            "set-sink-volume",
            device_id,
            &format!("{}%", (vol * 100.0).round() as u32),
        ])
        .is_some();
    let m_ok = run_pactl(&["set-sink-mute", device_id, mute_str]).is_some();
    v_ok || m_ok
}

pub fn set_default_playback_device(device_id: &str) -> bool {
    run_pactl(&["set-default-sink", device_id]).is_some()
}

/// Returns `true` ONLY for genuine user application playback streams (Brave, Chrome, Spotify, games, etc.)
/// and strictly `false` for internal PipeWire/PulseAudio routing plumbing (`module-loopback`,
/// `module-remap-sink`, `module-combine-sink`, `module-null-sink`, SonicBridge virtual sinks).
pub(crate) fn is_user_playback_stream(item: &Value, tracked: &TrackedModules) -> bool {
    if let Some(owner) = item.get("owner_module").and_then(|v| v.as_u64()) {
        if tracked.routing_ids.contains(&owner) {
            return false;
        }
    }
    let driver = item
        .get("driver")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_lowercase();
    if driver.contains("loopback")
        || driver.contains("remap")
        || driver.contains("combine")
        || driver.contains("null")
    {
        return false;
    }

    if let Some(props) = item.get("properties").and_then(|v| v.as_object()) {
        let get_lc = |k: &str| {
            props
                .get(k)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_lowercase()
        };
        let role = get_lc("media.role");
        if role == "filter" || role == "abstract" {
            return false;
        }
        for key in [
            "node.name",
            "media.name",
            "application.name",
            "pulse.module.name",
            "node.description",
        ] {
            let val = get_lc(key);
            if val.contains("sonicbridge")
                || val.contains("loopback")
                || val.contains("remap")
                || val.contains("combine")
                || val.contains("parec")
            {
                return false;
            }
        }
    }
    true
}

fn move_all_streams_to_sink(target_sink: &str) {
    let tracked = load_tracked_modules();
    let Some(json_text) = run_pactl(&["-f", "json", "list", "sink-inputs"]) else {
        return;
    };
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&json_text) else {
        return;
    };
    for item in &items {
        if !is_user_playback_stream(item, &tracked) {
            continue;
        }
        if let Some(idx) = item.get("index").and_then(|v| v.as_u64()) {
            let idx_str = idx.to_string();
            let _ = run_pactl(&["move-sink-input", &idx_str, target_sink]);
        }
    }
}

/// Cleanly mirrors the exact same stereo audio across ALL connected wired outputs:
/// 1. Configures ALSA on the onboard HDA card so Rear + Front wired jacks share the exact same
///    stereo hardware DAC simultaneously (`Auto-Mute Mode = Disabled`, `Independent HP = Disabled`).
/// 2. If 2+ wired PipeWire sinks are connected (e.g. Onboard Analog + USB wired headphones/DAC),
///    creates a single clean `module-combine-sink` mirroring identical audio to all wired sinks.
/// 3. If only 1 wired sink exists (onboard analog covering both rear & front jacks), sets it
///    directly as default with zero virtual sink overhead!
pub fn apply_wired_mirror_mode(enabled: bool, all_devices: &[AudioDeviceInfo]) {
    let _ = crate::linux_hardware::configure_wired_mirror_alsa(enabled);
    if !enabled {
        return;
    }

    let wired_targets: Vec<(String, f32)> = all_devices
        .iter()
        .filter(|d| d.connected && !d.is_input && d.kind == DeviceKind::Wired)
        .map(|d| (d.id.clone(), 0.0))
        .collect();

    if wired_targets.is_empty() {
        return;
    }

    for (id, _) in &wired_targets {
        let _ = run_pactl(&["set-sink-mute", id, "0"]);
    }

    if wired_targets.len() == 1 {
        unload_routing_modules();
        let _ = set_default_playback_device(&wired_targets[0].0);
        move_all_streams_to_sink(&wired_targets[0].0);
    } else {
        sync_multi_output_routing(&wired_targets);
    }
}

pub fn sync_multi_output_routing(active_devices: &[(String, f32)]) {
    unload_routing_modules();

    let any_delay = active_devices.iter().any(|(_, d)| *d > 0.5);
    let mut tracked = load_tracked_modules();

    if active_devices.len() >= 2 || (active_devices.len() == 1 && any_delay) {
        if any_delay {
            let sink_name_arg = format!("sink_name={COMBINE_SINK_NAME}");
            let props_arg = "sink_properties=device.description=SonicBridge_Multi_Output";
            if let Some(null_id) = run_pactl(&[
                "load-module",
                "module-null-sink",
                &sink_name_arg,
                "rate=48000",
                "channels=2",
                props_arg,
            ])
            .and_then(|s| s.trim().parse::<u64>().ok())
            {
                tracked.routing_ids.push(null_id);
                let _ = run_pactl(&["set-sink-mute", COMBINE_SINK_NAME, "0"]);
                let _ = run_pactl(&["set-sink-volume", COMBINE_SINK_NAME, "100%"]);
                let monitor = format!("source={COMBINE_SINK_NAME}.monitor");
                for (dev_id, delay_ms) in active_devices {
                    let lat = (*delay_ms).clamp(1.0, 500.0).round() as u32;
                    if let Some(lb_id) = run_pactl(&[
                        "load-module",
                        "module-loopback",
                        &monitor,
                        &format!("sink={dev_id}"),
                        &format!("latency_msec={lat}"),
                        "adjust_time=1",
                        "sink_dont_move=true",
                        "source_dont_move=true",
                    ])
                    .and_then(|s| s.trim().parse::<u64>().ok())
                    {
                        tracked.routing_ids.push(lb_id);
                    }
                }
                save_tracked_modules(&tracked);
                std::thread::sleep(std::time::Duration::from_millis(80));
                let _ = set_default_playback_device(COMBINE_SINK_NAME);
                move_all_streams_to_sink(COMBINE_SINK_NAME);
            }
        } else {
            let slaves: Vec<&str> = active_devices.iter().map(|(id, _)| id.as_str()).collect();
            let slaves_arg = format!("slaves={}", slaves.join(","));
            let sink_name_arg = format!("sink_name={COMBINE_SINK_NAME}");
            let props_arg = "sink_properties=device.description=SonicBridge_Multi_Output";

            if let Some(comb_id) = run_pactl(&[
                "load-module",
                "module-combine-sink",
                &sink_name_arg,
                &slaves_arg,
                props_arg,
            ])
            .and_then(|s| s.trim().parse::<u64>().ok())
            {
                tracked.routing_ids.push(comb_id);
                save_tracked_modules(&tracked);
                let _ = run_pactl(&["set-sink-mute", COMBINE_SINK_NAME, "0"]);
                let _ = run_pactl(&["set-sink-volume", COMBINE_SINK_NAME, "100%"]);
                std::thread::sleep(std::time::Duration::from_millis(80));
                let _ = set_default_playback_device(COMBINE_SINK_NAME);
                move_all_streams_to_sink(COMBINE_SINK_NAME);
            }
        }
    } else if let Some((single_id, _)) = active_devices.first() {
        let _ = set_default_playback_device(single_id);
        move_all_streams_to_sink(single_id);
    }
}

pub fn enumerate_audio_sessions() -> Vec<AppAudioSession> {
    let mut out = Vec::new();
    let tracked = load_tracked_modules();
    if let Some(json_text) = run_pactl(&["-f", "json", "list", "sink-inputs"]) {
        if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&json_text) {
            for item in items {
                if !is_user_playback_stream(&item, &tracked) {
                    continue;
                }
                let index = item
                    .get("index")
                    .and_then(|v| v.as_u64())
                    .map(|n| n.to_string())
                    .unwrap_or_default();
                if index.is_empty() {
                    continue;
                }
                let props = item.get("properties");
                let app_name = props
                    .and_then(|p| p.get("application.name"))
                    .and_then(|v| v.as_str())
                    .or_else(|| {
                        props
                            .and_then(|p| p.get("application.process.binary"))
                            .and_then(|v| v.as_str())
                    })
                    .unwrap_or("Linux Audio App")
                    .to_string();
                if app_name.contains("Loopback") || app_name.contains("SonicBridge_Multi") {
                    continue;
                }
                let process_name = props
                    .and_then(|p| p.get("application.process.binary"))
                    .and_then(|v| v.as_str())
                    .unwrap_or(&app_name)
                    .to_string();
                let pid = props
                    .and_then(|p| p.get("application.process.id"))
                    .and_then(|v| v.as_str())
                    .and_then(|s| s.parse::<u32>().ok())
                    .unwrap_or(0);
                let volume = item
                    .get("volume")
                    .map(parse_volume_fraction)
                    .unwrap_or(1.0);
                let muted = item.get("mute").and_then(|v| v.as_bool()).unwrap_or(false);

                out.push(AppAudioSession {
                    session_id: index,
                    pid,
                    name: app_name,
                    executable: process_name,
                    volume,
                    muted,
                    use_default_output: true,
                    target_device_ids: Vec::new(),
                    active: true,
                });
            }
        }
    }
    out
}

pub fn apply_session_volume(session_id: &str, volume: f32, muted: bool) -> bool {
    let pct = format!("{}%", (volume.clamp(0.0, 1.5) * 100.0).round() as u32);
    let mute_str = if muted { "1" } else { "0" };
    let v_ok = run_pactl(&["set-sink-input-volume", session_id, &pct]).is_some();
    let m_ok = run_pactl(&["set-sink-input-mute", session_id, mute_str]).is_some();
    v_ok || m_ok
}

pub fn move_session_to_sink(session_id: &str, sink_id: &str) -> bool {
    run_pactl(&["move-sink-input", session_id, sink_id]).is_some()
}

pub fn detect_virtual_mic_sink() -> VirtualMicStatus {
    if let Some(sources) = run_pactl(&["list", "short", "sources"]) {
        for line in sources.lines() {
            let low = line.to_lowercase();
            if low.contains("sonicbridge") || low.contains("rnnoise") || low.contains("virtual") {
                let name = line.split('\t').nth(1).unwrap_or("Virtual Mic").to_string();
                return VirtualMicStatus {
                    available: true,
                    endpoint_id: Some(name.clone()),
                    endpoint_name: Some(name),
                    detail: "Linux PipeWire/PulseAudio virtual microphone detected.".to_string(),
                };
            }
        }
    }
    VirtualMicStatus {
        available: false,
        endpoint_id: None,
        endpoint_name: None,
        detail: "No virtual microphone source detected (optional).".to_string(),
    }
}

pub fn set_linux_autostart(enabled: bool) -> bool {
    let Ok(home) = std::env::var("HOME") else {
        return false;
    };
    let config_home = std::env::var("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(home).join(".config"));
    let autostart_dir = config_home.join("autostart");
    let desktop_path = autostart_dir.join("sonicbridge.desktop");

    if !enabled {
        let _ = std::fs::remove_file(&desktop_path);
        return true;
    }

    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let _ = std::fs::create_dir_all(&autostart_dir);
    let content = format!(
        "[Desktop Entry]\nType=Application\nName=SonicBridge\nComment=Multi-Device Audio Manager\nExec=\"{}\" --minimized\nIcon=sonicbridge\nTerminal=false\nCategories=AudioVideo;Audio;Mixer;\nX-GNOME-Autostart-enabled=true\n",
        exe.display()
    );
    std::fs::write(&desktop_path, content).is_ok()
}

/// Lightweight real-time audio level meter for Linux PipeWire/PulseAudio output sinks.
/// Spawns a tiny low-rate (4000 Hz mono) `parec` reader per active output sink's `.monitor`
/// source so every volume slider in Home and Outputs shows true live audio activity.
pub struct LivePeakMeters {
    levels: std::sync::Arc<parking_lot::Mutex<std::collections::HashMap<String, f32>>>,
    watched: parking_lot::Mutex<
        std::collections::HashMap<String, std::sync::Arc<std::sync::atomic::AtomicBool>>,
    >,
}

impl LivePeakMeters {
    pub fn new() -> Self {
        Self {
            levels: std::sync::Arc::new(parking_lot::Mutex::new(std::collections::HashMap::new())),
            watched: parking_lot::Mutex::new(std::collections::HashMap::new()),
        }
    }

    pub fn sync_watched_sinks(&self, sink_ids: &[String]) {
        let mut w = self.watched.lock();
        let wanted: std::collections::HashSet<&String> = sink_ids.iter().collect();
        w.retain(|id, stop_flag| {
            if !wanted.contains(id) {
                stop_flag.store(true, std::sync::atomic::Ordering::Relaxed);
                self.levels.lock().remove(id);
                false
            } else {
                true
            }
        });
        for id in sink_ids {
            if w.contains_key(id) {
                continue;
            }
            let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            w.insert(id.clone(), std::sync::Arc::clone(&stop));
            let sink_id = id.clone();
            let levels = std::sync::Arc::clone(&self.levels);
            std::thread::spawn(move || {
                use std::io::Read;
                let monitor = format!("{sink_id}.monitor");
                let Ok(mut child) = Command::new("parec")
                    .args([
                        "--raw",
                        "--format=float32le",
                        "--rate=4000",
                        "--channels=1",
                        "--latency-msec=35",
                        "-d",
                        &monitor,
                    ])
                    .stdout(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::null())
                    .spawn()
                else {
                    return;
                };
                let Some(mut stdout) = child.stdout.take() else {
                    let _ = child.kill();
                    return;
                };
                let mut buf = [0u8; 80 * 4];
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    if stdout.read_exact(&mut buf).is_err() {
                        break;
                    }
                    let mut peak = 0.0_f32;
                    for chunk in buf.chunks_exact(4) {
                        let s = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]).abs();
                        if s.is_finite() && s > peak {
                            peak = s;
                        }
                    }
                    let visual = (peak.clamp(0.0, 1.0)).powf(0.55);
                    levels.lock().insert(sink_id.clone(), visual);
                }
                let _ = child.kill();
                let _ = child.wait();
            });
        }
    }

    pub fn snapshot(&self) -> std::collections::HashMap<String, f32> {
        self.levels.lock().clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn skips_loopback_and_combine_plumbing_streams_when_moving() {
        let tracked = TrackedModules {
            routing_ids: vec![99],
        };
        let loopback = json!({
            "index": 10,
            "owner_module": 99,
            "driver": "module-loopback.c",
            "properties": { "node.name": "loopback-1", "media.name": "Loopback" }
        });
        let combine = json!({
            "index": 11,
            "owner_module": 42,
            "driver": "module-combine-sink.c",
            "properties": { "node.name": "sonicbridge_multi" }
        });
        let brave = json!({
            "index": 12,
            "owner_module": 7,
            "driver": "protocol-native.c",
            "properties": { "application.name": "Brave", "media.name": "YouTube" }
        });
        assert!(!is_user_playback_stream(&loopback, &tracked));
        assert!(!is_user_playback_stream(&combine, &tracked));
        assert!(is_user_playback_stream(&brave, &tracked));
    }
}
