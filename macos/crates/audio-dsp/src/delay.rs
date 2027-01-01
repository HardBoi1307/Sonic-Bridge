use serde::{Deserialize, Serialize};

/// Sample-accurate stereo circular delay buffer for per-device latency compensation.
/// Supports positive delay from 0 ms up to `max_delay_ms` (default 500 ms) with smooth crossfade.
pub struct StereoDelayLine {
    buf: Vec<f32>,
    max_frames: usize,
    sample_rate: u32,
    write_frame: usize,
    current_delay_frames: usize,
    target_delay_frames: usize,
    crossfade_remaining: usize,
    crossfade_total: usize,
    prev_delay_frames: usize,
}

impl StereoDelayLine {
    pub fn new(sample_rate: u32, max_delay_ms: u32) -> Self {
        let sr = sample_rate.max(8000);
        let max_frames = ((sr as u64 * max_delay_ms.max(10) as u64) / 1000) as usize + 64;
        Self {
            buf: vec![0.0; max_frames * 2],
            max_frames,
            sample_rate: sr,
            write_frame: 0,
            current_delay_frames: 0,
            target_delay_frames: 0,
            crossfade_remaining: 0,
            crossfade_total: (sr / 100).max(64) as usize, // 10 ms de-click crossfade
            prev_delay_frames: 0,
        }
    }

    /// Sets delay in milliseconds (positive compensation). Smoothly crossfades to avoid clicks.
    pub fn set_delay_ms(&mut self, delay_ms: f32) {
        let clamped_ms = delay_ms.max(0.0);
        let frames = ((clamped_ms as f64 * self.sample_rate as f64) / 1000.0).round() as usize;
        let clamped_frames = frames.min(self.max_frames - 1);
        if clamped_frames != self.target_delay_frames {
            self.prev_delay_frames = self.current_delay_frames;
            self.target_delay_frames = clamped_frames;
            self.crossfade_remaining = self.crossfade_total;
        }
    }

    /// Sets delay immediately without crossfade (useful for initialization or deterministic tests).
    pub fn set_delay_ms_immediate(&mut self, delay_ms: f32) {
        let clamped_ms = delay_ms.max(0.0);
        let frames = ((clamped_ms as f64 * self.sample_rate as f64) / 1000.0).round() as usize;
        let clamped_frames = frames.min(self.max_frames - 1);
        self.current_delay_frames = clamped_frames;
        self.target_delay_frames = clamped_frames;
        self.prev_delay_frames = clamped_frames;
        self.crossfade_remaining = 0;
    }

    pub fn delay_ms(&self) -> f32 {
        (self.target_delay_frames as f64 * 1000.0 / self.sample_rate as f64) as f32
    }

    pub fn clear(&mut self) {
        self.buf.fill(0.0);
    }

    /// Processes interleaved stereo audio in-place with zero allocations.
    pub fn process_in_place(&mut self, samples: &mut [f32]) {
        let frames = samples.len() / 2;
        let max_f = self.max_frames;
        for f in 0..frames {
            let in_l = samples[f * 2];
            let in_r = samples[f * 2 + 1];

            let w = self.write_frame;
            self.buf[w * 2] = in_l;
            self.buf[w * 2 + 1] = in_r;

            let (out_l, out_r) = if self.crossfade_remaining > 0 {
                let alpha = 1.0 - (self.crossfade_remaining as f32 / self.crossfade_total as f32);
                let r_old = (w + max_f - self.prev_delay_frames) % max_f;
                let r_new = (w + max_f - self.target_delay_frames) % max_f;
                let ol = self.buf[r_old * 2] * (1.0 - alpha) + self.buf[r_new * 2] * alpha;
                let or = self.buf[r_old * 2 + 1] * (1.0 - alpha) + self.buf[r_new * 2 + 1] * alpha;
                self.crossfade_remaining -= 1;
                if self.crossfade_remaining == 0 {
                    self.current_delay_frames = self.target_delay_frames;
                }
                (ol, or)
            } else {
                let r = (w + max_f - self.current_delay_frames) % max_f;
                (self.buf[r * 2], self.buf[r * 2 + 1])
            };

            samples[f * 2] = out_l;
            samples[f * 2 + 1] = out_r;
            self.write_frame = (w + 1) % max_f;
        }
    }
}

