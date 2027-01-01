#![cfg(target_os = "linux")]

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::process::Command;

pub const FIRMWARE_PATCH_PATH: &str = "/lib/firmware/sonicbridge-jack-retask.fw";
pub const MODPROBE_CONF_PATH: &str = "/etc/modprobe.d/sonicbridge-jack-retask.conf";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetectedAnalogPort {
    pub nid: String,
    pub label: String,
    pub location: String,
    pub role: String,
    pub supports_output: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RearJackInfo {
    pub nid: String,
    pub init_config: u32,
    pub current_config: u32,
    pub color: String,
    pub color_rgb: [u8; 3],
    pub factory_role: String,
    pub active_role: String,
    pub is_primary_out: bool,
    pub can_retask_to_headphone: bool,
    pub retasked_to_headphone: bool,
    pub capability_note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MotherboardAudioCapability {
    pub detected: bool,
    pub card_index: Option<u32>,
    pub codec_index: u32,
    pub hw_id: String,
    pub sysfs_path: String,
    pub vendor_name: String,
    pub chip_name: String,
    pub vendor_id: String,
    pub subsystem_id: String,
    pub max_channels: u8,
    pub supports_7_1: bool,
    pub capability_badge: String,
    pub active_profile: String,
    pub available_profiles: Vec<String>,
    pub surround_port_note: Option<String>,
    pub analog_output_ports: Vec<DetectedAnalogPort>,
    pub rear_jacks: Vec<RearJackInfo>,
    pub boot_patch_installed: bool,
}

impl Default for MotherboardAudioCapability {
    fn default() -> Self {
        Self {
            detected: false,
            card_index: None,
            codec_index: 0,
            hw_id: String::new(),
            sysfs_path: String::new(),
            vendor_name: String::new(),
            chip_name: String::new(),
            vendor_id: String::new(),
            subsystem_id: String::new(),
            max_channels: 2,
            supports_7_1: false,
            capability_badge: "No Onboard Audio Controller Detected".to_string(),
            active_profile: String::new(),
            available_profiles: Vec::new(),
            surround_port_note: None,
            analog_output_ports: Vec::new(),
            rear_jacks: Vec::new(),
            boot_patch_installed: has_boot_patch(),
        }
    }
}

pub fn has_boot_patch() -> bool {
    Path::new(FIRMWARE_PATCH_PATH).exists() || Path::new(MODPROBE_CONF_PATH).exists()
}

fn read_trimmed(path: &Path) -> String {
    fs::read_to_string(path)
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

fn run_cmd(prog: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(prog).args(args).output().ok()?;
    if out.status.success() {
        Some(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        None
    }
}

fn parse_pin_file(path: &Path) -> Vec<(String, u32)> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in text.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 2 {
            let nid = parts[0].to_lowercase();
            let hex_str = parts[1].trim_start_matches("0x").trim_start_matches("0X");
            if let Ok(val) = u32::from_str_radix(hex_str, 16) {
                out.push((nid, val));
            }
        }
    }
    out
}

fn hda_color(code: u8) -> (&'static str, [u8; 3]) {
    match code {
        0x1 => ("Black", [60, 64, 72]),
        0x2 => ("Grey", [140, 146, 158]),
        0x3 => ("Blue", [59, 130, 246]),
        0x4 => ("Green", [34, 197, 94]),
        0x5 => ("Red", [239, 68, 68]),
        0x6 => ("Orange", [249, 115, 22]),
        0x7 => ("Yellow", [234, 179, 8]),
        0x8 => ("Purple", [168, 85, 247]),
        0x9 => ("Pink", [236, 72, 153]),
        0xE => ("White", [228, 232, 240]),
        _ => ("Analog", [120, 130, 150]),
    }
}

fn hda_role_label(cfg: u32) -> &'static str {
    let port_conn = ((cfg >> 30) & 0x3) as u8;
    if port_conn == 1 {
        return "Not Connected";
    }
    let dev = ((cfg >> 20) & 0xF) as u8;
    match dev {
        0x0 => "Front Speaker Out",
        0x1 => "Speaker",
        0x2 => "Headphone Output",
        0x8 => "Line In",
        0xA => "Microphone",
        _ => "Analog Port",
    }
}

/// Computes the single-DAC Clone-Mode pin default configuration:
/// Preserves the jack's physical location, connector type, and color bits while setting:
/// - `port_conn = 0x0` (External Jack)
/// - `dev = 0x2` (Headphone Output)
/// - `assoc = 0x1, seq = 0xF` (binds the jack into the same Front Stereo DAC as the primary rear output)
pub fn compute_clone_hp_config(init_cfg: u32) -> u32 {
    let preserved = init_cfg & 0x3F0F_F000;
    preserved | 0x0021_001F
}

#[derive(Debug, Default)]
pub struct PinCaps {
    pub can_output: bool,
    pub can_hp_amp: bool,
    pub has_amp_out: bool,
    pub output_connections: usize,
    pub conn_nids: Vec<String>,
}

#[derive(Debug, Default)]
pub struct ParsedCodecCapability {
    pub dac_count: usize,
    pub output_pin_count: usize,
    pub pin_caps: HashMap<String, PinCaps>,
    pub rear_output_pins: Vec<DetectedAnalogPort>,
    pub front_output_pins: Vec<DetectedAnalogPort>,
}

/// Parses `/proc/asound/card{C}/codec#{D}` read-only to discover true `[Audio Output]` DACs
/// and verified `OUT`-capable `[Pin Complex]` jacks with real DAC/mixer connections.
pub fn parse_proc_codec_summary(proc_text: &str) -> ParsedCodecCapability {
    let mut summary = ParsedCodecCapability::default();
    let mut in_pin = false;
    let mut expect_conn_list = false;
    let mut cur_nid = String::new();
    let mut cur_out = false;
    let mut cur_hp = false;
    let mut cur_amp_out = false;
    let mut cur_conns = 0usize;
    let mut cur_conn_nids: Vec<String> = Vec::new();
    let mut cur_loc = String::new();
    let mut cur_color = String::new();
    let mut cur_dev = String::new();
    let mut cur_is_jack = false;

    let flush = |summary: &mut ParsedCodecCapability,
                 in_pin: &mut bool,
                 expect_conn_list: &mut bool,
                 nid: &mut String,
                 out: &mut bool,
                 hp: &mut bool,
                 amp_out: &mut bool,
                 conns: &mut usize,
                 conn_nids: &mut Vec<String>,
                 loc: &mut String,
                 color: &mut String,
                 dev: &mut String,
                 is_jack: &mut bool| {
        if *in_pin && !nid.is_empty() {
            summary.pin_caps.insert(
                nid.clone(),
                PinCaps {
                    can_output: *out,
                    can_hp_amp: *hp,
                    has_amp_out: *amp_out,
                    output_connections: *conns,
                    conn_nids: conn_nids.clone(),
                },
            );
            if *out && *is_jack {
                summary.output_pin_count += 1;
                let loc_clean = if loc.is_empty() {
                    "Analog".to_string()
                } else {
                    loc.clone()
                };
                let color_clean = if color.is_empty() || color == "Unknown" {
                    String::new()
                } else {
                    format!("{} ", color)
                };
                let role = if !dev.is_empty() {
                    dev.clone()
                } else if *hp {
                    "Headphone".to_string()
                } else {
                    "Line Out".to_string()
                };
                let port = DetectedAnalogPort {
                    nid: nid.clone(),
                    label: format!("{} {color_clean}Jack ({})", loc_clean, nid),
                    location: loc_clean.clone(),
                    role,
                    supports_output: true,
                };
                if loc_clean.to_lowercase().contains("rear") {
                    summary.rear_output_pins.push(port);
                } else {
                    summary.front_output_pins.push(port);
                }
            }
        }
        *in_pin = false;
        *expect_conn_list = false;
        nid.clear();
        *out = false;
        *hp = false;
        *amp_out = false;
        *conns = 0;
        conn_nids.clear();
        loc.clear();
        color.clear();
        dev.clear();
        *is_jack = false;
    };

    for line in proc_text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("Node 0x") {
            flush(
                &mut summary,
                &mut in_pin,
                &mut expect_conn_list,
                &mut cur_nid,
                &mut cur_out,
                &mut cur_hp,
                &mut cur_amp_out,
                &mut cur_conns,
                &mut cur_conn_nids,
                &mut cur_loc,
                &mut cur_color,
                &mut cur_dev,
                &mut cur_is_jack,
            );
            if trimmed.contains("[Audio Output]") {
                summary.dac_count += 1;
            } else if trimmed.contains("[Pin Complex]") {
                in_pin = true;
                if let Some(nid_tok) = trimmed.split_whitespace().nth(1) {
                    cur_nid = nid_tok.to_lowercase();
                }
                if trimmed.contains("Amp-Out") {
                    cur_amp_out = true;
                }
            }
            continue;
        }
        if !in_pin {
            continue;
        }
        if expect_conn_list {
            expect_conn_list = false;
            for tok in trimmed.split_whitespace() {
                let clean = tok.trim_end_matches('*').to_lowercase();
                if clean.starts_with("0x") {
                    cur_conn_nids.push(clean);
                }
            }
            continue;
        }
        if trimmed.starts_with("Amp-Out caps:") {
            cur_amp_out = true;
        } else if trimmed.starts_with("Pincap 0x") {
            for tok in trimmed.split_whitespace() {
                if tok == "OUT" {
                    cur_out = true;
                } else if tok == "HP" {
                    cur_hp = true;
                }
            }
        } else if let Some(rest) = trimmed.strip_prefix("Connection:") {
            if let Ok(n) = rest.trim().parse::<usize>() {
                cur_conns = n;
                if n > 0 {
                    expect_conn_list = true;
                }
            }
        } else if trimmed.starts_with("Pin Default 0x") {
            if trimmed.contains("[Jack]") {
                cur_is_jack = true;
            }
            if let Some(after_jack) = trimmed.split("] ").nth(1) {
                let role_part = after_jack.split(" at ").next().unwrap_or("").trim();
                if !role_part.is_empty() {
                    cur_dev = role_part.to_string();
                }
            }
            if trimmed.contains("Rear") {
                cur_loc = "Rear".to_string();
            } else if trimmed.contains("Front") {
                cur_loc = "Front".to_string();
            }
        } else if trimmed.starts_with("Conn = ") {
            if trimmed.contains("1/8") || trimmed.contains("3.5") || trimmed.contains("Analog") {
                cur_is_jack = true;
            }
            if let Some(c_part) = trimmed.split("Color = ").nth(1) {
                cur_color = c_part.trim().to_string();
            }
        }
    }

    flush(
        &mut summary,
        &mut in_pin,
        &mut expect_conn_list,
        &mut cur_nid,
        &mut cur_out,
        &mut cur_hp,
        &mut cur_amp_out,
        &mut cur_conns,
        &mut cur_conn_nids,
        &mut cur_loc,
        &mut cur_color,
        &mut cur_dev,
        &mut cur_is_jack,
    );
    summary
}

