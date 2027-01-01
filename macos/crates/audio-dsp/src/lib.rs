pub mod delay;
pub mod eq;
pub mod noise;
pub mod resampler;
pub mod ringbuf;
pub mod spatial;
pub mod voice;

pub use delay::{estimate_delay_ms_xcorr, StereoDelayLine, SyncDriftMonitor, SyncTelemetry};
pub use eq::{LevelMeter, OutputChannelStrip, OutputDspSettings, EQ_BAND_FREQUENCIES};
pub use noise::{NoiseSuppressionConfig, NoiseSuppressionTelemetry, NoiseSuppressor, RNNOISE_FRAME_SIZE};
pub use resampler::StereoResampler;
pub use ringbuf::{RingConsumer, RingProducer, SpscRingBuffer};
pub use spatial::{mix_spatial_ear_separation, SpatialEarMode, SpatialMixerConfig};
pub use voice::{VoiceChangerConfig, VoiceChangerDsp, VoicePresetKind};

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;

    #[test]
    fn ringbuf_push_pop_and_underrun_detection() {
        let (prod, cons) = SpscRingBuffer::new(512);
        let input = [0.25_f32, -0.5, 0.75, 1.0];
        assert_eq!(prod.push_slice(&input), 4);
        assert_eq!(cons.available_read(), 4);

        let mut out = [0.0_f32; 6];
        let read = cons.pop_slice(&mut out);
        assert_eq!(read, 4);
        assert_eq!(&out[..4], &input);
        assert_eq!(&out[4..], &[0.0, 0.0]);
        assert_eq!(cons.underrun_count(), 1);
    }

    #[test]
    fn delay_line_exact_millisecond_offset_and_xcorr_calibration() {
        let sr = 48_000u32;
        let mut delay = StereoDelayLine::new(sr, 500);
        delay.set_delay_ms_immediate(45.0);

        let total_frames = 4800; // 100 ms
        let mut reference_mono = vec![0.0_f32; total_frames];
        // Short chirp burst at frame 100..200
        for i in 0..100 {
            reference_mono[100 + i] = (2.0 * PI * 800.0 * (i as f32) / sr as f32).sin();
        }

        let mut stereo = vec![0.0_f32; total_frames * 2];
        for f in 0..total_frames {
            stereo[f * 2] = reference_mono[f];
            stereo[f * 2 + 1] = reference_mono[f];
        }
        delay.process_in_place(&mut stereo);

        let captured_mono: Vec<f32> = (0..total_frames).map(|f| stereo[f * 2]).collect();
        let (est_ms, conf) = estimate_delay_ms_xcorr(&reference_mono[100..250], &captured_mono[100..], sr, 100);
        assert!((est_ms - 45.0).abs() < 0.2, "expected ~45ms, got {est_ms}ms");
        assert!(conf > 0.95, "expected high correlation, got {conf}");
    }

    #[test]
    fn resampler_44100_to_48000_frame_ratio() {
        let mut rs = StereoResampler::new(44_100, 48_000);
        let in_frames = 441;
        let mut input = vec![0.0_f32; in_frames * 2];
        for f in 0..in_frames {
            let v = (2.0 * PI * 440.0 * f as f32 / 44_100.0).sin();
            input[f * 2] = v;
            input[f * 2 + 1] = v;
        }
        let mut output = vec![0.0_f32; 500 * 2];
        let written = rs.process(&input, &mut output);
        let out_frames = written / 2;
        assert!((out_frames as i32 - 480).abs() <= 2, "expected ~480 frames, got {out_frames}");
    }

    #[test]
    fn output_channel_strip_independent_volume_balance_and_eq() {
        let mut strip = OutputChannelStrip::new(48_000);
        let mut settings = OutputDspSettings::default();
        settings.volume = 0.5;
        settings.balance = -1.0; // full left
        settings.eq_enabled = true;
        settings.eq_bands_db[5] = 6.0; // +6dB at 1kHz
        strip.update_settings(settings);

        let mut buf = vec![0.4_f32; 960];
        let meter = strip.process_in_place(&mut buf);
        assert!(meter.peak_l > 0.1);
        assert!(meter.peak_r < 1e-6, "right channel should be silent at balance -1.0");
    }

    #[test]
    fn rnnoise_suppresses_stationary_noise() {
        let mut ns = NoiseSuppressor::new(NoiseSuppressionConfig {
            enabled: true,
            intensity: 1.0,
            input_monitoring: false,
        });
        // Feed 15 frames (150ms) of low-level white-ish fan noise so RNNoise converges
        let mut seed: u32 = 0x1234_5678;
        let mut last_rms_in = 0.0f32;
        let mut last_rms_out = 0.0f32;
        for _ in 0..80 {
            let mut frame = [0.0f32; RNNOISE_FRAME_SIZE];
            for s in frame.iter_mut() {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let u = ((seed >> 8) as f32 / 16_777_216.0) * 2.0 - 1.0;
                *s = u * 0.08;
            }
            last_rms_in = (frame.iter().map(|x| x * x).sum::<f32>() / frame.len() as f32).sqrt();
            ns.process_frame_480(&mut frame);
            last_rms_out = (frame.iter().map(|x| x * x).sum::<f32>() / frame.len() as f32).sqrt();
        }
        assert!(
            last_rms_out < last_rms_in * 0.7,
            "RNNoise should attenuate stationary noise: in={last_rms_in}, out={last_rms_out}"
        );
    }

    #[test]
    fn voice_changer_presets_transform_signal_cleanly() {
        for preset in [
            VoicePresetKind::Natural,
            VoicePresetKind::DeepVoice,
            VoicePresetKind::DeepRadio,
            VoicePresetKind::Robot,
            VoicePresetKind::WalkieTalkie,
            VoicePresetKind::Anonymous,
        ] {
            let mut vc = VoiceChangerDsp::new(48_000, VoiceChangerConfig::from_preset(preset));
            let mut buf: Vec<f32> = (0..1920)
                .map(|i| 0.4 * (2.0 * PI * 180.0 * i as f32 / 48_000.0).sin())
                .collect();
            vc.process_mono_in_place(&mut buf);
            assert!(buf.iter().all(|x| x.is_finite() && x.abs() <= 1.0));
        }
    }

    #[test]
    fn spatial_ear_separation_isolates_left_and_right() {
        let local = [0.6_f32, 0.6, 0.6, 0.6];
        let remote = [0.0_f32, 0.0, 0.0, 0.0];
        let mut out = [0.0_f32; 4];
        mix_spatial_ear_separation(
            &local,
            &remote,
            &mut out,
            &SpatialMixerConfig {
                mode: SpatialEarMode::LeftRemoteRightLocal,
                local_volume: 1.0,
                remote_volume: 1.0,
                balance: 0.0,
            },
        );
        assert!(out[0].abs() < 1e-6, "left ear (remote) must be silent");
        assert!((out[1] - 0.6).abs() < 0.01, "right ear (local) must carry local signal");
    }
}
