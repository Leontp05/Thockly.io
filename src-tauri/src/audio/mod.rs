//! Real-time audio engine.
//!
//! THREAD / LOCK ARCHITECTURE (must stay allocation- and lock-free in the
//! callback):
//!
//! ```text
//! consumer thread                    audio callback (cpal / WASAPI)
//! ---------------                    ------------------------------
//! pack load (once)                        every buffer:
//!   decode -> bake (dsp)                   state.load()  (ArcSwap, atomic)
//!   state.store(new EngineState)  -->      for voice in voices (32):
//!                                             if active: mix sample
//! trigger() on key event:                 pos += ratio (resample)
//!   find inactive voice                   equal-power pan
//!   set atomics, active=true              push latency to rtrb ring
//! ```
//!
//! * `EngineState` (samples + pack metadata) lives behind `ArcSwap`:
//!   pack switches are one atomic pointer store — no gap, no glitch.
//! * A `Voice` is plain atomics. `active` uses Release on write / Acquire on
//!   read so the callback can never observe a half-initialized voice.
//! * The latency ring (`rtrb`) is SPSC: the audio callback is the sole
//!   producer (wrapped in a tiny UnsafeCell holder, documented below), a
//!   stats thread is the sole consumer.

pub mod dsp;

use arc_swap::ArcSwap;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use rtrb::Producer;
use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use windows::Win32::System::Performance::{
    QueryPerformanceCounter, QueryPerformanceFrequency,
};

pub use dsp::RoomPreset;

/// One decoded, baked mono sample. Always stored at the device sample rate.
pub struct PcmSample {
    pub data: Vec<f32>,
}

/// Immutable engine snapshot: the sample table plus the loaded pack metadata.
pub struct EngineState {
    pub samples: Vec<PcmSample>,
    pub pack: crate::packs::LoadedPack,
}

/// A playback voice. Pure atomics; no locks, no pointers.
struct Voice {
    active: AtomicBool,
    sample_idx: AtomicU32,
    pos_bits: AtomicU32,  // f32 read position in samples
    ratio_bits: AtomicU32, // f32 resample ratio per output frame
    gain_bits: AtomicU32,
    pan_bits: AtomicU32,
    start_us: AtomicU64, // hook timestamp, for latency accounting
    latency_done: AtomicBool,
}

impl Voice {
    const fn new() -> Self {
        Self {
            active: AtomicBool::new(false),
            sample_idx: AtomicU32::new(0),
            pos_bits: AtomicU32::new(0),
            ratio_bits: AtomicU32::new(0),
            gain_bits: AtomicU32::new(0),
            pan_bits: AtomicU32::new(0),
            start_us: AtomicU64::new(0),
            latency_done: AtomicBool::new(true),
        }
    }
}

/// Voice-pool size. 32 simultaneous voices is far beyond any typing rate and
/// costs almost nothing (32 atomic reads per buffer).
const MAX_VOICES: usize = 32;

/// Options for triggering one voice.
#[derive(Debug, Clone, Copy)]
pub struct TriggerOpts {
    pub sample_idx: usize,
    /// Linear gain 0..1 (post master volume).
    pub gain: f32,
    /// -1.0 (left) .. 1.0 (right).
    pub pan: f32,
    /// Pitch offset in cents, applied by resampling.
    pub pitch_cents: f32,
    /// Hook timestamp (us) carried through for latency stats.
    pub t_us: u64,
}

/// Wrapper allowing the audio callback to use an `rtrb::Producer` through a
/// shared reference. SAFETY: exactly one thread (the OS audio callback) ever
/// calls `with`, and cpal guarantees callbacks for one stream do not run
/// concurrently with themselves. The stats thread only owns the Consumer end.
struct RtProducer(UnsafeCell<Producer<u64>>);
unsafe impl Sync for RtProducer {}
impl RtProducer {
    fn new(p: Producer<u64>) -> Self {
        Self(UnsafeCell::new(p))
    }
    fn with<R>(&self, f: impl FnOnce(&mut Producer<u64>) -> R) -> R {
        // SAFETY: see unsafe impl Sync above — sole-producer discipline.
        f(unsafe { &mut *self.0.get() })
    }
}

pub struct AudioEngine {
    voices: Arc<Vec<Voice>>,
    state: Arc<ArcSwap<EngineState>>,
    latency_tx: Arc<RtProducer>,
    steal_cursor: AtomicU32, // round-robin steal pointer
    pub sample_rate: u32,
    pub channels: u16,
    // NOTE: the cpal `Stream` handle is deliberately NOT stored here. It is
    // !Send on WASAPI (it wraps a raw event HANDLE), which would poison
    // `AppState: Send` for Tauri-managed state. The stream must simply stay
    // alive for the process lifetime, so `new()` leaks it on purpose — the
    // same pattern already used for the latency-stats thread and hotkey
    // manager. Dropping the handle would stop the stream.
}

