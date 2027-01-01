#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod glass_shader;

use audio_dsp::{SpatialEarMode, SpatialMixerConfig, EQ_BAND_FREQUENCIES};
use audio_engine::types::{AppAudioSession, AudioDeviceInfo, DeviceKind, EngineDiagnostics};
use audio_engine::AudioEngine;
use audio_storage::{AppPreferences, AppRoutingRule, LiquidGlassConfig};
use eframe::egui::{self, Color32, Margin, Rect, Rounding, Sense, Stroke, Vec2};
use glass_shader::{AsyncBackdropCapturer, LiquidGlassGpu, StudioBackdropGpu};
use parking_lot::Mutex;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
enum NavTab {
    Home,
    Outputs,
    AppMixer,
    DeviceBridge,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsSubTab {
    General,
    Appearance,
    AudioEngine,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AppTheme {
    Light,
    Dark,
    OledDark,
    CrimsonObsidian,
    RoyalAmethyst,
    EmeraldCarbon,
    Custom,
    LiquidGlass,
}

impl AppTheme {
    fn from_str(s: &str) -> Self {
        match s {
            "light" => Self::Light,
            "oled_dark" => Self::OledDark,
            "crimson_obsidian" => Self::CrimsonObsidian,
            "royal_amethyst" => Self::RoyalAmethyst,
            "emerald_carbon" => Self::EmeraldCarbon,
            "custom" => Self::Custom,
            "liquid_glass" => Self::LiquidGlass,
            _ => Self::Dark,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::OledDark => "oled_dark",
            Self::CrimsonObsidian => "crimson_obsidian",
            Self::RoyalAmethyst => "royal_amethyst",
            Self::EmeraldCarbon => "emerald_carbon",
            Self::Custom => "custom",
            Self::LiquidGlass => "liquid_glass",
        }
    }
}

#[derive(Clone, Copy)]
struct ThemePalette {
    bg: Color32,
    sidebar_bg: Color32,
    subnav_bg: Color32,
    card_bg: Color32,
    card_border: Color32,
    glass_highlight: Color32,
    text_primary: Color32,
    text_secondary: Color32,
    accent: Color32,
    accent_fg: Color32,
    accent_soft: Color32,
    success: Color32,
    hover_bg: Color32,
    is_dark: bool,
    is_glass: bool,
}

impl AppTheme {
    fn palette(
        self,
        lg: &LiquidGlassConfig,
        transparency: bool,
        custom_rgb: [u8; 3],
        custom_dark: bool,
        text_style: &str,
    ) -> ThemePalette {
        let mut pal = match self {
            Self::Light => ThemePalette {
                bg: Color32::TRANSPARENT,
                sidebar_bg: if transparency {
                    Color32::from_rgba_unmultiplied(238, 241, 248, 126)
                } else {
                    Color32::from_rgba_unmultiplied(238, 240, 246, 224)
                },
                subnav_bg: if transparency {
                    Color32::from_rgba_unmultiplied(243, 246, 252, 118)
                } else {
                    Color32::from_rgba_unmultiplied(243, 245, 250, 220)
                },
                card_bg: if transparency {
                    Color32::from_rgba_unmultiplied(255, 255, 255, 142)
                } else {
                    Color32::from_rgba_unmultiplied(255, 255, 255, 232)
                },
                card_border: Color32::from_rgba_unmultiplied(20, 24, 36, 26),
                glass_highlight: Color32::from_rgba_unmultiplied(255, 255, 255, 215),
                text_primary: Color32::from_rgb(22, 24, 30),
                text_secondary: Color32::from_rgb(96, 102, 116),
                accent: Color32::from_rgb(0, 122, 255),
                accent_fg: Color32::WHITE,
                accent_soft: Color32::from_rgba_unmultiplied(0, 122, 255, 32),
                success: Color32::from_rgb(34, 185, 102),
                hover_bg: Color32::from_rgba_unmultiplied(0, 0, 0, 14),
                is_dark: false,
                is_glass: false,
            },
            Self::Dark => ThemePalette {
                bg: Color32::TRANSPARENT,
                sidebar_bg: if transparency {
                    Color32::from_rgba_unmultiplied(14, 17, 25, 104)
                } else {
                    Color32::from_rgba_unmultiplied(17, 19, 26, 212)
                },
                subnav_bg: if transparency {
                    Color32::from_rgba_unmultiplied(16, 19, 28, 96)
                } else {
                    Color32::from_rgba_unmultiplied(19, 22, 30, 208)
                },
                card_bg: if transparency {
                    Color32::from_rgba_unmultiplied(22, 26, 36, 118)
                } else {
                    Color32::from_rgba_unmultiplied(25, 28, 37, 216)
                },
                card_border: Color32::from_rgba_unmultiplied(255, 255, 255, 26),
                glass_highlight: Color32::from_rgba_unmultiplied(150, 205, 255, 48),
                text_primary: Color32::from_rgb(245, 247, 252),
                text_secondary: Color32::from_rgb(154, 160, 176),
                accent: Color32::from_rgb(26, 144, 255),
                accent_fg: Color32::WHITE,
                accent_soft: Color32::from_rgba_unmultiplied(26, 144, 255, 44),
                success: Color32::from_rgb(48, 209, 88),
                hover_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 16),
                is_dark: true,
                is_glass: false,
            },
            Self::OledDark => ThemePalette {
                bg: Color32::TRANSPARENT,
                sidebar_bg: if transparency {
                    Color32::from_rgba_unmultiplied(5, 7, 11, 112)
                } else {
                    Color32::from_rgba_unmultiplied(6, 8, 12, 226)
                },
                subnav_bg: if transparency {
                    Color32::from_rgba_unmultiplied(7, 9, 14, 102)
                } else {
                    Color32::from_rgba_unmultiplied(8, 10, 15, 222)
                },
                card_bg: if transparency {
                    Color32::from_rgba_unmultiplied(12, 15, 21, 122)
                } else {
                    Color32::from_rgba_unmultiplied(13, 16, 22, 228)
                },
                card_border: Color32::from_rgba_unmultiplied(255, 255, 255, 24),
                glass_highlight: Color32::from_rgba_unmultiplied(120, 205, 255, 42),
                text_primary: Color32::from_rgb(252, 253, 255),
                text_secondary: Color32::from_rgb(144, 150, 166),
                accent: Color32::from_rgb(56, 189, 248),
                accent_fg: Color32::from_rgb(8, 10, 14),
                accent_soft: Color32::from_rgba_unmultiplied(56, 189, 248, 40),
                success: Color32::from_rgb(52, 211, 153),
                hover_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 14),
                is_dark: true,
                is_glass: false,
            },
            Self::CrimsonObsidian => ThemePalette {
                bg: Color32::TRANSPARENT,
                sidebar_bg: Color32::from_rgba_unmultiplied(15, 10, 12, if transparency { 104 } else { 222 }),
                subnav_bg: Color32::from_rgba_unmultiplied(18, 11, 14, if transparency { 96 } else { 216 }),
                card_bg: Color32::from_rgba_unmultiplied(26, 16, 20, if transparency { 118 } else { 222 }),
                card_border: Color32::from_rgba_unmultiplied(255, 110, 110, 34),
                glass_highlight: Color32::from_rgba_unmultiplied(255, 130, 130, 52),
                text_primary: Color32::from_rgb(250, 246, 247),
                text_secondary: Color32::from_rgb(176, 154, 160),
                accent: Color32::from_rgb(239, 68, 68),
                accent_fg: Color32::WHITE,
                accent_soft: Color32::from_rgba_unmultiplied(239, 68, 68, 46),
                success: Color32::from_rgb(52, 211, 153),
                hover_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 16),
                is_dark: true,
                is_glass: false,
            },
            Self::RoyalAmethyst => ThemePalette {
                bg: Color32::TRANSPARENT,
                sidebar_bg: Color32::from_rgba_unmultiplied(15, 12, 24, if transparency { 104 } else { 220 }),
                subnav_bg: Color32::from_rgba_unmultiplied(18, 14, 28, if transparency { 96 } else { 214 }),
                card_bg: Color32::from_rgba_unmultiplied(26, 21, 40, if transparency { 118 } else { 220 }),
                card_border: Color32::from_rgba_unmultiplied(196, 145, 255, 36),
                glass_highlight: Color32::from_rgba_unmultiplied(208, 160, 255, 52),
                text_primary: Color32::from_rgb(248, 246, 255),
                text_secondary: Color32::from_rgb(168, 158, 192),
                accent: Color32::from_rgb(168, 85, 247),
                accent_fg: Color32::WHITE,
                accent_soft: Color32::from_rgba_unmultiplied(168, 85, 247, 46),
                success: Color32::from_rgb(52, 211, 153),
                hover_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 16),
                is_dark: true,
                is_glass: false,
            },
            Self::EmeraldCarbon => ThemePalette {
                bg: Color32::TRANSPARENT,
                sidebar_bg: Color32::from_rgba_unmultiplied(10, 17, 15, if transparency { 104 } else { 222 }),
                subnav_bg: Color32::from_rgba_unmultiplied(12, 20, 18, if transparency { 96 } else { 216 }),
                card_bg: Color32::from_rgba_unmultiplied(17, 29, 26, if transparency { 118 } else { 222 }),
                card_border: Color32::from_rgba_unmultiplied(90, 235, 185, 32),
                glass_highlight: Color32::from_rgba_unmultiplied(110, 245, 195, 48),
                text_primary: Color32::from_rgb(244, 252, 249),
                text_secondary: Color32::from_rgb(148, 178, 168),
                accent: Color32::from_rgb(16, 185, 129),
                accent_fg: Color32::from_rgb(6, 14, 12),
                accent_soft: Color32::from_rgba_unmultiplied(16, 185, 129, 44),
                success: Color32::from_rgb(52, 211, 153),
                hover_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 16),
                is_dark: true,
                is_glass: false,
            },
            Self::Custom => {
                let [r, g, b] = custom_rgb;
                let accent = Color32::from_rgb(r, g, b);
                let luma = 0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32;
                let accent_fg = if luma > 155.0 {
                    Color32::from_rgb(12, 14, 18)
                } else {
                    Color32::WHITE
                };
                if custom_dark {
                    let sr = (11 + (r as u16 / 26)) as u8;
                    let sg = (12 + (g as u16 / 26)) as u8;
                    let sb = (16 + (b as u16 / 26)) as u8;
                    let cr = (19 + (r as u16 / 20)) as u8;
                    let cg = (21 + (g as u16 / 20)) as u8;
                    let cb = (27 + (b as u16 / 20)) as u8;
                    ThemePalette {
                        bg: Color32::TRANSPARENT,
                        sidebar_bg: Color32::from_rgba_unmultiplied(sr, sg, sb, if transparency { 104 } else { 220 }),
                        subnav_bg: Color32::from_rgba_unmultiplied(sr, sg, sb, if transparency { 96 } else { 214 }),
                        card_bg: Color32::from_rgba_unmultiplied(cr, cg, cb, if transparency { 118 } else { 220 }),
                        card_border: Color32::from_rgba_unmultiplied(r, g, b, 52),
                        glass_highlight: Color32::from_rgba_unmultiplied(r, g, b, 68),
                        text_primary: Color32::from_rgb(246, 248, 252),
                        text_secondary: Color32::from_rgb(160, 166, 180),
                        accent,
                        accent_fg,
                        accent_soft: Color32::from_rgba_unmultiplied(r, g, b, 46),
                        success: Color32::from_rgb(52, 211, 153),
                        hover_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 16),
                        is_dark: true,
                        is_glass: false,
                    }
                } else {
                    let sr = (232 + (r as u16 / 16)).min(250) as u8;
                    let sg = (234 + (g as u16 / 16)).min(250) as u8;
                    let sb = (238 + (b as u16 / 16)).min(252) as u8;
                    ThemePalette {
                        bg: Color32::TRANSPARENT,
                        sidebar_bg: Color32::from_rgba_unmultiplied(sr, sg, sb, if transparency { 126 } else { 224 }),
                        subnav_bg: Color32::from_rgba_unmultiplied(sr, sg, sb, if transparency { 118 } else { 220 }),
                        card_bg: Color32::from_rgba_unmultiplied(255, 255, 255, if transparency { 142 } else { 232 }),
                        card_border: Color32::from_rgba_unmultiplied(r, g, b, 48),
                        glass_highlight: Color32::from_rgba_unmultiplied(255, 255, 255, 215),
                        text_primary: Color32::from_rgb(20, 22, 28),
                        text_secondary: Color32::from_rgb(92, 98, 112),
                        accent,
                        accent_fg,
                        accent_soft: Color32::from_rgba_unmultiplied(r, g, b, 36),
                        success: Color32::from_rgb(34, 185, 102),
                        hover_bg: Color32::from_rgba_unmultiplied(0, 0, 0, 14),
                        is_dark: false,
                        is_glass: false,
                    }
                }
            }
            Self::LiquidGlass => {
                let wash = (lg.surface_wash / 100.0).clamp(0.0, 1.0);
                let card_alpha = (18.0 + wash * 135.0) as u8;
                let side_alpha = (24.0 + wash * 115.0) as u8;
                let sub_alpha = (16.0 + wash * 95.0) as u8;
                let border_alpha = (44.0 + (lg.edge_refraction / 100.0) * 58.0) as u8;
                let rim_alpha = (65.0 + (lg.edge_refraction / 100.0) * 115.0) as u8;
                ThemePalette {
                    bg: Color32::TRANSPARENT,
                    sidebar_bg: Color32::from_rgba_unmultiplied(10, 14, 24, side_alpha),
                    subnav_bg: Color32::from_rgba_unmultiplied(8, 12, 22, sub_alpha),
                    card_bg: Color32::from_rgba_unmultiplied(16, 22, 34, card_alpha),
                    card_border: Color32::from_rgba_unmultiplied(255, 255, 255, border_alpha),
                    glass_highlight: Color32::from_rgba_unmultiplied(255, 255, 255, rim_alpha),
                    text_primary: Color32::from_rgb(248, 251, 255),
                    text_secondary: Color32::from_rgb(186, 200, 224),
                    accent: Color32::from_rgb(110, 205, 255),
                    accent_fg: Color32::from_rgb(10, 14, 24),
                    accent_soft: Color32::from_rgba_unmultiplied(120, 210, 255, 52),
                    success: Color32::from_rgb(74, 222, 168),
                    hover_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 24),
                    is_dark: true,
                    is_glass: true,
                }
            }
        };

        if text_style == "high_contrast" {
            if pal.is_dark {
                pal.text_primary = Color32::WHITE;
                pal.text_secondary = Color32::from_rgb(206, 212, 226);
            } else {
                pal.text_primary = Color32::BLACK;
                pal.text_secondary = Color32::from_rgb(56, 62, 74);
            }
        }
        pal
    }
}

fn load_first_existing_font(paths: &[&str]) -> Option<Vec<u8>> {
    for p in paths {
        if let Ok(bytes) = std::fs::read(p) {
            return Some(bytes);
        }
    }
    None
}

fn apply_text_style_to_ctx(ctx: &egui::Context, style_id: &str) {
    let mut fonts = egui::FontDefinitions::default();
    let mut zoom = 1.0_f32;
    let mut use_mono = false;

    match style_id {
        "sf_studio" => {
            if let Some(bytes) = load_first_existing_font(&[
                "/usr/share/fonts/inter/Inter-Regular.ttf",
                "/usr/share/fonts/google-noto/NotoSans-Regular.ttf",
                "/usr/share/fonts/cantarell/Cantarell-Regular.otf",
                "/usr/share/fonts/liberation-sans/LiberationSans-Regular.ttf",
            ]) {
                fonts.font_data.insert("sb_custom".into(), egui::FontData::from_owned(bytes));
                fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0, "sb_custom".into());
            }
            zoom = 1.02;
        }
        "editorial_serif" => {
            if let Some(bytes) = load_first_existing_font(&[
                "/usr/share/fonts/google-noto/NotoSerif-Regular.ttf",
                "/usr/share/fonts/dejavu-serif-fonts/DejaVuSerif.ttf",
                "/usr/share/fonts/liberation-serif/LiberationSerif-Regular.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSerif.ttf",
            ]) {
                fonts.font_data.insert("sb_custom".into(), egui::FontData::from_owned(bytes));
                fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0, "sb_custom".into());
            }
            zoom = 1.03;
        }
        "tech_mono" => {
            if let Some(bytes) = load_first_existing_font(&[
                "/usr/share/fonts/jetbrains-mono-fonts/JetBrainsMono-Regular.ttf",
                "/usr/share/fonts/dejavu-sans-mono-fonts/DejaVuSansMono.ttf",
                "/usr/share/fonts/liberation-mono/LiberationMono-Regular.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
            ]) {
                fonts.font_data.insert("sb_custom".into(), egui::FontData::from_owned(bytes));
                fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0, "sb_custom".into());
            } else {
                use_mono = true;
            }
            zoom = 0.96;
        }
        "high_contrast" => {
            zoom = 1.04;
        }
        "soft_glow" => {
            zoom = 1.10;
        }
        "compact_pro" => {
            zoom = 0.92;
        }
        _ => {
            zoom = 1.0;
        }
    }

    if use_mono {
        if let Some(mono) = fonts.families.get(&egui::FontFamily::Monospace).cloned() {
            fonts.families.insert(egui::FontFamily::Proportional, mono);
        }
    }
    ctx.set_fonts(fonts);
    ctx.set_zoom_factor(zoom);
}

/// Exact analytical closed-form 4-edge damped harmonic spring (after MIT-licensed RustyFiles spring.rs).
/// Leading edges use OMEGA_LEAD (22.0), trailing edges use OMEGA_TRAIL (15.0), ZETA = 0.82.
/// Identical, drift-free liquid droplet motion at 60 Hz, 100 Hz, 144 Hz, 200 Hz, or 240 Hz!
const OMEGA_LEAD: f32 = 22.0;
const OMEGA_TRAIL: f32 = 15.0;
const ZETA: f32 = 0.82;

#[derive(Clone, Copy)]
struct EdgeSpring {
    pos: f32,
    vel: f32,
    target: f32,
    omega: f32,
}

impl EdgeSpring {
    fn at(x: f32) -> Self {
        Self {
            pos: x,
            vel: 0.0,
            target: x,
            omega: OMEGA_LEAD,
        }
    }

    fn step(&mut self, dt: f32) -> bool {
        let dt = if dt.is_finite() { dt.clamp(0.0, 0.05) } else { 0.0 };
        if dt <= 0.0 {
            return !self.rested();
        }
        let (w, z) = (self.omega, ZETA);
        let wd = w * (1.0 - z * z).sqrt();
        let e0 = self.pos - self.target;
        let v0 = self.vel;
        let decay = (-z * w * dt).exp();
        let (s, c) = (wd * dt).sin_cos();
        let b = (v0 + z * w * e0) / wd;
        self.pos = self.target + decay * (e0 * c + b * s);
        self.vel = decay * (v0 * c - (w * w * e0 + z * w * v0) / wd * s);
        if self.rested() {
            self.pos = self.target;
            self.vel = 0.0;
            false
        } else {
            true
        }
    }

