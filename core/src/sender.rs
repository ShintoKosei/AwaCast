// sender.rs — middleman between the phone stream and vc.rs / UI preview.

use crate::mjpeg::{self, MjpegEnd};
use crate::preview_shm;
use crate::vc::{
    cam_client_connected, is_cam_active, is_cam_running, push_frame, push_nv12_planes,
    IncomingFrame,
};
use ffmpeg_next as ff;
use ffmpeg_sys_next as ffi;
// `Packet::as_mut_ptr` lives in the `Mut` trait; without it there is no way to
// hand the packet to `av_packet_unref`, which ffmpeg 8 no longer does for us.
use ff::packet::Mut as _;
use serde::{Deserialize, Serialize};
use std::ffi::{c_int, c_void, CString};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::watch;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Bounded exponential backoff shared across protocol reconnect loops.
#[derive(Clone, Debug)]
pub(crate) struct ExponentialBackoff {
    initial: Duration,
    max: Duration,
    current: Duration,
    attempts: u32,
}

impl ExponentialBackoff {
    pub(crate) fn new(initial: Duration, max: Duration) -> Self {
        let initial = initial.max(Duration::from_millis(1));
        let max = max.max(initial);
        Self {
            initial,
            max,
            current: initial,
            attempts: 0,
        }
    }

    pub(crate) fn next_delay(&mut self) -> Duration {
        let delay = self.current.min(self.max);
        self.attempts = self.attempts.saturating_add(1);
        self.current = self.current.saturating_mul(2).min(self.max);
        delay
    }

    pub(crate) fn reset(&mut self) {
        self.current = self.initial;
        self.attempts = 0;
    }

    pub(crate) fn attempts(&self) -> u32 {
        self.attempts
    }
}

/// Sleeps for up to `duration` in short slices, waking promptly when `should_continue()` turns false.
pub(crate) fn sleep_interruptible(duration: Duration, should_continue: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + duration;
    loop {
        if !should_continue() {
            return false;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return true;
        }
        thread::sleep(remaining.min(Duration::from_millis(25)));
    }
}

pub type PreviewSink = watch::Sender<Arc<Vec<u8>>>;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;
use zune_jpeg::JpegDecoder;

static SENDER_RUNNING: AtomicBool = AtomicBool::new(false);
static SENDER_STOPPING: AtomicBool = AtomicBool::new(false);
static SENDER_SESSION_GEN: AtomicU64 = AtomicU64::new(0);

const STATE_IDLE: u8 = 0;
const STATE_CONNECTING: u8 = 1;
const STATE_STREAMING: u8 = 2;
const STATE_STOPPING: u8 = 3;
static SENDER_LIFECYCLE_LOCK: Mutex<()> = Mutex::new(());
static SENDER_STOP_CV: Condvar = Condvar::new();
static SENDER_STATE: AtomicU8 = AtomicU8::new(STATE_IDLE);
static LAST_ERROR_CODE: Mutex<String> = Mutex::new(String::new());
static LAST_ERROR_DETAIL: Mutex<String> = Mutex::new(String::new());

// Segmented real latency telemetry (pull /ping RTT + phone /status encode_latency_ms + local pipeline).
static LAT_ENCODE_MS_BITS: AtomicU32 = AtomicU32::new(0);
static LAT_ENCODE_VALID: AtomicBool = AtomicBool::new(false);
static LAT_TRANSPORT_MS_BITS: AtomicU32 = AtomicU32::new(0);
static LAT_RTT_MS_BITS: AtomicU32 = AtomicU32::new(0);
static LAT_TRANSPORT_VALID: AtomicBool = AtomicBool::new(false);
static LAT_BUFFER_MS_BITS: AtomicU32 = AtomicU32::new(0);
static LAT_IS_PUSH_RECEIVER: AtomicBool = AtomicBool::new(false);

pub fn sender_state_str() -> &'static str {
    match SENDER_STATE.load(Ordering::Acquire) {
        STATE_CONNECTING => "connecting",
        STATE_STREAMING => "streaming",
        STATE_STOPPING => "stopping",
        _ => "idle",
    }
}

pub fn sender_session_id() -> u64 {
    SENDER_SESSION_GEN.load(Ordering::Acquire)
}

pub fn sender_error_code() -> String {
    lock_unpoisoned(&LAST_ERROR_CODE).clone()
}

pub fn sender_error_detail() -> String {
    lock_unpoisoned(&LAST_ERROR_DETAIL).clone()
}

fn set_sender_error(code: impl Into<String>, detail: impl Into<String>) {
    let c = code.into();
    let d = detail.into();
    *lock_unpoisoned(&LAST_ERROR_CODE) = c;
    *lock_unpoisoned(&LAST_ERROR_DETAIL) = d.clone();
    if !d.is_empty() {
        set_sender_end_reason(d);
    }
}

fn clear_sender_error() {
    lock_unpoisoned(&LAST_ERROR_CODE).clear();
    lock_unpoisoned(&LAST_ERROR_DETAIL).clear();
}

fn clear_preview_and_metrics() {
    preview_shm::clear();
    STREAM_WIDTH.store(0, Ordering::Relaxed);
    STREAM_HEIGHT.store(0, Ordering::Relaxed);
    CLIENT_FRAMES.store(0, Ordering::Relaxed);
    CLIENT_BYTES_RECEIVED.store(0, Ordering::Relaxed);
    DECODE_NS.store(0, Ordering::Relaxed);
    PROCESS_NS.store(0, Ordering::Relaxed);
    TIMED_FRAMES.store(0, Ordering::Relaxed);
    LATENCY_US.store(0, Ordering::Relaxed);
    LATENCY_FRAMES.store(0, Ordering::Relaxed);
    *lock_unpoisoned(&LAST_METRICS_SAMPLE) = None;
}

#[inline]
fn is_session_active(session_gen: u64) -> bool {
    SENDER_RUNNING.load(Ordering::Acquire)
        && SENDER_SESSION_GEN.load(Ordering::Acquire) == session_gen
}
static SENDER_THREAD: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);
// Allow 2 frames in flight so Rust encoding and WebView decoding overlap
// instead of running in strict lockstep (which capped 60 fps feeds to ~30 fps).
const MAX_PREVIEW_IN_FLIGHT: u32 = 2;
// How many packets in a row may fail to decode before the RTSP session is torn
// down and rebuilt. One corrupt packet is routine; a long run means the stream
// is broken and a fresh handshake is the only way out.
const MAX_BAD_PACKETS: u32 = 30;
/// Frames to measure before judging whether the GPU decoder is actually faster
/// than the software one. At 60 fps this is about two seconds.
const HW_PROBE_FRAMES: u32 = 120;
/// If a hardware-decoded frame costs more than this, the readback is losing to
/// a plain software decode and the session drops to software.
const HW_MAX_FRAME_MS: f32 = 11.0;
// Which preview frame ids have been sent but not acknowledged. Tracking the ids
// (rather than a bare counter) means a duplicated or replayed acknowledgement
// cannot drive the count below the real number of frames in flight.
static PREVIEW_OUTSTANDING: Mutex<[u32; MAX_PREVIEW_IN_FLIGHT as usize]> =
    Mutex::new([0; MAX_PREVIEW_IN_FLIGHT as usize]);
static PREVIEW_LAST_SENT_MS: AtomicU64 = AtomicU64::new(0);
static PREVIEW_MIN_VALID_ID: AtomicU32 = AtomicU32::new(1);
static NEXT_PREVIEW_FRAME_ID: AtomicU32 = AtomicU32::new(1);
static PREVIEW_ENABLED: AtomicBool = AtomicBool::new(false);
static LAST_SENDER_END_REASON: Mutex<String> = Mutex::new(String::new());
static STREAM_WIDTH: AtomicU32 = AtomicU32::new(0);
static STREAM_HEIGHT: AtomicU32 = AtomicU32::new(0);
// Shared monotonic video PTS clock used by both embedded and companion RTSP
// audio tracks to compute A/V lip-sync offset without cross-machine clock sync.
static LATEST_VIDEO_PTS: Mutex<Option<(f64, Instant)>> = Mutex::new(None);
// Per-operation deadline (epoch ms) checked by FFmpeg's AVIOInterruptCB so
// stalled RTSP handshakes or half-open WiFi sockets never wedge stop_sender().
static RTSP_IO_DEADLINE_MS: AtomicU64 = AtomicU64::new(0);
const DECODER_NONE: u8 = 0;
const DECODER_STARTING: u8 = 1;
const DECODER_HARDWARE: u8 = 2;
const DECODER_SOFTWARE: u8 = 3;
static DECODER_MODE: AtomicU8 = AtomicU8::new(DECODER_NONE);

static HW_DECODE_FAILED_THIS_SESSION: AtomicBool = AtomicBool::new(false);
/// What the user asked for, as opposed to what this session ended up doing.
/// 0 = auto (prefer the GPU, drop to software when it loses), 1 = hardware
/// only, 2 = software only.
const DECODER_PREF_AUTO: u8 = 0;
const DECODER_PREF_HARDWARE: u8 = 1;
const DECODER_PREF_SOFTWARE: u8 = 2;
static DECODER_PREF: AtomicU8 = AtomicU8::new(DECODER_PREF_AUTO);

static CLIENT_FRAMES: AtomicU64 = AtomicU64::new(0);
static CLIENT_BYTES_RECEIVED: AtomicU64 = AtomicU64::new(0);
/// Time spent inside `avcodec_receive_frame`, summed over frames.
static DECODE_NS: AtomicU64 = AtomicU64::new(0);
/// Time spent converting, pushing to the virtual camera and handing the frame
/// to the preview encoder, summed over the same frames.
static PROCESS_NS: AtomicU64 = AtomicU64::new(0);
static TIMED_FRAMES: AtomicU64 = AtomicU64::new(0);
/// Milliseconds of delay between a frame's position in the stream and the
/// moment it reaches the preview, in microseconds, summed over frames.
static LATENCY_US: AtomicU64 = AtomicU64::new(0);
/// Frames that contributed to `LATENCY_US`. Kept separate from `TIMED_FRAMES`
/// because a stream without usable timestamps still times decode and process
/// but cannot contribute a latency sample.
static LATENCY_FRAMES: AtomicU64 = AtomicU64::new(0);

/// Upper bound for frames handed to the virtual camera and the preview, in
/// frames per second. 0 means "follow the phone" (no limiting).
static TARGET_FPS: AtomicU32 = AtomicU32::new(0);

pub fn set_target_fps(fps: u32) {
    TARGET_FPS.store(fps.min(240), Ordering::Relaxed);
}

pub fn target_fps() -> u32 {
    TARGET_FPS.load(Ordering::Relaxed)
}

// ---------------------------------------------------------------------------
// Low latency mode and transport selection
// ---------------------------------------------------------------------------

/// When on (the default) the RTSP demuxer gets a minimal probe, `max_delay=0`
/// and the decoder is told not to reorder, and frames that arrive in a burst
/// are drained to the newest one instead of being played out late. When off,
/// every frame is kept — steadier picture, more delay.
static LOW_LATENCY_MODE: AtomicBool = AtomicBool::new(true);

/// 0 = auto (UDP unless the URL is loopback), 1 = force TCP, 2 = force UDP.
/// UDP is the lower-latency choice on Wi-Fi; TCP is required over adb forward
/// and is the safer choice on a lossy link.
static RTSP_TRANSPORT_PREF: AtomicU8 = AtomicU8::new(0);

static LAT_RTSP_OPEN_MS_BITS: AtomicU32 = AtomicU32::new(0);
static LAT_FIRST_FRAME_MS_BITS: AtomicU32 = AtomicU32::new(0);
static LAT_DECODE_MS_BITS: AtomicU32 = AtomicU32::new(0);
static LAT_CONVERT_MS_BITS: AtomicU32 = AtomicU32::new(0);
static LAT_INTER_FRAME_MS_BITS: AtomicU32 = AtomicU32::new(0);
static LAT_JITTER_MS_BITS: AtomicU32 = AtomicU32::new(0);
static LAT_DROPPED_FRAMES: AtomicU64 = AtomicU64::new(0);
static LAT_ACTIVE_TRANSPORT: Mutex<String> = Mutex::new(String::new());

#[derive(Serialize, Clone)]
pub struct LatencyStats {
    pub latency_mode: String,
    pub total_latency_ms: f32,
    pub encode_ms: f32,
    pub transport_ms: f32,
    pub rtt_ms: f32,
    pub buffer_ms: f32,
    pub decode_pipeline_ms: f32,
    pub low_latency_mode: bool,
    pub transport: String,
    pub rtsp_open_ms: f32,
    pub first_frame_ms: f32,
    pub decode_ms: f32,
    pub convert_ms: f32,
    pub vc_handoff_ms: f32,
    pub pipeline_ms: f32,
    pub inter_frame_ms: f32,
    pub jitter_ms: f32,
    pub dropped_frames: u64,
}

pub fn set_low_latency_mode(enabled: bool) {
    LOW_LATENCY_MODE.store(enabled, Ordering::Release);
    set_vc_condvar_wakeup(enabled);
}

/// The instant-wakeup handoff only exists on the Windows virtual camera; on
/// other platforms the frame is picked up by the capture thread's own timer.
#[cfg(windows)]
fn set_vc_condvar_wakeup(enabled: bool) {
    crate::vc::set_condvar_wakeup(enabled);
}
#[cfg(not(windows))]
fn set_vc_condvar_wakeup(_enabled: bool) {}

#[cfg(windows)]
fn vc_handoff_ms() -> f32 {
    crate::vc::vc_handoff_ms()
}
#[cfg(not(windows))]
fn vc_handoff_ms() -> f32 {
    0.0
}

#[cfg(windows)]
fn vc_dropped_overwrites() -> u64 {
    crate::vc::vc_dropped_overwrites()
}
#[cfg(not(windows))]
fn vc_dropped_overwrites() -> u64 {
    0
}

pub fn set_rtsp_transport(mode: String) {
    let code = match mode.to_ascii_lowercase().as_str() {
        "tcp" => 1,
        "udp" => 2,
        _ => 0, // auto
    };
    RTSP_TRANSPORT_PREF.store(code, Ordering::Release);
}

pub fn sender_latency_stats() -> LatencyStats {
    let decode_only_ms = f32::from_bits(LAT_DECODE_MS_BITS.load(Ordering::Relaxed));
    let convert_ms = f32::from_bits(LAT_CONVERT_MS_BITS.load(Ordering::Relaxed));
    let handoff_ms = vc_handoff_ms();
    let jitter_ms = f32::from_bits(LAT_JITTER_MS_BITS.load(Ordering::Relaxed));
    let raw_buffer_ms = f32::from_bits(LAT_BUFFER_MS_BITS.load(Ordering::Relaxed));
    let decode_ms = decode_only_ms + convert_ms;
    let buffer_ms = (raw_buffer_ms + jitter_ms * 0.5).max(0.0);
    let decode_pipeline_ms = decode_ms + buffer_ms;
    let is_push = LAT_IS_PUSH_RECEIVER.load(Ordering::Acquire);
    let has_encode = LAT_ENCODE_VALID.load(Ordering::Acquire);
    let has_transport = LAT_TRANSPORT_VALID.load(Ordering::Acquire);
    let encode_ms = if has_encode {
        f32::from_bits(LAT_ENCODE_MS_BITS.load(Ordering::Relaxed))
    } else {
        0.0
    };
    let transport_ms = if has_transport {
        f32::from_bits(LAT_TRANSPORT_MS_BITS.load(Ordering::Relaxed))
    } else {
        0.0
    };
    let rtt_ms = if has_transport {
        f32::from_bits(LAT_RTT_MS_BITS.load(Ordering::Relaxed))
    } else {
        0.0
    };
    let (latency_mode, total_latency_ms) = if !is_push && (has_transport || has_encode) {
        (
            "e2e_estimated".to_string(),
            encode_ms + transport_ms + decode_pipeline_ms,
        )
    } else {
        ("local_only".to_string(), decode_pipeline_ms)
    };
    LatencyStats {
        latency_mode,
        total_latency_ms,
        encode_ms,
        transport_ms,
        rtt_ms,
        buffer_ms,
        decode_pipeline_ms,
        low_latency_mode: LOW_LATENCY_MODE.load(Ordering::Acquire),
        transport: lock_unpoisoned(&LAT_ACTIVE_TRANSPORT).clone(),
        rtsp_open_ms: f32::from_bits(LAT_RTSP_OPEN_MS_BITS.load(Ordering::Relaxed)),
        first_frame_ms: f32::from_bits(LAT_FIRST_FRAME_MS_BITS.load(Ordering::Relaxed)),
        decode_ms,
        convert_ms,
        vc_handoff_ms: handoff_ms,
        pipeline_ms: decode_only_ms + convert_ms + handoff_ms,
        inter_frame_ms: f32::from_bits(LAT_INTER_FRAME_MS_BITS.load(Ordering::Relaxed)),
        jitter_ms,
        dropped_frames: LAT_DROPPED_FRAMES.load(Ordering::Relaxed)
            .saturating_add(vc_dropped_overwrites()),
    }
}

fn reset_latency_stats() {
    for slot in [
        &LAT_RTSP_OPEN_MS_BITS,
        &LAT_FIRST_FRAME_MS_BITS,
        &LAT_DECODE_MS_BITS,
        &LAT_CONVERT_MS_BITS,
        &LAT_INTER_FRAME_MS_BITS,
        &LAT_JITTER_MS_BITS,
        &LAT_ENCODE_MS_BITS,
        &LAT_TRANSPORT_MS_BITS,
        &LAT_RTT_MS_BITS,
        &LAT_BUFFER_MS_BITS,
    ] {
        slot.store(0.0_f32.to_bits(), Ordering::Relaxed);
    }
    LAT_ENCODE_VALID.store(false, Ordering::Release);
    LAT_TRANSPORT_VALID.store(false, Ordering::Release);
    LAT_DROPPED_FRAMES.store(0, Ordering::Relaxed);
    *lock_unpoisoned(&LAT_ACTIVE_TRANSPORT) = String::new();
    reset_vc_latency_stats();
}

#[cfg(windows)]
fn reset_vc_latency_stats() {
    crate::vc::reset_vc_latency_stats();
}
#[cfg(not(windows))]
fn reset_vc_latency_stats() {}

/// Exponentially weighted store, so a single slow frame does not make the
/// overlay jump around. The weight is tuned for a ~1 s window at 60 fps.
fn ema_store(slot: &AtomicU32, sample: f32) {
    if !sample.is_finite() {
        return;
    }
    let previous = f32::from_bits(slot.load(Ordering::Relaxed));
    let next = if previous.is_finite() && previous > 0.0 {
        previous * 0.94 + sample * 0.06
    } else {
        sample
    };
    if next.is_finite() {
        slot.store(next.to_bits(), Ordering::Relaxed);
    }
}

/// How the RTSP connection should be opened for this URL.
#[derive(Clone, Copy)]
struct RtspLatencyOptions {
    transport: &'static str,
    ffmpeg_low_latency: bool,
    decoder_low_latency: bool,
}

impl RtspLatencyOptions {
    fn from_globals(url: &str) -> Self {
        let low_lat = LOW_LATENCY_MODE.load(Ordering::Acquire);
        let is_loopback = extract_url_host(url).is_some_and(|host| {
            host == "127.0.0.1"
                || host.eq_ignore_ascii_case("localhost")
                || host == "[::1]"
        });
        let pref = RTSP_TRANSPORT_PREF.load(Ordering::Acquire);
        let transport = if is_loopback {
            // adb forward only supports TCP.
            "tcp"
        } else {
            match pref {
                2 => "udp",
                // Default to TCP for reliable, zero-stall rapid RTSP reconnects over Wi-Fi.
                _ => "tcp",
            }
        };
        Self {
            transport,
            ffmpeg_low_latency: low_lat,
            decoder_low_latency: low_lat,
        }
    }
}

/// Drops frames so the forwarded rate stays at or below the configured cap.
///
/// A plain "at least one interval since the last frame" test would quantise
/// hard: a 30 fps source capped at 25 fps would settle on every second frame
/// (15 fps) because 33 ms never reaches 40 ms. Instead the deadline advances
/// by exactly one interval, so short and long gaps average out to the cap.
struct FpsGate {
    /// Frames the cap has allowed but that have not been used yet, in units of
    /// one frame. Refilled from elapsed time, spent one per frame.
    credit: f32,
    last: Instant,
    fps: u32,
    /// Rate to use while the user has not picked a cap (0 = unlimited).
    fallback_fps: u32,
}

impl FpsGate {
    fn new(fallback_fps: u32) -> Self {
        Self { credit: 1.0, last: Instant::now(), fps: 0, fallback_fps }
    }

    fn allow(&mut self) -> bool {
        let configured = TARGET_FPS.load(Ordering::Relaxed);
        let fps = if configured > 0 { configured } else { self.fallback_fps };
        let now = Instant::now();
        let elapsed = now.duration_since(self.last).as_secs_f32();
        self.last = now;
        // Changing the cap invalidates the credit built up under the old one.
        if fps != self.fps {
            self.fps = fps;
            self.credit = 1.0;
        }
        if fps == 0 {
            return true;
        }

        // Refill by elapsed time rather than tracking a "next allowed instant".
        // Frames do not arrive evenly - RTSP over TCP delivers them in clumps,
        // and a hardware decoder emits them in clumps - and a deadline makes
        // each clump pass exactly one frame, which quietly turns a 60 fps cap
        // into ~47. Credit lets a clump through as long as the average holds.
        //
        // The ceiling on stored credit matters after a stall: without it, a
        // paused window or a reconnect would release a flood of frames.
        let ceiling = fps as f32 * 0.25;
        self.credit = (self.credit + elapsed * fps as f32).min(ceiling);
        if self.credit >= 1.0 {
            self.credit -= 1.0;
            true
        } else {
            false
        }
    }
}

#[derive(Clone, Copy)]
struct CpuSnapshot {
    busy: u64,
    total: u64,
}

#[derive(Clone, Copy)]
struct MetricsSample {
    at: Instant,
    frames: u64,
    bytes: u64,
    decode_ns: u64,
    process_ns: u64,
    timed_frames: u64,
    latency_us: u64,
    latency_frames: u64,
}

static LAST_CPU_SNAPSHOT: Mutex<Option<CpuSnapshot>> = Mutex::new(None);
static LAST_METRICS_SAMPLE: Mutex<Option<MetricsSample>> = Mutex::new(None);

#[derive(Serialize)]
pub struct SenderStats {
    client_cpu_percent: Option<f32>,
    client_fps: Option<f32>,
    client_rx_mbps: Option<f32>,
    /// Milliseconds per frame inside the decoder.
    client_decode_ms: Option<f32>,
    /// Milliseconds per frame in colour conversion, the virtual camera push and
    /// the preview hand-off. The decoder and this run on the same thread, so
    /// their sum against 16.7 ms is what decides whether 60 fps is reachable.
    client_process_ms: Option<f32>,
    /// Milliseconds a frame spends between leaving the phone and reaching the
    /// preview: how far behind the live edge it already was when it left the
    /// decoder (the stream's own timestamps say this exactly, without any clock
    /// sync) plus the decode and conversion this machine adds on top.
    ///
    /// This is the part of the delay the client can see and fix. Camera
    /// exposure and the phone's encode are upstream of it and are not included.
    client_latency_ms: Option<f32>,
}

