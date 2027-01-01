#![cfg(target_os = "macos")]

use crate::types::{classify_device_kind, AudioDeviceInfo, DeviceKind, VirtualMicStatus};
use audio_dsp::{LevelMeter, OutputDspSettings, SyncTelemetry};
use parking_lot::Mutex;
use std::ffi::{c_char, c_void, CStr, CString};
use std::ptr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::OnceLock;

type OSStatus = i32;
type AudioObjectID = u32;
type AudioDeviceID = u32;

pub const SONICBRIDGE_AGGREGATE_UID: &str = "com.sonicbridge.multioutput.aggregate";
const SONICBRIDGE_AGGREGATE_NAME: &str = "Sonic Bridge Multi-Output";

const K_AUDIO_OBJECT_SYSTEM_OBJECT: AudioObjectID = 1;
const K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL: u32 = u32::from_be_bytes(*b"glob");
const K_AUDIO_OBJECT_PROPERTY_SCOPE_INPUT: u32 = u32::from_be_bytes(*b"inpt");
const K_AUDIO_OBJECT_PROPERTY_SCOPE_OUTPUT: u32 = u32::from_be_bytes(*b"outp");
const K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN: u32 = 0;

const K_AUDIO_HARDWARE_PROPERTY_DEVICES: u32 = u32::from_be_bytes(*b"dev#");
const K_AUDIO_HARDWARE_PROPERTY_DEFAULT_OUTPUT_DEVICE: u32 = u32::from_be_bytes(*b"dOut");
const K_AUDIO_OBJECT_PROPERTY_NAME: u32 = u32::from_be_bytes(*b"lnam");
const K_AUDIO_DEVICE_PROPERTY_DEVICE_UID: u32 = u32::from_be_bytes(*b"uid ");
const K_AUDIO_DEVICE_PROPERTY_TRANSPORT_TYPE: u32 = u32::from_be_bytes(*b"tran");
const K_AUDIO_DEVICE_PROPERTY_STREAM_CONFIGURATION: u32 = u32::from_be_bytes(*b"slay");
const K_AUDIO_DEVICE_PROPERTY_NOMINAL_SAMPLE_RATE: u32 = u32::from_be_bytes(*b"nsrt");
const K_AUDIO_DEVICE_PROPERTY_VOLUME_SCALAR: u32 = u32::from_be_bytes(*b"volm");
const K_AUDIO_DEVICE_PROPERTY_MUTE: u32 = u32::from_be_bytes(*b"mute");

// CoreAudio transport type FourCCs
const K_TRANSPORT_BUILT_IN: u32 = u32::from_be_bytes(*b"bltn");
const K_TRANSPORT_USB: u32 = u32::from_be_bytes(*b"usb ");
const K_TRANSPORT_BLUETOOTH: u32 = u32::from_be_bytes(*b"blue");
const K_TRANSPORT_BLUETOOTH_LE: u32 = u32::from_be_bytes(*b"blle");
const K_TRANSPORT_HDMI: u32 = u32::from_be_bytes(*b"hdmi");
const K_TRANSPORT_DISPLAYPORT: u32 = u32::from_be_bytes(*b"dprt");
const K_TRANSPORT_VIRTUAL: u32 = u32::from_be_bytes(*b"virt");
const K_TRANSPORT_AGGREGATE: u32 = u32::from_be_bytes(*b"grup");

const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
const K_CF_NUMBER_SINT32_TYPE: isize = 3;

#[repr(C)]
struct AudioObjectPropertyAddress {
    m_selector: u32,
    m_scope: u32,
    m_element: u32,
}

#[repr(C)]
struct AudioBuffer {
    m_number_channels: u32,
    m_data_byte_size: u32,
    m_data: *mut c_void,
}

#[repr(C)]
struct AudioBufferList {
    m_number_buffers: u32,
    m_buffers: [AudioBuffer; 1],
}

#[repr(C)]
struct OpaqueCFCallbacks {
    _private: [u8; 0],
}