    fn rested(&self) -> bool {
        (self.pos - self.target).abs() < 0.25 && self.vel.abs() < 1.0
    }
}

#[derive(Clone, Copy)]
struct RectSpring {
    left: EdgeSpring,
    top: EdgeSpring,
    right: EdgeSpring,
    bottom: EdgeSpring,
    initialized: bool,
}

impl Default for RectSpring {
    fn default() -> Self {
        Self {
            left: EdgeSpring::at(0.0),
            top: EdgeSpring::at(0.0),
            right: EdgeSpring::at(0.0),
            bottom: EdgeSpring::at(0.0),
            initialized: false,
        }
    }
}

impl RectSpring {
    fn jump_from(&mut self, r: Rect) {
        self.left = EdgeSpring::at(r.left());
        self.top = EdgeSpring::at(r.top());
        self.right = EdgeSpring::at(r.right());
        self.bottom = EdgeSpring::at(r.bottom());
        self.initialized = true;
    }

    fn move_to(&mut self, r: Rect) {
        if !self.initialized {
            self.left = EdgeSpring::at(r.left());
            self.top = EdgeSpring::at(r.top());
            self.right = EdgeSpring::at(r.right());
            self.bottom = EdgeSpring::at(r.bottom());
            self.initialized = true;
            return;
        }
        let dy = r.center().y - (self.top.target + self.bottom.target) * 0.5;
        let dist = dy.abs();
        if dist > 0.5 {
            // Distance-aware spring frequency: short hops stay visibly fluid, long hops (e.g. Profiles -> Settings) glide briskly without feeling slow
            let (lead, trail) = if dist < 65.0 {
                (18.5_f32, 12.2_f32)
            } else if dist < 180.0 {
                (17.2_f32, 11.4_f32)
            } else {
                (16.0_f32, 10.6_f32)
            };
            if dy > 0.0 {
                self.bottom.omega = lead;
                self.top.omega = trail;
            } else {
                self.top.omega = lead;
                self.bottom.omega = trail;
            }
            self.left.omega = lead;
            self.right.omega = lead;
        }
        let dx = r.center().x - (self.left.target + self.right.target) * 0.5;
        if dx.abs() > 0.5 {
            if dx < 0.0 {
                self.left.omega = 17.5;
                self.right.omega = 11.8;
            } else {
                self.right.omega = 17.5;
                self.left.omega = 11.8;
            }
        }
        self.left.target = r.left();
        self.top.target = r.top();
        self.right.target = r.right();
        self.bottom.target = r.bottom();
    }

    fn step(&mut self, dt: f32) -> bool {
        if !self.initialized {
            return false;
        }
        let a = self.left.step(dt);
        let b = self.top.step(dt);
        let c = self.right.step(dt);
        let d = self.bottom.step(dt);
        a || b || c || d
    }

    fn rect(&self) -> Rect {
        Rect::from_min_max(
            egui::pos2(self.left.pos, self.top.pos),
            egui::pos2(self.right.pos, self.bottom.pos),
        )
    }
}

#[cfg(target_os = "windows")]
mod win_native {
    use super::AppTheme;
    use audio_engine::AudioEngine;
    use std::sync::atomic::{AtomicIsize, Ordering};
    use std::sync::Arc;
    use std::thread;
    use std::time::Duration;
    use tray_icon::menu::{Menu, MenuEvent, MenuItem};
    use tray_icon::{Icon, TrayIcon, TrayIconBuilder, TrayIconEvent};
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HWND};
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE};
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SetForegroundWindow, ShowWindow, SW_HIDE, SW_RESTORE, SW_SHOW,
    };

    /// Ensures only one instance of SonicBridge runs. If another instance is already running
    /// (including hidden in the System Tray), restores its window to the foreground and returns false.
    pub fn ensure_single_instance_or_focus_existing() -> bool {
        let name: Vec<u16> = "Local\\SonicBridge_SingleInstance_v4\0"
            .encode_utf16()
            .collect();
        unsafe {
            let _ = CreateMutexW(None, false, PCWSTR(name.as_ptr()));
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let title: Vec<u16> = "Sonic Bridge\0".encode_utf16().collect();
                if let Ok(existing) = FindWindowW(PCWSTR::null(), PCWSTR(title.as_ptr())) {
                    if !existing.0.is_null() {
                        let _ = ShowWindow(existing, SW_SHOW);
                        let _ = ShowWindow(existing, SW_RESTORE);
                        let _ = SetForegroundWindow(existing);
                    }
                }
                return false;
            }
        }
        true
    }

    pub fn hide_window(hwnd_raw: isize) {
        if hwnd_raw != 0 {
            unsafe {
                let hwnd = HWND(hwnd_raw as *mut std::ffi::c_void);
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
    }

    pub fn show_and_focus_window(hwnd_raw: isize) {
        if hwnd_raw != 0 {
            unsafe {
                let hwnd = HWND(hwnd_raw as *mut std::ffi::c_void);
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
            }
        }
    }

    fn build_tray_icon_rgba() -> Icon {
        Icon::from_rgba(super::build_logo_rgba(32), 32, 32).expect("valid 32x32 tray icon")
    }

    /// Creates the System Tray icon AND spawns a dedicated background listener thread so
    /// Open / Mute / Quit ALWAYS work instantly even while the main window is hidden!
    pub fn start_tray_with_background_listener(
        hwnd_shared: Arc<AtomicIsize>,
        engine: Arc<AudioEngine>,
    ) -> Option<TrayIcon> {
        let menu = Menu::new();
        let open_item = MenuItem::new("Open Sonic Bridge", true, None);
        let mute_item = MenuItem::new("Mute / Unmute All", true, None);
        let quit_item = MenuItem::new("Quit Sonic Bridge", true, None);
        let open_id = open_item.id().clone();
        let mute_id = mute_item.id().clone();
        let quit_id = quit_item.id().clone();
        let _ = menu.append(&open_item);
        let _ = menu.append(&mute_item);
        let _ = menu.append(&quit_item);

        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("Sonic Bridge — Audio Manager")
            .with_icon(build_tray_icon_rgba())
            .build()
            .ok()?;

        thread::spawn(move || loop {
            while let Ok(ev) = MenuEvent::receiver().try_recv() {
                if ev.id == open_id {
                    show_and_focus_window(hwnd_shared.load(Ordering::Relaxed));
                } else if ev.id == mute_id {
                    engine.toggle_mute_all();
                } else if ev.id == quit_id {
                    std::process::exit(0);
                }
            }
            while let Ok(ev) = TrayIconEvent::receiver().try_recv() {
                if matches!(
                    ev,
                    TrayIconEvent::DoubleClick { .. }
                        | TrayIconEvent::Click {
                            button: tray_icon::MouseButton::Left,
                            ..
                        }
                ) {
                    show_and_focus_window(hwnd_shared.load(Ordering::Relaxed));
                }
            }
            thread::sleep(Duration::from_millis(40));
        });

        Some(tray)
    }

    pub fn apply_win11_backdrop(hwnd_raw: isize, theme: AppTheme, transparency: bool) {
        unsafe {
            let hwnd = HWND(hwnd_raw as *mut std::ffi::c_void);
            let dark_val: i32 = if matches!(theme, AppTheme::Light) { 0 } else { 1 };
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &dark_val as *const i32 as *const _,
                std::mem::size_of::<i32>() as u32,
            );
            // 1 = None, 2 = Windows 11 Native Mica Transparency
            let backdrop: i32 = if theme != AppTheme::LiquidGlass && transparency { 3 } else { 1 };
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                &backdrop as *const i32 as *const _,
                std::mem::size_of::<i32>() as u32,
            );
        }
    }
}


/// Generates the SonicBridge 3-bar audio-wave circle logo (short left, tall middle, medium-tall right) as RGBA.
fn build_logo_rgba(size: usize) -> Vec<u8> {
    let mut rgba = vec![0u8; size * size * 4];
    let half = (size as f32 - 1.0) * 0.5;
    let rad = half - 0.5;
    for y in 0..size {
        for x in 0..size {
            let idx = (y * size + x) * 4;
            let nx = (x as f32 - half) / rad;
            let ny = (y as f32 - half) / rad;
            let dist = (nx * nx + ny * ny).sqrt();
            if dist <= 1.0 {
                let edge_aa = ((1.0 - dist) * rad).clamp(0.0, 1.0);
                let in_b1 = (nx - (-0.42)).abs() <= 0.11 && ny.abs() <= 0.28;
                let in_b2 = (nx - 0.00).abs() <= 0.11 && ny.abs() <= 0.56;
                let in_b3 = (nx - 0.42).abs() <= 0.11 && ny.abs() <= 0.41;
                if in_b1 || in_b2 || in_b3 {
                    rgba[idx] = 255;
                    rgba[idx + 1] = 255;
                    rgba[idx + 2] = 255;
                    rgba[idx + 3] = (255.0 * edge_aa) as u8;
                } else {
                    let t = ((ny + 1.0) * 0.5).clamp(0.0, 1.0);
                    rgba[idx] = (14.0 + t * 18.0) as u8;
                    rgba[idx + 1] = (132.0 + t * 44.0) as u8;
                    rgba[idx + 2] = 255;
                    rgba[idx + 3] = (255.0 * edge_aa) as u8;
                }
            }
        }
    }
    rgba
}

fn build_window_icon() -> egui::IconData {
    let size = 64usize;
    egui::IconData {
        rgba: build_logo_rgba(size),
        width: size as u32,
        height: size as u32,
    }
}

/// Draws the crisp vector 3-bar audio-wave circle logo in the sidebar header.

/// Draws animated vector navigation icons (Home, Outputs, App Mixer, Profiles, Device Bridge, Settings Gear).
/// `anim_t` runs from 0.0 -> 1.0 over 0.45s on click for smooth, tactile native-Hz micro-animations.
fn paint_nav_icon(painter: &egui::Painter, center: egui::Pos2, tab: NavTab, color: Color32, anim_t: f32) {
    let ease_out = 1.0 - (1.0 - anim_t.clamp(0.0, 1.0)).powi(3);
    let bounce = (anim_t.clamp(0.0, 1.0) * std::f32::consts::PI).sin();
    let stroke = Stroke::new(1.5_f32, color);

    match tab {
        NavTab::Home => {
            // Crisp house icon with gentle elastic pop on click
            let dy = -bounce * 2.2;
            let c = egui::pos2(center.x, center.y + dy);
            let roof = [
                egui::pos2(c.x - 6.5, c.y - 0.5),
                egui::pos2(c.x, c.y - 6.5),
                egui::pos2(c.x + 6.5, c.y - 0.5),
            ];
            painter.line_segment([roof[0], roof[1]], stroke);
            painter.line_segment([roof[1], roof[2]], stroke);
            let body = Rect::from_min_max(egui::pos2(c.x - 4.8, c.y - 0.5), egui::pos2(c.x + 4.8, c.y + 6.0));
            painter.rect_stroke(body, Rounding::same(1.5), stroke);
        }
        NavTab::Outputs => {
            // Speaker + pulsing audio waves
            let c = center;
            let body = Rect::from_center_size(egui::pos2(c.x - 4.5, c.y), Vec2::new(3.6, 5.2));
            painter.rect_filled(body, Rounding::same(1.0), color);
            painter.line_segment([egui::pos2(c.x - 2.6, c.y - 2.6), egui::pos2(c.x + 0.5, c.y - 5.2)], stroke);
            painter.line_segment([egui::pos2(c.x - 2.6, c.y + 2.6), egui::pos2(c.x + 0.5, c.y + 5.2)], stroke);
            painter.line_segment([egui::pos2(c.x + 0.5, c.y - 5.2), egui::pos2(c.x + 0.5, c.y + 5.2)], stroke);
            // Animated wave arcs
            let pulse = bounce * 1.8;
            painter.line_segment([egui::pos2(c.x + 3.2 + pulse * 0.4, c.y - 2.8), egui::pos2(c.x + 3.2 + pulse * 0.4, c.y + 2.8)], stroke);
            painter.line_segment([egui::pos2(c.x + 5.8 + pulse, c.y - 4.6), egui::pos2(c.x + 5.8 + pulse, c.y + 4.6)], stroke);
        }
        NavTab::AppMixer => {
            // 3 vertical mixer faders whose knobs smoothly slide up & down on click!
            let c = center;
            let xs = [-4.6_f32, 0.0_f32, 4.6_f32];
            let base_y = [-2.5_f32, 2.2_f32, -1.2_f32];
            let phase = (anim_t.clamp(0.0, 1.0) * std::f32::consts::TAU).sin();
            let shifts = [phase * 3.0, -phase * 3.2, phase * 2.4];
            for i in 0..3 {
                let x = c.x + xs[i];
                painter.line_segment(
                    [egui::pos2(x, c.y - 6.0), egui::pos2(x, c.y + 6.0)],
                    Stroke::new(1.3_f32, color),
                );
                let ky = (c.y + base_y[i] + shifts[i]).clamp(c.y - 4.5, c.y + 4.5);
                painter.circle_filled(egui::pos2(x, ky), 2.1, color);
            }
        }
        NavTab::DeviceBridge => {
            // Linked dual-node bridge with pulse
            let d = 4.2 + bounce * 1.2;
            painter.circle_stroke(egui::pos2(center.x - d, center.y), 2.5, stroke);
            painter.circle_stroke(egui::pos2(center.x + d, center.y), 2.5, stroke);
            painter.line_segment(
                [egui::pos2(center.x - d + 2.5, center.y), egui::pos2(center.x + d - 2.5, center.y)],
                stroke,
            );
        }
        NavTab::Settings => {
            // Crisp 8-tooth gear that rotates a silky 360 degrees on click!
            let angle = ease_out * std::f32::consts::TAU;
            painter.circle_stroke(center, 3.6, stroke);
            for i in 0..8 {
                let a = angle + (i as f32) * (std::f32::consts::TAU / 8.0);
                let (sa, ca) = a.sin_cos();
                let p1 = egui::pos2(center.x + ca * 4.2, center.y + sa * 4.2);
                let p2 = egui::pos2(center.x + ca * 6.8, center.y + sa * 6.8);
                painter.line_segment([p1, p2], Stroke::new(1.8_f32, color));
            }
        }
    }
}

fn paint_sidebar_logo(ui: &mut egui::Ui, pal: &ThemePalette) -> Rect {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(32.0, 32.0), Sense::hover());
    let c = rect.center();
    let r = rect.width() * 0.5;
    ui.painter().circle_filled(c, r, pal.accent);
    // Bar 1 (short), Bar 2 (tallest), Bar 3 (medium-tall)
    let bar_w = 3.2_f32;
    let bars = [
        (-6.2_f32, 9.0_f32),
        (0.0_f32, 18.0_f32),
        (6.2_f32, 13.5_f32),
    ];
    for (dx, h) in bars {
        let br = Rect::from_center_size(egui::pos2(c.x + dx, c.y), Vec2::new(bar_w, h));
        ui.painter().rect_filled(br, Rounding::same(bar_w * 0.5), Color32::WHITE);
    }
    rect
}

#[cfg(target_os = "linux")]
mod linux_native {
    use std::path::PathBuf;

    pub fn ensure_single_instance() -> bool {
        let dir = std::env::var("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| std::env::temp_dir());
        let pid_path = dir.join("sonicbridge.pid");
        if let Ok(existing) = std::fs::read_to_string(&pid_path) {
            if let Ok(pid) = existing.trim().parse::<u32>() {
                if pid != std::process::id() && PathBuf::from(format!("/proc/{pid}")).exists() {
                    if let Ok(cmd) = std::fs::read_to_string(format!("/proc/{pid}/comm")) {
                        if cmd.to_lowercase().contains("sonicbridge") {
                            return false;
                        }
                    }
                }
            }
        }
        let _ = std::fs::write(&pid_path, std::process::id().to_string());
        true
    }
}

fn db_path() -> PathBuf {
    #[cfg(target_os = "linux")]
    let dir = std::env::var("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
            PathBuf::from(home).join(".local").join("share")
        })
        .join("sonicbridge");
    #[cfg(target_os = "macos")]
    let dir = {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
        PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("SonicBridge")
    };
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    let dir = {
        let base = std::env::var("LOCALAPPDATA")
            .or_else(|_| std::env::var("HOME"))
            .unwrap_or_else(|_| ".".to_string());
        PathBuf::from(base).join("SonicBridge")
    };
    let _ = std::fs::create_dir_all(&dir);
    dir.join("sonicbridge.sqlite")
}

