#![cfg(target_os = "windows")]

use crate::types::{
    classify_device_kind, AppAudioSession, AudioDeviceInfo, DeviceKind, VirtualMicStatus,
};
use audio_dsp::{
    LevelMeter, NoiseSuppressionConfig, NoiseSuppressor, OutputChannelStrip, OutputDspSettings,
    RingConsumer, RingProducer, SpscRingBuffer, StereoDelayLine, StereoResampler, SyncDriftMonitor,
    SyncTelemetry, VoiceChangerConfig, VoiceChangerDsp, RNNOISE_FRAME_SIZE,
};
use parking_lot::RwLock;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eCapture, eConsole, eRender, IAudioCaptureClient, IAudioClient, IAudioRenderClient,
    IAudioSessionControl2, IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator,
    ISimpleAudioVolume, MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT,
    AUDCLNT_SHAREMODE_EXCLUSIVE, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK,
    DEVICE_STATE_ACTIVE, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
};
use windows::Win32::Media::KernelStreaming::{
    KSDATAFORMAT_SUBTYPE_PCM, WAVE_FORMAT_EXTENSIBLE,
};
use windows::Win32::Media::Multimedia::{
    KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, WAVE_FORMAT_IEEE_FLOAT,
};
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED, STGM_READ,
};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SampleFormat {
    Float32,
    Pcm16,
    Pcm32,
}

unsafe fn detect_sample_format(fmt_ptr: *const WAVEFORMATEX) -> SampleFormat {
    let fmt = *fmt_ptr;
    let tag = fmt.wFormatTag as u32;
    if tag == WAVE_FORMAT_IEEE_FLOAT {
        return SampleFormat::Float32;
    }
    if tag == 1 {
        // WAVE_FORMAT_PCM
        return if fmt.wBitsPerSample == 16 {
            SampleFormat::Pcm16
        } else {
            SampleFormat::Pcm32
        };
    }
    if tag == WAVE_FORMAT_EXTENSIBLE && fmt.cbSize >= 22 {
        let ext = &*(fmt_ptr as *const WAVEFORMATEXTENSIBLE);
        let sub = ext.SubFormat;
        if sub == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT {
            return SampleFormat::Float32;
        }
        if sub == KSDATAFORMAT_SUBTYPE_PCM {
            return if fmt.wBitsPerSample == 16 {
                SampleFormat::Pcm16
            } else {
                SampleFormat::Pcm32
            };
        }
    }
    if fmt.wBitsPerSample == 16 {
        SampleFormat::Pcm16
    } else {
        SampleFormat::Float32
    }
}

struct ComGuard;
impl ComGuard {
    fn init() -> Self {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        Self
    }
}
impl Drop for ComGuard {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}

unsafe fn pwstr_to_string(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    let s = p.to_string().unwrap_or_default();
    CoTaskMemFree(Some(p.0 as *const _));
    s
}

unsafe fn device_friendly_name(dev: &IMMDevice) -> String {
    if let Ok(store) = dev.OpenPropertyStore(STGM_READ) {
        if let Ok(pv) = store.GetValue(&PKEY_Device_FriendlyName) {
            if let Ok(pw) = PropVariantToStringAlloc(&pv) {
                return pwstr_to_string(pw);
            }
        }
    }
    "Unknown Audio Device".to_string()
}

pub fn default_render_device_id() -> Option<String> {
    let _com = ComGuard::init();
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let dev = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        let id = dev.GetId().ok()?;
        Some(pwstr_to_string(id))
    }
}

/// Directly controls Windows hardware endpoint volume & mute via IAudioEndpointVolume.
pub fn set_endpoint_volume(device_id: &str, volume: f32, muted: bool) -> bool {
    let _com = ComGuard::init();
    unsafe {
        let Ok(enumerator) =
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return false;
        };
        let wide_id: Vec<u16> = device_id.encode_utf16().chain(std::iter::once(0)).collect();
        let Ok(dev) = enumerator.GetDevice(PCWSTR(wide_id.as_ptr())) else {
            return false;
        };
        let Ok(ep_vol) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) else {
            return false;
        };
        let _ = ep_vol.SetMasterVolumeLevelScalar(volume.clamp(0.0, 1.0), std::ptr::null());
        let _ = ep_vol.SetMute(muted, std::ptr::null());
        true
    }
}