#[link(name = "CoreAudio", kind = "framework")]
extern "C" {
    fn AudioObjectGetPropertyDataSize(
        in_object_id: AudioObjectID,
        in_address: *const AudioObjectPropertyAddress,
        in_qualifier_data_size: u32,
        in_qualifier_data: *const c_void,
        out_data_size: *mut u32,
    ) -> OSStatus;

    fn AudioObjectGetPropertyData(
        in_object_id: AudioObjectID,
        in_address: *const AudioObjectPropertyAddress,
        in_qualifier_data_size: u32,
        in_qualifier_data: *const c_void,
        io_data_size: *mut u32,
        out_data: *mut c_void,
    ) -> OSStatus;

    fn AudioObjectSetPropertyData(
        in_object_id: AudioObjectID,
        in_address: *const AudioObjectPropertyAddress,
        in_qualifier_data_size: u32,
        in_qualifier_data: *const c_void,
        in_data_size: u32,
        in_data: *const c_void,
    ) -> OSStatus;

    fn AudioHardwareCreateAggregateDevice(
        in_description: *const c_void,
        out_device_id: *mut AudioObjectID,
    ) -> OSStatus;

    fn AudioHardwareDestroyAggregateDevice(in_device_id: AudioObjectID) -> OSStatus;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFBooleanTrue: *const c_void;
    static kCFBooleanFalse: *const c_void;
    static kCFTypeDictionaryKeyCallBacks: OpaqueCFCallbacks;
    static kCFTypeDictionaryValueCallBacks: OpaqueCFCallbacks;
    static kCFTypeArrayCallBacks: OpaqueCFCallbacks;

    fn CFStringCreateWithCString(
        alloc: *const c_void,
        c_str: *const c_char,
        encoding: u32,
    ) -> *const c_void;

    fn CFStringGetCString(
        the_string: *const c_void,
        buffer: *mut c_char,
        buffer_size: isize,
        encoding: u32,
    ) -> bool;

    fn CFNumberCreate(
        allocator: *const c_void,
        the_type: isize,
        value_ptr: *const c_void,
    ) -> *const c_void;

    fn CFDictionaryCreateMutable(
        allocator: *const c_void,
        capacity: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> *mut c_void;

    fn CFDictionarySetValue(the_dict: *mut c_void, key: *const c_void, value: *const c_void);

    fn CFArrayCreateMutable(
        allocator: *const c_void,
        capacity: isize,
        callbacks: *const c_void,
    ) -> *mut c_void;

    fn CFArrayAppendValue(the_array: *mut c_void, value: *const c_void);

    fn CFRelease(cf: *const c_void);
}

#[derive(Debug, Clone)]
pub struct MacOsAudioStatus {
    pub macos_version: String,
    pub arch_label: String,
    pub multi_output_active: bool,
    pub active_subdevice_count: usize,
    pub master_clock_name: String,
    pub drift_compensation_enabled: bool,
    pub sample_rate: u32,
    pub detail: String,
}

#[derive(Default, Clone)]
struct RoutingSnapshot {
    multi_output_active: bool,
    active_subdevice_count: usize,
    master_clock_name: String,
    sample_rate: u32,
}

static ACTIVE_AGGREGATE_ID: AtomicU32 = AtomicU32::new(0);
static PREVIOUS_DEFAULT_OUTPUT_ID: AtomicU32 = AtomicU32::new(0);
static ROUTING_STATE: OnceLock<Mutex<RoutingSnapshot>> = OnceLock::new();

fn routing_state() -> &'static Mutex<RoutingSnapshot> {
    ROUTING_STATE.get_or_init(|| Mutex::new(RoutingSnapshot::default()))
}

unsafe fn cf_string(s: &str) -> *const c_void {
    let c = CString::new(s).unwrap_or_else(|_| CString::new("").unwrap());
    CFStringCreateWithCString(ptr::null(), c.as_ptr(), K_CF_STRING_ENCODING_UTF8)
}

