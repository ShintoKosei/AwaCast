use serde::Serialize;
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};

pub const SHM_MAGIC: u32 = 0x5041_5741; // "AWAP"
pub const SHM_VERSION: u32 = 1;
pub const SHM_FORMAT_RGBA32: u32 = 1;
pub const SHM_SLOT_COUNT: usize = 3;
pub const MAX_PREVIEW_WIDTH: u32 = 2800;
pub const MAX_PREVIEW_HEIGHT: u32 = 1600;
pub const MAX_SLOT_PIXELS: usize = (MAX_PREVIEW_WIDTH as usize) * (MAX_PREVIEW_HEIGHT as usize);
pub const SLOT_CAPACITY_BYTES: usize = MAX_SLOT_PIXELS * 4;
pub const HEADER_SIZE: usize = std::mem::size_of::<PreviewShmHeader>();
pub const TOTAL_SHM_BYTES: usize = HEADER_SIZE + SLOT_CAPACITY_BYTES * SHM_SLOT_COUNT;

/// Pixel count threshold below which NV12 -> RGBA32 runs inline on the caller
/// thread without waking worker threads.
const PARALLEL_NV12_MIN_PIXELS: usize = 65_536;

#[inline]
fn lock_unpoison<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Fixed-layout shared-memory header mirrored in `native_preview_texture.h`.
/// Per-slot dimensions ensure the reader always sees consistent (width, height, stride)
/// for `active_slot` even during instant portrait <-> landscape switches.
#[repr(C)]
pub struct PreviewShmHeader {
    pub magic: u32,
    pub version: u32,
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub format: u32,
    pub active_slot: AtomicU32,
    pub _pad0: u32,
    pub frame_seq: AtomicU64,
    pub slot_capacity: u32,
    pub max_width: u32,
    pub max_height: u32,
    pub _pad1: u32,
    pub slot_width: [u32; SHM_SLOT_COUNT],
    pub slot_height: [u32; SHM_SLOT_COUNT],
    pub slot_stride: [u32; SHM_SLOT_COUNT],
    pub _pad2: [u32; 9],
}

#[derive(Clone, Debug, Serialize)]
pub struct PreviewShmInfo {
    pub available: bool,
    pub shm_name: String,
    pub event_name: String,
    pub max_width: u32,
    pub max_height: u32,
    pub width: u32,
    pub height: u32,
    pub frame_seq: u64,
}

static MJPEG_HTTP_SUBSCRIBERS: AtomicUsize = AtomicUsize::new(0);

pub struct MjpegSubscriberGuard;

impl MjpegSubscriberGuard {
    pub fn enter() -> Self {
        MJPEG_HTTP_SUBSCRIBERS.fetch_add(1, Ordering::AcqRel);
        Self
    }
}

impl Drop for MjpegSubscriberGuard {
    fn drop(&mut self) {
        MJPEG_HTTP_SUBSCRIBERS.fetch_sub(1, Ordering::AcqRel);
    }
}

pub fn has_mjpeg_subscribers() -> bool {
    MJPEG_HTTP_SUBSCRIBERS.load(Ordering::Acquire) > 0
}

/// Computes the target RGBA32 preview dimensions that fit within the shared-memory
/// pixel budget (`MAX_SLOT_PIXELS`), keeping 1:1 native resolution for up to
/// 2800x1600 / 1600x2800 (covering 1080p, 1440p, and 2768x1264 landscape/portrait)
/// and scaling 4K+ proportionally to even dimensions.
pub fn fit_preview_dimensions(width: u32, height: u32) -> (u32, u32) {
    if width == 0 || height == 0 {
        return (0, 0);
    }
    let pixels = (width as u64) * (height as u64);
    let max_pixels = MAX_SLOT_PIXELS as u64;
    if pixels <= max_pixels {
        return (width, height);
    }
    let scale = (max_pixels as f64 / pixels as f64).sqrt();
    let mut out_w = ((width as f64 * scale).floor() as u32) & !1;
    let mut out_h = ((height as f64 * scale).floor() as u32) & !1;
    out_w = out_w.max(2);
    out_h = out_h.max(2);
    while (out_w as u64) * (out_h as u64) > max_pixels && out_w > 2 && out_h > 2 {
        out_w = out_w.saturating_sub(2).max(2);
        out_h = out_h.saturating_sub(2).max(2);
    }
    (out_w, out_h)
}

/// Selects the next free triple-buffer slot `(active + 1) % 3`.
#[inline]
pub fn next_triple_slot(active: u32) -> usize {
    ((active as usize) + 1) % SHM_SLOT_COUNT
}

#[cfg(windows)]
mod win32 {
    use super::*;

