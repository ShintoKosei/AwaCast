use serde::Serialize;
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::OnceLock;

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
    }

    // Safety: `base` points to a process-lifetime Win32 shared-memory mapping;
    // writes are serialized by the single active sender loop and published with
    // atomic Release stores before `SetEvent`.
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
                let hdr = &mut *(base as *mut PreviewShmHeader);
                hdr.magic = SHM_MAGIC;
                hdr.version = SHM_VERSION;
                hdr.format = SHM_FORMAT_RGBA32;
                hdr.active_slot = AtomicU32::new(0);
                hdr.frame_seq = AtomicU64::new(0);
                hdr.slot_capacity = SLOT_CAPACITY_BYTES as u32;
                hdr.max_width = MAX_PREVIEW_WIDTH;
                hdr.max_height = MAX_PREVIEW_HEIGHT;

                Ok(Self {
                    shm_name,
                    event_name,
                    mapping,
                    event,
                    base: base as *mut u8,
                })
            }
        }

        #[inline]
        fn header(&self) -> &mut PreviewShmHeader {
            unsafe { &mut *(self.base as *mut PreviewShmHeader) }
        }

        pub fn publish_rgba(&self, width: u32, height: u32, src: &[u8], src_stride: u32) -> bool {
            if width == 0 || height == 0 {
                return false;
            }
            let row_bytes = (width as usize).saturating_mul(4);
            let total_bytes = row_bytes.saturating_mul(height as usize);
            if total_bytes == 0 || total_bytes > SLOT_CAPACITY_BYTES {
                return false;
            }
            let src_stride_usize = src_stride as usize;
            if src_stride_usize < row_bytes {
                return false;
            }
            let needed_src = src_stride_usize
                .saturating_mul((height as usize).saturating_sub(1))
                .saturating_add(row_bytes);
            if src.len() < needed_src {
                return false;
            }

            let hdr = self.header();
            let current = hdr.active_slot.load(Ordering::Relaxed);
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

                hdr.slot_width[slot] = width;
                hdr.slot_height[slot] = height;
                hdr.slot_stride[slot] = row_bytes as u32;
                hdr.width = width;
                hdr.height = height;
                hdr.stride = row_bytes as u32;
                hdr.active_slot.store(slot as u32, Ordering::Release);
                hdr.frame_seq.fetch_add(1, Ordering::Release);
                SetEvent(self.event);
            }
            true
        }

        /// Zero-copy publish: invokes `writer(dst_ptr, row_bytes)` to render
        /// tightly packed RGBA32 pixels directly into the next triple-buffer slot
        /// (e.g. via `sws_scale`), avoiding an intermediate frame buffer + memcpy.
        pub fn publish_rgba_in_place<F>(&self, width: u32, height: u32, writer: F) -> bool
        where
            F: FnOnce(*mut u8, usize) -> bool,
        {
            if width == 0 || height == 0 {
                return false;
            }
            let row_bytes = (width as usize).saturating_mul(4);
            let total_bytes = row_bytes.saturating_mul(height as usize);
            if total_bytes == 0 || total_bytes > SLOT_CAPACITY_BYTES {
                return false;
            }

            let hdr = self.header();
            let current = hdr.active_slot.load(Ordering::Relaxed);
            let slot = next_triple_slot(current);
            let dst_offset = HEADER_SIZE + slot * SLOT_CAPACITY_BYTES;

            unsafe {
                let dst_base = self.base.add(dst_offset);
                if !writer(dst_base, row_bytes) {
                    return false;
                }
                hdr.slot_width[slot] = width;
                hdr.slot_height[slot] = height;
                hdr.slot_stride[slot] = row_bytes as u32;
                hdr.width = width;
                hdr.height = height;
                hdr.stride = row_bytes as u32;
                hdr.active_slot.store(slot as u32, Ordering::Release);
                hdr.frame_seq.fetch_add(1, Ordering::Release);
                SetEvent(self.event);
            }
            true
        }

        pub fn clear(&self) {
            let hdr = self.header();
            hdr.width = 0;
            hdr.height = 0;
            hdr.stride = 0;
            hdr.slot_width = [0; SHM_SLOT_COUNT];
            hdr.slot_height = [0; SHM_SLOT_COUNT];
            hdr.slot_stride = [0; SHM_SLOT_COUNT];
            hdr.frame_seq.store(0, Ordering::Release);
            unsafe {
                SetEvent(self.event);
            }
        }

        pub fn info(&self) -> PreviewShmInfo {
            let hdr = self.header();
            PreviewShmInfo {
                available: true,
                shm_name: self.shm_name.clone(),
                event_name: self.event_name.clone(),
                max_width: MAX_PREVIEW_WIDTH,
                max_height: MAX_PREVIEW_HEIGHT,
                width: hdr.width,
                height: hdr.height,
                frame_seq: hdr.frame_seq.load(Ordering::Acquire),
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

/// Fast multi-threaded BT.709 limited-range NV12 -> RGBA32 converter writing
/// directly into `dst` (tightly packed `width * 4` stride).
pub fn convert_nv12_to_rgba_parallel(
    y_plane: &[u8],
    y_stride: usize,
    uv_plane: &[u8],
    uv_stride: usize,
    width: usize,
    height: usize,
    dst: &mut [u8],
) -> bool {
    let dst_stride = width * 4;
    if width < 2
        || height < 2
        || y_stride < width
        || uv_stride < width
        || dst.len() < dst_stride * height
        || y_plane.len() < y_stride * (height - 1) + width
        || uv_plane.len() < uv_stride * (height / 2 - 1) + (width & !1)
    {
        return false;
    }

    let bands = std::thread::available_parallelism()
        .map(|n| n.get().clamp(1, 4))
        .unwrap_or(2);
    // Align band height to even row count so each band owns complete NV12 2x2 chroma pairs.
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
        let pid = std::process::id();
        let pub_inst = win32::ShmPublisher::create(
            format!(r"Local\AWA_Preview_Test_{pid}"),
            format!(r"Local\AWA_Preview_Test_Evt_{pid}"),
        )
        .expect("create test shm");

        // Publish 4x2 landscape frame with padded stride (24 instead of 16)
        let mut src_padded = vec![0u8; 24 * 2];
        src_padded[0..16].fill(0xAA);
        src_padded[24..40].fill(0xBB);
        assert!(pub_inst.publish_rgba(4, 2, &src_padded, 24));
        assert_eq!(pub_inst.info().frame_seq, 1);

        // Publish 2x4 portrait frame to verify rotation & per-slot dimensions
        let src_portrait = vec![0xCCu8; 2 * 4 * 4];
        assert!(pub_inst.publish_rgba(2, 4, &src_portrait, 8));
        assert_eq!(pub_inst.info().frame_seq, 2);

        // Third publish wraps slot 2 -> 0 on the fourth
        assert!(pub_inst.publish_rgba(2, 4, &src_portrait, 8));
        assert!(pub_inst.publish_rgba(4, 2, &src_padded, 24));
        assert_eq!(pub_inst.info().frame_seq, 4);
    }

    #[test]
    fn nv12_to_rgba_converts_black_and_white_accurately() {
        // 4x2 limited-range white (Y=235, U=128, V=128)
        let y = vec![235u8; 4 * 2];
        let uv = vec![128u8; 4];
        let mut rgba = vec![0u8; 4 * 2 * 4];
        assert!(convert_nv12_to_rgba_parallel(&y, 4, &uv, 4, 4, 2, &mut rgba));
        for px in rgba.chunks_exact(4) {
            assert!(px[0] >= 253 && px[1] >= 253 && px[2] >= 253 && px[3] == 255);
        }

        // 4x2 limited-range black (Y=16, U=128, V=128)
        let y_blk = vec![16u8; 4 * 2];
        assert!(convert_nv12_to_rgba_parallel(&y_blk, 4, &uv, 4, 4, 2, &mut rgba));
        for px in rgba.chunks_exact(4) {
            assert_eq!(px, &[0, 0, 0, 255]);
        }
    }
}
