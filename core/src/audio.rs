// audio.rs — WASAPI audio output (via cpal) with a low-latency ring buffer,
// RTP/PTS-based A/V sync offset, and adaptive drift correction.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::HeapRb;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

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
    let mut guard = SELECTED_DEVICE_NAME.lock().unwrap();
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
    AudioStats {
        active: STATS_ACTIVE.load(Ordering::Acquire),
        enabled: AUDIO_ENABLED.load(Ordering::Acquire),
        muted: AUDIO_MUTED.load(Ordering::Acquire),
        device_name: STATS_DEVICE_NAME.lock().unwrap().clone(),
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
}

impl AudioPlayer {
    /// Opens the currently selected WASAPI output device (or system default)
    /// and starts a low-latency playback stream.
    pub fn open() -> Result<Self, String> {
        let generation = device_generation();
        let host = cpal::default_host();
        let wanted_name = SELECTED_DEVICE_NAME.lock().unwrap().clone();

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
            let mut fixed_cfg = base_config.clone();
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
        *STATS_DEVICE_NAME.lock().unwrap() = device_name.clone();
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

        let mut smoothed_fill_frames = initial_target_frames as f32;
        let mut frac_pos: f64 = 0.0;
        let mut prev_frame = vec![0.0_f32; channels];
        let mut curr_frame = vec![0.0_f32; channels];
        let mut buffering = true;
        let mut muted_ramp: f32 = 0.0;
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
                    .store(smoothed_hw_latency_ms.to_bits(), Ordering::Relaxed);
                STATS_HW_LATENCY_MS_BITS
                    .store(smoothed_hw_latency_ms.to_bits(), Ordering::Relaxed);
            }

            let out_frames = out_samples.len() / channels;
            let avail_frames = consumer.occupied_len() / channels;
            let target_frames = cb_state_clone.target_frames.load(Ordering::Relaxed) as f32;

            let buffer_ms = (avail_frames as f32) * 1000.0 / (sample_rate as f32);
            let target_ms = target_frames * 1000.0 / (sample_rate as f32);
            STATS_BUFFER_MS_BITS.store(buffer_ms.to_bits(), Ordering::Relaxed);
            STATS_TARGET_MS_BITS.store(target_ms.to_bits(), Ordering::Relaxed);

            if buffering {
                let min_start = (target_frames as usize).max(out_frames + 2);
                if avail_frames < min_start {
                    out_samples.fill(0.0);
                    muted_ramp = 0.0;
                    STATS_DRIFT_PPM_BITS.store(0.0_f32.to_bits(), Ordering::Relaxed);
                    return;
                }
                for ch in 0..channels {
                    prev_frame[ch] = consumer.try_pop().unwrap_or(0.0);
                }
                for ch in 0..channels {
                    curr_frame[ch] = consumer.try_pop().unwrap_or(0.0);
                }
                frac_pos = 0.0;
                smoothed_fill_frames = avail_frames as f32;
                buffering = false;
            }

            smoothed_fill_frames = smoothed_fill_frames * 0.985 + (avail_frames as f32) * 0.015;
            let error_frames = smoothed_fill_frames - target_frames;
            let deadband_ms = (target_ms * 0.15).clamp(2.0, 10.0);
            let deadband_frames = (sample_rate as f32) * (deadband_ms / 1000.0);

            let max_adj = if error_frames.abs() > (sample_rate as f32) * 0.04 {
                0.02
            } else {
                0.005
            };
            let rate_step: f64 = if error_frames.abs() <= deadband_frames {
                1.0
            } else {
                let adj = (error_frames / (sample_rate as f32 * 0.8)).clamp(-max_adj, max_adj);
                1.0 + adj as f64
            };

            let drift_ppm = ((rate_step - 1.0) * 1_000_000.0) as f32;
            STATS_DRIFT_PPM_BITS.store(drift_ppm.to_bits(), Ordering::Relaxed);

            let muted = AUDIO_MUTED.load(Ordering::Relaxed);
            let target_gain = if muted {
                0.0
            } else {
                f32::from_bits(AUDIO_VOLUME_BITS.load(Ordering::Relaxed))
            };

            let mut underran = false;
            for f in 0..out_frames {
                muted_ramp += (target_gain - muted_ramp) * 0.01;

                while frac_pos >= 1.0 {
                    if consumer.occupied_len() >= channels {
                        prev_frame.copy_from_slice(&curr_frame);
                        for ch in 0..channels {
                            curr_frame[ch] = consumer.try_pop().unwrap_or(0.0);
                        }
                        frac_pos -= 1.0;
                    } else {
                        underran = true;
                        for ch in 0..channels {
                            prev_frame[ch] *= 0.9;
                            curr_frame[ch] = 0.0;
                        }
                        frac_pos = 0.0;
                        break;
                    }
                }

                let t = frac_pos as f32;
                let base = f * channels;
                for ch in 0..channels {
                    let sample = prev_frame[ch] + (curr_frame[ch] - prev_frame[ch]) * t;
                    out_samples[base + ch] = (sample * muted_ramp).clamp(-1.0, 1.0);
                }
                frac_pos += rate_step;
            }

            if underran {
                buffering = true;
                STATS_UNDERRUNS.fetch_add(1, Ordering::Relaxed);
            }
        };

        let err_fn = |err: cpal::Error| eprintln!("audio: WASAPI stream error: {err}");

        let stream = match sample_format {
            cpal::SampleFormat::F32 => device.build_output_stream(
                config.clone(),
                move |data: &mut [f32], info: &cpal::OutputCallbackInfo| render_f32(data, info),
                err_fn,
                None,
            ),
            cpal::SampleFormat::I16 => {
                let mut scratch = Vec::<f32>::new();
                device.build_output_stream(
                    config.clone(),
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
                let mut scratch = Vec::<f32>::new();
                device.build_output_stream(
                    config.clone(),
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
        let lip_sync = AUDIO_LIP_SYNC.load(Ordering::Relaxed);
        let hw_latency_ms =
            f32::from_bits(self.cb_state.hw_latency_ms_bits.load(Ordering::Relaxed));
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

        let target_frames = compute_target_frames(self.sample_rate, sync_adjust_ms);
        self.cb_state
            .target_frames
            .store(target_frames, Ordering::Relaxed);

        // Hard overrun cap: tighter in ultra-low-latency rhythm-game mode so
        // network bursts never inflate latency past target + 45 ms.
        let occupied_frames = self.producer.occupied_len() / self.channels;
        let overrun_headroom_ms =
            if audio_target_buffer_ms() <= ULTRA_LOW_LATENCY_AUDIO_THRESHOLD_MS {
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

        let written = self.producer.push_slice(samples);
        if written < samples.len() {
            STATS_OVERRUNS.fetch_add(1, Ordering::Relaxed);
        }
    }
}

impl Drop for AudioPlayer {
    fn drop(&mut self) {
        clear_stats();
        println!("audio: WASAPI playback stopped on '{}'", self.device_name);
    }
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
    let base_ms = audio_target_buffer_ms();
    let delay_ms = AUDIO_DELAY_MS.load(Ordering::Relaxed) as f32;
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
}
