#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use audio_dsp::{
    NoiseSuppressionConfig, OutputDspSettings, SpatialMixerConfig, VoiceChangerConfig,
};
use audio_engine::AudioEngine;
use audio_storage::{AppPreferences, AppRoutingRule, AudioProfile, CustomVoicePreset};
use serde::Deserialize;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

mod ui_assets {
    include!(concat!(env!("OUT_DIR"), "/embedded_ui.rs"));
}

fn data_dir() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_else(|_| ".".to_string());
    let dir = PathBuf::from(base).join("SonicBridge");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

#[derive(Deserialize)]
struct UpdateDeviceReq {
    #[serde(rename = "deviceId")]
    device_id: String,
    enabled: bool,
    #[serde(rename = "delayMs")]
    delay_ms: f32,
    dsp: OutputDspSettings,
}

#[derive(Deserialize)]
struct UpdateAppRoutingReq {
    rule: AppRoutingRule,
}

#[derive(Deserialize)]
struct SaveProfileReq {
    profile: AudioProfile,
}

#[derive(Deserialize)]
struct ActivateProfileReq {
    #[serde(rename = "profileId")]
    profile_id: String,
}

#[derive(Deserialize)]
struct VoiceConfigReq {
    config: VoiceChangerConfig,
}

#[derive(Deserialize)]
struct NoiseConfigReq {
    config: NoiseSuppressionConfig,
}

#[derive(Deserialize)]
struct SaveVoicePresetReq {
    preset: CustomVoicePreset,
}

#[derive(Deserialize)]
struct SpatialReq {
    spatial: SpatialMixerConfig,
}

#[derive(Deserialize)]
struct PrefsReq {
    prefs: AppPreferences,
}

fn write_http_response(stream: &mut TcpStream, status: &str, content_type: &str, body: &[u8]) {
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn handle_client(
    mut stream: TcpStream,
    engine: Arc<AudioEngine>,
    shutdown: Arc<AtomicBool>,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut reader = BufReader::new(stream.try_clone().unwrap());

    let mut request_line = String::new();
    if reader.read_line(&mut request_line).unwrap_or(0) == 0 {
        return;
    }
    let parts: Vec<&str> = request_line.split_whitespace().collect();
    if parts.len() < 2 {
        return;
    }
    let method = parts[0];
    let path = parts[1].split('?').next().unwrap_or("/");

    let mut content_length: usize = 0;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        let lower = line.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("content-length:") {
            content_length = rest.trim().parse().unwrap_or(0);
        }
    }

    let mut body = vec![0u8; content_length.min(2 * 1024 * 1024)];
    if content_length > 0 {
        let _ = reader.read_exact(&mut body);
    }

    if method == "GET" {
        if path == "/" || path == "/index.html" {
            write_http_response(&mut stream, "200 OK", "text/html; charset=utf-8", ui_assets::INDEX_HTML);
            return;
        }
        if path == ui_assets::JS_PATH {
            write_http_response(
                &mut stream,
                "200 OK",
                "application/javascript; charset=utf-8",
                ui_assets::JS_BYTES,
            );
            return;
        }
        if path == ui_assets::CSS_PATH {
            write_http_response(
                &mut stream,
                "200 OK",
                "text/css; charset=utf-8",
                ui_assets::CSS_BYTES,
            );
            return;
        }
        write_http_response(&mut stream, "404 Not Found", "text/plain", b"Not Found");
        return;
    }

    if method == "POST" {
        if let Some(cmd) = path.strip_prefix("/api/") {
            let result: Result<String, String> = match cmd {
                "list_devices" => Ok(serde_json::to_string(&engine.refresh_devices()).unwrap()),
                "update_device" => serde_json::from_slice::<UpdateDeviceReq>(&body)
                    .map_err(|e| e.to_string())
                    .map(|r| {
                        serde_json::to_string(&engine.update_device(
                            &r.device_id,
                            r.enabled,
                            r.delay_ms,
                            r.dsp,
                        ))
                        .unwrap()
                    }),
                "list_sessions" => Ok(serde_json::to_string(&engine.refresh_sessions()).unwrap()),
                "update_app_routing" => serde_json::from_slice::<UpdateAppRoutingReq>(&body)
                    .map_err(|e| e.to_string())
                    .map(|r| serde_json::to_string(&engine.update_app_routing(r.rule)).unwrap()),
                "list_profiles" => Ok(serde_json::to_string(&engine.list_profiles()).unwrap()),
                "save_profile" => serde_json::from_slice::<SaveProfileReq>(&body)
                    .map_err(|e| e.to_string())
                    .and_then(|r| engine.save_profile(r.profile).map_err(|e| e.to_string()))
                    .map(|_| "null".to_string()),
                "activate_profile" => serde_json::from_slice::<ActivateProfileReq>(&body)
                    .map_err(|e| e.to_string())
                    .map(|r| serde_json::to_string(&engine.activate_profile(&r.profile_id)).unwrap()),
                "set_voice_config" => serde_json::from_slice::<VoiceConfigReq>(&body)
                    .map_err(|e| e.to_string())
                    .map(|r| {
                        engine.set_voice_config(r.config);
                        "null".to_string()
                    }),
                "set_noise_config" => serde_json::from_slice::<NoiseConfigReq>(&body)
                    .map_err(|e| e.to_string())
                    .map(|r| {
                        engine.set_noise_config(r.config);
                        "null".to_string()
                    }),
                "save_voice_preset" => serde_json::from_slice::<SaveVoicePresetReq>(&body)
                    .map_err(|e| e.to_string())
                    .and_then(|r| engine.save_voice_preset(r.preset).map_err(|e| e.to_string()))
                    .map(|_| "null".to_string()),
                "list_voice_presets" => Ok(serde_json::to_string(&engine.list_voice_presets()).unwrap()),
                "run_mic_dsp_self_test" => {
                    Ok(serde_json::to_string(&engine.run_mic_dsp_self_test()).unwrap())
                }
                "get_bridge_status" => Ok(serde_json::to_string(&engine.get_bridge_status()).unwrap()),
                "update_spatial_config" => serde_json::from_slice::<SpatialReq>(&body)
                    .map_err(|e| e.to_string())
                    .map(|r| serde_json::to_string(&engine.update_spatial_config(r.spatial)).unwrap()),
                "get_preferences" => Ok(serde_json::to_string(&engine.get_preferences()).unwrap()),
                "update_preferences" => serde_json::from_slice::<PrefsReq>(&body)
                    .map_err(|e| e.to_string())
                    .map(|r| {
                        engine.update_preferences(r.prefs);
                        "null".to_string()
                    }),
                "restart_engine" => {
                    engine.restart_engine();
                    Ok("null".to_string())
                }
                "get_diagnostics" => Ok(serde_json::to_string(&engine.diagnostics()).unwrap()),
                "shutdown" => {
                    shutdown.store(true, Ordering::Relaxed);
                    Ok("{\"ok\":true}".to_string())
                }
                _ => Err(format!("unknown command: {cmd}")),
            };

            match result {
                Ok(json) => {
                    write_http_response(&mut stream, "200 OK", "application/json", json.as_bytes());
                }
                Err(err) => {
                    write_http_response(&mut stream, "400 Bad Request", "text/plain", err.as_bytes());
                }
            }
            return;
        }
    }

    write_http_response(&mut stream, "405 Method Not Allowed", "text/plain", b"Method Not Allowed");
}