pub fn sender_stats() -> SenderStats {
    let client_cpu_percent = current_cpu_snapshot().and_then(|current| {
        let mut previous = lock_unpoisoned(&LAST_CPU_SNAPSHOT);
        let result = previous.and_then(|old| {
            let total_delta = current.total.saturating_sub(old.total);
            let busy_delta = current.busy.saturating_sub(old.busy);
            (total_delta > 0).then(|| (busy_delta as f32 / total_delta as f32 * 100.0).clamp(0.0, 100.0))
        });
        *previous = Some(current);
        result
    });

    let (client_fps, client_rx_mbps, client_decode_ms, client_process_ms, client_latency_ms) =
        if SENDER_RUNNING.load(Ordering::Acquire) {
            let now = Instant::now();
            let frames = CLIENT_FRAMES.load(Ordering::Relaxed);
            let bytes = CLIENT_BYTES_RECEIVED.load(Ordering::Relaxed);
            let decode_ns = DECODE_NS.load(Ordering::Relaxed);
            let process_ns = PROCESS_NS.load(Ordering::Relaxed);
            let timed = TIMED_FRAMES.load(Ordering::Relaxed);
            let latency_us = LATENCY_US.load(Ordering::Relaxed);
            let latency_frames = LATENCY_FRAMES.load(Ordering::Relaxed);
            let mut previous = lock_unpoisoned(&LAST_METRICS_SAMPLE);
            let rates = previous.and_then(|old| {
                let seconds = now.duration_since(old.at).as_secs_f32();
                (seconds.is_finite() && seconds > 1e-6).then(|| {
                    let timed_delta = timed.saturating_sub(old.timed_frames).max(1) as f32;
                    let latency_delta = latency_frames.saturating_sub(old.latency_frames);
                    (
                        frames.saturating_sub(old.frames) as f32 / seconds,
                        bytes.saturating_sub(old.bytes) as f32 * 8.0 / seconds / 1_000_000.0,
                        decode_ns.saturating_sub(old.decode_ns) as f32 / timed_delta / 1e6,
                        process_ns.saturating_sub(old.process_ns) as f32 / timed_delta / 1e6,
                        (latency_delta > 0).then(|| {
                            latency_us.saturating_sub(old.latency_us) as f32
                                / latency_delta as f32
                                / 1000.0
                        }),
                    )
                })
            });
            *previous = Some(MetricsSample {
                at: now,
                frames,
                bytes,
                decode_ns,
                process_ns,
                timed_frames: timed,
                latency_us,
                latency_frames,
            });
            rates.map_or((None, None, None, None, None), |(fps, mbps, dec, proc, lat)| {
                (Some(fps), Some(mbps), Some(dec), Some(proc), lat)
            })
        } else {
            *lock_unpoisoned(&LAST_METRICS_SAMPLE) = None;
            (None, None, None, None, None)
        };

    SenderStats {
        client_cpu_percent,
        client_fps,
        client_rx_mbps,
        client_decode_ms,
        client_process_ms,
        client_latency_ms,
    }
}

#[cfg(windows)]
#[repr(C)]
struct FileTime {
    low: u32,
    high: u32,
}

#[cfg(windows)]
impl FileTime {
    fn value(&self) -> u64 {
        (u64::from(self.high) << 32) | u64::from(self.low)
    }
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> *mut c_void;
    fn GetSystemTimes(idle: *mut FileTime, kernel: *mut FileTime, user: *mut FileTime) -> i32;
    fn GetProcessTimes(
        process: *mut c_void,
        creation: *mut FileTime,
        exit: *mut FileTime,
        kernel: *mut FileTime,
        user: *mut FileTime,
    ) -> i32;
}

#[cfg(windows)]
fn current_cpu_snapshot() -> Option<CpuSnapshot> {
    let mut sys_idle = FileTime { low: 0, high: 0 };
    let mut sys_kernel = FileTime { low: 0, high: 0 };
    let mut sys_user = FileTime { low: 0, high: 0 };
    let mut p_create = FileTime { low: 0, high: 0 };
    let mut p_exit = FileTime { low: 0, high: 0 };
    let mut p_kernel = FileTime { low: 0, high: 0 };
    let mut p_user = FileTime { low: 0, high: 0 };
    unsafe {
        if GetSystemTimes(&mut sys_idle, &mut sys_kernel, &mut sys_user) == 0 {
            return None;
        }
        if GetProcessTimes(
            GetCurrentProcess(),
            &mut p_create,
            &mut p_exit,
            &mut p_kernel,
            &mut p_user,
        ) == 0
        {
            return None;
        }
    }
    // Report true `awacast-core.exe` process CPU% (normalized by total system CPU time across all cores).
    let total = sys_kernel.value().saturating_add(sys_user.value());
    let busy = p_kernel.value().saturating_add(p_user.value());
    Some(CpuSnapshot { busy, total })
}

#[cfg(target_os = "linux")]
fn current_cpu_snapshot() -> Option<CpuSnapshot> {
    let stat = std::fs::read_to_string("/proc/stat").ok()?;
    let line = stat.lines().find(|line| line.starts_with("cpu "))?;
    let values: Vec<u64> = line.split_whitespace().skip(1).filter_map(|value| value.parse().ok()).collect();
    if values.len() < 4 { return None; }
    let total = values.iter().copied().sum::<u64>();
    let idle = values[3].saturating_add(values.get(4).copied().unwrap_or(0));
    Some(CpuSnapshot { busy: total.saturating_sub(idle), total })
}

#[cfg(not(any(windows, target_os = "linux")))]
fn current_cpu_snapshot() -> Option<CpuSnapshot> { None }

pub fn sender_is_running() -> bool {
    SENDER_RUNNING.load(Ordering::Acquire)
}

pub fn sender_is_stopping() -> bool {
    SENDER_STOPPING.load(Ordering::Acquire)
}

pub fn sender_decoder_mode() -> String {
    match DECODER_MODE.load(Ordering::Acquire) {
        DECODER_STARTING => "starting",
        DECODER_HARDWARE => "hardware",
        DECODER_SOFTWARE => "software",
        _ => "none",
    }
    .to_string()
}

pub fn sender_last_end_reason() -> String {
    lock_unpoisoned(&LAST_SENDER_END_REASON).clone()
}

pub fn sender_stream_size() -> Option<(u32, u32)> {
    let w = STREAM_WIDTH.load(Ordering::Relaxed);
    let h = STREAM_HEIGHT.load(Ordering::Relaxed);
    (w > 0 && h > 0).then_some((w, h))
}

fn set_sender_end_reason(reason: impl Into<String>) {
    *lock_unpoisoned(&LAST_SENDER_END_REASON) = reason.into();
}

fn now_ms() -> u64 {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    u64::try_from(ms).unwrap_or(u64::MAX)
}

/// Ensures sender state is always cleared for this session even if a worker exits early or panics,
/// without ever clobbering a newer session that replaced a slow-unwinding FFmpeg socket.
struct SenderRunGuard(u64);

impl Drop for SenderRunGuard {
    fn drop(&mut self) {
        let _lifecycle = lock_unpoisoned(&SENDER_LIFECYCLE_LOCK);
        if SENDER_SESSION_GEN.load(Ordering::Acquire) == self.0 {
            RTSP_IO_DEADLINE_MS.store(0, Ordering::Relaxed);
            clear_preview_and_metrics();
            SENDER_RUNNING.store(false, Ordering::Release);
            SENDER_STOPPING.store(false, Ordering::Release);
            SENDER_STATE.store(STATE_IDLE, Ordering::Release);
            DECODER_MODE.store(DECODER_NONE, Ordering::Release);
            SENDER_STOP_CV.notify_all();
        }
    }
}

static HW_PIX_FMT: AtomicI32 = AtomicI32::new(ffi::AVPixelFormat::AV_PIX_FMT_NONE as i32);

struct UiFrame {
    rgb_data: Vec<u8>,
    width: u32,
    height: u32,
    /// Bytes per row in `rgb_data`. ffmpeg pads rows to a 32-byte boundary, so
    /// this is not always `width * 3`; assuming it is shears the picture.
    stride: u32,
}

/// Number of preview frames handed to the WebView that have not been
/// acknowledged yet, and the number of free slots.
fn preview_in_flight(slots: &[u32; MAX_PREVIEW_IN_FLIGHT as usize]) -> u32 {
    slots.iter().filter(|&&id| id != 0).count() as u32
}

fn preview_can_accept() -> bool {
    if !PREVIEW_ENABLED.load(Ordering::Acquire) {
        return false;
    }
    let mut slots = lock_unpoisoned(&PREVIEW_OUTSTANDING);
    let in_flight = preview_in_flight(&slots);
    if in_flight > 0 {
        let last_sent = PREVIEW_LAST_SENT_MS.load(Ordering::Relaxed);
        if now_ms().saturating_sub(last_sent) > 1500 {
            // The WebView stopped acknowledging (window hidden, tab torn down).
            // Give up on the old ids rather than stalling the preview forever.
            slots.fill(0);
            return true;
        }
    }
    in_flight < MAX_PREVIEW_IN_FLIGHT
}

fn send_preview_frame(channel: &PreviewSink, jpeg: &[u8]) {
    if !PREVIEW_ENABLED.load(Ordering::Relaxed) {
        return;
    }
    PREVIEW_LAST_SENT_MS.store(now_ms(), Ordering::Release);
    let _ = channel.send(Arc::new(jpeg.to_vec()));
}

fn release_preview_frame(frame_id: u32) {
    let mut slots = lock_unpoisoned(&PREVIEW_OUTSTANDING);
    if let Some(slot) = slots.iter_mut().find(|id| **id == frame_id) {
        *slot = 0;
    }
}

pub fn preview_frame_ack(frame_id: u32) {
    if frame_id < PREVIEW_MIN_VALID_ID.load(Ordering::Acquire) {
        return;
    }
    // Only release an id that is actually outstanding, so a duplicated or
    // replayed acknowledgement cannot push the in-flight count below reality.
    release_preview_frame(frame_id);
}

pub fn refresh_preview_channel() {
    PREVIEW_MIN_VALID_ID.store(
        NEXT_PREVIEW_FRAME_ID.load(Ordering::Acquire),
        Ordering::Release,
    );
    lock_unpoisoned(&PREVIEW_OUTSTANDING).fill(0);
    PREVIEW_LAST_SENT_MS.store(0, Ordering::Release);
}

pub fn set_preview_enabled(enabled: bool) {
    PREVIEW_ENABLED.store(enabled, Ordering::Release);
    refresh_preview_channel();
}

/// Quality for the preview JPEG on ffmpeg's 2..=31 qscale, lower is better.
/// 7 lands near the q75 the previous encoder used.
const PREVIEW_QSCALE: i32 = 7;
/// mjpeg advertises AV_CODEC_CAP_SLICE_THREADS: one frame is cut into
/// horizontal slices that encode in parallel. Measured on 1280x720, encode
/// time went 17 ms (1 thread) -> 7.9 ms (2) -> 4.4 ms (4) -> 3.2 ms (6).
const PREVIEW_ENCODER_THREADS: i32 = 4;
/// ffmpeg keeps quality as global_quality / FF_QP2LAMBDA.
const FF_QP2LAMBDA: i32 = 118;

/// JPEG encoder for the preview, backed by ffmpeg's mjpeg encoder.
///
/// The `image` crate's encoder is pure Rust and measured 35 ms for one
/// 1280x720 frame. Because the preview is only ever encoded on one thread, and
/// the whole preview (encode -> IPC -> decode -> draw) has to fit in 16.7 ms,
/// that alone capped the desktop preview at ~28 fps however fast the rest of
/// the pipeline was. ffmpeg's encoder is SIMD and slice-threaded, and does the
/// RGB->YUV conversion in swscale: 5.6 ms for the same frame.
struct PreviewEncoder {
    ctx: *mut ffi::AVCodecContext,
    frame: *mut ffi::AVFrame,
    sws: *mut ffi::SwsContext,
    packet: *mut ffi::AVPacket,
    width: i32,
    height: i32,
    out: Vec<u8>,
}

impl PreviewEncoder {
    fn new(width: u32, height: u32) -> Option<Self> {
        let width = i32::try_from(width).ok()?;
        let height = i32::try_from(height).ok()?;
        if width <= 0 || height <= 0 || width > 16384 || height > 16384 {
            return None;
        }
        // 4:2:0 subsamples both axes, so it needs even dimensions. Anything
        // else uses 4:4:4, which mjpeg also accepts and which keeps an odd
        // capture size from silently producing nothing.
        let pixel = if width % 2 == 0 && height % 2 == 0 {
            ffi::AVPixelFormat::AV_PIX_FMT_YUVJ420P
        } else {
            ffi::AVPixelFormat::AV_PIX_FMT_YUVJ444P
        };

        unsafe {
            let codec = ffi::avcodec_find_encoder_by_name(c"mjpeg".as_ptr());
            if codec.is_null() {
                return None;
            }
            let ctx = ffi::avcodec_alloc_context3(codec);
            if ctx.is_null() {
                return None;
            }
            (*ctx).width = width;
            (*ctx).height = height;
            (*ctx).pix_fmt = pixel;
            (*ctx).time_base = ffi::AVRational { num: 1, den: 30 };
            (*ctx).global_quality = PREVIEW_QSCALE * FF_QP2LAMBDA;
            (*ctx).flags |= ffi::AV_CODEC_FLAG_QSCALE as i32;
            (*ctx).thread_count = PREVIEW_ENCODER_THREADS;
            (*ctx).thread_type = ffi::FF_THREAD_SLICE;
            if ffi::avcodec_open2(ctx, codec, ptr::null_mut()) < 0 {
                let mut ctx = ctx;
                ffi::avcodec_free_context(&mut ctx);
                return None;
            }

            let frame = ffi::av_frame_alloc();
            if frame.is_null() {
                let mut ctx = ctx;
                ffi::avcodec_free_context(&mut ctx);
                return None;
            }
            (*frame).format = pixel as i32;
            (*frame).width = width;
            (*frame).height = height;
            if ffi::av_frame_get_buffer(frame, 32) < 0 {
                let mut frame = frame;
                ffi::av_frame_free(&mut frame);
                let mut ctx = ctx;
                ffi::avcodec_free_context(&mut ctx);
                return None;
            }

            let sws = ffi::sws_getContext(
                width,
                height,
                ffi::AVPixelFormat::AV_PIX_FMT_RGB24,
                width,
                height,
                pixel,
                1, // SWS_FAST_BILINEAR; ffmpeg-sys does not export the flag enum
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null(),
            );
            if sws.is_null() {
                let mut frame = frame;
                ffi::av_frame_free(&mut frame);
                let mut ctx = ctx;
                ffi::avcodec_free_context(&mut ctx);
                return None;
            }

            let packet = ffi::av_packet_alloc();
            if packet.is_null() {
                ffi::sws_freeContext(sws);
                let mut frame = frame;
                ffi::av_frame_free(&mut frame);
                let mut ctx = ctx;
                ffi::avcodec_free_context(&mut ctx);
                return None;
            }

            Some(Self {
                ctx,
                frame,
                sws,
                packet,
                width,
                height,
                out: Vec::with_capacity(256 * 1024),
            })
        }
    }

    /// Encodes one RGB frame and returns the JPEG bytes. The buffer is reused,
    /// so the result is only valid until the next call.
    fn encode(&mut self, rgb: &[u8], stride: u32) -> Option<&[u8]> {
        // A frame smaller than one row per line cannot be converted; the caller
        // hands us whatever the sws context produced, which is well formed, but
        // a resolution change mid-session can race the rebuild.
        let stride_i32 = i32::try_from(stride).ok()?;
        let height_usize = usize::try_from(self.height).ok()?;
        let min_bytes = (stride as usize).checked_mul(height_usize)?;
        if stride_i32 <= 0 || rgb.len() < min_bytes {
            return None;
        }
        unsafe {
            // The encoder keeps a reference to the frame while its slice
            // threads run, so the next conversion must not write into it.
            if ffi::av_frame_make_writable(self.frame) < 0 {
                return None;
            }
            let data = [rgb.as_ptr(), ptr::null(), ptr::null(), ptr::null()];
            let lines = [stride_i32, 0, 0, 0];
            ffi::sws_scale(
                self.sws,
                data.as_ptr(),
                lines.as_ptr(),
                0,
                self.height,
                (*self.frame).data.as_ptr(),
                (*self.frame).linesize.as_ptr(),
            );

            if ffi::avcodec_send_frame(self.ctx, self.frame) < 0 {
                return None;
            }
            self.out.clear();
            while ffi::avcodec_receive_packet(self.ctx, self.packet) == 0 {
                let raw_size = (*self.packet).size;
                let data_ptr = (*self.packet).data;
                if raw_size > 0 && !data_ptr.is_null() {
                    self.out
                        .extend_from_slice(std::slice::from_raw_parts(data_ptr, raw_size as usize));
                }
                ffi::av_packet_unref(self.packet);
            }
            (!self.out.is_empty()).then_some(&self.out)
        }
    }
}

impl Drop for PreviewEncoder {
    fn drop(&mut self) {
        unsafe {
            if !self.packet.is_null() {
                ffi::av_packet_free(&mut self.packet);
            }
            if !self.sws.is_null() {
                ffi::sws_freeContext(self.sws);
            }
            if !self.frame.is_null() {
                ffi::av_frame_free(&mut self.frame);
            }
            if !self.ctx.is_null() {
                ffi::avcodec_free_context(&mut self.ctx);
            }
        }
    }
}

/// Independent cap for `/api/preview.mjpeg` JPEG encoding so 120-165fps streams
/// never get dragged down by CPU JPEG re-encoding while decode + Softcam run unthrottled.
const PREVIEW_MIN_INTERVAL_MS: u64 = 16;

fn preview_interval_elapsed(last_emit_ms: u64, now_ms: u64) -> bool {
    last_emit_ms == 0 || now_ms.saturating_sub(last_emit_ms) >= PREVIEW_MIN_INTERVAL_MS
}

fn spawn_ui_encoder(channel: PreviewSink) -> Option<SyncSender<UiFrame>> {
    let (tx, rx) = sync_channel::<UiFrame>(1);

    let spawn_res = thread::Builder::new()
        .name("sender-ui-jpeg".to_string())
        .spawn(move || {
            // Rebuilt only when the capture size changes: an mjpeg context cannot
            // be resized, and switching resolution is rare.
            let mut encoder: Option<PreviewEncoder> = None;
            let mut encoder_size = (0u32, 0u32);
            let mut last_preview_ms: u64 = 0;

            while let Ok(frame) = rx.recv() {
                if !preview_shm::has_mjpeg_subscribers() {
                    continue;
                }
                let now = now_ms();
                if !preview_interval_elapsed(last_preview_ms, now) || !preview_can_accept() {
                    continue;
                }

                if encoder_size != (frame.width, frame.height) {
                    encoder = PreviewEncoder::new(frame.width, frame.height);
                    encoder_size = (frame.width, frame.height);
                    if encoder.is_none() {
                        println!(
                            "sender: no preview encoder for {}x{}",
                            frame.width, frame.height
                        );
                    }
                }
                let Some(encoder) = encoder.as_mut() else {
                    continue;
                };
                if let Some(jpeg) = encoder.encode(&frame.rgb_data, frame.stride) {
                    last_preview_ms = now;
                    send_preview_frame(&channel, jpeg);
                }
            }
        });

    match spawn_res {
        Ok(_) => Some(tx),
        Err(err) => {
            eprintln!("sender: failed to spawn preview JPEG thread: {err}");
            None
        }
    }
}

/// Reference-counted FFmpeg `AVFrame` wrapper safe to move across threads.
struct ClonedAvFrame(*mut ffi::AVFrame);

unsafe impl Send for ClonedAvFrame {}

impl ClonedAvFrame {
    fn clone_from(src: &ff::util::frame::Video) -> Option<Self> {
        let ptr = unsafe { ffi::av_frame_clone(src.as_ptr()) };
        if ptr.is_null() {
            None
        } else {
            Some(Self(ptr))
        }
    }
}

impl Drop for ClonedAvFrame {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                ffi::av_frame_free(&mut self.0);
            }
        }
    }
}

struct ShmWorkerState {
    latest: Mutex<Option<ClonedAvFrame>>,
    cv: Condvar,
    closed: AtomicBool,
}

/// Single-slot latest-frame async SHM preview worker.
/// Never backpressures the 120-165fps decode loop: newer frames overwrite any
/// unconsumed slot via zero-copy `av_frame_clone`.
struct ShmPreviewWorker {
    state: Arc<ShmWorkerState>,
    handle: Option<JoinHandle<()>>,
}