/// Elastic monochrome pill toggle switch (inspired by gooey-toggle stretch-and-settle physics).
fn apple_toggle(ui: &mut egui::Ui, on: &mut bool, pal: &ThemePalette) -> egui::Response {
    let desired_size = Vec2::new(46.0, 24.0);
    let (rect, mut response) = ui.allocate_exact_size(desired_size, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let how_on = ui.ctx().animate_bool_with_time(response.id, *on, 0.20);
    let hov = ui.ctx().animate_bool_with_time(response.id.with("thov"), response.hovered(), 0.14);
    if ui.is_rect_visible(rect) {
        let radius = rect.height() * 0.5;
        let off_bg = if pal.is_dark {
            Color32::from_rgba_unmultiplied(44, 45, 52, 220)
        } else {
            Color32::from_rgb(212, 214, 220)
        };
        let on_bg = pal.success;
        let bg = Color32::from_rgba_unmultiplied(
            (off_bg.r() as f32 + (on_bg.r() as f32 - off_bg.r() as f32) * how_on) as u8,
            (off_bg.g() as f32 + (on_bg.g() as f32 - off_bg.g() as f32) * how_on) as u8,
            (off_bg.b() as f32 + (on_bg.b() as f32 - off_bg.b() as f32) * how_on) as u8,
            if pal.is_glass { 225 } else { 255 },
        );
        ui.painter().rect_filled(rect, Rounding::same(radius), bg);
        let border_alpha = (28.0 + hov * 36.0 + how_on * 24.0) as u8;
        ui.painter().rect_stroke(
            rect,
            Rounding::same(radius),
            Stroke::new(
                1.0_f32,
                if pal.is_dark {
                    Color32::from_rgba_unmultiplied(255, 255, 255, border_alpha)
                } else {
                    Color32::from_rgba_unmultiplied(0, 0, 0, border_alpha)
                },
            ),
        );

        // Gooey horizontal stretch mid-flight (peaks at how_on == 0.5, settles to crisp circle)
        let stretch = (how_on * std::f32::consts::PI).sin() * 5.2;
        let thumb_d = rect.height() - 5.2;
        let thumb_w = thumb_d + stretch;
        let cx = egui::lerp((rect.left() + radius)..=(rect.right() - radius), how_on);
        let thumb_rect = Rect::from_center_size(egui::pos2(cx, rect.center().y), Vec2::new(thumb_w, thumb_d));

        let thumb_col = Color32::WHITE;
        ui.painter()
            .rect_filled(thumb_rect, Rounding::same(thumb_d * 0.5), thumb_col);
    }
    response
}

/// Elastic monochrome slider with luminous silver-to-white track fill, spring-scaled thumb,
/// and floating value pill badge on hover/drag.
fn studio_slider(
    ui: &mut egui::Ui,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    pal: &ThemePalette,
    width: f32,
    format_val: impl Fn(f32) -> String,
) -> egui::Response {
    studio_slider_metered(ui, value, range, pal, width, 0.0, format_val)
}

fn studio_slider_metered(
    ui: &mut egui::Ui,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    pal: &ThemePalette,
    width: f32,
    live_level: f32,
    format_val: impl Fn(f32) -> String,
) -> egui::Response {
    let desired = Vec2::new(width.max(88.0), 22.0);
    let (rect, mut resp) = ui.allocate_exact_size(desired, Sense::click_and_drag());
    let min_v = *range.start();
    let max_v = *range.end();
    let span = (max_v - min_v).max(1e-6);

    let pad = 8.0;
    let track_left = rect.left() + pad;
    let track_right = rect.right() - pad;
    let track_w = (track_right - track_left).max(1.0);

    if resp.dragged() || resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let frac = ((pos.x - track_left) / track_w).clamp(0.0, 1.0);
            let new_v = min_v + frac * span;
            if (new_v - *value).abs() > 1e-4 {
                *value = new_v;
                resp.mark_changed();
            }
        }
    }

    let active_t = ui.ctx().animate_bool_with_time(
        resp.id.with("sl_act"),
        resp.hovered() || resp.dragged(),
        0.16,
    );
    let drag_t = ui.ctx().animate_bool_with_time(
        resp.id.with("sl_drg"),
        resp.dragged(),
        0.14,
    );

    if ui.is_rect_visible(rect) {
        let frac = ((*value - min_v) / span).clamp(0.0, 1.0);
        let cy = rect.center().y;
        let track_h = 4.0 + active_t * 1.4;
        let track_rect = Rect::from_min_max(
            egui::pos2(track_left, cy - track_h * 0.5),
            egui::pos2(track_right, cy + track_h * 0.5),
        );
        let track_bg = if pal.is_dark {
            Color32::from_rgba_unmultiplied(255, 255, 255, 26)
        } else {
            Color32::from_rgba_unmultiplied(0, 0, 0, 24)
        };
        ui.painter()
            .rect_filled(track_rect, Rounding::same(track_h * 0.5), track_bg);

        let thumb_x = track_left + frac * track_w;
        let fill_rect = Rect::from_min_max(
            egui::pos2(track_left, cy - track_h * 0.5),
            egui::pos2(thumb_x.max(track_left + track_h), cy + track_h * 0.5),
        );
        // Subtle glow halo along active fill when hovering/dragging
        if active_t > 0.02 && pal.is_dark {
            ui.painter().rect_filled(
                fill_rect.expand(1.5),
                Rounding::same(track_h * 0.8),
                Color32::from_rgba_unmultiplied(255, 255, 255, (20.0 * active_t) as u8),
            );
        }
        // Base slider fill (slightly softer when live signal meter is active so the dancing wave pops!)
        let base_fill_col = if live_level > 0.015 {
            Color32::from_rgba_unmultiplied(pal.accent.r(), pal.accent.g(), pal.accent.b(), 125)
        } else {
            pal.accent
        };
        ui.painter()
            .rect_filled(fill_rect, Rounding::same(track_h * 0.5), base_fill_col);

        // Live real-time audio level meter pulsing back-and-forth along the active volume bar
        if live_level > 0.01 {
            let meter_frac = (live_level.clamp(0.0, 1.0) * frac).clamp(0.0, frac);
            let meter_x = track_left + meter_frac * track_w;
            if meter_x > track_left + 2.0 {
                let meter_rect = Rect::from_min_max(
                    egui::pos2(track_left, cy - track_h * 0.5),
                    egui::pos2(meter_x, cy + track_h * 0.5),
                );
                // Soft luminous cyan-white glow halo around active sound wave
                ui.painter().rect_filled(
                    meter_rect.expand(1.6),
                    Rounding::same(track_h * 0.8),
                    Color32::from_rgba_unmultiplied(80, 210, 255, (72.0 * live_level.clamp(0.2, 1.0)) as u8),
                );
                // Crisp bright cyan-emerald live peak bar
                ui.painter().rect_filled(
                    meter_rect,
                    Rounding::same(track_h * 0.5),
                    Color32::from_rgb(72, 224, 255),
                );
                // Leading bright peak tip dot
                ui.painter().circle_filled(
                    egui::pos2(meter_x, cy),
                    track_h * 0.55,
                    Color32::from_rgba_unmultiplied(235, 252, 255, 230),
                );
            }
        }

        // Crisp circular thumb that lifts smoothly on hover/drag
        let thumb_r = 6.2 + active_t * 1.2 + drag_t * 1.0;
        let thumb_center = egui::pos2(thumb_x, cy);
        ui.painter().circle_filled(
            egui::pos2(thumb_center.x, thumb_center.y + 1.2),
            thumb_r + 1.0,
            Color32::from_rgba_unmultiplied(0, 0, 0, if pal.is_dark { 115 } else { 42 }),
        );
        ui.painter().circle_filled(
            thumb_center,
            thumb_r,
            if pal.is_dark { Color32::WHITE } else { pal.accent },
        );
        ui.painter().circle_stroke(
            thumb_center,
            thumb_r,
            Stroke::new(
                1.0_f32,
                if pal.is_dark {
                    Color32::from_rgba_unmultiplied(0, 0, 0, 60)
                } else {
                    Color32::from_rgba_unmultiplied(255, 255, 255, 180)
                },
            ),
        );

        // Floating pill value badge above thumb when hovering or dragging (Elastic Slider Bar signature)
        if active_t > 0.05 {
            let label_txt = format_val(*value);
            let font = egui::FontId::proportional(11.0);
            let galley = ui.painter().layout_no_wrap(label_txt, font, pal.accent_fg);
            let pad_x = 7.0;
            let badge_w = galley.size().x + pad_x * 2.0;
            let badge_h = 20.0;
            let lift = 18.0 + active_t * 5.0;
            let badge_center = egui::pos2(
                thumb_x.clamp(rect.left() + badge_w * 0.5, rect.right() - badge_w * 0.5),
                cy - lift,
            );
            let badge_rect = Rect::from_center_size(badge_center, Vec2::new(badge_w, badge_h));
            let fg_painter = ui.ctx().layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("slider_badge"),
            ));
            let a = (245.0 * active_t) as u8;
            let bg_c = Color32::from_rgba_unmultiplied(pal.accent.r(), pal.accent.g(), pal.accent.b(), a);
            let txt_c = Color32::from_rgba_unmultiplied(pal.accent_fg.r(), pal.accent_fg.g(), pal.accent_fg.b(), a);
            fg_painter.rect_filled(badge_rect, Rounding::same(6.0), bg_c);
            fg_painter.galley(
                egui::pos2(badge_rect.center().x - galley.size().x * 0.5, badge_rect.center().y - galley.size().y * 0.5),
                galley,
                txt_c,
            );
        }
    }
    resp
}

/// Layered architectural studio card with soft drop shadow, top-edge metallic specular catchlight,
/// and restrained pointer-proximity rim sheen on hover.
fn studio_card(ui: &mut egui::Ui, pal: &ThemePalette, add_contents: impl FnOnce(&mut egui::Ui)) {
    let frame = egui::Frame::none()
        .fill(pal.card_bg)
        .stroke(Stroke::new(1.0_f32, pal.card_border))
        .rounding(Rounding::same(14.0))
        .inner_margin(Margin::symmetric(18.0, 14.0));
    let resp = frame.show(ui, add_contents);
    let r = resp.response.rect;
    let hovered = ui.rect_contains_pointer(r);
    let hov_t = ui.ctx().animate_bool_with_time(resp.response.id.with("card_hov"), hovered, 0.22);

    // Subtle elevation shadow beneath card
    if pal.is_dark {
        let shadow_rect = Rect::from_min_max(
            egui::pos2(r.left() + 6.0, r.bottom() - 1.0),
            egui::pos2(r.right() - 6.0, r.bottom() + 4.5),
        );
        ui.painter().rect_filled(
            shadow_rect,
            Rounding::same(6.0),
            Color32::from_rgba_unmultiplied(0, 0, 0, (48.0 + hov_t * 28.0) as u8),
        );
    }

    // Architectural top-edge metallic specular hairline
    let top_alpha = if pal.is_glass {
        pal.glass_highlight.a()
    } else if pal.is_dark {
        (34.0 + hov_t * 36.0) as u8
    } else {
        200
    };
    ui.painter().line_segment(
        [
            egui::pos2(r.left() + 14.0, r.top() + 0.5),
            egui::pos2(r.right() - 14.0, r.top() + 0.5),
        ],
        Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(255, 255, 255, top_alpha),
        ),
    );

    // Pointer-proximity metallic rim spotlight (restrained silver catchlight along hovered border)
    if hov_t > 0.02 {
        if let Some(ptr) = ui.ctx().pointer_hover_pos() {
            let cx = ptr.x.clamp(r.left() + 28.0, r.right() - 28.0);
            let span = (r.width() * 0.24).clamp(48.0, 130.0);
            let x0 = (cx - span * 0.5).max(r.left() + 12.0);
            let x1 = (cx + span * 0.5).min(r.right() - 12.0);
            let rim_col = if pal.is_dark {
                Color32::from_rgba_unmultiplied(255, 255, 255, (92.0 * hov_t) as u8)
            } else {
                Color32::from_rgba_unmultiplied(20, 20, 24, (45.0 * hov_t) as u8)
            };
            ui.painter().line_segment(
                [egui::pos2(x0, r.top() + 0.6), egui::pos2(x1, r.top() + 0.6)],
                Stroke::new(1.3_f32, rim_col),
            );
            // Very subtle luminous border lift
            ui.painter().rect_stroke(
                r,
                Rounding::same(14.0),
                Stroke::new(
                    1.0_f32,
                    if pal.is_dark {
                        Color32::from_rgba_unmultiplied(255, 255, 255, (28.0 * hov_t) as u8)
                    } else {
                        Color32::from_rgba_unmultiplied(0, 0, 0, (18.0 * hov_t) as u8)
                    },
                ),
            );
        }
    }
}

/// Fluid translucent tab indicator pill with crisp left accent bar (keeps every animated nav icon razor-sharp!).
fn draw_pill_overlay(painter: &egui::Painter, pill: Rect, pal: &ThemePalette) {
    let rounding = Rounding::same(pill.height() * 0.48);
    if pal.is_glass {
        painter.rect_filled(
            pill,
            rounding,
            Color32::from_rgba_unmultiplied(130, 205, 255, 34),
        );
        painter.rect_stroke(pill, rounding, Stroke::new(1.15_f32, pal.glass_highlight));
    } else {
        painter.rect_filled(pill, rounding, pal.accent_soft);
        painter.rect_stroke(
            pill,
            rounding,
            Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(pal.accent.r(), pal.accent.g(), pal.accent.b(), 72),
            ),
        );
        let bar = Rect::from_min_size(
            egui::pos2(pill.left() + 5.0, pill.top() + 9.0),
            Vec2::new(3.0, (pill.height() - 18.0).max(8.0)),
        );
        painter.rect_filled(bar, Rounding::same(2.0), pal.accent);
    }
}

/// Zero-overlap wrapped settings toggle row (never overlaps the toggle at any window width).
fn setting_toggle_row(
    ui: &mut egui::Ui,
    pal: &ThemePalette,
    title: &str,
    desc: &str,
    value: &mut bool,
) -> bool {
    let mut changed = false;
    let row_w = (ui.available_width() - 68.0).max(160.0);
    ui.horizontal(|ui| {
        ui.allocate_ui(Vec2::new(row_w, 0.0), |ui| {
            ui.vertical(|ui| {
                ui.label(egui::RichText::new(title).size(14.0).strong());
                ui.add(
                    egui::Label::new(egui::RichText::new(desc).size(12.0).color(pal.text_secondary))
                        .wrap(),
                );
            });
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if apple_toggle(ui, value, pal).changed() {
                changed = true;
            }
        });
    });
    changed
}

/// Draws a crisp animated circular refresh icon (rotates smoothly when refreshing).
fn paint_refresh_icon(painter: &egui::Painter, center: egui::Pos2, color: Color32, spin_t: f32) {
    let angle_offset = (1.0 - (1.0 - spin_t.clamp(0.0, 1.0)).powi(3)) * std::f32::consts::TAU;
    let r = 6.0_f32;
    let steps = 14usize;
    let arc_span = std::f32::consts::TAU * 0.78;
    for i in 0..steps {
        let a0 = angle_offset + (i as f32 / steps as f32) * arc_span;
        let a1 = angle_offset + ((i + 1) as f32 / steps as f32) * arc_span;
        let p0 = egui::pos2(center.x + a0.cos() * r, center.y + a0.sin() * r);
        let p1 = egui::pos2(center.x + a1.cos() * r, center.y + a1.sin() * r);
        painter.line_segment([p0, p1], Stroke::new(1.6_f32, color));
    }
    let tip_a = angle_offset + arc_span;
    let tip = egui::pos2(center.x + tip_a.cos() * r, center.y + tip_a.sin() * r);
    painter.circle_filled(tip, 1.6, color);
}

/// 1.35-second native-Hz motion-graphics boot animation:
/// 3 audio bars fly in from 3 different angles with motion-blur trails, collide into the
/// glowing SonicBridge circle logo, and dissolve smoothly into the assembling Home screen.
/// Draws a crisp anti-aliased rotated rounded capsule (audio bar) with zero ghost trails.
fn paint_rotated_bar(
    painter: &egui::Painter,
    center: egui::Pos2,
    width: f32,
    height: f32,
    angle_rad: f32,
    color: Color32,
) {
    let half_span = ((height - width) * 0.5).max(0.5);
    let (sin_a, cos_a) = angle_rad.sin_cos();
    let dx = -sin_a * half_span;
    let dy = cos_a * half_span;
    let p0 = egui::pos2(center.x - dx, center.y - dy);
    let p1 = egui::pos2(center.x + dx, center.y + dy);
    painter.line_segment([p0, p1], Stroke::new(width, color));
    painter.circle_filled(p0, width * 0.5, color);
    painter.circle_filled(p1, width * 0.5, color);
}