impl AudioEngine {
    /// Open the default output device (WASAPI shared mode) and start the
    /// stream. Exclusive mode is a config option for later.
    pub fn new() -> Result<Self, String> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or("no default audio output device found")?;
        let config: cpal::StreamConfig = device
            .default_output_config()
            .map_err(|e| format!("output config failed: {e}"))?
            .into();

        if config.channels != 1 && config.channels != 2 {
            return Err(format!("unsupported channel count {}", config.channels));
        }

        let voices: Arc<Vec<Voice>> = Arc::new(
            (0..MAX_VOICES).map(|_| Voice::new()).collect::<Vec<_>>(),
        );
        let state = Arc::new(ArcSwap::from_pointee(EngineState {
            samples: Vec::new(),
            pack: crate::packs::LoadedPack::empty(),
        }));

        let (producer, consumer) = rtrb::RingBuffer::<u64>::new(4096);
        let latency_tx = Arc::new(RtProducer::new(producer));

        let sample_rate = config.sample_rate.0;
        let channels = config.channels;
        let cb_voices = Arc::clone(&voices);
        let cb_state = Arc::clone(&state);
        let cb_latency = Arc::clone(&latency_tx);

        let err_fn = |e| eprintln!("[thockly] audio stream error: {e}");
        let stream = device
            .build_output_stream(
                &config,
                move |data: &mut [f32], _info| {
                    render(&cb_state, &cb_voices, &cb_latency, data, channels, sample_rate);
                },
                err_fn,
                None, // default buffer timeout; WASAPI shared mode
            )
            .map_err(|e| format!("failed to build output stream: {e}"))?;
        stream.play().map_err(|e| format!("failed to start stream: {e}"))?;
        // Leak the stream handle: it must outlive everything (see the struct
        // note above). Without this the stream would stop when the handle
        // drops, and the handle itself is !Send so it cannot be parked in
        // shared state either.
        std::mem::forget(stream);

        let stats = LatencyStatsThread::spawn(consumer);
        std::mem::forget(stats); // runs for the app lifetime

        Ok(Self {
            voices,
            state,
            latency_tx,
            steal_cursor: AtomicU32::new(0),
            sample_rate,
            channels,
        })
    }

    /// Atomically install a newly loaded pack. In-flight voices continue on
    /// the old snapshot until they finish; new triggers use the new one.
    pub fn install_pack(&self, samples: Vec<PcmSample>, pack: crate::packs::LoadedPack) {
        self.state.store(Arc::new(EngineState { samples, pack }));
    }

    /// Run `f` with a consistent snapshot of the engine state.
    pub fn with_pack<R>(&self, f: impl FnOnce(&EngineState) -> R) -> R {
        let g = self.state.load();
        f(&g)
    }

    /// Trigger one voice. Called from the consumer thread only — never from
    /// the audio callback, never from the hook.
    pub fn trigger(&self, o: TriggerOpts) {
        let voices = &*self.voices;
        // 1) prefer a free voice
        let chosen = voices
            .iter()
            .position(|v| !v.active.load(Ordering::Acquire))
            .unwrap_or_else(|| {
                // 2) steal: round-robin over the pool. At 10+ keys/s with
                //    <=90ms samples, collisions are rare.
                let n = voices.len() as u32;
                let idx = self.steal_cursor.fetch_add(1, Ordering::Relaxed) % n;
                idx as usize
            });
        let v = &voices[chosen];

        let ratio = (o.pitch_cents / 1200.0).exp2();
        v.sample_idx.store(o.sample_idx as u32, Ordering::Relaxed);
        v.pos_bits.store(0.0f32.to_bits(), Ordering::Relaxed);
        v.ratio_bits.store(ratio.to_bits(), Ordering::Relaxed);
        v.gain_bits.store(o.gain.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        v.pan_bits.store(o.pan.clamp(-1.0, 1.0).to_bits(), Ordering::Relaxed);
        v.start_us.store(o.t_us, Ordering::Relaxed);
        v.latency_done.store(false, Ordering::Relaxed);
        // Release: publish everything above before the callback can see `active`.
        v.active.store(true, Ordering::Release);
    }

    /// Silence all voices immediately (used by mute rules).
    pub fn all_off(&self) {
        for v in self.voices.iter() {
            v.active.store(false, Ordering::Relaxed);
        }
    }
}