impl ShmPreviewWorker {
    fn spawn() -> Option<Self> {
        let state = Arc::new(ShmWorkerState {
            latest: Mutex::new(None),
            cv: Condvar::new(),
            closed: AtomicBool::new(false),
        });
        let worker_state = Arc::clone(&state);
        let handle = match thread::Builder::new()
            .name("sender-shm-preview".to_string())
            .spawn(move || {
                let mut sws_shm: Option<SwsSlot> = None;
                loop {
                    let frame = {
                        let mut guard = lock_unpoisoned(&worker_state.latest);
                        while guard.is_none() && !worker_state.closed.load(Ordering::Acquire) {
                            guard = worker_state
                                .cv
                                .wait(guard)
                                .unwrap_or_else(|e| e.into_inner());
                        }
                        if worker_state.closed.load(Ordering::Acquire) && guard.is_none() {
                            break;
                        }
                        guard.take()
                    };
                    let Some(frame) = frame else {
                        continue;
                    };
                    let av = unsafe { &*frame.0 };
                    let width = av.width.max(0) as u32;
                    let height = av.height.max(0) as u32;
                    if width == 0 || height == 0 || av.format < 0 {
                        continue;
                    }
                    let (shm_w, shm_h) = preview_shm::fit_preview_dimensions(width, height);
                    if shm_w == 0 || shm_h == 0 {
                        continue;
                    }

                    // Fast path: 1:1 NV12 -> RGBA32 parallel converter directly into SHM slot.
                    // Requires even width and height (odd frames fall through to `sws_scale`
                    // so rightmost/bottom columns are never left stale) and uses tight
                    // last-row byte spans safe under FFmpeg `apply_cropping` pointer offsets.
                    if av.format == ffi::AVPixelFormat::AV_PIX_FMT_NV12 as c_int
                        && shm_w == width
                        && shm_h == height
                        && width.is_multiple_of(2)
                        && height.is_multiple_of(2)
                        && !av.data[0].is_null()
                        && !av.data[1].is_null()
                        && av.linesize[0] > 0
                        && av.linesize[1] > 0
                    {
                        let y_stride = av.linesize[0] as usize;
                        let uv_stride = av.linesize[1] as usize;
                        let w = width as usize;
                        let h = height as usize;
                        if y_stride >= w
                            && uv_stride >= w
                            && let (Some(y_len), Some(uv_len)) = (
                                y_stride.checked_mul(h - 1).and_then(|v| v.checked_add(w)),
                                uv_stride
                                    .checked_mul((h / 2) - 1)
                                    .and_then(|v| v.checked_add(w)),
                            )
                        {
                            let ok = preview_shm::publish_rgba_in_place(shm_w, shm_h, |dst_ptr, dst_stride| {
                                let Some(dst_len) = dst_stride.checked_mul(shm_h as usize) else {
                                    return false;
                                };
                                unsafe {
                                    let y_slice = std::slice::from_raw_parts(av.data[0], y_len);
                                    let uv_slice = std::slice::from_raw_parts(av.data[1], uv_len);
                                    let dst_slice = std::slice::from_raw_parts_mut(dst_ptr, dst_len);
                                    preview_shm::convert_nv12_to_rgba_parallel(
                                        y_slice,
                                        y_stride,
                                        uv_slice,
                                        uv_stride,
                                        w,
                                        h,
                                        dst_slice,
                                    )
                                }
                            });
                            if ok {
                                continue;
                            }
                        }
                    }

                    // Fallback path: FFmpeg sws_scale directly into SHM slot (handles YUV420P, 4K scale, etc.).
                    let pix_fmt = unsafe { std::mem::transmute::<c_int, ffi::AVPixelFormat>(av.format) };
                    let ff_fmt = ff::format::Pixel::from(pix_fmt);
                    match SwsSlot::ensure(
                        &mut sws_shm,
                        ff_fmt,
                        width,
                        height,
                        ff::format::Pixel::RGBA,
                        shm_w,
                        shm_h,
                    ) {
                        Ok(sws) => {
                            let ok = preview_shm::publish_rgba_in_place(shm_w, shm_h, |dst_ptr, dst_stride| {
                                let Ok(dst_stride_i32) = c_int::try_from(dst_stride) else {
                                    return false;
                                };
                                let Ok(height_i32) = c_int::try_from(height) else {
                                    return false;
                                };
                                unsafe {
                                    let dst_data: [*mut u8; 4] =
                                        [dst_ptr, ptr::null_mut(), ptr::null_mut(), ptr::null_mut()];
                                    let dst_linesize: [c_int; 4] = [dst_stride_i32, 0, 0, 0];
                                    ffi::sws_scale(
                                        sws.as_mut_ptr(),
                                        av.data.as_ptr() as *const *const u8,
                                        av.linesize.as_ptr(),
                                        0,
                                        height_i32,
                                        dst_data.as_ptr(),
                                        dst_linesize.as_ptr(),
                                    ) > 0
                                }
                            });
                            if !ok {
                                sws_shm = None;
                            }
                        }
                        Err(err) => println!("sender: failed to build shm sws context: {err}"),
                    }
                }
            }) {
            Ok(h) => h,
            Err(err) => {
                eprintln!("sender: failed to spawn SHM preview worker: {err}");
                return None;
            }
        };
        Some(Self {
            state,
            handle: Some(handle),
        })
    }

    fn submit(&self, frame: &ff::util::frame::Video) {
        if let Some(cloned) = ClonedAvFrame::clone_from(frame) {
            let mut guard = lock_unpoisoned(&self.state.latest);
            *guard = Some(cloned);
            self.state.cv.notify_one();
        }
    }
}

impl Drop for ShmPreviewWorker {
    fn drop(&mut self) {
        self.state.closed.store(true, Ordering::Release);
        self.state.cv.notify_all();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

/// Picks how frames are decoded. `auto` prefers the GPU but drops to software
/// when a hardware frame turns out to cost more than a software one — the
/// readback to system memory is charged to the same loop, so on a 720p stream
/// the GPU can easily lose.
pub fn set_decoder_mode(mode: String) {
    let pref = match mode.as_str() {
        "hardware" => DECODER_PREF_HARDWARE,
        "software" => DECODER_PREF_SOFTWARE,
        _ => DECODER_PREF_AUTO,
    };
    DECODER_PREF.store(pref, Ordering::Relaxed);
    // An explicit choice deserves a fresh attempt at the GPU, even if an
    // earlier session in this process gave up on it.
    HW_DECODE_FAILED_THIS_SESSION.store(false, Ordering::Relaxed);
    println!("sender: decoder mode = {mode}");
}

#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StreamSource {
    Mjpeg,
    Rtsp,
}

#[derive(Clone, Debug, Default)]
pub struct StreamStartOptions {
    pub host: Option<String>,
    pub port: Option<u16>,
    pub username: Option<String>,
    pub password: Option<String>,
    pub companion_audio_port: Option<u16>,
    pub companion_audio_url: Option<String>,
    pub control_port: Option<u16>,
    pub is_push_receiver: bool,
}

fn percent_encode_userinfo(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        let safe = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~');
        if safe {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

/// Redacts embedded userinfo (`user:pass@`) and sensitive query parameters
/// (`passphrase`, `password`, `token`, `auth`, `streamid` credentials) before logging.
pub fn redact_url_credentials(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_string();
    };
    let (authority, tail) = match rest.find(['/', '?', '#']) {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, ""),
    };
    let safe_authority = match authority.rsplit_once('@') {
        Some((_, host_port)) => format!("***@{host_port}"),
        None => authority.to_string(),
    };
    let safe_tail = if let Some((path, query_and_frag)) = tail.split_once('?') {
        let (query, frag) = match query_and_frag.split_once('#') {
            Some((q, f)) => (q, Some(f)),
            None => (query_and_frag, None),
        };
        let redacted_query = query
            .split('&')
            .map(|pair| {
                let Some((k, v)) = pair.split_once('=') else {
                    return pair.to_string();
                };
                if k.eq_ignore_ascii_case("passphrase")
                    || k.eq_ignore_ascii_case("password")
                    || k.eq_ignore_ascii_case("token")
                    || k.eq_ignore_ascii_case("auth")
                {
                    format!("{k}=***")
                } else if k.eq_ignore_ascii_case("streamid") {
                    let parts: Vec<&str> = v.split(':').collect();
                    if parts.len() >= 3 {
                        format!("{k}={}:{}:***", parts[0], parts[1])
                    } else {
                        pair.to_string()
                    }
                } else {
                    pair.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("&");
        match frag {
            Some(f) => format!("{path}?{redacted_query}#{f}"),
            None => format!("{path}?{redacted_query}"),
        }
    } else {
        tail.to_string()
    };
    format!("{scheme}://{safe_authority}{safe_tail}")
}

/// Validates a host string (IPv4, bracketed IPv6, or RFC-1123 hostname) to prevent
/// URL authority smuggling (`@`, `/`, `?`, `#`, whitespace, or control characters).
pub fn validate_stream_host(host: &str) -> Result<(), String> {
    let h = host.trim();
    if h.is_empty() || h.len() > 253 {
        return Err("invalid stream host: empty or too long".to_string());
    }
    if h.bytes().any(|b| b.is_ascii_control() || b.is_ascii_whitespace()) {
        return Err("invalid stream host: contains whitespace or control chars".to_string());
    }
    if h.parse::<std::net::Ipv4Addr>().is_ok() {
        return Ok(());
    }
    if h.starts_with('[') && h.ends_with(']') {
        let inner = &h[1..h.len() - 1];
        if inner.parse::<std::net::Ipv6Addr>().is_ok() {
            return Ok(());
        }
        return Err("invalid IPv6 stream host".to_string());
    }
    if h.starts_with('.') || h.ends_with('.') || h.starts_with('-') || h.ends_with('-') {
        return Err("invalid stream hostname".to_string());
    }
    if !h
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
    {
        return Err("invalid stream host: disallowed characters".to_string());
    }
    Ok(())
}

/// Enforces strict URL scheme allowlists (`rtsp://` for RTSP, `http://`/`https://` for MJPEG)
/// and host validation to block FFmpeg protocol smuggling (`file://`, `concat:`, etc.).
pub fn validate_stream_url(source: StreamSource, url: &str) -> Result<(), String> {
    let u = url.trim();
    if u.is_empty() || u.len() > 2048 {
        return Err("invalid stream URL: empty or too long".to_string());
    }
    if u.bytes().any(|b| b.is_ascii_control() || b.is_ascii_whitespace()) {
        return Err("invalid stream URL: contains whitespace or control chars".to_string());
    }
    let Some((scheme, _)) = u.split_once("://") else {
        return Err("invalid stream URL: missing scheme".to_string());
    };
    let scheme_lower = scheme.to_ascii_lowercase();
    let allowed = match source {
        StreamSource::Rtsp => scheme_lower == "rtsp",
        StreamSource::Mjpeg => scheme_lower == "http" || scheme_lower == "https",
    };
    if !allowed {
        return Err(format!(
            "disallowed URL scheme '{scheme_lower}' for stream source"
        ));
    }
    let host = extract_url_host(u)
        .ok_or_else(|| "invalid stream URL: missing host".to_string())?;
    validate_stream_host(&host)
}

pub fn build_rtsp_url(
    host: &str,
    port: u16,
    path: &str,
    username: Option<&str>,
    password: Option<&str>,
) -> String {
    let clean_host = host.trim();
    let clean_path = if path.starts_with('/') {
        path.to_string()
    } else {
        format!("/{path}")
    };
    let user = username.map(str::trim).filter(|s| !s.is_empty());
    let pass = password.unwrap_or("");
    let auth = match user {
        Some(u) if !pass.is_empty() => format!(
            "{}:{}@",
            percent_encode_userinfo(u),
            percent_encode_userinfo(pass)
        ),
        Some(u) => format!("{}@", percent_encode_userinfo(u)),
        None => String::new(),
    };
    format!("rtsp://{auth}{clean_host}:{port}{clean_path}")
}

pub fn build_mjpeg_url(host: &str, port: u16) -> String {
    format!("http://{}:{}/video", host.trim(), port)
}

fn extract_url_host(url: &str) -> Option<String> {
    let after_scheme = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
    let authority = after_scheme.split(['/', '?', '#']).next()?;
    let host_port = authority.rsplit_once('@').map(|(_, hp)| hp).unwrap_or(authority);
    if host_port.starts_with('[') {
        let end = host_port.find(']')?;
        Some(host_port[..=end].to_string())
    } else {
        let host = host_port.split(':').next()?.trim();
        (!host.is_empty()).then(|| host.to_string())
    }
}

fn strip_rtsp_scheme(url: &str) -> Option<&str> {
    let (scheme, rest) = url.split_once("://")?;
    scheme.eq_ignore_ascii_case("rtsp").then_some(rest)
}

fn inject_rtsp_credentials(
    url: &str,
    username: Option<&str>,
    password: Option<&str>,
) -> String {
    let Some(rest) = strip_rtsp_scheme(url) else {
        return url.to_string();
    };
    let user = username.map(str::trim).filter(|s| !s.is_empty());
    let Some(u) = user else {
        return url.to_string();
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    if authority.contains('@') {
        return url.to_string();
    }
    let pass = password.unwrap_or("");
    let auth = if pass.is_empty() {
        format!("{}@", percent_encode_userinfo(u))
    } else {
        format!(
            "{}:{}@",
            percent_encode_userinfo(u),
            percent_encode_userinfo(pass)
        )
    };
    format!("rtsp://{auth}{rest}")
}

/// Derives the companion PCM RTSP URL (`rtspPort + 1`) from a primary RTSP URL,
/// preserving credentials and host.
pub fn derive_rtsp_companion_url(video_url: &str) -> Option<String> {
    let rest = strip_rtsp_scheme(video_url)?;
    let (authority, _) = match rest.find(['/', '?', '#']) {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, ""),
    };
    let (auth_prefix, host_port) = match authority.rsplit_once('@') {
        Some((a, hp)) => (format!("{a}@"), hp),
        None => (String::new(), authority),
    };
    let (host, port) = if host_port.starts_with('[') {
        let end = host_port.find(']')?;
        let h = &host_port[..=end];
        let p = host_port[end + 1..]
            .strip_prefix(':')
            .and_then(|s| s.parse::<u16>().ok())
            .filter(|&p| p > 0)
            .unwrap_or(8554);
        (h, p)
    } else if let Some((h, p_str)) = host_port.rsplit_once(':') {
        let p = p_str.parse::<u16>().ok().filter(|&p| p > 0).unwrap_or(8554);
        (h, p)
    } else {
        (host_port, 8554)
    };
    if host.is_empty() {
        return None;
    }
    let next_port = port.checked_add(1)?;
    Some(format!("rtsp://{auth_prefix}{host}:{next_port}/live"))
}

pub fn resolve_stream_urls(
    source: StreamSource,
    raw_url: &str,
    opts: &StreamStartOptions,
) -> (String, Option<String>) {
    let trimmed_raw = raw_url.trim();
    let user = opts.username.as_deref();
    let pass = opts.password.as_deref();

    let video_url = if let Some(host) = opts.host.as_deref().map(str::trim).filter(|s| !s.is_empty())
    {
        match source {
            StreamSource::Mjpeg => build_mjpeg_url(host, opts.port.unwrap_or(8080)),
            StreamSource::Rtsp => {
                build_rtsp_url(host, opts.port.unwrap_or(8554), "/live", user, pass)
            }
        }
    } else if !trimmed_raw.is_empty() {
        match source {
            StreamSource::Mjpeg => trimmed_raw.to_string(),
            StreamSource::Rtsp => inject_rtsp_credentials(trimmed_raw, user, pass),
        }
    } else {
        match source {
            StreamSource::Mjpeg => build_mjpeg_url("127.0.0.1", opts.port.unwrap_or(8080)),
            StreamSource::Rtsp => {
                build_rtsp_url("127.0.0.1", opts.port.unwrap_or(8554), "/live", user, pass)
            }
        }
    };

    let host_for_audio = opts
        .host
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| extract_url_host(&video_url));

    let companion_audio_url = if let Some(explicit) = opts
        .companion_audio_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(inject_rtsp_credentials(explicit, user, pass))
    } else if let Some(audio_port) = opts.companion_audio_port.filter(|&p| p > 0) {
        host_for_audio.map(|h| build_rtsp_url(&h, audio_port, "/live", user, pass))
    } else if source == StreamSource::Mjpeg {
        // HTTP-MJPEG standalone RTSP audio defaults to port 8554 on the same host.
        host_for_audio.map(|h| build_rtsp_url(&h, 8554, "/live", user, pass))
    } else {
        None
    };

    (video_url, companion_audio_url)
}

fn update_latest_video_pts(secs: f64) {
    if secs.is_finite() {
        *lock_unpoisoned(&LATEST_VIDEO_PTS) = Some((secs, Instant::now()));
    }
}

fn clear_latest_video_pts() {
    *lock_unpoisoned(&LATEST_VIDEO_PTS) = None;
}

fn compute_av_delta_ms(audio_pts_sec: Option<f64>, video_sample: Option<(f64, Instant)>) -> Option<f32> {
    let a_sec = audio_pts_sec.filter(|v| v.is_finite())?;
    let (v_sec, v_at) = video_sample.filter(|(v, _)| v.is_finite())?;
    let est_v = v_sec + v_at.elapsed().as_secs_f64();
    let delta_ms = (a_sec - est_v) * 1000.0;
    (delta_ms.is_finite() && delta_ms.abs() < 60_000.0).then_some(delta_ms as f32)
}

fn current_av_delta_ms(audio_pts_sec: Option<f64>) -> Option<f32> {
    let sample = *lock_unpoisoned(&LATEST_VIDEO_PTS);
    compute_av_delta_ms(audio_pts_sec, sample)
}

pub fn start_sender(source: StreamSource, url: String, on_frame: PreviewSink) -> bool {
    start_sender_with_options(source, url, StreamStartOptions::default(), on_frame)
}

fn spawn_control_latency_probe(
    session_gen: u64,
    host: String,
    control_port: u16,
    basic_auth: Option<(String, String)>,
) {
    let _ = thread::Builder::new()
        .name("sender-lat-probe".to_string())
        .spawn(move || {
            let client = match reqwest::blocking::Client::builder()
                .timeout(Duration::from_millis(600))
                .redirect(reqwest::redirect::Policy::none())
                .no_proxy()
                .build()
            {
                Ok(c) => c,
                Err(_) => return,
            };
            let ping_url = format!("http://{host}:{control_port}/ping");
            let status_url = format!("http://{host}:{control_port}/status");
            let mut rtt_window: Vec<f32> = Vec::with_capacity(5);

            while is_session_active(session_gen) {
                let t0 = Instant::now();
                if let Ok(resp) = client.get(&ping_url).send()
                    && resp.status().is_success()
                {
                    let rtt_ms = t0.elapsed().as_secs_f32() * 1000.0;
                    if rtt_ms.is_finite() {
                        if rtt_window.len() >= 5 {
                            rtt_window.remove(0);
                        }
                        rtt_window.push(rtt_ms);
                        if let Some(&min_rtt) = rtt_window
                            .iter()
                            .min_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal))
                        {
                            LAT_RTT_MS_BITS.store(min_rtt.to_bits(), Ordering::Relaxed);
                            LAT_TRANSPORT_MS_BITS
                                .store((min_rtt * 0.5).to_bits(), Ordering::Relaxed);
                            LAT_TRANSPORT_VALID.store(true, Ordering::Release);
                        }
                    }
                }

                if !is_session_active(session_gen) {
                    break;
                }

                let mut status_req = client.get(&status_url);
                if let Some((ref u, ref p)) = basic_auth {
                    status_req = status_req.basic_auth(u, Some(p));
                }
                if let Ok(resp) = status_req.send()
                    && resp.content_length().is_none_or(|len| len <= 64 * 1024)
                    && let Ok(v) = resp.json::<serde_json::Value>()
                {
                    let enc = v["encode_latency_ms"]
                        .as_f64()
                        .or_else(|| v["mobile_encode_ms"].as_f64())
                        .map(|n| n as f32)
                        .filter(|n| n.is_finite() && *n > 0.0 && *n < 1000.0);
                    if let Some(enc_ms) = enc {
                        LAT_ENCODE_MS_BITS.store(enc_ms.to_bits(), Ordering::Relaxed);
                        LAT_ENCODE_VALID.store(true, Ordering::Release);
                    }
                }

                if !sleep_interruptible(Duration::from_secs(2), || is_session_active(session_gen)) {
                    return;
                }
            }
        });
}

pub fn start_sender_with_options(
    source: StreamSource,
    url: String,
    opts: StreamStartOptions,
    on_frame: PreviewSink,
) -> bool {
    if let Some(ref host) = opts.host
        && !host.trim().is_empty()
        && let Err(err) = validate_stream_host(host)
    {
        set_sender_error("INVALID_URL", err);
        return false;
    }
    let (video_url, companion_audio_url) = resolve_stream_urls(source, &url, &opts);
    if let Err(err) = validate_stream_url(source, &video_url) {
        set_sender_error("INVALID_URL", err);
        return false;
    }
    if let Some(ref ca) = companion_audio_url
        && let Err(err) = validate_stream_url(StreamSource::Rtsp, ca)
    {
        set_sender_error("INVALID_URL", format!("invalid companion audio URL: {err}"));
        return false;
    }
    let safe_video = redact_url_credentials(&video_url);
    let safe_audio = companion_audio_url.as_deref().map(redact_url_credentials);
    println!(
        "sender: starting stream from {} at {} (companion_audio={:?}, push_receiver={})",
        source as u8, safe_video, safe_audio, opts.is_push_receiver
    );

    let basic_auth = opts
        .username
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty())
        .map(|u| (u.to_string(), opts.password.clone().unwrap_or_default()));

    let probe_target = if !opts.is_push_receiver {
        opts.host
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| extract_url_host(&video_url))
            .map(|host| (host, opts.control_port.filter(|&p| p > 0).unwrap_or(8080)))
    } else {
        None
    };

    let session_gen = {
        let _lifecycle = lock_unpoisoned(&SENDER_LIFECYCLE_LOCK);
        if SENDER_RUNNING.load(Ordering::Acquire) || SENDER_STOPPING.load(Ordering::Acquire) {
            set_sender_error("ALREADY_RUNNING", "上一路视频流仍在退出，请稍候重试");
            return false;
        }
        let session_gen = SENDER_SESSION_GEN.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        clear_sender_error();
        clear_preview_and_metrics();
        reset_latency_stats();
        LAT_IS_PUSH_RECEIVER.store(opts.is_push_receiver, Ordering::Release);
        DECODER_MODE.store(
            if source == StreamSource::Rtsp { DECODER_STARTING } else { DECODER_NONE },
            Ordering::Release,
        );
        SENDER_STATE.store(STATE_CONNECTING, Ordering::Release);
        SENDER_RUNNING.store(true, Ordering::Release);
        clear_latest_video_pts();
        crate::audio::clear_stats();
        set_sender_end_reason("connecting");
        refresh_preview_channel();
        HW_DECODE_FAILED_THIS_SESSION.store(false, Ordering::Relaxed);

        let worker_basic_auth = basic_auth.clone();
        let spawn_res = thread::Builder::new()
            .name("sender-worker".to_string())
            .spawn(move || match source {
                StreamSource::Mjpeg => {
                    run_mjpeg(session_gen, on_frame, video_url, companion_audio_url, worker_basic_auth)
                }
                StreamSource::Rtsp => {
                    run_rtsp(session_gen, on_frame, video_url, companion_audio_url)
                }
            });
        match spawn_res {
            Ok(handle) => {
                *lock_unpoisoned(&SENDER_THREAD) = Some(handle);
                session_gen
            }
            Err(err) => {
                SENDER_RUNNING.store(false, Ordering::Release);
                SENDER_STATE.store(STATE_IDLE, Ordering::Release);
                DECODER_MODE.store(DECODER_NONE, Ordering::Release);
                set_sender_error("SPAWN_FAILED", format!("failed to spawn stream worker: {err}"));
                return false;
            }
        }
    };

    if let Some((host, ctl_port)) = probe_target {
        spawn_control_latency_probe(session_gen, host, ctl_port, basic_auth);
    }
    true
}

