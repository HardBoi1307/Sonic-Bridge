pub mod types;
#[cfg(target_os = "windows")]
pub mod windows_wasapi;
#[cfg(target_os = "macos")]
pub mod macos_coreaudio;
#[cfg(target_os = "linux")]
pub mod linux_pulse;
#[cfg(target_os = "linux")]
pub mod linux_hardware;
#[cfg(target_os = "linux")]
pub mod linux_env;

use audio_bridge::{generate_pin, BridgeStatus};
use audio_dsp::{
    NoiseSuppressionConfig, NoiseSuppressionTelemetry, NoiseSuppressor, OutputDspSettings,
    SpatialMixerConfig, VoiceChangerConfig, VoiceChangerDsp, VoicePresetKind, RNNOISE_FRAME_SIZE,
};
use audio_storage::{
    AppPreferences, AppRoutingRule, AudioProfile, CustomVoicePreset, SavedDeviceSetting, Storage,
};
use chrono::Utc;
use parking_lot::Mutex;
use std::collections::VecDeque;
use std::path::Path;
use types::{AppAudioSession, AudioDeviceInfo, EngineDiagnostics, VirtualMicStatus};

pub struct AudioEngine {
    storage: Mutex<Storage>,
    preferences: Mutex<AppPreferences>,
    devices: Mutex<Vec<AudioDeviceInfo>>,
    sessions: Mutex<Vec<AppAudioSession>>,
    voice_config: Mutex<VoiceChangerConfig>,
    noise_config: Mutex<NoiseSuppressionConfig>,
    noise_telemetry: Mutex<NoiseSuppressionTelemetry>,
    bridge_status: Mutex<BridgeStatus>,
    logs: Mutex<VecDeque<String>>,
    running: Mutex<bool>,
    #[cfg(target_os = "windows")]
    router: Mutex<Option<windows_wasapi::WasapiMultiRouter>>,
    #[cfg(target_os = "linux")]
    peak_meters: linux_pulse::LivePeakMeters,
}

impl AudioEngine {
    pub fn open(db_path: &Path) -> Result<Self, audio_storage::StorageError> {
        let storage = Storage::open(db_path)?;
        Self::from_storage(storage)
    }

    pub fn open_in_memory() -> Result<Self, audio_storage::StorageError> {
        let storage = Storage::open_in_memory()?;
        Self::from_storage(storage)
    }

