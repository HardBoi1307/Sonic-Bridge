use nnnoiseless::DenoiseState;
use serde::{Deserialize, Serialize};
use std::time::Instant;

pub const RNNOISE_FRAME_SIZE: usize = DenoiseState::FRAME_SIZE; // 480 samples (10 ms @ 48 kHz)

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoiseSuppressionConfig {
    pub enabled: bool,
    /// Suppression wet/dry blend: 0.0 (off) to 1.0 (full RNNoise suppression)
    pub intensity: f32,
    pub input_monitoring: bool,
}

impl Default for NoiseSuppressionConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            intensity: 0.85,
            input_monitoring: false,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct NoiseSuppressionTelemetry {
    pub speech_probability: f32,
    pub cpu_percent: f32,
    pub last_frame_us: u64,
}

/// Real-time neural noise suppressor powered by RNNoise (`nnnoiseless`).
/// Expects 48 kHz mono float audio in [-1.0, 1.0] and internally buffers 480-sample (10 ms) frames.
pub struct NoiseSuppressor {
    state: Box<DenoiseState<'static>>,
    config: NoiseSuppressionConfig,
    in_scratch: [f32; RNNOISE_FRAME_SIZE],
    out_scratch: [f32; RNNOISE_FRAME_SIZE],
    telemetry: NoiseSuppressionTelemetry,
}

impl NoiseSuppressor {
    pub fn new(config: NoiseSuppressionConfig) -> Self {
        Self {
            state: DenoiseState::new(),
            config,
            in_scratch: [0.0; RNNOISE_FRAME_SIZE],
            out_scratch: [0.0; RNNOISE_FRAME_SIZE],
            telemetry: NoiseSuppressionTelemetry::default(),
        }
    }

    pub fn set_config(&mut self, config: NoiseSuppressionConfig) {
        self.config = config;
    }

    pub fn config(&self) -> &NoiseSuppressionConfig {
        &self.config
    }

    pub fn telemetry(&self) -> NoiseSuppressionTelemetry {
        self.telemetry
    }

    /// Processes a single 480-sample (10 ms @ 48 kHz) mono frame in-place.
    /// Zero heap allocations.
    pub fn process_frame_480(&mut self, samples: &mut [f32; RNNOISE_FRAME_SIZE]) -> f32 {
        if !self.config.enabled || self.config.intensity <= 0.001 {
            self.telemetry.cpu_percent = 0.0;
            self.telemetry.last_frame_us = 0;
            return 1.0;
        }

        let start = Instant::now();
        // nnnoiseless expects 16-bit PCM scale (-32768.0..32767.0)
        for i in 0..RNNOISE_FRAME_SIZE {
            self.in_scratch[i] = (samples[i] * 32767.0).clamp(-32768.0, 32767.0);
        }

        let vad = self.state.process_frame(&mut self.out_scratch, &self.in_scratch);
        let wet = self.config.intensity.clamp(0.0, 1.0);
        let dry = 1.0 - wet;

        for i in 0..RNNOISE_FRAME_SIZE {
            let denoised = (self.out_scratch[i] / 32767.0).clamp(-1.0, 1.0);
            samples[i] = samples[i] * dry + denoised * wet;
        }

        let elapsed_us = start.elapsed().as_micros() as u64;
        // 10 ms frame = 10,000 us real-time budget
        let cpu_pct = (elapsed_us as f32 / 10_000.0) * 100.0;
        self.telemetry = NoiseSuppressionTelemetry {
            speech_probability: vad,
            cpu_percent: cpu_pct,
            last_frame_us: elapsed_us,
        };
        vad
    }

    /// Convenience processor for arbitrary-length 48 kHz mono buffers (processes full 480-sample chunks).
    pub fn process_buffer(&mut self, samples: &mut [f32]) -> f32 {
        let mut last_vad = 0.0;
        let chunks = samples.len() / RNNOISE_FRAME_SIZE;
        for c in 0..chunks {
            let start = c * RNNOISE_FRAME_SIZE;
            let frame: &mut [f32; RNNOISE_FRAME_SIZE] =
                (&mut samples[start..start + RNNOISE_FRAME_SIZE])
                    .try_into()
                    .unwrap();
            last_vad = self.process_frame_480(frame);
        }
        last_vad
    }
}