    type Handle = *mut c_void;
    const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;
    const PAGE_READWRITE: u32 = 0x04;
    const FILE_MAP_ALL_ACCESS: u32 = 0x000F_001F;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateFileMappingW(
            hFile: Handle,
            lpFileMappingAttributes: *const c_void,
            flProtect: u32,
            dwMaximumSizeHigh: u32,
            dwMaximumSizeLow: u32,
            lpName: *const u16,
        ) -> Handle;
        fn MapViewOfFile(
            hFileMappingObject: Handle,
            dwDesiredAccess: u32,
            dwFileOffsetHigh: u32,
            dwFileOffsetLow: u32,
            dwNumberOfBytesToMap: usize,
        ) -> *mut c_void;
        fn UnmapViewOfFile(lpBaseAddress: *const c_void) -> i32;
        fn CreateEventW(
            lpEventAttributes: *const c_void,
            bManualReset: i32,
            bInitialState: i32,
            lpName: *const u16,
        ) -> Handle;
        fn SetEvent(hEvent: Handle) -> i32;
        fn CloseHandle(hObject: Handle) -> i32;
    }

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub struct ShmPublisher {
        shm_name: String,
        event_name: String,
        mapping: Handle,
        event: Handle,
        base: *mut u8,
        /// Serializes concurrent `publish_*` and `clear` writers so triple-buffer
        /// slot selection and metadata updates never race, and avoids fabricating
        /// aliasing `&mut PreviewShmHeader` references from `&self`.
        write_lock: Mutex<()>,
        last_width: AtomicU32,
        last_height: AtomicU32,
    }

    // Safety: `base` points to a process-lifetime Win32 shared-memory mapping;
    // all writes are serialized by `write_lock` and published to cross-process
    // readers via atomic stores with Release ordering before `SetEvent`.
    unsafe impl Send for ShmPublisher {}
    unsafe impl Sync for ShmPublisher {}

    impl ShmPublisher {
        pub fn create(shm_name: String, event_name: String) -> Result<Self, String> {
            let shm_wide = to_wide(&shm_name);
            let evt_wide = to_wide(&event_name);
            let total_u64 = TOTAL_SHM_BYTES as u64;
            let size_high = (total_u64 >> 32) as u32;
            let size_low = (total_u64 & 0xFFFF_FFFF) as u32;

            unsafe {
                let mapping = CreateFileMappingW(
                    INVALID_HANDLE_VALUE,
                    ptr::null(),
                    PAGE_READWRITE,
                    size_high,
                    size_low,
                    shm_wide.as_ptr(),
                );
                if mapping.is_null() {
                    return Err(format!("CreateFileMappingW failed for {shm_name}"));
                }

                let base = MapViewOfFile(mapping, FILE_MAP_ALL_ACCESS, 0, 0, TOTAL_SHM_BYTES);
                if base.is_null() {
                    CloseHandle(mapping);
                    return Err(format!("MapViewOfFile failed for {shm_name}"));
                }

                let event = CreateEventW(ptr::null(), 0 /* auto-reset */, 0, evt_wide.as_ptr());
                if event.is_null() {
                    UnmapViewOfFile(base);
                    CloseHandle(mapping);
                    return Err(format!("CreateEventW failed for {event_name}"));
                }

                ptr::write_bytes(base, 0, HEADER_SIZE);
                let hdr = base as *mut PreviewShmHeader;
                ptr::write(ptr::addr_of_mut!((*hdr).magic), SHM_MAGIC);
                ptr::write(ptr::addr_of_mut!((*hdr).version), SHM_VERSION);
                ptr::write(ptr::addr_of_mut!((*hdr).format), SHM_FORMAT_RGBA32);
                (*ptr::addr_of!((*hdr).active_slot)).store(0, Ordering::Relaxed);
                (*ptr::addr_of!((*hdr).frame_seq)).store(0, Ordering::Relaxed);
                ptr::write(ptr::addr_of_mut!((*hdr).slot_capacity), SLOT_CAPACITY_BYTES as u32);
                ptr::write(ptr::addr_of_mut!((*hdr).max_width), MAX_PREVIEW_WIDTH);
                ptr::write(ptr::addr_of_mut!((*hdr).max_height), MAX_PREVIEW_HEIGHT);
                std::sync::atomic::fence(Ordering::Release);

                Ok(Self {
                    shm_name,
                    event_name,
                    mapping,
                    event,
                    base: base as *mut u8,
                    write_lock: Mutex::new(()),
                    last_width: AtomicU32::new(0),
                    last_height: AtomicU32::new(0),
                })
            }
        }

        #[inline]
        fn header_ptr(&self) -> *mut PreviewShmHeader {
            self.base as *mut PreviewShmHeader
        }

        /// Publishes slot metadata & advances `active_slot`/`frame_seq` using
        /// atomic stores so concurrent readers never observe torn fields or UB.
        ///
        /// # Safety
        /// Caller must hold `self.write_lock` and have finished writing pixel
        /// data into `slot`.
        #[inline]
        unsafe fn commit_slot(&self, slot: usize, width: u32, height: u32, row_bytes: u32) {
            unsafe {
                let hdr = self.header_ptr();
                AtomicU32::from_ptr(ptr::addr_of_mut!((*hdr).slot_width[slot])).store(width, Ordering::Relaxed);
                AtomicU32::from_ptr(ptr::addr_of_mut!((*hdr).slot_height[slot])).store(height, Ordering::Relaxed);
                AtomicU32::from_ptr(ptr::addr_of_mut!((*hdr).slot_stride[slot])).store(row_bytes, Ordering::Relaxed);
                AtomicU32::from_ptr(ptr::addr_of_mut!((*hdr).width)).store(width, Ordering::Relaxed);
                AtomicU32::from_ptr(ptr::addr_of_mut!((*hdr).height)).store(height, Ordering::Relaxed);
                AtomicU32::from_ptr(ptr::addr_of_mut!((*hdr).stride)).store(row_bytes, Ordering::Relaxed);

                // Release-store `active_slot` before `frame_seq` so readers that
                // Acquire-load `frame_seq` then `active_slot` always see complete
                // pixel data and per-slot dimensions for that slot.
                (*ptr::addr_of!((*hdr).active_slot)).store(slot as u32, Ordering::Release);
                (*ptr::addr_of!((*hdr).frame_seq)).fetch_add(1, Ordering::Release);
            }
            self.last_width.store(width, Ordering::Release);
            self.last_height.store(height, Ordering::Release);
        }

        pub fn publish_rgba(&self, width: u32, height: u32, src: &[u8], src_stride: u32) -> bool {
            if width == 0 || height == 0 {
                return false;
            }
            let Some(row_bytes) = (width as usize).checked_mul(4) else {
                return false;
            };
            let Some(total_bytes) = row_bytes.checked_mul(height as usize) else {
                return false;
            };
            if total_bytes == 0 || total_bytes > SLOT_CAPACITY_BYTES {
                return false;
            }
            let src_stride_usize = src_stride as usize;
            if src_stride_usize < row_bytes {
                return false;
            }
            let Some(needed_src) = src_stride_usize
                .checked_mul((height as usize) - 1)
                .and_then(|n| n.checked_add(row_bytes))
            else {
                return false;
            };
            if src.len() < needed_src {
                return false;
            }

            {
                let _guard = lock_unpoison(&self.write_lock);
                let hdr = self.header_ptr();
                let current = unsafe { (*ptr::addr_of!((*hdr).active_slot)).load(Ordering::Acquire) };
                let slot = next_triple_slot(current);
                let dst_offset = HEADER_SIZE + slot * SLOT_CAPACITY_BYTES;

                unsafe {
                    let dst_base = self.base.add(dst_offset);
                    if src_stride_usize == row_bytes {
                        ptr::copy_nonoverlapping(src.as_ptr(), dst_base, total_bytes);
                    } else {
                        for y in 0..(height as usize) {
                            let s_ptr = src.as_ptr().add(y * src_stride_usize);
                            let d_ptr = dst_base.add(y * row_bytes);
                            ptr::copy_nonoverlapping(s_ptr, d_ptr, row_bytes);
                        }
                    }
                    self.commit_slot(slot, width, height, row_bytes as u32);
                }
            }

            // Signal Win32 event outside `write_lock` so kernel syscalls never
            // extend lock hold duration.
            unsafe {
                SetEvent(self.event);
            }
            true
        }

        /// Zero-copy publish: invokes `writer(dst_ptr, row_bytes)` to render
        /// tightly packed RGBA32 pixels directly into the next triple-buffer slot
        /// (e.g. via `sws_scale` or `convert_nv12_to_rgba_parallel`), avoiding an
        /// intermediate frame buffer + memcpy.
        pub fn publish_rgba_in_place<F>(&self, width: u32, height: u32, writer: F) -> bool
        where
            F: FnOnce(*mut u8, usize) -> bool,
        {
            if width == 0 || height == 0 {
                return false;
            }
            let Some(row_bytes) = (width as usize).checked_mul(4) else {
                return false;
            };
            let Some(total_bytes) = row_bytes.checked_mul(height as usize) else {
                return false;
            };
            if total_bytes == 0 || total_bytes > SLOT_CAPACITY_BYTES {
                return false;
            }

            let published = {
                let _guard = lock_unpoison(&self.write_lock);
                let hdr = self.header_ptr();
                let current = unsafe { (*ptr::addr_of!((*hdr).active_slot)).load(Ordering::Acquire) };
                let slot = next_triple_slot(current);
                let dst_offset = HEADER_SIZE + slot * SLOT_CAPACITY_BYTES;

                unsafe {
                    let dst_base = self.base.add(dst_offset);
                    if !writer(dst_base, row_bytes) {
                        false
                    } else {
                        self.commit_slot(slot, width, height, row_bytes as u32);
                        true
                    }
                }
            };

            if published {
                unsafe {
                    SetEvent(self.event);
                }
            }
            published
        }

        pub fn clear(&self) {
            {
                let _guard = lock_unpoison(&self.write_lock);
                let hdr = self.header_ptr();
                unsafe {
                    // Zero `frame_seq` FIRST with Release ordering so readers
                    // immediately bail out before slot dimensions are cleared.
                    (*ptr::addr_of!((*hdr).frame_seq)).store(0, Ordering::Release);
                    AtomicU32::from_ptr(ptr::addr_of_mut!((*hdr).width)).store(0, Ordering::Relaxed);
                    AtomicU32::from_ptr(ptr::addr_of_mut!((*hdr).height)).store(0, Ordering::Relaxed);
                    AtomicU32::from_ptr(ptr::addr_of_mut!((*hdr).stride)).store(0, Ordering::Relaxed);
                    for s in 0..SHM_SLOT_COUNT {
                        AtomicU32::from_ptr(ptr::addr_of_mut!((*hdr).slot_width[s])).store(0, Ordering::Relaxed);
                        AtomicU32::from_ptr(ptr::addr_of_mut!((*hdr).slot_height[s])).store(0, Ordering::Relaxed);
                        AtomicU32::from_ptr(ptr::addr_of_mut!((*hdr).slot_stride[s])).store(0, Ordering::Relaxed);
                    }
                    std::sync::atomic::fence(Ordering::Release);
                }
                self.last_width.store(0, Ordering::Release);
                self.last_height.store(0, Ordering::Release);
            }
            unsafe {
                SetEvent(self.event);
            }
        }

        pub fn info(&self) -> PreviewShmInfo {
            let hdr = self.header_ptr();
            let frame_seq = unsafe { (*ptr::addr_of!((*hdr).frame_seq)).load(Ordering::Acquire) };
            PreviewShmInfo {
                available: true,
                shm_name: self.shm_name.clone(),
                event_name: self.event_name.clone(),
                max_width: MAX_PREVIEW_WIDTH,
                max_height: MAX_PREVIEW_HEIGHT,
                width: self.last_width.load(Ordering::Acquire),
                height: self.last_height.load(Ordering::Acquire),
                frame_seq,
            }
        }
    }

    impl Drop for ShmPublisher {
        fn drop(&mut self) {
            unsafe {
                if !self.base.is_null() {
                    UnmapViewOfFile(self.base as *const c_void);
                }
                if !self.event.is_null() {
                    CloseHandle(self.event);
                }
                if !self.mapping.is_null() {
                    CloseHandle(self.mapping);
                }
            }
        }
    }
}

