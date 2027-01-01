use audio_engine::AudioEngine;
use std::path::PathBuf;

fn default_db_path() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_else(|_| ".".to_string());
    PathBuf::from(base).join("SonicBridge").join("sonicbridge.sqlite")
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let cmd = args.get(1).map(|s| s.as_str()).unwrap_or("diagnostics");

    let engine = AudioEngine::open(&default_db_path()).expect("failed to initialize SonicBridge engine");

    match cmd {
        "devices" => {
            let devs = engine.refresh_devices();
            println!("{}", serde_json::to_string_pretty(&devs).unwrap());
        }
        "sessions" => {
            let sessions = engine.refresh_sessions();
            println!("{}", serde_json::to_string_pretty(&sessions).unwrap());
        }
        "profiles" => {
            let profiles = engine.list_profiles();
            println!("{}", serde_json::to_string_pretty(&profiles).unwrap());
        }
        "self-test" => {
            let tel = engine.run_mic_dsp_self_test();
            println!("{}", serde_json::to_string_pretty(&tel).unwrap());
        }
        "diagnostics" | _ => {
            let diag = engine.diagnostics();
            println!("{}", serde_json::to_string_pretty(&diag).unwrap());
        }
    }
}