pub fn stop_sender() {
    let (stop_gen, handle_to_join) = {
        let _lifecycle = lock_unpoisoned(&SENDER_LIFECYCLE_LOCK);
        let was_running = SENDER_RUNNING.load(Ordering::Acquire);
        let was_stopping = SENDER_STOPPING.load(Ordering::Acquire);
        let mut thread_guard = lock_unpoisoned(&SENDER_THREAD);

        if was_stopping {
            // Already stopping: re-assert abort flags without bumping SENDER_SESSION_GEN
            // so the active joiner thread's generation check still clears SENDER_STOPPING.
            SENDER_RUNNING.store(false, Ordering::Release);
            RTSP_IO_DEADLINE_MS.store(1, Ordering::Relaxed);
            return;
        }
        if !was_running && thread_guard.is_none() {
            SENDER_STATE.store(STATE_IDLE, Ordering::Release);
            DECODER_MODE.store(DECODER_NONE, Ordering::Release);
            SENDER_STOP_CV.notify_all();
            return;
        }

        let stop_gen = SENDER_SESSION_GEN.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        SENDER_STATE.store(STATE_STOPPING, Ordering::Release);
        SENDER_RUNNING.store(false, Ordering::Release);
        RTSP_IO_DEADLINE_MS.store(1, Ordering::Relaxed);
        DECODER_MODE.store(DECODER_NONE, Ordering::Release);
        clear_preview_and_metrics();
        set_sender_end_reason("stop requested by client");
        refresh_preview_channel();

        let handle = thread_guard.take();
        if handle.is_none() {
            SENDER_STOPPING.store(false, Ordering::Release);
            SENDER_STATE.store(STATE_IDLE, Ordering::Release);
            SENDER_STOP_CV.notify_all();
            return;
        }
        SENDER_STOPPING.store(true, Ordering::Release);
        (stop_gen, handle)
    };

    let finish_stop = move |handle: Option<JoinHandle<()>>| {
        if let Some(h) = handle {
            let _ = h.join();
        }
        let _lifecycle = lock_unpoisoned(&SENDER_LIFECYCLE_LOCK);
        if SENDER_SESSION_GEN.load(Ordering::Acquire) == stop_gen {
            clear_preview_and_metrics();
            SENDER_STOPPING.store(false, Ordering::Release);
            SENDER_STATE.store(STATE_IDLE, Ordering::Release);
            SENDER_STOP_CV.notify_all();
        }
    };

    let spawn_res = thread::Builder::new()
        .name("sender-stop".to_string())
        .spawn(move || finish_stop(handle_to_join));
    if spawn_res.is_err() {
        // Fallback when OS refuses a helper thread: clear stopping state so we never wedge.
        let _lifecycle = lock_unpoisoned(&SENDER_LIFECYCLE_LOCK);
        if SENDER_SESSION_GEN.load(Ordering::Acquire) == stop_gen {
            clear_preview_and_metrics();
            SENDER_STOPPING.store(false, Ordering::Release);
            SENDER_STATE.store(STATE_IDLE, Ordering::Release);
            SENDER_STOP_CV.notify_all();
        }
    }
}

pub fn stop_sender_and_wait(timeout: Duration) {
    if sender_is_running() || sender_is_stopping() || lock_unpoisoned(&SENDER_THREAD).is_some() {
        stop_sender();
    }
    let deadline = Instant::now() + timeout;
    let mut guard = lock_unpoisoned(&SENDER_LIFECYCLE_LOCK);
    while sender_is_running() || sender_is_stopping() {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        let (next_guard, wait_res) = SENDER_STOP_CV
            .wait_timeout(guard, remaining)
            .unwrap_or_else(|e| e.into_inner());
        guard = next_guard;
        if wait_res.timed_out() {
            break;
        }
    }
    if sender_is_stopping() {
        SENDER_STOPPING.store(false, Ordering::Release);
        SENDER_STATE.store(STATE_IDLE, Ordering::Release);
    } else if !sender_is_running() {
        SENDER_STATE.store(STATE_IDLE, Ordering::Release);
    }
    drop(guard);
}

// --- Companion RTSP Audio worker (HTTP-MJPEG standalone audio & RTSP PCM port+1) ---

struct CompanionInterrupt {
    session_gen: u64,
    stop: Arc<AtomicBool>,
    deadline_ms: AtomicU64,
}

unsafe extern "C" fn companion_interrupt_cb(opaque: *mut c_void) -> c_int {
    if !SENDER_RUNNING.load(Ordering::Relaxed) {
        return 1;
    }
    if opaque.is_null() {
        return 0;
    }
    let state = unsafe { &*(opaque as *const CompanionInterrupt) };
    if SENDER_SESSION_GEN.load(Ordering::Relaxed) != state.session_gen {
        return 1;
    }
    if state.stop.load(Ordering::Relaxed) {
        return 1;
    }
    let deadline = state.deadline_ms.load(Ordering::Relaxed);
    if deadline != 0 && now_ms() >= deadline {
        return 1;
    }
    0
}

const RTSP_PROTOCOL_WHITELIST: &str = "rtsp,rtp,tcp,udp";

fn apply_rtsp_security_opts(opts: &mut ff::Dictionary) {
    opts.set("protocol_whitelist", RTSP_PROTOCOL_WHITELIST);
}

fn find_rtsp_input_format() -> Result<*const ffi::AVInputFormat, ff::Error> {
    let fmt = unsafe { ffi::av_find_input_format(c"rtsp".as_ptr()) };
    if fmt.is_null() {
        Err(ff::Error::DemuxerNotFound)
    } else {
        Ok(fmt)
    }
}

fn open_companion_rtsp_input(
    url: &str,
    mut opts: ff::Dictionary,
    interrupt: &CompanionInterrupt,
) -> Result<ff::format::context::Input, ff::Error> {
    let c_url = CString::new(url).map_err(|_| ff::Error::InvalidData)?;
    let rtsp_fmt = find_rtsp_input_format()?;
    apply_rtsp_security_opts(&mut opts);
    unsafe {
        let mut ps = ffi::avformat_alloc_context();
        if ps.is_null() {
            return Err(ff::Error::Bug);
        }
        (*ps).interrupt_callback = ffi::AVIOInterruptCB {
            callback: Some(companion_interrupt_cb),
            opaque: (interrupt as *const CompanionInterrupt) as *mut c_void,
        };

        let mut opts_ptr = opts.disown();
        let open_ret = ffi::avformat_open_input(
            &mut ps,
            c_url.as_ptr(),
            rtsp_fmt,
            &mut opts_ptr,
        );
        let _ = ff::Dictionary::own(opts_ptr);
        if open_ret < 0 {
            if !ps.is_null() {
                ffi::avformat_free_context(ps);
            }
            return Err(ff::Error::from(open_ret));
        }

        let info_ret = ffi::avformat_find_stream_info(ps, ptr::null_mut());
        if info_ret < 0 {
            ffi::avformat_close_input(&mut ps);
            return Err(ff::Error::from(info_ret));
        }

        Ok(ff::format::context::Input::wrap(ps))
    }
}

struct CompanionAudioHandle {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl CompanionAudioHandle {
    fn spawn(session_gen: u64, url: String) -> Option<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop);
        let handle = match thread::Builder::new()
            .name("sender-companion-audio".to_string())
            .spawn(move || {
                run_companion_rtsp_audio(session_gen, url, stop_clone);
            }) {
            Ok(h) => h,
            Err(err) => {
                eprintln!("sender: failed to spawn companion RTSP audio worker: {err}");
                return None;
            }
        };
        Some(Self {
            stop,
            handle: Some(handle),
        })
    }
}

impl Drop for CompanionAudioHandle {
    fn drop(&mut self) {
        // Signal stop and detach instead of blocking run_rtsp reconnect/stop for 4s
        // while FFmpeg unwinds a half-open companion RTSP audio socket.
        self.stop.store(true, Ordering::Release);
        let _ = self.handle.take();
    }
}

/// Validated read-only view over an FFmpeg `AV_PIX_FMT_NV12` frame's Y and UV planes.
struct Nv12PlaneView<'a> {
    y: &'a [u8],
    y_stride: u32,
    uv: &'a [u8],
    uv_stride: u32,
    width: u32,
    height: u32,
}

/// Extracts validated read-only Y/UV plane slices from an FFmpeg `AV_PIX_FMT_NV12`
/// `Video` frame without invoking `ffmpeg-next`'s panicking `stride()` / `data()` wrappers.
///
/// Slice lengths stop at the exact last active pixel/chroma pair of the final row
/// (`(h - 1) * stride + row_bytes`), preventing OOB over-reads on left/top-cropped
/// buffers (`apply_cropping`) and safely supporting `linesize > width` padding and
/// odd or non-16-aligned dimensions.
fn nv12_planes_from_video_frame(frame: &ff::util::frame::Video) -> Option<Nv12PlaneView<'_>> {
    let av = unsafe { &*frame.as_ptr() };
    if av.format != ffi::AVPixelFormat::AV_PIX_FMT_NV12 as c_int {
        return None;
    }
    if !(16..=16384).contains(&av.width) || !(16..=16384).contains(&av.height) {
        return None;
    }
    if av.data[0].is_null()
        || av.data[1].is_null()
        || av.linesize[0] <= 0
        || av.linesize[1] <= 0
    {
        return None;
    }
    let width = av.width as u32;
    let height = av.height as u32;
    let y_stride = u32::try_from(av.linesize[0]).ok()?;
    let uv_stride = u32::try_from(av.linesize[1]).ok()?;
    let w = width as usize;
    let h = height as usize;
    let even_w = w & !1;
    let uv_rows = h / 2;
    let ys = y_stride as usize;
    let uvs = uv_stride as usize;
    if uv_rows == 0 || ys < w || uvs < even_w {
        return None;
    }
    let y_len = ys.checked_mul(h - 1)?.checked_add(w)?;
    let uv_len = uvs.checked_mul(uv_rows - 1)?.checked_add(even_w)?;
    // Safety: `av.data[0]` and `av.data[1]` are non-null NV12 planes owned by `frame`
    // with positive strides >= row widths; returned borrows live no longer than `frame`.
    let (y, uv) = unsafe {
        (
            std::slice::from_raw_parts(av.data[0], y_len),
            std::slice::from_raw_parts(av.data[1], uv_len),
        )
    };
    Some(Nv12PlaneView {
        y,
        y_stride,
        uv,
        uv_stride,
        width,
        height,
    })
}

/// Pushes an FFmpeg NV12 frame straight into the virtual camera's recycled frame
/// pool (`vc::push_nv12_planes`), stripping row padding and aligning odd dimensions
/// without intermediate `.to_vec()` heap churn.
fn push_video_frame_nv12_to_vcam(frame: &ff::util::frame::Video) -> bool {
    if let Some(view) = nv12_planes_from_video_frame(frame) {
        push_nv12_planes(
            view.y,
            view.y_stride,
            view.uv,
            view.uv_stride,
            view.width,
            view.height,
        );
        true
    } else {
        false
    }
}

/// Safely extracts a native-endian packed `f32` PCM byte slice from an FFmpeg
/// `Audio` frame without invoking `ffmpeg-next`'s panicking `Audio::data(0)` when
/// `nb_samples == 0` / `linesize[0] == 0`. Rejects planar formats (`FLTP`, etc.),
/// channel mismatches, and null/undersized plane buffers.
fn packed_f32_bytes_from_audio_frame(
    frame: &ff::util::frame::Audio,
    expected_channels: usize,
) -> Option<&[u8]> {
    if expected_channels == 0
        || frame.is_planar()
        || !frame.is_packed()
        || frame.format() != ff::format::Sample::F32(ff::format::sample::Type::Packed)
    {
        return None;
    }
    let av = unsafe { &*frame.as_ptr() };
    if av.nb_samples <= 0 || av.linesize[0] <= 0 {
        return None;
    }
    if usize::from(frame.channels()) != expected_channels {
        return None;
    }
    let ptr = if !av.extended_data.is_null() {
        unsafe { *av.extended_data }
    } else {
        av.data[0]
    };
    if ptr.is_null() {
        return None;
    }
    let byte_len = (av.nb_samples as usize)
        .checked_mul(expected_channels)?
        .checked_mul(std::mem::size_of::<f32>())?;
    let avail = av.linesize[0] as usize;
    if byte_len == 0 || avail < byte_len {
        return None;
    }
    // Safety: `ptr` points to packed `AV_SAMPLE_FMT_FLT` memory owned by `frame`
    // with `avail >= byte_len` readable bytes; returning `&[u8]` avoids any
    // unaligned `f32` pointer cast UB even on custom unaligned buffers.
    Some(unsafe { std::slice::from_raw_parts(ptr, byte_len) })
}

type AudioSwrSpec = (
    ff::format::Sample,
    ff::ChannelLayout,
    u32,
    ff::ChannelLayout,
    u32,
);

/// Shared zero-copy / resampled `ne_f32` audio delivery state used by both
/// `run_rtsp` and `run_companion_rtsp_audio`. Bypasses `SwrContext` completely
/// when decoded frames are already packed `F32` at the output rate & channel layout,
/// and explicitly routes planar/mismatched formats through `SwrContext` into
/// `AudioPlayer::push_ne_f32_bytes`.
struct PackedF32AudioResampler {
    swr_ctx: Option<ff::software::resampling::Context>,
    swr_spec: Option<AudioSwrSpec>,
}

impl PackedF32AudioResampler {
    fn new() -> Self {
        Self {
            swr_ctx: None,
            swr_spec: None,
        }
    }

    fn reset(&mut self) {
        self.swr_ctx = None;
        self.swr_spec = None;
    }

    #[cfg(test)]
    fn has_swr(&self) -> bool {
        self.swr_ctx.is_some()
    }

    fn extract_or_resample<'a>(
        &mut self,
        decoded_audio: &'a ff::util::frame::Audio,
        resampled_slot: &'a mut ff::util::frame::Audio,
        out_channels: usize,
        out_rate: u32,
        log_prefix: &str,
    ) -> Option<&'a [u8]> {
        let in_fmt = decoded_audio.format();
        let in_rate = decoded_audio.rate();
        let in_channels = usize::from(decoded_audio.channels());
        if in_rate == 0 || in_channels == 0 || out_channels == 0 || out_rate == 0 {
            return None;
        }
        let in_layout = if decoded_audio.channel_layout().is_empty() {
            ff::ChannelLayout::default(decoded_audio.channels() as i32)
        } else {
            decoded_audio.channel_layout()
        };
        let out_layout = ff::ChannelLayout::default(out_channels as i32);

        // Fast zero-resample path: decoded frame is already packed native-endian
        // `f32` matching output rate & channel layout (never triggers for planar
        // formats like `AV_SAMPLE_FMT_FLTP`).
        if !decoded_audio.is_planar()
            && decoded_audio.is_packed()
            && in_fmt == ff::format::Sample::F32(ff::format::sample::Type::Packed)
            && in_rate == out_rate
            && in_channels == out_channels
            && in_layout == out_layout
        {
            if self.swr_ctx.is_some() {
                self.reset();
            }
            return packed_f32_bytes_from_audio_frame(decoded_audio, out_channels);
        }

        let spec = (in_fmt, in_layout, in_rate, out_layout, out_rate);
        if self.swr_ctx.is_none() || self.swr_spec != Some(spec) {
            match ff::software::resampling::Context::get(
                in_fmt,
                in_layout,
                in_rate,
                ff::format::Sample::F32(ff::format::sample::Type::Packed),
                out_layout,
                out_rate,
            ) {
                Ok(ctx) => {
                    self.swr_ctx = Some(ctx);
                    self.swr_spec = Some(spec);
                }
                Err(err) => {
                    eprintln!("{log_prefix}: {err}");
                    self.reset();
                    return None;
                }
            }
        }

        let swr = self.swr_ctx.as_mut()?;
        if swr.run(decoded_audio, resampled_slot).is_err() {
            return None;
        }
        packed_f32_bytes_from_audio_frame(resampled_slot, out_channels)
    }

    fn deliver_to_player(
        &mut self,
        decoded_audio: &ff::util::frame::Audio,
        player: &mut crate::audio::AudioPlayer,
        av_delta_ms: Option<f32>,
        log_prefix: &str,
    ) {
        let mut resampled = ff::util::frame::Audio::empty();
        if let Some(raw_bytes) = self.extract_or_resample(
            decoded_audio,
            &mut resampled,
            player.channels(),
            player.sample_rate(),
            log_prefix,
        ) {
            player.push_ne_f32_bytes(raw_bytes, av_delta_ms);
        }
    }
}

fn run_companion_rtsp_audio(session_gen: u64, url: String, stop: Arc<AtomicBool>) {
    if ff::init().is_err() {
        return;
    }
    let interrupt = CompanionInterrupt {
        session_gen,
        stop: Arc::clone(&stop),
        deadline_ms: AtomicU64::new(0),
    };
    let should_continue = || is_session_active(session_gen) && !stop.load(Ordering::Acquire);
    let mut backoff = ExponentialBackoff::new(Duration::from_millis(150), Duration::from_millis(5000));

    let safe_url = redact_url_credentials(&url);
    println!("sender: companion RTSP audio worker armed for {safe_url}");

    'outer: while should_continue() {
        if !crate::audio::is_audio_enabled() {
            backoff.reset();
            if !sleep_interruptible(Duration::from_millis(80), should_continue) {
                break 'outer;
            }
            continue;
        }

        let lat = RtspLatencyOptions::from_globals(&url);
        let mut opts = ff::Dictionary::new();
        opts.set("rtsp_transport", lat.transport);
        opts.set("timeout", "1500000");
        opts.set("rw_timeout", "1500000");
        opts.set("fflags", "nobuffer");
        opts.set("flags", "low_delay");
        // Audio-only RTSP servers (e.g. Opus/PCM) need a slightly wider initial
        // probe budget so SDP/first-packet handshake never times out (-138);
        // runtime latency stays zero-buffered via fflags=nobuffer + max_delay=0.
        opts.set("probesize", "65536");
        opts.set("analyzeduration", "500000");
        opts.set("max_delay", "0");
        opts.set("reorder_queue_size", "0");
        opts.set("tcp_nodelay", "1");

        interrupt
            .deadline_ms
            .store(now_ms().saturating_add(5000), Ordering::Relaxed);
        let open_res = open_companion_rtsp_input(&url, opts, &interrupt);
        interrupt.deadline_ms.store(0, Ordering::Relaxed);

        let mut ictx = match open_res {
            Ok(ctx) => ctx,
            Err(_) => {
                if !sleep_interruptible(backoff.next_delay(), should_continue) {
                    break 'outer;
                }
                continue;
            }
        };

        let Some(stream) = ictx.streams().best(ff::media::Type::Audio) else {
            if !sleep_interruptible(backoff.next_delay(), should_continue) {
                break 'outer;
            }
            continue;
        };

        let audio_index = stream.index();
        let a_tb = stream.time_base();
        let Ok(mut adec) = ff::codec::context::Context::from_parameters(stream.parameters())
            .and_then(|ctx| ctx.decoder().audio())
        else {
            if !sleep_interruptible(backoff.next_delay(), should_continue) {
                break 'outer;
            }
            continue;
        };

        println!("sender: companion RTSP audio connected ({safe_url})");

        let mut packet = ff::Packet::empty();
        let mut audio_player: Option<crate::audio::AudioPlayer> = None;
        let mut audio_resampler = PackedF32AudioResampler::new();
        let mut last_audio_open_fail: Option<Instant> = None;
        let mut audio_pts_tracker = PtsTracker::new(a_tb.numerator(), a_tb.denominator());

        while should_continue() {
            if !crate::audio::is_audio_enabled() {
                break;
            }
            interrupt
                .deadline_ms
                .store(now_ms().saturating_add(3000), Ordering::Relaxed);
            let read_res = packet.read(&mut ictx);
            interrupt.deadline_ms.store(0, Ordering::Relaxed);
            if read_res.is_err() {
                break;
            }
            if !should_continue() {
                unref_packet(&mut packet);
                break 'outer;
            }
            if packet.stream() != audio_index {
                unref_packet(&mut packet);
                continue;
            }

            if audio_player
                .as_ref()
                .is_some_and(|p| p.generation() != crate::audio::device_generation())
            {
                audio_player = None;
                audio_resampler.reset();
                last_audio_open_fail = None;
            }
            if audio_player.is_none() {
                let retry_ok = last_audio_open_fail
                    .is_none_or(|at| at.elapsed() >= Duration::from_secs(2));
                if retry_ok {
                    match crate::audio::AudioPlayer::open() {
                        Ok(player) => {
                            audio_player = Some(player);
                            last_audio_open_fail = None;
                        }
                        Err(err) => {
                            eprintln!("sender: companion audio output open failed: {err}");
                            last_audio_open_fail = Some(Instant::now());
                        }
                    }
                }
            }

            if let Some(player) = audio_player.as_mut()
                && adec.send_packet(&packet).is_ok()
            {
                let mut decoded_audio = ff::util::frame::Audio::empty();
                while adec.receive_frame(&mut decoded_audio).is_ok() {
                    backoff.reset();
                    let a_secs = audio_pts_tracker
                        .observe_packet(
                            decoded_audio.pts().or_else(|| packet.pts()),
                            packet.dts(),
                        )
                        .and_then(|u| audio_pts_tracker.unwrapped_to_seconds(u));
                    let av_delta_ms = current_av_delta_ms(a_secs);
                    audio_resampler.deliver_to_player(
                        &decoded_audio,
                        player,
                        av_delta_ms,
                        "sender: companion resampler error",
                    );
                }
            }

            unref_packet(&mut packet);
        }

        drop(audio_player);
        if !sleep_interruptible(backoff.next_delay(), should_continue) {
            break 'outer;
        }
    }

    println!("sender: companion RTSP audio worker stopped");
}

// --- MJPEG path ---

fn mjpeg_failure_is_non_retryable(reason: &str) -> bool {
    reason.contains("unexpected MJPEG Content-Type")
        || reason.contains("401 ")
        || reason.contains("403 ")
        || reason.contains("404 ")
        || reason.contains("could not create MJPEG client")
}