/// Seamless top-left convergence startup animation (exact 3-corner sweeping trajectories):
/// - Bar 1 (short): starts at bottom-left corner, sweeps right-and-up across the lower-center,
///   then curves cleanly into the left bar of the top-left SonicBridge logo.
/// - Bar 2 (tallest): starts at bottom-right corner, sweeps diagonally up-left across the center,
///   locking cleanly into the middle bar of the top-left logo.
/// - Bar 3 (medium-tall): starts at top-right corner, sweeps down-and-left in a graceful S-curve
///   across the window, then rises cleanly into the right bar of the top-left logo.
/// Right as all three bars lock into the top-left corner, the blue circular emblem blooms directly
/// behind them and the dark veil lifts smoothly into the live Home screen.
fn paint_boot_animation(
    ctx: &egui::Context,
    elapsed: f32,
    pal: &ThemePalette,
    target_logo_rect: Option<Rect>,
) {
    let screen = ctx.screen_rect();
    let logo_rect = target_logo_rect.unwrap_or_else(|| {
        Rect::from_center_size(
            egui::pos2(screen.left() + 32.0, screen.top() + 38.0),
            Vec2::splat(32.0),
        )
    });
    let logo_center = logo_rect.center();
    let target_radius = logo_rect.width() * 0.5;

    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::new("boot_overlay"),
    ));

    // Dark studio veil holds while the 3 curvy lines glide across the full window and converge, then lifts cleanly
    let veil_alpha = if elapsed < 1.32 {
        1.0_f32
    } else {
        let vt = ((elapsed - 1.32) / 0.48).clamp(0.0, 1.0);
        1.0 - (vt * vt * (3.0 - 2.0 * vt))
    };
    if veil_alpha > 0.005 {
        let bg = if pal.is_dark {
            Color32::from_rgba_unmultiplied(10, 12, 18, (254.0 * veil_alpha) as u8)
        } else {
            Color32::from_rgba_unmultiplied(242, 244, 248, (254.0 * veil_alpha) as u8)
        };
        painter.rect_filled(screen, Rounding::ZERO, bg);
    }

    // Circular blue emblem blooms right behind the 3 straight bars as they lock into the top-left logo
    let disc_t = ((elapsed - 1.08) / 0.30).clamp(0.0, 1.0);
    let disc_ease = 1.0 - (1.0 - disc_t).powi(3);

    if elapsed > 1.18 && elapsed < 1.72 {
        let ht = ((elapsed - 1.18) / 0.54).clamp(0.0, 1.0);
        let halo_r = target_radius + ht * 24.0;
        let halo_a = ((1.0 - ht).powi(2) * 92.0) as u8;
        painter.circle_stroke(
            logo_center,
            halo_r,
            Stroke::new(
                1.6_f32,
                Color32::from_rgba_unmultiplied(pal.accent.r(), pal.accent.g(), pal.accent.b(), halo_a),
            ),
        );
    }

    let logo_hand_off = if elapsed < 1.66 {
        1.0_f32
    } else {
        1.0 - ((elapsed - 1.66) / 0.18).clamp(0.0, 1.0)
    };

    if disc_ease > 0.01 && logo_hand_off > 0.01 {
        let cur_r = target_radius * disc_ease;
        painter.circle_filled(
            logo_center,
            cur_r,
            Color32::from_rgba_unmultiplied(
                pal.accent.r(),
                pal.accent.g(),
                pal.accent.b(),
                (255.0 * disc_ease * logo_hand_off) as u8,
            ),
        );
    }

    // Global travel progress (0.04s..1.34s)
    let t = ((elapsed - 0.04) / 1.30).clamp(0.0, 1.0);
    // Smooth ease-in-out cubic so each ribbon accelerates gracefully across the window and brakes into the logo
    let u_head = if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) * 0.5
    };
    // Morph factor: 0.0 = flowing curvy ribbon gliding across the window, 1.0 = exact straight vertical bar in logo
    let morph_raw = ((t - 0.66) / 0.34).clamp(0.0, 1.0);
    let morph = morph_raw * morph_raw * (3.0 - 2.0 * morph_raw);

    let w = screen.width();
    let h = screen.height();
    let fade_in = (elapsed / 0.14).clamp(0.0, 1.0);
    let base_alpha = fade_in * logo_hand_off;

    let cubic_pt = |p0: egui::Pos2, c1: egui::Pos2, c2: egui::Pos2, p3: egui::Pos2, u: f32| -> egui::Pos2 {
        let m = 1.0 - u;
        let x = m.powi(3) * p0.x + 3.0 * m.powi(2) * u * c1.x + 3.0 * m * u.powi(2) * c2.x + u.powi(3) * p3.x;
        let y = m.powi(3) * p0.y + 3.0 * m.powi(2) * u * c1.y + 3.0 * m * u.powi(2) * c2.y + u.powi(3) * p3.y;
        egui::pos2(x, y)
    };

    // Three wide, window-spanning curvy paths launching from Bottom-Left, Bottom-Right, and Top-Right.
    // Each glides gracefully across the full window (never spinning in the center) before morphing into
    // its straight vertical bar inside the top-left SonicBridge logo.
    let paths = [
        // 1. Bottom-Left -> sweeps wide across lower-right & upper-center -> Left bar (-6.2, h=9.0)
        ((0.04_f32, 0.94_f32), (0.78_f32, 0.86_f32), (0.46_f32, 0.14_f32), -6.2_f32, 9.0_f32, 0.0_f32),
        // 2. Bottom-Right -> sweeps wide across lower-left & mid-right -> Tall middle bar (0.0, h=18.0)
        ((0.96_f32, 0.94_f32), (0.16_f32, 0.74_f32), (0.62_f32, 0.22_f32), 0.0_f32, 18.0_f32, 2.1_f32),
        // 3. Top-Right -> sweeps wide across lower-center & mid-left -> Right bar (+6.2, h=13.5)
        ((0.96_f32, 0.08_f32), (0.64_f32, 0.90_f32), (0.14_f32, 0.44_f32), 6.2_f32, 13.5_f32, 4.2_f32),
    ];

    const SEGMENTS: usize = 24;
    // Trail length along the curve swells while gliding across the window, then tightens as it morphs into a straight bar
    let trail_span = 0.24 * (1.0 - morph) * (0.35 + 0.65 * (t * std::f32::consts::PI).sin().max(0.0));
    let ribbon_w = 3.2_f32 + (1.0 - morph) * 2.8;

    for (p0f, c1f, c2f, final_dx, final_h, phase) in paths {
        let p0 = egui::pos2(screen.left() + w * p0f.0, screen.top() + h * p0f.1);
        let c1 = egui::pos2(screen.left() + w * c1f.0, screen.top() + h * c1f.1);
        let c2 = egui::pos2(screen.left() + w * c2f.0, screen.top() + h * c2f.1);
        let p3 = egui::pos2(logo_center.x + final_dx, logo_center.y);

        let mut pts = Vec::with_capacity(SEGMENTS + 1);
        for i in 0..=SEGMENTS {
            let s = i as f32 / SEGMENTS as f32; // 0.0 = tail, 1.0 = leading tip
            let us = (u_head - (1.0 - s) * trail_span).clamp(0.0, 1.0);
            let base_pt = cubic_pt(p0, c1, c2, p3, us);
            // Gentle organic sine ripple perpendicular to travel while hovering across the window
            let ripple = ((s * 2.0 * std::f32::consts::PI) - elapsed * 5.2 + phase).sin()
                * (12.0 * (1.0 - morph) * (s * std::f32::consts::PI).sin());
            let curve_pt = egui::pos2(base_pt.x + ripple * 0.65, base_pt.y + ripple);

            // Final straight vertical bar at top-left logo_center
            let bar_pt = egui::pos2(
                logo_center.x + final_dx,
                logo_center.y - final_h * 0.5 + s * final_h,
            );

            // Smooth morph from wide curvy gliding ribbon into crisp straight vertical bar
            pts.push(egui::pos2(
                curve_pt.x * (1.0 - morph) + bar_pt.x * morph,
                curve_pt.y * (1.0 - morph) + bar_pt.y * morph,
            ));
        }

        // Luminous blue aura behind each gliding curvy ribbon
        let glow_strength = (1.0 - morph) * base_alpha;
        if glow_strength > 0.02 {
            for i in 0..SEGMENTS {
                let s = (i as f32 + 0.5) / SEGMENTS as f32;
                let taper = 0.30 + 0.70 * s;
                let a = (glow_strength * 72.0 * taper) as u8;
                painter.line_segment(
                    [pts[i], pts[i + 1]],
                    Stroke::new(
                        (ribbon_w + 6.0) * taper,
                        Color32::from_rgba_unmultiplied(pal.accent.r(), pal.accent.g(), pal.accent.b(), a),
                    ),
                );
            }
        }

        // Crisp white ribbon morphing into straight logo bar
        for i in 0..SEGMENTS {
            let s = (i as f32 + 0.5) / SEGMENTS as f32;
            let taper = (0.35 + 0.65 * s) * (1.0 - morph) + 1.0 * morph;
            let a = (base_alpha * taper * 255.0) as u8;
            painter.line_segment(
                [pts[i], pts[i + 1]],
                Stroke::new(ribbon_w * taper, Color32::from_rgba_unmultiplied(255, 255, 255, a)),
            );
        }

        // Crisp rounded endcaps once morphed into straight bars
        if morph > 0.84 {
            let cap_a = (((morph - 0.84) / 0.16) * base_alpha * 255.0) as u8;
            let bar_rect = Rect::from_center_size(
                egui::pos2(logo_center.x + final_dx, logo_center.y),
                Vec2::new(3.2, final_h),
            );
            painter.rect_filled(
                bar_rect,
                Rounding::same(1.6),
                Color32::from_rgba_unmultiplied(255, 255, 255, cap_a),
            );
        }
    }
}

fn refresh_action_button(
    ui: &mut egui::Ui,
    pal: &ThemePalette,
    label: &str,
    busy_label: &str,
    elapsed_secs: f32,
    width: f32,
) -> bool {
    let spinning = elapsed_secs < 0.65;
    let spin_t = if spinning { elapsed_secs / 0.65 } else { 1.0 };
    let (btn_r, btn_resp) = ui.allocate_exact_size(Vec2::new(width, 32.0), Sense::click());
    let bg = if btn_resp.hovered() {
        pal.accent_soft
    } else {
        pal.card_bg
    };
    ui.painter().rect_filled(btn_r, Rounding::same(9.0), bg);
    ui.painter()
        .rect_stroke(btn_r, Rounding::same(9.0), Stroke::new(1.0_f32, pal.card_border));
    paint_refresh_icon(
        ui.painter(),
        egui::pos2(btn_r.left() + 18.0, btn_r.center().y),
        if spinning { pal.accent } else { pal.text_primary },
        spin_t,
    );
    ui.painter().text(
        egui::pos2(btn_r.left() + 34.0, btn_r.center().y),
        egui::Align2::LEFT_CENTER,
        if spinning { busy_label } else { label },
        egui::FontId::proportional(13.0),
        pal.text_primary,
    );
    btn_resp.clicked()
}
fn section_footer_hint(ui: &mut egui::Ui, pal: &ThemePalette, text: &str) {
    ui.add_space(16.0);
    egui::Frame::none()
        .fill(if pal.is_glass { pal.card_bg } else { pal.accent_soft })
        .stroke(Stroke::new(1.0_f32, pal.card_border))
        .rounding(Rounding::same(12.0))
        .inner_margin(Margin::symmetric(14.0, 10.0))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(egui::RichText::new(text).size(12.5).color(pal.text_secondary));
        });
}

struct SonicBridgeApp {
    engine: Arc<AudioEngine>,
    tab: NavTab,
    settings_sub: SettingsSubTab,
    theme: AppTheme,
    devices: Vec<AudioDeviceInfo>,
    sessions: Vec<AppAudioSession>,
    diagnostics: EngineDiagnostics,
    prefs: AppPreferences,
    spatial: SpatialMixerConfig,
    peer_ip: String,
    peer_pin: String,
    expanded_eq: Option<String>,
    engine_toast: Option<(String, Instant)>,
    last_poll: Instant,
    // Closed-form 4-edge liquid-droplet springs (refresh-rate independent: 60/100/144/200/240 Hz!)
    main_pill: RectSpring,
    settings_pill: RectSpring,
    settings_panel_w: EdgeSpring,
    last_frame_time: Instant,
    tab_switch_time: Instant,
    settings_spin_time: Instant,
    boot_started: Option<Instant>,
    smooth_peaks: std::collections::HashMap<String, f32>,
    home_refresh_time: Instant,
    outputs_refresh_time: Instant,
    mixer_refresh_time: Instant,
    hw_refresh_time: Instant,
    engine_restart_time: Instant,
    // Zero-lag async GPU Liquid Glass & monochrome studio backdrop state
    glass_gpu: Arc<Mutex<LiquidGlassGpu>>,
    studio_backdrop: Arc<Mutex<StudioBackdropGpu>>,
    pointer_smooth: [f32; 2],
    start_time: Instant,
    sidebar_logo_rect: Option<Rect>,
    capturer: Arc<AsyncBackdropCapturer>,
    hwnd_shared: Arc<AtomicIsize>,
    #[cfg(target_os = "windows")]
    _tray: Option<tray_icon::TrayIcon>,
    applied_titlebar_theme: Option<(AppTheme, bool)>,
    applied_text_style: String,
    start_minimized: bool,
    #[cfg(target_os = "linux")]
    hw_cap: audio_engine::linux_hardware::MotherboardAudioCapability,
    #[cfg(target_os = "linux")]
    retask_selected_nid: Option<String>,
    #[cfg(target_os = "linux")]
    retask_busy: Arc<AtomicBool>,
    #[cfg(target_os = "linux")]
    retask_status: Arc<Mutex<Option<Result<String, String>>>>,
    #[cfg(target_os = "linux")]
    retask_done: Arc<AtomicBool>,
    #[cfg(target_os = "linux")]
    linux_env: audio_engine::linux_env::LinuxAudioEnvironment,
    #[cfg(target_os = "macos")]
    macos_status: audio_engine::macos_coreaudio::MacOsAudioStatus,
}

impl SonicBridgeApp {
    fn new(engine: Arc<AudioEngine>, start_minimized: bool) -> Self {
        let devices = engine.refresh_devices();
        let sessions = engine.refresh_sessions();
        let diagnostics = engine.diagnostics();
        let prefs = engine.get_preferences();
        let bridge = engine.get_bridge_status();
        let theme = AppTheme::from_str(&prefs.theme);

        let glass_gpu = Arc::new(Mutex::new(LiquidGlassGpu::default()));
        let capturer = AsyncBackdropCapturer::spawn(Arc::clone(&glass_gpu));
        let hwnd_shared = Arc::new(AtomicIsize::new(0));

        #[cfg(target_os = "windows")]
        let tray = win_native::start_tray_with_background_listener(
            Arc::clone(&hwnd_shared),
            Arc::clone(&engine),
        );

        Self {
            engine,
            tab: NavTab::Home,
            settings_sub: SettingsSubTab::General,
            theme,
            devices,
            sessions,
            diagnostics,
            prefs,
            spatial: bridge.spatial,
            peer_ip: String::new(),
            peer_pin: String::new(),
            expanded_eq: None,
            engine_toast: None,
            last_poll: Instant::now(),
            main_pill: RectSpring::default(),
            settings_pill: RectSpring::default(),
            settings_panel_w: EdgeSpring::at(0.0),
            last_frame_time: Instant::now(),
            tab_switch_time: Instant::now(),
            settings_spin_time: Instant::now() - Duration::from_secs(2),
            boot_started: if start_minimized { Some(Instant::now() - Duration::from_secs(5)) } else { None },
            smooth_peaks: std::collections::HashMap::new(),
            home_refresh_time: Instant::now() - Duration::from_secs(5),
            outputs_refresh_time: Instant::now() - Duration::from_secs(5),
            mixer_refresh_time: Instant::now() - Duration::from_secs(5),
            hw_refresh_time: Instant::now() - Duration::from_secs(5),
            engine_restart_time: Instant::now() - Duration::from_secs(5),
            glass_gpu,
            studio_backdrop: Arc::new(Mutex::new(StudioBackdropGpu::default())),
            pointer_smooth: [0.58, 0.36],
            start_time: Instant::now(),
            sidebar_logo_rect: None,
            capturer,
            hwnd_shared,
            #[cfg(target_os = "windows")]
            _tray: tray,
            applied_titlebar_theme: None,
            applied_text_style: String::new(),
            start_minimized,
            #[cfg(target_os = "linux")]
            hw_cap: audio_engine::linux_hardware::detect_motherboard_audio_capability(),
            #[cfg(target_os = "linux")]
            retask_selected_nid: audio_engine::linux_hardware::detect_motherboard_audio_capability()
                .rear_jacks
                .into_iter()
                .find(|j| j.retasked_to_headphone)
                .map(|j| j.nid),
            #[cfg(target_os = "linux")]
            retask_busy: Arc::new(AtomicBool::new(false)),
            #[cfg(target_os = "linux")]
            retask_status: Arc::new(Mutex::new(None)),
            #[cfg(target_os = "linux")]
            retask_done: Arc::new(AtomicBool::new(false)),
            #[cfg(target_os = "linux")]
            linux_env: audio_engine::linux_env::detect_linux_environment(),
            #[cfg(target_os = "macos")]
            macos_status: audio_engine::macos_coreaudio::inspect_macos_audio_status(),
        }
    }

    fn refresh_live(&mut self) {
        self.devices = self.engine.refresh_devices();
        self.diagnostics = self.engine.diagnostics();
        #[cfg(target_os = "macos")]
        {
            self.macos_status = audio_engine::macos_coreaudio::inspect_macos_audio_status();
        }
    }

    fn refresh_all(&mut self) {
        self.devices = self.engine.refresh_devices();
        self.sessions = self.engine.refresh_sessions();
        self.diagnostics = self.engine.diagnostics();
        self.prefs = self.engine.get_preferences();
    }

    fn switch_tab(&mut self, next: NavTab) {
        if next == NavTab::Settings {
            self.settings_spin_time = Instant::now();
        }
        if self.tab != next {
            // When leaving Settings to a main tab (Home / Outputs / App Mixer), jump the shaded pill
            // directly from the active Settings sub-item (General / Appearance / Audio Engine)!
            if self.tab == NavTab::Settings && next != NavTab::Settings && self.settings_pill.initialized {
                self.main_pill.jump_from(self.settings_pill.rect());
            } else if self.tab != NavTab::Settings && next == NavTab::Settings && self.main_pill.initialized {
                self.settings_pill.jump_from(self.main_pill.rect());
            }
            self.tab = next;
            self.tab_switch_time = Instant::now();
            if next == NavTab::AppMixer {
                self.sessions = self.engine.refresh_sessions();
            }
        } else {
            self.tab_switch_time = Instant::now();
        }
    }

    fn apply_egui_visuals(&self, ctx: &egui::Context, pal: &ThemePalette) {
        let mut visuals = if pal.is_dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        visuals.panel_fill = pal.bg;
        visuals.window_fill = pal.card_bg;
        visuals.override_text_color = Some(pal.text_primary);
        visuals.selection.bg_fill = pal.accent_soft;
        visuals.selection.stroke = Stroke::new(1.0_f32, pal.accent);
        visuals.widgets.noninteractive.bg_fill = pal.card_bg;
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, pal.card_border);
        visuals.widgets.inactive.bg_fill = if pal.is_dark {
            Color32::from_rgba_unmultiplied(255, 255, 255, 16)
        } else {
            Color32::from_rgba_unmultiplied(0, 0, 0, 10)
        };
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, pal.card_border);
        visuals.widgets.inactive.rounding = Rounding::same(9.0);
        visuals.widgets.hovered.bg_fill = if pal.is_dark {
            Color32::from_rgba_unmultiplied(255, 255, 255, 28)
        } else {
            Color32::from_rgba_unmultiplied(0, 0, 0, 18)
        };
        visuals.widgets.hovered.bg_stroke = Stroke::new(
            1.0_f32,
            if pal.is_dark {
                Color32::from_rgba_unmultiplied(255, 255, 255, 62)
            } else {
                Color32::from_rgba_unmultiplied(0, 0, 0, 46)
            },
        );
        visuals.widgets.hovered.rounding = Rounding::same(9.0);
        visuals.widgets.active.bg_fill = pal.accent_soft;
        visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, pal.accent);
        visuals.widgets.active.rounding = Rounding::same(9.0);
        ctx.set_visuals(visuals);
        ctx.style_mut(|st| {
            st.interaction.selectable_labels = false;
        });
    }
}