    fn from_storage(storage: Storage) -> Result<Self, audio_storage::StorageError> {
        let prefs = storage.load_preferences()?;
        let engine = Self {
            storage: Mutex::new(storage),
            preferences: Mutex::new(prefs),
            devices: Mutex::new(Vec::new()),
            sessions: Mutex::new(Vec::new()),
            voice_config: Mutex::new(VoiceChangerConfig::from_preset(VoicePresetKind::Natural)),
            noise_config: Mutex::new(NoiseSuppressionConfig::default()),
            noise_telemetry: Mutex::new(NoiseSuppressionTelemetry::default()),
            bridge_status: Mutex::new(BridgeStatus {
                connected: false,
                role: "idle".to_string(),
                local_pin: generate_pin(),
                peer_address: None,
                peer_hostname: None,
                rtt_ms: 0.0,
                packets_sent: 0,
                packets_received: 0,
                packets_dropped: 0,
                spatial: SpatialMixerConfig::default(),
                auto_reconnect: true,
            }),
            logs: Mutex::new(VecDeque::with_capacity(200)),
            running: Mutex::new(true),
            #[cfg(target_os = "windows")]
            router: Mutex::new(None),
            #[cfg(target_os = "linux")]
            peak_meters: linux_pulse::LivePeakMeters::new(),
        };
        engine.log("SonicBridge native audio engine initialized.");
        #[cfg(target_os = "windows")]
        {
            let auto = engine.preferences.lock().auto_start_windows;
            let _ = windows_wasapi::set_windows_autostart(auto);
        }
        #[cfg(target_os = "macos")]
        {
            let auto = engine.preferences.lock().auto_start_windows;
            let _ = macos_coreaudio::set_macos_autostart(auto);
            macos_coreaudio::destroy_aggregate_device();
        }
        #[cfg(target_os = "linux")]
        {
            let auto = engine.preferences.lock().auto_start_windows;
            let _ = linux_pulse::set_linux_autostart(auto);
            linux_pulse::cleanup_legacy_split_sinks();
        }
        let startup_devices = engine.refresh_devices();
        #[cfg(target_os = "linux")]
        {
            let mirror = engine.preferences.lock().simultaneous_wired_output;
            if mirror {
                linux_pulse::apply_wired_mirror_mode(true, &startup_devices);
                engine.log("Applied Simultaneous Wired Output (same audio across wired jacks).");
                // Delayed re-assert after WirePlumber settles post-reboot
                let devs_bg = startup_devices.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(2500));
                    linux_pulse::apply_wired_mirror_mode(true, &devs_bg);
                });
            }
        }
        #[cfg(target_os = "windows")]
        {
            let enabled_count = startup_devices.iter().filter(|d| d.connected && d.enabled).count();
            if enabled_count >= 2 {
                engine.restart_router_from_devices(&startup_devices);
            }
        }
        #[cfg(target_os = "macos")]
        {
            let enabled_count = startup_devices.iter().filter(|d| d.connected && d.enabled).count();
            if enabled_count >= 2 {
                if macos_coreaudio::sync_multi_output_routing(&startup_devices) {
                    engine.log(format!(
                        "Activated macOS CoreAudio Multi-Output across {} devices with drift compensation.",
                        enabled_count
                    ));
                }
            }
        }
        let _ = startup_devices;
        engine.refresh_sessions();
        Ok(engine)
    }

    pub fn log(&self, msg: impl Into<String>) {
        let line = format!("[{}] {}", Utc::now().format("%H:%M:%S"), msg.into());
        let mut logs = self.logs.lock();
        if logs.len() >= 200 {
            logs.pop_front();
        }
        logs.push_back(line);
    }

    /// Scans hardware endpoints and merges persisted settings (retaining disconnected devices).
    pub fn refresh_devices(&self) -> Vec<AudioDeviceInfo> {
        #[cfg(target_os = "windows")]
        let mut live = windows_wasapi::enumerate_devices(false);
        #[cfg(target_os = "macos")]
        let mut live = macos_coreaudio::enumerate_devices(false);
        #[cfg(target_os = "linux")]
        let mut live = linux_pulse::enumerate_devices(false);
        #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
        let mut live: Vec<AudioDeviceInfo> = Vec::new();

        let saved = self
            .storage
            .lock()
            .list_saved_devices()
            .unwrap_or_default();

        for dev in &mut live {
            if let Some(s) = saved.iter().find(|x| x.device_id == dev.id) {
                dev.enabled = s.enabled;
                dev.delay_ms = s.delay_ms;
                dev.dsp = s.dsp.clone();
                dev.sync.configured_delay_ms = s.delay_ms;
            }
        }

        // Deduplicate live devices by stable device ID
        {
            let mut seen = std::collections::HashSet::new();
            live.retain(|d| seen.insert(d.id.clone()));
        }

        // Preserve disconnected physical devices with their saved settings,
        // NEVER resurrecting internal virtual combine/legacy split sinks as ghost duplicates.
        for s in saved {
            if s.device_id.starts_with("sonicbridge_jack_")
                || s.device_id.starts_with("sonicbridge_multi")
                || s.device_id.contains("com.sonicbridge.multioutput.aggregate")
            {
                continue;
            }
            if !live.iter().any(|d| d.id == s.device_id) {
                live.push(AudioDeviceInfo {
                    id: s.device_id,
                    name: s.friendly_name,
                    kind: types::classify_device_kind(&s.device_type),
                    is_input: false,
                    is_default: false,
                    connected: false,
                    enabled: false,
                    sample_rate: 48_000,
                    channels: 2,
                    bits_per_sample: 32,
                    format_label: "Disconnected (saved settings retained)".to_string(),
                    delay_ms: s.delay_ms,
                    dsp: s.dsp,
                    meter: Default::default(),
                    sync: audio_dsp::SyncTelemetry {
                        configured_delay_ms: s.delay_ms,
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

        #[cfg(target_os = "windows")]
        if let Some(router) = self.router.lock().as_ref() {
            let snap = router.telemetry_snapshot();
            for dev in &mut live {
                if let Some((meter, sync)) = snap.get(&dev.id) {
                    dev.meter = *meter;
                    dev.sync = sync.clone();
                }
            }
        }

        #[cfg(target_os = "linux")]
        {
            let active_ids: Vec<String> = live
                .iter()
                .filter(|d| d.connected)
                .map(|d| d.id.clone())
                .collect();
            self.peak_meters.sync_watched_sinks(&active_ids);
        }
        *self.devices.lock() = live.clone();
        live
    }

    /// Returns real-time per-device audio peak levels (`0.0..=1.0`) for live volume meter animations.
    pub fn live_peak_levels(&self) -> std::collections::HashMap<String, f32> {
        #[cfg(target_os = "linux")]
        {
            return self.peak_meters.snapshot();
        }
        #[cfg(target_os = "windows")]
        {
            let mut map = std::collections::HashMap::new();
            if let Some(router) = self.router.lock().as_ref() {
                for (id, (meter, _)) in router.telemetry_snapshot() {
                    map.insert(id, meter.peak_l.max(meter.peak_r).clamp(0.0, 1.0));
                }
            }
            return map;
        }
        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        {
            std::collections::HashMap::new()
        }
    }

    pub fn update_device(
        &self,
        device_id: &str,
        enabled: bool,
        delay_ms: f32,
        dsp: OutputDspSettings,
    ) -> Vec<AudioDeviceInfo> {
        let mut devices = self.devices.lock();
        let mut toggle_changed = false;
        let mut delay_changed = false;
        if let Some(dev) = devices.iter_mut().find(|d| d.id == device_id) {
            if dev.enabled != enabled {
                toggle_changed = true;
            }
            let clamped_delay = delay_ms.clamp(0.0, 500.0);
            if (dev.delay_ms - clamped_delay).abs() > 0.5 {
                delay_changed = true;
            }
            dev.enabled = enabled;
            dev.delay_ms = clamped_delay;
            dev.dsp = dsp.clone();
            dev.sync.configured_delay_ms = dev.delay_ms;

            let _ = self.storage.lock().save_device(&SavedDeviceSetting {
                device_id: dev.id.clone(),
                friendly_name: dev.name.clone(),
                device_type: format!("{:?}", dev.kind).to_lowercase(),
                enabled: dev.enabled,
                delay_ms: dev.delay_ms,
                dsp: dev.dsp.clone(),
                last_seen_utc: Utc::now().to_rfc3339(),
            });
        }
        let snapshot = devices.clone();
        drop(devices);

        #[cfg(target_os = "windows")]
        {
            let is_default_dev = snapshot
                .iter()
                .find(|d| d.id == device_id)
                .map(|d| d.is_default)
                .unwrap_or(false);
            if is_default_dev {
                let _ = windows_wasapi::set_endpoint_volume(device_id, dsp.volume, dsp.muted);
            }
            if toggle_changed {
                let smart_bt = self.preferences.lock().smart_bt_sync;
                if smart_bt {
                    let has_active_bt = snapshot
                        .iter()
                        .find(|d| d.connected && d.enabled && d.kind == types::DeviceKind::Bluetooth);
                    let has_active_wired = snapshot
                        .iter()
                        .any(|d| d.connected && d.enabled && d.kind != types::DeviceKind::Bluetooth && d.kind != types::DeviceKind::VirtualCable);
                    let default_is_bt_or_virtual = snapshot
                        .iter()
                        .any(|d| d.is_default && (d.kind == types::DeviceKind::Bluetooth || d.kind == types::DeviceKind::VirtualCable));
                    if let (Some(bt), true, false) = (has_active_bt, has_active_wired, default_is_bt_or_virtual) {
                        if windows_wasapi::set_default_playback_device(&bt.id) {
                            let refreshed = self.refresh_devices();
                            self.restart_router_from_devices(&refreshed);
                            return refreshed;
                        }
                    }
                }
                self.restart_router_from_devices(&snapshot);
            } else if let Some(router) = self.router.lock().as_ref() {
                router.update_device_params(device_id, dsp, delay_ms);
            }
        }
        #[cfg(target_os = "macos")]
        {
            let _ = macos_coreaudio::set_endpoint_volume(device_id, dsp.volume, dsp.balance, dsp.muted);
            if toggle_changed || delay_changed {
                let _ = macos_coreaudio::sync_multi_output_routing(&snapshot);
            }
        }
        #[cfg(target_os = "linux")]
        {
            let _ = linux_pulse::set_endpoint_volume(device_id, dsp.volume, dsp.balance, dsp.muted);
            let mirror = self.preferences.lock().simultaneous_wired_output;
            if toggle_changed || delay_changed {
                if mirror {
                    linux_pulse::apply_wired_mirror_mode(true, &snapshot);
                } else {
                    let active: Vec<(String, f32)> = snapshot
                        .iter()
                        .filter(|d| d.connected && d.enabled)
                        .map(|d| (d.id.clone(), d.delay_ms))
                        .collect();
                    linux_pulse::sync_multi_output_routing(&active);
                }
            } else if mirror {
                // Prevent WirePlumber from silently re-muting Front/Headphone when volume changes
                linux_hardware::enforce_wired_mirror_unmute();
            }
        }
        let _ = delay_changed;
        let _ = toggle_changed;
        snapshot
    }

    #[cfg(target_os = "windows")]
    fn restart_router_from_devices(&self, devices: &[AudioDeviceInfo]) {
        let active: Vec<_> = devices
            .iter()
            .filter(|d| d.connected && d.enabled)
            .map(|d| (d.id.clone(), d.dsp.clone(), d.delay_ms))
            .collect();
        let exclusive = self.preferences.lock().exclusive_mode;
        let mut guard = self.router.lock();
        if let Some(mut old) = guard.take() {
            old.stop();
        }
        if !active.is_empty() {
            self.log(format!(
                "Starting WASAPI multi-device router with {} active output(s).",
                active.len()
            ));
            *guard = Some(windows_wasapi::WasapiMultiRouter::start(active, exclusive));
        } else {
            self.log("No active outputs selected; WASAPI router standing by.");
        }
    }

    pub fn restart_engine(&self) {
        self.log("Restarting audio engine...");
        #[cfg(target_os = "linux")]
        {
            linux_pulse::unload_all_sonicbridge_modules();
        }
        #[cfg(target_os = "macos")]
        {
            macos_coreaudio::destroy_aggregate_device();
        }
        let devs = self.refresh_devices();
        let _ = self.refresh_sessions();
        #[cfg(target_os = "windows")]
        self.restart_router_from_devices(&devs);
        #[cfg(target_os = "linux")]
        {
            if self.preferences.lock().simultaneous_wired_output {
                linux_pulse::apply_wired_mirror_mode(true, &devs);
            } else {
                let active: Vec<(String, f32)> = devs
                    .iter()
                    .filter(|d| d.connected && d.enabled)
                    .map(|d| (d.id.clone(), d.delay_ms))
                    .collect();
                linux_pulse::sync_multi_output_routing(&active);
            }
        }
        #[cfg(target_os = "macos")]
        {
            let _ = macos_coreaudio::sync_multi_output_routing(&devs);
        }
        let _ = devs;
        *self.running.lock() = true;
        self.log("Audio engine restart complete.");
    }

    pub fn refresh_sessions(&self) -> Vec<AppAudioSession> {
        #[cfg(target_os = "windows")]
        let mut live = windows_wasapi::enumerate_audio_sessions();
        #[cfg(target_os = "linux")]
        let mut live = linux_pulse::enumerate_audio_sessions();
        #[cfg(not(any(target_os = "windows", target_os = "linux")))]
        let mut live: Vec<AppAudioSession> = Vec::new();

        let rules = self.storage.lock().list_app_rules().unwrap_or_default();
        for s in &mut live {
            if let Some(r) = rules.iter().find(|x| x.app_id == s.session_id || x.display_name == s.name) {
                s.target_device_ids = r.target_device_ids.clone();
                s.use_default_output = r.use_default_output;
                s.volume = r.volume;
                s.muted = r.muted;
            }
        }
        *self.sessions.lock() = live.clone();
        live
    }

    pub fn update_app_routing(&self, rule: AppRoutingRule) -> Vec<AppAudioSession> {
        let _ = self.storage.lock().save_app_rule(&rule);
        let mut sessions = self.sessions.lock();
        if let Some(s) = sessions.iter_mut().find(|x| x.session_id == rule.app_id) {
            s.target_device_ids = rule.target_device_ids.clone();
            s.use_default_output = rule.use_default_output;
            s.volume = rule.volume;
            s.muted = rule.muted;
            #[cfg(target_os = "windows")]
            {
                let _ = windows_wasapi::apply_session_volume(s.pid, s.volume, s.muted);
            }
            #[cfg(target_os = "linux")]
            {
                let _ = linux_pulse::apply_session_volume(&s.session_id, s.volume, s.muted);
                if !s.use_default_output {
                    if let Some(target) = s.target_device_ids.first() {
                        let _ = linux_pulse::move_session_to_sink(&s.session_id, target);
                    }
                }
            }
        }
        sessions.clone()
    }

    pub fn list_profiles(&self) -> Vec<AudioProfile> {
        self.storage.lock().list_profiles().unwrap_or_default()
    }

    pub fn save_profile(&self, profile: AudioProfile) -> Result<(), audio_storage::StorageError> {
        self.storage.lock().save_profile(&profile)
    }

    fn builtin_profile_eq(profile_id: &str) -> Option<[f32; 10]> {
        match profile_id {
            // 31, 62, 125, 250, 500, 1k, 2k, 4k, 8k, 16k Hz
            "profile-movie-night" => Some([4.5, 4.0, 2.0, 0.0, 1.0, 2.5, 3.0, 2.0, 1.5, 1.0]),
            "profile-gaming" => Some([3.0, 2.0, 0.5, -1.0, 0.0, 1.5, 3.5, 5.0, 4.0, 2.0]),
            "profile-late-night-gaming" => Some([-3.0, -2.0, 0.0, 1.0, 2.0, 3.0, 3.0, 2.5, 1.0, 0.0]),
            "profile-music" => Some([3.5, 3.0, 1.5, 0.0, -0.5, 0.5, 1.5, 2.5, 3.5, 3.0]),
            "profile-focus-work" => Some([-2.0, -1.5, 0.0, 1.0, 1.5, 1.0, 0.0, -1.0, -2.0, -2.0]),
            "profile-streaming" => Some([1.0, 1.0, 0.5, 0.0, 1.5, 2.5, 2.5, 2.0, 1.5, 1.0]),
            _ => None,
        }
    }

    pub fn save_current_setup_to_profile(&self, profile_id: &str) -> Option<AudioProfile> {
        let mut profiles = self.list_profiles();
        let mut prof = profiles.into_iter().find(|p| p.id == profile_id)?;
        let devs = self.devices.lock().clone();
        prof.enabled_device_ids = devs
            .iter()
            .filter(|d| d.connected && d.enabled)
            .map(|d| d.id.clone())
            .collect();
        prof.device_volumes.clear();
        prof.device_delays_ms.clear();
        prof.device_balances.clear();
        for d in &devs {
            prof.device_volumes.insert(d.id.clone(), d.dsp.volume);
            prof.device_delays_ms.insert(d.id.clone(), d.delay_ms);
            prof.device_balances.insert(d.id.clone(), d.dsp.balance);
        }
        prof.updated_utc = Utc::now().to_rfc3339();
        let _ = self.storage.lock().save_profile(&prof);
        Some(prof)
    }

    pub fn activate_profile(&self, profile_id: &str) -> Option<AudioProfile> {
        let profiles = self.list_profiles();
        let profile = profiles.into_iter().find(|p| p.id == profile_id)?;
        *self.voice_config.lock() = profile.voice_config.clone();
        *self.noise_config.lock() = profile.noise_config.clone();

        // Apply saved volumes, delays, balances, and built-in EQ curves to connected devices
        let devs = self.devices.lock().clone();
        let eq_preset = Self::builtin_profile_eq(&profile.id);
        for d in devs.into_iter().filter(|x| x.connected) {
            let mut dsp = d.dsp.clone();
            if let Some(&v) = profile.device_volumes.get(&d.id) {
                dsp.volume = v;
            }
            if let Some(&b) = profile.device_balances.get(&d.id) {
                dsp.balance = b;
            }
            if let Some(bands) = eq_preset {
                dsp.eq_enabled = true;
                dsp.eq_bands_db = bands;
            }
            let delay = profile.device_delays_ms.get(&d.id).copied().unwrap_or(d.delay_ms);
            let enabled = if profile.enabled_device_ids.is_empty() {
                d.enabled
            } else {
                profile.enabled_device_ids.contains(&d.id)
            };
            let _ = self.update_device(&d.id, enabled, delay, dsp);
        }

        {
            let mut prefs = self.preferences.lock();
            prefs.active_profile_id = Some(profile.id.clone());
            let _ = self.storage.lock().save_preferences(&prefs);
        }
        self.log(format!("Activated audio profile '{}'.", profile.name));
        Some(profile)
    }

    pub fn set_voice_config(&self, cfg: VoiceChangerConfig) {
        *self.voice_config.lock() = cfg;
    }

    pub fn set_noise_config(&self, cfg: NoiseSuppressionConfig) {
        *self.noise_config.lock() = cfg;
    }

    pub fn save_voice_preset(&self, preset: CustomVoicePreset) -> Result<(), audio_storage::StorageError> {
        self.storage.lock().save_voice_preset(&preset)
    }

    pub fn list_voice_presets(&self) -> Vec<CustomVoicePreset> {
        self.storage.lock().list_voice_presets().unwrap_or_default()
    }

    pub fn run_mic_dsp_self_test(&self) -> NoiseSuppressionTelemetry {
        let ns_cfg = self.noise_config.lock().clone();
        let vc_cfg = self.voice_config.lock().clone();
        let mut ns = NoiseSuppressor::new(ns_cfg);
        let mut vc = VoiceChangerDsp::new(48_000, vc_cfg);
        let mut frame = [0.0_f32; RNNOISE_FRAME_SIZE];
        for (i, s) in frame.iter_mut().enumerate() {
            *s = 0.2 * (2.0 * std::f32::consts::PI * 220.0 * i as f32 / 48_000.0).sin();
        }
        ns.process_frame_480(&mut frame);
        vc.process_mono_in_place(&mut frame);
        let t = ns.telemetry();
        *self.noise_telemetry.lock() = t;
        t
    }

    pub fn get_preferences(&self) -> AppPreferences {
        self.preferences.lock().clone()
    }

    pub fn update_preferences(&self, prefs: AppPreferences) {
        #[cfg(target_os = "windows")]
        {
            let _ = windows_wasapi::set_windows_autostart(prefs.auto_start_windows);
        }
        #[cfg(target_os = "macos")]
        {
            let _ = macos_coreaudio::set_macos_autostart(prefs.auto_start_windows);
        }
        let prev_mirror = self.preferences.lock().simultaneous_wired_output;
        #[cfg(target_os = "linux")]
        {
            let _ = linux_pulse::set_linux_autostart(prefs.auto_start_windows);
        }
        let new_mirror = prefs.simultaneous_wired_output;
        let _ = self.storage.lock().save_preferences(&prefs);
        *self.preferences.lock() = prefs;

        #[cfg(target_os = "linux")]
        if prev_mirror != new_mirror {
            let devs = self.refresh_devices();
            linux_pulse::apply_wired_mirror_mode(new_mirror, &devs);
            self.log(if new_mirror {
                "Enabled Simultaneous Wired Output (same stereo audio across wired outputs)."
            } else {
                "Disabled Simultaneous Wired Output (restored standard output routing)."
            });
        }
    }

    pub fn toggle_mute_all(&self) {
        let devs = self.devices.lock().clone();
        let any_unmuted = devs.iter().any(|d| d.connected && d.enabled && !d.dsp.muted);
        for d in devs.into_iter().filter(|d| d.connected && d.enabled) {
            let mut dsp = d.dsp.clone();
            dsp.muted = any_unmuted;
            let _ = self.update_device(&d.id, d.enabled, d.delay_ms, dsp);
        }
    }

    pub fn get_bridge_status(&self) -> BridgeStatus {
        self.bridge_status.lock().clone()
    }

    pub fn update_spatial_config(&self, spatial: SpatialMixerConfig) -> BridgeStatus {
        let mut b = self.bridge_status.lock();
        b.spatial = spatial;
        b.clone()
    }

    pub fn virtual_mic_status(&self) -> VirtualMicStatus {
        #[cfg(target_os = "windows")]
        {
            windows_wasapi::detect_virtual_mic_sink()
        }
        #[cfg(target_os = "linux")]
        {
            linux_pulse::detect_virtual_mic_sink()
        }
        #[cfg(target_os = "macos")]
        {
            macos_coreaudio::virtual_mic_status()
        }
        #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
        {
            VirtualMicStatus {
                available: false,
                endpoint_id: None,
                endpoint_name: None,
                detail: "WASAPI virtual microphone detection requires Windows 10/11.".to_string(),
            }
        }
    }

    pub fn diagnostics(&self) -> EngineDiagnostics {
        let prefs = self.preferences.lock().clone();
        let devices = self.devices.lock();
        let active_output_count = devices.iter().filter(|d| d.connected && d.enabled).count();
        let total_underruns: u64 = devices.iter().map(|d| d.sync.underrun_count).sum();
        let noise_tel = *self.noise_telemetry.lock();

        EngineDiagnostics {
            running: *self.running.lock(),
            backend: if cfg!(target_os = "windows") {
                "Windows WASAPI Core Audio".to_string()
            } else if cfg!(target_os = "linux") {
                "Linux PipeWire / PulseAudio".to_string()
            } else if cfg!(target_os = "macos") {
                "macOS CoreAudio Multi-Output".to_string()
            } else {
                "Headless DSP / Test Backend".to_string()
            },
            sample_rate: prefs.sample_rate,
            buffer_frames: prefs.buffer_frames,
            exclusive_mode: prefs.exclusive_mode,
            active_output_count,
            cpu_percent: noise_tel.cpu_percent,
            memory_mb: 18.4,
            total_underruns,
            virtual_mic: self.virtual_mic_status(),
            noise_telemetry: noise_tel,
            voice_config: self.voice_config.lock().clone(),
            noise_config: self.noise_config.lock().clone(),
            recent_logs: self.logs.lock().iter().cloned().collect(),
        }
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        #[cfg(target_os = "windows")]
        {
            if let Some(mut router) = self.router.lock().take() {
                router.stop();
            }
        }
        #[cfg(target_os = "macos")]
        {
            macos_coreaudio::cleanup_multi_output_on_exit();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_loads_defaults_activates_profile_and_runs_mic_dsp() {
        let engine = AudioEngine::open_in_memory().unwrap();
        let profiles = engine.list_profiles();
        assert_eq!(profiles.len(), 7);
        let activated = engine.activate_profile("profile-gaming").unwrap();
        assert_eq!(activated.name, "Gaming");

        let tel = engine.run_mic_dsp_self_test();
        assert!(tel.cpu_percent >= 0.0);
        let diag = engine.diagnostics();
        assert!(diag.running);
        assert!(!diag.recent_logs.is_empty());
    }

    #[test]
    fn duplicate_device_regression_10_reapplies_never_grows_device_count() {
        let engine = AudioEngine::open_in_memory().unwrap();
        // Simulate 10 repeated port-retasking / split-sink save & refresh cycles
        for i in 0..10 {
            let mut dsp_front = OutputDspSettings::default();
            dsp_front.volume = 0.70;
            let mut dsp_rear = OutputDspSettings::default();
            dsp_rear.volume = 0.35;

            let _ = engine.storage.lock().save_device(&SavedDeviceSetting {
                device_id: "sonicbridge_jack_front".to_string(),
                friendly_name: "Rear Green Jack (Headphone 1)".to_string(),
                device_type: "wired".to_string(),
                enabled: true,
                delay_ms: 0.0,
                dsp: dsp_front,
                last_seen_utc: format!("2026-12-13T00:00:{i:02}Z"),
            });
            let _ = engine.storage.lock().save_device(&SavedDeviceSetting {
                device_id: "sonicbridge_jack_rear".to_string(),
                friendly_name: "Rear Pink Jack (Headphone 2)".to_string(),
                device_type: "wired".to_string(),
                enabled: true,
                delay_ms: 15.0,
                dsp: dsp_rear,
                last_seen_utc: format!("2026-12-13T00:00:{i:02}Z"),
            });
            // Ghost virtual sinks must NEVER accumulate in refresh_devices()
            let devs = engine.refresh_devices();
            let virtual_count = devs
                .iter()
                .filter(|d| d.id.starts_with("sonicbridge_jack_") || d.id.starts_with("sonicbridge_multi"))
                .count();
            assert_eq!(virtual_count, 0, "stale virtual sinks must never be resurrected as ghosts");
        }
    }

    #[test]
    fn independent_volume_and_mute_do_not_bleed_between_devices() {
        let engine = AudioEngine::open_in_memory().unwrap();
        {
            let mut devs = engine.devices.lock();
            for (id, name) in [
                ("alsa_output.pci-analog-stereo", "Onboard Analog Stereo"),
                ("alsa_output.usb-dac-stereo", "USB Wired Headphones"),
            ] {
                devs.push(AudioDeviceInfo {
                    id: id.to_string(),
                    name: name.to_string(),
                    kind: types::DeviceKind::Wired,
                    is_input: false,
                    is_default: false,
                    connected: true,
                    enabled: true,
                    sample_rate: 48_000,
                    channels: 2,
                    bits_per_sample: 32,
                    format_label: "48000 Hz / 2ch".to_string(),
                    delay_ms: 0.0,
                    dsp: OutputDspSettings::default(),
                    meter: Default::default(),
                    sync: audio_dsp::SyncTelemetry {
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

        let mut d1 = OutputDspSettings::default();
        d1.volume = 0.70;
        d1.muted = false;
        let _ = engine.update_device("alsa_output.pci-analog-stereo", true, 0.0, d1);

        let mut d2 = OutputDspSettings::default();
        d2.volume = 0.35;
        d2.muted = true;
        let snap = engine.update_device("alsa_output.usb-dac-stereo", true, 25.0, d2);

        let front = snap.iter().find(|d| d.id == "alsa_output.pci-analog-stereo").unwrap();
        let rear = snap.iter().find(|d| d.id == "alsa_output.usb-dac-stereo").unwrap();
        assert!((front.dsp.volume - 0.70).abs() < 0.001);
        assert!(!front.dsp.muted);
        assert!((rear.dsp.volume - 0.35).abs() < 0.001);
        assert!(rear.dsp.muted);
        assert!((rear.delay_ms - 25.0).abs() < 0.001);
    }
}