#[cfg(windows)]
static PUBLISHER: OnceLock<Option<win32::ShmPublisher>> = OnceLock::new();

#[cfg(windows)]
fn publisher() -> Option<&'static win32::ShmPublisher> {
    PUBLISHER
        .get_or_init(|| {
            let pid = std::process::id();
            let shm_name = format!(r"Local\AwaCast_Preview_{pid}");
            let event_name = format!(r"Local\AwaCast_Preview_Evt_{pid}");
            match win32::ShmPublisher::create(shm_name.clone(), event_name.clone()) {
                Ok(p) => {
                    println!(
                        "preview_shm: initialized {shm_name} ({} MB, 3 slots)",
                        TOTAL_SHM_BYTES / (1024 * 1024)
                    );
                    Some(p)
                }
                Err(err) => {
                    println!("preview_shm: init failed ({err}), falling back to MJPEG");
                    None
                }
            }
        })
        .as_ref()
}

pub fn init() {
    #[cfg(windows)]
    {
        let _ = publisher();
    }
}

pub fn publish_rgba(width: u32, height: u32, src: &[u8], src_stride: u32) -> bool {
    #[cfg(windows)]
    {
        if let Some(p) = publisher() {
            return p.publish_rgba(width, height, src, src_stride);
        }
    }
    false
}