/// Enumerates active Windows render or capture endpoints via WASAPI IMMDeviceEnumerator.
pub fn enumerate_devices(is_input: bool) -> Vec<AudioDeviceInfo> {
    let _com = ComGuard::init();
    let mut out = Vec::new();
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            match CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) {
                Ok(e) => e,
                Err(_) => return out,
            };

        let flow = if is_input { eCapture } else { eRender };
        let default_id = enumerator
            .GetDefaultAudioEndpoint(flow, eConsole)
            .ok()
            .and_then(|d| d.GetId().ok())
            .map(|p| pwstr_to_string(p))
            .unwrap_or_default();

        let collection = match enumerator.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) {
            Ok(c) => c,
            Err(_) => return out,
        };

        let count = collection.GetCount().unwrap_or(0);
        for i in 0..count {
            if let Ok(dev) = collection.Item(i) {
                let id = dev.GetId().map(|p| pwstr_to_string(p)).unwrap_or_default();
                let name = device_friendly_name(&dev);
                let mut sample_rate = 48_000u32;
                let mut channels = 2u16;
                let mut bits_per_sample = 32u16;
                let mut fmt_str = "32-bit float";

                if let Ok(client) = dev.Activate::<IAudioClient>(CLSCTX_ALL, None) {
                    if let Ok(fmt_ptr) = client.GetMixFormat() {
                        if !fmt_ptr.is_null() {
                            let fmt: WAVEFORMATEX = *fmt_ptr;
                            sample_rate = fmt.nSamplesPerSec;
                            channels = fmt.nChannels;
                            bits_per_sample = fmt.wBitsPerSample;
                            fmt_str = match detect_sample_format(fmt_ptr) {
                                SampleFormat::Float32 => "32-bit float",
                                SampleFormat::Pcm16 => "16-bit PCM",
                                SampleFormat::Pcm32 => "32-bit PCM",
                            };
                            CoTaskMemFree(Some(fmt_ptr as *const _));
                        }
                    }
                }

                // Read real Windows endpoint volume & mute state
                let mut dsp = OutputDspSettings::default();
                if let Ok(ep_vol) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                    if let Ok(v) = ep_vol.GetMasterVolumeLevelScalar() {
                        dsp.volume = v;
                    }
                    if let Ok(m) = ep_vol.GetMute() {
                        dsp.muted = m.as_bool();
                    }
                }

                let is_default = id == default_id;
                let kind = classify_device_kind(&name);
                out.push(AudioDeviceInfo {
                    is_default,
                    id,
                    name,
                    kind,
                    is_input,
                    connected: true,
                    // Default Windows output is active by default so Dashboard reflects reality immediately
                    enabled: is_default && !is_input,
                    sample_rate,
                    channels,
                    bits_per_sample,
                    format_label: format!("{fmt_str} · {sample_rate} Hz · {channels}ch"),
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
        }
    }
    out
}

/// Detects whether a compatible Virtual Audio Device (e.g., VB-Cable) is installed.
pub fn detect_virtual_mic_sink() -> VirtualMicStatus {
    let outputs = enumerate_devices(false);
    if let Some(vc) = outputs.into_iter().find(|d| d.kind == DeviceKind::VirtualCable) {
        VirtualMicStatus {
            available: true,
            endpoint_id: Some(vc.id),
            endpoint_name: Some(vc.name.clone()),
            detail: format!(
                "Virtual audio endpoint detected ({}). Select its paired Virtual Microphone in Discord, Zoom, or OBS.",
                vc.name
            ),
        }
    } else {
        VirtualMicStatus {
            available: false,
            endpoint_id: None,
            endpoint_name: None,
            detail: "No virtual audio cable detected. Install VB-Cable (vb-audio.com) to expose processed voice audio to Discord/Zoom/OBS.".to_string(),
        }
    }
}

/// Enumerates active Windows audio sessions on the default render endpoint via IAudioSessionManager2.