unsafe fn cf_i32(val: i32) -> *const c_void {
    CFNumberCreate(
        ptr::null(),
        K_CF_NUMBER_SINT32_TYPE,
        &val as *const i32 as *const c_void,
    )
}

unsafe fn cf_dict_set_str(dict: *mut c_void, key: &str, val: &str) {
    let k = cf_string(key);
    let v = cf_string(val);
    if !k.is_null() && !v.is_null() {
        CFDictionarySetValue(dict, k, v);
    }
    if !k.is_null() {
        CFRelease(k);
    }
    if !v.is_null() {
        CFRelease(v);
    }
}

unsafe fn cf_dict_set_bool(dict: *mut c_void, key: &str, val: bool) {
    let k = cf_string(key);
    if !k.is_null() {
        CFDictionarySetValue(dict, k, if val { kCFBooleanTrue } else { kCFBooleanFalse });
        CFRelease(k);
    }
}

unsafe fn cf_dict_set_i32(dict: *mut c_void, key: &str, val: i32) {
    let k = cf_string(key);
    let v = cf_i32(val);
    if !k.is_null() && !v.is_null() {
        CFDictionarySetValue(dict, k, v);
    }
    if !k.is_null() {
        CFRelease(k);
    }
    if !v.is_null() {
        CFRelease(v);
    }
}

unsafe fn cf_dict_set_ref(dict: *mut c_void, key: &str, val: *const c_void) {
    let k = cf_string(key);
    if !k.is_null() && !val.is_null() {
        CFDictionarySetValue(dict, k, val);
    }
    if !k.is_null() {
        CFRelease(k);
    }
}

unsafe fn get_cf_string_prop(dev_id: AudioObjectID, selector: u32) -> Option<String> {
    let addr = AudioObjectPropertyAddress {
        m_selector: selector,
        m_scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
        m_element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
    };
    let mut cf_str: *const c_void = ptr::null();
    let mut size = std::mem::size_of::<*const c_void>() as u32;
    let status = AudioObjectGetPropertyData(
        dev_id,
        &addr,
        0,
        ptr::null(),
        &mut size,
        &mut cf_str as *mut _ as *mut c_void,
    );
    if status != 0 || cf_str.is_null() {
        return None;
    }
    let mut buf: [c_char; 512] = [0; 512];
    let ok = CFStringGetCString(
        cf_str,
        buf.as_mut_ptr(),
        buf.len() as isize,
        K_CF_STRING_ENCODING_UTF8,
    );
    CFRelease(cf_str);
    if !ok {
        return None;
    }
    Some(CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned())
}

unsafe fn get_transport_type(dev_id: AudioDeviceID) -> u32 {
    let addr = AudioObjectPropertyAddress {
        m_selector: K_AUDIO_DEVICE_PROPERTY_TRANSPORT_TYPE,
        m_scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
        m_element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
    };
    let mut transport: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    let _ = AudioObjectGetPropertyData(
        dev_id,
        &addr,
        0,
        ptr::null(),
        &mut size,
        &mut transport as *mut _ as *mut c_void,
    );
    transport
}

unsafe fn get_channel_count(dev_id: AudioDeviceID, is_input: bool) -> u16 {
    let addr = AudioObjectPropertyAddress {
        m_selector: K_AUDIO_DEVICE_PROPERTY_STREAM_CONFIGURATION,
        m_scope: if is_input {
            K_AUDIO_OBJECT_PROPERTY_SCOPE_INPUT
        } else {
            K_AUDIO_OBJECT_PROPERTY_SCOPE_OUTPUT
        },
        m_element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
    };
    let mut size = 0u32;
    if AudioObjectGetPropertyDataSize(dev_id, &addr, 0, ptr::null(), &mut size) != 0 || size == 0 {
        return 0;
    }
    let mut raw = vec![0u8; size as usize];
    if AudioObjectGetPropertyData(
        dev_id,
        &addr,
        0,
        ptr::null(),
        &mut size,
        raw.as_mut_ptr() as *mut c_void,
    ) != 0
    {
        return 0;
    }
    let list = &*(raw.as_ptr() as *const AudioBufferList);
    let mut total = 0u32;
    let buffers = std::slice::from_raw_parts(list.m_buffers.as_ptr(), list.m_number_buffers as usize);
    for b in buffers {
        total += b.m_number_channels;
    }
    total as u16
}