#[cfg(target_os = "windows")]
fn launch_desktop_window(url: &str, profile_dir: &PathBuf) -> Option<std::process::Child> {
    let candidates = [
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Google\Chrome\Application\chrome.exe",
    ];
    let app_arg = format!("--app={url}");
    let profile_arg = format!("--user-data-dir={}", profile_dir.display());
    for exe in candidates {
        if std::path::Path::new(exe).exists() {
            if let Ok(child) = Command::new(exe)
                .args([
                    app_arg.as_str(),
                    profile_arg.as_str(),
                    "--window-size=1280,820",
                    "--no-first-run",
                    "--no-default-browser-check",
                ])
                .spawn()
            {
                return Some(child);
            }
        }
    }
    // Fallback: open in default Windows browser
    let _ = Command::new("cmd").args(["/C", "start", "", url]).spawn();
    None
}

#[cfg(not(target_os = "windows"))]
fn launch_desktop_window(_url: &str, _profile_dir: &PathBuf) -> Option<std::process::Child> {
    None
}

fn main() {
    let dir = data_dir();
    let db_path = dir.join("sonicbridge.sqlite");
    let engine = Arc::new(
        AudioEngine::open(&db_path).expect("failed to initialize SonicBridge AudioEngine"),
    );

    let listener = TcpListener::bind("127.0.0.1:0").expect("failed to bind local UI server");
    let port = listener.local_addr().unwrap().port();
    let url = format!("http://127.0.0.1:{port}/");
    engine.log(format!("SonicBridge desktop interface listening on {url}"));

    let shutdown = Arc::new(AtomicBool::new(false));
    let shutdown_srv = Arc::clone(&shutdown);
    let engine_srv = Arc::clone(&engine);

    let _ = listener.set_nonblocking(true);
    let server_thread = thread::spawn(move || {
        while !shutdown_srv.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, _addr)) => {
                    let eng = Arc::clone(&engine_srv);
                    let sd = Arc::clone(&shutdown_srv);
                    thread::spawn(move || handle_client(stream, eng, sd));
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(15));
                }
                Err(_) => break,
            }
        }
    });

    // Optional headless self-check mode for automated testing
    if std::env::args().any(|a| a == "--smoke-test") {
        let mut s = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
        s.write_all(b"POST /api/get_diagnostics HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 2\r\n\r\n{}").unwrap();
        let mut resp = String::new();
        s.read_to_string(&mut resp).unwrap();
        assert!(resp.contains("200 OK"), "smoke test failed: {resp}");
        assert!(resp.contains("\"running\":true"), "diagnostics failed: {resp}");
        shutdown.store(true, Ordering::Relaxed);
        let _ = server_thread.join();
        return;
    }

    let ui_profile_dir = dir.join("ui-profile");
    if let Some(mut child) = launch_desktop_window(&url, &ui_profile_dir) {
        // Keep the WASAPI audio engine running until the user closes the SonicBridge window
        let _ = child.wait();
        shutdown.store(true, Ordering::Relaxed);
    } else {
        // Fallback when opened in default browser: stay alive until /api/shutdown
        while !shutdown.load(Ordering::Relaxed) {
            thread::sleep(Duration::from_millis(250));
        }
    }

    let _ = server_thread.join();
}