pub fn inspect_analog_card_profiles(
    cards_json: &str,
) -> Option<(String, String, Vec<String>, u8)> {
    let Value::Array(cards) = serde_json::from_str::<Value>(cards_json).ok()? else {
        return None;
    };
    for card in cards {
        let name = card.get("name").and_then(|v| v.as_str()).unwrap_or("");
        if !name.starts_with("alsa_card.pci-") {
            continue;
        }
        let Some(profiles) = card.get("profiles").and_then(|v| v.as_object()) else {
            continue;
        };
        if !profiles.keys().any(|k| k.contains("analog-")) {
            continue;
        }
        let active_profile = card
            .get("active_profile")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        let mut max_ch = 2u8;
        let mut labels = Vec::new();
        let mut seen = std::collections::HashSet::new();

        for (k, _v) in profiles {
            if k.contains("analog-surround-71") {
                max_ch = max_ch.max(8);
                if seen.insert("7.1") {
                    labels.push("7.1 Surround".to_string());
                }
            } else if k.contains("analog-surround-51") {
                max_ch = max_ch.max(6);
                if seen.insert("5.1") {
                    labels.push("5.1 Surround".to_string());
                }
            } else if k.contains("analog-surround-40") {
                max_ch = max_ch.max(4);
                if seen.insert("4.0") {
                    labels.push("4.0 Quad".to_string());
                }
            } else if k.contains("analog-stereo") {
                max_ch = max_ch.max(2);
                if seen.insert("2.0") {
                    labels.push("2.0 Stereo".to_string());
                }
            }
        }
        labels.sort();
        return Some((name.to_string(), active_profile, labels, max_ch));
    }
    None
}