impl eframe::App for SonicBridgeApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        let p = self.theme.palette(&self.prefs.liquid_glass, self.prefs.transparency_effect, self.prefs.custom_accent_rgb, self.prefs.custom_dark_base, &self.prefs.text_style);
        if p.is_glass {
            [0.03, 0.03, 0.04, 1.0]
        } else if self.prefs.transparency_effect {
            [0.0, 0.0, 0.0, 0.0]
        } else if p.is_dark {
            [0.025, 0.026, 0.030, 1.0]
        } else {
            [0.945, 0.948, 0.956, 1.0]
        }
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let focused = ctx.input(|i| i.focused);
        let pointer_in = ctx.input(|i| i.pointer.has_pointer());

        #[cfg(target_os = "windows")]
        if let Ok(hwnd) = raw_window_handle_hwnd(frame) {
            if self.hwnd_shared.load(Ordering::Relaxed) == 0 {
                self.hwnd_shared.store(hwnd, Ordering::Relaxed);
                self.capturer.hwnd.store(hwnd, Ordering::Relaxed);
            }
            if self.start_minimized {
                self.start_minimized = false;
                win_native::hide_window(hwnd);
            }
            let desired = (self.theme, self.prefs.transparency_effect);
            if self.applied_titlebar_theme != Some(desired) {
                win_native::apply_win11_backdrop(hwnd, self.theme, self.prefs.transparency_effect);
                self.applied_titlebar_theme = Some(desired);
            }
        }
        self.capturer
            .active
            .store(self.theme == AppTheme::LiquidGlass, Ordering::Relaxed);
        let should_pause =
            self.prefs.liquid_glass.freeze_when_unfocused && !focused && !pointer_in;
        self.capturer.paused.store(should_pause, Ordering::Relaxed);
        self.capturer
            .screen_share_safe
            .store(self.prefs.liquid_glass.screen_share_safe, Ordering::Relaxed);
        let _ = (frame, focused, pointer_in);

        // Minimize cleanly to Windows System Tray when user clicks X (Win32 SW_HIDE so tray thread can SW_SHOW!)
        if self.prefs.minimize_to_tray && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            #[cfg(target_os = "windows")]
            win_native::hide_window(self.hwnd_shared.load(Ordering::Relaxed));
            #[cfg(target_os = "linux")]
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }

        let now = Instant::now();
        let dt = now.duration_since(self.last_frame_time).as_secs_f32();
        self.last_frame_time = now;

        if self.last_poll.elapsed() >= Duration::from_millis(900) {
            self.refresh_live();
            self.last_poll = Instant::now();
        }

        // Update smooth real-time audio peak meters for live volume slider activity bars
        let mut any_meter_active = false;
        let raw_peaks = self.engine.live_peak_levels();
        let attack = 1.0 - (-26.0 * dt.clamp(0.0, 0.05)).exp();
        let decay = 1.0 - (-8.5 * dt.clamp(0.0, 0.05)).exp();
        for dev in &self.devices {
            let target = if dev.connected && dev.enabled && !dev.dsp.muted {
                raw_peaks.get(&dev.id).copied().unwrap_or(0.0)
            } else {
                0.0
            };
            let cur = self.smooth_peaks.entry(dev.id.clone()).or_insert(0.0);
            let k = if target > *cur { attack } else { decay };
            *cur += (target - *cur) * k;
            if *cur < 0.004 {
                *cur = 0.0;
            }
            if *cur > 0.005 || target > 0.01 {
                any_meter_active = true;
            }
        }

        let pal = self.theme.palette(&self.prefs.liquid_glass, self.prefs.transparency_effect, self.prefs.custom_accent_rgb, self.prefs.custom_dark_base, &self.prefs.text_style);
        if self.applied_text_style != self.prefs.text_style {
            apply_text_style_to_ctx(ctx, &self.prefs.text_style);
            self.applied_text_style = self.prefs.text_style.clone();
        }
        self.apply_egui_visuals(ctx, &pal);

        let mut animating = any_meter_active;

        // Paint live GPU Liquid Glass shader behind the ENTIRE window using the current spring pill lenses!
        if self.theme == AppTheme::LiquidGlass {
            let screen_rect = ctx.screen_rect();
            let ppp = ctx.pixels_per_point();
            let w_px = screen_rect.width() * ppp;
            let h_px = screen_rect.height() * ppp;

            let to_lens = |sp: &RectSpring, active: bool| -> [f32; 4] {
                if !active || !sp.initialized {
                    return [0.0; 4];
                }
                let r = sp.rect();
                [r.left() * ppp, r.top() * ppp, r.width() * ppp, r.height() * ppp]
            };
            let lens0 = to_lens(&self.main_pill, true);
            let lens1 = to_lens(&self.settings_pill, self.tab == NavTab::Settings);

            #[cfg(target_os = "windows")]
            let win_rect = glass_shader::get_live_window_rect(self.hwnd_shared.load(Ordering::Relaxed));
            #[cfg(not(target_os = "windows"))]
            let win_rect = {
                let (sw, sh) = {
                    let g = self.glass_gpu.lock();
                    (g.backdrop.screen_w.max(w_px), g.backdrop.screen_h.max(h_px))
                };
                ctx.input(|i| i.viewport().outer_rect)
                    .map(|r| [r.min.x * ppp, r.min.y * ppp, w_px, h_px])
                    .unwrap_or([(sw - w_px) * 0.5, (sh - h_px) * 0.5, w_px, h_px])
            };

            let gpu = Arc::clone(&self.glass_gpu);
            let lg_cfg = self.prefs.liquid_glass.clone();
            let cb = egui::PaintCallback {
                rect: screen_rect,
                callback: Arc::new(egui_glow::CallbackFn::new(move |_info, painter| {
                    gpu.lock().paint(painter.gl(), w_px, h_px, win_rect, &lg_cfg, lens0, lens1);
                })),
            };
            ctx.layer_painter(egui::LayerId::background()).add(cb);
            if !self.capturer.paused.load(Ordering::Relaxed) {
                animating = true;
            }
        } else {
            // Paint hardware-accelerated monochrome studio backdrop (matte obsidian, radial dome, brushed sheen, micro-grain)
            let screen_rect = ctx.screen_rect();
            let ppp = ctx.pixels_per_point();
            let w_px = screen_rect.width() * ppp;
            let h_px = screen_rect.height() * ppp;

            let target_ptr = ctx
                .input(|i| i.pointer.hover_pos())
                .map(|p| [
                    (p.x / screen_rect.width().max(1.0)).clamp(0.0, 1.0),
                    (p.y / screen_rect.height().max(1.0)).clamp(0.0, 1.0),
                ])
                .unwrap_or([0.58, 0.34]);

            let lerp_k = 1.0 - (-8.5 * dt.clamp(0.0, 0.05)).exp();
            let dx = target_ptr[0] - self.pointer_smooth[0];
            let dy = target_ptr[1] - self.pointer_smooth[1];
            self.pointer_smooth[0] += dx * lerp_k;
            self.pointer_smooth[1] += dy * lerp_k;
            if dx.abs() > 0.0015 || dy.abs() > 0.0015 {
                animating = true;
            }

            let mode = match self.theme {
                AppTheme::Light => 2.0_f32,
                AppTheme::Custom if !self.prefs.custom_dark_base => 2.0_f32,
                AppTheme::OledDark | AppTheme::CrimsonObsidian => 1.0_f32,
                _ => 0.0_f32,
            };
            let accent_rgb = [
                pal.accent.r() as f32 / 255.0,
                pal.accent.g() as f32 / 255.0,
                pal.accent.b() as f32 / 255.0,
            ];
            let bg_alpha = if self.prefs.transparency_effect {
                if pal.is_dark { 0.46_f32 } else { 0.58_f32 }
            } else {
                1.0_f32
            };
            let sidebar_px = 214.0 + self.settings_panel_w.pos;
            let stage_x = ((sidebar_px + (screen_rect.width() - sidebar_px) * 0.5)
                / screen_rect.width().max(1.0))
                .clamp(0.35, 0.72);
            let time_sec = self.start_time.elapsed().as_secs_f32();
            let ptr_uv = self.pointer_smooth;
            let bg_gpu = Arc::clone(&self.studio_backdrop);
            let cb = egui::PaintCallback {
                rect: screen_rect,
                callback: Arc::new(egui_glow::CallbackFn::new(move |_info, painter| {
                    bg_gpu.lock().paint(painter.gl(), w_px, h_px, ptr_uv, time_sec, mode, stage_x, accent_rgb, bg_alpha);
                })),
            };
            ctx.layer_painter(egui::LayerId::background()).add(cb);
        }

        // 1. Primary App Sidebar
        egui::SidePanel::left("main_sidebar")
            .resizable(false)
            .default_width(214.0)
            .frame(
                egui::Frame::none()
                    .fill(pal.sidebar_bg)
                    .stroke(Stroke::new(1.0_f32, pal.card_border))
                    .inner_margin(Margin::symmetric(12.0, 18.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    self.sidebar_logo_rect = Some(paint_sidebar_logo(ui, &pal));
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.label(
                            egui::RichText::new("Sonic Bridge")
                                .size(16.0)
                                .strong()
                                .color(pal.text_primary),
                        );
                        ui.label(
                            egui::RichText::new("Audio Manager")
                                .size(11.0)
                                .color(pal.text_secondary),
                        );
                    });
                });

                ui.add_space(22.0);

                let mut nav_items: Vec<(NavTab, &str)> = vec![
                    (NavTab::Home, "Home"),
                    (NavTab::Outputs, "Outputs"),
                    (NavTab::AppMixer, "App Mixer"),
                ];
                if self.prefs.show_device_bridge {
                    nav_items.push((NavTab::DeviceBridge, "Device Bridge"));
                }

                let mut item_rects: Vec<(NavTab, &str, Rect, egui::Response)> = Vec::new();
                let mut target_rect = None;

                for (tab, label) in nav_items {
                    let (rect, resp) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), 38.0),
                        Sense::click(),
                    );
                    if self.tab == tab {
                        target_rect = Some(rect);
                    }
                    item_rects.push((tab, label, rect, resp));
                    ui.add_space(4.0);
                }

                // Allocate bottom-left Settings button FIRST so its rect participates in the SAME unified main_pill spring!
                let mut settings_btn: Option<(Rect, egui::Response)> = None;
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    let (s_rect, s_resp) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), 38.0),
                        Sense::click(),
                    );
                    if self.tab == NavTab::Settings {
                        target_rect = Some(s_rect);
                    }
                    settings_btn = Some((s_rect, s_resp));

                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.add_space(8.0);
                        let (dr, _) = ui.allocate_exact_size(Vec2::new(12.0, 14.0), Sense::hover());
                        let pulse = (self.start_time.elapsed().as_secs_f32() * 2.1).sin() * 0.5 + 0.5;
                        ui.painter().circle_stroke(
                            dr.center(),
                            4.2 + pulse * 2.4,
                            Stroke::new(
                                1.0_f32,
                                Color32::from_rgba_unmultiplied(
                                    pal.success.r(),
                                    pal.success.g(),
                                    pal.success.b(),
                                    ((1.0 - pulse) * 110.0) as u8,
                                ),
                            ),
                        );
                        ui.painter().circle_filled(dr.center(), 3.6, pal.success);
                        ui.label(
                            egui::RichText::new("Engine Active")
                                .size(12.5)
                                .color(pal.text_secondary),
                        );
                    });
                });

                // Unified liquid-droplet spring pill travels smoothly across sidebar items AND leaps directly
                // from the active Settings sub-item (General / Appearance / Audio Engine) back to Home/Outputs/etc.!
                if let Some(tr) = target_rect {
                    self.main_pill.move_to(tr);
                    if self.main_pill.step(dt) {
                        animating = true;
                    }
                    let pr = self.main_pill.rect();
                    if pr.right() > ui.max_rect().right() + 4.0 {
                        let jump_painter = ctx.layer_painter(egui::LayerId::new(
                            egui::Order::Foreground,
                            egui::Id::new("nav_pill_cross_jump"),
                        ));
                        draw_pill_overlay(&jump_painter, pr, &pal);
                    } else {
                        draw_pill_overlay(ui.painter(), pr, &pal);
                    }
                }

                for (tab, label, rect, resp) in item_rects {
                    let hov = ctx.animate_bool_with_time(resp.id.with("mhov"), resp.hovered(), 0.14);
                    if hov > 0.01 && self.tab != tab {
                        let c = Color32::from_rgba_unmultiplied(
                            pal.hover_bg.r(),
                            pal.hover_bg.g(),
                            pal.hover_bg.b(),
                            (pal.hover_bg.a() as f32 * hov) as u8,
                        );
                        ui.painter()
                            .rect_filled(rect, Rounding::same(rect.height() * 0.45), c);
                    }
                    let text_col = if self.tab == tab {
                        pal.accent
                    } else {
                        pal.text_primary
                    };
                    let icon_t = if self.tab == tab {
                        let e = self.tab_switch_time.elapsed().as_secs_f32();
                        if e < 0.45 {
                            animating = true;
                            e / 0.45
                        } else {
                            1.0
                        }
                    } else {
                        1.0
                    };
                    paint_nav_icon(
                        ui.painter(),
                        egui::pos2(rect.left() + 20.0, rect.center().y),
                        tab,
                        text_col,
                        icon_t,
                    );
                    ui.painter().text(
                        egui::pos2(rect.left() + 38.0, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        label,
                        egui::FontId::proportional(14.0),
                        text_col,
                    );
                    if resp.clicked() {
                        self.switch_tab(tab);
                    }
                }

                if let Some((s_rect, s_resp)) = settings_btn {
                    let is_settings = self.tab == NavTab::Settings;
                    let hov = ctx.animate_bool_with_time(s_resp.id.with("shov"), s_resp.hovered(), 0.14);
                    let rnd = Rounding::same(s_rect.height() * 0.48);
                    if !is_settings && hov > 0.01 {
                        let c = Color32::from_rgba_unmultiplied(
                            pal.hover_bg.r(),
                            pal.hover_bg.g(),
                            pal.hover_bg.b(),
                            (pal.hover_bg.a() as f32 * hov) as u8,
                        );
                        ui.painter().rect_filled(s_rect, rnd, c);
                    }
                    let gear_e = self.settings_spin_time.elapsed().as_secs_f32();
                    let gear_t = if gear_e < 0.55 {
                        animating = true;
                        gear_e / 0.55
                    } else {
                        1.0
                    };
                    let scol = if is_settings { pal.accent } else { pal.text_primary };
                    paint_nav_icon(
                        ui.painter(),
                        egui::pos2(s_rect.left() + 20.0, s_rect.center().y),
                        NavTab::Settings,
                        scol,
                        gear_t,
                    );
                    ui.painter().text(
                        egui::pos2(s_rect.left() + 38.0, s_rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        "Settings",
                        egui::FontId::proportional(14.0),
                        scol,
                    );
                    if s_resp.clicked() {
                        self.switch_tab(NavTab::Settings);
                    }
                }
            });

        // 2. Dedicated Settings Sub-Menu Column (smooth zero-snap slide-in/out + opacity fade)
        self.settings_panel_w.target = if self.tab == NavTab::Settings { 196.0 } else { 0.0 };
        self.settings_panel_w.omega = 15.5;
        if self.settings_panel_w.step(dt) {
            animating = true;
        }
        if self.settings_panel_w.pos > 0.5 {
            let panel_t = (self.settings_panel_w.pos / 196.0).clamp(0.0, 1.0);
            let content_alpha = ((panel_t - 0.18) / 0.82).clamp(0.0, 1.0);
            let slide_x = (1.0 - panel_t) * 26.0;
            let fill_col = Color32::from_rgba_unmultiplied(
                pal.subnav_bg.r(),
                pal.subnav_bg.g(),
                pal.subnav_bg.b(),
                (pal.subnav_bg.a() as f32 * panel_t) as u8,
            );
            let border_col = Color32::from_rgba_unmultiplied(
                pal.card_border.r(),
                pal.card_border.g(),
                pal.card_border.b(),
                (pal.card_border.a() as f32 * panel_t) as u8,
            );
            egui::SidePanel::left("settings_subnav")
                .resizable(false)
                .min_width(0.0)
                .max_width(self.settings_panel_w.pos)
                .exact_width(self.settings_panel_w.pos)
                .frame(
                    egui::Frame::none()
                        .fill(fill_col)
                        .stroke(Stroke::new(1.0_f32, border_col))
                        .inner_margin(Margin::ZERO),
                )
                .show(ctx, |ui| {
                    let panel_rect = ui.max_rect();
                    let painter = ui.painter().with_clip_rect(panel_rect);

                    // Paint header & items inside clipped coordinates so SidePanel never hits a
                    // minimum text width floor or snaps/vanishes while sliding closed.
                    let base_x = panel_rect.left() + 12.0 - slide_x;
                    let item_w = 172.0_f32;
                    let title_col = Color32::from_rgba_unmultiplied(
                        pal.text_primary.r(),
                        pal.text_primary.g(),
                        pal.text_primary.b(),
                        (pal.text_primary.a() as f32 * content_alpha) as u8,
                    );
                    painter.text(
                        egui::pos2(base_x, panel_rect.top() + 34.0),
                        egui::Align2::LEFT_CENTER,
                        "Settings",
                        egui::FontId::proportional(20.0),
                        title_col,
                    );

                    let subs = [
                        (SettingsSubTab::General, "General"),
                        (SettingsSubTab::Appearance, "Appearance"),
                        (SettingsSubTab::AudioEngine, "Audio Engine"),
                    ];
                    let interactive = self.tab == NavTab::Settings && panel_t > 0.72;
                    let mut sub_rects = Vec::new();
                    let mut target_rect = None;
                    for (idx, (st, lbl)) in subs.into_iter().enumerate() {
                        let y0 = panel_rect.top() + 62.0 + (idx as f32) * 40.0;
                        let r = Rect::from_min_size(egui::pos2(base_x, y0), Vec2::new(item_w, 36.0));
                        let id = ui.make_persistent_id(("settings_sub_item", idx));
                        let resp = if interactive {
                            ui.interact(r.intersect(panel_rect), id, Sense::click())
                        } else {
                            ui.interact(Rect::NOTHING, id, Sense::hover())
                        };
                        if self.settings_sub == st {
                            target_rect = Some(r);
                        }
                        sub_rects.push((st, lbl, r, resp));
                    }

                    if let Some(tr) = target_rect {
                        self.settings_pill.move_to(tr);
                        if self.settings_pill.step(dt) {
                            animating = true;
                        }
                        if self.tab == NavTab::Settings {
                            let sr = self.settings_pill.rect();
                            if sr.left() < panel_rect.left() - 4.0 {
                                let jp = ctx.layer_painter(egui::LayerId::new(
                                    egui::Order::Foreground,
                                    egui::Id::new("settings_pill_cross_jump"),
                                ));
                                draw_pill_overlay(&jp, sr, &pal);
                            } else {
                                draw_pill_overlay(&painter, sr, &pal);
                            }
                        }
                    }

                    for (st, lbl, r, resp) in sub_rects {
                        let hov = if interactive {
                            ctx.animate_bool_with_time(resp.id.with("subh"), resp.hovered(), 0.14)
                        } else {
                            0.0
                        };
                        if hov > 0.01 && self.settings_sub != st {
                            let c = Color32::from_rgba_unmultiplied(
                                pal.hover_bg.r(),
                                pal.hover_bg.g(),
                                pal.hover_bg.b(),
                                (pal.hover_bg.a() as f32 * hov * content_alpha) as u8,
                            );
                            painter.rect_filled(r, Rounding::same(r.height() * 0.45), c);
                        }
                        let base_txt = if self.settings_sub == st {
                            pal.accent
                        } else {
                            pal.text_primary
                        };
                        let txt_col = Color32::from_rgba_unmultiplied(
                            base_txt.r(),
                            base_txt.g(),
                            base_txt.b(),
                            (base_txt.a() as f32 * content_alpha) as u8,
                        );
                        painter.text(
                            egui::pos2(r.left() + 16.0, r.center().y),
                            egui::Align2::LEFT_CENTER,
                            lbl,
                            egui::FontId::proportional(13.5),
                            txt_col,
                        );
                        if interactive && resp.clicked() {
                            self.settings_sub = st;
                            self.tab_switch_time = Instant::now();
                        }
                    }
                });
        }

        // 3. Main Content Panel
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(pal.bg)
                    .inner_margin(Margin::symmetric(28.0, 24.0)),
            )
            .show(ctx, |ui| {
                let elapsed = self.tab_switch_time.elapsed().as_secs_f32();
                if elapsed < 0.24 {
                    let t = (elapsed / 0.24).clamp(0.0, 1.0);
                    let ease = 1.0 - (1.0 - t).powi(3);
                    ui.add_space((1.0 - ease) * 10.0);
                    ui.set_opacity(0.35 + 0.65 * ease);
                    animating = true;
                }

                egui::ScrollArea::vertical().show(ui, |ui| match self.tab {
                    NavTab::Home => self.ui_home(ui, &pal),
                    NavTab::Outputs => self.ui_outputs(ui, &pal),
                    NavTab::AppMixer => self.ui_app_mixer(ui, &pal),
                    NavTab::DeviceBridge => self.ui_bridge(ui, &pal),
                    NavTab::Settings => self.ui_settings(ui, &pal),
                });
            });

        // Boot-up motion graphics animation (1.38s) + staggered bottom-up UI assembly (up to 1.65s)
        let boot_start = *self.boot_started.get_or_insert_with(Instant::now);
        let boot_elapsed = boot_start.elapsed().as_secs_f32();
        if boot_elapsed < 1.90 {
            paint_boot_animation(ctx, boot_elapsed, &pal, self.sidebar_logo_rect);
            animating = true;
        }
        if self.home_refresh_time.elapsed().as_secs_f32() < 0.85
            || self.outputs_refresh_time.elapsed().as_secs_f32() < 0.85
            || self.mixer_refresh_time.elapsed().as_secs_f32() < 0.85
            || self.hw_refresh_time.elapsed().as_secs_f32() < 0.85
            || self.engine_restart_time.elapsed().as_secs_f32() < 0.85
        {
            animating = true;
        }

        // Native monitor refresh rate (100 Hz / 144 Hz / 200 Hz / 240 Hz VSync) when animating!
        if animating {
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }
}