fn run_mjpeg(
    session_gen: u64,
    on_frame: PreviewSink,
    url: String,
    companion_audio_url: Option<String>,
    basic_auth: Option<(String, String)>,
) {
    let _guard = SenderRunGuard(session_gen);
    DECODER_MODE.store(DECODER_NONE, Ordering::Release);
    println!("sender: connecting to MJPEG at {}", redact_url_credentials(&url));

    // Spawn standalone RTSP audio receiver alongside MJPEG when configured.
    let _companion_audio = companion_audio_url
        .and_then(|audio_url| CompanionAudioHandle::spawn(session_gen, audio_url));

    // The MJPEG response is a long-lived stream, so there is deliberately no
    // overall request timeout (it would cut the feed periodically). mjpeg.rs
    // bounds every individual wait instead: Stop is noticed within ~500 ms and
    // a feed that goes silent for several seconds ends with a reason, rather
    // than leaving this thread stuck in a read and wedging stop_sender().
    let mut gate = FpsGate::new(0);
    let mut frame_index: u64 = 0;

    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(err) => {
            set_sender_error("MJPEG_FAILED", format!("failed to create MJPEG runtime: {err}"));
            return;
        }
    };
    let auth_ref = basic_auth.as_ref().map(|(u, p)| (u.as_str(), p.as_str()));
    let session_started = Instant::now();
    let mut ever_received_frame = false;
    let mut backoff = ExponentialBackoff::new(Duration::from_millis(200), Duration::from_millis(3000));

    while is_session_active(session_gen) {
        let mut received_this_attempt = false;
        let end = rt.block_on(mjpeg::run_session(
            &url,
            auth_ref,
            || is_session_active(session_gen),
            |jpeg| {
                // The phone keeps sending every frame it produces, so the byte
                // counter stays on real traffic while the frame counter reports
                // what was actually forwarded.
                CLIENT_BYTES_RECEIVED.fetch_add(jpeg.len() as u64, Ordering::Relaxed);
                received_this_attempt = true;
                ever_received_frame = true;
                if !gate.allow() {
                    return;
                }
                CLIENT_FRAMES.fetch_add(1, Ordering::Relaxed);
                if frame_index == 0 && is_session_active(session_gen) {
                    SENDER_STATE.store(STATE_STREAMING, Ordering::Release);
                    set_sender_end_reason("streaming");
                }
                if frame_index.is_multiple_of(30) || STREAM_WIDTH.load(Ordering::Relaxed) == 0 {
                    let mut dec = JpegDecoder::new(&jpeg);
                    if dec.decode_headers().is_ok()
                        && let Some((w, h)) = dec.dimensions()
                        && let (Ok(w32), Ok(h32)) = (u32::try_from(w), u32::try_from(h))
                    {
                        STREAM_WIDTH.store(w32, Ordering::Relaxed);
                        STREAM_HEIGHT.store(h32, Ordering::Relaxed);
                    }
                }
                frame_index = frame_index.wrapping_add(1);

                if PREVIEW_ENABLED.load(Ordering::Relaxed) {
                    let opts = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
                    let mut dec = JpegDecoder::new_with_options(&jpeg, opts);
                    if let Ok(rgba) = dec.decode()
                        && let Some((w, h)) = dec.dimensions()
                        && let (Ok(w32), Ok(h32), Some(stride_bytes)) = (
                            u32::try_from(w),
                            u32::try_from(h),
                            w.checked_mul(4).and_then(|s| u32::try_from(s).ok()),
                        )
                    {
                        let expected_len = (stride_bytes as usize).checked_mul(h);
                        if expected_len.is_some_and(|need| rgba.len() >= need) {
                            STREAM_WIDTH.store(w32, Ordering::Relaxed);
                            STREAM_HEIGHT.store(h32, Ordering::Relaxed);
                            preview_shm::publish_rgba(w32, h32, &rgba, stride_bytes);
                        }
                    }
                    if preview_shm::has_mjpeg_subscribers() {
                        send_preview_frame(&on_frame, &jpeg);
                    }
                }
                if is_cam_running() && is_cam_active() && cam_client_connected() {
                    push_frame(IncomingFrame::Jpeg(jpeg));
                }
            },
        ));

        if received_this_attempt {
            backoff.reset();
        }

        match end {
            MjpegEnd::Stopped => {
                set_sender_end_reason("stop requested by client");
                return;
            }
            MjpegEnd::Ended => {
                if !ever_received_frame {
                    println!("sender: MJPEG stream ended before first frame");
                    set_sender_end_reason("MJPEG response ended");
                    return;
                }
                println!("sender: MJPEG stream ended; reconnecting with backoff");
                set_sender_end_reason("MJPEG stream ended; reconnecting");
            }
            MjpegEnd::Failed(reason) => {
                if mjpeg_failure_is_non_retryable(&reason)
                    || (!ever_received_frame && session_started.elapsed() >= Duration::from_secs(5))
                {
                    println!("sender: MJPEG stream failed: {reason}");
                    set_sender_error("MJPEG_FAILED", reason);
                    return;
                }
                println!("sender: MJPEG transient failure ({reason}); retrying");
                set_sender_end_reason(format!("MJPEG reconnecting: {reason}"));
            }
        }

        let delay = backoff.next_delay();
        if !sleep_interruptible(delay, || is_session_active(session_gen)) {
            set_sender_end_reason("stop requested by client");
            return;
        }
    }
}

// --- RTSP path ---

unsafe extern "C" fn get_hw_format(
    _ctx: *mut ffi::AVCodecContext,
    pix_fmts: *const ffi::AVPixelFormat,
) -> ffi::AVPixelFormat {
    if pix_fmts.is_null() {
        return ffi::AVPixelFormat::AV_PIX_FMT_NONE;
    }
    let desired = HW_PIX_FMT.load(Ordering::Acquire);
    let mut p = pix_fmts;
    unsafe {
        while *p != ffi::AVPixelFormat::AV_PIX_FMT_NONE {
            if *p as i32 == desired {
                return *p;
            }
            p = p.add(1);
        }
    }
    ffi::AVPixelFormat::AV_PIX_FMT_NONE
}

fn hwaccel_name(hwaccel_type: ffi::AVHWDeviceType) -> &'static str {
    match hwaccel_type {
        ffi::AVHWDeviceType::AV_HWDEVICE_TYPE_CUDA => "NVIDIA NVDEC/CUDA",
        ffi::AVHWDeviceType::AV_HWDEVICE_TYPE_D3D11VA => "D3D11VA",
        _ => "hardware",
    }
}

unsafe fn try_attach_hw(
    decoder: &mut ff::decoder::Video,
    decoder_codec: &ff::Codec,
    hwaccel_type: ffi::AVHWDeviceType,
) -> Result<(), String> {
    let mut i = 0;
    let mut matched_fmt: Option<ffi::AVPixelFormat> = None;
    loop {
        let config = unsafe { ffi::avcodec_get_hw_config(decoder_codec.as_ptr(), i) };
        if config.is_null() {
            break;
        }
        let cfg = unsafe { *config };
        if (cfg.methods & ffi::AV_CODEC_HW_CONFIG_METHOD_HW_DEVICE_CTX as i32) != 0
            && cfg.device_type == hwaccel_type
        {
            matched_fmt = Some(cfg.pix_fmt);
            break;
        }
        i += 1;
    }

    let Some(fmt) = matched_fmt else {
        return Err(format!(
            "{} is not available for this decoder",
            hwaccel_name(hwaccel_type)
        ));
    };

    let mut hw_device_ctx: *mut ffi::AVBufferRef = ptr::null_mut();
    let ret = unsafe {
        ffi::av_hwdevice_ctx_create(
            &mut hw_device_ctx,
            hwaccel_type,
            ptr::null(),
            ptr::null_mut(),
            0,
        )
    };
    if ret < 0 {
        return Err(format!(
            "{} device initialization failed (FFmpeg error {ret})",
            hwaccel_name(hwaccel_type)
        ));
    }

    let hw_device_ref = unsafe { ffi::av_buffer_ref(hw_device_ctx) };
    unsafe { ffi::av_buffer_unref(&mut hw_device_ctx) };
    if hw_device_ref.is_null() {
        return Err(format!(
            "{} device reference creation failed",
            hwaccel_name(hwaccel_type)
        ));
    }

    HW_PIX_FMT.store(fmt as i32, Ordering::Release);
    unsafe {
        let ctx_ptr = decoder.as_mut_ptr();
        (*ctx_ptr).hw_device_ctx = hw_device_ref;
        (*ctx_ptr).get_format = Some(get_hw_format);
    }
    Ok(())
}

struct RtspInterrupt {
    session_gen: u64,
    deadline_ms: AtomicU64,
}

unsafe extern "C" fn rtsp_interrupt_cb(opaque: *mut c_void) -> c_int {
    if !SENDER_RUNNING.load(Ordering::Relaxed) {
        return 1;
    }
    if !opaque.is_null() {
        let state = unsafe { &*(opaque as *const RtspInterrupt) };
        if SENDER_SESSION_GEN.load(Ordering::Relaxed) != state.session_gen {
            return 1;
        }
        let deadline = state.deadline_ms.load(Ordering::Relaxed);
        if deadline != 0 && now_ms() >= deadline {
            return 1;
        }
        return 0;
    }
    let deadline = RTSP_IO_DEADLINE_MS.load(Ordering::Relaxed);
    if deadline != 0 && now_ms() >= deadline {
        return 1;
    }
    0
}

fn open_rtsp_input_interruptible(
    url: &str,
    mut opts: ff::Dictionary,
    interrupt: &RtspInterrupt,
) -> Result<ff::format::context::Input, ff::Error> {
    let c_url = CString::new(url).map_err(|_| ff::Error::InvalidData)?;
    let rtsp_fmt = find_rtsp_input_format()?;
    apply_rtsp_security_opts(&mut opts);
    unsafe {
        let mut ps = ffi::avformat_alloc_context();
        if ps.is_null() {
            return Err(ff::Error::Bug);
        }
        (*ps).interrupt_callback = ffi::AVIOInterruptCB {
            callback: Some(rtsp_interrupt_cb),
            opaque: (interrupt as *const RtspInterrupt) as *mut c_void,
        };

        let mut opts_ptr = opts.disown();
        let open_ret = ffi::avformat_open_input(
            &mut ps,
            c_url.as_ptr(),
            rtsp_fmt,
            &mut opts_ptr,
        );
        // Reclaim any unconsumed options so they are freed cleanly.
        let _ = ff::Dictionary::own(opts_ptr);
        if open_ret < 0 {
            if !ps.is_null() {
                ffi::avformat_free_context(ps);
            }
            return Err(ff::Error::from(open_ret));
        }

        let info_ret = ffi::avformat_find_stream_info(ps, ptr::null_mut());
        if info_ret < 0 {
            ffi::avformat_close_input(&mut ps);
            return Err(ff::Error::from(info_ret));
        }

        Ok(ff::format::context::Input::wrap(ps))
    }
}

/// Selects decoder threading policy:
/// - Hardware decode: single-threaded (GPU performs decoding).
/// - Low-latency software decode: `Type::Slice` only (strictly forbids `FF_THREAD_FRAME`
///   to guarantee zero multi-frame reorder/queue latency for rhythm-game use).
/// - Standard software decode: `Type::Frame` with 4 threads for maximum CPU throughput.
fn select_decoder_threading(
    use_hw: bool,
    low_latency: bool,
) -> Option<(usize, ff::codec::threading::Type)> {
    if use_hw {
        None
    } else if low_latency {
        Some((4, ff::codec::threading::Type::Slice))
    } else {
        Some((4, ff::codec::threading::Type::Frame))
    }
}

fn open_video_decoder(
    params: &ff::codec::parameters::Parameters,
    use_hw: bool,
    low_latency: bool,
) -> Result<ff::decoder::Video, ff::Error> {
    let mut context = ff::codec::context::Context::from_parameters(params.clone())?;
    if let Some((count, kind)) = select_decoder_threading(use_hw, low_latency) {
        let mut threading = ff::codec::threading::Config::count(count);
        threading.kind = kind;
        context.set_threading(threading);
    } else {
        // Explicit 1-thread direct output when HW decode or single-frame mode is active.
        unsafe {
            let ctx = context.as_mut_ptr();
            (*ctx).thread_count = 1;
        }
    }
    if low_latency {
        // Set LOW_DELAY + FAST before avcodec_open2 so decoders disable frame reordering.
        unsafe {
            let ctx = context.as_mut_ptr();
            (*ctx).flags |= ffi::AV_CODEC_FLAG_LOW_DELAY as i32;
            (*ctx).flags2 |= ffi::AV_CODEC_FLAG2_FAST;
        }
    }
    context.decoder().video()
}

type OpenedAudioTrack = (usize, ff::decoder::Audio, ff::Rational);
type OpenedRtspStream = (
    ff::format::context::Input,
    usize,
    ff::decoder::Video,
    Option<ffi::AVHWDeviceType>,
    ff::Rational,
    Option<OpenedAudioTrack>,
);

fn open_rtsp_stream(
    url: &str,
    use_hw: &mut bool,
    lat: RtspLatencyOptions,
    interrupt: &RtspInterrupt,
) -> Result<OpenedRtspStream, ff::Error> {
    let mut opts = ff::Dictionary::new();

    opts.set("rtsp_transport", lat.transport);
    *lock_unpoisoned(&LAT_ACTIVE_TRANSPORT) = lat.transport.to_string();

    // Bound the handshake and every later read, in microseconds, and back it
    // with AVIOInterruptCB so stop_sender() or a half-open WiFi restart never
    // leaves avformat_open_input / av_read_frame wedged.
    opts.set("stimeout", "3000000");
    opts.set("timeout", "3000000");
    opts.set("rw_timeout", "3000000");
    opts.set("fflags", "nobuffer");
    opts.set("flags", "low_delay");
    if lat.ffmpeg_low_latency {
        // Give HEVC/H.265 enough initial probe budget to catch VPS/SPS/PPS on
        // MediaMTX loopback attach; FFmpeg returns as soon as stream info is
        // found, and runtime latency stays zero-buffered via nobuffer + max_delay=0.
        opts.set("analyzeduration", "300000");
        opts.set("probesize", "65536");
        opts.set("max_delay", "0");
        opts.set("reorder_queue_size", "0");
        opts.set("tcp_nodelay", "1");
    }

    let open_started = Instant::now();
    let deadline = now_ms().saturating_add(5000);
    interrupt.deadline_ms.store(deadline, Ordering::Relaxed);
    RTSP_IO_DEADLINE_MS.store(deadline, Ordering::Relaxed);
    let ictx = open_rtsp_input_interruptible(url, opts, interrupt);
    interrupt.deadline_ms.store(0, Ordering::Relaxed);
    RTSP_IO_DEADLINE_MS.store(0, Ordering::Relaxed);
    let ictx = ictx?;
    LAT_RTSP_OPEN_MS_BITS.store(
        (open_started.elapsed().as_secs_f32() * 1000.0).to_bits(),
        Ordering::Relaxed,
    );

    let video_stream = ictx
        .streams()
        .best(ff::media::Type::Video)
        .ok_or(ff::Error::StreamNotFound)?;
    let video_stream_index = video_stream.index();
    let time_base = video_stream.time_base();
    let codec_params = video_stream.parameters();

    // Audio is optional: an older phone build sends video only, and the
    // stream must still work in that case.
    let audio_track = ictx.streams().best(ff::media::Type::Audio).and_then(|stream| {
        let index = stream.index();
        let tb = stream.time_base();
        match ff::codec::context::Context::from_parameters(stream.parameters())
            .and_then(|ctx| ctx.decoder().audio())
        {
            Ok(decoder) => Some((index, decoder, tb)),
            Err(error) => {
                println!("sender: audio track present but undecodable ({error}); video only");
                None
            }
        }
    });

    let decoder_codec =
        ff::decoder::find(codec_params.id()).ok_or(ff::Error::DecoderNotFound)?;

    let mut decoder = open_video_decoder(&codec_params, *use_hw, lat.decoder_low_latency)?;

    let mut active_hwaccel = None;
    if *use_hw {
        // Prefer NVIDIA's dedicated decoder where FFmpeg was built with nvcodec.
        // Keep D3D11VA as a fallback for other GPUs and builds without NVDEC.
        for hwaccel_type in [
            ffi::AVHWDeviceType::AV_HWDEVICE_TYPE_CUDA,
            ffi::AVHWDeviceType::AV_HWDEVICE_TYPE_D3D11VA,
        ] {
            match unsafe { try_attach_hw(&mut decoder, &decoder_codec, hwaccel_type) } {
                Ok(()) => {
                    active_hwaccel = Some(hwaccel_type);
                    break;
                }
                Err(reason) => println!("sender: {reason}"),
            }
        }
        if active_hwaccel.is_none() {
            println!("sender: no supported hardware decoder found; using software this run");
            *use_hw = false;
            // Reopen for software path (Slice threading in low-latency, Frame in normal mode).
            decoder = open_video_decoder(&codec_params, false, lat.decoder_low_latency)?;
        }
    }
    if lat.decoder_low_latency {
        // Only meaningful on the software path: with frame threading the
        // decoder queues a frame per thread, and this asks it not to add a
        // reorder buffer on top of that.
        unsafe {
            let ctx = decoder.as_mut_ptr();
            (*ctx).flags |= ffi::AV_CODEC_FLAG_LOW_DELAY as i32;
            (*ctx).flags2 |= ffi::AV_CODEC_FLAG2_FAST;
        }
    }

    Ok((
        ictx,
        video_stream_index,
        decoder,
        active_hwaccel,
        time_base,
        audio_track,
    ))
}

struct SwsSlot {
    ctx: ff::software::scaling::Context,
    src_fmt: ff::format::Pixel,
    src_w: u32,
    src_h: u32,
    dst_fmt: ff::format::Pixel,
    dst_w: u32,
    dst_h: u32,
}

impl SwsSlot {
    fn ensure(
        slot: &mut Option<SwsSlot>,
        src_fmt: ff::format::Pixel,
        src_w: u32,
        src_h: u32,
        dst_fmt: ff::format::Pixel,
        dst_w: u32,
        dst_h: u32,
    ) -> Result<&mut ff::software::scaling::Context, ff::Error> {
        let needs_rebuild = match slot {
            Some(s) => {
                s.src_fmt != src_fmt
                    || s.src_w != src_w
                    || s.src_h != src_h
                    || s.dst_fmt != dst_fmt
                    || s.dst_w != dst_w
                    || s.dst_h != dst_h
            }
            None => true,
        };
        if needs_rebuild {
            let ctx = ff::software::scaling::Context::get(
                src_fmt,
                src_w,
                src_h,
                dst_fmt,
                dst_w,
                dst_h,
                ff::software::scaling::Flags::FAST_BILINEAR,
            )?;
            *slot = Some(SwsSlot {
                ctx,
                src_fmt,
                src_w,
                src_h,
                dst_fmt,
                dst_w,
                dst_h,
            });
        }
        slot.as_mut().map(|s| &mut s.ctx).ok_or(ff::Error::Bug)
    }
}

/// Size the preview is scaled to before it is encoded for the WebView.
///
/// The canvas never shows more than ~1280x720 worth of pixels, so encoding more
/// than that is pure waste - and JPEG encoding is the single most expensive step
/// on this path. Both sides are rounded down to an even number because sws_scale
/// writes tightly packed BGR24 rows and the image buffer is indexed as w * h * 3.
fn preview_dimensions(width: u32, height: u32) -> (u32, u32) {
    const MAX_W: u32 = 1280;
    const MAX_H: u32 = 720;
    if width == 0 || height == 0 {
        return (0, 0);
    }
    if width <= MAX_W && height <= MAX_H {
        return (width, height);
    }
    let scale = (MAX_W as f32 / width as f32).min(MAX_H as f32 / height as f32);
    let w = ((width as f32 * scale) as u32).max(2) & !1;
    let h = ((height as f32 * scale) as u32).max(2) & !1;
    (w, h)
}

/// Releases the packet's buffer.
///
/// FFmpeg 8.1's `av_read_frame` no longer unrefs the packet it is handed —
/// `read_frame_internal` goes straight to `ff_read_packet`, where older
/// releases began with `av_packet_unref(pkt)`. Reusing one `Packet` for the
/// whole session therefore retains every payload the demuxer ever returned:
/// at 720p60 that is the entire bitrate, ~1.8 MB/s, which grew the desktop
/// client to several gigabytes over an afternoon of streaming. The caller owns
/// the packet, so the caller has to release it.
fn unref_packet(packet: &mut ff::Packet) {
    unsafe { ffi::av_packet_unref(packet.as_mut_ptr()) };
}

fn sanitize_pts(pts: Option<i64>) -> Option<i64> {
    pts.filter(|&p| p != ffi::AV_NOPTS_VALUE)
}

fn pts_to_seconds(pts: Option<i64>, tb: ff::Rational) -> Option<f64> {
    let p = sanitize_pts(pts)?;
    if tb.numerator() <= 0 || tb.denominator() <= 0 {
        return None;
    }
    let secs = (p as f64) * (tb.numerator() as f64) / (tb.denominator() as f64);
    secs.is_finite().then_some(secs)
}

const WRAP_32: i128 = 1_i128 << 32;
const WRAP_33: i128 = 1_i128 << 33;
const MAX_BACKLOG_SECS: f64 = 5.0;
const DISCONTINUITY_WINDOW_SECS: f64 = 10.0;
const REBASE_COHERENT_PACKETS: u32 = 3;

/// Overflow-free PTS/DTS unwrapper and backlog calculator handling:
/// - `AV_NOPTS_VALUE` (`i64::MIN`) and negative PTS/DTS deltas
/// - 32-bit RTP (RFC 3550) and 33-bit MPEG-TS/SRT/RTMP wraparound
/// - Out-of-order packets straddling wraparound boundaries
/// - Single corrupt timestamp spikes (rejected without poisoning)
/// - Genuine mid-stream clock resets (rebased after 3 coherent packets)
#[derive(Clone, Debug)]
pub(crate) struct PtsTracker {
    tb_num: i32,
    tb_den: i32,
    max_jump_ticks: i128,
    wrap_offset: i128,
    active_modulus: Option<i128>,
    last_raw: Option<i64>,
    highest_unwrapped: Option<i128>,
    pending_rebase_last: Option<i64>,
    pending_rebase_count: u32,
}

impl PtsTracker {
    pub(crate) fn new(tb_num: i32, tb_den: i32) -> Self {
        let max_jump_ticks = if tb_num > 0 && tb_den > 0 {
            let ticks = (DISCONTINUITY_WINDOW_SECS * f64::from(tb_den)) / f64::from(tb_num);
            if ticks.is_finite() && ticks >= 1.0 {
                (ticks.min((WRAP_32 as f64) * 0.25)) as i128
            } else {
                900_000
            }
        } else {
            900_000
        };
        Self {
            tb_num,
            tb_den,
            max_jump_ticks: max_jump_ticks.max(1),
            wrap_offset: 0,
            active_modulus: None,
            last_raw: None,
            highest_unwrapped: None,
            pending_rebase_last: None,
            pending_rebase_count: 0,
        }
    }

