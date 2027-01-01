use audio_dsp::{
    LevelMeter, NoiseSuppressionConfig, NoiseSuppressionTelemetry, OutputDspSettings, SyncTelemetry,
    VoiceChangerConfig,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    Bluetooth,
    Wired,
    Usb,
    Hdmi,
    VirtualCable,
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
    pub kind: DeviceKind,
    pub is_input: bool,
    pub is_default: bool,
    pub connected: bool,
    pub enabled: bool,
    pub sample_rate: u32,
    pub channels: u16,
    pub bits_per_sample: u16,
    pub format_label: String,
    pub delay_ms: f32,
    pub dsp: OutputDspSettings,
    pub meter: LevelMeter,
    pub sync: SyncTelemetry,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppAudioSession {
    pub session_id: String,
    pub pid: u32,
    pub name: String,
    pub executable: String,
    pub target_device_ids: Vec<String>,
    pub use_default_output: bool,
    pub volume: f32,
    pub muted: bool,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VirtualMicStatus {
    pub available: bool,
    pub endpoint_id: Option<String>,
    pub endpoint_name: Option<String>,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineDiagnostics {
    pub running: bool,
    pub backend: String,
    pub sample_rate: u32,
    pub buffer_frames: u32,
    pub exclusive_mode: bool,
    pub active_output_count: usize,
    pub cpu_percent: f32,
    pub memory_mb: f32,
    pub total_underruns: u64,
    pub virtual_mic: VirtualMicStatus,
    pub noise_telemetry: NoiseSuppressionTelemetry,
    pub voice_config: VoiceChangerConfig,
    pub noise_config: NoiseSuppressionConfig,
    pub recent_logs: Vec<String>,
}

/// Infers device transport type from Windows friendly name.
pub fn classify_device_kind(name: &str) -> DeviceKind {
    let lower = name.to_lowercase();
    if lower.contains("vb-audio") || lower.contains("cable") || lower.contains("virtual") {
        DeviceKind::VirtualCable
    } else if lower.contains("bluetooth")
        || lower.contains("airpods")
        || lower.contains("wh-1000")
        || lower.contains("buds")
        || lower.contains("bose")
        || lower.contains("hands-free")
        || lower.contains("stereo")
    {
        DeviceKind::Bluetooth
    } else if lower.contains("hdmi") || lower.contains("displayport") || lower.contains("nvidia") || lower.contains("soundbar") {
        DeviceKind::Hdmi
    } else if lower.contains("usb") || lower.contains("dac") || lower.contains("scarlett") || lower.contains("hyperx") {
        DeviceKind::Usb
    } else if lower.contains("realtek") || lower.contains("headphone") || lower.contains("speaker") || lower.contains("aux") {
        DeviceKind::Wired
    } else {
        DeviceKind::Other
    }
}