/// Resolves a Windows PID to a clean, human-readable application name (e.g. "Brave Browser").
fn resolve_process_display_name(pid: u32) -> Option<String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };

    if pid == 0 {
        return None;
    }
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if !ok || len == 0 {
            return None;
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        let stem = std::path::Path::new(&full)
            .file_stem()
            .and_then(|s| s.to_str())?
            .to_string();
        let pretty = match stem.to_ascii_lowercase().as_str() {
            "brave" => "Brave Browser".to_string(),
            "chrome" => "Google Chrome".to_string(),
            "msedge" => "Microsoft Edge".to_string(),
            "firefox" => "Mozilla Firefox".to_string(),
            "opera" => "Opera".to_string(),
            "spotify" => "Spotify".to_string(),
            "discord" => "Discord".to_string(),
            "obs64" | "obs32" => "OBS Studio".to_string(),
            "vlc" => "VLC Media Player".to_string(),
            "teams" | "ms-teams" => "Microsoft Teams".to_string(),
            "zoom" => "Zoom".to_string(),
            "whatsapp" => "WhatsApp".to_string(),
            "telegram" => "Telegram".to_string(),
            "steamwebhelper" => "Steam".to_string(),
            other => {
                let mut chars = other.chars();
                match chars.next() {
                    Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
                    None => stem,
                }
            }
        };
        Some(pretty)
    }
}

pub fn enumerate_audio_sessions() -> Vec<AppAudioSession> {
    let _com = ComGuard::init();
    let mut sessions: Vec<AppAudioSession> = Vec::new();
    let mut seen_names = std::collections::HashSet::<String>::new();
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            match CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) {
                Ok(e) => e,
                Err(_) => return sessions,
            };
        let dev = match enumerator.GetDefaultAudioEndpoint(eRender, eConsole) {
            Ok(d) => d,
            Err(_) => return sessions,
        };
        let mgr: IAudioSessionManager2 = match dev.Activate(CLSCTX_ALL, None) {
            Ok(m) => m,
            Err(_) => return sessions,
        };
        let enum_sessions = match mgr.GetSessionEnumerator() {
            Ok(e) => e,
            Err(_) => return sessions,
        };
        let count = enum_sessions.GetCount().unwrap_or(0);
        for i in 0..count {
            if let Ok(ctrl) = enum_sessions.GetSession(i) {
                if let Ok(ctrl2) = windows::core::Interface::cast::<IAudioSessionControl2>(&ctrl) {
                    // Skip Windows System Sounds (which often displays as @%SystemRoot%\System32\shell32.dll,...)
                    if ctrl2.IsSystemSoundsSession() == windows::Win32::Foundation::S_OK {
                        continue;
                    }
                    let pid = ctrl2.GetProcessId().unwrap_or(0);
                    if pid == 0 {
                        continue;
                    }
                    let display = ctrl2
                        .GetDisplayName()
                        .map(|p| pwstr_to_string(p))
                        .unwrap_or_default();
                    if display.starts_with("@%SystemRoot%") || display.to_ascii_lowercase().contains("shell32.dll") {
                        continue;
                    }

                    let name = resolve_process_display_name(pid).unwrap_or_else(|| {
                        if !display.is_empty() {
                            display.clone()
                        } else {
                            format!("App ({pid})")
                        }
                    });

                    // Deduplicate multi-process browser sessions (e.g. Brave spawns multiple audio sessions)
                    if !seen_names.insert(name.clone()) {
                        continue;
                    }

                    let session_id = ctrl2
                        .GetSessionIdentifier()
                        .map(|p| pwstr_to_string(p))
                        .unwrap_or_else(|_| format!("pid-{pid}"));

                    let (volume, muted) =
                        if let Ok(vol) = windows::core::Interface::cast::<ISimpleAudioVolume>(&ctrl)
                        {
                            let v = vol.GetMasterVolume().unwrap_or(1.0);
                            let m = vol.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                            (v, m)
                        } else {
                            (1.0, false)
                        };

                    sessions.push(AppAudioSession {
                        session_id,
                        pid,
                        name: name.clone(),
                        executable: format!("pid:{pid}"),
                        target_device_ids: Vec::new(),
                        use_default_output: true,
                        volume,
                        muted,
                        active: true,
                    });
                }
            }
        }
    }
    sessions
}