/// Monitors clock drift and buffer health for an active output stream.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncTelemetry {
    pub configured_delay_ms: f32,
    pub estimated_drift_ms: f32,
    pub estimated_skew_ppm: f32,
    pub buffer_fill_ms: f32,
    pub underrun_count: u64,
    pub overrun_count: u64,
    pub synced: bool,
}

pub struct SyncDriftMonitor {
    target_fill_frames: f64,
    smoothed_fill_frames: f64,
    sample_rate: f64,
    ema_alpha: f64,
    estimated_skew_ppm: f64,
}

impl SyncDriftMonitor {
    pub fn new(sample_rate: u32, target_fill_ms: f32) -> Self {
        let sr = sample_rate.max(8000) as f64;
        let target = sr * (target_fill_ms as f64) / 1000.0;
        Self {
            target_fill_frames: target,
            smoothed_fill_frames: target,
            sample_rate: sr,
            ema_alpha: 0.05,
            estimated_skew_ppm: 0.0,
        }
    }

    /// Updates drift estimation from current ring-buffer fill level (in stereo frames).
    /// Returns a recommended gentle resampling correction in PPM.
    pub fn update(&mut self, current_fill_frames: usize) -> f64 {
        let cf = current_fill_frames as f64;
        self.smoothed_fill_frames =
            self.ema_alpha * cf + (1.0 - self.ema_alpha) * self.smoothed_fill_frames;
        let err_frames = self.smoothed_fill_frames - self.target_fill_frames;
        let err_ms = (err_frames * 1000.0) / self.sample_rate;
        // Proportional gentle clock-skew correction (capped at +/- 200 ppm = inaudible pitch shift)
        self.estimated_skew_ppm = (err_ms * 12.0).clamp(-200.0, 200.0);
        self.estimated_skew_ppm
    }

    pub fn snapshot(
        &self,
        configured_delay_ms: f32,
        underrun_count: u64,
        overrun_count: u64,
    ) -> SyncTelemetry {
        let fill_ms = (self.smoothed_fill_frames * 1000.0 / self.sample_rate) as f32;
        let target_ms = (self.target_fill_frames * 1000.0 / self.sample_rate) as f32;
        let drift_ms = fill_ms - target_ms;
        SyncTelemetry {
            configured_delay_ms,
            estimated_drift_ms: drift_ms,
            estimated_skew_ppm: self.estimated_skew_ppm as f32,
            buffer_fill_ms: fill_ms,
            underrun_count,
            overrun_count,
            synced: drift_ms.abs() < 5.0,
        }
    }
}

/// Estimates acoustic/loopback delay between a reference pulse/chirp and a recorded capture
/// using normalized cross-correlation. Returns `(delay_ms, confidence_0_to_1)`.
pub fn estimate_delay_ms_xcorr(
    reference: &[f32],
    captured: &[f32],
    sample_rate: u32,
    max_search_ms: u32,
) -> (f32, f32) {
    if reference.is_empty() || captured.is_empty() {
        return (0.0, 0.0);
    }
    let max_lag = ((sample_rate as u64 * max_search_ms as u64) / 1000) as usize;
    let max_lag = max_lag.min(captured.len().saturating_sub(1));
    let ref_energy: f64 = reference.iter().map(|&x| (x as f64) * (x as f64)).sum();
    if ref_energy < 1e-12 {
        return (0.0, 0.0);
    }

    let mut best_lag = 0usize;
    let mut best_corr = -1.0f64;

    for lag in 0..=max_lag {
        let len = reference.len().min(captured.len() - lag);
        if len < 16 {
            break;
        }
        let mut dot = 0.0f64;
        let mut cap_energy = 0.0f64;
        for i in 0..len {
            let r = reference[i] as f64;
            let c = captured[i + lag] as f64;
            dot += r * c;
            cap_energy += c * c;
        }
        let denom = (ref_energy * cap_energy).sqrt();
        if denom > 1e-12 {
            let norm = dot / denom;
            if norm > best_corr {
                best_corr = norm;
                best_lag = lag;
            }
        }
    }

    let delay_ms = (best_lag as f64 * 1000.0 / sample_rate.max(1) as f64) as f32;
    (delay_ms, best_corr.clamp(0.0, 1.0) as f32)
}
