// audio.rs — WASAPI audio output (via cpal) with a low-latency ring buffer,
// RTP/PTS-based A/V sync offset, and adaptive drift correction.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::HeapRb;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// Default steady-state audio buffer depth (55 ms nominal for Wi-Fi jitter).
const DEFAULT_TARGET_BUFFER_MS: f32 = 55.0;
/// Lower bound unlocked to 10 ms to support rhythm-game ultra-low-latency audio.
const MIN_BUFFER_MS: f32 = 10.0;
const MAX_BUFFER_MS: f32 = 600.0;
/// Threshold below which WASAPI requests its tightest fixed buffer (~5 ms).
const ULTRA_LOW_LATENCY_AUDIO_THRESHOLD_MS: f32 = 25.0;
/// Ring buffer capacity in milliseconds (headroom for up to +500 ms sync offset).
const RING_CAPACITY_MS: usize = 1000;

static AUDIO_ENABLED: AtomicBool = AtomicBool::new(false);
static AUDIO_MUTED: AtomicBool = AtomicBool::new(false);
static AUDIO_LIP_SYNC: AtomicBool = AtomicBool::new(true);
static AUDIO_VOLUME_BITS: AtomicU32 = AtomicU32::new(1.0_f32.to_bits());
static AUDIO_DELAY_MS: AtomicI32 = AtomicI32::new(0);
static AUDIO_TARGET_BUFFER_MS_BITS: AtomicU32 = AtomicU32::new(DEFAULT_TARGET_BUFFER_MS.to_bits());
static SELECTED_DEVICE_NAME: Mutex<Option<String>> = Mutex::new(None);
/// Incremented whenever output device or enabled state changes so sender.rs
/// can rebuild the WASAPI stream cleanly mid-session.
static DEVICE_GENERATION: AtomicU64 = AtomicU64::new(0);

// Live telemetry read by the UI and diagnostics
static STATS_ACTIVE: AtomicBool = AtomicBool::new(false);
static STATS_DEVICE_NAME: Mutex<String> = Mutex::new(String::new());
static STATS_SAMPLE_RATE: AtomicU32 = AtomicU32::new(0);
static STATS_CHANNELS: AtomicU32 = AtomicU32::new(0);
static STATS_BUFFER_MS_BITS: AtomicU32 = AtomicU32::new(0);
static STATS_TARGET_MS_BITS: AtomicU32 = AtomicU32::new(0);
static STATS_HW_LATENCY_MS_BITS: AtomicU32 = AtomicU32::new(0);
static STATS_AV_SYNC_MS_BITS: AtomicU32 = AtomicU32::new(f32::NAN.to_bits());
static STATS_DRIFT_PPM_BITS: AtomicU32 = AtomicU32::new(0);
static STATS_UNDERRUNS: AtomicU64 = AtomicU64::new(0);
static STATS_OVERRUNS: AtomicU64 = AtomicU64::new(0);

#[inline]
fn lock_unpoison<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Serialize, Clone)]
pub struct AudioDeviceInfo {
    pub name: String,
    pub is_default: bool,
}

#[derive(Serialize, Clone)]
pub struct AudioStats {
    pub active: bool,
    pub enabled: bool,
    pub muted: bool,
    pub device_name: String,
    pub sample_rate: u32,
    pub channels: u16,
    pub buffer_ms: f32,
    pub target_ms: f32,
    pub target_buffer_ms: f32,
    pub hw_latency_ms: f32,
    pub av_sync_ms: Option<f32>,
    pub drift_ppm: f32,
    pub underruns: u64,
    pub overruns: u64,
}

fn device_display_name(device: &cpal::Device) -> Option<String> {
    device
        .description()
        .ok()
        .map(|d| d.name().to_string())
        .filter(|s| !s.is_empty())
}

pub fn list_audio_devices() -> Vec<AudioDeviceInfo> {
    let host = cpal::default_host();
    let default_name = host
        .default_output_device()
        .and_then(|d| device_display_name(&d));

    let mut out = Vec::new();
    if let Ok(devices) = host.output_devices() {
        for dev in devices {
            if let Some(name) = device_display_name(&dev) {
                let is_default = default_name.as_deref() == Some(name.as_str());
                out.push(AudioDeviceInfo { name, is_default });
            }
        }
    }
    // Put default first, then alphabetical for stable dropdown ordering.
    out.sort_by(|a, b| b.is_default.cmp(&a.is_default).then_with(|| a.name.cmp(&b.name)));
    out
}

pub fn set_audio_enabled(enabled: bool) {
    let prev = AUDIO_ENABLED.swap(enabled, Ordering::AcqRel);
    if prev != enabled {
        DEVICE_GENERATION.fetch_add(1, Ordering::AcqRel);
    }
}

pub fn set_audio_device(device_name: Option<String>) {
    let normalized = device_name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let mut guard = lock_unpoison(&SELECTED_DEVICE_NAME);
    if *guard != normalized {
        *guard = normalized;
        DEVICE_GENERATION.fetch_add(1, Ordering::AcqRel);
    }
}

pub fn set_audio_volume(volume: f32) {
    let clamped = if volume.is_finite() {
        volume.clamp(0.0, 2.0)
    } else {
        1.0
    };
    AUDIO_VOLUME_BITS.store(clamped.to_bits(), Ordering::Release);
}

pub fn set_audio_muted(muted: bool) {
    AUDIO_MUTED.store(muted, Ordering::Release);
}

pub fn set_audio_delay_ms(delay_ms: i32) {
    AUDIO_DELAY_MS.store(delay_ms.clamp(-500, 500), Ordering::Release);
}

pub fn set_audio_lip_sync(enabled: bool) {
    AUDIO_LIP_SYNC.store(enabled, Ordering::Release);
}

pub fn set_audio_target_buffer_ms(ms: f32) {
    let clamped = if ms.is_finite() {
        ms.clamp(MIN_BUFFER_MS, MAX_BUFFER_MS)
    } else {
        DEFAULT_TARGET_BUFFER_MS
    };
    let prev = f32::from_bits(AUDIO_TARGET_BUFFER_MS_BITS.swap(clamped.to_bits(), Ordering::AcqRel));
    // Reopen WASAPI stream when crossing between standard and ultra-low-latency tiers
    // so BufferSize::Fixed is re-negotiated for the new latency budget.
    let prev_ultra = prev <= ULTRA_LOW_LATENCY_AUDIO_THRESHOLD_MS;
    let next_ultra = clamped <= ULTRA_LOW_LATENCY_AUDIO_THRESHOLD_MS;
    if prev_ultra != next_ultra {
        DEVICE_GENERATION.fetch_add(1, Ordering::AcqRel);
    }
}