/// THE AUDIO CALLBACK. No allocation, no locks, no syscalls beyond atomics.
fn render(
    state: &ArcSwap<EngineState>,
    voices: &[Voice],
    latency_tx: &RtProducer,
    data: &mut [f32],
    channels: u16,
    _sample_rate: u32,
) {
    data.fill(0.0);
    let guard = state.load(); // atomic pointer read; keeps snapshot alive
    let samples = &guard.samples;
    let frames = data.len() / channels as usize;

    for v in voices {
        if !v.active.load(Ordering::Acquire) {
            continue;
        }
        let idx = v.sample_idx.load(Ordering::Relaxed) as usize;
        let Some(sample) = samples.get(idx) else {
            // Sample table changed under us mid-voice (rare): end the voice.
            v.active.store(false, Ordering::Relaxed);
            continue;
        };
        let buf = &sample.data;
        let mut pos = f32::from_bits(v.pos_bits.load(Ordering::Relaxed));
        let ratio = f32::from_bits(v.ratio_bits.load(Ordering::Relaxed));
        let gain = f32::from_bits(v.gain_bits.load(Ordering::Relaxed));
        let pan = f32::from_bits(v.pan_bits.load(Ordering::Relaxed));

        // Equal-power pan law.
        let theta = (pan * 0.5 + 0.5) * std::f32::consts::FRAC_PI_2;
        let gl = theta.cos() * gain;
        let gr = theta.sin() * gain;

        let mut ended = false;
        for f in 0..frames {
            let i = pos as usize;
            if i + 1 >= buf.len() {
                ended = true;
                break;
            }
            let frac = pos - i as f32;
            let s = buf[i] * (1.0 - frac) + buf[i + 1] * frac;
            match channels {
                2 => {
                    data[f * 2] += s * gl;
                    data[f * 2 + 1] += s * gr;
                }
                _ => {
                    data[f] += s * (gl + gr) * 0.5;
                }
            }
            pos += ratio;
        }

        if ended {
            v.active.store(false, Ordering::Relaxed);
        } else {
            v.pos_bits.store(pos.to_bits(), Ordering::Relaxed);
        }

        // Latency accounting: one measurement per voice, at first render.
        if !v.latency_done.swap(true, Ordering::Relaxed) {
            let t_hook = v.start_us.load(Ordering::Relaxed);
            if t_hook > 0 {
                let delta = audio_now_us().saturating_sub(t_hook);
                latency_tx.with(|p| {
                    let _ = p.push(delta); // full ring -> drop, never block
                });
            }
        }
    }
}

/// QPC timestamp in microseconds — the SAME clock and unit as
/// `input::now_us()`, so a hook timestamp can be subtracted from it directly.
/// Usable from the audio callback: two user-mode counter reads, no
/// allocation, no locks.
pub fn audio_now_us() -> u64 {
    let mut freq = 0i64;
    let mut counter = 0i64;
    unsafe {
        let _ = QueryPerformanceFrequency(&mut freq);
        let _ = QueryPerformanceCounter(&mut counter);
    }
    if freq <= 0 {
        return 0;
    }
    ((counter as u128 * 1_000_000u128) / freq as u128) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Regression: this used to return raw QPC *ticks* while the hook
    /// timestamp is scaled to microseconds, so every latency sample was off
    /// by an uptime-dependent amount (the two units differ ~10x on a 10 MHz
    /// QPC) and the printed p50/p95/p99 were meaningless.
    #[test]
    fn render_clock_shares_unit_with_hook_clock() {
        let before = crate::input::now_us();
        let render = audio_now_us();
        let after = crate::input::now_us();
        assert!(
            before <= render && render <= after,
            "render clock {render} must fall between hook-clock reads {before}..={after}"
        );
    }
}

/// Background thread computing hook->render latency percentiles.
/// Prints p50/p95/p99 every 100 measured keypresses (debug builds).
struct LatencyStatsThread {
    _handle: std::thread::JoinHandle<()>,
}

impl LatencyStatsThread {
    fn spawn(mut consumer: rtrb::Consumer<u64>) -> Self {
        let handle = std::thread::Builder::new()
            .name("thockly-latency".into())
            .spawn(move || {
                let mut samples: Vec<u64> = Vec::with_capacity(4096);
                loop {
                    while let Ok(d) = consumer.pop() {
                        samples.push(d);
                        if samples.len() >= 100 {
                            samples.sort_unstable();
                            let p = |q: f32| -> u64 {
                                let i = ((samples.len() as f32 - 1.0) * q).round() as usize;
                                samples[i.min(samples.len() - 1)]
                            };
                            #[cfg(debug_assertions)]
                            println!(
                                "[latency] hook->render us  p50={} p95={} p99={} (n=100)",
                                p(0.50),
                                p(0.95),
                                p(0.99)
                            );
                            samples.clear();
                        }
                    }
                    std::thread::sleep(std::time::Duration::from_millis(200));
                }
            })
            .expect("spawn latency stats thread");
        Self { _handle: handle }
    }
}