pub fn publish_rgba_in_place<F>(width: u32, height: u32, writer: F) -> bool
where
    F: FnOnce(*mut u8, usize) -> bool,
{
    #[cfg(windows)]
    {
        if let Some(p) = publisher() {
            return p.publish_rgba_in_place(width, height, writer);
        }
    }
    false
}

/// Converts a band of rows `[row_start .. row_start + band_rows)` from BT.709
/// limited-range NV12 to tightly packed RGBA32.
///
/// Processes two luma rows per chroma row so `u/v` loads and color-matrix
/// multiplies (`rv`, `guv`, `bu`) are computed once per 2x2 pixel block instead
/// of twice.
#[inline]
#[allow(clippy::too_many_arguments)]
fn convert_nv12_band_2row(
    y_plane: &[u8],
    y_stride: usize,
    uv_plane: &[u8],
    uv_stride: usize,
    width: usize,
    row_start: usize,
    band_rows: usize,
    band_dst: &mut [u8],
) {
    let dst_stride = width * 4;
    let even_w = width & !1;
    let mut local_y = 0usize;

    // Pair even/odd luma rows that share the same UV chroma row.
    while local_y + 1 < band_rows && ((row_start + local_y) & 1) == 0 {
        let y0 = row_start + local_y;
        let y1 = y0 + 1;
        let y_row0 = &y_plane[y0 * y_stride..y0 * y_stride + even_w];
        let y_row1 = &y_plane[y1 * y_stride..y1 * y_stride + even_w];
        let uv_off = (y0 >> 1) * uv_stride;
        let uv_row = &uv_plane[uv_off..uv_off + even_w];

        let (out0_full, rest) =
            band_dst[local_y * dst_stride..(local_y + 2) * dst_stride].split_at_mut(dst_stride);
        let out_row0 = &mut out0_full[..even_w * 4];
        let out_row1 = &mut rest[..even_w * 4];

        let mut x = 0usize;
        let mut o = 0usize;
        while x < even_w {
            let u = uv_row[x] as i32 - 128;
            let v = uv_row[x + 1] as i32 - 128;
            let rv = 459 * v;
            let guv = -55 * u - 136 * v;
            let bu = 541 * u;

            let c00 = 298 * (y_row0[x] as i32 - 16) + 128;
            out_row0[o] = ((c00 + rv) >> 8).clamp(0, 255) as u8;
            out_row0[o + 1] = ((c00 + guv) >> 8).clamp(0, 255) as u8;
            out_row0[o + 2] = ((c00 + bu) >> 8).clamp(0, 255) as u8;
            out_row0[o + 3] = 255;

            let c01 = 298 * (y_row0[x + 1] as i32 - 16) + 128;
            out_row0[o + 4] = ((c01 + rv) >> 8).clamp(0, 255) as u8;
            out_row0[o + 5] = ((c01 + guv) >> 8).clamp(0, 255) as u8;
            out_row0[o + 6] = ((c01 + bu) >> 8).clamp(0, 255) as u8;
            out_row0[o + 7] = 255;

            let c10 = 298 * (y_row1[x] as i32 - 16) + 128;
            out_row1[o] = ((c10 + rv) >> 8).clamp(0, 255) as u8;
            out_row1[o + 1] = ((c10 + guv) >> 8).clamp(0, 255) as u8;
            out_row1[o + 2] = ((c10 + bu) >> 8).clamp(0, 255) as u8;
            out_row1[o + 3] = 255;

            let c11 = 298 * (y_row1[x + 1] as i32 - 16) + 128;
            out_row1[o + 4] = ((c11 + rv) >> 8).clamp(0, 255) as u8;
            out_row1[o + 5] = ((c11 + guv) >> 8).clamp(0, 255) as u8;
            out_row1[o + 6] = ((c11 + bu) >> 8).clamp(0, 255) as u8;
            out_row1[o + 7] = 255;

            x += 2;
            o += 8;
        }

        local_y += 2;
    }

    // Handle any remaining single row (e.g. odd image height).
    while local_y < band_rows {
        let y = row_start + local_y;
        let y_row = &y_plane[y * y_stride..y * y_stride + even_w];
        let uv_off = (y >> 1) * uv_stride;
        let uv_row = &uv_plane[uv_off..uv_off + even_w];
        let out_row = &mut band_dst[local_y * dst_stride..local_y * dst_stride + even_w * 4];

        let mut x = 0usize;
        let mut o = 0usize;
        while x < even_w {
            let u = uv_row[x] as i32 - 128;
            let v = uv_row[x + 1] as i32 - 128;
            let rv = 459 * v;
            let guv = -55 * u - 136 * v;
            let bu = 541 * u;

            let c0 = 298 * (y_row[x] as i32 - 16) + 128;
            out_row[o] = ((c0 + rv) >> 8).clamp(0, 255) as u8;
            out_row[o + 1] = ((c0 + guv) >> 8).clamp(0, 255) as u8;
            out_row[o + 2] = ((c0 + bu) >> 8).clamp(0, 255) as u8;
            out_row[o + 3] = 255;

            let c1 = 298 * (y_row[x + 1] as i32 - 16) + 128;
            out_row[o + 4] = ((c1 + rv) >> 8).clamp(0, 255) as u8;
            out_row[o + 5] = ((c1 + guv) >> 8).clamp(0, 255) as u8;
            out_row[o + 6] = ((c1 + bu) >> 8).clamp(0, 255) as u8;
            out_row[o + 7] = 255;

            x += 2;
            o += 8;
        }
        local_y += 1;
    }
}

/// Persistent worker pool for `convert_nv12_to_rgba_parallel` — eliminates
/// per-frame `CreateThread` / `thread::scope` overhead (up to 240 OS thread
/// spawns/sec at 60 FPS) while keeping strict scoped lifetime soundness.
const MAX_NV12_WORKERS: usize = 3; // + caller thread = up to 4 bands total

#[derive(Clone, Copy)]
struct Nv12BandTask {
    y_ptr: *const u8,
    y_len: usize,
    y_stride: usize,
    uv_ptr: *const u8,
    uv_len: usize,
    uv_stride: usize,
    dst_ptr: *mut u8,
    dst_len: usize,
    width: usize,
    row_start: usize,
    band_rows: usize,
}