pub fn audio_target_buffer_ms() -> f32 {
    let val = f32::from_bits(AUDIO_TARGET_BUFFER_MS_BITS.load(Ordering::Acquire));
    if val.is_finite() {
        val.clamp(MIN_BUFFER_MS, MAX_BUFFER_MS)
    } else {
        DEFAULT_TARGET_BUFFER_MS
    }
}

pub fn audio_stats() -> AudioStats {
    let av_sync = f32::from_bits(STATS_AV_SYNC_MS_BITS.load(Ordering::Acquire));
    let device_name = lock_unpoison(&STATS_DEVICE_NAME).clone();
    AudioStats {
        active: STATS_ACTIVE.load(Ordering::Acquire),
        enabled: AUDIO_ENABLED.load(Ordering::Acquire),
        muted: AUDIO_MUTED.load(Ordering::Acquire),
        device_name,
        sample_rate: STATS_SAMPLE_RATE.load(Ordering::Acquire),
        channels: STATS_CHANNELS.load(Ordering::Acquire) as u16,
        buffer_ms: f32::from_bits(STATS_BUFFER_MS_BITS.load(Ordering::Acquire)),
        target_ms: f32::from_bits(STATS_TARGET_MS_BITS.load(Ordering::Acquire)),
        target_buffer_ms: audio_target_buffer_ms(),
        hw_latency_ms: f32::from_bits(STATS_HW_LATENCY_MS_BITS.load(Ordering::Acquire)),
        av_sync_ms: av_sync.is_finite().then_some(av_sync),
        drift_ppm: f32::from_bits(STATS_DRIFT_PPM_BITS.load(Ordering::Acquire)),
        underruns: STATS_UNDERRUNS.load(Ordering::Acquire),
        overruns: STATS_OVERRUNS.load(Ordering::Acquire),
    }
}

pub fn is_audio_enabled() -> bool {
    AUDIO_ENABLED.load(Ordering::Acquire)
}

pub fn device_generation() -> u64 {
    DEVICE_GENERATION.load(Ordering::Acquire)
}

pub fn clear_stats() {
    STATS_ACTIVE.store(false, Ordering::Release);
    STATS_BUFFER_MS_BITS.store(0.0_f32.to_bits(), Ordering::Release);
    STATS_TARGET_MS_BITS.store(0.0_f32.to_bits(), Ordering::Release);
    STATS_HW_LATENCY_MS_BITS.store(0.0_f32.to_bits(), Ordering::Release);
    STATS_AV_SYNC_MS_BITS.store(f32::NAN.to_bits(), Ordering::Release);
    STATS_DRIFT_PPM_BITS.store(0.0_f32.to_bits(), Ordering::Release);
}

/// Shared atomic parameters exchanged lock-free with the real-time WASAPI callback.
struct CallbackState {
    /// Desired buffer fill in frames (updated by producer from delay_ms + A/V sync).
    target_frames: AtomicU32,
    /// EMA-smoothed hardware playback latency (`playback - callback` via cpal 0.18 QPC timestamp) in ms.
    hw_latency_ms_bits: AtomicU32,
}

#[inline(always)]
fn read_frame_from_ring_slices(s0: &[f32], s1: &[f32], offset: usize, dst: &mut [f32]) {
    let n = dst.len();
    let s0_len = s0.len();
    if offset + n <= s0_len {
        dst.copy_from_slice(&s0[offset..offset + n]);
    } else if offset >= s0_len {
        let off1 = offset - s0_len;
        dst.copy_from_slice(&s1[off1..off1 + n]);
    } else {
        let first_part = s0_len - offset;
        dst[..first_part].copy_from_slice(&s0[offset..]);
        dst[first_part..].copy_from_slice(&s1[..n - first_part]);
    }
}

struct RenderOutcome {
    buffer_ms: f32,
    target_ms: f32,
    drift_ppm: f32,
    underran: bool,
}

/// Real-time lock-free, zero-allocation resampling & drift-correction engine.
///
/// Consumes ring buffer memory via a single `as_slices()` snapshot and a single
/// `skip()` advance per callback (1 Acquire + 1 Release atomic op per callback
/// instead of 2 per sample).
struct AudioResampleEngine {
    sample_rate: u32,
    channels: usize,
    smoothed_fill_frames: f32,
    frac_pos: f64,
    prev_frame: Vec<f32>,
    curr_frame: Vec<f32>,
    buffering: bool,
    muted_ramp: f32,
}

impl AudioResampleEngine {
    fn new(sample_rate: u32, channels: usize, initial_target_frames: u32) -> Self {
        Self {
            sample_rate,
            channels,
            smoothed_fill_frames: initial_target_frames as f32,
            frac_pos: 0.0,
            prev_frame: vec![0.0_f32; channels],
            curr_frame: vec![0.0_f32; channels],
            buffering: true,
            muted_ramp: 0.0,
        }
    }

