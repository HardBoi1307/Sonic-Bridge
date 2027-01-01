/// Real-time 4-point Hermite cubic stereo sample-rate converter.
/// Zero heap allocations during processing; supports 44.1 kHz, 48 kHz, 88.2 kHz, 96 kHz, etc.
#[derive(Debug, Clone)]
pub struct StereoResampler {
    in_rate: f64,
    out_rate: f64,
    ratio: f64,
    frac_pos: f64,
    // Last 4 stereo frames [L, R] for Hermite interpolation across block boundaries
    history: [[f32; 2]; 4],
}

impl StereoResampler {
    pub fn new(in_rate: u32, out_rate: u32) -> Self {
        let ir = in_rate.max(8000) as f64;
        let or = out_rate.max(8000) as f64;
        Self {
            in_rate: ir,
            out_rate: or,
            ratio: ir / or,
            frac_pos: 0.0,
            history: [[0.0; 2]; 4],
        }
    }

    pub fn set_rates(&mut self, in_rate: u32, out_rate: u32) {
        self.in_rate = in_rate.max(8000) as f64;
        self.out_rate = out_rate.max(8000) as f64;
        self.ratio = self.in_rate / self.out_rate;
    }

    /// Fine-tunes the ratio by parts-per-million for adaptive clock-drift compensation.
    pub fn set_drift_ppm(&mut self, ppm: f64) {
        let clamped = ppm.clamp(-500.0, 500.0);
        self.ratio = (self.in_rate / self.out_rate) * (1.0 + clamped * 1e-6);
    }

    #[inline]
    fn hermite(y0: f32, y1: f32, y2: f32, y3: f32, t: f32) -> f32 {
        let c0 = y1;
        let c1 = 0.5 * (y2 - y0);
        let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
        let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
        ((c3 * t + c2) * t + c1) * t + c0
    }

    /// Resamples interleaved stereo `input` into `output`.
    /// Returns the number of interleaved output samples written (always even).
    pub fn process(&mut self, input: &[f32], output: &mut [f32]) -> usize {
        let in_frames = input.len() / 2;
        let max_out_frames = output.len() / 2;
        if in_frames == 0 || max_out_frames == 0 {
            return 0;
        }

        // Fast bypass when rates match exactly
        if (self.ratio - 1.0).abs() < 1e-9 {
            let frames = in_frames.min(max_out_frames);
            output[..frames * 2].copy_from_slice(&input[..frames * 2]);
            // Keep history warm in case rate changes later
            let start = frames.saturating_sub(4);
            for (idx, f) in (start..frames).enumerate() {
                let h_idx = 4 - (frames - start) + idx;
                self.history[h_idx] = [input[f * 2], input[f * 2 + 1]];
            }
            return frames * 2;
        }

        let get_frame = |idx: isize, hist: &[[f32; 2]; 4], inp: &[f32]| -> [f32; 2] {
            if idx < 0 {
                let h = (4 + idx).clamp(0, 3) as usize;
                hist[h]
            } else {
                let u = (idx as usize).min(in_frames - 1);
                [inp[u * 2], inp[u * 2 + 1]]
            }
        };

        let mut out_f = 0usize;
        let mut pos = self.frac_pos;
        let limit = in_frames as f64;

        while pos < limit && out_f < max_out_frames {
            let i = pos.floor() as isize;
            let t = (pos - i as f64) as f32;
            let p0 = get_frame(i - 1, &self.history, input);
            let p1 = get_frame(i, &self.history, input);
            let p2 = get_frame(i + 1, &self.history, input);
            let p3 = get_frame(i + 2, &self.history, input);

            output[out_f * 2] = Self::hermite(p0[0], p1[0], p2[0], p3[0], t);
            output[out_f * 2 + 1] = Self::hermite(p0[1], p1[1], p2[1], p3[1], t);

            out_f += 1;
            pos += self.ratio;
        }

        self.frac_pos = pos - limit;
        if in_frames >= 4 {
            for k in 0..4 {
                let f = in_frames - 4 + k;
                self.history[k] = [input[f * 2], input[f * 2 + 1]];
            }
        } else {
            for f in 0..in_frames {
                self.history.rotate_left(1);
                self.history[3] = [input[f * 2], input[f * 2 + 1]];
            }
        }

        out_f * 2
    }
}