/// Applies volume and mute directly to a Windows audio session by PID via ISimpleAudioVolume.
pub fn apply_session_volume(target_pid: u32, volume: f32, muted: bool) -> bool {
    let _com = ComGuard::init();
    unsafe {
        let Ok(enumerator) =
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return false;
        };
        let Ok(dev) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) else {
            return false;
        };
        let Ok(mgr) = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
            return false;
        };
        let Ok(enum_sessions) = mgr.GetSessionEnumerator() else {
            return false;
        };
        let count = enum_sessions.GetCount().unwrap_or(0);
        for i in 0..count {
            if let Ok(ctrl) = enum_sessions.GetSession(i) {
                if let Ok(ctrl2) = windows::core::Interface::cast::<IAudioSessionControl2>(&ctrl) {
                    if ctrl2.GetProcessId().unwrap_or(0) == target_pid {
                        if let Ok(vol) = windows::core::Interface::cast::<ISimpleAudioVolume>(&ctrl)
                        {
                            let _ = vol.SetMasterVolume(volume.clamp(0.0, 1.0), std::ptr::null());
                            let _ = vol.SetMute(muted, std::ptr::null());
                            return true;
                        }
                    }
                }
            }
        }
    }
    false
}

/// Shared live parameters for one active secondary WASAPI render endpoint thread.
pub struct OutputWorkerParams {
    pub dsp: RwLock<OutputDspSettings>,
    pub delay_ms: RwLock<f32>,
    pub meter: RwLock<LevelMeter>,
    pub sync: RwLock<SyncTelemetry>,
}

/// Active multi-device WASAPI loopback capture + secondary render fan-out engine.
/// IMPORTANT: Never re-renders loopback back into the default loopback source device
/// (which would cause a feedback loop / high-frequency hiss). Default device volume/mute
/// is controlled directly via IAudioEndpointVolume.
pub struct WasapiMultiRouter {
    stop_flag: Arc<AtomicBool>,
    capture_thread: Option<JoinHandle<()>>,
    render_threads: Vec<JoinHandle<()>>,
    producers: Arc<RwLock<HashMap<String, RingProducer>>>,
    params: Arc<RwLock<HashMap<String, Arc<OutputWorkerParams>>>>,
}

impl WasapiMultiRouter {
    pub fn start(
        active_device_ids: Vec<(String, OutputDspSettings, f32)>,
        exclusive_mode: bool,
    ) -> Self {
        let default_id = default_render_device_id().unwrap_or_default();
        let secondary: Vec<_> = active_device_ids
            .into_iter()
            .filter(|(id, _, _)| id != &default_id)
            .collect();

        let stop_flag = Arc::new(AtomicBool::new(false));
        let producers = Arc::new(RwLock::new(HashMap::new()));
        let params = Arc::new(RwLock::new(HashMap::new()));
        let capture_rate = Arc::new(AtomicU32::new(48_000));
        let mut render_threads = Vec::new();

        if secondary.is_empty() {
            return Self {
                stop_flag,
                capture_thread: None,
                render_threads,
                producers,
                params,
            };
        }

        for (dev_id, dsp_cfg, delay_ms) in secondary {
            let (prod, cons) = SpscRingBuffer::new(96_000 * 2);
            let p = Arc::new(OutputWorkerParams {
                dsp: RwLock::new(dsp_cfg),
                delay_ms: RwLock::new(delay_ms),
                meter: RwLock::new(LevelMeter::default()),
                sync: RwLock::new(SyncTelemetry {
                    configured_delay_ms: delay_ms,
                    estimated_drift_ms: 0.0,
                    estimated_skew_ppm: 0.0,
                    buffer_fill_ms: 0.0,
                    underrun_count: 0,
                    overrun_count: 0,
                    synced: true,
                }),
            });
            producers.write().insert(dev_id.clone(), prod);
            params.write().insert(dev_id.clone(), Arc::clone(&p));

            let stop_c = Arc::clone(&stop_flag);
            let rate_c = Arc::clone(&capture_rate);
            let handle = thread::spawn(move || {
                run_render_worker(dev_id, cons, p, stop_c, rate_c, exclusive_mode);
            });
            render_threads.push(handle);
        }

        let stop_cap = Arc::clone(&stop_flag);
        let prod_cap = Arc::clone(&producers);
        let rate_cap = Arc::clone(&capture_rate);
        let capture_thread = Some(thread::spawn(move || {
            run_loopback_capture_worker(prod_cap, stop_cap, rate_cap);
        }));

        Self {
            stop_flag,
            capture_thread,
            render_threads,
            producers,
            params,
        }
    }

