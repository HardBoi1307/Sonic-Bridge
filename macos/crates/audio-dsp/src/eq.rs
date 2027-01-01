use serde::{Deserialize, Serialize};
use std::f32::consts::PI;

pub const EQ_BAND_FREQUENCIES: [f32; 10] = [
    31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];

#[derive(Debug, Clone, Copy)]
pub struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Default for Biquad {
    fn default() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            z1: 0.0,
            z2: 0.0,
        }
    }
}

impl Biquad {
    pub fn set_peaking(&mut self, sample_rate: f32, freq: f32, q: f32, gain_db: f32) {
        if gain_db.abs() < 0.05 {
            self.b0 = 1.0;
            self.b1 = 0.0;
            self.b2 = 0.0;
            self.a1 = 0.0;
            self.a2 = 0.0;
            return;
        }
        let a = 10.0_f32.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * (freq.clamp(20.0, sample_rate * 0.45)) / sample_rate;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q.max(0.1));

        let b0 = 1.0 + alpha * a;
        let b1 = -2.0 * cos_w0;
        let b2 = 1.0 - alpha * a;
        let a0 = 1.0 + alpha / a;
        let a1 = -2.0 * cos_w0;
        let a2 = 1.0 - alpha / a;

        self.b0 = b0 / a0;
        self.b1 = b1 / a0;
        self.b2 = b2 / a0;
        self.a1 = a1 / a0;
        self.a2 = a2 / a0;
    }

    pub fn set_bandpass(&mut self, sample_rate: f32, freq: f32, q: f32) {
        let w0 = 2.0 * PI * (freq.clamp(20.0, sample_rate * 0.45)) / sample_rate;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q.max(0.1));

        let b0 = alpha;
        let b1 = 0.0;
        let b2 = -alpha;
        let a0 = 1.0 + alpha;
        let a1 = -2.0 * cos_w0;
        let a2 = 1.0 - alpha;

        self.b0 = b0 / a0;
        self.b1 = b1 / a0;
        self.b2 = b2 / a0;
        self.a1 = a1 / a0;
        self.a2 = a2 / a0;
    }

    pub fn set_lowshelf(&mut self, sample_rate: f32, freq: f32, gain_db: f32) {
        let a = 10.0_f32.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * (freq.clamp(20.0, sample_rate * 0.45)) / sample_rate;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / 2.0 * 2.0_f32.sqrt();
        let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;

        let b0 = a * ((a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha);
        let b1 = 2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w0);
        let b2 = a * ((a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha);
        let a0 = (a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha;
        let a1 = -2.0 * ((a - 1.0) + (a + 1.0) * cos_w0);
        let a2 = (a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha;

        self.b0 = b0 / a0;
        self.b1 = b1 / a0;
        self.b2 = b2 / a0;
        self.a1 = a1 / a0;
        self.a2 = a2 / a0;
    }

    pub fn set_highshelf(&mut self, sample_rate: f32, freq: f32, gain_db: f32) {
        let a = 10.0_f32.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * (freq.clamp(20.0, sample_rate * 0.45)) / sample_rate;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / 2.0 * 2.0_f32.sqrt();
        let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;

        let b0 = a * ((a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha);
        let b1 = -2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w0);
        let b2 = a * ((a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha);
        let a0 = (a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha;
        let a1 = 2.0 * ((a - 1.0) - (a + 1.0) * cos_w0);
        let a2 = (a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha;

        self.b0 = b0 / a0;
        self.b1 = b1 / a0;
        self.b2 = b2 / a0;
        self.a1 = a1 / a0;
        self.a2 = a2 / a0;
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutputDspSettings {
    /// Linear volume 0.0..=1.5 (0% to 150% with preamp headroom)
    pub volume: f32,
    pub muted: bool,
    /// Left/Right channel balance: -1.0 (full left) to +1.0 (full right)
    pub balance: f32,
    pub eq_enabled: bool,
    /// 10-band EQ gains in dB (-12.0..=+12.0)
    pub eq_bands_db: [f32; 10],
    pub limiter_enabled: bool,
}

impl Default for OutputDspSettings {
    fn default() -> Self {
        Self {
            volume: 1.0,
            muted: false,
            balance: 0.0,
            eq_enabled: false,
            eq_bands_db: [0.0; 10],
            limiter_enabled: true,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct LevelMeter {
    pub peak_l: f32,
    pub peak_r: f32,
    pub rms_l: f32,
    pub rms_r: f32,
    pub active: bool,
}

/// Per-output channel strip: 10-band EQ -> volume & L/R balance -> soft limiter -> level meter.
pub struct OutputChannelStrip {
    sample_rate: f32,
    settings: OutputDspSettings,
    filters_l: [Biquad; 10],
    filters_r: [Biquad; 10],
    last_meter: LevelMeter,
}

impl OutputChannelStrip {
    pub fn new(sample_rate: u32) -> Self {
        let mut strip = Self {
            sample_rate: sample_rate.max(8000) as f32,
            settings: OutputDspSettings::default(),
            filters_l: [Biquad::default(); 10],
            filters_r: [Biquad::default(); 10],
            last_meter: LevelMeter::default(),
        };
        strip.recompute_eq();
        strip
    }

    pub fn update_settings(&mut self, settings: OutputDspSettings) {
        let eq_changed = self.settings.eq_bands_db != settings.eq_bands_db;
        self.settings = settings;
        if eq_changed {
            self.recompute_eq();
        }
    }

    fn recompute_eq(&mut self) {
        for (i, &freq) in EQ_BAND_FREQUENCIES.iter().enumerate() {
            let db = self.settings.eq_bands_db[i].clamp(-12.0, 12.0);
            self.filters_l[i].set_peaking(self.sample_rate, freq, 1.41, db);
            self.filters_r[i].set_peaking(self.sample_rate, freq, 1.41, db);
        }
    }

    pub fn last_meter(&self) -> LevelMeter {
        self.last_meter
    }

    /// Processes interleaved stereo samples in-place with zero heap allocations.
    pub fn process_in_place(&mut self, samples: &mut [f32]) -> LevelMeter {
        let frames = samples.len() / 2;
        if frames == 0 {
            return self.last_meter;
        }
        if self.settings.muted {
            samples.fill(0.0);
            self.last_meter = LevelMeter::default();
            return self.last_meter;
        }

        let vol = self.settings.volume.clamp(0.0, 2.0);
        let bal = self.settings.balance.clamp(-1.0, 1.0);
        let gain_l = vol * if bal > 0.0 { 1.0 - bal } else { 1.0 };
        let gain_r = vol * if bal < 0.0 { 1.0 + bal } else { 1.0 };

        let mut peak_l = 0.0f32;
        let mut peak_r = 0.0f32;
        let mut sum_sq_l = 0.0f32;
        let mut sum_sq_r = 0.0f32;

        for f in 0..frames {
            let mut l = samples[f * 2];
            let mut r = samples[f * 2 + 1];

            if self.settings.eq_enabled {
                for b in 0..10 {
                    l = self.filters_l[b].process(l);
                    r = self.filters_r[b].process(r);
                }
            }

            l *= gain_l;
            r *= gain_r;

            if self.settings.limiter_enabled {
                // Smooth soft-clipping limiter above 0.92 threshold
                l = soft_limit(l);
                r = soft_limit(r);
            } else {
                l = l.clamp(-1.0, 1.0);
                r = r.clamp(-1.0, 1.0);
            }

            samples[f * 2] = l;
            samples[f * 2 + 1] = r;

            let al = l.abs();
            let ar = r.abs();
            if al > peak_l {
                peak_l = al;
            }
            if ar > peak_r {
                peak_r = ar;
            }
            sum_sq_l += l * l;
            sum_sq_r += r * r;
        }

        let rms_l = (sum_sq_l / frames as f32).sqrt();
        let rms_r = (sum_sq_r / frames as f32).sqrt();
        let meter = LevelMeter {
            peak_l,
            peak_r,
            rms_l,
            rms_r,
            active: peak_l > 0.002 || peak_r > 0.002,
        };
        self.last_meter = meter;
        meter
    }
}

#[inline]
pub fn soft_limit(x: f32) -> f32 {
    const THRESHOLD: f32 = 0.92;
    let ax = x.abs();
    if ax <= THRESHOLD {
        x
    } else {
        let excess = (ax - THRESHOLD) / (1.0 - THRESHOLD);
        let shaped = THRESHOLD + (1.0 - THRESHOLD) * excess.tanh();
        x.signum() * shaped.min(0.999)
    }
}