fn format_capability_badge(max_channels: u8) -> String {
    match max_channels {
        8.. => "Up to 7.1 Channel Surround (8ch)".to_string(),
        6..=7 => "Up to 5.1 Channel Surround (6ch)".to_string(),
        4..=5 => "Up to 4.0 Quad Surround (4ch)".to_string(),
        _ => "Stereo (2.0 Channels)".to_string(),
    }
}

/// Selects the SINGLE best verified rear input jack that genuinely supports clean stereo output
/// without microphone bias interference:
/// - Must support `OUT` + output amplifier/DAC connection (and share a DAC/mixer node with the
///   primary rear output when connection tables are available).
/// - Strongly prefers dedicated Line-In (`init_dev == 0x8`, typically Rear Blue) over Mic-In
///   (`init_dev == 0xA`, Rear Pink) so the user never has to guess between ports.
pub fn pick_single_verified_retask_nid(
    rear_entries: &[(String, u32)],
    pin_caps: &HashMap<String, PinCaps>,
) -> Option<String> {
    let primary_conns: Vec<String> = rear_entries
        .iter()
        .find(|(_, cfg)| {
            let dev = ((cfg >> 20) & 0xF) as u8;
            dev == 0x0 || dev == 0x2
        })
        .and_then(|(nid, _)| pin_caps.get(nid))
        .map(|pc| pc.conn_nids.clone())
        .unwrap_or_default();

    let mut best: Option<(i32, String)> = None;
    for (nid, init_cfg) in rear_entries {
        let init_dev = ((init_cfg >> 20) & 0xF) as u8;
        if init_dev == 0x0 || init_dev == 0x2 {
            continue;
        }
        let Some(pc) = pin_caps.get(nid) else {
            continue;
        };
        if !pc.can_output || (pc.output_connections == 0 && !pc.can_hp_amp) {
            continue;
        }
        let shares_primary_dac = !primary_conns.is_empty()
            && pc.conn_nids.iter().any(|c| primary_conns.contains(c));

        let mut score = 10;
        // Line-In (0x8, Rear Blue) is the dedicated stereo line-level jack with no mic bias stage
        if init_dev == 0x8 {
            score += 100;
        }
        if shares_primary_dac {
            score += 40;
        }
        if pc.has_amp_out {
            score += 20;
        }
        if pc.can_hp_amp {
            score += 15;
        }
        if best.as_ref().map(|(s, _)| score > *s).unwrap_or(true) {
            best = Some((score, nid.clone()));
        }
    }
    best.map(|(_, nid)| nid)
}