// Safety: `Nv12BandTask` is only accessed while the caller is blocked inside
// `Nv12WorkerPool::run`, and each band's `dst` range is strictly disjoint.
unsafe impl Send for Nv12BandTask {}
unsafe impl Sync for Nv12BandTask {}

struct ActiveJob {
    generation: u64,
    tasks: [Option<Nv12BandTask>; MAX_NV12_WORKERS],
    remaining: *const AtomicUsize,
}

unsafe impl Send for ActiveJob {}

struct PoolShared {
    state: Mutex<ActiveJob>,
    work_cv: Condvar,
    done_cv: Condvar,
}

struct Nv12WorkerPool {
    dispatch_lock: Mutex<()>,
    worker_count: usize,
    shared: std::sync::Arc<PoolShared>,
}

struct DecrementOnDrop<'a> {
    remaining: &'a AtomicUsize,
    shared: &'a PoolShared,
}

impl Drop for DecrementOnDrop<'_> {
    fn drop(&mut self) {
        if self.remaining.fetch_sub(1, Ordering::AcqRel) == 1 {
            // Take state lock briefly to prevent lost wakeup with waiter.
            let _g = lock_unpoison(&self.shared.state);
            self.shared.done_cv.notify_one();
        }
    }
}

struct WaitWorkersOnDrop<'a> {
    remaining: &'a AtomicUsize,
    shared: &'a PoolShared,
}

impl Drop for WaitWorkersOnDrop<'_> {
    fn drop(&mut self) {
        let mut g = lock_unpoison(&self.shared.state);
        while self.remaining.load(Ordering::Acquire) > 0 {
            g = self
                .shared
                .done_cv
                .wait(g)
                .unwrap_or_else(|e| e.into_inner());
        }
        g.tasks = [None; MAX_NV12_WORKERS];
        g.remaining = ptr::null();
    }
}