    pub(crate) fn observe_packet(&mut self, raw_pts: Option<i64>, raw_dts: Option<i64>) -> Option<i128> {
        let raw = sanitize_pts(raw_pts).or_else(|| sanitize_pts(raw_dts))?;

        let Some(prev_raw) = self.last_raw else {
            let u = i128::from(raw);
            self.last_raw = Some(raw);
            self.highest_unwrapped = Some(u);
            self.pending_rebase_last = None;
            self.pending_rebase_count = 0;
            return Some(u);
        };

        let raw_delta = i128::from(raw) - i128::from(prev_raw);

        // 1. Forward 32-bit or 33-bit wraparound detection.
        if prev_raw >= 0 && raw >= 0 && raw_delta < -self.max_jump_ticks {
            let adj32 = raw_delta + WRAP_32;
            let adj33 = raw_delta + WRAP_33;
            let wrap_step = if self.active_modulus != Some(WRAP_33)
                && i128::from(prev_raw) < WRAP_32
                && i128::from(raw) < WRAP_32
                && (0..=self.max_jump_ticks).contains(&adj32)
            {
                Some(WRAP_32)
            } else if i128::from(prev_raw) < WRAP_33
                && i128::from(raw) < WRAP_33
                && (0..=self.max_jump_ticks).contains(&adj33)
            {
                Some(WRAP_33)
            } else {
                None
            };

            if let Some(modulus) = wrap_step {
                self.active_modulus = Some(modulus);
                self.wrap_offset = self.wrap_offset.saturating_add(modulus);
                let u = i128::from(raw).saturating_add(self.wrap_offset);
                self.last_raw = Some(raw);
                self.highest_unwrapped = Some(self.highest_unwrapped.map_or(u, |h| h.max(u)));
                self.pending_rebase_last = None;
                self.pending_rebase_count = 0;
                return Some(u);
            }
        }

        // 2. Late/out-of-order packet arriving immediately after a wraparound boundary.
        if let Some(modulus) = self.active_modulus
            && self.wrap_offset >= modulus
            && raw_delta > self.max_jump_ticks
        {
            let adj_back = raw_delta - modulus;
            if adj_back.abs() <= self.max_jump_ticks {
                let u = i128::from(raw).saturating_add(self.wrap_offset - modulus);
                self.pending_rebase_last = None;
                self.pending_rebase_count = 0;
                return Some(u);
            }
        }

        // 3. Normal progression or mild reordering / packet-loss jitter.
        let candidate = i128::from(raw).saturating_add(self.wrap_offset);
        let ref_high = self.highest_unwrapped.unwrap_or(candidate);
        let delta_from_high = candidate - ref_high;
        if delta_from_high >= -self.max_jump_ticks && delta_from_high <= self.max_jump_ticks {
            self.last_raw = Some(raw);
            self.highest_unwrapped = Some(ref_high.max(candidate));
            self.pending_rebase_last = None;
            self.pending_rebase_count = 0;
            return Some(candidate);
        }

        // 4. Discontinuity: reject isolated corrupt spikes, rebase only on coherent new epoch.
        let coherent_with_pending = self
            .pending_rebase_last
            .is_some_and(|p| (i128::from(raw) - i128::from(p)).abs() <= self.max_jump_ticks);
        if coherent_with_pending {
            self.pending_rebase_count = self.pending_rebase_count.saturating_add(1);
            self.pending_rebase_last = Some(raw);
        } else {
            self.pending_rebase_count = 1;
            self.pending_rebase_last = Some(raw);
        }

        if self.pending_rebase_count >= REBASE_COHERENT_PACKETS {
            let u = i128::from(raw);
            self.wrap_offset = 0;
            self.active_modulus = None;
            self.last_raw = Some(raw);
            self.highest_unwrapped = Some(u);
            self.pending_rebase_last = None;
            self.pending_rebase_count = 0;
            return Some(u);
        }

        None
    }

    pub(crate) fn unwrap_frame_pts(&self, raw_pts: Option<i64>) -> Option<i128> {
        let raw = sanitize_pts(raw_pts)?;
        let base = i128::from(raw).saturating_add(self.wrap_offset);
        let Some(high) = self.highest_unwrapped else {
            return Some(base);
        };
        if let Some(modulus) = self.active_modulus
            && self.wrap_offset >= modulus
        {
            let prev_epoch = i128::from(raw).saturating_add(self.wrap_offset - modulus);
            if (high - prev_epoch).abs() < (high - base).abs() {
                return Some(prev_epoch);
            }
        }
        Some(base)
    }

    pub(crate) fn backlog_us(&self, frame_pts: Option<i64>) -> Option<u64> {
        if self.tb_num <= 0 || self.tb_den <= 0 {
            return None;
        }
        let newest = self.highest_unwrapped?;
        let frame_u = self.unwrap_frame_pts(frame_pts)?;
        let delta = newest - frame_u;
        if delta < 0 {
            return None;
        }
        let seconds = (delta as f64) * f64::from(self.tb_num) / f64::from(self.tb_den);
        if !seconds.is_finite() || !(0.0..=MAX_BACKLOG_SECS).contains(&seconds) {
            return None;
        }
        Some((seconds * 1e6).round() as u64)
    }

    pub(crate) fn unwrapped_to_seconds(&self, unwrapped: i128) -> Option<f64> {
        if self.tb_num <= 0 || self.tb_den <= 0 {
            return None;
        }
        let secs = (unwrapped as f64) * f64::from(self.tb_num) / f64::from(self.tb_den);
        secs.is_finite().then_some(secs)
    }

    pub(crate) fn highest_unwrapped(&self) -> Option<i128> {
        self.highest_unwrapped
    }
}