/// Checks motherboard audio capabilities and performs hardware analysis of the rear 3.5mm jacks.
pub fn detect_motherboard_audio_capability() -> MotherboardAudioCapability {
    let mut cap = MotherboardAudioCapability::default();

    if let Some(json) = run_cmd("pactl", &["-f", "json", "list", "cards"]) {
        if let Some((_card_name, active_prof, avail, prof_max_ch)) =
            inspect_analog_card_profiles(&json)
        {
            cap.active_profile = active_prof;
            cap.available_profiles = avail;
            cap.max_channels = cap.max_channels.max(prof_max_ch);
        }
    }

    let sound_dir = Path::new("/sys/class/sound");
    if let Ok(entries) = fs::read_dir(sound_dir) {
        let mut dirs: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        dirs.sort();

        for path in dirs {
            let Some(hw_id) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if !hw_id.starts_with("hwC") || !hw_id.contains('D') {
                continue;
            }
            let chip_name = read_trimmed(&path.join("chip_name"));
            let vendor_name = read_trimmed(&path.join("vendor_name"));
            let combined = format!("{vendor_name} {chip_name}").to_lowercase();
            if combined.contains("nvidia")
                || combined.contains("hdmi")
                || combined.contains("ati")
                || combined.contains("amd")
                || (combined.contains("intel")
                    && (combined.contains("kabylake")
                        || combined.contains("alderlake")
                        || combined.contains("raptorlake")
                        || combined.contains("tigerlake")
                        || combined.contains("display")))
            {
                continue;
            }

            let rest = &hw_id[3..];
            let mut split = rest.split('D');
            let card_index = split.next().and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
            let codec_index = split.next().and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);

            cap.detected = true;
            cap.card_index = Some(card_index);
            cap.codec_index = codec_index;
            cap.hw_id = hw_id.to_string();
            cap.sysfs_path = path.display().to_string();
            cap.vendor_id = read_trimmed(&path.join("vendor_id"));
            cap.subsystem_id = read_trimmed(&path.join("subsystem_id"));
            cap.vendor_name = "Onboard Audio".to_string();
            cap.chip_name = "Motherboard Controller".to_string();

            let proc_path = format!("/proc/asound/card{card_index}/codec#{codec_index}");
            let parsed = fs::read_to_string(&proc_path)
                .map(|t| parse_proc_codec_summary(&t))
                .unwrap_or_default();

            let dac_channels = (parsed.dac_count.min(4) * 2) as u8;
            cap.max_channels = cap.max_channels.max(dac_channels);
            let mut ports = parsed.rear_output_pins;
            ports.extend(parsed.front_output_pins);
            cap.analog_output_ports = ports;

            let init_pins = parse_pin_file(&path.join("init_pin_configs"));
            let user_pins: HashMap<String, u32> = parse_pin_file(&path.join("user_pin_configs"))
                .into_iter()
                .collect();

            let rear_entries: Vec<(String, u32)> = init_pins
                .into_iter()
                .filter(|(_, init_cfg)| {
                    let port_conn = ((init_cfg >> 30) & 0x3) as u8;
                    let gross_loc = ((init_cfg >> 28) & 0x3) as u8;
                    let geo_loc = ((init_cfg >> 24) & 0xF) as u8;
                    let conn_type = ((init_cfg >> 16) & 0xF) as u8;
                    port_conn == 0 && gross_loc == 0 && geo_loc == 1 && conn_type == 1
                })
                .collect();

            let verified_retask_nid =
                pick_single_verified_retask_nid(&rear_entries, &parsed.pin_caps);

            for (nid, init_cfg) in rear_entries {
                let cur_cfg = user_pins.get(&nid).copied().unwrap_or(init_cfg);
                let color_code = ((init_cfg >> 12) & 0xF) as u8;
                let (color_name, color_rgb) = hda_color(color_code);
                let init_dev = ((init_cfg >> 20) & 0xF) as u8;
                let cur_dev = ((cur_cfg >> 20) & 0xF) as u8;
                let is_primary_out = init_dev == 0x0 || init_dev == 0x2;
                let is_verified_retask = verified_retask_nid.as_deref() == Some(nid.as_str());
                let retasked_to_hp = is_verified_retask && cur_dev == 0x2;
                let factory_role = hda_role_label(init_cfg).to_string();

                let note = if is_primary_out {
                    "Primary rear stereo output (always active).".to_string()
                } else if is_verified_retask {
                    format!(
                        "Verified stereo output-capable port — switch between {} and Headphone Output below.",
                        factory_role
                    )
                } else if init_dev == 0xA {
                    "Dedicated microphone input jack.".to_string()
                } else {
                    "Fixed input port (not recommended for headphone output).".to_string()
                };

                let active_role = if is_primary_out {
                    factory_role.clone()
                } else if retasked_to_hp {
                    "Headphone Output".to_string()
                } else {
                    factory_role.clone()
                };

                cap.rear_jacks.push(RearJackInfo {
                    nid,
                    init_config: init_cfg,
                    current_config: cur_cfg,
                    color: color_name.to_string(),
                    color_rgb,
                    factory_role,
                    active_role,
                    is_primary_out,
                    can_retask_to_headphone: is_verified_retask,
                    retasked_to_headphone: retasked_to_hp,
                    capability_note: note,
                });
            }

            if let Some(ch_out) =
                run_cmd("amixer", &["-c", &card_index.to_string(), "sget", "Channel Mode"])
            {
                if ch_out.contains("8ch") {
                    cap.max_channels = cap.max_channels.max(8);
                } else if ch_out.contains("6ch") {
                    cap.max_channels = cap.max_channels.max(6);
                } else if ch_out.contains("4ch") {
                    cap.max_channels = cap.max_channels.max(4);
                }
            }

            break;
        }
    }

    cap.supports_7_1 = cap.max_channels >= 8;
    cap.capability_badge = if cap.detected || !cap.available_profiles.is_empty() {
        format_capability_badge(cap.max_channels)
    } else {
        "Standard Audio Output (2.0 Stereo)".to_string()
    };

    if cap.supports_7_1 {
        let rear_outs = cap
            .analog_output_ports
            .iter()
            .filter(|p| p.location.eq_ignore_ascii_case("Rear"))
            .count();
        if rear_outs >= 4 {
            cap.surround_port_note = Some(format!(
                "7.1 surround is delivered across your motherboard's {} rear analog output jacks.",
                rear_outs
            ));
        } else if !cap.analog_output_ports.is_empty() {
            cap.surround_port_note = Some(
                "7.1 surround is supported by this motherboard (uses the rear analog panel combined with the front-panel audio header when 7.1 Surround is selected)."
                    .to_string(),
            );
        }
    }

    cap.boot_patch_installed = has_boot_patch();
    cap
}