impl Nv12WorkerPool {
    fn new() -> Self {
        let total_bands = std::thread::available_parallelism()
            .map(|n| n.get().clamp(1, MAX_NV12_WORKERS + 1))
            .unwrap_or(2);
        let worker_count = total_bands.saturating_sub(1);

        let shared = std::sync::Arc::new(PoolShared {
            state: Mutex::new(ActiveJob {
                generation: 0,
                tasks: [None; MAX_NV12_WORKERS],
                remaining: ptr::null(),
            }),
            work_cv: Condvar::new(),
            done_cv: Condvar::new(),
        });

        let mut spawned = 0usize;
        for _ in 0..worker_count {
            let slot_idx = spawned;
            let s = std::sync::Arc::clone(&shared);
            let res = std::thread::Builder::new()
                .name(format!("awacast-nv12-{slot_idx}"))
                .spawn(move || {
                    let mut seen_gen = 0u64;
                    loop {
                        let (task, rem_ptr) = {
                            let mut g = lock_unpoison(&s.state);
                            while g.generation == seen_gen {
                                g = s.work_cv.wait(g).unwrap_or_else(|e| e.into_inner());
                            }
                            seen_gen = g.generation;
                            (g.tasks[slot_idx], g.remaining)
                        };

                        if let (Some(t), false) = (task, rem_ptr.is_null()) {
                            let rem = unsafe { &*rem_ptr };
                            let _dec = DecrementOnDrop {
                                remaining: rem,
                                shared: &s,
                            };
                            let (y_slice, uv_slice, dst_slice) = unsafe {
                                (
                                    std::slice::from_raw_parts(t.y_ptr, t.y_len),
                                    std::slice::from_raw_parts(t.uv_ptr, t.uv_len),
                                    std::slice::from_raw_parts_mut(t.dst_ptr, t.dst_len),
                                )
                            };
                            convert_nv12_band_2row(
                                y_slice,
                                t.y_stride,
                                uv_slice,
                                t.uv_stride,
                                t.width,
                                t.row_start,
                                t.band_rows,
                                dst_slice,
                            );
                        }
                    }
                });
            if res.is_ok() {
                spawned += 1;
            } else {
                // Keep live worker indices strictly dense in `0..spawned`.
                break;
            }
        }

        Self {
            dispatch_lock: Mutex::new(()),
            worker_count: spawned,
            shared,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn execute(
        &self,
        y_plane: &[u8],
        y_stride: usize,
        uv_plane: &[u8],
        uv_stride: usize,
        width: usize,
        height: usize,
        dst: &mut [u8],
    ) {
        let dst_stride = width * 4;
        if self.worker_count == 0
            || width.saturating_mul(height) < PARALLEL_NV12_MIN_PIXELS
            || height < 4
        {
            convert_nv12_band_2row(
                y_plane,
                y_stride,
                uv_plane,
                uv_stride,
                width,
                0,
                height,
                &mut dst[..dst_stride * height],
            );
            return;
        }

        // Non-blocking try_lock: if another thread is using the pool concurrently,
        // execute inline instead of stalling on the pool mutex.
        let Ok(_dispatch_guard) = self.dispatch_lock.try_lock() else {
            convert_nv12_band_2row(
                y_plane,
                y_stride,
                uv_plane,
                uv_stride,
                width,
                0,
                height,
                &mut dst[..dst_stride * height],
            );
            return;
        };

        let total_bands = self.worker_count + 1;
        // Align band height to even row count so each band owns complete 2x2 chroma pairs.
        let rows_per_band = ((height / total_bands).max(2) + 1) & !1;

        let mut band_ranges = [(0usize, 0usize); MAX_NV12_WORKERS + 1];
        let mut band_count = 0usize;
        let mut y_start = 0usize;
        while y_start < height && band_count < total_bands {
            let remaining_rows = height - y_start;
            let band_rows = if band_count + 1 == total_bands {
                remaining_rows
            } else {
                let r = remaining_rows.min(rows_per_band);
                if y_start + r < height {
                    (r & !1).max(2)
                } else {
                    r
                }
            };
            band_ranges[band_count] = (y_start, band_rows);
            y_start += band_rows;
            band_count += 1;
        }

        if band_count <= 1 {
            convert_nv12_band_2row(
                y_plane,
                y_stride,
                uv_plane,
                uv_stride,
                width,
                0,
                height,
                &mut dst[..dst_stride * height],
            );
            return;
        }

        let (caller_row0, caller_rows) = band_ranges[0];
        let (caller_dst, workers_dst) = dst[..dst_stride * height].split_at_mut(caller_rows * dst_stride);

        let mut tasks = [None; MAX_NV12_WORKERS];
        let worker_bands = band_count - 1;
        let mut rem_workers_dst = workers_dst;
        for (i, &(row0, band_rows)) in band_ranges[1..band_count].iter().enumerate() {
            let band_bytes = band_rows * dst_stride;
            let (band_slice, next_slice) = rem_workers_dst.split_at_mut(band_bytes);
            rem_workers_dst = next_slice;
            tasks[i] = Some(Nv12BandTask {
                y_ptr: y_plane.as_ptr(),
                y_len: y_plane.len(),
                y_stride,
                uv_ptr: uv_plane.as_ptr(),
                uv_len: uv_plane.len(),
                uv_stride,
                dst_ptr: band_slice.as_mut_ptr(),
                dst_len: band_slice.len(),
                width,
                row_start: row0,
                band_rows,
            });
        }

        let remaining = AtomicUsize::new(worker_bands);
        {
            let mut g = lock_unpoison(&self.shared.state);
            g.tasks = tasks;
            g.remaining = &remaining as *const AtomicUsize;
            g.generation = g.generation.wrapping_add(1);
        }
        // Always wait for workers before returning or unwinding so stack/slice
        // pointers remain valid for the entire worker execution.
        let _wait_guard = WaitWorkersOnDrop {
            remaining: &remaining,
            shared: &self.shared,
        };
        self.shared.work_cv.notify_all();

        // Execute band 0 on the calling thread concurrently with workers.
        convert_nv12_band_2row(
            y_plane,
            y_stride,
            uv_plane,
            uv_stride,
            width,
            caller_row0,
            caller_rows,
            caller_dst,
        );
    }
}

static NV12_POOL: OnceLock<Nv12WorkerPool> = OnceLock::new();

/// Fast multi-threaded BT.709 limited-range NV12 -> RGBA32 converter writing
/// directly into `dst` (tightly packed `width * 4` stride).
///
/// Uses a persistent worker pool (zero per-frame thread spawns) and 2-row
/// paired chroma reuse.
pub fn convert_nv12_to_rgba_parallel(
    y_plane: &[u8],
    y_stride: usize,
    uv_plane: &[u8],
    uv_stride: usize,
    width: usize,
    height: usize,
    dst: &mut [u8],
) -> bool {
    let Some(dst_stride) = width.checked_mul(4) else {
        return false;
    };
    let Some(dst_bytes) = dst_stride.checked_mul(height) else {
        return false;
    };
    if width < 2 || height < 2 || y_stride < width || uv_stride < width || dst.len() < dst_bytes {
        return false;
    }
    let Some(min_y) = y_stride
        .checked_mul(height - 1)
        .and_then(|n| n.checked_add(width))
    else {
        return false;
    };
    let Some(min_uv) = uv_stride
        .checked_mul((height - 1) >> 1)
        .and_then(|n| n.checked_add(width & !1))
    else {
        return false;
    };
    if y_plane.len() < min_y || uv_plane.len() < min_uv {
        return false;
    }

    let pool = NV12_POOL.get_or_init(Nv12WorkerPool::new);
    pool.execute(y_plane, y_stride, uv_plane, uv_stride, width, height, dst);
    true
}

pub fn clear() {
    #[cfg(windows)]
    {
        if let Some(p) = publisher() {
            p.clear();
        }
    }
}

pub fn shm_info() -> PreviewShmInfo {
    #[cfg(windows)]
    {
        if let Some(p) = publisher() {
            return p.info();
        }
    }
    PreviewShmInfo {
        available: false,
        shm_name: String::new(),
        event_name: String::new(),
        max_width: MAX_PREVIEW_WIDTH,
        max_height: MAX_PREVIEW_HEIGHT,
        width: 0,
        height: 0,
        frame_seq: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{offset_of, size_of};
    use std::time::Instant;

    #[cfg(windows)]
    fn unique_test_shm_names() -> (String, String) {
        static SEQ: AtomicU64 = AtomicU64::new(1);
        let pid = std::process::id();
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        (
            format!(r"Local\AWA_Preview_Test_{pid}_{seq}"),
            format!(r"Local\AWA_Preview_Test_Evt_{pid}_{seq}"),
        )
    }

    /// Reference implementation mirroring the pre-optimization per-frame
    /// `thread::scope` + single-row UV reload loop for equivalence & benchmark.
    fn legacy_convert_nv12_to_rgba_parallel(
        y_plane: &[u8],
        y_stride: usize,
        uv_plane: &[u8],
        uv_stride: usize,
        width: usize,
        height: usize,
        dst: &mut [u8],
    ) -> bool {
        let dst_stride = width * 4;
        let bands = std::thread::available_parallelism()
            .map(|n| n.get().clamp(1, 4))
            .unwrap_or(2);
        let rows_per_band = ((height / bands).max(2) + 1) & !1;

        std::thread::scope(|s| {
            let mut rem_dst = &mut dst[..dst_stride * height];
            let mut y_start = 0usize;
            while y_start < height {
                let band_rows = (height - y_start).min(rows_per_band);
                let band_rows = if y_start + band_rows < height {
                    (band_rows & !1).max(2)
                } else {
                    band_rows
                };
                let (band_dst, next_dst) = rem_dst.split_at_mut(band_rows * dst_stride);
                rem_dst = next_dst;
                let row0 = y_start;
                y_start += band_rows;

                s.spawn(move || {
                    for local_y in 0..band_rows {
                        let y = row0 + local_y;
                        let y_row = &y_plane[y * y_stride..y * y_stride + width];
                        let uv_row = &uv_plane[(y >> 1) * uv_stride..(y >> 1) * uv_stride + (width & !1)];
                        let out_row = &mut band_dst[local_y * dst_stride..(local_y + 1) * dst_stride];

                        let mut x = 0usize;
                        let even_w = width & !1;
                        while x < even_w {
                            let u = uv_row[x] as i32 - 128;
                            let v = uv_row[x + 1] as i32 - 128;
                            let rv = 459 * v;
                            let guv = -55 * u - 136 * v;
                            let bu = 541 * u;

                            let c0 = 298 * (y_row[x] as i32 - 16) + 128;
                            let o0 = x * 4;
                            out_row[o0] = ((c0 + rv) >> 8).clamp(0, 255) as u8;
                            out_row[o0 + 1] = ((c0 + guv) >> 8).clamp(0, 255) as u8;
                            out_row[o0 + 2] = ((c0 + bu) >> 8).clamp(0, 255) as u8;
                            out_row[o0 + 3] = 255;

                            let c1 = 298 * (y_row[x + 1] as i32 - 16) + 128;
                            let o1 = o0 + 4;
                            out_row[o1] = ((c1 + rv) >> 8).clamp(0, 255) as u8;
                            out_row[o1 + 1] = ((c1 + guv) >> 8).clamp(0, 255) as u8;
                            out_row[o1 + 2] = ((c1 + bu) >> 8).clamp(0, 255) as u8;
                            out_row[o1 + 3] = 255;

                            x += 2;
                        }
                    }
                });
            }
        });
        true
    }

    #[test]
    fn header_layout_matches_cpp_contract() {
        assert_eq!(size_of::<PreviewShmHeader>(), 128);
        assert_eq!(offset_of!(PreviewShmHeader, magic), 0);
        assert_eq!(offset_of!(PreviewShmHeader, version), 4);
        assert_eq!(offset_of!(PreviewShmHeader, width), 8);
        assert_eq!(offset_of!(PreviewShmHeader, height), 12);
        assert_eq!(offset_of!(PreviewShmHeader, stride), 16);
        assert_eq!(offset_of!(PreviewShmHeader, format), 20);
        assert_eq!(offset_of!(PreviewShmHeader, active_slot), 24);
        assert_eq!(offset_of!(PreviewShmHeader, frame_seq), 32);
        assert_eq!(offset_of!(PreviewShmHeader, slot_capacity), 40);
        assert_eq!(offset_of!(PreviewShmHeader, max_width), 44);
        assert_eq!(offset_of!(PreviewShmHeader, max_height), 48);
        assert_eq!(offset_of!(PreviewShmHeader, slot_width), 56);
        assert_eq!(offset_of!(PreviewShmHeader, slot_height), 68);
        assert_eq!(offset_of!(PreviewShmHeader, slot_stride), 80);
    }

    #[test]
    fn triple_buffer_slot_rotation_wraps_mod_3() {
        assert_eq!(next_triple_slot(0), 1);
        assert_eq!(next_triple_slot(1), 2);
        assert_eq!(next_triple_slot(2), 0);
    }

    #[test]
    fn fit_preview_dimensions_preserves_native_and_scales_4k() {
        assert_eq!(fit_preview_dimensions(1920, 1080), (1920, 1080));
        assert_eq!(fit_preview_dimensions(2560, 1440), (2560, 1440));
        assert_eq!(fit_preview_dimensions(1440, 2560), (1440, 2560));
        assert_eq!(fit_preview_dimensions(2768, 1264), (2768, 1264));
        assert_eq!(fit_preview_dimensions(1264, 2768), (1264, 2768));

        let (w4k, h4k) = fit_preview_dimensions(3840, 2160);
        assert!(w4k % 2 == 0 && h4k % 2 == 0);
        assert!((w4k as usize) * (h4k as usize) <= MAX_SLOT_PIXELS);
        assert!(w4k >= 2560 && h4k >= 1440);
    }

    #[cfg(windows)]
    #[test]
    fn shm_publisher_writes_and_rotates_slots() {
        let (shm_name, evt_name) = unique_test_shm_names();
        let pub_inst = win32::ShmPublisher::create(shm_name, evt_name).expect("create test shm");

        // Publish 4x2 landscape frame with padded stride (24 instead of 16)
        let mut src_padded = vec![0u8; 24 * 2];
        src_padded[0..16].fill(0xAA);
        src_padded[24..40].fill(0xBB);
        assert!(pub_inst.publish_rgba(4, 2, &src_padded, 24));
        assert_eq!(pub_inst.info().frame_seq, 1);
        assert_eq!(pub_inst.info().width, 4);
        assert_eq!(pub_inst.info().height, 2);

        // Publish 2x4 portrait frame to verify rotation & per-slot dimensions
        let src_portrait = vec![0xCCu8; 2 * 4 * 4];
        assert!(pub_inst.publish_rgba(2, 4, &src_portrait, 8));
        assert_eq!(pub_inst.info().frame_seq, 2);
        assert_eq!(pub_inst.info().width, 2);
        assert_eq!(pub_inst.info().height, 4);

        // Third publish wraps slot 2 -> 0 on the fourth
        assert!(pub_inst.publish_rgba(2, 4, &src_portrait, 8));
        assert!(pub_inst.publish_rgba(4, 2, &src_padded, 24));
        assert_eq!(pub_inst.info().frame_seq, 4);

        // Clear resets seq and dimensions cleanly.
        pub_inst.clear();
        let info = pub_inst.info();
        assert_eq!(info.frame_seq, 0);
        assert_eq!(info.width, 0);
        assert_eq!(info.height, 0);
    }

    #[cfg(windows)]
    #[test]
    fn shm_publisher_concurrent_publish_clear_and_info_is_race_free() {
        let (shm_name, evt_name) = unique_test_shm_names();
        let pub_inst =
            std::sync::Arc::new(win32::ShmPublisher::create(shm_name, evt_name).expect("create test shm"));
        let p1 = std::sync::Arc::clone(&pub_inst);
        let p2 = std::sync::Arc::clone(&pub_inst);

        let writer = std::thread::spawn(move || {
            let frame = vec![0x77u8; 32 * 16 * 4];
            for _ in 0..100 {
                assert!(p1.publish_rgba(32, 16, &frame, 32 * 4));
            }
        });
        let reader = std::thread::spawn(move || {
            for _ in 0..200 {
                let info = p2.info();
                assert!(info.width == 0 || info.width == 32);
                assert!(info.height == 0 || info.height == 16);
            }
        });
        for _ in 0..20 {
            pub_inst.clear();
            std::thread::yield_now();
        }
        writer.join().unwrap();
        reader.join().unwrap();
    }

    #[test]
    fn nv12_to_rgba_converts_black_and_white_accurately() {
        // 4x2 limited-range white (Y=235, U=128, V=128)
        let y = vec![235u8; 4 * 2];
        let uv = vec![128u8; 4];
        let mut rgba = vec![0u8; 4 * 2 * 4];
        assert!(convert_nv12_to_rgba_parallel(&y, 4, &uv, 4, 4, 2, &mut rgba));
        for px in rgba.as_chunks::<4>().0 {
            assert!(px[0] >= 253 && px[1] >= 253 && px[2] >= 253 && px[3] == 255);
        }

        // 4x2 limited-range black (Y=16, U=128, V=128)
        let y_blk = vec![16u8; 4 * 2];
        assert!(convert_nv12_to_rgba_parallel(&y_blk, 4, &uv, 4, 4, 2, &mut rgba));
        for px in rgba.as_chunks::<4>().0 {
            assert_eq!(px, &[0, 0, 0, 255]);
        }
    }

    #[test]
    fn nv12_to_rgba_odd_height_validates_uv_plane_and_converts() {
        // Under-sized UV plane for odd height=3 (only 1 UV row instead of 2) must
        // return false rather than panicking out-of-bounds on row y=2 (y>>1 == 1).
        let y3 = vec![120u8; 4 * 3];
        let uv_short = vec![128u8; 4];
        let mut rgba3 = vec![0u8; 4 * 3 * 4];
        assert!(!convert_nv12_to_rgba_parallel(
            &y3, 4, &uv_short, 4, 4, 3, &mut rgba3
        ));

        // Properly sized UV planes for odd heights (both inline and padded strides)
        // must succeed and match the legacy reference bit-for-bit.
        for &(w, h, y_pad, uv_pad) in &[(4usize, 3usize, 0usize, 0usize), (64, 37, 8, 4)] {
            let y_stride = w + y_pad;
            let uv_stride = w + uv_pad;
            let uv_rows = ((h - 1) >> 1) + 1;
            let y: Vec<u8> = (0..y_stride * h)
                .map(|i| (16 + (i * 19) % 220) as u8)
                .collect();
            let uv: Vec<u8> = (0..uv_stride * uv_rows)
                .map(|i| (16 + (i * 23) % 224) as u8)
                .collect();
            let mut out_legacy = vec![0u8; w * h * 4];
            let mut out_opt = vec![0u8; w * h * 4];
            assert!(legacy_convert_nv12_to_rgba_parallel(
                &y,
                y_stride,
                &uv,
                uv_stride,
                w,
                h,
                &mut out_legacy
            ));
            assert!(convert_nv12_to_rgba_parallel(
                &y,
                y_stride,
                &uv,
                uv_stride,
                w,
                h,
                &mut out_opt
            ));
            assert_eq!(out_opt, out_legacy, "odd-height mismatch for {w}x{h}");
        }
    }

    #[test]
    fn nv12_to_rgba_matches_legacy_bit_for_bit_with_padded_strides() {
        for &(w, h, y_pad, uv_pad) in &[(64, 36, 16, 8), (320, 180, 32, 16), (512, 288, 0, 0)] {
            let y_stride = w + y_pad;
            let uv_stride = w + uv_pad;
            let y: Vec<u8> = (0..y_stride * h).map(|i| (16 + (i * 13) % 220) as u8).collect();
            let uv: Vec<u8> = (0..uv_stride * (h / 2))
                .map(|i| (16 + (i * 29) % 224) as u8)
                .collect();
            let mut out_legacy = vec![0u8; w * h * 4];
            let mut out_opt = vec![0u8; w * h * 4];

            assert!(legacy_convert_nv12_to_rgba_parallel(
                &y,
                y_stride,
                &uv,
                uv_stride,
                w,
                h,
                &mut out_legacy
            ));
            assert!(convert_nv12_to_rgba_parallel(
                &y,
                y_stride,
                &uv,
                uv_stride,
                w,
                h,
                &mut out_opt
            ));
            assert_eq!(out_opt, out_legacy, "mismatch for {w}x{h} pad=({y_pad},{uv_pad})");
        }
    }

    #[test]
    fn bench_nv12_to_rgba_1080p_before_vs_after() {
        let (w, h) = (1920, 1080);
        let y: Vec<u8> = (0..w * h).map(|i| (16 + (i * 7) % 220) as u8).collect();
        let uv: Vec<u8> = (0..w * (h / 2)).map(|i| (16 + (i * 11) % 224) as u8).collect();
        let mut out_legacy = vec![0u8; w * h * 4];
        let mut out_opt = vec![0u8; w * h * 4];
        let iters = 8;

        // Warm persistent worker pool once so steady-state frame latency is measured.
        assert!(convert_nv12_to_rgba_parallel(&y, w, &uv, w, w, h, &mut out_opt));

        let t0 = Instant::now();
        for _ in 0..iters {
            assert!(legacy_convert_nv12_to_rgba_parallel(
                &y,
                w,
                &uv,
                w,
                w,
                h,
                &mut out_legacy
            ));
        }
        let legacy_ms = t0.elapsed().as_secs_f64() * 1000.0 / iters as f64;

        let t1 = Instant::now();
        for _ in 0..iters {
            assert!(convert_nv12_to_rgba_parallel(
                &y,
                w,
                &uv,
                w,
                w,
                h,
                &mut out_opt
            ));
        }
        let opt_ms = t1.elapsed().as_secs_f64() * 1000.0 / iters as f64;

        assert_eq!(out_legacy, out_opt);
        println!(
            "[bench preview_shm NV12->RGBA 1080p] legacy_thread_scope={legacy_ms:.3}ms/frame pooled_2row={opt_ms:.3}ms/frame speedup={:.2}x",
            legacy_ms / opt_ms.max(1e-6)
        );
    }
}