    fn render<C: Consumer<Item = f32>>(
        &mut self,
        consumer: &mut C,
        out_samples: &mut [f32],
        target_frames: f32,
        target_gain: f32,
    ) -> RenderOutcome {
        let channels = self.channels;
        if channels == 0 || self.sample_rate == 0 || out_samples.is_empty() {
            out_samples.fill(0.0);
            return RenderOutcome {
                buffer_ms: 0.0,
                target_ms: 0.0,
                drift_ppm: 0.0,
                underran: false,
            };
        }

        let out_frames = out_samples.len() / channels;
        let (s0, s1) = consumer.as_slices();
        let total_avail = s0.len() + s1.len();
        let avail_frames = total_avail / channels;
        let inv_sr_ms = 1000.0 / (self.sample_rate as f32);
        let buffer_ms = (avail_frames as f32) * inv_sr_ms;
        let target_ms = target_frames * inv_sr_ms;

        let mut cursor = 0usize;

        if self.buffering {
            let min_start = (target_frames as usize).max(out_frames + 2);
            if avail_frames < min_start {
                out_samples.fill(0.0);
                self.muted_ramp = 0.0;
                return RenderOutcome {
                    buffer_ms,
                    target_ms,
                    drift_ppm: 0.0,
                    underran: false,
                };
            }
            if total_avail >= channels {
                read_frame_from_ring_slices(s0, s1, cursor, &mut self.prev_frame);
                cursor += channels;
            } else {
                self.prev_frame.fill(0.0);
            }
            if total_avail - cursor >= channels {
                read_frame_from_ring_slices(s0, s1, cursor, &mut self.curr_frame);
                cursor += channels;
            } else {
                self.curr_frame.fill(0.0);
            }
            self.frac_pos = 0.0;
            self.smoothed_fill_frames = avail_frames as f32;
            self.buffering = false;
        }

        self.smoothed_fill_frames = self.smoothed_fill_frames * 0.985 + (avail_frames as f32) * 0.015;
        let error_frames = self.smoothed_fill_frames - target_frames;
        let deadband_ms = (target_ms * 0.15).clamp(2.0, 10.0);
        let deadband_frames = (self.sample_rate as f32) * (deadband_ms / 1000.0);

        let max_adj = if error_frames.abs() > (self.sample_rate as f32) * 0.04 {
            0.02
        } else {
            0.005
        };
        let rate_step: f64 = if error_frames.abs() <= deadband_frames {
            1.0
        } else {
            let adj = (error_frames / (self.sample_rate as f32 * 0.8)).clamp(-max_adj, max_adj);
            1.0 + adj as f64
        };
        let drift_ppm = ((rate_step - 1.0) * 1_000_000.0) as f32;

        let mut underran = false;

        if channels == 2 {
            // Register-resident stereo fast path (99% of WASAPI devices).
            let mut p0 = self.prev_frame[0];
            let mut p1 = self.prev_frame[1];
            let mut c0 = self.curr_frame[0];
            let mut c1 = self.curr_frame[1];
            let mut frac = self.frac_pos;
            let mut ramp = self.muted_ramp;
            let s0_len = s0.len();

            for dst_pair in out_samples[..out_frames * 2].as_chunks_mut::<2>().0 {
                ramp += (target_gain - ramp) * 0.01;

                while frac >= 1.0 {
                    if total_avail - cursor >= 2 {
                        p0 = c0;
                        p1 = c1;
                        if cursor + 2 <= s0_len {
                            c0 = s0[cursor];
                            c1 = s0[cursor + 1];
                        } else if cursor >= s0_len {
                            let o = cursor - s0_len;
                            c0 = s1[o];
                            c1 = s1[o + 1];
                        } else {
                            c0 = s0[cursor];
                            c1 = s1[0];
                        }
                        cursor += 2;
                        frac -= 1.0;
                    } else {
                        underran = true;
                        p0 *= 0.9;
                        p1 *= 0.9;
                        c0 = 0.0;
                        c1 = 0.0;
                        frac = 0.0;
                        break;
                    }
                }

                let t = frac as f32;
                dst_pair[0] = ((p0 + (c0 - p0) * t) * ramp).clamp(-1.0, 1.0);
                dst_pair[1] = ((p1 + (c1 - p1) * t) * ramp).clamp(-1.0, 1.0);
                frac += rate_step;
            }

            self.prev_frame[0] = p0;
            self.prev_frame[1] = p1;
            self.curr_frame[0] = c0;
            self.curr_frame[1] = c1;
            self.frac_pos = frac;
            self.muted_ramp = ramp;
        } else {
            for f in 0..out_frames {
                self.muted_ramp += (target_gain - self.muted_ramp) * 0.01;

                while self.frac_pos >= 1.0 {
                    if total_avail - cursor >= channels {
                        self.prev_frame.copy_from_slice(&self.curr_frame);
                        read_frame_from_ring_slices(s0, s1, cursor, &mut self.curr_frame);
                        cursor += channels;
                        self.frac_pos -= 1.0;
                    } else {
                        underran = true;
                        for ch in 0..channels {
                            self.prev_frame[ch] *= 0.9;
                            self.curr_frame[ch] = 0.0;
                        }
                        self.frac_pos = 0.0;
                        break;
                    }
                }

                let t = self.frac_pos as f32;
                let base = f * channels;
                for ch in 0..channels {
                    let sample =
                        self.prev_frame[ch] + (self.curr_frame[ch] - self.prev_frame[ch]) * t;
                    out_samples[base + ch] = (sample * self.muted_ramp).clamp(-1.0, 1.0);
                }
                self.frac_pos += rate_step;
            }
        }

        if cursor > 0 {
            consumer.skip(cursor);
        }

        if underran {
            self.buffering = true;
        }

        RenderOutcome {
            buffer_ms,
            target_ms,
            drift_ppm,
            underran,
        }
    }
}

/// Active WASAPI playback session backed by a lock-free SPSC ring buffer.
pub struct AudioPlayer {
    _stream: cpal::Stream,
    producer: ringbuf::HeapProd<f32>,
    sample_rate: u32,
    channels: usize,
    device_name: String,
    generation: u64,
    cb_state: Arc<CallbackState>,
    /// Smoothed A/V PTS delta (audio_pts - video_pts) in ms.
    smoothed_av_delta_ms: Option<f32>,
    /// Reusable conversion buffer for unaligned raw native-endian f32 byte slices.
    byte_decode_scratch: Vec<f32>,
}