    pub fn update_device_params(&self, device_id: &str, dsp: OutputDspSettings, delay_ms: f32) {
        if let Some(p) = self.params.read().get(device_id) {
            *p.dsp.write() = dsp;
            *p.delay_ms.write() = delay_ms;
        }
    }

    pub fn telemetry_snapshot(&self) -> HashMap<String, (LevelMeter, SyncTelemetry)> {
        let mut out = HashMap::new();
        for (id, p) in self.params.read().iter() {
            out.insert(id.clone(), (*p.meter.read(), p.sync.read().clone()));
        }
        out
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(h) = self.capture_thread.take() {
            let _ = h.join();
        }
        for h in self.render_threads.drain(..) {
            let _ = h.join();
        }
        self.producers.write().clear();
    }
}

impl Drop for WasapiMultiRouter {
    fn drop(&mut self) {
        self.stop();
    }
}

fn boost_mmcss_pro_audio() -> Option<windows::Win32::Foundation::HANDLE> {
    let mut task_idx = 0u32;
    let wide: Vec<u16> = "Pro Audio\0".encode_utf16().collect();
    unsafe { AvSetMmThreadCharacteristicsW(PCWSTR(wide.as_ptr()), &mut task_idx).ok() }
}

fn run_loopback_capture_worker(
    producers: Arc<RwLock<HashMap<String, RingProducer>>>,
    stop: Arc<AtomicBool>,
    capture_rate: Arc<AtomicU32>,
) {
    let _com = ComGuard::init();
    let mmcss = boost_mmcss_pro_audio();

    unsafe {
        let Ok(enumerator) =
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return;
        };
        let Ok(dev) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) else {
            return;
        };
        let Ok(client) = dev.Activate::<IAudioClient>(CLSCTX_ALL, None) else {
            return;
        };
        let Ok(fmt_ptr) = client.GetMixFormat() else {
            return;
        };
        let in_rate = (*fmt_ptr).nSamplesPerSec;
        let channels = (*fmt_ptr).nChannels as usize;
        let sample_fmt = detect_sample_format(fmt_ptr);
        capture_rate.store(in_rate, Ordering::Relaxed);

        let hns_duration = 200_000i64; // 20 ms loopback buffer
        if client
            .Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK,
                hns_duration,
                0,
                fmt_ptr,
                None,
            )
            .is_err()
        {
            CoTaskMemFree(Some(fmt_ptr as *const _));
            return;
        }
        CoTaskMemFree(Some(fmt_ptr as *const _));

        let Ok(capture) = client.GetService::<IAudioCaptureClient>() else {
            return;
        };
        let _ = client.Start();

        let mut stereo_scratch = Vec::<f32>::with_capacity(8192);
        while !stop.load(Ordering::Relaxed) {
            let Ok(mut pkt_len) = capture.GetNextPacketSize() else {
                thread::sleep(Duration::from_millis(2));
                continue;
            };
            if pkt_len == 0 {
                thread::sleep(Duration::from_millis(2));
                continue;
            }
            while pkt_len > 0 && !stop.load(Ordering::Relaxed) {
                let mut data_ptr = std::ptr::null_mut();
                let mut frames = 0u32;
                let mut flags = 0u32;
                if capture
                    .GetBuffer(&mut data_ptr, &mut frames, &mut flags, None, None)
                    .is_ok()
                {
                    let n_frames = frames as usize;
                    stereo_scratch.clear();
                    let is_silent = (flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0;

                    if n_frames > 0 && channels >= 1 {
                        if is_silent || data_ptr.is_null() {
                            stereo_scratch.resize(n_frames * 2, 0.0);
                        } else {
                            match sample_fmt {
                                SampleFormat::Float32 => {
                                    let sl = std::slice::from_raw_parts(
                                        data_ptr as *const f32,
                                        n_frames * channels,
                                    );
                                    for f in 0..n_frames {
                                        let l = sl[f * channels];
                                        let r = if channels >= 2 { sl[f * channels + 1] } else { l };
                                        stereo_scratch.push(l);
                                        stereo_scratch.push(r);
                                    }
                                }
                                SampleFormat::Pcm16 => {
                                    let sl = std::slice::from_raw_parts(
                                        data_ptr as *const i16,
                                        n_frames * channels,
                                    );
                                    for f in 0..n_frames {
                                        let l = sl[f * channels] as f32 / 32768.0;
                                        let r = if channels >= 2 {
                                            sl[f * channels + 1] as f32 / 32768.0
                                        } else {
                                            l
                                        };
                                        stereo_scratch.push(l);
                                        stereo_scratch.push(r);
                                    }
                                }
                                SampleFormat::Pcm32 => {
                                    let sl = std::slice::from_raw_parts(
                                        data_ptr as *const i32,
                                        n_frames * channels,
                                    );
                                    for f in 0..n_frames {
                                        let l = sl[f * channels] as f32 / 2_147_483_648.0;
                                        let r = if channels >= 2 {
                                            sl[f * channels + 1] as f32 / 2_147_483_648.0
                                        } else {
                                            l
                                        };
                                        stereo_scratch.push(l);
                                        stereo_scratch.push(r);
                                    }
                                }
                            }
                        }
                    }
                    let _ = capture.ReleaseBuffer(frames);

                    if !stereo_scratch.is_empty() {
                        let map = producers.read();
                        for prod in map.values() {
                            prod.push_slice(&stereo_scratch);
                        }
                    }
                }
                pkt_len = capture.GetNextPacketSize().unwrap_or(0);
            }
        }
        let _ = client.Stop();
    }

    if let Some(h) = mmcss {
        unsafe {
            let _ = AvRevertMmThreadCharacteristics(h);
        }
    }
}