unsafe fn get_all_device_ids() -> Vec<AudioDeviceID> {
    let addr = AudioObjectPropertyAddress {
        m_selector: K_AUDIO_HARDWARE_PROPERTY_DEVICES,
        m_scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
        m_element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
    };
    let mut size = 0u32;
    if AudioObjectGetPropertyDataSize(
        K_AUDIO_OBJECT_SYSTEM_OBJECT,
        &addr,
        0,
        ptr::null(),
        &mut size,
    ) != 0
        || size == 0
    {
        return Vec::new();
    }
    let count = size as usize / std::mem::size_of::<AudioDeviceID>();
    let mut ids = vec![0u32; count];
    if AudioObjectGetPropertyData(
        K_AUDIO_OBJECT_SYSTEM_OBJECT,
        &addr,
        0,
        ptr::null(),
        &mut size,
        ids.as_mut_ptr() as *mut c_void,
    ) != 0
    {
        return Vec::new();
    }
    ids
}

unsafe fn get_default_output_id() -> AudioDeviceID {
    let addr = AudioObjectPropertyAddress {
        m_selector: K_AUDIO_HARDWARE_PROPERTY_DEFAULT_OUTPUT_DEVICE,
        m_scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
        m_element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
    };
    let mut dev_id: AudioDeviceID = 0;
    let mut size = std::mem::size_of::<AudioDeviceID>() as u32;
    let _ = AudioObjectGetPropertyData(
        K_AUDIO_OBJECT_SYSTEM_OBJECT,
        &addr,
        0,
        ptr::null(),
        &mut size,
        &mut dev_id as *mut _ as *mut c_void,
    );
    dev_id
}

unsafe fn set_default_output_id(dev_id: AudioDeviceID) -> bool {
    if dev_id == 0 {
        return false;
    }
    let addr = AudioObjectPropertyAddress {
        m_selector: K_AUDIO_HARDWARE_PROPERTY_DEFAULT_OUTPUT_DEVICE,
        m_scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
        m_element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
    };
    AudioObjectSetPropertyData(
        K_AUDIO_OBJECT_SYSTEM_OBJECT,
        &addr,
        0,
        ptr::null(),
        std::mem::size_of::<AudioDeviceID>() as u32,
        &dev_id as *const _ as *const c_void,
    ) == 0
}

fn classify_macos_device(name: &str, transport: u32) -> DeviceKind {
    match transport {
        K_TRANSPORT_BLUETOOTH | K_TRANSPORT_BLUETOOTH_LE => DeviceKind::Bluetooth,
        K_TRANSPORT_USB => DeviceKind::Usb,
        K_TRANSPORT_HDMI | K_TRANSPORT_DISPLAYPORT => DeviceKind::Hdmi,
        K_TRANSPORT_VIRTUAL | K_TRANSPORT_AGGREGATE => DeviceKind::VirtualCable,
        K_TRANSPORT_BUILT_IN => {
            let lower = name.to_lowercase();
            if lower.contains("headphone") || lower.contains("external") {
                DeviceKind::Wired
            } else {
                classify_device_kind(name)
            }
        }
        _ => classify_device_kind(name),
    }
}

