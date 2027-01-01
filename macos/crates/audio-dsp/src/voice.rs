use crate::eq::{soft_limit, Biquad};
use serde::{Deserialize, Serialize};
use std::f32::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoicePresetKind {
    Natural,
    DeepVoice,
    DeepRadio,
    Robot,
    WalkieTalkie,
    Anonymous,
    Custom,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoiceChangerConfig {
    pub enabled: bool,
    pub preset: VoicePresetKind,
    /// Pitch shift in semitones (-12.0 to +12.0)
    pub pitch_semitones: f32,
    /// Formant / spectral tilt (-1.0 dark/deep to +1.0 bright/high)
    pub formant_shift: f32,
    /// Wet/dry effect intensity (0.0 to 1.0)
    pub effect_intensity: f32,
    /// Tone balance (-1.0 warm to +1.0 crisp)
    pub tone: f32,
    /// Saturation/distortion amount (0.0 to 1.0)
    pub distortion: f32,
    /// Ring-modulator carrier frequency in Hz (0.0 = off, 20..250 Hz = robot)
    pub robot_mod_hz: f32,
    /// 3-band voice EQ (Low 180Hz, Mid 1200Hz, High 4500Hz) in dB (-12..+12)
    pub eq_low_db: f32,
    pub eq_mid_db: f32,
    pub eq_high_db: f32,
    /// Optional bandpass radio/walkie-talkie filter
    pub bandpass_enabled: bool,
    /// Live local microphone monitoring
    pub monitor_enabled: bool,
    pub monitor_volume: f32,
}

impl VoiceChangerConfig {
    pub fn from_preset(preset: VoicePresetKind) -> Self {
        match preset {
            VoicePresetKind::Natural => Self {
                enabled: false,
                preset,
                pitch_semitones: 0.0,
                formant_shift: 0.0,
                effect_intensity: 0.0,
                tone: 0.0,
                distortion: 0.0,
                robot_mod_hz: 0.0,
                eq_low_db: 0.0,
                eq_mid_db: 0.0,
                eq_high_db: 0.0,
                bandpass_enabled: false,
                monitor_enabled: false,
                monitor_volume: 0.7,
            },
            VoicePresetKind::DeepVoice => Self {
                enabled: true,
                preset,
                pitch_semitones: -4.5,
                formant_shift: -0.45,
                effect_intensity: 1.0,
                tone: -0.25,
                distortion: 0.05,
                robot_mod_hz: 0.0,
                eq_low_db: 5.0,
                eq_mid_db: -1.5,
                eq_high_db: -2.0,
                bandpass_enabled: false,
                monitor_enabled: false,
                monitor_volume: 0.7,
            },
            VoicePresetKind::DeepRadio => Self {
                enabled: true,
                preset,
                pitch_semitones: -3.0,
                formant_shift: -0.35,
                effect_intensity: 1.0,
                tone: 0.15,
                distortion: 0.25,
                robot_mod_hz: 0.0,
                eq_low_db: 6.0,
                eq_mid_db: 2.5,
                eq_high_db: 3.0,
                bandpass_enabled: false,
                monitor_enabled: false,
                monitor_volume: 0.7,
            },
            VoicePresetKind::Robot => Self {
                enabled: true,
                preset,
                pitch_semitones: -1.0,
                formant_shift: 0.1,
                effect_intensity: 0.9,
                tone: 0.35,
                distortion: 0.2,
                robot_mod_hz: 65.0,
                eq_low_db: -2.0,
                eq_mid_db: 4.5,
                eq_high_db: 2.0,
                bandpass_enabled: false,
                monitor_enabled: false,
                monitor_volume: 0.7,
            },
            VoicePresetKind::WalkieTalkie => Self {
                enabled: true,
                preset,
                pitch_semitones: 0.0,
                formant_shift: 0.2,
                effect_intensity: 1.0,
                tone: 0.4,
                distortion: 0.45,
                robot_mod_hz: 0.0,
                eq_low_db: -10.0,
                eq_mid_db: 6.0,
                eq_high_db: -8.0,
                bandpass_enabled: true,
                monitor_enabled: false,
                monitor_volume: 0.7,
            },
            VoicePresetKind::Anonymous => Self {
                enabled: true,
                preset,
                pitch_semitones: -6.0,
                formant_shift: -0.65,
                effect_intensity: 1.0,
                tone: -0.3,
                distortion: 0.15,
                robot_mod_hz: 32.0,
                eq_low_db: 4.0,
                eq_mid_db: -2.0,
                eq_high_db: -3.0,
                bandpass_enabled: false,
                monitor_enabled: false,
                monitor_volume: 0.7,
            },
            VoicePresetKind::Custom => Self {
                enabled: true,
                preset,
                pitch_semitones: 0.0,
                formant_shift: 0.0,
                effect_intensity: 0.85,
                tone: 0.0,
                distortion: 0.0,
                robot_mod_hz: 0.0,
                eq_low_db: 0.0,
                eq_mid_db: 0.0,
                eq_high_db: 0.0,
                bandpass_enabled: false,
                monitor_enabled: false,
                monitor_volume: 0.7,
            },
        }
    }
}

impl Default for VoiceChangerConfig {
    fn default() -> Self {
        Self::from_preset(VoicePresetKind::Natural)
    }
}

/// Real-time dual-tap granular overlap-add pitch shifter + formant/tone/robot/radio voice processor.
/// Pre-allocates all buffers at construction time so real-time audio callbacks never allocate.
pub struct VoiceChangerDsp {
    sample_rate: f32,
    config: VoiceChangerConfig,
    delay_buf: Vec<f32>,
    write_pos: usize,
    phasor: f32,
    window_samples: f32,
    ring_phase: f32,
    eq_low: Biquad,
    eq_mid: Biquad,
    eq_high: Biquad,
    formant_low: Biquad,
    formant_high: Biquad,
    bandpass: Biquad,
}

impl VoiceChangerDsp {
    pub fn new(sample_rate: u32, config: VoiceChangerConfig) -> Self {
        let sr = sample_rate.max(8000) as f32;
        let window_samples = (sr * 0.032).round(); // 32 ms grain window for natural voice pitch
        let buf_len = (window_samples as usize * 4).max(4096);
        let mut dsp = Self {
            sample_rate: sr,
            config,
            delay_buf: vec![0.0; buf_len],
            write_pos: 0,
            phasor: 0.0,
            window_samples,
            ring_phase: 0.0,
            eq_low: Biquad::default(),
            eq_mid: Biquad::default(),
            eq_high: Biquad::default(),
            formant_low: Biquad::default(),
            formant_high: Biquad::default(),
            bandpass: Biquad::default(),
        };
        dsp.recompute_filters();
        dsp
    }

    pub fn set_config(&mut self, config: VoiceChangerConfig) {
        self.config = config;
        self.recompute_filters();
    }

    pub fn config(&self) -> &VoiceChangerConfig {
        &self.config
    }

    fn recompute_filters(&mut self) {
        let sr = self.sample_rate;
        let tone_db = self.config.tone.clamp(-1.0, 1.0) * 6.0;
        self.eq_low
            .set_lowshelf(sr, 180.0, (self.config.eq_low_db - tone_db * 0.5).clamp(-14.0, 14.0));
        self.eq_mid
            .set_peaking(sr, 1200.0, 1.0, self.config.eq_mid_db.clamp(-12.0, 12.0));
        self.eq_high
            .set_highshelf(sr, 4500.0, (self.config.eq_high_db + tone_db * 0.6).clamp(-14.0, 14.0));

        // Formant shift emulation via complementary vocal-tract resonance filters
        let f_shift = self.config.formant_shift.clamp(-1.0, 1.0);
        let f1_freq = 550.0 * 2.0_f32.powf(f_shift * 0.45);
        let f2_freq = 1750.0 * 2.0_f32.powf(f_shift * 0.55);
        self.formant_low.set_peaking(sr, f1_freq, 2.0, f_shift.abs() * 4.5);
        self.formant_high
            .set_peaking(sr, f2_freq, 2.2, f_shift * 5.0);

        self.bandpass.set_bandpass(sr, 1350.0, 1.1);
    }

    #[inline]
    fn read_linear(&self, delay_samples: f32) -> f32 {
        let len = self.delay_buf.len() as f32;
        let mut r = self.write_pos as f32 - delay_samples;
        while r < 0.0 {
            r += len;
        }
        let i0 = (r.floor() as usize) % self.delay_buf.len();
        let i1 = (i0 + 1) % self.delay_buf.len();
        let frac = r - r.floor();
        self.delay_buf[i0] * (1.0 - frac) + self.delay_buf[i1] * frac
    }

    /// Processes a mono microphone buffer in-place with zero allocations.
    pub fn process_mono_in_place(&mut self, samples: &mut [f32]) {
        if !self.config.enabled || self.config.effect_intensity <= 0.001 {
            return;
        }

        let wet_mix = self.config.effect_intensity.clamp(0.0, 1.0);
        let dry_mix = 1.0 - wet_mix;
        let pitch_ratio = 2.0_f32.powf(self.config.pitch_semitones.clamp(-12.0, 12.0) / 12.0);
        let phasor_inc = (1.0 - pitch_ratio) / self.window_samples;
        let use_pitch = self.config.pitch_semitones.abs() > 0.05;
        let use_robot = self.config.robot_mod_hz > 1.0;
        let ring_inc = 2.0 * PI * self.config.robot_mod_hz.clamp(0.0, 400.0) / self.sample_rate;
        let dist = self.config.distortion.clamp(0.0, 1.0);

        for s in samples.iter_mut() {
            let dry = *s;
            self.delay_buf[self.write_pos] = dry;

            // 1. Pitch shift via dual Hann-windowed delay taps
            let mut y = if use_pitch {
                let p1 = self.phasor;
                let p2 = (p1 + 0.5).fract();
                let w1 = 0.5 - 0.5 * (2.0 * PI * p1).cos();
                let w2 = 0.5 - 0.5 * (2.0 * PI * p2).cos();
                let d1 = p1 * self.window_samples + 1.0;
                let d2 = p2 * self.window_samples + 1.0;
                let s1 = self.read_linear(d1) * w1;
                let s2 = self.read_linear(d2) * w2;
                self.phasor = (self.phasor + phasor_inc).rem_euclid(1.0);
                s1 + s2
            } else {
                dry
            };

            self.write_pos = (self.write_pos + 1) % self.delay_buf.len();

            // 2. Formant shaping
            if self.config.formant_shift.abs() > 0.02 {
                y = self.formant_low.process(y);
                y = self.formant_high.process(y);
            }

            // 3. Robot ring modulation
            if use_robot {
                let carrier = self.ring_phase.sin();
                self.ring_phase = (self.ring_phase + ring_inc) % (2.0 * PI);
                y = y * 0.35 + (y * carrier) * 0.65;
            }

            // 4. Bandpass (Walkie-Talkie)
            if self.config.bandpass_enabled {
                y = self.bandpass.process(y) * 2.2;
            }

            // 5. Saturation / distortion
            if dist > 0.01 {
                let drive = 1.0 + dist * 8.0;
                y = (y * drive).tanh() / drive.tanh();
            }

            // 6. 3-band EQ & Tone
            y = self.eq_low.process(y);
            y = self.eq_mid.process(y);
            y = self.eq_high.process(y);

            *s = soft_limit(dry * dry_mix + y * wet_mix);
        }
    }
}
