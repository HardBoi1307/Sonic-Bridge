#![cfg(target_os = "linux")]

use serde::{Deserialize, Serialize};
use std::fs;
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinuxAudioEnvironment {
    pub distro_name: String,
    pub distro_id: String,
    pub kernel_version: String,
    pub desktop_env: String,
    pub session_type: String,
    pub audio_server: String,
    pub has_pipewire: bool,
    pub has_wireplumber: bool,
    pub has_pulseaudio_compat: bool,
    pub has_alsa: bool,
    pub has_amixer: bool,
    pub has_pkexec: bool,
    pub alsa_cards: Vec<String>,
}

fn cmd_exists(cmd: &str) -> bool {
    Command::new("sh")
        .args(["-c", &format!("command -v {cmd} >/dev/null 2>&1")])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn parse_os_release() -> (String, String) {
    let Ok(text) = fs::read_to_string("/etc/os-release") else {
        return ("Linux".to_string(), "linux".to_string());
    };
    let mut pretty = String::new();
    let mut id = String::new();
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("PRETTY_NAME=") {
            pretty = v.trim().trim_matches('"').to_string();
        } else if let Some(v) = line.strip_prefix("ID=") {
            id = v.trim().trim_matches('"').to_string();
        }
    }
    if pretty.is_empty() {
        pretty = "Linux".to_string();
    }
    if id.is_empty() {
        id = "linux".to_string();
    }
    (pretty, id)
}

pub fn detect_linux_environment() -> LinuxAudioEnvironment {
    let (distro_name, distro_id) = parse_os_release();
    let kernel_version = fs::read_to_string("/proc/sys/kernel/osrelease")
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "unknown".to_string());

    let desktop_env = std::env::var("XDG_CURRENT_DESKTOP")
        .or_else(|_| std::env::var("DESKTOP_SESSION"))
        .unwrap_or_else(|_| "Unknown".to_string());
    let session_type = std::env::var("XDG_SESSION_TYPE").unwrap_or_else(|_| "unknown".to_string());

    let mut audio_server = "Unavailable".to_string();
    let mut has_pipewire = false;
    let mut has_pulseaudio_compat = false;

    if let Ok(out) = Command::new("pactl").arg("info").output() {
        if out.status.success() {
            has_pulseaudio_compat = true;
            let txt = String::from_utf8_lossy(&out.stdout);
            for line in txt.lines() {
                if let Some(v) = line.strip_prefix("Server Name:") {
                    audio_server = v.trim().to_string();
                    if audio_server.to_lowercase().contains("pipewire") {
                        has_pipewire = true;
                    }
                    break;
                }
            }
        }
    }

    let has_wireplumber = cmd_exists("wpctl");
    let has_amixer = cmd_exists("amixer");
    let has_pkexec = cmd_exists("pkexec");
    let has_alsa = std::path::Path::new("/proc/asound/cards").exists();

    let mut alsa_cards = Vec::new();
    if let Ok(cards_txt) = fs::read_to_string("/proc/asound/cards") {
        for line in cards_txt.lines() {
            let trimmed = line.trim();
            if trimmed.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false)
                && trimmed.contains("]:")
            {
                alsa_cards.push(trimmed.to_string());
            }
        }
    }

    LinuxAudioEnvironment {
        distro_name,
        distro_id,
        kernel_version,
        desktop_env,
        session_type,
        audio_server,
        has_pipewire,
        has_wireplumber,
        has_pulseaudio_compat,
        has_alsa,
        has_amixer,
        has_pkexec,
        alsa_cards,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_linux_environment_without_panicking() {
        let env = detect_linux_environment();
        assert!(!env.distro_name.is_empty());
        assert!(!env.kernel_version.is_empty());
    }
}