pub fn enumerate_devices(is_input: bool) -> Vec<AudioDeviceInfo> {
    let mut out = Vec::new();
    unsafe {
        let ids = get_all_device_ids();
        let default_id = get_default_output_id();
        for dev_id in ids {
            let channels = get_channel_count(dev_id, is_input);
            if channels == 0 {
                continue;
            }
            let uid = get_cf_string_prop(dev_id, K_AUDIO_DEVICE_PROPERTY_DEVICE_UID)
                .unwrap_or_else(|| format!("coreaudio-{dev_id}"));

            // Never expose Sonic Bridge's own internal Multi-Output Aggregate Device as a selectable device.
            if uid == SONICBRIDGE_AGGREGATE_UID {
                continue;
            }

            let name = get_cf_string_prop(dev_id, K_AUDIO_OBJECT_PROPERTY_NAME)
                .unwrap_or_else(|| format!("CoreAudio Device {dev_id}"));
            let transport = get_transport_type(dev_id);

            let mut sr_f64 = 48_000.0_f64;
            let mut sr_size = std::mem::size_of::<f64>() as u32;
            let sr_addr = AudioObjectPropertyAddress {
                m_selector: K_AUDIO_DEVICE_PROPERTY_NOMINAL_SAMPLE_RATE,
                m_scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
                m_element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
            };
            let _ = AudioObjectGetPropertyData(
                dev_id,
                &sr_addr,
                0,
                ptr::null(),
                &mut sr_size,
                &mut sr_f64 as *mut _ as *mut c_void,
            );

            let mut vol = 0.8_f32;
            let mut vol_size = std::mem::size_of::<f32>() as u32;
            for elem in [0u32, 1u32] {
                let vol_addr = AudioObjectPropertyAddress {
                    m_selector: K_AUDIO_DEVICE_PROPERTY_VOLUME_SCALAR,
                    m_scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_OUTPUT,
                    m_element: elem,
                };
                if AudioObjectGetPropertyData(
                    dev_id,
                    &vol_addr,
                    0,
                    ptr::null(),
                    &mut vol_size,
                    &mut vol as *mut _ as *mut c_void,
                ) == 0
                {
                    break;
                }
            }

            let mut muted_u32 = 0u32;
            let mut m_size = std::mem::size_of::<u32>() as u32;
            let mute_addr = AudioObjectPropertyAddress {
                m_selector: K_AUDIO_DEVICE_PROPERTY_MUTE,
                m_scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_OUTPUT,
                m_element: 0,
            };
            let _ = AudioObjectGetPropertyData(
                dev_id,
                &mute_addr,
                0,
                ptr::null(),
                &mut m_size,
                &mut muted_u32 as *mut _ as *mut c_void,
            );

            let is_default = !is_input && dev_id == default_id;
            let sr = sr_f64.round() as u32;
            let mut dsp = OutputDspSettings::default();
            dsp.volume = vol.clamp(0.0, 1.0);
            dsp.muted = muted_u32 != 0;

            out.push(AudioDeviceInfo {
                id: format!("{dev_id}:{uid}"),
                name: name.clone(),
                kind: classify_macos_device(&name, transport),
                is_input,
                is_default,
                connected: true,
                enabled: is_default,
                sample_rate: sr,
                channels,
                bits_per_sample: 32,
                format_label: format!("CoreAudio · {sr} Hz · {channels}ch"),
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
    out
}

fn parse_device_id(id: &str) -> Option<AudioDeviceID> {
    id.split(':').next()?.parse::<AudioDeviceID>().ok()
}

fn parse_device_uid(id: &str) -> Option<&str> {
    let idx = id.find(':')?;
    let uid = &id[idx + 1..];
    if uid.is_empty() {
        None
    } else {
        Some(uid)
    }
}

/// Applies independent volume, L/R balance (-1.0..=1.0), and mute directly to a CoreAudio endpoint.
pub fn set_endpoint_volume(device_id: &str, volume: f32, balance: f32, muted: bool) -> bool {
    let Some(dev_id) = parse_device_id(device_id) else {
        return false;
    };
    let v = volume.clamp(0.0, 1.0);
    let bal = balance.clamp(-1.0, 1.0);
    let left_v = if bal > 0.0 { v * (1.0 - bal) } else { v };
    let right_v = if bal < 0.0 { v * (1.0 + bal) } else { v };
    let m: u32 = if muted { 1 } else { 0 };

    unsafe {
        let mut any_ok = false;

        // If balance is non-zero, try independent L/R stereo channels first (elements 1 & 2)
        if bal.abs() > 0.01 {
            let mut lr_ok = false;
            for (elem, ch_vol) in [(1u32, left_v), (2u32, right_v)] {
                let vol_addr = AudioObjectPropertyAddress {
                    m_selector: K_AUDIO_DEVICE_PROPERTY_VOLUME_SCALAR,
                    m_scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_OUTPUT,
                    m_element: elem,
                };
                if AudioObjectSetPropertyData(
                    dev_id,
                    &vol_addr,
                    0,
                    ptr::null(),
                    std::mem::size_of::<f32>() as u32,
                    &ch_vol as *const _ as *const c_void,
                ) == 0
                {
                    lr_ok = true;
                }
            }
            if lr_ok {
                any_ok = true;
            }
        }

        // Also update master element 0 (and L/R when centered) so single-channel/AirPods devices respond cleanly
        if !any_ok || bal.abs() <= 0.01 {
            for elem in [0u32, 1u32, 2u32] {
                let vol_addr = AudioObjectPropertyAddress {
                    m_selector: K_AUDIO_DEVICE_PROPERTY_VOLUME_SCALAR,
                    m_scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_OUTPUT,
                    m_element: elem,
                };
                if AudioObjectSetPropertyData(
                    dev_id,
                    &vol_addr,
                    0,
                    ptr::null(),
                    std::mem::size_of::<f32>() as u32,
                    &v as *const _ as *const c_void,
                ) == 0
                {
                    any_ok = true;
                }
            }
        }

        for elem in [0u32, 1u32, 2u32] {
            let mute_addr = AudioObjectPropertyAddress {
                m_selector: K_AUDIO_DEVICE_PROPERTY_MUTE,
                m_scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_OUTPUT,
                m_element: elem,
            };
            let _ = AudioObjectSetPropertyData(
                dev_id,
                &mute_addr,
                0,
                ptr::null(),
                std::mem::size_of::<u32>() as u32,
                &m as *const _ as *const c_void,
            );
        }
        any_ok
    }
}

pub fn set_default_playback_device(device_id: &str) -> bool {
    let Some(dev_id) = parse_device_id(device_id) else {
        return false;
    };
    unsafe { set_default_output_id(dev_id) }
}

/// Destroys any existing Sonic Bridge CoreAudio Multi-Output Aggregate Device (including crash leftovers).
pub fn destroy_aggregate_device() {
    unsafe {
        let tracked = ACTIVE_AGGREGATE_ID.swap(0, Ordering::SeqCst);
        if tracked != 0 {
            let _ = AudioHardwareDestroyAggregateDevice(tracked);
        }
        // Also sweep for any orphaned aggregate device with our UID
        for dev_id in get_all_device_ids() {
            if let Some(uid) = get_cf_string_prop(dev_id, K_AUDIO_DEVICE_PROPERTY_DEVICE_UID) {
                if uid == SONICBRIDGE_AGGREGATE_UID {
                    let _ = AudioHardwareDestroyAggregateDevice(dev_id);
                }
            }
        }
    }
    let mut st = routing_state().lock();
    st.multi_output_active = false;
    st.active_subdevice_count = 0;
    st.master_clock_name.clear();
}

/// Cleanly tears down the Multi-Output Aggregate Device on app exit and restores the user's previous default output.
pub fn cleanup_multi_output_on_exit() {
    let prev = PREVIOUS_DEFAULT_OUTPUT_ID.swap(0, Ordering::SeqCst);
    destroy_aggregate_device();
    if prev != 0 {
        unsafe {
            let _ = set_default_output_id(prev);
        }
    }
}

/// Synchronizes macOS CoreAudio Multi-Output routing across all enabled devices with native
/// hardware drift compensation and per-device delay synchronization (`latency-out` samples).
pub fn sync_multi_output_routing(all_devices: &[AudioDeviceInfo]) -> bool {
    let enabled: Vec<&AudioDeviceInfo> = all_devices
        .iter()
        .filter(|d| d.connected && d.enabled)
        .collect();

    if enabled.is_empty() {
        cleanup_multi_output_on_exit();
        return true;
    }

    if enabled.len() == 1 {
        let single = enabled[0];
        destroy_aggregate_device();
        PREVIOUS_DEFAULT_OUTPUT_ID.store(0, Ordering::SeqCst);
        let ok = set_default_playback_device(&single.id);
        let mut st = routing_state().lock();
        st.multi_output_active = false;
        st.active_subdevice_count = 1;
        st.master_clock_name = single.name.clone();
        st.sample_rate = single.sample_rate.max(44_100);
        return ok;
    }

    // 2+ devices enabled -> build native CoreAudio Multi-Output Aggregate Device (stacked = true)
    // Prefer a stable wired / built-in / USB device as the Master Clock so Bluetooth devices get Drift Compensation.
    let master_dev = enabled
        .iter()
        .find(|d| !matches!(d.kind, DeviceKind::Bluetooth | DeviceKind::VirtualCable))
        .copied()
        .unwrap_or(enabled[0]);

    let Some(master_uid) = parse_device_uid(&master_dev.id) else {
        return false;
    };

    unsafe {
        // Remember user's original default output before switching to our Aggregate Device
        let current_default = get_default_output_id();
        let current_uid = get_cf_string_prop(current_default, K_AUDIO_DEVICE_PROPERTY_DEVICE_UID);
        if current_default != 0 && current_uid.as_deref() != Some(SONICBRIDGE_AGGREGATE_UID) {
            PREVIOUS_DEFAULT_OUTPUT_ID.store(current_default, Ordering::SeqCst);
        }

        // Rebuild cleanly so updated sub-device list or per-device latency offsets apply immediately
        destroy_aggregate_device();

        let desc = CFDictionaryCreateMutable(
            ptr::null(),
            0,
            &kCFTypeDictionaryKeyCallBacks as *const _ as *const c_void,
            &kCFTypeDictionaryValueCallBacks as *const _ as *const c_void,
        );
        if desc.is_null() {
            return false;
        }

        cf_dict_set_str(desc, "uid", SONICBRIDGE_AGGREGATE_UID);
        cf_dict_set_str(desc, "name", SONICBRIDGE_AGGREGATE_NAME);
        cf_dict_set_str(desc, "master", master_uid);
        // kAudioAggregateDeviceIsStackedKey = true -> true Multi-Output (mirrors stereo to every sub-device)
        cf_dict_set_bool(desc, "stacked", true);
        // Public so macOS system default output routes to it cleanly
        cf_dict_set_bool(desc, "private", false);

        let sub_array = CFArrayCreateMutable(
            ptr::null(),
            enabled.len() as isize,
            &kCFTypeArrayCallBacks as *const _ as *const c_void,
        );
        if sub_array.is_null() {
            CFRelease(desc as *const c_void);
            return false;
        }

        for dev in &enabled {
            let Some(uid) = parse_device_uid(&dev.id) else {
                continue;
            };
            let sub = CFDictionaryCreateMutable(
                ptr::null(),
                0,
                &kCFTypeDictionaryKeyCallBacks as *const _ as *const c_void,
                &kCFTypeDictionaryValueCallBacks as *const _ as *const c_void,
            );
            if sub.is_null() {
                continue;
            }
            cf_dict_set_str(sub, "uid", uid);

            // Enable high-quality CoreAudio drift compensation on all non-master sub-devices
            let is_master = uid == master_uid;
            cf_dict_set_i32(sub, "drift", if is_master { 0 } else { 1 });
            cf_dict_set_i32(sub, "drift quality", 127);

            // Native per-device delay synchronization (0..500 ms -> exact sample offset)
            let sr = dev.sample_rate.max(44_100) as f64;
            let delay_samples = ((dev.delay_ms.clamp(0.0, 500.0) as f64 / 1000.0) * sr).round() as i32;
            if delay_samples > 0 {
                cf_dict_set_i32(sub, "latency-out", delay_samples);
            }

            CFArrayAppendValue(sub_array, sub as *const c_void);
            CFRelease(sub as *const c_void);
        }

        cf_dict_set_ref(desc, "subdevices", sub_array as *const c_void);
        CFRelease(sub_array as *const c_void);

        let mut new_agg_id: AudioObjectID = 0;
        let status = AudioHardwareCreateAggregateDevice(desc as *const c_void, &mut new_agg_id);
        CFRelease(desc as *const c_void);

        if status != 0 || new_agg_id == 0 {
            return false;
        }

        ACTIVE_AGGREGATE_ID.store(new_agg_id, Ordering::SeqCst);
        let switched = set_default_output_id(new_agg_id);

        let mut st = routing_state().lock();
        st.multi_output_active = switched;
        st.active_subdevice_count = enabled.len();
        st.master_clock_name = master_dev.name.clone();
        st.sample_rate = master_dev.sample_rate.max(44_100);
        switched
    }
}

/// Inspects native macOS CoreAudio engine & hardware routing status for Settings -> Audio Engine.
pub fn inspect_macos_audio_status() -> MacOsAudioStatus {
    let macos_version = std::process::Command::new("sw_vers")
        .arg("-productVersion")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "macOS".to_string());

    let arch_label = if cfg!(target_arch = "aarch64") {
        "Apple Silicon (arm64)".to_string()
    } else {
        "Intel (x86_64)".to_string()
    };

    let st = routing_state().lock().clone();
    let detail = if st.multi_output_active {
        format!(
            "CoreAudio Multi-Output active across {} devices · Master Clock: {} · Drift Compensation ON",
            st.active_subdevice_count, st.master_clock_name
        )
    } else if st.active_subdevice_count == 1 {
        format!("Single-output direct CoreAudio routing ({})", st.master_clock_name)
    } else {
        "CoreAudio ready — toggle 2+ outputs in Outputs to activate Multi-Output sync.".to_string()
    };

    MacOsAudioStatus {
        macos_version,
        arch_label,
        multi_output_active: st.multi_output_active,
        active_subdevice_count: st.active_subdevice_count,
        master_clock_name: if st.master_clock_name.is_empty() {
            "System Default".to_string()
        } else {
            st.master_clock_name
        },
        drift_compensation_enabled: st.multi_output_active,
        sample_rate: if st.sample_rate == 0 { 48_000 } else { st.sample_rate },
        detail,
    }
}

/// Enables or disables launch-at-login on macOS via ~/Library/LaunchAgents.
pub fn set_macos_autostart(enabled: bool) -> bool {
    let Ok(home) = std::env::var("HOME") else {
        return false;
    };
    let dir = std::path::PathBuf::from(home).join("Library/LaunchAgents");
    let plist = dir.join("com.sonicbridge.audio.plist");
    if !enabled {
        let _ = std::fs::remove_file(&plist);
        return true;
    }
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let _ = std::fs::create_dir_all(&dir);
    let content = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>com.sonicbridge.audio</string>
    <key>ProgramArguments</key>
    <array>
        <string>{}</string>
        <string>--minimized</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
</dict>
</plist>
"#,
        exe.display()
    );
    std::fs::write(plist, content).is_ok()
}

pub fn virtual_mic_status() -> VirtualMicStatus {
    VirtualMicStatus {
        available: false,
        endpoint_id: None,
        endpoint_name: None,
        detail: "CoreAudio Multi-Output mode active.".to_string(),
    }
}