fn run_render_worker(
    device_id: String,
    consumer: RingConsumer,
    params: Arc<OutputWorkerParams>,
    stop: Arc<AtomicBool>,
    capture_rate: Arc<AtomicU32>,
    exclusive_mode: bool,
) {
    let _com = ComGuard::init();
    let mmcss = boost_mmcss_pro_audio();

    unsafe {
        let Ok(enumerator) =
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return;
        };
        let wide_id: Vec<u16> = device_id.encode_utf16().chain(std::iter::once(0)).collect();
        let Ok(dev) = enumerator.GetDevice(PCWSTR(wide_id.as_ptr())) else {
            return;
        };
        let Ok(client) = dev.Activate::<IAudioClient>(CLSCTX_ALL, None) else {
            return;
        };
        let Ok(fmt_ptr) = client.GetMixFormat() else {
            return;
        };
        let out_rate = (*fmt_ptr).nSamplesPerSec;
        let out_channels = (*fmt_ptr).nChannels as usize;
        let out_fmt = detect_sample_format(fmt_ptr);

        let share_mode = if exclusive_mode {
            AUDCLNT_SHAREMODE_EXCLUSIVE
        } else {
            AUDCLNT_SHAREMODE_SHARED
        };
        let hns_duration = 400_000i64; // 40 ms render buffer for glitch-free Bluetooth/USB
        let init_res = client.Initialize(share_mode, 0, hns_duration, 0, fmt_ptr, None);
        if init_res.is_err() && exclusive_mode {
            if client
                .Initialize(AUDCLNT_SHAREMODE_SHARED, 0, hns_duration, 0, fmt_ptr, None)
                .is_err()
            {
                CoTaskMemFree(Some(fmt_ptr as *const _));
                return;
            }
        } else if init_res.is_err() {
            CoTaskMemFree(Some(fmt_ptr as *const _));
            return;
        }
        CoTaskMemFree(Some(fmt_ptr as *const _));

        let Ok(buf_frames) = client.GetBufferSize() else {
            return;
        };
        let Ok(render) = client.GetService::<IAudioRenderClient>() else {
            return;
        };

        let mut cur_in_rate = capture_rate.load(Ordering::Relaxed);
        let mut resampler = StereoResampler::new(cur_in_rate, out_rate);
        let mut delay = StereoDelayLine::new(out_rate, 500);
        let mut strip = OutputChannelStrip::new(out_rate);
        let mut drift = SyncDriftMonitor::new(cur_in_rate, 25.0);

        let mut in_buf = vec![0.0_f32; buf_frames as usize * 4];
        let mut work_buf = vec![0.0_f32; buf_frames as usize * 4];

        let _ = client.Start();
        while !stop.load(Ordering::Relaxed) {
            let new_in_rate = capture_rate.load(Ordering::Relaxed);
            if new_in_rate != cur_in_rate {
                cur_in_rate = new_in_rate;
                resampler.set_rates(cur_in_rate, out_rate);
            }

            let padding = client.GetCurrentPadding().unwrap_or(0);
            let avail_out_frames = buf_frames.saturating_sub(padding) as usize;
            let avail_in_frames = consumer.available_read() / 2;

            // Only render when we have real captured frames (never interleave zero-padded static!)
            if avail_out_frames < 64 || avail_in_frames < 64 {
                thread::sleep(Duration::from_millis(3));
                continue;
            }

            let frames_to_pop = avail_in_frames
                .min(avail_out_frames)
                .min(in_buf.len() / 2);
            let popped = consumer.pop_slice(&mut in_buf[..frames_to_pop * 2]);

            let ppm = drift.update(consumer.available_read() / 2);
            resampler.set_drift_ppm(ppm);
            let resampled = resampler.process(
                &in_buf[..popped],
                &mut work_buf[..avail_out_frames * 2],
            );
            let out_frames = (resampled / 2).min(avail_out_frames);
            if out_frames == 0 {
                continue;
            }

            let active_slice = &mut work_buf[..out_frames * 2];
            let target_delay = *params.delay_ms.read();
            delay.set_delay_ms(target_delay);
            delay.process_in_place(active_slice);

            let dsp_cfg = params.dsp.read().clone();
            strip.update_settings(dsp_cfg);
            let meter = strip.process_in_place(active_slice);

            if let Ok(dst_ptr) = render.GetBuffer(out_frames as u32) {
                match out_fmt {
                    SampleFormat::Float32 => {
                        let dst = std::slice::from_raw_parts_mut(
                            dst_ptr as *mut f32,
                            out_frames * out_channels,
                        );
                        for f in 0..out_frames {
                            let l = active_slice[f * 2];
                            let r = active_slice[f * 2 + 1];
                            if out_channels >= 2 {
                                dst[f * out_channels] = l;
                                dst[f * out_channels + 1] = r;
                                for ch in 2..out_channels {
                                    dst[f * out_channels + ch] = 0.0;
                                }
                            } else if out_channels == 1 {
                                dst[f] = 0.5 * (l + r);
                            }
                        }
                    }
                    SampleFormat::Pcm16 => {
                        let dst = std::slice::from_raw_parts_mut(
                            dst_ptr as *mut i16,
                            out_frames * out_channels,
                        );
                        for f in 0..out_frames {
                            let l = (active_slice[f * 2].clamp(-1.0, 1.0) * 32767.0) as i16;
                            let r = (active_slice[f * 2 + 1].clamp(-1.0, 1.0) * 32767.0) as i16;
                            if out_channels >= 2 {
                                dst[f * out_channels] = l;
                                dst[f * out_channels + 1] = r;
                                for ch in 2..out_channels {
                                    dst[f * out_channels + ch] = 0;
                                }
                            } else if out_channels == 1 {
                                dst[f] = ((l as i32 + r as i32) / 2) as i16;
                            }
                        }
                    }
                    SampleFormat::Pcm32 => {
                        let dst = std::slice::from_raw_parts_mut(
                            dst_ptr as *mut i32,
                            out_frames * out_channels,
                        );
                        for f in 0..out_frames {
                            let l =
                                (active_slice[f * 2].clamp(-1.0, 1.0) * 2_147_483_647.0) as i32;
                            let r = (active_slice[f * 2 + 1].clamp(-1.0, 1.0) * 2_147_483_647.0)
                                as i32;
                            if out_channels >= 2 {
                                dst[f * out_channels] = l;
                                dst[f * out_channels + 1] = r;
                                for ch in 2..out_channels {
                                    dst[f * out_channels + ch] = 0;
                                }
                            } else if out_channels == 1 {
                                dst[f] = ((l as i64 + r as i64) / 2) as i32;
                            }
                        }
                    }
                }
                let _ = render.ReleaseBuffer(out_frames as u32, 0);
            }

            *params.meter.write() = meter;
            *params.sync.write() = drift.snapshot(
                target_delay,
                consumer.underrun_count(),
                consumer.overrun_count(),
            );
        }
        let _ = client.Stop();
    }

    if let Some(h) = mmcss {
        unsafe {
            let _ = AvRevertMmThreadCharacteristics(h);
        }
    }
}

