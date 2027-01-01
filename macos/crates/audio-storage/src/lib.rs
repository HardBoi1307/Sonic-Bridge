use audio_dsp::{NoiseSuppressionConfig, OutputDspSettings, VoiceChangerConfig, VoicePresetKind};
use chrono::Utc;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::path::Path;
use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedDeviceSetting {
    pub device_id: String,
    pub friendly_name: String,
    pub device_type: String,
    pub enabled: bool,
    pub delay_ms: f32,
    pub dsp: OutputDspSettings,
    pub last_seen_utc: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppRoutingRule {
    pub app_id: String,
    pub display_name: String,
    pub target_device_ids: Vec<String>,
    pub use_default_output: bool,
    pub volume: f32,
    pub muted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioProfile {
    pub id: String,
    pub name: String,
    pub hotkey: Option<String>,
    pub is_builtin: bool,
    pub enabled_device_ids: Vec<String>,
    pub device_volumes: std::collections::HashMap<String, f32>,
    pub device_delays_ms: std::collections::HashMap<String, f32>,
    pub device_balances: std::collections::HashMap<String, f32>,
    pub app_rules: Vec<AppRoutingRule>,
    pub voice_config: VoiceChangerConfig,
    pub noise_config: NoiseSuppressionConfig,
    pub updated_utc: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomVoicePreset {
    pub id: String,
    pub name: String,
    pub config: VoiceChangerConfig,
}


#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiquidGlassConfig {
    pub frost: f32,                 // 0..100 (default 52)
    pub tint: f32,                  // 0..100 (default 23)
    pub edge_refraction: f32,       // 0..100 (default 81)
    pub color_saturation: f32,      // 0..100 (default 83)
    pub surface_wash: f32,          // 0..100 (default 11)
    pub freeze_when_unfocused: bool,
    #[serde(default)]
    pub screen_share_safe: bool,
}

impl Default for LiquidGlassConfig {
    fn default() -> Self {
        Self {
            frost: 6.0,
            tint: 30.0,
            edge_refraction: 26.0,
            color_saturation: 58.0,
            surface_wash: 30.0,
            freeze_when_unfocused: false,
            screen_share_safe: false,
        }
    }
}

fn default_true() -> bool { true }
fn default_custom_accent() -> [u8; 3] { [26, 144, 255] }
fn default_text_style() -> String { "default".to_string() }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppPreferences {
    pub theme: String, // "light" | "dark" | "oled_dark" | "liquid_glass"
    pub sample_rate: u32,
    pub buffer_frames: u32,
    pub exclusive_mode: bool,
    pub device_priority: String, // "pro_audio" | "high" | "normal"
    pub active_profile_id: Option<String>,
    pub bridge_auto_reconnect: bool,
    #[serde(default)]
    pub show_device_bridge: bool,
    #[serde(default = "default_true")]
    pub auto_start_windows: bool,
    #[serde(default = "default_true")]
    pub minimize_to_tray: bool,
    #[serde(default = "default_true")]
    pub smart_bt_sync: bool,
    #[serde(default)]
    pub transparency_effect: bool,
    #[serde(default)]
    pub liquid_glass: LiquidGlassConfig,
    #[serde(default)]
    pub simultaneous_wired_output: bool,
    #[serde(default = "default_custom_accent")]
    pub custom_accent_rgb: [u8; 3],
    #[serde(default = "default_true")]
    pub custom_dark_base: bool,
    #[serde(default = "default_text_style")]
    pub text_style: String,
}

impl Default for AppPreferences {
    fn default() -> Self {
        Self {
            theme: "dark".to_string(),
            sample_rate: 48_000,
            buffer_frames: 480,
            exclusive_mode: false,
            device_priority: "pro_audio".to_string(),
            active_profile_id: Some("profile-movie-night".to_string()),
            bridge_auto_reconnect: true,
            show_device_bridge: false,
            auto_start_windows: true,
            minimize_to_tray: true,
            smart_bt_sync: true,
            transparency_effect: false,
            liquid_glass: LiquidGlassConfig::default(),
            simultaneous_wired_output: false,
            custom_accent_rgb: default_custom_accent(),
            custom_dark_base: true,
            text_style: default_text_style(),
        }
    }
}

pub struct Storage {
    conn: Connection,
}

impl Storage {
    pub fn open(path: &Path) -> Result<Self, StorageError> {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let conn = Connection::open(path)?;
        let storage = Self { conn };
        storage.init_schema()?;
        storage.seed_default_profiles()?;
        Ok(storage)
    }

    pub fn open_in_memory() -> Result<Self, StorageError> {
        let conn = Connection::open_in_memory()?;
        let storage = Self { conn };
        storage.init_schema()?;
        storage.seed_default_profiles()?;
        Ok(storage)
    }

    fn init_schema(&self) -> Result<(), StorageError> {
        self.conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS preferences (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                json TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS devices (
                device_id TEXT PRIMARY KEY,
                json TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS profiles (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                json TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS app_routing (
                app_id TEXT PRIMARY KEY,
                json TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS voice_presets (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                json TEXT NOT NULL
            );
            ",
        )?;
        Ok(())
    }

    fn seed_default_profiles(&self) -> Result<(), StorageError> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM profiles", [], |r| r.get(0))?;
        if count > 0 {
            return Ok(());
        }
        let now = Utc::now().to_rfc3339();
        let defaults = [
            ("profile-movie-night", "Movie Night", Some("Ctrl+1")),
            ("profile-gaming", "Gaming", Some("Ctrl+2")),
            ("profile-late-night-gaming", "Late-Night Gaming", Some("Ctrl+3")),
            ("profile-music", "Music", Some("Ctrl+4")),
            ("profile-focus-work", "Focus Work", Some("Ctrl+5")),
            ("profile-streaming", "Streaming", Some("Ctrl+6")),
            ("profile-custom", "Custom Profile", Some("Ctrl+7")),
        ];
        for (id, name, hotkey) in defaults {
            let profile = AudioProfile {
                id: id.to_string(),
                name: name.to_string(),
                hotkey: hotkey.map(|s| s.to_string()),
                is_builtin: true,
                enabled_device_ids: Vec::new(),
                device_volumes: Default::default(),
                device_delays_ms: Default::default(),
                device_balances: Default::default(),
                app_rules: Vec::new(),
                voice_config: VoiceChangerConfig::from_preset(VoicePresetKind::Natural),
                noise_config: NoiseSuppressionConfig::default(),
                updated_utc: now.clone(),
            };
            self.save_profile(&profile)?;
        }
        Ok(())
    }

    pub fn load_preferences(&self) -> Result<AppPreferences, StorageError> {
        let mut stmt = self
            .conn
            .prepare("SELECT json FROM preferences WHERE id = 1")?;
        let mut rows = stmt.query([])?;
        if let Some(row) = rows.next()? {
            let s: String = row.get(0)?;
            Ok(serde_json::from_str(&s)?)
        } else {
            Ok(AppPreferences::default())
        }
    }

    pub fn save_preferences(&self, prefs: &AppPreferences) -> Result<(), StorageError> {
        let json = serde_json::to_string(prefs)?;
        self.conn.execute(
            "INSERT INTO preferences (id, json) VALUES (1, ?1)
             ON CONFLICT(id) DO UPDATE SET json = excluded.json",
            params![json],
        )?;
        Ok(())
    }

    pub fn save_device(&self, dev: &SavedDeviceSetting) -> Result<(), StorageError> {
        let json = serde_json::to_string(dev)?;
        self.conn.execute(
            "INSERT INTO devices (device_id, json) VALUES (?1, ?2)
             ON CONFLICT(device_id) DO UPDATE SET json = excluded.json",
            params![dev.device_id, json],
        )?;
        Ok(())
    }

    pub fn list_saved_devices(&self) -> Result<Vec<SavedDeviceSetting>, StorageError> {
        let mut stmt = self.conn.prepare("SELECT json FROM devices")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(serde_json::from_str(&r?)?);
        }
        Ok(out)
    }

    pub fn save_profile(&self, profile: &AudioProfile) -> Result<(), StorageError> {
        let json = serde_json::to_string(profile)?;
        self.conn.execute(
            "INSERT INTO profiles (id, name, json) VALUES (?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, json = excluded.json",
            params![profile.id, profile.name, json],
        )?;
        Ok(())
    }

    pub fn list_profiles(&self) -> Result<Vec<AudioProfile>, StorageError> {
        let mut stmt = self
            .conn
            .prepare("SELECT json FROM profiles ORDER BY rowid ASC")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(serde_json::from_str(&r?)?);
        }
        Ok(out)
    }

    pub fn delete_profile(&self, id: &str) -> Result<(), StorageError> {
        self.conn
            .execute("DELETE FROM profiles WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn duplicate_profile(&self, id: &str, new_name: &str) -> Result<Option<AudioProfile>, StorageError> {
        let profiles = self.list_profiles()?;
        if let Some(mut src) = profiles.into_iter().find(|p| p.id == id) {
            src.id = format!("profile-{}", Uuid::new_v4());
            src.name = new_name.to_string();
            src.is_builtin = false;
            src.hotkey = None;
            src.updated_utc = Utc::now().to_rfc3339();
            self.save_profile(&src)?;
            return Ok(Some(src));
        }
        Ok(None)
    }

    pub fn export_profile_json(&self, id: &str) -> Result<Option<String>, StorageError> {
        let profiles = self.list_profiles()?;
        if let Some(p) = profiles.into_iter().find(|p| p.id == id) {
            return Ok(Some(serde_json::to_string_pretty(&p)?));
        }
        Ok(None)
    }

    pub fn import_profile_json(&self, raw_json: &str) -> Result<AudioProfile, StorageError> {
        let mut p: AudioProfile = serde_json::from_str(raw_json)?;
        p.id = format!("profile-{}", Uuid::new_v4());
        p.is_builtin = false;
        p.updated_utc = Utc::now().to_rfc3339();
        self.save_profile(&p)?;
        Ok(p)
    }

    pub fn save_app_rule(&self, rule: &AppRoutingRule) -> Result<(), StorageError> {
        let json = serde_json::to_string(rule)?;
        self.conn.execute(
            "INSERT INTO app_routing (app_id, json) VALUES (?1, ?2)
             ON CONFLICT(app_id) DO UPDATE SET json = excluded.json",
            params![rule.app_id, json],
        )?;
        Ok(())
    }

    pub fn list_app_rules(&self) -> Result<Vec<AppRoutingRule>, StorageError> {
        let mut stmt = self.conn.prepare("SELECT json FROM app_routing")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(serde_json::from_str(&r?)?);
        }
        Ok(out)
    }

    pub fn save_voice_preset(&self, preset: &CustomVoicePreset) -> Result<(), StorageError> {
        let json = serde_json::to_string(preset)?;
        self.conn.execute(
            "INSERT INTO voice_presets (id, name, json) VALUES (?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, json = excluded.json",
            params![preset.id, preset.name, json],
        )?;
        Ok(())
    }

    pub fn list_voice_presets(&self) -> Result<Vec<CustomVoicePreset>, StorageError> {
        let mut stmt = self.conn.prepare("SELECT json FROM voice_presets")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(serde_json::from_str(&r?)?);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeds_seven_default_profiles_and_supports_export_import() {
        let db = Storage::open_in_memory().unwrap();
        let profiles = db.list_profiles().unwrap();
        assert_eq!(profiles.len(), 7);
        assert_eq!(profiles[0].name, "Movie Night");
        assert_eq!(profiles[1].name, "Gaming");

        let json = db.export_profile_json(&profiles[0].id).unwrap().unwrap();
        let imported = db.import_profile_json(&json).unwrap();
        assert_ne!(imported.id, profiles[0].id);
        assert_eq!(db.list_profiles().unwrap().len(), 8);
    }

    #[test]
    fn persists_disconnected_device_settings_across_reopen() {
        let dir = std::env::temp_dir().join(format!("sonicbridge-test-{}", Uuid::new_v4()));
        let db_path = dir.join("state.sqlite");
        {
            let db = Storage::open(&db_path).unwrap();
            db.save_device(&SavedDeviceSetting {
                device_id: "bt-airpods-pro".into(),
                friendly_name: "AirPods Pro".into(),
                device_type: "bluetooth".into(),
                enabled: true,
                delay_ms: 45.0,
                dsp: OutputDspSettings {
                    volume: 0.78,
                    ..Default::default()
                },
                last_seen_utc: Utc::now().to_rfc3339(),
            })
            .unwrap();
        }
        {
            let db = Storage::open(&db_path).unwrap();
            let devs = db.list_saved_devices().unwrap();
            assert_eq!(devs.len(), 1);
            assert_eq!(devs[0].delay_ms, 45.0);
            assert!((devs[0].dsp.volume - 0.78).abs() < 1e-5);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
