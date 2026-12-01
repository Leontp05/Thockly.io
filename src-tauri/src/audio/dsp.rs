//! Offline DSP helpers. Everything here runs at PACK LOAD time (the "bake"
//! approach from ARCHITECTURE.md): samples are resampled, room-processed and
//! normalized once, so the real-time audio callback does zero extra work.

/// Resample mono audio with linear interpolation. Good enough for the small
/// pitch/rate deltas involved (44.1k -> 48k); sinc comes later if needed.
pub fn resample_linear(input: &[f32], from_rate: u32, to_rate: u32) -> Vec<f32> {
    if from_rate == to_rate || input.is_empty() {
        return input.to_vec();
    }
    let ratio = from_rate as f64 / to_rate as f64;
    let out_len = ((input.len() as f64) / ratio).floor() as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let src = i as f64 * ratio;
        let i0 = src as usize;
        let i1 = (i0 + 1).min(input.len() - 1);
        let frac = (src - i0 as f64) as f32;
        let a = input[i0];
        let b = input[i1];
        out.push(a + (b - a) * frac);
    }
    out
}

/// Room presets. Each produces a short stereo-symmetric (mono here) impulse
/// response that gets convolved onto every sample at load time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoomPreset {
    /// No effect at all — the raw pack sound.
    Desk,
    /// ~60 ms early-reflection tail: a desk with hard surfaces.
    SmallRoom,
    /// ~140 ms smoother tail: bigger, slightly padded space.
    Studio,
}

impl RoomPreset {
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "desk" | "Desk" => RoomPreset::Desk,
            "small_room" | "Small Room" => RoomPreset::SmallRoom,
            "studio" | "Studio" => RoomPreset::Studio,
            _ => return None,
        })
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            RoomPreset::Desk => "desk",
            RoomPreset::SmallRoom => "small_room",
            RoomPreset::Studio => "studio",
        }
    }

    fn length_ms(&self) -> f32 {
        match self {
            RoomPreset::Desk => 0.0,
            RoomPreset::SmallRoom => 60.0,
            RoomPreset::Studio => 140.0,
        }
    }
}

/// Deterministic impulse response: decaying, one-pole low-passed noise plus a
/// couple of sparse early reflections. Deterministic so tests are reproducible.
pub fn room_impulse(preset: RoomPreset, sample_rate: u32) -> Vec<f32> {
    let len = (sample_rate as f32 * preset.length_ms() / 1000.0) as usize;
    if len == 0 {
        return vec![1.0];
    }
    // xorshift for determinism (no rand dependency needed here).
    let mut seed: u64 = 0x9E3779B97F4A7C15;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed as f64 / u64::MAX as f64) * 2.0 - 1.0
    };

    let mut ir = vec![0.0f32; len];
    ir[0] = 1.0; // dry component
    // sparse early reflections
    for (pos_ms, g) in [(7.0, 0.5), (11.0, 0.35), (19.0, 0.22), (27.0, 0.14)] {
        let p = (sample_rate as f32 * pos_ms / 1000.0) as usize;
        if p < len {
            ir[p] += g;
        }
    }
    // diffuse tail: low-passed noise with exponential decay (~ -18 dB / 50 ms)
    let mut lp = 0.0f32;
    for i in 1..len {
        let t_ms = i as f32 / sample_rate as f32 * 1000.0;
        let decay = (-t_ms * 18.0 / 50.0 * 2.302585).exp();
        lp += 0.25 * (next() as f32 - lp); // one-pole LP at ~few kHz
        ir[i] += lp * decay * 0.35;
    }
    ir
}

/// Full-rate convolution (O(n*m) but n,m are small: <= 4.3k * ~7k at worst —
/// a few tens of ms per sample, done once at pack load).
pub fn convolve(input: &[f32], ir: &[f32]) -> Vec<f32> {
    if ir.len() <= 1 {
        return input.to_vec();
    }
    let mut out = vec![0.0f32; input.len() + ir.len() - 1];
    for (i, &s) in input.iter().enumerate() {
        if s == 0.0 {
            continue;
        }
        for (j, &h) in ir.iter().enumerate() {
            out[i + j] += s * h;
        }
    }
    out.truncate(input.len().max(ir.len()));
    out
}

/// Normalize peak to `target` and apply a gentle soft clip as a safety net.
/// Returns true if clipping actually engaged (useful in tests).
pub fn normalize_and_limit(buf: &mut [f32], target: f32) -> bool {
    let peak = buf.iter().fold(0.0f32, |m, &s| m.max(s.abs()));
    let mut clipped = false;
    if peak > 1e-9 {
        let g = target / peak;
        for s in buf.iter_mut() {
            *s *= g;
            // tanh-style soft clip only if we are beyond the safety threshold
            if *s > 0.99 || *s < -0.99 {
                clipped = true;
                *s = s.tanh();
            }
        }
    }
    clipped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resample_identity_and_ratio() {
        let x = vec![0.0, 1.0, 0.5, -0.5];
        assert_eq!(resample_linear(&x, 48_000, 48_000), x);
        let y = resample_linear(&x, 44_100, 88_200);
        assert_eq!(y.len(), x.len() * 2);
    }

    #[test]
    fn room_impulse_is_deterministic_and_damped() {
        let a = room_impulse(RoomPreset::SmallRoom, 48_000);
        let b = room_impulse(RoomPreset::SmallRoom, 48_000);
        assert_eq!(a, b, "impulse must be deterministic");
        assert!(a[0] == 1.0);
        assert!(a.len() > 1000);
        // tail energy must be much smaller than head
        let head: f32 = a[..100].iter().map(|s| s * s).sum();
        let tail: f32 = a[a.len() - 100..].iter().map(|s| s * s).sum();
        assert!(tail < head * 0.01);
    }

    #[test]
    fn convolve_preserves_length_and_normalizes() {
        let x = vec![1.0, 0.0, 0.0, 0.0];
        let ir = vec![1.0, 0.5, 0.25];
        let y = convolve(&x, &ir);
        assert_eq!(y.len(), 4);
        let mut y = y;
        assert!(!normalize_and_limit(&mut y, 0.9));
        assert!((y[0] - 0.9).abs() < 1e-5);
    }

    #[test]
    fn presets_switch() {
        assert_eq!(RoomPreset::from_name("studio"), Some(RoomPreset::Studio));
        assert_eq!(RoomPreset::from_name("nonsense"), None);
    }
}