/// Processes a mono 48 kHz microphone frame through RNNoise + VoiceChangerDsp.
pub fn process_mic_frame_realtime(
    ns: &mut NoiseSuppressor,
    vc: &mut VoiceChangerDsp,
    ns_cfg: NoiseSuppressionConfig,
    vc_cfg: VoiceChangerConfig,
    frame: &mut [f32; RNNOISE_FRAME_SIZE],
) {
    ns.set_config(ns_cfg);
    vc.set_config(vc_cfg);
    ns.process_frame_480(frame);
    vc.process_mono_in_place(frame);
}


/// Switches the Windows default playback device using the standard COM IPolicyConfig interface
/// (used by EarTrumpet/SoundSwitch). Enables Smart Bluetooth+Wired Sync so the wired speaker
/// becomes a secondary stream with full 0-500ms delay offset without manual Windows Settings changes.
pub fn set_default_playback_device(device_id: &str) -> bool {
    use windows::core::{GUID, HRESULT};
    use windows::Win32::Media::Audio::{eCommunications, eMultimedia, ERole};

    // CLSID_CPolicyConfigClient: {870AF99C-171D-4F9E-AF0D-E63DF40C2BC9}
    const CLSID_POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
    // IID_IPolicyConfig: {F8679F50-850A-41CF-9C72-430F290290C8}
    const IID_POLICY_CONFIG: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);

    #[repr(C)]
    struct IPolicyConfigVtbl {
        // IUnknown (0..3) + IPolicyConfig methods (3..13)
        _padding: [*const std::ffi::c_void; 13],
        set_default_endpoint: unsafe extern "system" fn(
            this: *mut std::ffi::c_void,
            wsz_device_id: PCWSTR,
            role: ERole,
        ) -> HRESULT,
    }

    #[repr(C)]
    struct IPolicyConfigRaw {
        vtbl: *const IPolicyConfigVtbl,
    }

    let _com = ComGuard::init();
    unsafe {
        let Ok(unk) = CoCreateInstance::<_, windows::core::IUnknown>(&CLSID_POLICY_CONFIG, None, CLSCTX_ALL) else {
            return false;
        };
        let mut raw_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
        let hr = windows::core::Interface::query(&unk, &IID_POLICY_CONFIG, &mut raw_ptr);
        if hr.is_err() || raw_ptr.is_null() {
            return false;
        }
        let wide_id: Vec<u16> = device_id.encode_utf16().chain(std::iter::once(0)).collect();
        let iface = &*(raw_ptr as *const IPolicyConfigRaw);
        let vtbl = &*iface.vtbl;
        let r1 = (vtbl.set_default_endpoint)(raw_ptr, PCWSTR(wide_id.as_ptr()), eConsole);
        let r2 = (vtbl.set_default_endpoint)(raw_ptr, PCWSTR(wide_id.as_ptr()), eMultimedia);
        let _ = (vtbl.set_default_endpoint)(raw_ptr, PCWSTR(wide_id.as_ptr()), eCommunications);
        // Release IUnknown (vtable slot 2)
        let release: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32 =
            std::mem::transmute(vtbl._padding[2]);
        release(raw_ptr);
        r1.is_ok() || r2.is_ok()
    }
}

/// Enables or disables SonicBridge auto-start with Windows via HKCU\...\Run (no admin needed).
pub fn set_windows_autostart(enabled: bool) -> bool {
    use windows::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
        KEY_SET_VALUE, REG_SZ,
    };

    let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Run\0"
        .encode_utf16()
        .collect();
    let val_name: Vec<u16> = "SonicBridge\0".encode_utf16().collect();

    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let ok = if enabled {
            if let Ok(exe) = std::env::current_exe() {
                let cmd = format!("\"{}\" --minimized\0", exe.display());
                let wide: Vec<u16> = cmd.encode_utf16().collect();
                let bytes = std::slice::from_raw_parts(
                    wide.as_ptr() as *const u8,
                    wide.len() * 2,
                );
                RegSetValueExW(hkey, PCWSTR(val_name.as_ptr()), 0, REG_SZ, Some(bytes)).is_ok()
            } else {
                false
            }
        } else {
            RegDeleteValueW(hkey, PCWSTR(val_name.as_ptr())).is_ok()
        };
        let _ = RegCloseKey(hkey);
        ok
    }
}
