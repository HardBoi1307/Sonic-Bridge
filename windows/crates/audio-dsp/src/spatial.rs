use crate::eq::soft_limit;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpatialEarMode {
    /// Normal stereo mix of local + remote computers
    StereoCombined,
    /// Left ear = Remote computer (e.g. Work Laptop), Right ear = Local PC
    LeftRemoteRightLocal,
    /// Left ear = Local PC, Right ear = Remote computer
    LeftLocalRightRemote,
    /// Remote only in stereo
    RemoteOnly,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpatialMixerConfig {
    pub mode: SpatialEarMode,
    pub local_volume: f32,
    pub remote_volume: f32,
    /// -1.0 (left) to +1.0 (right)
    pub balance: f32,
}

impl Default for SpatialMixerConfig {
    fn default() -> Self {
        Self {
            mode: SpatialEarMode::StereoCombined,
            local_volume: 1.0,
            remote_volume: 1.0,
            balance: 0.0,
        }
    }
}

/// Mixes interleaved stereo `local` and `remote` buffers into `output` according to Spatial Ear Separation settings.
/// Zero heap allocations.
pub fn mix_spatial_ear_separation(
    local: &[f32],
    remote: &[f32],
    output: &mut [f32],
    cfg: &SpatialMixerConfig,
) {
    let frames = (output.len() / 2).min(local.len() / 2).min(remote.len() / 2);
    let lv = cfg.local_volume.clamp(0.0, 1.5);
    let rv = cfg.remote_volume.clamp(0.0, 1.5);
    let bal = cfg.balance.clamp(-1.0, 1.0);
    let bal_l = if bal > 0.0 { 1.0 - bal } else { 1.0 };
    let bal_r = if bal < 0.0 { 1.0 + bal } else { 1.0 };

    for f in 0..frames {
        let ll = local[f * 2] * lv;
        let lr = local[f * 2 + 1] * lv;
        let rl = remote[f * 2] * rv;
        let rr = remote[f * 2 + 1] * rv;

        let (ol, or) = match cfg.mode {
            SpatialEarMode::StereoCombined => (ll + rl, lr + rr),
            SpatialEarMode::LeftRemoteRightLocal => (0.5 * (rl + rr), 0.5 * (ll + lr)),
            SpatialEarMode::LeftLocalRightRemote => (0.5 * (ll + lr), 0.5 * (rl + rr)),
            SpatialEarMode::RemoteOnly => (rl, rr),
        };

        output[f * 2] = soft_limit(ol * bal_l);
        output[f * 2 + 1] = soft_limit(or * bal_r);
    }
}