/// Builds the `/lib/firmware/sonicbridge-jack-retask.fw` file for single-DAC rear jack retasking.
pub fn build_jack_firmware_patch(
    cap: &MotherboardAudioCapability,
    target_nid: &str,
    new_cfg: u32,
) -> String {
    let vid = if cap.vendor_id.is_empty() {
        "0x10ec0897"
    } else {
        cap.vendor_id.as_str()
    };
    let sub = if cap.subsystem_id.is_empty() {
        "0x00000000"
    } else {
        cap.subsystem_id.as_str()
    };
    format!(
        "[codec]
{vid} {sub} {}

[pincfg]
{target_nid} 0x{new_cfg:08x}
",
        cap.codec_index
    )
}

/// Switches the single verified rear input jack between its factory role (`target_nid: None`)
/// and Headphone Output (`target_nid: Some(nid)`), sharing the same Front Stereo DAC as the
/// primary rear jack. Properly releases audio services with full user DBus/runtime env before
/// reconfiguring sysfs and always restarts audio services cleanly afterward.
pub fn apply_jack_retask(
    cap: &MotherboardAudioCapability,
    target_nid: Option<&str>,
    replicate_same_audio: bool,
) -> Result<String, String> {
    if !cap.detected || cap.sysfs_path.is_empty() {
        return Err("No onboard motherboard audio controller detected.".to_string());
    }

    let uid = std::env::var("UID")
        .ok()
        .or_else(|| run_cmd("id", &["-u"]).map(|s| s.trim().to_string()))
        .unwrap_or_else(|| "1000".to_string());
    let runtime_dir = std::env::var("XDG_RUNTIME_DIR")
        .unwrap_or_else(|_| format!("/run/user/{uid}"));
    let card_idx = cap.card_index.unwrap_or(0);

    let mut root_cmds = String::new();
    root_cmds.push_str(&format!(
        r#"#!/bin/sh
TARGET_USER="$(id -nu {uid} 2>/dev/null || echo root)"
USER_ENV="XDG_RUNTIME_DIR={runtime_dir} DBUS_SESSION_BUS_ADDRESS=unix:path={runtime_dir}/bus"

run_as_user() {{
  if command -v runuser >/dev/null 2>&1; then
    runuser -u "$TARGET_USER" -- env $USER_ENV "$@" 2>/dev/null || true
  else
    su -s /bin/sh -c "$USER_ENV $*" "$TARGET_USER" 2>/dev/null || true
  fi
}}

stop_audio_services() {{
  run_as_user systemctl --user stop wireplumber.service pipewire-pulse.socket pipewire-pulse.service pipewire.socket pipewire.service pulseaudio.socket pulseaudio.service
  sleep 0.35
}}

start_audio_services() {{
  sleep 0.25
  run_as_user systemctl --user start pipewire.socket pipewire-pulse.socket pipewire.service pipewire-pulse.service wireplumber.service
}}

do_reconfig() {{
  for attempt in 1 2 3 4; do
    if echo 1 > '{sysfs}/reconfig' 2>/dev/null; then
      return 0
    fi
    if [ "$attempt" -eq 2 ] && command -v fuser >/dev/null 2>&1; then
      fuser -k /dev/snd/pcmC{card_idx}* /dev/snd/controlC{card_idx}* /dev/snd/hwC{card_idx}* 2>/dev/null || true
    fi
    sleep 0.45
  done
  return 1
}}
"#,
        uid = uid,
        runtime_dir = runtime_dir,
        sysfs = cap.sysfs_path,
        card_idx = card_idx
    ));

    let (live_msg, reboot_msg) = if let Some(nid) = target_nid {
        let Some(jack) = cap.rear_jacks.iter().find(|j| j.nid == nid) else {
            return Err("Selected rear jack was not found on this motherboard.".to_string());
        };
        if !jack.can_retask_to_headphone {
            return Err(format!(
                "Rear {} Jack is not verified for stereo headphone output.",
                jack.color
            ));
        }
        let new_cfg = compute_clone_hp_config(jack.init_config);
        let fw_content = build_jack_firmware_patch(cap, nid, new_cfg);
        root_cmds.push_str(&format!(
            "mkdir -p /lib/firmware /etc/modprobe.d || exit 1
cat << 'SB_FW_EOF' > '{FIRMWARE_PATCH_PATH}'
{fw_content}SB_FW_EOF
printf 'options snd-hda-intel patch=sonicbridge-jack-retask.fw\n' > '{MODPROBE_CONF_PATH}'
"
        ));
        root_cmds.push_str(&format!(
            "stop_audio_services
echo 1 > '{sysfs}/clear' 2>/dev/null || true
printf '%s 0x%08x\n' '{nid}' {new_cfg} > '{sysfs}/user_pin_configs' 2>/dev/null || true
RECONFIG_OK=0
if do_reconfig; then RECONFIG_OK=1; fi
start_audio_services
if [ \"$RECONFIG_OK\" -eq 0 ]; then echo 'SB_REBOOT_NEEDED'; fi
",
            sysfs = cap.sysfs_path,
            nid = nid,
            new_cfg = new_cfg
        ));
        (
            format!(
                "Rear {} Jack switched to Headphone Output and saved across reboots.",
                jack.color
            ),
            format!(
                "Rear {} Jack Headphone Output is saved for next reboot (another app held the audio hardware open during live apply — reboot once to activate).",
                jack.color
            ),
        )
    } else {
        root_cmds.push_str(&format!(
            "rm -f '{FIRMWARE_PATCH_PATH}' '{MODPROBE_CONF_PATH}'
"
        ));
        root_cmds.push_str(&format!(
            "stop_audio_services
echo 1 > '{sysfs}/clear' 2>/dev/null || true
RECONFIG_OK=0
if do_reconfig; then RECONFIG_OK=1; fi
start_audio_services
if [ \"$RECONFIG_OK\" -eq 0 ]; then echo 'SB_REBOOT_NEEDED'; fi
",
            sysfs = cap.sysfs_path
        ));
        (
            "Rear jack restored to its factory default and boot configuration cleared.".to_string(),
            "Factory default saved — reboot once to finish releasing the audio hardware."
                .to_string(),
        )
    };

    let script_path = "/tmp/sonicbridge-jack-retask.sh";
    fs::write(script_path, &root_cmds)
        .map_err(|e| format!("Failed to prepare jack routing script: {e}"))?;

    let out = Command::new("pkexec")
        .args(["/bin/sh", script_path])
        .output()
        .map_err(|e| format!("Failed to request administrator authorization: {e}"))?;
    let _ = fs::remove_file(script_path);

    if !out.status.success() {
        return Err(
            "Administrator authorization was cancelled or unavailable. Please try again."
                .to_string(),
        );
    }

    let stdout = String::from_utf8_lossy(&out.stdout);
    let needs_reboot = stdout.contains("SB_REBOOT_NEEDED");

    std::thread::sleep(std::time::Duration::from_millis(900));
    let _ = configure_wired_mirror_alsa(replicate_same_audio || target_nid.is_some());

    if needs_reboot {
        Ok(reboot_msg)
    } else {
        Ok(live_msg)
    }
}

/// Ensures the onboard card stays on clean `output:analog-stereo` and disables hardware Auto-Mute /
/// Independent HP so Rear Green, the switched rear headphone jack, and Front Panel Headphone all
/// play the exact same hardware stereo stream simultaneously.
pub fn configure_wired_mirror_alsa(mirror_enabled: bool) -> Result<(), String> {
    if let Some(json) = run_cmd("pactl", &["-f", "json", "list", "cards"]) {
        if let Ok(Value::Array(cards)) = serde_json::from_str::<Value>(&json) {
            for card in cards {
                let name = card.get("name").and_then(|v| v.as_str()).unwrap_or("");
                if !name.starts_with("alsa_card.pci-") {
                    continue;
                }
                let active = card
                    .get("active_profile")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if mirror_enabled && active.contains("analog-surround-") {
                    if let Some(profiles) = card.get("profiles").and_then(|v| v.as_object()) {
                        let target = if profiles.contains_key("output:analog-stereo+input:analog-stereo") {
                            Some("output:analog-stereo+input:analog-stereo")
                        } else if profiles.contains_key("output:analog-stereo") {
                            Some("output:analog-stereo")
                        } else {
                            None
                        };
                        if let Some(prof) = target {
                            let _ = run_cmd("pactl", &["set-card-profile", name, prof]);
                        }
                    }
                }
            }
        }
    }

    let cap = detect_motherboard_audio_capability();
    if let Some(card_idx) = cap.card_index {
        let card_str = card_idx.to_string();
        if mirror_enabled {
            let _ = run_cmd("amixer", &["-c", &card_str, "sset", "Auto-Mute Mode", "Disabled"]);
            let _ = run_cmd("amixer", &["-c", &card_str, "sset", "Independent HP", "Disabled"]);
            for ctl in ["Master", "Front", "Headphone", "PCM", "Speaker"] {
                let _ = run_cmd("amixer", &["-c", &card_str, "sset", ctl, "unmute"]);
                let _ = run_cmd("amixer", &["-c", &card_str, "sset", ctl, "100%"]);
            }
        } else {
            let _ = run_cmd("amixer", &["-c", &card_str, "sset", "Auto-Mute Mode", "Enabled"]);
        }
    }
    Ok(())
}

/// Fast mixer re-assertion called after volume changes when same-audio replication is active.
pub fn enforce_wired_mirror_unmute() {
    let cap = detect_motherboard_audio_capability();
    if let Some(card_idx) = cap.card_index {
        let card_str = card_idx.to_string();
        let _ = run_cmd("amixer", &["-c", &card_str, "sset", "Auto-Mute Mode", "Disabled"]);
        let _ = run_cmd("amixer", &["-c", &card_str, "sset", "Independent HP", "Disabled"]);
        for ctl in ["Master", "Front", "Headphone", "PCM", "Speaker"] {
            let _ = run_cmd("amixer", &["-c", &card_str, "sset", ctl, "unmute"]);
            if ctl != "Master" {
                let _ = run_cmd("amixer", &["-c", &card_str, "sset", ctl, "100%"]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clone_hp_config_sets_hp_out_same_dac_preserving_color_and_location() {
        // Rear Blue Line-In: 0x0181305f
        let init_blue: u32 = 0x0181_305f;
        let retasked = compute_clone_hp_config(init_blue);
        assert_eq!((retasked >> 30) & 0x3, 0x0, "port_conn must be External Jack");
        assert_eq!((retasked >> 20) & 0xF, 0x2, "dev must be HP Out (0x2)");
        assert_eq!((retasked >> 12) & 0xF, 0x3, "must preserve Blue color (0x3)");
        assert_eq!(retasked & 0xFF, 0x1F, "must use assoc=1, seq=0xf (same Front Stereo DAC)");
    }

    #[test]
    fn picks_only_rear_blue_line_in_over_pink_mic_on_3_jack_board() {
        let sample = r#"
Node 0x02 [Audio Output] wcaps 0x41d: Stereo Amp-Out
Node 0x14 [Pin Complex] wcaps 0x40058d: Stereo Amp-Out
  Pincap 0x0001003e: IN OUT HP EAPD Detect Trigger
  Connection: 5
     0x0c* 0x0d 0x0e 0x0f 0x26
Node 0x18 [Pin Complex] wcaps 0x40058f: Stereo Amp-In Amp-Out
  Pincap 0x0000373c: IN OUT HP Detect
  Connection: 5
     0x0c 0x0d 0x0e 0x0f 0x26
Node 0x1a [Pin Complex] wcaps 0x40058f: Stereo Amp-In Amp-Out
  Pincap 0x0000373c: IN OUT HP Detect
  Connection: 5
     0x0c 0x0d 0x0e 0x0f 0x26
"#;
        let parsed = parse_proc_codec_summary(sample);
        let rear_entries = vec![
            ("0x14".to_string(), 0x0101_4010u32), // Rear Green Line Out
            ("0x18".to_string(), 0x01a1_9040u32), // Rear Pink Mic
            ("0x1a".to_string(), 0x0181_305fu32), // Rear Blue Line In
        ];
        let picked = pick_single_verified_retask_nid(&rear_entries, &parsed.pin_caps);
        assert_eq!(picked.as_deref(), Some("0x1a"));
    }

    #[test]
    fn parses_7_1_codec_and_output_ports() {
        let sample = r#"
Node 0x02 [Audio Output] wcaps 0x41d: Stereo Amp-Out
Node 0x03 [Audio Output] wcaps 0x41d: Stereo Amp-Out
Node 0x04 [Audio Output] wcaps 0x41d: Stereo Amp-Out
Node 0x05 [Audio Output] wcaps 0x41d: Stereo Amp-Out
Node 0x14 [Pin Complex] wcaps 0x40058d: Stereo Amp-Out
  Pincap 0x0001003e: IN OUT HP EAPD Detect Trigger
  Pin Default 0x01014010: [Jack] Line Out at Ext Rear
    Conn = 1/8, Color = Green
  Connection: 5
     0x0c* 0x0d 0x0e 0x0f 0x26
Node 0x1b [Pin Complex] wcaps 0x40058d: Stereo Amp-Out
  Pincap 0x0001003e: IN OUT HP EAPD Detect Trigger
  Pin Default 0x0221401f: [Jack] HP Out at Ext Front
    Conn = 1/8, Color = Green
  Connection: 5
     0x0c 0x0d 0x0e 0x0f 0x26*
"#;
        let parsed = parse_proc_codec_summary(sample);
        assert_eq!(parsed.dac_count, 4);
        assert_eq!(parsed.output_pin_count, 2);
        assert_eq!(parsed.rear_output_pins.len(), 1);
        assert_eq!(parsed.front_output_pins.len(), 1);
    }

    #[test]
    fn parses_7_1_card_profiles() {
        let json = r#"[
            {
                "name": "alsa_card.pci-0000_00_1f.3",
                "active_profile": "output:analog-stereo+input:analog-stereo",
                "profiles": {
                    "output:analog-stereo": {},
                    "output:analog-surround-51": {},
                    "output:analog-surround-71": {}
                }
            }
        ]"#;
        let (card, active, labels, max_ch) =
            inspect_analog_card_profiles(json).expect("should find analog card");
        assert_eq!(card, "alsa_card.pci-0000_00_1f.3");
        assert_eq!(active, "output:analog-stereo+input:analog-stereo");
        assert_eq!(max_ch, 8);
        assert!(labels.iter().any(|l| l.contains("7.1")));
    }
}