impl AudioPlayer {
    /// Opens the currently selected WASAPI output device (or system default)
    /// and starts a low-latency playback stream.
    pub fn open() -> Result<Self, String> {
        let generation = device_generation();
        let host = cpal::default_host();
        let wanted_name = lock_unpoison(&SELECTED_DEVICE_NAME).clone();

        let device = if let Some(ref wanted) = wanted_name {
            host.output_devices()
                .map_err(|e| format!("failed to enumerate audio devices: {e}"))?
                .find(|d| device_display_name(d).as_deref() == Some(wanted.as_str()))
                .or_else(|| {
                    println!(
                        "audio: requested device '{wanted}' not found; falling back to default"
                    );
                    host.default_output_device()
                })
        } else {
            host.default_output_device()
        }
        .ok_or_else(|| "no audio output device available".to_string())?;

        let device_name =
            device_display_name(&device).unwrap_or_else(|| "Default Output".to_string());
        let supported = device
            .default_output_config()
            .map_err(|e| format!("failed to get default output config for '{device_name}': {e}"))?;

        let sample_rate = supported.sample_rate();
        let channels = supported.channels() as usize;
        if sample_rate == 0 || channels == 0 {
            return Err(format!(
                "invalid output config for '{device_name}' ({sample_rate} Hz, {channels} ch)"
            ));
        }
        let sample_format = supported.sample_format();
        let requested_fixed_frames = match supported.buffer_size() {
            cpal::SupportedBufferSize::Range { min, max } => {
                let desired_ms = if audio_target_buffer_ms() <= ULTRA_LOW_LATENCY_AUDIO_THRESHOLD_MS
                {
                    5u64
                } else {
                    10u64
                };
                let desired = ((sample_rate as u64 * desired_ms) / 1000).max(1);
                Some(desired.clamp(*min as u64, *max as u64) as u32)
            }
            cpal::SupportedBufferSize::Unknown => None,
        };
        let base_config: cpal::StreamConfig = supported.into();

        let initial_target_frames = compute_target_frames(sample_rate, 0.0);
        let cb_state = Arc::new(CallbackState {
            target_frames: AtomicU32::new(initial_target_frames),
            hw_latency_ms_bits: AtomicU32::new(0.0_f32.to_bits()),
        });

        let (stream, producer, active_buffer_mode) = if let Some(fixed_frames) =
            requested_fixed_frames
        {
            let mut fixed_cfg = base_config;
            fixed_cfg.buffer_size = cpal::BufferSize::Fixed(fixed_frames);
            match Self::build_stream_with_config(
                &device,
                &device_name,
                &fixed_cfg,
                sample_rate,
                channels,
                sample_format,
                initial_target_frames,
                Arc::clone(&cb_state),
            ) {
                Ok((stream, prod)) => (stream, prod, format!("Fixed({fixed_frames})")),
                Err(err) => {
                    println!(
                        "audio: Fixed({fixed_frames}) rejected on '{device_name}' ({err}); falling back to Default"
                    );
                    let (stream, prod) = Self::build_stream_with_config(
                        &device,
                        &device_name,
                        &base_config,
                        sample_rate,
                        channels,
                        sample_format,
                        initial_target_frames,
                        Arc::clone(&cb_state),
                    )?;
                    (stream, prod, "Default".to_string())
                }
            }
        } else {
            let (stream, prod) = Self::build_stream_with_config(
                &device,
                &device_name,
                &base_config,
                sample_rate,
                channels,
                sample_format,
                initial_target_frames,
                Arc::clone(&cb_state),
            )?;
            (stream, prod, "Default".to_string())
        };

        stream
            .play()
            .map_err(|e| format!("failed to start WASAPI output stream on '{device_name}': {e}"))?;

        STATS_ACTIVE.store(true, Ordering::Release);
        *lock_unpoison(&STATS_DEVICE_NAME) = device_name.clone();
        STATS_SAMPLE_RATE.store(sample_rate, Ordering::Release);
        STATS_CHANNELS.store(channels as u32, Ordering::Release);
        STATS_UNDERRUNS.store(0, Ordering::Release);
        STATS_OVERRUNS.store(0, Ordering::Release);

        println!(
            "audio: WASAPI playback started on '{device_name}' ({sample_rate} Hz, {channels} ch, {sample_format:?}, buf={active_buffer_mode}, target={:.0} ms)",
            audio_target_buffer_ms()
        );

        Ok(Self {
            _stream: stream,
            producer,
            sample_rate,
            channels,
            device_name,
            generation,
            cb_state,
            smoothed_av_delta_ms: None,
            byte_decode_scratch: Vec::new(),
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn build_stream_with_config(
        device: &cpal::Device,
        device_name: &str,
        config: &cpal::StreamConfig,
        sample_rate: u32,
        channels: usize,
        sample_format: cpal::SampleFormat,
        initial_target_frames: u32,
        cb_state_clone: Arc<CallbackState>,
    ) -> Result<(cpal::Stream, ringbuf::HeapProd<f32>), String> {
        let capacity_samples = (sample_rate as usize * RING_CAPACITY_MS / 1000) * channels;
        let rb = HeapRb::<f32>::new(capacity_samples.max(channels * 4096));
        let (producer, mut consumer) = rb.split();

        let mut engine = AudioResampleEngine::new(sample_rate, channels, initial_target_frames);
        let mut smoothed_hw_latency_ms: f32 = 0.0;

        let mut render_f32 = move |out_samples: &mut [f32], info: &cpal::OutputCallbackInfo| {
            let ts = info.timestamp();
            let raw_hw_ms = ts
                .playback
                .duration_since(ts.callback)
                .as_secs_f32()
                * 1000.0;
            if raw_hw_ms.is_finite() && (0.0..=200.0).contains(&raw_hw_ms) {
                smoothed_hw_latency_ms = if smoothed_hw_latency_ms <= 0.0 {
                    raw_hw_ms
                } else {
                    smoothed_hw_latency_ms * 0.92 + raw_hw_ms * 0.08
                };
                cb_state_clone
                    .hw_latency_ms_bits
                    .store(smoothed_hw_latency_ms.to_bits(), Ordering::Release);
                STATS_HW_LATENCY_MS_BITS
                    .store(smoothed_hw_latency_ms.to_bits(), Ordering::Relaxed);
            }

            let target_frames = cb_state_clone.target_frames.load(Ordering::Acquire) as f32;
            let muted = AUDIO_MUTED.load(Ordering::Acquire);
            let target_gain = if muted {
                0.0
            } else {
                f32::from_bits(AUDIO_VOLUME_BITS.load(Ordering::Acquire))
            };

            let outcome = engine.render(&mut consumer, out_samples, target_frames, target_gain);

            STATS_BUFFER_MS_BITS.store(outcome.buffer_ms.to_bits(), Ordering::Relaxed);
            STATS_TARGET_MS_BITS.store(outcome.target_ms.to_bits(), Ordering::Relaxed);
            STATS_DRIFT_PPM_BITS.store(outcome.drift_ppm.to_bits(), Ordering::Relaxed);
            if outcome.underran {
                STATS_UNDERRUNS.fetch_add(1, Ordering::Relaxed);
            }
        };

        let err_fn = |err: cpal::Error| eprintln!("audio: WASAPI stream error: {err}");
        // Pre-allocate 100 ms of f32 scratch before entering the real-time
        // WASAPI callback so I16/U16 format conversion never heap-allocates on
        // the audio thread.
        let rt_scratch_cap = ((sample_rate as usize / 10).max(4096)).saturating_mul(channels);

        let stream = match sample_format {
            cpal::SampleFormat::F32 => device.build_output_stream(
                *config,
                move |data: &mut [f32], info: &cpal::OutputCallbackInfo| render_f32(data, info),
                err_fn,
                None,
            ),
            cpal::SampleFormat::I16 => {
                let mut scratch = Vec::<f32>::with_capacity(rt_scratch_cap);
                device.build_output_stream(
                    *config,
                    move |data: &mut [i16], info: &cpal::OutputCallbackInfo| {
                        scratch.resize(data.len(), 0.0);
                        render_f32(&mut scratch, info);
                        for (dst, &src) in data.iter_mut().zip(scratch.iter()) {
                            *dst = (src * i16::MAX as f32) as i16;
                        }
                    },
                    err_fn,
                    None,
                )
            }
            cpal::SampleFormat::U16 => {
                let mut scratch = Vec::<f32>::with_capacity(rt_scratch_cap);
                device.build_output_stream(
                    *config,
                    move |data: &mut [u16], info: &cpal::OutputCallbackInfo| {
                        scratch.resize(data.len(), 0.0);
                        render_f32(&mut scratch, info);
                        for (dst, &src) in data.iter_mut().zip(scratch.iter()) {
                            *dst = ((src * 0.5 + 0.5) * u16::MAX as f32) as u16;
                        }
                    },
                    err_fn,
                    None,
                )
            }
            other => {
                return Err(format!(
                    "unsupported WASAPI sample format {other:?} on '{device_name}'"
                ));
            }
        }
        .map_err(|e| format!("failed to build WASAPI output stream on '{device_name}': {e}"))?;

        Ok((stream, producer))
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Pushes interleaved f32 samples (already resampled to `self.sample_rate`
    /// and `self.channels`) into the ring buffer, updating the A/V sync target.
    ///
    /// `av_delta_ms`: `(audio_pts - latest_video_pts) * 1000.0`, if both PTS
    /// values are known. Positive means audio packets are ahead of video.
    pub fn push_samples(&mut self, samples: &[f32], av_delta_ms: Option<f32>) {
        // Update smoothed A/V delta and target buffer depth, subtracting the
        // measured WASAPI hardware DAC playback latency from cpal 0.18's QPC
        // OutputCallbackInfo::timestamp() so software buffer + DAC latency align.
        let lip_sync = AUDIO_LIP_SYNC.load(Ordering::Acquire);
        let hw_latency_ms =
            f32::from_bits(self.cb_state.hw_latency_ms_bits.load(Ordering::Acquire));
        let sync_adjust_ms = if let Some(delta) = av_delta_ms {
            if delta.is_finite() && delta.abs() < 2000.0 {
                let calibrated = calibrate_av_delta_with_hw_latency(delta, hw_latency_ms);
                let s = match self.smoothed_av_delta_ms {
                    Some(prev) => prev * 0.9 + calibrated * 0.1,
                    None => calibrated,
                };
                self.smoothed_av_delta_ms = Some(s);
                STATS_AV_SYNC_MS_BITS.store(s.to_bits(), Ordering::Relaxed);
                // When lip-sync is enabled, allow compensating up to +260 ms
                // (covering H.264 encode+decode pipeline offset).
                if lip_sync { s.clamp(-25.0, 260.0) } else { 0.0 }
            } else {
                0.0
            }
        } else {
            0.0
        };

        let base_target_ms = audio_target_buffer_ms();
        let target_frames = compute_target_frames_with_base(self.sample_rate, base_target_ms, sync_adjust_ms);
        self.cb_state
            .target_frames
            .store(target_frames, Ordering::Release);

        if self.channels == 0 {
            return;
        }
        // Always push whole interleaved frames so L/R channel alignment in the
        // ring buffer can never drift even on partial/truncated slices.
        let aligned_len = (samples.len() / self.channels) * self.channels;
        if aligned_len == 0 {
            return;
        }

        // Hard overrun cap: tighter in ultra-low-latency rhythm-game mode so
        // network bursts never inflate latency past target + 45 ms.
        let occupied_frames = self.producer.occupied_len() / self.channels;
        let overrun_headroom_ms = if base_target_ms <= ULTRA_LOW_LATENCY_AUDIO_THRESHOLD_MS {
            45
        } else {
            120
        };
        let hard_cap_frames =
            target_frames as usize + (self.sample_rate as usize * overrun_headroom_ms / 1000);
        if occupied_frames > hard_cap_frames {
            STATS_OVERRUNS.fetch_add(1, Ordering::Relaxed);
            return;
        }

        let (_, overrun) = push_aligned_f32_frames(&mut self.producer, self.channels, samples);
        if overrun {
            STATS_OVERRUNS.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Zero-copy fast path for pushing native-endian packed `f32` PCM bytes
    /// (e.g. directly from FFmpeg `swr_convert` 32-byte-aligned output buffers)
    /// without allocating or copying into an intermediate `Vec<f32>`.
    /// Trims partial trailing bytes/channels cleanly and falls back to a reusable
    /// scratch buffer if `raw_bytes` is not 4-byte aligned (zero pointer-cast UB).
    pub fn push_ne_f32_bytes(&mut self, raw_bytes: &[u8], av_delta_ms: Option<f32>) {
        let mut scratch = std::mem::take(&mut self.byte_decode_scratch);
        let channels = self.channels;
        decode_or_borrow_ne_f32_samples(raw_bytes, channels, &mut scratch, |samples, _| {
            self.push_samples(samples, av_delta_ms);
        });
        self.byte_decode_scratch = scratch;
    }
}

/// Core alignment-safe decoder/borrower for native-endian packed `f32` PCM byte
/// slices shared by `AudioPlayer::push_ne_f32_bytes` and headless unit/integration
/// tests. Passes `(samples, used_zero_copy_aligned)` to `on_samples` with whole
/// multi-channel frames only, dropping any truncated 1..3 trailing bytes or
/// partial interleaved frames without UB.
pub(crate) fn decode_or_borrow_ne_f32_samples<F>(
    raw_bytes: &[u8],
    channels: usize,
    scratch: &mut Vec<f32>,
    on_samples: F,
) -> bool
where
    F: FnOnce(&[f32], bool),
{
    let Some(frame_bytes) = channels.checked_mul(std::mem::size_of::<f32>()) else {
        return false;
    };
    if frame_bytes == 0 {
        return false;
    }
    let usable_bytes = (raw_bytes.len() / frame_bytes) * frame_bytes;
    if usable_bytes == 0 {
        return false;
    }
    let slice = &raw_bytes[..usable_bytes];
    // Safety: `f32` has no invalid bit patterns and `align_to` splits out any
    // unaligned prefix/suffix bytes safely without constructing an unaligned `&[f32]`.
    let (prefix, aligned, suffix) = unsafe { slice.align_to::<f32>() };
    if prefix.is_empty() && suffix.is_empty() {
        on_samples(aligned, true);
        return true;
    }
    let sample_count = usable_bytes / std::mem::size_of::<f32>();
    scratch.clear();
    scratch.reserve(sample_count);
    for chunk in slice.as_chunks::<4>().0 {
        scratch.push(f32::from_ne_bytes(*chunk));
    }
    on_samples(scratch, false);
    true
}

impl Drop for AudioPlayer {
    fn drop(&mut self) {
        clear_stats();
        println!("audio: WASAPI playback stopped on '{}'", self.device_name);
    }
}

/// Pushes whole interleaved frames into `producer` while preserving the
/// `occupied_len() % channels == 0` invariant even when `samples` or vacant
/// capacity is not frame-aligned. Returns `(samples_written, had_overrun)`.
fn push_aligned_f32_frames<P: Producer<Item = f32>>(
    producer: &mut P,
    channels: usize,
    samples: &[f32],
) -> (usize, bool) {
    if channels == 0 {
        return (0, false);
    }
    let aligned_len = (samples.len() / channels) * channels;
    if aligned_len == 0 {
        return (0, false);
    }
    let vacant_aligned = (producer.vacant_len() / channels) * channels;
    let to_push = aligned_len.min(vacant_aligned);
    let written = if to_push > 0 {
        producer.push_slice(&samples[..to_push])
    } else {
        0
    };
    (written, written < aligned_len)
}

/// Subtracts measured DAC playback delay (`playback - callback`) from raw
/// audio-vs-video PTS delta so the ring buffer does not double-delay audio.
fn calibrate_av_delta_with_hw_latency(raw_av_delta_ms: f32, hw_latency_ms: f32) -> f32 {
    let hw = if hw_latency_ms.is_finite() {
        hw_latency_ms.clamp(0.0, 200.0)
    } else {
        0.0
    };
    raw_av_delta_ms - hw
}

fn compute_target_frames(sample_rate: u32, av_sync_adjust_ms: f32) -> u32 {
    compute_target_frames_with_base(sample_rate, audio_target_buffer_ms(), av_sync_adjust_ms)
}

fn compute_target_frames_with_base(sample_rate: u32, base_ms: f32, av_sync_adjust_ms: f32) -> u32 {
    let delay_ms = AUDIO_DELAY_MS.load(Ordering::Acquire) as f32;
    // In ultra-low-latency rhythm-game mode (<= 25 ms), never let negative A/V
    // sync offset shrink the ring buffer below `base_ms`, preventing underrun
    // storms against 20 ms Opus packet arrival jitter.
    let effective_sync_ms = if base_ms <= ULTRA_LOW_LATENCY_AUDIO_THRESHOLD_MS {
        av_sync_adjust_ms.max(0.0)
    } else {
        av_sync_adjust_ms
    };
    let floor_ms = if base_ms <= ULTRA_LOW_LATENCY_AUDIO_THRESHOLD_MS && delay_ms >= 0.0 {
        base_ms
    } else {
        MIN_BUFFER_MS
    };
    let total_ms = (base_ms + delay_ms + effective_sync_ms).clamp(floor_ms, MAX_BUFFER_MS);
    ((total_ms / 1000.0) * sample_rate as f32).round() as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// Reference implementation mirroring the pre-optimization per-sample
    /// `try_pop()` + `occupied_len()` loop for equivalence and benchmark comparison.
    struct LegacyResampleEngine {
        sample_rate: u32,
        channels: usize,
        smoothed_fill_frames: f32,
        frac_pos: f64,
        prev_frame: Vec<f32>,
        curr_frame: Vec<f32>,
        buffering: bool,
        muted_ramp: f32,
    }

    impl LegacyResampleEngine {
        fn new(sample_rate: u32, channels: usize, initial_target_frames: u32) -> Self {
            Self {
                sample_rate,
                channels,
                smoothed_fill_frames: initial_target_frames as f32,
                frac_pos: 0.0,
                prev_frame: vec![0.0_f32; channels],
                curr_frame: vec![0.0_f32; channels],
                buffering: true,
                muted_ramp: 0.0,
            }
        }

        fn render<C: Consumer<Item = f32>>(
            &mut self,
            consumer: &mut C,
            out_samples: &mut [f32],
            target_frames: f32,
            target_gain: f32,
        ) -> bool {
            let channels = self.channels;
            let out_frames = out_samples.len() / channels;
            let avail_frames = consumer.occupied_len() / channels;
            let target_ms = target_frames * 1000.0 / (self.sample_rate as f32);

            if self.buffering {
                let min_start = (target_frames as usize).max(out_frames + 2);
                if avail_frames < min_start {
                    out_samples.fill(0.0);
                    self.muted_ramp = 0.0;
                    return false;
                }
                for slot in &mut self.prev_frame[..channels] {
                    *slot = consumer.try_pop().unwrap_or(0.0);
                }
                for slot in &mut self.curr_frame[..channels] {
                    *slot = consumer.try_pop().unwrap_or(0.0);
                }
                self.frac_pos = 0.0;
                self.smoothed_fill_frames = avail_frames as f32;
                self.buffering = false;
            }

            self.smoothed_fill_frames =
                self.smoothed_fill_frames * 0.985 + (avail_frames as f32) * 0.015;
            let error_frames = self.smoothed_fill_frames - target_frames;
            let deadband_ms = (target_ms * 0.15).clamp(2.0, 10.0);
            let deadband_frames = (self.sample_rate as f32) * (deadband_ms / 1000.0);
            let max_adj = if error_frames.abs() > (self.sample_rate as f32) * 0.04 {
                0.02
            } else {
                0.005
            };
            let rate_step: f64 = if error_frames.abs() <= deadband_frames {
                1.0
            } else {
                let adj = (error_frames / (self.sample_rate as f32 * 0.8)).clamp(-max_adj, max_adj);
                1.0 + adj as f64
            };

            let mut underran = false;
            for f in 0..out_frames {
                self.muted_ramp += (target_gain - self.muted_ramp) * 0.01;
                while self.frac_pos >= 1.0 {
                    if consumer.occupied_len() >= channels {
                        self.prev_frame.copy_from_slice(&self.curr_frame);
                        for slot in &mut self.curr_frame[..channels] {
                            *slot = consumer.try_pop().unwrap_or(0.0);
                        }
                        self.frac_pos -= 1.0;
                    } else {
                        underran = true;
                        for ch in 0..channels {
                            self.prev_frame[ch] *= 0.9;
                            self.curr_frame[ch] = 0.0;
                        }
                        self.frac_pos = 0.0;
                        break;
                    }
                }
                let t = self.frac_pos as f32;
                let base = f * channels;
                for ch in 0..channels {
                    let sample =
                        self.prev_frame[ch] + (self.curr_frame[ch] - self.prev_frame[ch]) * t;
                    out_samples[base + ch] = (sample * self.muted_ramp).clamp(-1.0, 1.0);
                }
                self.frac_pos += rate_step;
            }
            if underran {
                self.buffering = true;
            }
            underran
        }
    }

    #[test]
    fn test_list_audio_devices_enumerates_wasapi() {
        let devices = list_audio_devices();
        println!("WASAPI output devices ({}):", devices.len());
        for d in &devices {
            println!("  - {} (default={})", d.name, d.is_default);
        }
        if std::env::var_os("CI").is_none() {
            assert!(!devices.is_empty(), "expected at least one WASAPI output device");
        }
    }

    #[test]
    fn test_target_frames_clamping() {
        set_audio_target_buffer_ms(55.0);
        set_audio_delay_ms(0);
        assert_eq!(compute_target_frames(48_000, 0.0), 2640); // 55 ms @ 48 kHz
        set_audio_delay_ms(200);
        assert_eq!(compute_target_frames(48_000, 0.0), 12_240); // 255 ms @ 48 kHz
        set_audio_delay_ms(-500);
        assert_eq!(compute_target_frames(48_000, 0.0), 480); // clamped to MIN_BUFFER_MS (10 ms)

        // Rhythm-game 20 ms preset & floor protection against negative A/V sync
        set_audio_delay_ms(0);
        set_audio_target_buffer_ms(20.0);
        assert_eq!(audio_target_buffer_ms(), 20.0);
        assert_eq!(compute_target_frames(48_000, 0.0), 960); // 20 ms @ 48 kHz
        assert_eq!(compute_target_frames(48_000, -15.0), 960); // floor stays at 20 ms

        // Manual 15 ms slider still supported
        set_audio_target_buffer_ms(15.0);
        assert_eq!(audio_target_buffer_ms(), 15.0);
        assert_eq!(compute_target_frames(48_000, -10.0), 720); // floor stays at 15 ms

        // Extreme clamping bounds [10, 600]
        set_audio_target_buffer_ms(3.0);
        assert_eq!(audio_target_buffer_ms(), 10.0);
        assert_eq!(compute_target_frames(48_000, 0.0), 480);

        set_audio_target_buffer_ms(999.0);
        assert_eq!(audio_target_buffer_ms(), 600.0);
        assert_eq!(compute_target_frames(48_000, 0.0), 28_800);

        // Restore default
        set_audio_target_buffer_ms(DEFAULT_TARGET_BUFFER_MS);
        set_audio_delay_ms(0);
    }

    #[test]
    fn test_hw_latency_calibration_reduces_effective_av_delta() {
        assert_eq!(calibrate_av_delta_with_hw_latency(35.0, 12.0), 23.0);
        assert_eq!(calibrate_av_delta_with_hw_latency(10.0, 0.0), 10.0);
        assert_eq!(calibrate_av_delta_with_hw_latency(20.0, f32::NAN), 20.0);
        assert_eq!(calibrate_av_delta_with_hw_latency(50.0, 500.0), -150.0);
    }

    #[test]
    fn test_push_aligned_f32_frames_preserves_channel_alignment() {
        // Capacity 5 on stereo (2 ch): max aligned fill is 4 samples (2 frames).
        let (mut prod, cons) = HeapRb::<f32>::new(5).split();
        let (w1, over1) = push_aligned_f32_frames(&mut prod, 2, &[1.0, 2.0, 3.0]);
        assert_eq!(w1, 2);
        assert!(!over1);
        assert_eq!(cons.occupied_len() % 2, 0);

        // Next push of 4 samples fits only 2 more aligned samples (vacant=3 -> aligned=2).
        let (w2, over2) = push_aligned_f32_frames(&mut prod, 2, &[4.0, 5.0, 6.0, 7.0]);
        assert_eq!(w2, 2);
        assert!(over2);
        assert_eq!(cons.occupied_len(), 4);
        assert_eq!(cons.occupied_len() % 2, 0);
    }

    #[test]
    fn test_ne_f32_bytes_aligned_unaligned_and_truncated_tail_safety() {
        let expected: [f32; 4] = [-0.75, 0.25, 0.5, -0.125]; // 2 stereo frames
        let mut aligned_u32 = [0u32; 6];
        let aligned_bytes: &mut [u8] = unsafe {
            std::slice::from_raw_parts_mut(aligned_u32.as_mut_ptr() as *mut u8, aligned_u32.len() * 4)
        };
        for (i, sample) in expected.iter().enumerate() {
            aligned_bytes[i * 4..(i + 1) * 4].copy_from_slice(&sample.to_ne_bytes());
        }
        // Trailing 3 garbage bytes after 2 stereo frames (16 + 3 = 19 bytes).
        aligned_bytes[16..19].copy_from_slice(&[0xDE, 0xAD, 0xBE]);

        // 1. 4-byte aligned buffer takes zero-copy branch without touching scratch.
        let (mut prod, mut cons) = HeapRb::<f32>::new(32).split();
        let mut scratch = Vec::new();
        let mut saw_zero_copy = false;
        assert!(decode_or_borrow_ne_f32_samples(
            &aligned_bytes[..19],
            2,
            &mut scratch,
            |samples, zero_copy| {
                saw_zero_copy = zero_copy;
                let (written, overrun) = push_aligned_f32_frames(&mut prod, 2, samples);
                assert_eq!(written, 4);
                assert!(!overrun);
            },
        ));
        assert!(saw_zero_copy, "4-byte aligned buffer must use zero-copy align_to path");
        assert_eq!(scratch.capacity(), 0, "aligned path must perform zero scratch allocations");
        let got: Vec<f32> = (0..4).map(|_| cons.try_pop().unwrap()).collect();
        assert_eq!(got, expected);

        // 2. Unaligned offsets (+1, +2, +3) from a 4-byte-aligned base plus trailing
        //    partial bytes must never UB and must reuse `scratch` with zero reallocation.
        let mut unaligned_words = [0xAAAA_AAAAu32; 8];
        let unaligned_storage: &mut [u8] = unsafe {
            std::slice::from_raw_parts_mut(
                unaligned_words.as_mut_ptr() as *mut u8,
                unaligned_words.len() * 4,
            )
        };
        let mut first_scratch_ptr: Option<*const f32> = None;
        for offset in 1usize..=3 {
            for (i, sample) in expected.iter().enumerate() {
                let start = offset + i * 4;
                unaligned_storage[start..start + 4].copy_from_slice(&sample.to_ne_bytes());
            }
            // Append 5 extra bytes (1 stray f32 + 1 byte = incomplete 3rd stereo frame).
            let slice = &unaligned_storage[offset..offset + 16 + 5];
            let mut used_zero_copy = true;
            assert!(decode_or_borrow_ne_f32_samples(
                slice,
                2,
                &mut scratch,
                |samples, zero_copy| {
                    used_zero_copy = zero_copy;
                    let (written, overrun) = push_aligned_f32_frames(&mut prod, 2, samples);
                    assert_eq!(written, 4);
                    assert!(!overrun);
                },
            ));
            assert!(!used_zero_copy, "offset +{offset} must use unaligned scratch fallback");
            if let Some(prev_ptr) = first_scratch_ptr {
                assert_eq!(scratch.as_ptr(), prev_ptr, "scratch must be reused without reallocating");
            } else {
                first_scratch_ptr = Some(scratch.as_ptr());
            }
            let got_unaligned: Vec<f32> = (0..4).map(|_| cons.try_pop().unwrap()).collect();
            assert_eq!(got_unaligned, expected, "sample mismatch at offset +{offset}");
            assert_eq!(cons.occupied_len(), 0);
        }

        // 3. Buffers smaller than one complete channel frame (< 8 bytes for stereo,
        //    or 0 channels) are safely ignored with zero writes.
        for short_len in 0..=7 {
            let called = decode_or_borrow_ne_f32_samples(
                &unaligned_storage[1..1 + short_len],
                2,
                &mut scratch,
                |_, _| panic!("short buffer of {short_len} bytes must not invoke callback"),
            );
            assert!(!called);
        }
        assert!(!decode_or_borrow_ne_f32_samples(&aligned_bytes[..16], 0, &mut scratch, |_, _| {}));
    }

    #[test]
    fn test_lock_unpoison_recovers_after_panic() {
        let m = Arc::new(Mutex::new(String::from("ok")));
        let m2 = Arc::clone(&m);
        let _ = std::thread::spawn(move || {
            let mut g = m2.lock().unwrap();
            *g = String::from("recovered");
            panic!("intentional poison");
        })
        .join();
        assert!(m.is_poisoned());
        assert_eq!(*lock_unpoison(&m), "recovered");
    }

    #[test]
    fn test_resample_engine_matches_legacy_across_wrap_drift_and_underrun() {
        // Odd ring capacity (not a multiple of callback size) forces mid-frame
        // wrap-around across `s0` and `s1` slices for both 2-ch and 4-ch paths.
        for &(channels, cap_samples) in &[(2usize, 4097usize), (4usize, 4099usize)] {
            let (mut prod_ref, mut cons_ref) = HeapRb::<f32>::new(cap_samples).split();
            let (mut prod_opt, mut cons_opt) = HeapRb::<f32>::new(cap_samples).split();
            let mut ref_eng = LegacyResampleEngine::new(48_000, channels, 480);
            let mut opt_eng = AudioResampleEngine::new(48_000, channels, 480);

            let mut out_ref = vec![0.0_f32; 240 * channels];
            let mut out_opt = vec![0.0_f32; 240 * channels];

            for step in 0..40 {
                // Feed slightly varying amounts to trigger buffering -> drift -> underrun.
                if step < 30 {
                    let frames = if step < 5 { 300 } else if step < 18 { 260 } else { 210 };
                    let chunk: Vec<f32> = (0..frames * channels)
                        .map(|i| (((step * 17 + i) as f32) * 0.013).sin() * 0.7)
                        .collect();
                    prod_ref.push_slice(&chunk);
                    prod_opt.push_slice(&chunk);
                }

                let gain = if step == 20 { 0.0 } else { 1.0 };
                let u_ref = ref_eng.render(&mut cons_ref, &mut out_ref, 480.0, gain);
                let u_opt = opt_eng
                    .render(&mut cons_opt, &mut out_opt, 480.0, gain)
                    .underran;

                assert_eq!(u_opt, u_ref, "underrun mismatch at ch={channels} step={step}");
                assert_eq!(out_opt, out_ref, "sample mismatch at ch={channels} step={step}");
                assert_eq!(
                    cons_opt.occupied_len(),
                    cons_ref.occupied_len(),
                    "ring fill mismatch at ch={channels} step={step}"
                );
            }
        }
    }

    #[test]
    fn bench_audio_callback_try_pop_vs_batch_slices() {
        let channels = 2usize;
        let sample_rate = 48_000u32;
        let cb_frames = 480usize; // 10 ms WASAPI callback
        let callbacks = 1000usize; // 10 seconds of 48 kHz stereo audio
        let input_chunk: Vec<f32> = (0..cb_frames * channels)
            .map(|i| ((i as f32) * 0.021).sin() * 0.6)
            .collect();

        // Pre-fill ringbuf with 20 ms to start immediately in steady state.
        let (mut prod_ref, mut cons_ref) = HeapRb::<f32>::new(48_000 * channels).split();
        let (mut prod_opt, mut cons_opt) = HeapRb::<f32>::new(48_000 * channels).split();
        for _ in 0..4 {
            prod_ref.push_slice(&input_chunk);
            prod_opt.push_slice(&input_chunk);
        }

        let mut ref_eng = LegacyResampleEngine::new(sample_rate, channels, 960);
        let mut opt_eng = AudioResampleEngine::new(sample_rate, channels, 960);
        let mut out_ref = vec![0.0_f32; cb_frames * channels];
        let mut out_opt = vec![0.0_f32; cb_frames * channels];

        let t0 = Instant::now();
        for _ in 0..callbacks {
            prod_ref.push_slice(&input_chunk);
            ref_eng.render(&mut cons_ref, &mut out_ref, 960.0, 1.0);
        }
        let legacy_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let t1 = Instant::now();
        for _ in 0..callbacks {
            prod_opt.push_slice(&input_chunk);
            opt_eng.render(&mut cons_opt, &mut out_opt, 960.0, 1.0);
        }
        let opt_ms = t1.elapsed().as_secs_f64() * 1000.0;

        assert_eq!(out_ref, out_opt);
        println!(
            "[bench audio callback 10s@48kHz stereo ({callbacks}x480f)] legacy_try_pop={legacy_ms:.3}ms batch_as_slices={opt_ms:.3}ms speedup={:.2}x",
            legacy_ms / opt_ms.max(1e-6)
        );
    }
}