#[cfg(target_os = "windows")]
fn raw_window_handle_hwnd(frame: &eframe::Frame) -> Result<isize, ()> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let h = frame.window_handle().map_err(|_| ())?;
    match h.as_raw() {
        RawWindowHandle::Win32(w) => Ok(w.hwnd.get()),
        _ => Err(()),
    }
}

impl SonicBridgeApp {
    fn ui_home(&mut self, ui: &mut egui::Ui, pal: &ThemePalette) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(egui::RichText::new("Home").size(26.0).strong());
                ui.label(
                    egui::RichText::new("Your connected speakers and headphones at a glance.")
                        .size(13.5)
                        .color(pal.text_secondary),
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let spin_e = self.home_refresh_time.elapsed().as_secs_f32();
                if refresh_action_button(ui, pal, "Refresh", "Refreshing", spin_e, 108.0) {
                    self.refresh_all();
                    self.home_refresh_time = Instant::now();
                }
            });
        });

        ui.add_space(18.0);

        let connected_count = self.devices.iter().filter(|d| d.connected).count();
        let active_count = self.devices.iter().filter(|d| d.connected && d.enabled).count();
        ui.columns(3, |cols| {
            studio_card(&mut cols[0], pal, |ui| {
                ui.label(egui::RichText::new("Active Outputs").size(12.0).color(pal.text_secondary));
                ui.add_space(4.0);
                ui.label(egui::RichText::new(format!("{active_count}")).size(28.0).strong());
                ui.label(
                    egui::RichText::new(format!("{connected_count} connected"))
                        .size(12.0)
                        .color(pal.success),
                );
            });
            studio_card(&mut cols[1], pal, |ui| {
                ui.label(egui::RichText::new("Wired Output").size(12.0).color(pal.text_secondary));
                ui.add_space(4.0);
                let (w_lbl, w_col, w_sub) = if self.prefs.simultaneous_wired_output {
                    ("Simultaneous", pal.success, "Same audio on wired jacks")
                } else {
                    ("Standard", pal.text_primary, "Per-device output routing")
                };
                ui.label(egui::RichText::new(w_lbl).size(22.0).strong().color(w_col));
                ui.label(
                    egui::RichText::new(w_sub)
                        .size(12.0)
                        .color(pal.text_secondary),
                );
            });
            studio_card(&mut cols[2], pal, |ui| {
                ui.label(egui::RichText::new("Audio Sync").size(12.0).color(pal.text_secondary));
                ui.add_space(4.0);
                let s = if self.prefs.smart_bt_sync { "Smart Sync On" } else { "Manual" };
                ui.label(egui::RichText::new(s).size(22.0).strong().color(pal.accent));
                ui.label(
                    egui::RichText::new("Auto-aligns wired + Bluetooth")
                        .size(12.0)
                        .color(pal.text_secondary),
                );
            });
        });

        ui.add_space(20.0);
        ui.label(egui::RichText::new("Active Speakers & Headphones").size(16.0).strong());
        ui.add_space(8.0);

        let boot_e = self.boot_started.map(|t| t.elapsed().as_secs_f32()).unwrap_or(0.0);
        let ref_e = self.home_refresh_time.elapsed().as_secs_f32();
        let devs = self.devices.clone();
        for (idx, dev) in devs.into_iter().enumerate() {
            // Staggered bottom-up boot assembly (with subtle motion-blur offset) + refresh wave
            let boot_delay = 0.88 + idx as f32 * 0.055;
            let boot_offset = if boot_e < boot_delay + 0.38 {
                let t = ((boot_e - boot_delay) / 0.38).clamp(0.0, 1.0);
                (1.0 - t).powi(3) * 28.0
            } else {
                0.0
            };
            let ref_delay = idx as f32 * 0.06;
            let ref_wave = if ref_e >= ref_delay && ref_e < ref_delay + 0.36 {
                let t = (ref_e - ref_delay) / 0.36;
                (t * std::f32::consts::PI).sin() * 5.0
            } else {
                0.0
            };
            if boot_offset + ref_wave > 0.2 {
                ui.add_space(boot_offset + ref_wave);
            }
            studio_card(ui, pal, |ui| {
                let mut enabled = dev.enabled;
                let mut vol = dev.dsp.volume;
                let mut muted = dev.dsp.muted;
                let mut changed = false;

                ui.horizontal(|ui| {
                    ui.add_enabled_ui(dev.connected, |ui| {
                        if apple_toggle(ui, &mut enabled, pal).changed() {
                            changed = true;
                        }
                    });
                    ui.add_space(10.0);
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(&dev.name).size(14.5).strong());
                            if dev.is_default {
                                ui.label(egui::RichText::new("Primary").size(11.0).color(pal.accent));
                            }
                        });
                        let sub = if dev.is_default {
                            if cfg!(target_os = "macos") { "Primary CoreAudio output".to_string() } else if cfg!(target_os = "linux") { "Primary system output".to_string() } else { "Direct Windows output".to_string() }
                        } else {
                            format!("Delay offset +{:.0} ms", dev.delay_ms)
                        };
                        ui.label(egui::RichText::new(sub).size(12.0).color(pal.text_secondary));
                    });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(if muted { "Unmute" } else { "Mute" }).clicked() {
                            muted = !muted;
                            changed = true;
                        }
                        let max_v = if dev.is_default { 1.0 } else { 1.5 };
                        let peak = self.smooth_peaks.get(&dev.id).copied().unwrap_or(0.0);
                        if studio_slider_metered(ui, &mut vol, 0.0..=max_v, pal, 150.0, peak, |v| {
                            format!("{:.0}%", v * 100.0)
                        })
                        .changed()
                        {
                            changed = true;
                        }
                        ui.label(
                            egui::RichText::new(format!("{:.0}%", vol * 100.0))
                                .size(12.5)
                                .color(pal.text_secondary),
                        );
                    });
                });

                if changed {
                    let mut dsp = dev.dsp.clone();
                    dsp.volume = vol;
                    dsp.muted = muted;
                    self.devices = self.engine.update_device(&dev.id, enabled, dev.delay_ms, dsp);
                }
            });
            ui.add_space(8.0);
        }

        if self.prefs.minimize_to_tray {
            section_footer_hint(
                ui,
                pal,
                "Home gives you quick control over every connected speaker or headphone. Turn on two or more devices at once to share audio simultaneously—closing this window keeps SonicBridge running quietly in your System Tray.",
            );
        } else {
            ui.add_space(16.0);
            egui::Frame::none()
                .fill(Color32::from_rgba_unmultiplied(239, 68, 68, 24))
                .stroke(Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(239, 68, 68, 95)))
                .rounding(Rounding::same(12.0))
                .inner_margin(Margin::symmetric(14.0, 10.0))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(Color32::from_rgb(239, 68, 68), "●");
                        ui.label(
                            egui::RichText::new(
                                "System Tray is turned off — closing this window will quit SonicBridge. Turn on 'Keep Running in System Tray' in Settings > General to keep it running in the background.",
                            )
                            .size(12.5)
                            .color(pal.text_primary),
                        );
                    });
                });
        }
    }

    fn ui_outputs(&mut self, ui: &mut egui::Ui, pal: &ThemePalette) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(egui::RichText::new("Outputs").size(26.0).strong());
                ui.label(
                    egui::RichText::new("Fine-tune volume, delay sync, balance, and EQ for each device.")
                        .size(13.5)
                        .color(pal.text_secondary),
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let spin_e = self.outputs_refresh_time.elapsed().as_secs_f32();
                if refresh_action_button(ui, pal, "Scan Devices", "Scanning...", spin_e, 128.0) {
                    self.refresh_all();
                    self.outputs_refresh_time = Instant::now();
                }
            });
        });

        ui.add_space(16.0);
        let ref_e = self.outputs_refresh_time.elapsed().as_secs_f32();
        let devs = self.devices.clone();
        for (idx, dev) in devs.into_iter().enumerate() {
            let ref_delay = idx as f32 * 0.06;
            if ref_e >= ref_delay && ref_e < ref_delay + 0.36 {
                let t = (ref_e - ref_delay) / 0.36;
                ui.add_space((t * std::f32::consts::PI).sin() * 6.0);
            }
            studio_card(ui, pal, |ui| {
                let mut enabled = dev.enabled;
                let mut delay_ms = dev.delay_ms;
                let mut dsp = dev.dsp.clone();
                let mut changed = false;

                ui.horizontal(|ui| {
                    let dot = if dev.connected { pal.success } else { pal.text_secondary };
                    ui.colored_label(dot, "●");
                    ui.label(egui::RichText::new(&dev.name).size(15.0).strong());
                    if dev.is_default {
                        ui.label(egui::RichText::new("· Primary Output").size(12.0).color(pal.accent));
                    } else if dev.kind == DeviceKind::Bluetooth {
                        ui.label(egui::RichText::new("· Bluetooth").size(12.0).color(pal.text_secondary));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_enabled_ui(dev.connected, |ui| {
                            if apple_toggle(ui, &mut enabled, pal).changed() {
                                changed = true;
                            }
                        });
                        if ui.button(if dsp.muted { "Unmute" } else { "Mute" }).clicked() {
                            dsp.muted = !dsp.muted;
                            changed = true;
                        }
                    });
                });

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let max_vol = if dev.is_default { 1.0 } else { 1.5 };
                    let peak = self.smooth_peaks.get(&dev.id).copied().unwrap_or(0.0);
                    ui.label(egui::RichText::new("Volume").size(13.0).color(pal.text_secondary));
                    if studio_slider_metered(ui, &mut dsp.volume, 0.0..=max_vol, pal, 148.0, peak, |v| {
                        format!("{:.0}%", v * 100.0)
                    })
                    .changed()
                    {
                        changed = true;
                    }
                    ui.label(
                        egui::RichText::new(format!("{:.0}%", dsp.volume * 100.0))
                            .size(12.0)
                            .color(pal.text_secondary),
                    );

                    if !dev.is_default {
                        ui.add_space(14.0);
                        ui.label(egui::RichText::new("Delay Sync").size(13.0).color(pal.text_secondary));
                        if studio_slider(ui, &mut delay_ms, 0.0..=500.0, pal, 148.0, |v| {
                            format!("{:.0} ms", v)
                        })
                        .changed()
                        {
                            changed = true;
                        }
                        ui.label(
                            egui::RichText::new(format!("{:.0} ms", delay_ms))
                                .size(12.0)
                                .color(pal.text_secondary),
                        );
                    }
                });

                if !dev.is_default {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("L/R Balance").size(12.5).color(pal.text_secondary));
                        if studio_slider(ui, &mut dsp.balance, -1.0..=1.0, pal, 148.0, |v| {
                            if v.abs() < 0.04 {
                                "Center".to_string()
                            } else if v < 0.0 {
                                format!("L {:.0}%", v.abs() * 100.0)
                            } else {
                                format!("R {:.0}%", v * 100.0)
                            }
                        })
                        .changed()
                        {
                            changed = true;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let is_open = self.expanded_eq.as_deref() == Some(&dev.id);
                            if ui.button(if is_open { "Hide EQ" } else { "10-Band EQ" }).clicked() {
                                self.expanded_eq = if is_open { None } else { Some(dev.id.clone()) };
                            }
                        });
                    });

                    if self.expanded_eq.as_deref() == Some(&dev.id) {
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if apple_toggle(ui, &mut dsp.eq_enabled, pal).changed() {
                                changed = true;
                            }
                            ui.label(egui::RichText::new("Enable 10-Band Equalizer").size(13.0));
                        });
                        ui.add_space(8.0);
                        ui.columns(10, |cols| {
                            for (i, &freq) in EQ_BAND_FREQUENCIES.iter().enumerate() {
                                cols[i].vertical_centered(|ui| {
                                    let f_lbl = if freq >= 1000.0 {
                                        format!("{}k", (freq / 1000.0) as u32)
                                    } else {
                                        format!("{:.0}", freq)
                                    };
                                    ui.label(egui::RichText::new(f_lbl).size(11.0).color(pal.text_secondary));
                                    if ui
                                        .add(
                                            egui::Slider::new(&mut dsp.eq_bands_db[i], -12.0..=12.0)
                                                .vertical()
                                                .show_value(false),
                                        )
                                        .changed()
                                    {
                                        changed = true;
                                    }
                                    ui.label(
                                        egui::RichText::new(format!("{:+.0}", dsp.eq_bands_db[i]))
                                            .size(10.5)
                                            .color(pal.text_secondary),
                                    );
                                });
                            }
                        });
                    }
                }

                if changed {
                    self.devices = self.engine.update_device(&dev.id, enabled, delay_ms, dsp);
                }
            });
            ui.add_space(10.0);
        }

        section_footer_hint(
            ui,
            pal,
            "Smart Bluetooth Sync: When you turn on both a Bluetooth speaker and a wired speaker, SonicBridge automatically sets Bluetooth as the primary output so you can add millisecond Delay Sync to your wired speaker and eliminate echo.",
        );
    }

    fn ui_app_mixer(&mut self, ui: &mut egui::Ui, pal: &ThemePalette) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(egui::RichText::new("App Mixer").size(26.0).strong());
                ui.label(
                    egui::RichText::new("Control the volume and mute state of individual apps.")
                        .size(13.5)
                        .color(pal.text_secondary),
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let spin_e = self.mixer_refresh_time.elapsed().as_secs_f32();
                if refresh_action_button(ui, pal, "Refresh Apps", "Refreshing", spin_e, 130.0) {
                    self.sessions = self.engine.refresh_sessions();
                    self.mixer_refresh_time = Instant::now();
                }
            });
        });

        ui.add_space(16.0);
        let ref_e = self.mixer_refresh_time.elapsed().as_secs_f32();
        if self.sessions.is_empty() {
            if ref_e < 0.36 {
                let t = ref_e / 0.36;
                ui.add_space((t * std::f32::consts::PI).sin() * 6.0);
            }
            studio_card(ui, pal, |ui| {
                ui.label(
                    egui::RichText::new(
                        if cfg!(target_os = "macos") {
                            "On macOS, CoreAudio routes all apps system-wide (Safari, Apple Music, Spotify, Chrome, games) through Sonic Bridge Multi-Output automatically with zero kernel extensions. Control per-device volume, balance, and delay sync in Home or Outputs."
                        } else {
                            "No apps are currently playing audio. Start a video in Brave/Chrome, Spotify, or a game and click Refresh Apps."
                        },
                    )
                    .color(pal.text_secondary),
                );
            });
        } else {
            let snap = self.sessions.clone();
            for (idx, s) in snap.into_iter().enumerate() {
                let ref_delay = idx as f32 * 0.06;
                if ref_e >= ref_delay && ref_e < ref_delay + 0.36 {
                    let t = (ref_e - ref_delay) / 0.36;
                    ui.add_space((t * std::f32::consts::PI).sin() * 6.0);
                }
                studio_card(ui, pal, |ui| {
                    let mut vol = s.volume;
                    let mut muted = s.muted;
                    let mut changed = false;
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(&s.name).size(14.5).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button(if muted { "Unmute" } else { "Mute" }).clicked() {
                                muted = !muted;
                                changed = true;
                            }
                            if studio_slider(ui, &mut vol, 0.0..=1.0, pal, 150.0, |v| {
                                format!("{:.0}%", v * 100.0)
                            })
                            .changed()
                            {
                                changed = true;
                            }
                            ui.label(
                                egui::RichText::new(format!("{:.0}%", vol * 100.0))
                                    .size(12.0)
                                    .color(pal.text_secondary),
                            );
                        });
                    });
                    if changed {
                        self.sessions = self.engine.update_app_routing(AppRoutingRule {
                            app_id: s.session_id.clone(),
                            display_name: s.name.clone(),
                            target_device_ids: s.target_device_ids.clone(),
                            use_default_output: s.use_default_output,
                            volume: vol,
                            muted,
                        });
                    }
                });
                ui.add_space(8.0);
            }
        }

        section_footer_hint(
            ui,
            pal,
            "App Mixer lets you adjust each running app separately—for example, lowering your browser or music player while keeping a game or call clear.",
        );
    }

    fn ui_bridge(&mut self, ui: &mut egui::Ui, pal: &ThemePalette) {
        ui.label(egui::RichText::new("Device Bridge").size(26.0).strong());
        ui.label(
            egui::RichText::new("Stream audio between two Windows PCs over your local Wi-Fi.")
                .size(13.5)
                .color(pal.text_secondary),
        );
        ui.add_space(16.0);

        let br = self.engine.get_bridge_status();
        studio_card(ui, pal, |ui| {
            ui.label(egui::RichText::new("Your 4-Digit Pairing PIN").size(12.5).color(pal.text_secondary));
            ui.label(egui::RichText::new(&br.local_pin).size(28.0).strong().color(pal.accent));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label("Other PC IP:Port");
                ui.text_edit_singleline(&mut self.peer_ip);
                ui.label("PIN");
                ui.add(egui::TextEdit::singleline(&mut self.peer_pin).desired_width(64.0));
            });
        });

        ui.add_space(12.0);
        studio_card(ui, pal, |ui| {
            ui.label(egui::RichText::new("Spatial Ear Separation").size(15.0).strong());
            ui.add_space(6.0);
            let mut changed = false;
            changed |= ui
                .radio_value(
                    &mut self.spatial.mode,
                    SpatialEarMode::StereoCombined,
                    "Stereo Combined (hear both computers in both ears)",
                )
                .changed();
            changed |= ui
                .radio_value(
                    &mut self.spatial.mode,
                    SpatialEarMode::LeftRemoteRightLocal,
                    "Left Ear: Other PC · Right Ear: This PC",
                )
                .changed();
            changed |= ui
                .radio_value(
                    &mut self.spatial.mode,
                    SpatialEarMode::LeftLocalRightRemote,
                    "Left Ear: This PC · Right Ear: Other PC",
                )
                .changed();
            ui.add_space(6.0);
            changed |= ui
                .add(egui::Slider::new(&mut self.spatial.local_volume, 0.0..=1.5).text("This PC Volume"))
                .changed();
            changed |= ui
                .add(egui::Slider::new(&mut self.spatial.remote_volume, 0.0..=1.5).text("Other PC Volume"))
                .changed();
            if changed {
                self.engine.update_spatial_config(self.spatial.clone());
            }
        });

        section_footer_hint(
            ui,
            pal,
            "Device Bridge lets you listen to two computers through one pair of headphones over Wi-Fi. You can hide this tab anytime in Settings > General.",
        );
    }

    fn ui_settings(&mut self, ui: &mut egui::Ui, pal: &ThemePalette) {
        let mut prefs_changed = false;

        match self.settings_sub {
            SettingsSubTab::General => {
                ui.label(egui::RichText::new("General").size(24.0).strong());
                ui.label(
                    egui::RichText::new("Startup, background tray behavior, and optional modules.")
                        .size(13.0)
                        .color(pal.text_secondary),
                );
                ui.add_space(16.0);

                studio_card(ui, pal, |ui| {
                    if setting_toggle_row(
                        ui,
                        pal,
                        if cfg!(target_os = "macos") { "Launch at macOS Login" } else if cfg!(target_os = "linux") { "Launch at System Startup" } else { "Launch at Windows Startup" },
                        "Automatically starts SonicBridge minimized in the background when you sign in.",
                        &mut self.prefs.auto_start_windows,
                    ) {
                        prefs_changed = true;
                    }
                });
                ui.add_space(10.0);

                studio_card(ui, pal, |ui| {
                    if setting_toggle_row(
                        ui,
                        pal,
                        "Keep Running in System Tray",
                        "Closing the window minimizes SonicBridge to the hidden tray icons so audio keeps routing.",
                        &mut self.prefs.minimize_to_tray,
                    ) {
                        prefs_changed = true;
                    }
                });
                ui.add_space(10.0);

                studio_card(ui, pal, |ui| {
                    if setting_toggle_row(
                        ui,
                        pal,
                        "Smart Bluetooth + Wired Sync",
                        "Automatically switches Windows default to Bluetooth when paired with a wired speaker so you can delay the wired output.",
                        &mut self.prefs.smart_bt_sync,
                    ) {
                        prefs_changed = true;
                    }
                });
                ui.add_space(10.0);

                studio_card(ui, pal, |ui| {
                    if setting_toggle_row(
                        ui,
                        pal,
                        "Enable Device Bridge",
                        "Shows the Device Bridge tab in the sidebar for streaming audio between two Windows PCs over Wi-Fi.",
                        &mut self.prefs.show_device_bridge,
                    ) {
                        prefs_changed = true;
                    }
                });
            }

            SettingsSubTab::Appearance => {
                ui.label(egui::RichText::new("Appearance").size(24.0).strong());
                ui.label(
                    egui::RichText::new("Themes, custom color spectrum, transparency, PrismVeil, and text styling.")
                        .size(13.0)
                        .color(pal.text_secondary),
                );
                ui.add_space(16.0);

                studio_card(ui, pal, |ui| {
                    ui.label(egui::RichText::new("Theme Presets").size(15.0).strong());
                    ui.add_space(10.0);

                    let rows = [
                        [
                            (AppTheme::Light, "Light", "Clean bright studio look", Color32::from_rgb(0, 122, 255)),
                            (AppTheme::Dark, "Dark", "Balanced studio dark", Color32::from_rgb(26, 144, 255)),
                            (AppTheme::OledDark, "OLED Dark", "True deep black", Color32::from_rgb(56, 189, 248)),
                        ],
                        [
                            (AppTheme::CrimsonObsidian, "Crimson Obsidian", "Matte black & crimson red", Color32::from_rgb(239, 68, 68)),
                            (AppTheme::RoyalAmethyst, "Royal Amethyst", "Charcoal & royal purple", Color32::from_rgb(168, 85, 247)),
                            (AppTheme::EmeraldCarbon, "Emerald Carbon", "Obsidian & studio emerald", Color32::from_rgb(16, 185, 129)),
                        ],
                    ];

                    for row in rows {
                        ui.columns(3, |cols| {
                            for (i, (th, title, desc, swatch)) in row.iter().enumerate() {
                                let selected = self.theme == *th;
                                let border = if selected {
                                    Stroke::new(2.0_f32, *swatch)
                                } else {
                                    Stroke::new(1.0_f32, pal.card_border)
                                };
                                let resp = egui::Frame::none()
                                    .fill(if selected { pal.accent_soft } else { pal.hover_bg })
                                    .stroke(border)
                                    .rounding(Rounding::same(12.0))
                                    .inner_margin(Margin::symmetric(12.0, 10.0))
                                    .show(&mut cols[i], |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.set_min_height(54.0);
                                        ui.horizontal(|ui| {
                                            let (sr, _) = ui.allocate_exact_size(Vec2::splat(11.0), Sense::hover());
                                            ui.painter().circle_filled(sr.center(), 5.0, *swatch);
                                            ui.label(egui::RichText::new(*title).size(13.5).strong());
                                        });
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(*desc).size(11.5).color(pal.text_secondary),
                                            )
                                            .wrap(),
                                        );
                                    })
                                    .response
                                    .interact(Sense::click());
                                if resp.clicked() {
                                    self.theme = *th;
                                    self.prefs.theme = th.as_str().to_string();
                                    prefs_changed = true;
                                }
                            }
                        });
                        ui.add_space(8.0);
                    }

                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(10.0);
                    let row_w = (ui.available_width() - 64.0).max(140.0);
                    ui.horizontal(|ui| {
                        ui.allocate_ui(Vec2::new(row_w, 0.0), |ui| {
                            ui.vertical(|ui| {
                                ui.label(egui::RichText::new("Transparency Effect").size(14.0).strong());
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new("Translucent frosted backdrop letting your desktop shine through on Linux & Windows.")
                                            .size(12.0)
                                            .color(pal.text_secondary),
                                    )
                                    .wrap(),
                                );
                            });
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if apple_toggle(ui, &mut self.prefs.transparency_effect, pal).changed() {
                                prefs_changed = true;
                            }
                        });
                    });
                });

                ui.add_space(12.0);

                // Custom Color Spectrum Theme Maker
                studio_card(ui, pal, |ui| {
                    let row_w = (ui.available_width() - 64.0).max(140.0);
                    ui.horizontal(|ui| {
                        ui.allocate_ui(Vec2::new(row_w, 0.0), |ui| {
                            ui.vertical(|ui| {
                                ui.label(egui::RichText::new("Custom Color Spectrum Theme").size(15.0).strong());
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new("Pick any color from the full spectrum to generate a matching custom theme and cursor-reactive glow.")
                                            .size(12.0)
                                            .color(pal.text_secondary),
                                    )
                                    .wrap(),
                                );
                            });
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let mut is_custom = self.theme == AppTheme::Custom;
                            if apple_toggle(ui, &mut is_custom, pal).changed() {
                                self.theme = if is_custom { AppTheme::Custom } else { AppTheme::Dark };
                                self.prefs.theme = self.theme.as_str().to_string();
                                prefs_changed = true;
                            }
                        });
                    });

                    ui.add_space(10.0);
                    let mut c32 = Color32::from_rgb(
                        self.prefs.custom_accent_rgb[0],
                        self.prefs.custom_accent_rgb[1],
                        self.prefs.custom_accent_rgb[2],
                    );
                    if egui::color_picker::color_picker_color32(
                        ui,
                        &mut c32,
                        egui::color_picker::Alpha::Opaque,
                    ) {
                        self.prefs.custom_accent_rgb = [c32.r(), c32.g(), c32.b()];
                        self.theme = AppTheme::Custom;
                        self.prefs.theme = AppTheme::Custom.as_str().to_string();
                        prefs_changed = true;
                    }
                    ui.add_space(8.0);
                    if setting_toggle_row(
                        ui,
                        pal,
                        "Dark Surface Base",
                        "Turn on for deep dark studio cards, or off for a bright light custom theme.",
                        &mut self.prefs.custom_dark_base,
                    ) {
                        self.theme = AppTheme::Custom;
                        self.prefs.theme = AppTheme::Custom.as_str().to_string();
                        prefs_changed = true;
                    }
                });

                ui.add_space(12.0);

                studio_card(ui, pal, |ui| {
                    let row_w = (ui.available_width() - 64.0).max(160.0);
                    ui.horizontal(|ui| {
                        ui.allocate_ui(Vec2::new(row_w, 0.0), |ui| {
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    ui.label(egui::RichText::new("Experimental Theme — PrismVeil").size(15.0).strong());
                                    ui.label(egui::RichText::new("LIVE GPU").size(10.5).strong().color(pal.accent));
                                });
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(
                                            "Live GPU refraction and frosted glass bending everything behind the window at your monitor's native refresh rate.",
                                        )
                                        .size(12.0)
                                        .color(pal.text_secondary),
                                    )
                                    .wrap(),
                                );
                            });
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let mut is_glass = self.theme == AppTheme::LiquidGlass;
                            if apple_toggle(ui, &mut is_glass, pal).changed() {
                                self.theme = if is_glass {
                                    AppTheme::LiquidGlass
                                } else {
                                    AppTheme::Dark
                                };
                                self.prefs.theme = self.theme.as_str().to_string();
                                prefs_changed = true;
                            }
                        });
                    });
                });

                ui.add_space(12.0);

                studio_card(ui, pal, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new("PrismVeil Settings").size(15.5).strong());
                            ui.label(
                                egui::RichText::new("Customize blur, edge bending, tint, vividness, and surface readability.")
                                    .size(12.0)
                                    .color(pal.text_secondary),
                            );
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Reset to defaults").clicked() {
                                self.prefs.liquid_glass = LiquidGlassConfig::default();
                                prefs_changed = true;
                            }
                        });
                    });

                    ui.add_space(14.0);
                    let lg = &mut self.prefs.liquid_glass;

                    let sliders: [(&str, &str, &mut f32); 5] = [
                        ("Frost", "How blurred the picture behind the glass is. At 0 the glass is crystal clear.", &mut lg.frost),
                        ("Tint", "How much dark tone lies over the refracted background.", &mut lg.tint),
                        ("Edge refraction", "How strongly the window and pill edges optically bend the background.", &mut lg.edge_refraction),
                        ("Color saturation", "How vivid the colors seen through the glass appear.", &mut lg.color_saturation),
                        ("Surface wash", "How strongly panels cover the glass so text stays crisp and easy to read.", &mut lg.surface_wash),
                    ];

                    for (title, desc, val) in sliders {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.set_max_width(310.0);
                                ui.label(egui::RichText::new(title).size(13.5).strong());
                                ui.label(egui::RichText::new(desc).size(11.5).color(pal.text_secondary));
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(
                                    egui::RichText::new(format!("{:.0}", *val))
                                        .size(12.5)
                                        .color(pal.text_secondary),
                                );
                                if studio_slider(ui, val, 0.0..=100.0, pal, 150.0, |v| {
                                    format!("{:.0}", v)
                                })
                                .changed()
                                {
                                    prefs_changed = true;
                                }
                            });
                        });
                        ui.add_space(10.0);
                    }

                    ui.separator();
                    ui.add_space(8.0);
                    if setting_toggle_row(
                        ui,
                        pal,
                        "Freeze glass while not in front",
                        "Pauses background capture when SonicBridge is unfocused to save GPU.",
                        &mut lg.freeze_when_unfocused,
                    ) {
                        prefs_changed = true;
                    }
                    ui.add_space(8.0);
                    if setting_toggle_row(
                        ui,
                        pal,
                        "Screen-Share Safe Mode",
                        "Turn on while screen-sharing or recording (e.g. Discord/OBS) so viewers always see SonicBridge clearly.",
                        &mut lg.screen_share_safe,
                    ) {
                        prefs_changed = true;
                    }
                });

                ui.add_space(12.0);

                // Dedicated Text Style Selector (Default + 6 premium text styles)
                studio_card(ui, pal, |ui| {
                    ui.label(egui::RichText::new("Text").size(15.5).strong());
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new("Choose the typography and text presentation across SonicBridge.")
                                .size(12.0)
                                .color(pal.text_secondary),
                        )
                        .wrap(),
                    );
                    ui.add_space(10.0);

                    let text_styles = [
                        ("default", "Default", "Balanced SonicBridge studio font"),
                        ("sf_studio", "Studio Clean", "Crisp modern geometric sans"),
                        ("editorial_serif", "Editorial Serif", "Refined classic serif display"),
                        ("tech_mono", "Studio Mono", "Precision studio monospace"),
                        ("high_contrast", "High-Contrast", "Peak-clarity pure contrast text"),
                        ("soft_glow", "Large Comfort", "Relaxed +10% larger reading scale"),
                        ("compact_pro", "Compact Pro", "Dense pro-mixer layout sizing"),
                    ];

                    for chunk in text_styles.chunks(3) {
                        ui.columns(3, |cols| {
                            for (i, (id, title, desc)) in chunk.iter().enumerate() {
                                let selected = self.prefs.text_style == *id;
                                let border = if selected {
                                    Stroke::new(2.0_f32, pal.accent)
                                } else {
                                    Stroke::new(1.0_f32, pal.card_border)
                                };
                                let resp = egui::Frame::none()
                                    .fill(if selected { pal.accent_soft } else { pal.hover_bg })
                                    .stroke(border)
                                    .rounding(Rounding::same(11.0))
                                    .inner_margin(Margin::symmetric(11.0, 9.0))
                                    .show(&mut cols[i], |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.set_min_height(48.0);
                                        ui.label(egui::RichText::new(*title).size(13.5).strong());
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(*desc).size(11.0).color(pal.text_secondary),
                                            )
                                            .wrap(),
                                        );
                                    })
                                    .response
                                    .interact(Sense::click());
                                if resp.clicked() {
                                    self.prefs.text_style = (*id).to_string();
                                    prefs_changed = true;
                                }
                            }
                        });
                        ui.add_space(6.0);
                    }
                });
            }

            SettingsSubTab::AudioEngine => {
                ui.label(egui::RichText::new("Audio Engine").size(24.0).strong());
                ui.label(
                    egui::RichText::new(if cfg!(target_os = "macos") {
                        "Native macOS CoreAudio Multi-Output engine, master clock, drift compensation, and engine recovery."
                    } else if cfg!(target_os = "linux") {
                        "Motherboard audio capability, rear jack output routing, and engine recovery."
                    } else {
                        "WASAPI audio routing mode, device refresh, and engine recovery."
                    })
                    .size(13.0)
                    .color(pal.text_secondary),
                );
                ui.add_space(12.0);

                if let Some((msg, at)) = &self.engine_toast {
                    if at.elapsed() < Duration::from_secs(4) {
                        ui.add(egui::Label::new(egui::RichText::new(msg).size(12.5).color(pal.success)).wrap());
                        ui.add_space(8.0);
                    }
                }

                let hw_ref_e = self.hw_refresh_time.elapsed().as_secs_f32();
                let eng_ref_e = self.engine_restart_time.elapsed().as_secs_f32();
                let wave_offset = |e: f32, delay: f32| -> f32 {
                    if e >= delay && e < delay + 0.36 {
                        let t = (e - delay) / 0.36;
                        (t * std::f32::consts::PI).sin() * 6.0
                    } else {
                        0.0
                    }
                };

                #[cfg(target_os = "linux")]
                {
                    if self.retask_done.swap(false, Ordering::Relaxed) {
                        self.hw_cap = audio_engine::linux_hardware::detect_motherboard_audio_capability();
                        self.retask_selected_nid = self
                            .hw_cap
                            .rear_jacks
                            .iter()
                            .find(|j| j.retasked_to_headphone)
                            .map(|j| j.nid.clone());
                        self.refresh_all();
                    }

                    let w0 = wave_offset(hw_ref_e, 0.0) + wave_offset(eng_ref_e, 0.0);
                    if w0 > 0.1 {
                        ui.add_space(w0);
                    }

                    // 1. Motherboard Audio Capability Check
                    studio_card(ui, pal, |ui| {
                        let left_w = (ui.available_width() - 168.0).max(120.0);
                        ui.horizontal(|ui| {
                            ui.allocate_ui(Vec2::new(left_w, 0.0), |ui| {
                                ui.vertical(|ui| {
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new("Motherboard Audio Capability")
                                                .size(15.0)
                                                .strong(),
                                        )
                                        .wrap(),
                                    );
                                    let badge_col = if self.hw_cap.supports_7_1 {
                                        pal.success
                                    } else {
                                        pal.accent
                                    };
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(&self.hw_cap.capability_badge)
                                                .size(12.5)
                                                .strong()
                                                .color(badge_col),
                                        )
                                        .wrap(),
                                    );
                                });
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if refresh_action_button(
                                    ui,
                                    pal,
                                    "Rescan Hardware",
                                    "Rescanning...",
                                    hw_ref_e,
                                    152.0,
                                ) {
                                    self.hw_cap = audio_engine::linux_hardware::detect_motherboard_audio_capability();
                                    self.retask_selected_nid = self
                                        .hw_cap
                                        .rear_jacks
                                        .iter()
                                        .find(|j| j.retasked_to_headphone)
                                        .map(|j| j.nid.clone());
                                    self.linux_env = audio_engine::linux_env::detect_linux_environment();
                                    self.refresh_all();
                                    if self.prefs.simultaneous_wired_output {
                                        audio_engine::linux_pulse::apply_wired_mirror_mode(true, &self.devices);
                                    }
                                    self.hw_refresh_time = Instant::now();
                                    self.engine_toast = Some((
                                        format!(
                                            "Hardware rescanned — {} ({} output device(s) detected).",
                                            self.hw_cap.capability_badge,
                                            self.devices.iter().filter(|d| d.connected).count()
                                        ),
                                        Instant::now(),
                                    ));
                                }
                            });
                        });

                        ui.add_space(6.0);
                        let hw_line = if self.hw_cap.detected {
                            format!(
                                "Motherboard Onboard Audio  •  {} Rear Analog Jack(s) Detected",
                                self.hw_cap.rear_jacks.len()
                            )
                        } else {
                            "Standard System Audio Output".to_string()
                        };
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(hw_line)
                                    .size(12.0)
                                    .color(pal.text_secondary),
                            )
                            .wrap(),
                        );

                        if !self.hw_cap.available_profiles.is_empty() {
                            ui.add_space(6.0);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(format!(
                                        "Supported Channel Modes: {}",
                                        self.hw_cap.available_profiles.join("  •  ")
                                    ))
                                    .size(12.0)
                                    .color(pal.text_secondary),
                                )
                                .wrap(),
                            );
                        }

                        if let Some(note) = &self.hw_cap.surround_port_note {
                            ui.add_space(6.0);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(note)
                                        .size(12.0)
                                        .color(pal.text_secondary),
                                )
                                .wrap(),
                            );
                        }
                    });
                    ui.add_space(10.0);

                    let w1 = wave_offset(hw_ref_e, 0.06) + wave_offset(eng_ref_e, 0.06);
                    if w1 > 0.1 {
                        ui.add_space(w1);
                    }

                    // 2. Hardware-Analyzed Rear Audio Jack Routing (Single Verified Output Port)
                    studio_card(ui, pal, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("Rear Audio Jack Routing")
                                    .size(15.0)
                                    .strong(),
                            );
                            if self.hw_cap.boot_patch_installed {
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.label(
                                        egui::RichText::new("Saved Across Reboots")
                                            .size(11.5)
                                            .color(pal.success),
                                    );
                                });
                            }
                        });
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(
                                    "SonicBridge analyzed your motherboard's rear 3.5mm jacks and selected the verified port capable of stereo Headphone Output.",
                                )
                                .size(12.0)
                                .color(pal.text_secondary),
                            )
                            .wrap(),
                        );
                        ui.add_space(10.0);

                        if self.hw_cap.rear_jacks.is_empty() {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(
                                        "No rear motherboard 3.5mm analog jacks detected on this system.",
                                    )
                                    .size(12.0)
                                    .color(pal.text_secondary),
                                )
                                .wrap(),
                            );
                        } else {
                            for jack in &self.hw_cap.rear_jacks {
                                ui.horizontal(|ui| {
                                    let (jr, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                                    let jc = Color32::from_rgb(jack.color_rgb[0], jack.color_rgb[1], jack.color_rgb[2]);
                                    ui.painter().circle_filled(jr.center(), 8.5, jc);
                                    ui.painter().circle_filled(jr.center(), 3.2, Color32::from_rgb(16, 18, 24));
                                    ui.vertical(|ui| {
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(format!(
                                                    "Rear {} Jack  -  {}",
                                                    jack.color, jack.active_role
                                                ))
                                                .size(13.0)
                                                .strong(),
                                            )
                                            .wrap(),
                                        );
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(&jack.capability_note)
                                                    .size(11.5)
                                                    .color(if jack.can_retask_to_headphone {
                                                        pal.success
                                                    } else {
                                                        pal.text_secondary
                                                    }),
                                            )
                                            .wrap(),
                                        );
                                    });
                                });
                                ui.add_space(6.0);
                            }

                            ui.separator();
                            ui.add_space(8.0);

                            let verified_jack = self
                                .hw_cap
                                .rear_jacks
                                .iter()
                                .find(|j| j.can_retask_to_headphone)
                                .cloned();

                            if let Some(vjack) = verified_jack {
                                let is_hp = self.retask_selected_nid.as_deref() == Some(vjack.nid.as_str());
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        egui::RichText::new(format!("Rear {} Jack Function:", vjack.color))
                                            .size(13.0)
                                            .strong(),
                                    );
                                    ui.add_space(6.0);
                                    let factory_lbl = format!("{} (Default)", vjack.factory_role);
                                    let factory_btn = egui::Button::new(
                                        egui::RichText::new(factory_lbl)
                                            .size(12.5)
                                            .color(if !is_hp { pal.accent_fg } else { pal.text_primary }),
                                    )
                                    .fill(if !is_hp { pal.accent } else { pal.card_bg });
                                    if ui.add(factory_btn).clicked() {
                                        self.retask_selected_nid = None;
                                    }

                                    let hp_btn = egui::Button::new(
                                        egui::RichText::new("Headphone Output")
                                            .size(12.5)
                                            .color(if is_hp { pal.accent_fg } else { pal.text_primary }),
                                    )
                                    .fill(if is_hp { pal.accent } else { pal.card_bg });
                                    if ui.add(hp_btn).clicked() {
                                        self.retask_selected_nid = Some(vjack.nid.clone());
                                    }
                                });
                                ui.add_space(8.0);
                            } else {
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(
                                            "No additional output-capable rear 3.5mm jack was found on this motherboard.",
                                        )
                                        .size(12.0)
                                        .color(pal.text_secondary),
                                    )
                                    .wrap(),
                                );
                                ui.add_space(8.0);
                            }

                            if setting_toggle_row(
                                ui,
                                pal,
                                "Replicate Same Audio to All Connected Wired Jacks",
                                "Plays the exact same stereo audio through your primary rear jack, switched rear headphone jack, and front-panel headphone jack simultaneously.",
                                &mut self.prefs.simultaneous_wired_output,
                            ) {
                                prefs_changed = true;
                            }

                            ui.add_space(10.0);
                            let busy = self.retask_busy.load(Ordering::Relaxed);
                            ui.horizontal_wrapped(|ui| {
                                let apply_btn = egui::Button::new(
                                    egui::RichText::new(if busy {
                                        "Applying..."
                                    } else {
                                        "Apply & Save Across Reboot"
                                    })
                                    .color(pal.accent_fg)
                                    .strong(),
                                )
                                .fill(pal.accent);
                                if ui.add_enabled(!busy, apply_btn).clicked() {
                                    self.retask_busy.store(true, Ordering::Relaxed);
                                    *self.retask_status.lock() = None;
                                    if self.retask_selected_nid.is_some() && !self.prefs.simultaneous_wired_output {
                                        self.prefs.simultaneous_wired_output = true;
                                        prefs_changed = true;
                                    }
                                    let cap_cl = self.hw_cap.clone();
                                    let target_cl = self.retask_selected_nid.clone();
                                    let rep_cl = self.prefs.simultaneous_wired_output;
                                    let busy_cl = Arc::clone(&self.retask_busy);
                                    let status_cl = Arc::clone(&self.retask_status);
                                    let done_cl = Arc::clone(&self.retask_done);
                                    std::thread::spawn(move || {
                                        let res = audio_engine::linux_hardware::apply_jack_retask(
                                            &cap_cl,
                                            target_cl.as_deref(),
                                            rep_cl,
                                        );
                                        *status_cl.lock() = Some(res);
                                        done_cl.store(true, Ordering::Relaxed);
                                        busy_cl.store(false, Ordering::Relaxed);
                                    });
                                }

                                ui.add_space(6.0);
                                if ui.add_enabled(!busy, egui::Button::new("Reset to Factory")).clicked() {
                                    self.retask_selected_nid = None;
                                    self.retask_busy.store(true, Ordering::Relaxed);
                                    *self.retask_status.lock() = None;
                                    let cap_cl = self.hw_cap.clone();
                                    let busy_cl = Arc::clone(&self.retask_busy);
                                    let status_cl = Arc::clone(&self.retask_status);
                                    let done_cl = Arc::clone(&self.retask_done);
                                    std::thread::spawn(move || {
                                        let res = audio_engine::linux_hardware::apply_jack_retask(
                                            &cap_cl,
                                            None,
                                            false,
                                        );
                                        *status_cl.lock() = Some(res);
                                        done_cl.store(true, Ordering::Relaxed);
                                        busy_cl.store(false, Ordering::Relaxed);
                                    });
                                }
                            });

                            if let Some(res) = self.retask_status.lock().clone() {
                                ui.add_space(8.0);
                                match res {
                                    Ok(msg) => {
                                        ui.add(egui::Label::new(egui::RichText::new(msg).size(12.0).color(pal.success)).wrap());
                                    }
                                    Err(err) => {
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(err)
                                                    .size(12.0)
                                                    .color(Color32::from_rgb(240, 100, 100)),
                                            )
                                            .wrap(),
                                        );
                                    }
                                }
                            }
                        }
                    });
                    ui.add_space(10.0);
                }

                #[cfg(target_os = "macos")]
                {
                    let w0 = wave_offset(hw_ref_e, 0.0) + wave_offset(eng_ref_e, 0.0);
                    if w0 > 0.1 {
                        ui.add_space(w0);
                    }

                    // 1. Native macOS CoreAudio Engine & Hardware Status
                    studio_card(ui, pal, |ui| {
                        let left_w = (ui.available_width() - 168.0).max(120.0);
                        ui.horizontal(|ui| {
                            ui.allocate_ui(Vec2::new(left_w, 0.0), |ui| {
                                ui.vertical(|ui| {
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new("macOS CoreAudio Multi-Output Engine")
                                                .size(15.0)
                                                .strong(),
                                        )
                                        .wrap(),
                                    );
                                    let badge_col = if self.macos_status.multi_output_active {
                                        pal.success
                                    } else {
                                        pal.accent
                                    };
                                    let badge_text = if self.macos_status.multi_output_active {
                                        format!(
                                            "Multi-Output Active  •  {} Outputs Synced",
                                            self.macos_status.active_subdevice_count
                                        )
                                    } else {
                                        format!(
                                            "CoreAudio Ready  •  {}  •  macOS {}",
                                            self.macos_status.arch_label,
                                            self.macos_status.macos_version
                                        )
                                    };
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(badge_text)
                                                .size(12.5)
                                                .strong()
                                                .color(badge_col),
                                        )
                                        .wrap(),
                                    );
                                });
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if refresh_action_button(
                                    ui,
                                    pal,
                                    "Rescan Hardware",
                                    "Rescanning...",
                                    hw_ref_e,
                                    152.0,
                                ) {
                                    self.refresh_all();
                                    self.macos_status = audio_engine::macos_coreaudio::inspect_macos_audio_status();
                                    self.hw_refresh_time = Instant::now();
                                    self.engine_toast = Some((
                                        format!(
                                            "CoreAudio rescanned — {} output device(s) detected on {}.",
                                            self.devices.iter().filter(|d| d.connected).count(),
                                            self.macos_status.arch_label
                                        ),
                                        Instant::now(),
                                    ));
                                }
                            });
                        });

                        ui.add_space(6.0);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&self.macos_status.detail)
                                    .size(12.0)
                                    .color(pal.text_secondary),
                            )
                            .wrap(),
                        );
                        ui.add_space(6.0);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(format!(
                                    "Master Clock: {}  •  Drift Compensation: {}  •  Sample Rate: {} Hz",
                                    self.macos_status.master_clock_name,
                                    if self.macos_status.drift_compensation_enabled {
                                        "Active (Max Quality)"
                                    } else {
                                        "Auto on Multi-Output"
                                    },
                                    self.macos_status.sample_rate
                                ))
                                .size(12.0)
                                .color(pal.text_secondary),
                            )
                            .wrap(),
                        );
                    });
                    ui.add_space(10.0);

                    let w1 = wave_offset(hw_ref_e, 0.06) + wave_offset(eng_ref_e, 0.06);
                    if w1 > 0.1 {
                        ui.add_space(w1);
                    }

                    // 2. macOS Multi-Output Aggregate & Delay Sync Controls
                    studio_card(ui, pal, |ui| {
                        ui.label(
                            egui::RichText::new("CoreAudio Multi-Output & Delay Sync")
                                .size(15.0)
                                .strong(),
                        );
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(
                                    "When 2 or more outputs (such as Bluetooth headphones + MacBook speakers or USB DAC) are enabled in Home or Outputs, Sonic Bridge builds a native CoreAudio Multi-Output Aggregate Device with hardware drift compensation and per-device 0–500 ms latency synchronization.",
                                )
                                .size(12.0)
                                .color(pal.text_secondary),
                            )
                            .wrap(),
                        );
                        ui.add_space(10.0);
                        ui.horizontal_wrapped(|ui| {
                            let sync_btn = egui::Button::new(
                                egui::RichText::new("Rebuild Multi-Output Sync")
                                    .color(pal.accent_fg)
                                    .strong(),
                            )
                            .fill(pal.accent);
                            if ui.add(sync_btn).clicked() {
                                let ok = audio_engine::macos_coreaudio::sync_multi_output_routing(&self.devices);
                                self.macos_status = audio_engine::macos_coreaudio::inspect_macos_audio_status();
                                self.engine_toast = Some((
                                    if ok {
                                        "CoreAudio Multi-Output routing rebuilt with active drift & delay sync.".to_string()
                                    } else {
                                        "Select 2 or more connected outputs in Home/Outputs to activate Multi-Output.".to_string()
                                    },
                                    Instant::now(),
                                ));
                            }
                            ui.add_space(6.0);
                            if ui.button("Restore macOS Default Output").clicked() {
                                audio_engine::macos_coreaudio::cleanup_multi_output_on_exit();
                                self.refresh_all();
                                self.macos_status = audio_engine::macos_coreaudio::inspect_macos_audio_status();
                                self.engine_toast = Some((
                                    "Removed Sonic Bridge Multi-Output and restored macOS default output.".to_string(),
                                    Instant::now(),
                                ));
                            }
                        });
                    });
                    ui.add_space(10.0);
                }

                let w2 = wave_offset(hw_ref_e, 0.12) + wave_offset(eng_ref_e, 0.12);
                if w2 > 0.1 {
                    ui.add_space(w2);
                }

                studio_card(ui, pal, |ui| {
                    let row_w = (ui.available_width() - 168.0).max(120.0);
                    ui.horizontal(|ui| {
                        ui.allocate_ui(Vec2::new(row_w, 0.0), |ui| {
                            ui.vertical(|ui| {
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new("Restart Audio Engine").size(14.5).strong(),
                                    )
                                    .wrap(),
                                );
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(
                                            "Unloads stale routing modules, rescans all speakers, headphones, and app streams, and re-applies your active output mode.",
                                        )
                                        .size(12.0)
                                        .color(pal.text_secondary),
                                    )
                                    .wrap(),
                                );
                            });
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if refresh_action_button(
                                ui,
                                pal,
                                "Restart Engine",
                                "Restarting...",
                                eng_ref_e,
                                152.0,
                            ) {
                                self.engine.restart_engine();
                                #[cfg(target_os = "linux")]
                                {
                                    self.hw_cap = audio_engine::linux_hardware::detect_motherboard_audio_capability();
                                }
                                #[cfg(target_os = "macos")]
                                {
                                    self.macos_status = audio_engine::macos_coreaudio::inspect_macos_audio_status();
                                }
                                self.refresh_all();
                                self.engine_restart_time = Instant::now();
                                self.engine_toast = Some((
                                    "Audio engine restarted — audio routing, hardware & apps refreshed.".to_string(),
                                    Instant::now(),
                                ));
                            }
                        });
                    });
                });

                #[cfg(target_os = "windows")]
                {
                    ui.add_space(10.0);
                    studio_card(ui, pal, |ui| {
                        let left_w = (ui.available_width() - 168.0).max(120.0);
                        let active_cnt = self.devices.iter().filter(|d| d.connected && d.enabled).count();
                        let connected_cnt = self.devices.iter().filter(|d| d.connected).count();
                        ui.horizontal(|ui| {
                            ui.allocate_ui(Vec2::new(left_w, 0.0), |ui| {
                                ui.vertical(|ui| {
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new("Windows WASAPI Multi-Output Engine")
                                                .size(15.0)
                                                .strong(),
                                        )
                                        .wrap(),
                                    );
                                    let badge_col = if active_cnt >= 2 { pal.success } else { pal.accent };
                                    let badge_txt = if active_cnt >= 2 {
                                        format!("WASAPI Loopback & Multi-Output Active  •  {active_cnt} Outputs Synced")
                                    } else {
                                        format!("WASAPI Core Audio Ready  •  {connected_cnt} Output Device(s) Detected")
                                    };
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(badge_txt)
                                                .size(12.5)
                                                .strong()
                                                .color(badge_col),
                                        )
                                        .wrap(),
                                    );
                                });
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if refresh_action_button(
                                    ui,
                                    pal,
                                    "Rescan Hardware",
                                    "Rescanning...",
                                    hw_ref_e,
                                    152.0,
                                ) {
                                    self.refresh_all();
                                    self.hw_refresh_time = Instant::now();
                                    self.engine_toast = Some((
                                        format!(
                                            "WASAPI endpoints rescanned — {} output device(s) detected.",
                                            self.devices.iter().filter(|d| d.connected).count()
                                        ),
                                        Instant::now(),
                                    ));
                                }
                            });
                        });
                        ui.add_space(6.0);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(
                                    "Captures system audio via WASAPI loopback and routes to all enabled Bluetooth, USB, HDMI, and 3.5mm outputs simultaneously with lock-free ring buffers, 0–500 ms per-device delay sync, and drift compensation.",
                                )
                                .size(12.0)
                                .color(pal.text_secondary),
                            )
                            .wrap(),
                        );
                    });
                    ui.add_space(10.0);
                    studio_card(ui, pal, |ui| {
                        if setting_toggle_row(
                            ui,
                            pal,
                            "WASAPI Exclusive Mode",
                            "Direct hardware access for wired USB DACs/interfaces (lowest latency, bypasses Windows mixer). Bluetooth automatically uses Shared Mode.",
                            &mut self.prefs.exclusive_mode,
                        ) {
                            prefs_changed = true;
                        }
                        ui.add_space(8.0);
                        if setting_toggle_row(
                            ui,
                            pal,
                            "Smart Bluetooth Sync",
                            "Automatically uses your Bluetooth device as the primary output when paired with wired speakers so you can dial in 0–500 ms Delay Sync on wired outputs to eliminate echo.",
                            &mut self.prefs.smart_bt_sync,
                        ) {
                            prefs_changed = true;
                        }
                    });
                }
            }
        }

        if prefs_changed {
            self.engine.update_preferences(self.prefs.clone());
        }
    }
}

fn main() -> eframe::Result<()> {
    #[cfg(target_os = "windows")]
    if !win_native::ensure_single_instance_or_focus_existing() {
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    if !linux_native::ensure_single_instance() {
        return Ok(());
    }

    let start_minimized = std::env::args().any(|a| a == "--minimized");
    let engine = Arc::new(
        AudioEngine::open(&db_path()).expect("failed to initialize SonicBridge AudioEngine"),
    );
    let options = eframe::NativeOptions {
        vsync: true,
        viewport: egui::ViewportBuilder::default()
            .with_title("Sonic Bridge")
            .with_app_id("com.sonicbridge.audio")
            .with_icon(Arc::new(build_window_icon()))
            .with_transparent(true)
            .with_visible(!start_minimized)
            .with_inner_size([1160.0, 740.0])
            .with_min_inner_size([920.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Sonic Bridge",
        options,
        Box::new(move |_cc| Ok(Box::new(SonicBridgeApp::new(engine, start_minimized)))),
    )
}