fn run_rtsp(session_gen: u64, on_frame: PreviewSink, url: String, explicit_companion_audio_url: Option<String>) {
    let _guard = SenderRunGuard(session_gen);
    if let Err(err) = ff::init() {
        set_sender_end_reason(format!("ffmpeg init failed: {err}"));
        return;
    }
    let mut use_hw = match DECODER_PREF.load(Ordering::Relaxed) {
        DECODER_PREF_SOFTWARE => false,
        DECODER_PREF_HARDWARE => true,
        _ => !HW_DECODE_FAILED_THIS_SESSION.load(Ordering::Relaxed),
    };

    let mut gate = FpsGate::new(0);
    let ui_tx = spawn_ui_encoder(on_frame);
    let shm_worker = ShmPreviewWorker::spawn();
    let rtsp_interrupt = RtspInterrupt {
        session_gen,
        deadline_ms: AtomicU64::new(0),
    };
    let session_started = Instant::now();
    let mut ever_received_frame = false;
    let mut open_backoff = ExponentialBackoff::new(Duration::from_millis(100), Duration::from_millis(2000));
    let mut reconnect_backoff = ExponentialBackoff::new(Duration::from_millis(100), Duration::from_millis(2000));

    'reconnect: while is_session_active(session_gen) {
        if !ever_received_frame && session_started.elapsed() >= Duration::from_secs(5) {
            set_sender_error("CONNECT_TIMEOUT", "RTSP 连接超时：5 秒内未收到视频帧");
            break 'reconnect;
        }
        clear_latest_video_pts();
        let mut sws_preview: Option<SwsSlot> = None;
        let mut sws_full: Option<SwsSlot> = None;

        let lat = RtspLatencyOptions::from_globals(&url);
        let (mut ictx, video_stream_index, mut decoder, active_hwaccel, time_base, audio_track) = loop {
            if !is_session_active(session_gen) {
                break 'reconnect;
            }
            if !ever_received_frame && session_started.elapsed() >= Duration::from_secs(5) {
                set_sender_error("CONNECT_TIMEOUT", "RTSP 连接超时：5 秒内未收到视频帧");
                break 'reconnect;
            }
            match open_rtsp_stream(&url, &mut use_hw, lat, &rtsp_interrupt) {
                Ok(stream) => {
                    open_backoff.reset();
                    break stream;
                }
                Err(error) => {
                    println!("sender: RTSP open failed; retrying: {error}");
                    set_sender_end_reason(format!("RTSP connect pending: {error}"));
                    if !ever_received_frame && session_started.elapsed() >= Duration::from_secs(5) {
                        set_sender_error(
                            "CONNECT_TIMEOUT",
                            format!("RTSP 连接超时：无法打开视频流 ({error})"),
                        );
                        break 'reconnect;
                    }
                    let delay = open_backoff.next_delay();
                    let wait = if !ever_received_frame {
                        let remaining = Duration::from_secs(5).saturating_sub(session_started.elapsed());
                        delay.min(remaining)
                    } else {
                        delay
                    };
                    if !sleep_interruptible(wait, || is_session_active(session_gen)) {
                        break 'reconnect;
                    }
                }
            }
        };
        let use_companion_audio = explicit_companion_audio_url.is_some() || audio_track.is_none();
        let _companion_audio = if use_companion_audio {
            explicit_companion_audio_url
                .clone()
                .or_else(|| derive_rtsp_companion_url(&url))
                .and_then(|audio_url| CompanionAudioHandle::spawn(session_gen, audio_url))
        } else {
            None
        };
        let (audio_stream_index, mut audio_decoder, audio_time_base) = if use_companion_audio {
            (None, None, None)
        } else {
            match audio_track {
                Some((index, decoder, tb)) => (Some(index), Some(decoder), Some(tb)),
                None => (None, None, None),
            }
        };
        DECODER_MODE.store(
            if use_hw { DECODER_HARDWARE } else { DECODER_SOFTWARE },
            Ordering::Release,
        );

        println!(
            "sender: RTSP decode running ({})",
            active_hwaccel.map(hwaccel_name).unwrap_or("software")
        );

        let mut packet = ff::Packet::empty();
        // Consecutive undecodable packets in software mode. A single bad packet
        // is not worth a reconnect, but an endless run of them means the stream
        // itself is broken.
        let mut bad_packets = 0u32;
        // Kept alive across frames: `sws.run` reallocates the destination only
        // when its size or format changes, so a fresh `Video::empty()` per
        // frame costs a 2.7 MB allocation on each path, every frame.
        let mut bgr_frame = ff::util::frame::Video::empty();
        let mut rgb_frame = ff::util::frame::Video::empty();
        let mut hw_checked = false;
        let mut hw_ns = 0u64;
        let mut hw_frames = 0u32;
        // Unwrapped monotonic timestamp tracker (handles 32/33-bit wraparound,
        // negative deltas, AV_NOPTS_VALUE, spikes, and mid-stream resets).
        let mut video_pts_tracker = PtsTracker::new(time_base.numerator(), time_base.denominator());
        let mut audio_pts_tracker = audio_time_base
            .map(|tb| PtsTracker::new(tb.numerator(), tb.denominator()));

        // Telemetry timers, reset per connection so a reconnect does not show
        // the previous session's numbers.
        let connect_started = Instant::now();
        let mut first_frame_seen = false;
        let mut last_frame_at: Option<Instant> = None;
        let mut last_interval_ms: Option<f32> = None;

        // --- audio playback state -------------------------------------------
        // Rebuilt when the user picks another output device: `generation` is
        // bumped by audio.rs whenever that happens.
        let mut audio_player: Option<crate::audio::AudioPlayer> = None;
        let mut audio_resampler = PackedF32AudioResampler::new();
        let mut last_audio_open_fail: Option<Instant> = None;
        // Newest decoded video timestamp plus when it arrived, so an audio
        // packet can be compared against "where video is right now".
        let mut latest_video_pts: Option<(f64, Instant)> = None;
        while is_session_active(session_gen) {
            if !ever_received_frame && session_started.elapsed() >= Duration::from_secs(5) {
                set_sender_error("CONNECT_TIMEOUT", "RTSP 连接超时：未收到视频帧");
                break 'reconnect;
            }
            let read_deadline = now_ms().saturating_add(3000);
            rtsp_interrupt
                .deadline_ms
                .store(read_deadline, Ordering::Relaxed);
            RTSP_IO_DEADLINE_MS.store(read_deadline, Ordering::Relaxed);
            let read_res = packet.read(&mut ictx);
            rtsp_interrupt.deadline_ms.store(0, Ordering::Relaxed);
            RTSP_IO_DEADLINE_MS.store(0, Ordering::Relaxed);
            if read_res.is_err() {
                if !ever_received_frame && session_started.elapsed() >= Duration::from_secs(5) {
                    set_sender_error("CONNECT_TIMEOUT", "RTSP 连接超时：读取视频帧中断");
                    break 'reconnect;
                }
                break;
            }
            if !is_session_active(session_gen) {
                unref_packet(&mut packet);
                break 'reconnect;
            }
            if Some(packet.stream()) == audio_stream_index {
                // Audio is optional and never fatal: if the output device will
                // not open, the video simply runs silently.
                if crate::audio::is_audio_enabled() {
                    if audio_player
                        .as_ref()
                        .is_some_and(|p| p.generation() != crate::audio::device_generation())
                    {
                        // The user picked another output device mid-stream.
                        audio_player = None;
                        audio_resampler.reset();
                        last_audio_open_fail = None;
                    }
                    if audio_player.is_none() {
                        let retry_ok = last_audio_open_fail
                            .is_none_or(|at| at.elapsed() >= Duration::from_secs(2));
                        if retry_ok {
                            match crate::audio::AudioPlayer::open() {
                                Ok(player) => {
                                    audio_player = Some(player);
                                    last_audio_open_fail = None;
                                }
                                Err(err) => {
                                    eprintln!("sender: audio output open failed: {err}");
                                    last_audio_open_fail = Some(Instant::now());
                                }
                            }
                        }
                    }
                    if let (Some(adec), Some(player), Some(a_tb)) = (
                        audio_decoder.as_mut(),
                        audio_player.as_mut(),
                        audio_time_base,
                    ) && adec.send_packet(&packet).is_ok()
                    {
                        let mut decoded_audio = ff::util::frame::Audio::empty();
                        while adec.receive_frame(&mut decoded_audio).is_ok() {
                            // Where video is at this instant: the last
                            // video frame's timestamp plus however long
                            // ago it was decoded.
                            let audio_sec = if let Some(tracker) = audio_pts_tracker.as_mut() {
                                tracker
                                    .observe_packet(
                                        decoded_audio.pts().or_else(|| packet.pts()),
                                        packet.dts(),
                                    )
                                    .and_then(|u| tracker.unwrapped_to_seconds(u))
                            } else {
                                pts_to_seconds(
                                    decoded_audio.pts().or_else(|| packet.pts()),
                                    a_tb,
                                )
                            };
                            let av_delta_ms = compute_av_delta_ms(audio_sec, latest_video_pts);
                            audio_resampler.deliver_to_player(
                                &decoded_audio,
                                player,
                                av_delta_ms,
                                "sender: failed to build resampler",
                            );
                        }
                    }
                } else if audio_player.is_some() {
                    // Release WASAPI stream and reset resampler immediately when audio
                    // is toggled off mid-stream so stale buffered samples cannot linger.
                    audio_player = None;
                    audio_resampler.reset();
                    last_audio_open_fail = None;
                }
                unref_packet(&mut packet);
                continue;
            }
            if packet.stream() != video_stream_index {
                unref_packet(&mut packet);
                continue;
            }
            CLIENT_BYTES_RECEIVED.fetch_add(packet.size() as u64, Ordering::Relaxed);
            let _ = video_pts_tracker.observe_packet(packet.pts(), packet.dts());

            let send_result = decoder.send_packet(&packet);
            // The decoder keeps its own reference, so ours can go right away.
            // This is the line that keeps the heap flat.
            unref_packet(&mut packet);
            if let Err(error) = send_result {
                // Frame threading makes EAGAIN possible: it means the decoder
                // is still holding frames, not that the packet is corrupt.
                if matches!(error, ff::Error::Other { errno } if errno == ff::util::error::EAGAIN) {
                    continue;
                }
                if use_hw {
                    // A hardware decoder that starts rejecting packets will not
                    // recover, so retrying it only produces a reconnect storm:
                    // the reconnect keeps `use_hw` set and fails the same way.
                    // Drop to software for the rest of the session.
                    println!(
                        "sender: {} rejected a video packet ({error}); falling back to software",
                        active_hwaccel.map(hwaccel_name).unwrap_or("hardware")
                    );
                    HW_DECODE_FAILED_THIS_SESSION.store(true, Ordering::Relaxed);
                    use_hw = false;
                    DECODER_MODE.store(DECODER_SOFTWARE, Ordering::Release);
                    continue 'reconnect;
                }
                bad_packets += 1;
                if bad_packets >= MAX_BAD_PACKETS {
                    println!("sender: {bad_packets} undecodable packets in a row; reconnecting");
                    continue 'reconnect;
                }
                println!("sender: dropping undecodable packet ({error})");
                continue;
            }
            bad_packets = 0;

            let mut decoded_frame = ff::util::frame::Video::empty();
            loop {
                // Split the loop's cost in two, because "the preview is slow"
                // and "the decoder is slow" need opposite fixes and the frame
                // rate alone cannot tell them apart.
                let decode_started = Instant::now();
                let received = decoder.receive_frame(&mut decoded_frame);
                let decode_ns = decode_started.elapsed().as_nanos() as u64;
                if received.is_err() {
                    break;
                }
                let frame_started = Instant::now();
                // The decoder must still consume every packet, but the colour
                // conversion, virtual camera push and preview encode below are
                // skipped for frames above the configured cap.
                if !gate.allow() {
                    continue;
                }
                CLIENT_FRAMES.fetch_add(1, Ordering::Relaxed);
                let mut sw_frame = ff::util::frame::Video::empty();
                let source_frame: &ff::util::frame::Video = if use_hw {
                    let transfer_result = unsafe {
                        ffi::av_hwframe_transfer_data(
                            sw_frame.as_mut_ptr(),
                            decoded_frame.as_ptr(),
                            0,
                        )
                    };
                    if transfer_result < 0 {
                        println!(
                            "sender: {} frame transfer failed (FFmpeg error {transfer_result}) — falling back to software",
                            active_hwaccel.map(hwaccel_name).unwrap_or("hardware"),
                        );
                        HW_DECODE_FAILED_THIS_SESSION.store(true, Ordering::Relaxed);
                        use_hw = false;
                        DECODER_MODE.store(DECODER_SOFTWARE, Ordering::Release);
                        continue 'reconnect;
                    }
                    &sw_frame
                } else {
                    &decoded_frame
                };

                let (width, height) = (source_frame.width(), source_frame.height());
                if width == 0 || height == 0 {
                    continue;
                }
                STREAM_WIDTH.store(width, Ordering::Relaxed);
                STREAM_HEIGHT.store(height, Ordering::Relaxed);
                let need_cam = is_cam_running() && is_cam_active() && cam_client_connected();

                if need_cam {
                    if source_frame.format() == ff::format::Pixel::NV12 {
                        // Zero-copy NV12 plane handoff into recycled virtual-camera pool
                        // (strips FFmpeg `linesize > width` padding and aligns odd sizes).
                        let _ = push_video_frame_nv12_to_vcam(source_frame);
                    } else {
                        let dst_w = (width / 4) * 4;
                        let dst_h = (height / 4) * 4;
                        if dst_w >= 16 && dst_h >= 16 {
                            match SwsSlot::ensure(
                                &mut sws_full,
                                source_frame.format(),
                                width,
                                height,
                                ff::format::Pixel::NV12,
                                dst_w,
                                dst_h,
                            ) {
                                Ok(sws) => {
                                    if sws.run(source_frame, &mut bgr_frame).is_ok() {
                                        let _ = push_video_frame_nv12_to_vcam(&bgr_frame);
                                    } else {
                                        sws_full = None;
                                    }
                                }
                                Err(err) => {
                                    println!("sender: failed to build nv12 sws context: {err}")
                                }
                            }
                        }
                    }
                }

                if PREVIEW_ENABLED.load(Ordering::Relaxed) {
                    // Non-blocking zero-copy refcount handoff to async SHM preview worker.
                    if let Some(worker) = shm_worker.as_ref() {
                        worker.submit(source_frame);
                    }

                    // Fallback HTTP MJPEG path: zero CPU cost when no HTTP subscriber is attached.
                    if preview_shm::has_mjpeg_subscribers()
                        && preview_can_accept()
                        && let Some(tx) = ui_tx.as_ref()
                    {
                        let (preview_w, preview_h) = preview_dimensions(width, height);
                        if preview_w > 0 && preview_h > 0 {
                            match SwsSlot::ensure(
                                &mut sws_preview,
                                source_frame.format(),
                                width,
                                height,
                                ff::format::Pixel::RGB24,
                                preview_w,
                                preview_h,
                            ) {
                                Ok(sws) => {
                                    if sws.run(source_frame, &mut rgb_frame).is_ok() {
                                        if let Ok(stride) = u32::try_from(rgb_frame.stride(0)) {
                                            let _ = tx.try_send(UiFrame {
                                                rgb_data: rgb_frame.data(0).to_vec(),
                                                width: preview_w,
                                                height: preview_h,
                                                stride,
                                            });
                                        }
                                    } else {
                                        sws_preview = None;
                                    }
                                }
                                Err(err) => {
                                    println!("sender: failed to build preview sws context: {err}")
                                }
                            }
                        }
                    }
                }

                let process_ns = frame_started.elapsed().as_nanos() as u64;
                DECODE_NS.fetch_add(decode_ns, Ordering::Relaxed);
                PROCESS_NS.fetch_add(process_ns, Ordering::Relaxed);
                TIMED_FRAMES.fetch_add(1, Ordering::Relaxed);

                // Latency = how stale the frame already was when the decoder
                // produced it + what this machine adds before it can be shown.
                if let Some(backlog_us) = video_pts_tracker.backlog_us(decoded_frame.pts()) {
                    let local_us = decode_ns.saturating_add(process_ns) / 1000;
                    LATENCY_US.fetch_add(backlog_us.saturating_add(local_us), Ordering::Relaxed);
                    LATENCY_FRAMES.fetch_add(1, Ordering::Relaxed);
                    ema_store(&LAT_BUFFER_MS_BITS, backlog_us as f32 / 1000.0);
                }

                // --- telemetry for the latency overlay ----------------------
                let video_secs = video_pts_tracker
                    .unwrap_frame_pts(decoded_frame.pts())
                    .and_then(|u| video_pts_tracker.unwrapped_to_seconds(u))
                    .or_else(|| pts_to_seconds(decoded_frame.pts(), time_base));
                if let Some(secs) = video_secs {
                    latest_video_pts = Some((secs, Instant::now()));
                    update_latest_video_pts(secs);
                }
                if !first_frame_seen {
                    first_frame_seen = true;
                    ever_received_frame = true;
                    reconnect_backoff.reset();
                    if is_session_active(session_gen) {
                        SENDER_STATE.store(STATE_STREAMING, Ordering::Release);
                        set_sender_end_reason("streaming");
                    }
                    LAT_FIRST_FRAME_MS_BITS.store(
                        (connect_started.elapsed().as_secs_f32() * 1000.0).to_bits(),
                        Ordering::Relaxed,
                    );
                }
                ema_store(&LAT_DECODE_MS_BITS, decode_ns as f32 / 1e6);
                ema_store(&LAT_CONVERT_MS_BITS, process_ns as f32 / 1e6);
                let now_at = Instant::now();
                if let Some(previous) = last_frame_at {
                    let interval_ms = now_at.duration_since(previous).as_secs_f32() * 1000.0;
                    ema_store(&LAT_INTER_FRAME_MS_BITS, interval_ms);
                    if let Some(previous_interval) = last_interval_ms {
                        // Jitter as the change between consecutive intervals:
                        // a steady 60 fps stream reads near zero even if the
                        // absolute interval is 16.7 ms.
                        ema_store(
                            &LAT_JITTER_MS_BITS,
                            (interval_ms - previous_interval).abs(),
                        );
                    }
                    last_interval_ms = Some(interval_ms);
                }
                last_frame_at = Some(now_at);

                // Hardware decode is not automatically the faster path. The
                // frame has to come back to system memory before swscale can
                // read it, and that readback is charged to `process_ns`, not to
                // the decoder — so only the sum of the two says whether the GPU
                // is winning. At 720p the answer is often no: the readback can
                // cost more than a software decode of the same frame, and the
                // ceiling then shows up as "41 fps while the phone sends 61".
                //
                // Check once, early, and only for sizes where software decode
                // is known to be viable. Above that the GPU is worth keeping
                // even when a frame is expensive.
                if use_hw
                    && !hw_checked
                    && u64::from(width).saturating_mul(u64::from(height)) <= 1920 * 1088
                    && DECODER_PREF.load(Ordering::Relaxed) == DECODER_PREF_AUTO
                {
                    hw_ns = hw_ns.saturating_add(decode_ns.saturating_add(process_ns));
                    hw_frames = hw_frames.saturating_add(1);
                    if hw_frames >= HW_PROBE_FRAMES {
                        hw_checked = true;
                        let avg_ms = hw_ns as f32 / hw_frames as f32 / 1e6;
                        if avg_ms > HW_MAX_FRAME_MS {
                            println!(
                                "sender: hardware decode costs {avg_ms:.1} ms/frame; \
                                 switching to software for this session"
                            );
                            HW_DECODE_FAILED_THIS_SESSION.store(true, Ordering::Relaxed);
                            use_hw = false;
                            DECODER_MODE.store(DECODER_SOFTWARE, Ordering::Release);
                            continue 'reconnect;
                        }
                        println!("sender: hardware decode costs {avg_ms:.1} ms/frame; keeping it");
                    }
                }
            }
        }
        if is_session_active(session_gen) {
            set_sender_end_reason("RTSP stream ended; reconnecting");
            if !sleep_interruptible(reconnect_backoff.next_delay(), || is_session_active(session_gen)) {
                break 'reconnect;
            }
        }
    }

    if is_session_active(session_gen) {
        set_sender_end_reason("RTSP stream ended unexpectedly");
    } else {
        set_sender_end_reason("stop requested by client");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    // Serialize tests that mutate process-global sender lifecycle / interrupt / fps statics
    // so parallel cargo test threads never interfere with one another.
    static TEST_SENDER_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn rtsp_interrupt_aborts_when_stopped_or_past_deadline() {
        let _guard = lock_unpoisoned(&TEST_SENDER_LOCK);
        stop_sender_and_wait(Duration::from_millis(200));

        SENDER_RUNNING.store(false, Ordering::Relaxed);
        RTSP_IO_DEADLINE_MS.store(0, Ordering::Relaxed);
        assert_eq!(unsafe { rtsp_interrupt_cb(ptr::null_mut()) }, 1);

        SENDER_RUNNING.store(true, Ordering::Relaxed);
        RTSP_IO_DEADLINE_MS.store(now_ms() + 60_000, Ordering::Relaxed);
        assert_eq!(unsafe { rtsp_interrupt_cb(ptr::null_mut()) }, 0);

        RTSP_IO_DEADLINE_MS.store(1, Ordering::Relaxed);
        assert_eq!(unsafe { rtsp_interrupt_cb(ptr::null_mut()) }, 1);

        // Per-session interrupt MUST abort a stale session even when a newer session is running.
        let cur_gen = SENDER_SESSION_GEN.load(Ordering::Acquire);
        let stale = RtspInterrupt {
            session_gen: cur_gen.wrapping_sub(1),
            deadline_ms: AtomicU64::new(now_ms() + 60_000),
        };
        let active = RtspInterrupt {
            session_gen: cur_gen,
            deadline_ms: AtomicU64::new(now_ms() + 60_000),
        };
        assert_eq!(
            unsafe { rtsp_interrupt_cb((&stale as *const RtspInterrupt) as *mut c_void) },
            1
        );
        assert_eq!(
            unsafe { rtsp_interrupt_cb((&active as *const RtspInterrupt) as *mut c_void) },
            0
        );

        SENDER_RUNNING.store(false, Ordering::Relaxed);
        RTSP_IO_DEADLINE_MS.store(0, Ordering::Relaxed);
    }

    fn in_flight_count() -> u32 {
        let slots = lock_unpoisoned(&PREVIEW_OUTSTANDING);
        preview_in_flight(&slots)
    }

    #[test]
    fn preview_in_flight_tracks_exact_ids() {
        let _guard = lock_unpoisoned(&TEST_SENDER_LOCK);
        // One test rather than several: these share process-wide statics, and
        // the harness runs test functions on parallel threads.
        NEXT_PREVIEW_FRAME_ID.store(10, Ordering::Relaxed);
        refresh_preview_channel(); // MIN_VALID_ID becomes 10
        lock_unpoisoned(&PREVIEW_OUTSTANDING).copy_from_slice(&[10, 11]);

        // A stale id from before the refresh must not free a live slot.
        preview_frame_ack(9);
        assert_eq!(in_flight_count(), 2);

        preview_frame_ack(10);
        assert_eq!(in_flight_count(), 1);

        // Duplicates describe a frame that is no longer in flight.
        preview_frame_ack(10);
        preview_frame_ack(10);
        assert_eq!(in_flight_count(), 1);

        preview_frame_ack(11);
        assert_eq!(in_flight_count(), 0);

        refresh_preview_channel();
        assert_eq!(in_flight_count(), 0);
    }

    #[test]
    fn preview_encoder_emits_jpeg_and_honours_stride() {
        let (w, h) = (64u32, 48u32);
        let mut encoder = PreviewEncoder::new(w, h).expect("mjpeg encoder available");

        // Rows padded past width*3, the way ffmpeg hands them over. Passing the
        // padded buffer with a stride of width*3 would shear the picture, so
        // this is what guards the stride plumbing.
        let stride = w * 3 + 16;
        let mut padded = vec![200u8; (stride * h) as usize];
        for y in 0..h as usize {
            let row = y * stride as usize;
            for x in 0..w as usize {
                padded[row + x * 3] = (x * 4) as u8;
                padded[row + x * 3 + 1] = (y * 5) as u8;
                padded[row + x * 3 + 2] = 90;
            }
        }

        let jpeg = encoder.encode(&padded, stride).expect("frame encoded");
        assert_eq!(&jpeg[..2], &[0xFF, 0xD8], "JPEG SOI");
        assert_eq!(&jpeg[jpeg.len() - 2..], &[0xFF, 0xD9], "JPEG EOI");

        // A second frame has to reuse the context without tripping over the
        // encoder's reference to the previous one.
        assert!(encoder.encode(&padded, stride).is_some());

        // A buffer that cannot cover the frame is rejected rather than read
        // out of bounds.
        assert!(encoder.encode(&padded[..stride as usize], stride).is_none());
    }

    #[test]
    fn fps_gate_credits_bursts_and_still_caps() {
        let _guard = lock_unpoisoned(&TEST_SENDER_LOCK);
        TARGET_FPS.store(60, Ordering::Relaxed);

        // A clump of three every 50 ms is exactly 60 fps. The old deadline
        // gate passed one frame per clump - 20 fps - because all three arrived
        // at the same instant, which is how a 60 fps cap turned into 47.
        let mut gate = FpsGate::new(0);
        let mut passed = 0;
        for _ in 0..10 {
            for _ in 0..3 {
                if gate.allow() {
                    passed += 1;
                }
            }
            thread::sleep(Duration::from_millis(50));
        }
        assert!(
            passed >= 28,
            "bursty 60 fps stream passed only {passed} of 30 frames"
        );

        // Credit is bounded, so a burst far above the cap cannot all pass.
        let mut gate = FpsGate::new(0);
        let mut burst = 0;
        for _ in 0..200 {
            if gate.allow() {
                burst += 1;
            }
        }
        assert!(burst <= 20, "a single burst released {burst} frames");

        TARGET_FPS.store(0, Ordering::Relaxed);
    }

    #[test]
    fn url_and_basic_auth_builder_handles_custom_ports_and_special_chars() {
        assert_eq!(
            build_rtsp_url("192.168.1.25", 9554, "/live", None, None),
            "rtsp://192.168.1.25:9554/live"
        );
        assert_eq!(
            build_rtsp_url("192.168.1.25", 8554, "live", Some("admin"), Some("p@ss:word/1")),
            "rtsp://admin:p%40ss%3Aword%2F1@192.168.1.25:8554/live"
        );
        assert_eq!(
            build_mjpeg_url("10.0.0.5", 9080),
            "http://10.0.0.5:9080/video"
        );
    }

    #[test]
    fn companion_audio_url_resolution_covers_mjpeg_and_rtsp_pcm() {
        // Scenario A: HTTP-MJPEG with default companion audio port 8554
        let opts = StreamStartOptions {
            host: Some("192.168.1.8".to_string()),
            port: Some(8081),
            username: Some("awa".to_string()),
            password: Some("sec#1".to_string()),
            companion_audio_port: None,
            companion_audio_url: None,
            ..Default::default()
        };
        let (v, a) = resolve_stream_urls(StreamSource::Mjpeg, "", &opts);
        assert_eq!(v, "http://192.168.1.8:8081/video");
        assert_eq!(a.as_deref(), Some("rtsp://awa:sec%231@192.168.1.8:8554/live"));

        // Scenario B: RTSP custom port with automatic companion port+1 derivation
        let rtsp_opts = StreamStartOptions {
            host: Some("192.168.1.8".to_string()),
            port: Some(9554),
            username: Some("u".to_string()),
            password: Some("p".to_string()),
            companion_audio_port: None,
            companion_audio_url: None,
            ..Default::default()
        };
        let (rv, ra) = resolve_stream_urls(StreamSource::Rtsp, "", &rtsp_opts);
        assert_eq!(rv, "rtsp://u:p@192.168.1.8:9554/live");
        assert_eq!(ra, None);
        assert_eq!(
            derive_rtsp_companion_url(&rv).as_deref(),
            Some("rtsp://u:p@192.168.1.8:9555/live")
        );

        // Explicit companion audio port overrides auto
        let explicit_opts = StreamStartOptions {
            companion_audio_port: Some(8560),
            ..rtsp_opts
        };
        let (_, ea) = resolve_stream_urls(StreamSource::Rtsp, "", &explicit_opts);
        assert_eq!(ea.as_deref(), Some("rtsp://u:p@192.168.1.8:8560/live"));
    }

    #[test]
    fn low_latency_decoder_forbids_frame_threading() {
        assert_eq!(select_decoder_threading(true, true), None);
        assert_eq!(select_decoder_threading(true, false), None);
        assert_eq!(
            select_decoder_threading(false, true),
            Some((4, ff::codec::threading::Type::Slice))
        );
        assert_eq!(
            select_decoder_threading(false, false),
            Some((4, ff::codec::threading::Type::Frame))
        );
    }

    #[test]
    fn ffmpeg_capabilities_probe() {
        ff::init().expect("ffmpeg init");
        let mut input_protocols = Vec::new();
        let mut opaque: *mut c_void = ptr::null_mut();
        unsafe {
            loop {
                let p = ffi::avio_enum_protocols(&mut opaque, 0);
                if p.is_null() {
                    break;
                }
                if let Ok(s) = std::ffi::CStr::from_ptr(p).to_str() {
                    input_protocols.push(s.to_string());
                }
            }
        }
        let has_srt = input_protocols.iter().any(|p| p == "srt");
        let has_rtmp = input_protocols.iter().any(|p| p == "rtmp");
        let has_rtsp_demuxer = unsafe {
            let name = CString::new("rtsp").unwrap();
            !ffi::av_find_input_format(name.as_ptr()).is_null()
        };

        let check_dec = |name: &str| ff::decoder::find_by_name(name).is_some();
        let check_hw = |codec_name: &str, hw_type: ffi::AVHWDeviceType| -> bool {
            let Some(codec) = ff::decoder::find_by_name(codec_name) else {
                return false;
            };
            let mut i = 0;
            unsafe {
                loop {
                    let cfg = ffi::avcodec_get_hw_config(codec.as_ptr(), i);
                    if cfg.is_null() {
                        return false;
                    }
                    if ((*cfg).methods & ffi::AV_CODEC_HW_CONFIG_METHOD_HW_DEVICE_CTX as i32) != 0
                        && (*cfg).device_type == hw_type
                    {
                        return true;
                    }
                    i += 1;
                }
            }
        };

        let probe_summary = format!(
            "FFmpeg 9.1 runtime probe:\n\
             - Protocols: srt={has_srt}, rtmp={has_rtmp}, rtsp_demuxer={has_rtsp_demuxer}\n\
             - Video decoders: h264={}, hevc={}, av1={}, libdav1d={}\n\
             - HW configs (CUDA/D3D11VA): h264={}/{}, hevc={}/{}, av1={}/{}\n\
             - Audio decoders: opus={}, libopus={}, aac={}, pcm_s16be={}, pcm_s24be={}",
            check_dec("h264"),
            check_dec("hevc"),
            check_dec("av1"),
            check_dec("libdav1d"),
            check_hw("h264", ffi::AVHWDeviceType::AV_HWDEVICE_TYPE_CUDA),
            check_hw("h264", ffi::AVHWDeviceType::AV_HWDEVICE_TYPE_D3D11VA),
            check_hw("hevc", ffi::AVHWDeviceType::AV_HWDEVICE_TYPE_CUDA),
            check_hw("hevc", ffi::AVHWDeviceType::AV_HWDEVICE_TYPE_D3D11VA),
            check_hw("av1", ffi::AVHWDeviceType::AV_HWDEVICE_TYPE_CUDA),
            check_hw("av1", ffi::AVHWDeviceType::AV_HWDEVICE_TYPE_D3D11VA),
            check_dec("opus"),
            check_dec("libopus"),
            check_dec("aac"),
            check_dec("pcm_s16be"),
            check_dec("pcm_s24be"),
        );
        println!("{probe_summary}");

        assert!(has_rtsp_demuxer, "rtsp demuxer required");
        assert!(check_dec("h264") && check_dec("hevc"), "h264/hevc decoders required");
        assert!(check_dec("opus") && check_dec("aac") && check_dec("pcm_s16be") && check_dec("pcm_s24be"));
    }

    #[test]
    fn preview_throttle_caps_mjpeg_preview_independently_at_60fps() {
        assert!(preview_interval_elapsed(0, 100));
        assert!(!preview_interval_elapsed(100, 108)); // 120fps frame skipped for preview
        assert!(!preview_interval_elapsed(100, 115));
        assert!(preview_interval_elapsed(100, 116)); // >=16ms (~60fps) allowed
    }

    #[test]
    fn stream_url_and_host_validation_blocks_ffmpeg_protocol_smuggling() {
        assert!(validate_stream_host("192.168.1.42").is_ok());
        assert!(validate_stream_host("127.0.0.1").is_ok());
        assert!(validate_stream_host("[::1]").is_ok());
        assert!(validate_stream_host("phone.local").is_ok());

        assert!(validate_stream_host("evil.com@127.0.0.1").is_err());
        assert!(validate_stream_host("127.0.0.1/path").is_err());
        assert!(validate_stream_host("127.0.0.1\r\nHost: x").is_err());
        assert!(validate_stream_host("").is_err());

        assert!(validate_stream_url(StreamSource::Rtsp, "rtsp://u:p@192.168.1.42:8554/live").is_ok());
        assert!(validate_stream_url(StreamSource::Mjpeg, "http://192.168.1.42:8080/video").is_ok());
        // Reject dangerous FFmpeg protocols
        assert!(validate_stream_url(StreamSource::Rtsp, "file:///C:/Windows/win.ini").is_err());
        assert!(validate_stream_url(StreamSource::Rtsp, "concat:a|b").is_err());
        assert!(validate_stream_url(StreamSource::Rtsp, "http://192.168.1.42:8080/video").is_err());
        assert!(validate_stream_url(StreamSource::Mjpeg, "file:///etc/passwd").is_err());
        assert!(validate_stream_url(StreamSource::Mjpeg, "rtsp://127.0.0.1:8554/live").is_err());
    }

    #[test]
    fn redact_url_credentials_strips_userinfo_and_secret_query_params() {
        assert_eq!(
            redact_url_credentials("rtsp://studio:s3cr3t@192.168.1.50:8554/live"),
            "rtsp://***@192.168.1.50:8554/live"
        );
        assert_eq!(
            redact_url_credentials(
                "srt://192.168.1.50:8890?streamid=publish:awacast:studio:s3cr3t&latency=50&passphrase=topsecret123"
            ),
            "srt://192.168.1.50:8890?streamid=publish:awacast:***&latency=50&passphrase=***"
        );
        assert_eq!(
            redact_url_credentials("http://192.168.1.50:8080/video"),
            "http://192.168.1.50:8080/video"
        );
    }

    #[test]
    fn ffmpeg_rtsp_demuxer_and_protocol_whitelist_are_locked() {
        ff::init().expect("ffmpeg init");
        assert!(find_rtsp_input_format().is_ok());
        let mut opts = ff::Dictionary::new();
        apply_rtsp_security_opts(&mut opts);
        assert_eq!(opts.get("protocol_whitelist"), Some("rtsp,rtp,tcp,udp"));
    }

    #[test]
    fn exponential_backoff_doubles_caps_resets_and_wakes_on_stop() {
        let mut backoff =
            ExponentialBackoff::new(Duration::from_millis(100), Duration::from_millis(600));
        assert_eq!(backoff.attempts(), 0);
        assert_eq!(backoff.next_delay(), Duration::from_millis(100));
        assert_eq!(backoff.next_delay(), Duration::from_millis(200));
        assert_eq!(backoff.next_delay(), Duration::from_millis(400));
        assert_eq!(backoff.next_delay(), Duration::from_millis(600));
        assert_eq!(backoff.next_delay(), Duration::from_millis(600));
        assert_eq!(backoff.attempts(), 5);
        backoff.reset();
        assert_eq!(backoff.attempts(), 0);
        assert_eq!(backoff.next_delay(), Duration::from_millis(100));

        // Interruptible sleep aborts immediately when stop flips false.
        let keep_going = Arc::new(AtomicBool::new(true));
        let flipper = Arc::clone(&keep_going);
        let t = thread::spawn(move || {
            thread::sleep(Duration::from_millis(40));
            flipper.store(false, Ordering::Release);
        });
        let started = Instant::now();
        let completed =
            sleep_interruptible(Duration::from_secs(5), || keep_going.load(Ordering::Acquire));
        let _ = t.join();
        assert!(!completed);
        assert!(started.elapsed() < Duration::from_millis(500));
    }

    #[test]
    fn pts_tracker_handles_32bit_and_33bit_wraparound_nopts_spikes_and_rebase() {
        // 1. 32-bit RTP wraparound at 90kHz + late pre-wrap out-of-order packet.
        let mut t32 = PtsTracker::new(1, 90_000);
        let p0 = t32.observe_packet(Some(0xFFFF_E000), None).unwrap();
        let p1 = t32.observe_packet(Some(0xFFFF_F500), None).unwrap();
        let p2 = t32.observe_packet(Some(0x0000_0A00), None).unwrap();
        assert_eq!(p1 - p0, 0x1500);
        assert_eq!(p2 - p1, 0x1500);
        // Late out-of-order frame from just before wraparound boundary.
        let late = t32.observe_packet(Some(0xFFFF_FC00), None).unwrap();
        assert_eq!(p2 - late, 0x0E00);
        // Backlog for a pre-wrap decoded frame while newest is post-wrap.
        let backlog = t32.backlog_us(Some(0xFFFF_F500)).expect("valid wrapped backlog");
        let expected_us = ((0x1500_u64 as f64) * 1e6 / 90_000.0).round() as u64;
        assert!((backlog as i64 - expected_us as i64).abs() <= 2);

        // 2. 33-bit MPEG-TS / SRT / RTMP wraparound at 90kHz.
        let mut t33 = PtsTracker::new(1, 90_000);
        let q0 = t33.observe_packet(Some(0x1_FFFF_E000), None).unwrap();
        let q1 = t33.observe_packet(Some(0x1_FFFF_F500), None).unwrap();
        let q2 = t33.observe_packet(Some(0x0000_0A00), None).unwrap();
        assert_eq!(q1 - q0, 0x1500);
        assert_eq!(q2 - q1, 0x1500);

        // 3. AV_NOPTS_VALUE fallback to DTS, negative delta, single corrupt spike rejected,
        //    and genuine 3-packet clock reset rebases cleanly.
        let mut tr = PtsTracker::new(1, 90_000);
        assert_eq!(tr.observe_packet(Some(ffi::AV_NOPTS_VALUE), None), None);
        assert_eq!(
            tr.observe_packet(Some(ffi::AV_NOPTS_VALUE), Some(90_000)),
            Some(90_000)
        );
        assert_eq!(tr.observe_packet(Some(93_000), None), Some(93_000));
        // Negative backlog (frame ahead of highest) returns None safely.
        assert_eq!(tr.backlog_us(Some(99_000)), None);
        // Single corrupt spike (i64::MAX) is ignored without poisoning highest_unwrapped.
        assert_eq!(tr.observe_packet(Some(i64::MAX), None), None);
        assert_eq!(tr.highest_unwrapped(), Some(93_000));
        // Single negative extreme spike (i64::MIN + 1) does not overflow or poison.
        assert_eq!(tr.observe_packet(Some(i64::MIN + 1), None), None);
        assert_eq!(tr.highest_unwrapped(), Some(93_000));
        // Genuine clock reset to 0, 3000, 6000 rebases on 3rd coherent packet.
        assert_eq!(tr.observe_packet(Some(10_000_000), None), None);
        assert_eq!(tr.observe_packet(Some(10_003_000), None), None);
        assert_eq!(tr.observe_packet(Some(10_006_000), None), Some(10_006_000));
        assert_eq!(tr.highest_unwrapped(), Some(10_006_000));

        // 4. Degenerate timebase never divides by zero or produces NaN.
        let mut bad_tb = PtsTracker::new(0, 0);
        let _ = bad_tb.observe_packet(Some(1000), None);
        assert_eq!(bad_tb.backlog_us(Some(1000)), None);
        assert_eq!(bad_tb.unwrapped_to_seconds(1000), None);
    }

    #[test]
    fn url_helpers_ema_and_poisoned_mutex_recovery_handle_edge_cases() {
        assert_eq!(
            extract_url_host("rtsp://192.168.1.5?token=123").as_deref(),
            Some("192.168.1.5")
        );
        assert_eq!(
            derive_rtsp_companion_url("RTSP://u:p@192.168.1.5:8554/live").as_deref(),
            Some("rtsp://u:p@192.168.1.5:8555/live")
        );
        // Port u16::MAX must return None instead of overflowing.
        assert_eq!(derive_rtsp_companion_url("rtsp://[::1]:65535/live"), None);

        // Credential containing "127.0.0.1" must not trick loopback detection.
        let prev_pref = RTSP_TRANSPORT_PREF.swap(2, Ordering::AcqRel);
        let opts_remote = RtspLatencyOptions::from_globals("rtsp://user:127.0.0.1@192.168.1.5:8554/live");
        let opts_v6_lo = RtspLatencyOptions::from_globals("rtsp://[::1]:8554/live");
        RTSP_TRANSPORT_PREF.store(prev_pref, Ordering::Release);
        assert_eq!(opts_remote.transport, "udp");
        assert_eq!(opts_v6_lo.transport, "tcp");

        // Zero dimension guard avoids NaN/Inf in preview_dimensions.
        assert_eq!(preview_dimensions(0, 4000), (0, 0));
        assert_eq!(preview_dimensions(4000, 0), (0, 0));

        // ema_store ignores NaN / Infinity.
        let slot = AtomicU32::new(10.0_f32.to_bits());
        ema_store(&slot, f32::NAN);
        ema_store(&slot, f32::INFINITY);
        assert_eq!(f32::from_bits(slot.load(Ordering::Relaxed)), 10.0);

        // Poisoned mutex recovers cleanly via lock_unpoisoned.
        let m = Arc::new(Mutex::new(42u32));
        let m2 = Arc::clone(&m);
        let _ = thread::spawn(move || {
            let _g = m2.lock().unwrap();
            panic!("intentional poison");
        })
        .join();
        assert!(m.is_poisoned());
        assert_eq!(*lock_unpoisoned(&m), 42);
    }

    #[test]
    fn rapid_start_stop_reconnect_and_switch_state_machine_never_wedges() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let _guard = lock_unpoisoned(&TEST_SENDER_LOCK);
        stop_sender_and_wait(Duration::from_millis(500));

        // Bind an ephemeral MJPEG mock server that serves 2 minimal frames per connection,
        // then closes so run_mjpeg exercises its reconnect-with-backoff loop.
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let mjpeg_port = listener.local_addr().unwrap().port();
        let srv_stop = Arc::new(AtomicBool::new(false));
        let srv_stop_clone = Arc::clone(&srv_stop);
        let conn_count = Arc::new(AtomicU32::new(0));
        let conn_count_clone = Arc::clone(&conn_count);

        let srv_thread = thread::spawn(move || {
            while !srv_stop_clone.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((mut sock, _)) => {
                        conn_count_clone.fetch_add(1, Ordering::AcqRel);
                        let _ = sock.set_read_timeout(Some(Duration::from_millis(200)));
                        let _ = sock.set_write_timeout(Some(Duration::from_millis(200)));
                        let mut req = [0u8; 512];
                        let _ = sock.read(&mut req);
                        let _ = sock.write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Type: multipart/x-mixed-replace; boundary=frame\r\nConnection: close\r\n\r\n",
                        );
                        for _ in 0..2 {
                            let _ = sock.write_all(
                                b"--frame\r\nContent-Type: image/jpeg\r\nContent-Length: 4\r\n\r\n\xFF\xD8\xFF\xD9\r\n",
                            );
                        }
                        let _ = sock.flush();
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        // Reserve a guaranteed-closed ephemeral port for unreachable RTSP switch tests.
        let closed_port = {
            let l = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            l.local_addr().unwrap().port()
        };

        let (tx, _rx) = watch::channel(Arc::new(Vec::<u8>::new()));
        let mjpeg_url = format!("http://127.0.0.1:{mjpeg_port}/video");
        let rtsp_url = format!("rtsp://127.0.0.1:{closed_port}/live");
        let push_opts = StreamStartOptions {
            is_push_receiver: true,
            ..Default::default()
        };

        // 1. Start MJPEG and confirm duplicate concurrent start is rejected cleanly.
        assert!(start_sender_with_options(
            StreamSource::Mjpeg,
            mjpeg_url.clone(),
            push_opts.clone(),
            tx.clone(),
        ));
        assert!(!start_sender_with_options(
            StreamSource::Mjpeg,
            mjpeg_url.clone(),
            push_opts.clone(),
            tx.clone(),
        ));
        assert_eq!(sender_error_code(), "ALREADY_RUNNING");

        // Wait until MJPEG has reconnected at least once (> 1 server connection).
        let wait_deadline = Instant::now() + Duration::from_secs(3);
        while conn_count.load(Ordering::Acquire) < 2 && Instant::now() < wait_deadline {
            thread::sleep(Duration::from_millis(20));
        }
        assert!(
            conn_count.load(Ordering::Acquire) >= 2,
            "MJPEG should reconnect with backoff after server closes mid-stream"
        );

        // 2. Double stop_sender() must NEVER wedge SENDER_STOPPING permanently!
        stop_sender();
        stop_sender();
        stop_sender_and_wait(Duration::from_secs(2));
        assert!(!sender_is_running());
        assert!(!sender_is_stopping());
        assert_eq!(sender_state_str(), "idle");

        // 3. Rapid protocol switching (MJPEG <-> RTSP) over multiple cycles.
        for i in 0..4 {
            let (src, url) = if i % 2 == 0 {
                (StreamSource::Mjpeg, mjpeg_url.clone())
            } else {
                (StreamSource::Rtsp, rtsp_url.clone())
            };
            assert!(
                start_sender_with_options(src, url, push_opts.clone(), tx.clone()),
                "start failed on cycle {i}"
            );
            thread::sleep(Duration::from_millis(35));
            stop_sender_and_wait(Duration::from_secs(2));
            assert!(!sender_is_running(), "still running after cycle {i}");
            assert!(!sender_is_stopping(), "still stopping after cycle {i}");
            assert_eq!(sender_state_str(), "idle");
        }

        srv_stop.store(true, Ordering::Release);
        let _ = srv_thread.join();
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]

        #[test]
        fn prop_pts_tracker_high_loss_jitter_and_wraparound_never_panics(
            tb_num in -2i32..=10,
            tb_den in -2i32..=90_000,
            // Mix normal ticks, extreme values, AV_NOPTS_VALUE, and 32/33-bit wrap regions.
            packets in prop::collection::vec(
                (
                    prop::option::of(prop_oneof![
                        Just(ffi::AV_NOPTS_VALUE),
                        Just(i64::MAX),
                        Just(i64::MIN + 1),
                        0i64..200_000,
                        0xFFFF_0000_i64..=0xFFFF_FFFF_i64,
                        0x1_FFFF_0000_i64..=0x1_FFFF_FFFF_i64,
                        any::<i64>(),
                    ]),
                    prop::option::of(any::<i64>()),
                ),
                1..80
            ),
        ) {
            let mut tracker = PtsTracker::new(tb_num, tb_den);
            for (pts, dts) in &packets {
                if let Some(u) = tracker.observe_packet(*pts, *dts)
                    && let Some(secs) = tracker.unwrapped_to_seconds(u)
                {
                    prop_assert!(secs.is_finite());
                }
                if let Some(backlog_us) = tracker.backlog_us(*pts) {
                    prop_assert!(backlog_us <= 5_000_000);
                }
            }
        }

        #[test]
        fn prop_exponential_backoff_monotonic_and_bounded(
            initial_ms in 0u64..10_000,
            max_ms in 0u64..60_000,
            steps in 1usize..40,
        ) {
            let initial = Duration::from_millis(initial_ms);
            let max = Duration::from_millis(max_ms);
            let expected_floor = initial.max(Duration::from_millis(1));
            let expected_cap = max.max(expected_floor);

            let mut backoff = ExponentialBackoff::new(initial, max);
            let mut prev = Duration::ZERO;
            for _ in 0..steps {
                let d = backoff.next_delay();
                prop_assert!(d >= prev);
                prop_assert!(d >= expected_floor);
                prop_assert!(d <= expected_cap);
                prev = d;
            }
            backoff.reset();
            prop_assert_eq!(backoff.attempts(), 0);
            prop_assert_eq!(backoff.next_delay(), expected_floor);
        }

        #[test]
        fn prop_url_validators_and_redactor_never_panic(raw in "\\PC{0,256}") {
            let _ = validate_stream_host(&raw);
            let _ = validate_stream_url(StreamSource::Rtsp, &raw);
            let _ = validate_stream_url(StreamSource::Mjpeg, &raw);
            let _ = redact_url_credentials(&raw);
            let _ = extract_url_host(&raw);
            let _ = derive_rtsp_companion_url(&raw);
            let _ = inject_rtsp_credentials(&raw, Some("user"), Some("pass"));
        }
    }

    /// Allocates a real FFmpeg `AV_PIX_FMT_NV12` frame with explicit padded strides
    /// (`linesize > width`, filled with `0x00` neon-green poison outside active pixels).
    fn make_padded_nv12_avframe(
        width: u32,
        height: u32,
        y_pad: usize,
        uv_pad: usize,
        y_seed: u8,
    ) -> ff::util::frame::Video {
        let _ = ff::init();
        let w = width as usize;
        let h = height as usize;
        let uv_h = h.div_ceil(2);
        let y_stride = w + y_pad;
        let uv_stride = ((w + 1) & !1) + uv_pad;
        let y_total = y_stride * h;
        let uv_total = uv_stride * uv_h;

        let mut frame = ff::util::frame::Video::empty();
        unsafe {
            let av = frame.as_mut_ptr();
            (*av).format = ffi::AVPixelFormat::AV_PIX_FMT_NV12 as c_int;
            (*av).width = width as c_int;
            (*av).height = height as c_int;
            (*av).linesize[0] = y_stride as c_int;
            (*av).linesize[1] = uv_stride as c_int;
            let buf0 = ffi::av_buffer_allocz(y_total);
            let buf1 = ffi::av_buffer_allocz(uv_total);
            assert!(!buf0.is_null() && !buf1.is_null(), "av_buffer_allocz failed");
            (*av).buf[0] = buf0;
            (*av).buf[1] = buf1;
            (*av).data[0] = (*buf0).data;
            (*av).data[1] = (*buf1).data;

            // Entire backing buffer is zero-initialized (0x00 = green poison in YUV).
            // Write deterministic non-zero active luma/chroma strictly inside active dims.
            let y_slice = std::slice::from_raw_parts_mut((*av).data[0], y_total);
            let uv_slice = std::slice::from_raw_parts_mut((*av).data[1], uv_total);
            for row in 0..h {
                for col in 0..w {
                    y_slice[row * y_stride + col] =
                        y_seed.wrapping_add(((row * 3 + col) % 180) as u8).max(20);
                }
            }
            let active_uv_pairs = w / 2;
            for row in 0..(h / 2) {
                for pair in 0..active_uv_pairs {
                    let off = row * uv_stride + pair * 2;
                    uv_slice[off] = 80 + (pair % 60) as u8;
                    uv_slice[off + 1] = 140 + (row % 60) as u8;
                }
            }
        }
        frame
    }

    #[test]
    fn nv12_avframe_padded_stride_and_odd_dims_deliver_clean_shm_and_coexist_with_preview() {
        let _vcam_lock = lock_unpoisoned(&crate::vc::VCAM_TEST_SERIAL_LOCK);
        let queue_name = crate::vc::test_unique_queue_name();
        let _worker = crate::vc::IsolatedVcamWorkerGuard::start(queue_name.clone(), 64, 36);

        // Cover: 16-aligned with large row padding (128x72, stride +64),
        // non-16/non-4 standard 480p (854x480 -> 852x480), and odd width+height (65x37 -> 64x36).
        let cases: &[(u32, u32, usize, usize, u8)] = &[
            (128, 72, 64, 64, 40),
            (854, 480, 42, 42, 55),
            (65, 37, 63, 62, 70),
        ];

        for &(w, h, y_pad, uv_pad, seed) in cases {
            let aw = (w / 4) * 4;
            let ah = (h / 4) * 4;
            let expected_y0 = seed.max(20);
            let frame = make_padded_nv12_avframe(w, h, y_pad, uv_pad, seed);

            // Simulate simultaneous Virtual Camera NV12 handoff + Desktop Preview Texture borrow.
            assert!(
                push_video_frame_nv12_to_vcam(&frame),
                "NV12 handoff should succeed for {w}x{h}"
            );
            let preview_clone = ClonedAvFrame::clone_from(&frame)
                .expect("zero-copy av_frame_clone for preview must succeed alongside vcam push");
            if w.is_multiple_of(2) && h.is_multiple_of(2) {
                let view = nv12_planes_from_video_frame(&frame).expect("valid NV12 planes");
                assert_eq!((view.width, view.height), (w, h));
                let mut rgba = vec![0u8; (w as usize) * (h as usize) * 4];
                assert!(preview_shm::convert_nv12_to_rgba_parallel(
                    view.y,
                    view.y_stride as usize,
                    view.uv,
                    view.uv_stride as usize,
                    w as usize,
                    h as usize,
                    &mut rgba,
                ));
            }
            drop(preview_clone);

            // Wait for isolated vcam worker to publish this frame to the read-only SHM slot.
            let deadline = Instant::now() + Duration::from_secs(2);
            let snapshot = loop {
                if let Some(snap) = crate::vc::test_read_shm_nv12_snapshot(&queue_name)
                    && snap.read_idx >= 1
                    && snap.cx == aw
                    && snap.cy == ah
                    && snap.y.first().copied() == Some(expected_y0)
                {
                    break snap;
                }
                assert!(
                    Instant::now() < deadline,
                    "timed out waiting for isolated SHM NV12 frame {w}x{h} -> {aw}x{ah}"
                );
                thread::sleep(Duration::from_millis(5));
            };

            let (cx, cy, shm_y, shm_uv) = (snapshot.cx, snapshot.cy, snapshot.y, snapshot.uv);
            let aw_u = aw as usize;
            let ah_u = ah as usize;
            assert_eq!((cx, cy), (aw, ah));
            assert_eq!(shm_y.len(), aw_u * ah_u);
            assert_eq!(shm_uv.len(), aw_u * (ah_u / 2));
            assert!(
                !shm_y.contains(&0x00),
                "SHM Y plane leaked 0x00 green-poison padding for {w}x{h}"
            );
            assert!(
                !shm_uv.contains(&0x00),
                "SHM UV plane leaked 0x00 green-poison padding for {w}x{h}"
            );
            for row in 0..ah_u {
                for col in 0..aw_u {
                    let expect = seed.wrapping_add(((row * 3 + col) % 180) as u8).max(20);
                    assert_eq!(shm_y[row * aw_u + col], expect, "SHM Y mismatch at ({col},{row})");
                }
            }
            for row in 0..(ah_u / 2) {
                for pair in 0..(aw_u / 2) {
                    let off = row * aw_u + pair * 2;
                    assert_eq!(shm_uv[off], 80 + (pair % 60) as u8);
                    assert_eq!(shm_uv[off + 1], 140 + (row % 60) as u8);
                }
            }
        }

        // Non-NV12 software-decode fallback (odd YUV420P 65x37 -> aligned NV12 64x36 -> vcam).
        let mut yuv = ff::util::frame::Video::new(ff::format::Pixel::YUV420P, 65, 37);
        yuv.data_mut(0).fill(180);
        yuv.data_mut(1).fill(110);
        yuv.data_mut(2).fill(145);
        assert!(
            !push_video_frame_nv12_to_vcam(&yuv),
            "non-NV12 frame must not take direct NV12 fast path"
        );
        let mut sws_slot: Option<SwsSlot> = None;
        let sws = SwsSlot::ensure(
            &mut sws_slot,
            ff::format::Pixel::YUV420P,
            65,
            37,
            ff::format::Pixel::NV12,
            64,
            36,
        )
        .expect("build YUV420P -> aligned NV12 sws context");
        let mut converted = ff::util::frame::Video::empty();
        sws.run(&yuv, &mut converted)
            .expect("convert odd YUV420P into 4-aligned NV12");
        assert!(push_video_frame_nv12_to_vcam(&converted));

        // Empty/uninitialized frame must be safely rejected without panicking.
        let empty = ff::util::frame::Video::empty();
        assert!(!push_video_frame_nv12_to_vcam(&empty));
    }

    #[test]
    fn audio_resampler_direct_packed_f32_planar_fltp_and_format_switch_zero_copy() {
        let _ = ff::init();
        let mut resampler = PackedF32AudioResampler::new();
        let mut scratch = Vec::new();

        // 1. Packed F32 (48 kHz stereo) matches output -> zero-resample direct bypass + zero-copy align_to.
        let mut packed = ff::util::frame::Audio::new(
            ff::format::Sample::F32(ff::format::sample::Type::Packed),
            64,
            ff::ChannelLayout::STEREO,
        );
        packed.set_rate(48_000);
        let expected_packed: Vec<f32> = (0..128)
            .map(|i| if i % 2 == 0 { 0.375 } else { -0.625 })
            .collect();
        {
            let dst = packed.data_mut(0);
            for (i, &v) in expected_packed.iter().enumerate() {
                dst[i * 4..(i + 1) * 4].copy_from_slice(&v.to_ne_bytes());
            }
        }
        let mut out_slot = ff::util::frame::Audio::empty();
        let bytes = resampler
            .extract_or_resample(&packed, &mut out_slot, 2, 48_000, "test")
            .expect("direct packed F32 must succeed");
        assert!(
            !resampler.has_swr(),
            "matching packed F32 must bypass SwrContext completely"
        );
        let mut decoded = Vec::new();
        let mut used_zero_copy = false;
        assert!(crate::audio::decode_or_borrow_ne_f32_samples(
            bytes,
            2,
            &mut scratch,
            |samples, zc| {
                used_zero_copy = zc;
                decoded.extend_from_slice(samples);
            },
        ));
        assert!(used_zero_copy, "FFmpeg packed F32 frame must be 4-byte aligned");
        assert_eq!(scratch.capacity(), 0);
        assert_eq!(decoded, expected_packed);

        // 2. Planar F32 (FLTP, 48 kHz stereo) must NOT bypass into raw packed cast;
        //    must convert via SwrContext into accurately interleaved [L, R, L, R...].
        let mut planar = ff::util::frame::Audio::new(
            ff::format::Sample::F32(ff::format::sample::Type::Planar),
            64,
            ff::ChannelLayout::STEREO,
        );
        planar.set_rate(48_000);
        for s in planar.plane_mut::<f32>(0) {
            *s = 0.5;
        }
        for s in planar.plane_mut::<f32>(1) {
            *s = -0.25;
        }
        assert!(
            packed_f32_bytes_from_audio_frame(&planar, 2).is_none(),
            "planar FLTP frame must be rejected by raw packed extractor"
        );
        let mut out_planar = ff::util::frame::Audio::empty();
        let bytes_planar = resampler
            .extract_or_resample(&planar, &mut out_planar, 2, 48_000, "test")
            .expect("planar FLTP must convert through SwrContext");
        assert!(resampler.has_swr());
        let mut planar_samples = Vec::new();
        assert!(crate::audio::decode_or_borrow_ne_f32_samples(
            bytes_planar,
            2,
            &mut scratch,
            |samples, zc| {
                assert!(zc, "SwrContext output must be 4-byte aligned");
                planar_samples.extend_from_slice(samples);
            },
        ));
        assert_eq!(planar_samples.len(), 128);
        for pair in planar_samples.as_chunks::<2>().0 {
            assert!((pair[0] - 0.5).abs() < 1e-4, "left channel mismatch: {}", pair[0]);
            assert!((pair[1] + 0.25).abs() < 1e-4, "right channel mismatch: {}", pair[1]);
        }

        // 3. Mid-stream sample-rate & channel switch (44.1 kHz mono S16 -> 48 kHz stereo F32),
        //    followed by switching back to direct packed F32 (must drop stale SwrContext).
        let mut mono_s16 = ff::util::frame::Audio::new(
            ff::format::Sample::I16(ff::format::sample::Type::Packed),
            256,
            ff::ChannelLayout::MONO,
        );
        mono_s16.set_rate(44_100);
        for s in mono_s16.plane_mut::<i16>(0) {
            *s = 16_384; // ~+0.5
        }
        let mut out_mono = ff::util::frame::Audio::empty();
        if let Some(bytes_mono) =
            resampler.extract_or_resample(&mono_s16, &mut out_mono, 2, 48_000, "test")
        {
            assert_eq!(bytes_mono.len() % 8, 0, "stereo ne_f32 output must be frame-aligned");
        }
        assert!(resampler.has_swr());

        // Switching back to matching packed F32 clears SwrContext cleanly.
        let mut out_direct2 = ff::util::frame::Audio::empty();
        assert!(resampler
            .extract_or_resample(&packed, &mut out_direct2, 2, 48_000, "test")
            .is_some());
        assert!(!resampler.has_swr());

        // 4. Empty audio frame (nb_samples == 0, linesize[0] == 0) must never panic.
        let empty_audio = ff::util::frame::Audio::empty();
        assert!(packed_f32_bytes_from_audio_frame(&empty_audio, 2).is_none());
        let mut out_empty = ff::util::frame::Audio::empty();
        assert!(resampler
            .extract_or_resample(&empty_audio, &mut out_empty, 2, 48_000, "test")
            .is_none());
    }

    #[test]
    fn concurrent_rapid_start_stop_with_hotpath_frame_and_audio_pushes() {
        use std::net::TcpListener;

        let _sender_lock = lock_unpoisoned(&TEST_SENDER_LOCK);
        let _vcam_lock = lock_unpoisoned(&crate::vc::VCAM_TEST_SERIAL_LOCK);
        stop_sender_and_wait(Duration::from_millis(500));

        let queue_name = crate::vc::test_unique_queue_name();
        let _worker = crate::vc::IsolatedVcamWorkerGuard::start(queue_name, 64, 36);

        let closed_port = {
            let l = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            l.local_addr().unwrap().port()
        };
        let rtsp_url = format!("rtsp://127.0.0.1:{closed_port}/live");
        let (tx, _rx) = watch::channel(Arc::new(Vec::<u8>::new()));
        let opts = StreamStartOptions {
            is_push_receiver: true,
            ..Default::default()
        };

        let stop_stress = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop_stress);
        let pusher = thread::spawn(move || {
            let nv12 = make_padded_nv12_avframe(65, 37, 31, 30, 60);
            let mut audio_words = [0u32; 10];
            let audio_buf: &mut [u8] = unsafe {
                std::slice::from_raw_parts_mut(
                    audio_words.as_mut_ptr() as *mut u8,
                    audio_words.len() * 4,
                )
            };
            for (i, v) in [0.25f32, -0.5, 0.75, -0.125].iter().enumerate() {
                audio_buf[1 + i * 4..1 + (i + 1) * 4].copy_from_slice(&v.to_ne_bytes());
            }
            let mut scratch = Vec::new();
            let mut i = 0u32;
            while !stop_clone.load(Ordering::Acquire) {
                assert!(push_video_frame_nv12_to_vcam(&nv12));
                assert!(crate::audio::decode_or_borrow_ne_f32_samples(
                    &audio_buf[1..20],
                    2,
                    &mut scratch,
                    |samples, zero_copy| {
                        assert!(!zero_copy);
                        assert_eq!(samples.len(), 4);
                    },
                ));
                if i.is_multiple_of(8) {
                    crate::audio::set_audio_enabled(i.is_multiple_of(16));
                }
                i = i.wrapping_add(1);
                thread::sleep(Duration::from_millis(2));
            }
        });

        for cycle in 0..6 {
            assert!(
                start_sender_with_options(
                    StreamSource::Rtsp,
                    rtsp_url.clone(),
                    opts.clone(),
                    tx.clone(),
                ),
                "start failed on stress cycle {cycle}"
            );
            thread::sleep(Duration::from_millis(20));
            stop_sender();
            stop_sender();
            stop_sender_and_wait(Duration::from_secs(2));
            assert!(!sender_is_running(), "sender still running after cycle {cycle}");
            assert!(!sender_is_stopping(), "sender still stopping after cycle {cycle}");
            assert_eq!(sender_state_str(), "idle");
        }

        stop_stress.store(true, Ordering::Release);
        pusher.join().expect("hotpath stress thread must exit cleanly");
        crate::audio::set_audio_enabled(false);
    }
}
