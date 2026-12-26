// vc_windows.rs — Dual-architecture Virtual Camera backend for AwaCast:
//   - Shared NV12 triple-buffered Win32 Named Shared Memory queue (`AwaCastVideoQueue`)
//     compatible with both `awacast-dshow-vcam.dll` (DirectShow) and `awacast-mf-vcam.dll`
//     (Windows 11 Media Foundation `MFCreateVirtualCamera`).
//   - Zero-copy NV12 planar write path (skips swscale BGR24 conversion on HW/SW NV12 frames).
//   - Automatic Windows 11 detection (Build >= 22000 + MFCreateVirtualCamera) with seamless
//     fallback to DirectShow on Windows 10, plus manual backend selection (`auto`/`mf`/`dshow`).

use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use zune_jpeg::JpegDecoder;

use crate::resources::resource_path;

#[inline]
fn lock_unpoison<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[allow(non_snake_case, non_camel_case_types, clippy::upper_case_acronyms)]
mod win32 {
    use std::ffi::c_void;

    pub type HANDLE = *mut c_void;
    pub type HMODULE = *mut c_void;
    pub type BOOL = i32;
    pub type DWORD = u32;
    pub type LPCWSTR = *const u16;
    pub type LPCSTR = *const i8;

    pub const INVALID_HANDLE_VALUE: HANDLE = -1isize as HANDLE;
    pub const PAGE_READWRITE: DWORD = 0x04;
    pub const FILE_MAP_READ: DWORD = 0x0004;
    pub const FILE_MAP_ALL_ACCESS: DWORD = 0x000F_001F;
    pub const SDDL_REVISION_1: DWORD = 1;
    pub const ERROR_ALREADY_EXISTS: DWORD = 183;
    pub const SE_KERNEL_OBJECT: DWORD = 6;
    pub const OWNER_SECURITY_INFORMATION: DWORD = 0x0000_0001;
    pub const TOKEN_QUERY: DWORD = 0x0008;
    pub const TOKEN_USER_INFO_CLASS: DWORD = 1;
    pub const TOKEN_OWNER_INFO_CLASS: DWORD = 4;

    #[repr(C)]
    pub struct SECURITY_ATTRIBUTES {
        pub nLength: DWORD,
        pub lpSecurityDescriptor: *mut c_void,
        pub bInheritHandle: BOOL,
    }

    #[repr(C)]
    pub struct MEMORY_BASIC_INFORMATION {
        pub BaseAddress: *mut c_void,
        pub AllocationBase: *mut c_void,
        pub AllocationProtect: DWORD,
        #[cfg(target_pointer_width = "64")]
        pub PartitionId: u16,
        pub RegionSize: usize,
        pub State: DWORD,
        pub Protect: DWORD,
        pub Type: DWORD,
    }

    #[repr(C)]
    pub struct SID_AND_ATTRIBUTES {
        pub Sid: *mut c_void,
        pub Attributes: DWORD,
    }

    #[repr(C)]
    pub struct TOKEN_USER {
        pub User: SID_AND_ATTRIBUTES,
    }

    #[repr(C)]
    pub struct TOKEN_OWNER {
        pub Owner: *mut c_void,
    }

    #[repr(C)]
    pub struct OSVERSIONINFOW {
        pub dwOSVersionInfoSize: DWORD,
        pub dwMajorVersion: DWORD,
        pub dwMinorVersion: DWORD,
        pub dwBuildNumber: DWORD,
        pub dwPlatformId: DWORD,
        pub szCSDVersion: [u16; 128],
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub fn CreateFileMappingW(
            hFile: HANDLE,
            lpFileMappingAttributes: *const c_void,
            flProtect: DWORD,
            dwMaximumSizeHigh: DWORD,
            dwMaximumSizeLow: DWORD,
            lpName: LPCWSTR,
        ) -> HANDLE;
        pub fn OpenFileMappingW(
            dwDesiredAccess: DWORD,
            bInheritHandle: BOOL,
            lpName: LPCWSTR,
        ) -> HANDLE;
        pub fn MapViewOfFile(
            hFileMappingObject: HANDLE,
            dwDesiredAccess: DWORD,
            dwFileOffsetHigh: DWORD,
            dwFileOffsetLow: DWORD,
            dwNumberOfBytesToMap: usize,
        ) -> *mut c_void;
        pub fn VirtualQuery(
            lpAddress: *const c_void,
            lpBuffer: *mut MEMORY_BASIC_INFORMATION,
            dwLength: usize,
        ) -> usize;
        pub fn UnmapViewOfFile(lpBaseAddress: *const c_void) -> BOOL;
        pub fn CloseHandle(hObject: HANDLE) -> BOOL;
        pub fn GetCurrentProcess() -> HANDLE;
        pub fn GetLastError() -> DWORD;
        pub fn LocalFree(hMem: *mut c_void) -> *mut c_void;
        pub fn LoadLibraryW(lpLibFileName: LPCWSTR) -> HMODULE;
        pub fn GetModuleHandleW(lpModuleName: LPCWSTR) -> HMODULE;
        pub fn GetProcAddress(hModule: HMODULE, lpProcName: LPCSTR) -> *mut c_void;
        pub fn FreeLibrary(hLibModule: HMODULE) -> BOOL;
        pub fn QueryPerformanceCounter(lpPerformanceCount: *mut i64) -> BOOL;
        pub fn QueryPerformanceFrequency(lpFrequency: *mut i64) -> BOOL;
    }

    #[link(name = "advapi32")]
    unsafe extern "system" {
        pub fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
            StringSecurityDescriptor: LPCWSTR,
            StringSDRevision: DWORD,
            SecurityDescriptor: *mut *mut c_void,
            SecurityDescriptorSize: *mut DWORD,
        ) -> BOOL;
        pub fn GetSecurityInfo(
            handle: HANDLE,
            ObjectType: DWORD,
            SecurityInfo: DWORD,
            ppsidOwner: *mut *mut c_void,
            ppsidGroup: *mut *mut c_void,
            ppDacl: *mut *mut c_void,
            ppSacl: *mut *mut c_void,
            ppSecurityDescriptor: *mut *mut c_void,
        ) -> DWORD;
        pub fn OpenProcessToken(
            ProcessHandle: HANDLE,
            DesiredAccess: DWORD,
            TokenHandle: *mut HANDLE,
        ) -> BOOL;
        pub fn GetTokenInformation(
            TokenHandle: HANDLE,
            TokenInformationClass: DWORD,
            TokenInformation: *mut c_void,
            TokenInformationLength: DWORD,
            ReturnLength: *mut DWORD,
        ) -> BOOL;
        pub fn EqualSid(pSid1: *mut c_void, pSid2: *mut c_void) -> BOOL;
    }
}

fn wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn qpc_frequency() -> i64 {
    static FREQ: OnceLock<i64> = OnceLock::new();
    *FREQ.get_or_init(|| unsafe {
        let mut freq: i64 = 0;
        win32::QueryPerformanceFrequency(&mut freq);
        freq.max(0)
    })
}

fn gettime_100ns() -> u64 {
    let freq = qpc_frequency();
    if freq <= 0 {
        return 0;
    }
    unsafe {
        let mut now: i64 = 0;
        win32::QueryPerformanceCounter(&mut now);
        if now <= 0 {
            return 0;
        }
        ((now as u128) * 10_000_000u128 / (freq as u128)) as u64
    }
}

fn is_windows_11_or_greater() -> bool {
    static IS_WIN11: OnceLock<bool> = OnceLock::new();
    *IS_WIN11.get_or_init(|| unsafe {
        let ntdll_name = wide_null("ntdll.dll");
        let ntdll = win32::GetModuleHandleW(ntdll_name.as_ptr());
        if ntdll.is_null() {
            return false;
        }
        let proc = win32::GetProcAddress(ntdll, c"RtlGetVersion".as_ptr());
        if proc.is_null() {
            return false;
        }
        let rtl_get_version = std::mem::transmute::<
            *mut std::ffi::c_void,
            unsafe extern "system" fn(*mut win32::OSVERSIONINFOW) -> i32,
        >(proc);
        let mut info = std::mem::zeroed::<win32::OSVERSIONINFOW>();
        info.dwOSVersionInfoSize = std::mem::size_of::<win32::OSVERSIONINFOW>() as u32;
        if rtl_get_version(&mut info) != 0 {
            return false;
        }
        info.dwMajorVersion > 10 || (info.dwMajorVersion == 10 && info.dwBuildNumber >= 22000)
    })
}

// ============================================================================
// Shared Memory NV12 Ring Queue Writer (`AwaCastVideoQueue`)
// Binary-compatible with `native/dshow-vcam/shared-memory-queue.c`
// ============================================================================
const VIDEO_QUEUE_NAME: &str = "AwaCastVideoQueue";
const SHARED_QUEUE_STATE_STARTING: u32 = 1;
const SHARED_QUEUE_STATE_READY: u32 = 2;
const SHARED_QUEUE_STATE_STOPPING: u32 = 3;
const FRAME_HEADER_SIZE: usize = 32;

#[repr(C)]
struct QueueHeader {
    write_idx: AtomicU32,
    read_idx: AtomicU32,
    state: AtomicU32,
    offsets: [u32; 3],
    queue_type: u32,
    cx: u32,
    cy: u32,
    interval: u64,
    reserved: [AtomicU32; 8],
}

fn align32(v: usize) -> usize {
    (v + 31) & !31
}

fn align32_u64(v: u64) -> u64 {
    (v + 31) & !31
}

struct VideoQueueWriter {
    handle: win32::HANDLE,
    base: *mut u8,
    cx: u32,
    cy: u32,
    offsets: [usize; 3],
}

unsafe impl Send for VideoQueueWriter {}

// Scoped read-only consumer DACL: full access for SYSTEM/Admins/Interactive User,
// strictly READ-ONLY (GR) for LOCAL SERVICE (Win11 FrameServer), AppContainer (AC),
// and Win11 LPAC sandboxes (S-1-15-2-2). Prevents low-privilege consumers from mutating queue memory.
const VIDEO_QUEUE_SDDL: &str =
    "D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;IU)(A;;GR;;;LS)(A;;GR;;;AC)(A;;GR;;;S-1-15-2-2)";

/// Verifies that an existing kernel Section handle is owned by the current process user SID
/// so restarts can safely reuse a section still held open by OBS/Zoom/FrameServer while
/// rejecting name-squatting by other accounts.
fn is_mapping_owned_by_current_user(handle: win32::HANDLE) -> bool {
    unsafe {
        let mut owner_sid: *mut std::ffi::c_void = ptr::null_mut();
        let mut sd: *mut std::ffi::c_void = ptr::null_mut();
        let rc = win32::GetSecurityInfo(
            handle,
            win32::SE_KERNEL_OBJECT,
            win32::OWNER_SECURITY_INFORMATION,
            &mut owner_sid,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            &mut sd,
        );
        if rc != 0 || owner_sid.is_null() || sd.is_null() {
            if !sd.is_null() {
                win32::LocalFree(sd);
            }
            return false;
        }

        let mut token: win32::HANDLE = ptr::null_mut();
        if win32::OpenProcessToken(
            win32::GetCurrentProcess(),
            win32::TOKEN_QUERY,
            &mut token,
        ) == 0
        {
            win32::LocalFree(sd);
            return false;
        }

        let mut owned = false;

        // 1. Check TokenOwner (for elevated Administrator tokens, newly created kernel objects
        //    are owned by BUILTIN\Administrators rather than TokenUser).
        let mut needed: win32::DWORD = 0;
        win32::GetTokenInformation(
            token,
            win32::TOKEN_OWNER_INFO_CLASS,
            ptr::null_mut(),
            0,
            &mut needed,
        );
        if needed as usize >= std::mem::size_of::<win32::TOKEN_OWNER>() {
            let mut buf = vec![0u8; needed as usize];
            if win32::GetTokenInformation(
                token,
                win32::TOKEN_OWNER_INFO_CLASS,
                buf.as_mut_ptr().cast(),
                needed,
                &mut needed,
            ) != 0
            {
                let to = &*(buf.as_ptr() as *const win32::TOKEN_OWNER);
                if !to.Owner.is_null() && win32::EqualSid(owner_sid, to.Owner) != 0 {
                    owned = true;
                }
            }
        }

        // 2. Also allow matching TokenUser directly (standard user sessions).
        if !owned {
            needed = 0;
            win32::GetTokenInformation(
                token,
                win32::TOKEN_USER_INFO_CLASS,
                ptr::null_mut(),
                0,
                &mut needed,
            );
            if needed as usize >= std::mem::size_of::<win32::TOKEN_USER>() {
                let mut buf = vec![0u8; needed as usize];
                if win32::GetTokenInformation(
                    token,
                    win32::TOKEN_USER_INFO_CLASS,
                    buf.as_mut_ptr().cast(),
                    needed,
                    &mut needed,
                ) != 0
                {
                    let tu = &*(buf.as_ptr() as *const win32::TOKEN_USER);
                    if !tu.User.Sid.is_null() && win32::EqualSid(owner_sid, tu.User.Sid) != 0 {
                        owned = true;
                    }
                }
            }
        }

        win32::CloseHandle(token);
        win32::LocalFree(sd);
        owned
    }
}

impl VideoQueueWriter {
    fn create(cx: u32, cy: u32, interval: u64) -> Result<Self, String> {
        Self::create_named(VIDEO_QUEUE_NAME, cx, cy, interval)
    }

    fn create_named(queue_name: &str, cx: u32, cy: u32, interval: u64) -> Result<Self, String> {
        let cx = align4(cx);
        let cy = align4(cy);
        let frame_size = (cx as u64) * (cy as u64) * 3 / 2;

        let mut size_u64 = align32_u64(std::mem::size_of::<QueueHeader>() as u64);
        let mut offsets = [0usize; 3];
        for off in &mut offsets {
            if size_u64 > 0x7FFF_FFFF {
                return Err(format!("{queue_name} queue size exceeds 2 GiB limit"));
            }
            *off = size_u64 as usize;
            size_u64 = align32_u64(size_u64 + FRAME_HEADER_SIZE as u64 + frame_size);
        }
        if size_u64 > 0x7FFF_FFFF {
            return Err(format!("{queue_name} queue size exceeds 2 GiB limit"));
        }
        let size = size_u64 as usize;

        let name = wide_null(queue_name);
        let sddl_w = wide_null(VIDEO_QUEUE_SDDL);
        unsafe {
            let mut sd_ptr: *mut std::ffi::c_void = ptr::null_mut();
            let mut sa = std::mem::zeroed::<win32::SECURITY_ATTRIBUTES>();
            let psa = if win32::ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl_w.as_ptr(),
                win32::SDDL_REVISION_1,
                &mut sd_ptr,
                ptr::null_mut(),
            ) != 0
                && !sd_ptr.is_null()
            {
                sa.nLength = std::mem::size_of::<win32::SECURITY_ATTRIBUTES>() as u32;
                sa.lpSecurityDescriptor = sd_ptr;
                sa.bInheritHandle = 0;
                &sa as *const win32::SECURITY_ATTRIBUTES
            } else {
                ptr::null()
            };

            let handle = win32::CreateFileMappingW(
                win32::INVALID_HANDLE_VALUE,
                psa.cast(),
                win32::PAGE_READWRITE,
                0,
                size as u32,
                name.as_ptr(),
            );
            let create_err = win32::GetLastError();
            if !sd_ptr.is_null() {
                win32::LocalFree(sd_ptr);
            }
            if handle.is_null() {
                return Err(format!("CreateFileMappingW({queue_name}) failed"));
            }
            // If consumers (OBS/Zoom/FrameServer) kept the section alive across a restart,
            // verify ownership belongs to the current user SID before safely reusing it.
            let reused_existing = create_err == win32::ERROR_ALREADY_EXISTS;
            if reused_existing && !is_mapping_owned_by_current_user(handle) {
                win32::CloseHandle(handle);
                return Err(format!(
                    "{queue_name} already exists and is not owned by the current user"
                ));
            }

            let base = win32::MapViewOfFile(handle, win32::FILE_MAP_ALL_ACCESS, 0, 0, 0) as *mut u8;
            if base.is_null() {
                win32::CloseHandle(handle);
                return Err(format!("MapViewOfFile({queue_name}) failed"));
            }

            // Always verify actual mapped RegionSize >= required queue size before writing.
            let mut mbi = std::mem::zeroed::<win32::MEMORY_BASIC_INFORMATION>();
            let qlen = win32::VirtualQuery(
                base.cast(),
                &mut mbi,
                std::mem::size_of::<win32::MEMORY_BASIC_INFORMATION>(),
            );
            if qlen == 0 || mbi.RegionSize < size {
                win32::UnmapViewOfFile(base.cast());
                win32::CloseHandle(handle);
                return Err(format!(
                    "{queue_name} mapped region too small ({} < {size})",
                    mbi.RegionSize
                ));
            }

            // Transition any existing consumer out of READY before rewriting metadata,
            // using raw-pointer/atomic accesses to avoid overlapping &/&mut references.
            let hdr_ptr = base as *mut QueueHeader;
            (*ptr::addr_of!((*hdr_ptr).state))
                .store(SHARED_QUEUE_STATE_STARTING, Ordering::Release);
            (*ptr::addr_of!((*hdr_ptr).write_idx)).store(0, Ordering::Relaxed);
            (*ptr::addr_of!((*hdr_ptr).read_idx)).store(0, Ordering::Relaxed);
            for slot in &(*ptr::addr_of!((*hdr_ptr).reserved)) {
                slot.store(0, Ordering::Relaxed);
            }
            ptr::write(
                ptr::addr_of_mut!((*hdr_ptr).offsets),
                [offsets[0] as u32, offsets[1] as u32, offsets[2] as u32],
            );
            ptr::write(ptr::addr_of_mut!((*hdr_ptr).queue_type), 0);
            ptr::write(ptr::addr_of_mut!((*hdr_ptr).cx), cx);
            ptr::write(ptr::addr_of_mut!((*hdr_ptr).cy), cy);
            ptr::write(ptr::addr_of_mut!((*hdr_ptr).interval), interval);
            std::sync::atomic::fence(Ordering::Release);
            (*ptr::addr_of!((*hdr_ptr).state))
                .store(SHARED_QUEUE_STATE_STARTING, Ordering::Release);

            Ok(Self {
                handle,
                base,
                cx,
                cy,
                offsets,
            })
        }
    }

    fn header(&self) -> &QueueHeader {
        unsafe { &*(self.base as *const QueueHeader) }
    }

    fn heartbeat(&self) -> u32 {
        self.header().reserved[0].load(Ordering::Acquire)
    }

    /// Zero-copy slot write: invokes `writer(dst_y, dst_uv)` directly on the
    /// next triple-buffer NV12 SHM slot and publishes it with Acquire/Release
    /// ordering only when `writer` returns `true`.
    fn write_nv12_in_place<F>(&mut self, timestamp_100ns: u64, writer: F) -> bool
    where
        F: FnOnce(&mut [u8], &mut [u8]) -> bool,
    {
        let cx = self.cx as usize;
        let cy = self.cy as usize;
        let y_len = cx * cy;
        let uv_len = cx * (cy / 2);

        let hdr = self.header();
        let next_inc = hdr.write_idx.load(Ordering::Acquire).wrapping_add(1);
        let slot = (next_inc as usize) % 3;
        let off = self.offsets[slot];

        let wrote = unsafe {
            let dst_y_ptr = self.base.add(off + FRAME_HEADER_SIZE);
            let dst_y = std::slice::from_raw_parts_mut(dst_y_ptr, y_len);
            let dst_uv = std::slice::from_raw_parts_mut(dst_y_ptr.add(y_len), uv_len);
            if !writer(dst_y, dst_uv) {
                false
            } else {
                let ts_ptr = self.base.add(off) as *mut u64;
                ptr::write_unaligned(ts_ptr, timestamp_100ns);
                true
            }
        };

        if !wrote {
            return false;
        }

        hdr.write_idx.store(next_inc, Ordering::Release);
        std::sync::atomic::fence(Ordering::Release);
        hdr.read_idx.store(next_inc, Ordering::Release);
        hdr.state.store(SHARED_QUEUE_STATE_READY, Ordering::Release);
        true
    }

    fn write_nv12(
        &mut self,
        y: &[u8],
        y_stride: usize,
        uv: &[u8],
        uv_stride: usize,
        timestamp_100ns: u64,
    ) {
        let cx = self.cx as usize;
        let cy = self.cy as usize;
        let uv_h = cy / 2;
        if cx == 0 || cy == 0 || y_stride < cx || uv_stride < cx {
            return;
        }
        let Some(min_y) = y_stride.checked_mul(cy - 1).and_then(|v| v.checked_add(cx)) else {
            return;
        };
        let Some(min_uv) = uv_stride
            .checked_mul(uv_h - 1)
            .and_then(|v| v.checked_add(cx))
        else {
            return;
        };
        if y.len() < min_y || uv.len() < min_uv {
            return;
        }

        self.write_nv12_in_place(timestamp_100ns, |dst_y, dst_uv| {
            if y_stride == cx {
                dst_y.copy_from_slice(&y[..cx * cy]);
            } else {
                for row in 0..cy {
                    let s = row * y_stride;
                    let d = row * cx;
                    dst_y[d..d + cx].copy_from_slice(&y[s..s + cx]);
                }
            }

            if uv_stride == cx {
                dst_uv.copy_from_slice(&uv[..cx * uv_h]);
            } else {
                for row in 0..uv_h {
                    let s = row * uv_stride;
                    let d = row * cx;
                    dst_uv[d..d + cx].copy_from_slice(&uv[s..s + cx]);
                }
            }
            true
        });
    }

    /// Writes a solid limited-range black NV12 standby frame (Y=16, UV=128)
    /// directly into the next SHM slot with zero heap allocations and zero
    /// intermediate buffer copies.
    fn write_standby(&mut self) {
        self.write_nv12_in_place(gettime_100ns(), |dst_y, dst_uv| {
            dst_y.fill(16u8);
            dst_uv.fill(128u8);
            true
        });
    }
}

impl Drop for VideoQueueWriter {
    fn drop(&mut self) {
        unsafe {
            self.header()
                .state
                .store(SHARED_QUEUE_STATE_STOPPING, Ordering::Release);
            win32::UnmapViewOfFile(self.base.cast());
            win32::CloseHandle(self.handle);
        }
    }
}

// ============================================================================
// Dynamic Windows 11 Media Foundation Virtual Camera Bridge (`awacast-mf-vcam.dll`)
// ============================================================================
struct MfVcamLib {
    module: win32::HMODULE,
    is_supported_fn: unsafe extern "C" fn() -> i32,
    start_fn: unsafe extern "C" fn(*const u16) -> i32,
    stop_fn: unsafe extern "C" fn(),
    started: bool,
}

unsafe impl Send for MfVcamLib {}

impl MfVcamLib {
    fn load() -> Option<Self> {
        let dll_path = resource_path("awacast-mf-vcam.dll");
        if !dll_path.is_file() {
            return None;
        }
        let wpath = wide_null(&dll_path.to_string_lossy());
        unsafe {
            let module = win32::LoadLibraryW(wpath.as_ptr());
            if module.is_null() {
                return None;
            }
            let p_sup = win32::GetProcAddress(module, c"awacast_mf_vcam_is_supported".as_ptr());
            let p_start = win32::GetProcAddress(module, c"awacast_mf_vcam_start".as_ptr());
            let p_stop = win32::GetProcAddress(module, c"awacast_mf_vcam_stop".as_ptr());
            if p_sup.is_null() || p_start.is_null() || p_stop.is_null() {
                win32::FreeLibrary(module);
                return None;
            }
            Some(Self {
                module,
                is_supported_fn: std::mem::transmute::<
                    *mut std::ffi::c_void,
                    unsafe extern "C" fn() -> i32,
                >(p_sup),
                start_fn: std::mem::transmute::<
                    *mut std::ffi::c_void,
                    unsafe extern "C" fn(*const u16) -> i32,
                >(p_start),
                stop_fn: std::mem::transmute::<*mut std::ffi::c_void, unsafe extern "C" fn()>(
                    p_stop,
                ),
                started: false,
            })
        }
    }

    fn is_supported(&self) -> bool {
        unsafe { (self.is_supported_fn)() != 0 }
    }

    fn start(&mut self, friendly_name: &str) -> Result<(), String> {
        let wname = wide_null(friendly_name);
        let hr = unsafe { (self.start_fn)(wname.as_ptr()) };
        if hr == 0 {
            self.started = true;
            Ok(())
        } else {
            Err(format!("MFCreateVirtualCamera failed (hr=0x{:08X})", hr as u32))
        }
    }

    fn stop(&mut self) {
        if self.started {
            self.started = false;
            unsafe { (self.stop_fn)() };
        }
    }
}

impl Drop for MfVcamLib {
    fn drop(&mut self) {
        // Only invoke `awacast_mf_vcam_stop` when this handle actually started
        // the MF virtual camera, so probing `is_supported()` can never tear down
        // an already-running virtual camera instance.
        self.stop();
        unsafe {
            win32::FreeLibrary(self.module);
        }
    }
}

// ============================================================================
// Bounded Frame Buffer Recycling Pool (Zero Steady-State Allocations)
// ============================================================================
const MAX_POOLED_BUFFERS: usize = 6;
const MIN_POOLED_BUF_BYTES: usize = 4096;
const MAX_POOLED_BUF_BYTES: usize = 32 * 1024 * 1024;

struct FrameBufferPool {
    active: AtomicBool,
    buffers: Mutex<Vec<Vec<u8>>>,
}

impl FrameBufferPool {
    const fn new() -> Self {
        Self {
            active: AtomicBool::new(false),
            buffers: Mutex::new(Vec::new()),
        }
    }

    fn take(&self, min_capacity: usize) -> Vec<u8> {
        self.active.store(true, Ordering::Release);
        let max_acceptable = min_capacity.saturating_mul(4).max(65_536);
        let reused = {
            let mut pool = lock_unpoison(&self.buffers);
            let best_idx = pool
                .iter()
                .enumerate()
                .filter(|(_, b)| b.capacity() >= min_capacity && b.capacity() <= max_acceptable)
                .min_by_key(|(_, b)| b.capacity())
                .map(|(idx, _)| idx);
            best_idx.map(|idx| pool.swap_remove(idx))
        };
        if let Some(mut buf) = reused {
            buf.clear();
            buf
        } else {
            Vec::with_capacity(min_capacity)
        }
    }

    fn recycle(&self, mut buf: Vec<u8>) {
        if !self.active.load(Ordering::Acquire) {
            return;
        }
        let cap = buf.capacity();
        if !(MIN_POOLED_BUF_BYTES..=MAX_POOLED_BUF_BYTES).contains(&cap) {
            return;
        }
        buf.clear();
        let excess = {
            let mut pool = lock_unpoison(&self.buffers);
            if pool.len() < MAX_POOLED_BUFFERS {
                pool.push(buf);
                None
            } else {
                Some(buf)
            }
        };
        // Drop any rejected buffer outside the pool mutex.
        drop(excess);
    }

    fn clear(&self) {
        self.active.store(false, Ordering::Release);
        let drained = std::mem::take(&mut *lock_unpoison(&self.buffers));
        drop(drained);
    }
}

static FRAME_BUFFER_POOL: FrameBufferPool = FrameBufferPool::new();

fn recycle_incoming_frame(frame: IncomingFrame) {
    match frame {
        IncomingFrame::Nv12 { y, uv, .. } => {
            FRAME_BUFFER_POOL.recycle(y);
            FRAME_BUFFER_POOL.recycle(uv);
        }
        IncomingFrame::RawBgr { data, .. } => {
            FRAME_BUFFER_POOL.recycle(data);
        }
        IncomingFrame::Jpeg(jpeg) => {
            FRAME_BUFFER_POOL.recycle(jpeg);
        }
    }
}

/// Checks out a reusable byte buffer with at least `min_capacity` capacity
/// from the virtual-camera frame pool (len == 0).
pub fn take_pooled_buffer(min_capacity: usize) -> Vec<u8> {
    FRAME_BUFFER_POOL.take(min_capacity)
}

/// Returns a byte buffer to the virtual-camera frame pool for reuse.
pub fn recycle_buffer(buf: Vec<u8>) {
    FRAME_BUFFER_POOL.active.store(true, Ordering::Release);
    FRAME_BUFFER_POOL.recycle(buf);
}

/// Pooled zero-allocation steady-state helper for pushing NV12 planes into the
/// virtual camera worker. Tightly packs padded FFmpeg strides (`linesize > width`)
/// and crops odd or non-4-aligned dimensions cleanly onto 4-pixel (even chroma
/// pair) boundaries so recycled buffers match `VideoQueueWriter`'s SHM layout 1:1.
pub fn push_nv12_planes(
    y: &[u8],
    y_stride: u32,
    uv: &[u8],
    uv_stride: u32,
    width: u32,
    height: u32,
) {
    if !(4..=16384).contains(&width) || !(4..=16384).contains(&height) {
        return;
    }
    let w = width as usize;
    let h = height as usize;
    let even_w = w & !1;
    let src_uv_h = h / 2;
    let ys = y_stride as usize;
    let uvs = uv_stride as usize;
    if src_uv_h == 0 || ys < w || uvs < even_w {
        return;
    }
    let Some(min_y) = ys.checked_mul(h - 1).and_then(|v| v.checked_add(w)) else {
        return;
    };
    let Some(min_uv) = uvs
        .checked_mul(src_uv_h - 1)
        .and_then(|v| v.checked_add(even_w))
    else {
        return;
    };
    if y.len() < min_y || uv.len() < min_uv {
        return;
    }

    // Align destination window to multiples of 4 (always even) so UV `(U, V)`
    // chroma pairs are never split on odd widths, right/bottom padding bytes
    // never bleed as green edges, and downstream `write_nv12` hits its single
    // contiguous `copy_from_slice` path.
    let aw = align4(width) as usize;
    let ah = align4(height) as usize;
    let uv_h = ah / 2;

    let mut y_buf = take_pooled_buffer(aw * ah);
    if ys == aw {
        y_buf.extend_from_slice(&y[..aw * ah]);
    } else {
        for row in 0..ah {
            let off = row * ys;
            y_buf.extend_from_slice(&y[off..off + aw]);
        }
    }

    let mut uv_buf = take_pooled_buffer(aw * uv_h);
    if uvs == aw {
        uv_buf.extend_from_slice(&uv[..aw * uv_h]);
    } else {
        for row in 0..uv_h {
            let off = row * uvs;
            uv_buf.extend_from_slice(&uv[off..off + aw]);
        }
    }

    push_frame(IncomingFrame::Nv12 {
        y: y_buf,
        uv: uv_buf,
        y_stride: aw as u32,
        uv_stride: aw as u32,
        width: aw as u32,
        height: ah as u32,
    });
}

/// Pooled zero-allocation steady-state helper for pushing tightly packed BGR24
/// frames into the virtual camera worker.
pub fn push_raw_bgr_slice(data: &[u8], width: u32, height: u32) {
    let Some(needed) = (width as usize)
        .checked_mul(height as usize)
        .and_then(|v| v.checked_mul(3))
    else {
        return;
    };
    if needed == 0 || data.len() < needed {
        return;
    }
    let mut buf = take_pooled_buffer(needed);
    buf.extend_from_slice(&data[..needed]);
    push_frame(IncomingFrame::RawBgr {
        data: buf,
        width,
        height,
    });
}

/// Pooled helper for pushing encoded JPEG bytes into the virtual camera worker.
pub fn push_jpeg_slice(jpeg: &[u8]) {
    if jpeg.is_empty() {
        return;
    }
    let mut buf = take_pooled_buffer(jpeg.len());
    buf.extend_from_slice(jpeg);
    push_frame(IncomingFrame::Jpeg(buf));
}

// ============================================================================
// Public Virtual Camera State & Backend Selection
// ============================================================================
const BACKEND_MODE_AUTO: u8 = 0;
const BACKEND_MODE_MF: u8 = 1;
const BACKEND_MODE_DSHOW: u8 = 2;

static BACKEND_MODE: AtomicU8 = AtomicU8::new(BACKEND_MODE_AUTO);
static ACTIVE_BACKEND_IS_MF: AtomicBool = AtomicBool::new(false);

static CAM_RUNNING: AtomicBool = AtomicBool::new(false);
static CAM_WANTED: AtomicBool = AtomicBool::new(false);
static CAM_ACTIVE: AtomicBool = AtomicBool::new(false);
static CAM_CLIENT_CONNECTED: AtomicBool = AtomicBool::new(false);
static CAM_CLIENT_RAW: AtomicBool = AtomicBool::new(false);
static CAM_THREAD: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);
static CAM_LIFECYCLE: Mutex<()> = Mutex::new(());
static CAM_CREATE_ERROR: Mutex<Option<String>> = Mutex::new(None);

#[derive(Clone, Copy, PartialEq)]
struct CamConfig {
    width: u32,
    height: u32,
    rotation: u32,
    fps_tenths: u32,
}
static ACTIVE_CAM_CONFIG: Mutex<Option<CamConfig>> = Mutex::new(None);

static VC_CONDVAR_WAKEUP: AtomicBool = AtomicBool::new(true);
static VC_HANDOFF_MS_BITS: AtomicU32 = AtomicU32::new(0);
static VC_DROPPED_OVERWRITES: AtomicU64 = AtomicU64::new(0);

const REAL_FRAME_STALE_AFTER: Duration = Duration::from_secs(2);
const CONSUMER_HOLD: Duration = Duration::from_secs(3);

fn align4(value: u32) -> u32 {
    (value.clamp(4, 16384) / 4) * 4
}

pub fn win11_mf_supported() -> bool {
    static MF_SUPPORTED: OnceLock<bool> = OnceLock::new();
    *MF_SUPPORTED.get_or_init(|| {
        if !is_windows_11_or_greater() {
            return false;
        }
        MfVcamLib::load().map(|l| l.is_supported()).unwrap_or(false)
    })
}

pub fn backend_mode_str() -> &'static str {
    match BACKEND_MODE.load(Ordering::Acquire) {
        BACKEND_MODE_MF => "mf",
        BACKEND_MODE_DSHOW => "dshow",
        _ => "auto",
    }
}

pub fn set_backend_mode(mode: &str) {
    let v = match mode.to_ascii_lowercase().as_str() {
        "mf" | "media_foundation" | "win11" => BACKEND_MODE_MF,
        "dshow" | "directshow" => BACKEND_MODE_DSHOW,
        _ => BACKEND_MODE_AUTO,
    };
    let prev = BACKEND_MODE.swap(v, Ordering::AcqRel);
    if prev != v && CAM_WANTED.load(Ordering::Acquire) {
        let cfg_opt = *lock_unpoison(&ACTIVE_CAM_CONFIG);
        if let Some(cfg) = cfg_opt {
            init_cam(
                false,
                cfg.height,
                cfg.width,
                Some(cfg.rotation),
                Some(cfg.fps_tenths as f32 / 10.0),
            );
            init_cam(
                true,
                cfg.height,
                cfg.width,
                Some(cfg.rotation),
                Some(cfg.fps_tenths as f32 / 10.0),
            );
        }
    }
}

#[derive(serde::Serialize)]
pub struct CamStatus {
    running: bool,
    connected: bool,
    width: u32,
    height: u32,
    rotation: u32,
    fps: f32,
    backend: &'static str,
    backend_mode: &'static str,
    win11_mf_supported: bool,
    error: Option<String>,
}

pub fn cam_status() -> CamStatus {
    let config = *lock_unpoison(&ACTIVE_CAM_CONFIG);
    let mf_supported = win11_mf_supported();
    let running = CAM_RUNNING.load(Ordering::Acquire);
    let active_backend = if running {
        if ACTIVE_BACKEND_IS_MF.load(Ordering::Acquire) {
            "mf"
        } else {
            "dshow"
        }
    } else if BACKEND_MODE.load(Ordering::Acquire) == BACKEND_MODE_DSHOW {
        "dshow"
    } else if mf_supported {
        "mf"
    } else {
        "dshow"
    };
    CamStatus {
        running,
        connected: CAM_CLIENT_RAW.load(Ordering::Acquire),
        width: config.map_or(0, |c| c.width),
        height: config.map_or(0, |c| c.height),
        rotation: config.map_or(0, |c| c.rotation),
        fps: config.map_or(0.0, |c| c.fps_tenths as f32 / 10.0),
        backend: active_backend,
        backend_mode: backend_mode_str(),
        win11_mf_supported: mf_supported,
        error: lock_unpoison(&CAM_CREATE_ERROR).clone(),
    }
}

pub enum IncomingFrame {
    Jpeg(Vec<u8>),
    Nv12 {
        y: Vec<u8>,
        uv: Vec<u8>,
        y_stride: u32,
        uv_stride: u32,
        width: u32,
        height: u32,
    },
    RawBgr {
        data: Vec<u8>,
        width: u32,
        height: u32,
    },
}

struct StampedFrame {
    frame: IncomingFrame,
    pushed_at: Instant,
}

static LATEST_FRAME: Mutex<Option<StampedFrame>> = Mutex::new(None);
static FRAME_READY_CV: Condvar = Condvar::new();

pub fn set_condvar_wakeup(enabled: bool) {
    VC_CONDVAR_WAKEUP.store(enabled, Ordering::Release);
    FRAME_READY_CV.notify_all();
}

pub fn vc_handoff_ms() -> f32 {
    f32::from_bits(VC_HANDOFF_MS_BITS.load(Ordering::Relaxed))
}

pub fn vc_dropped_overwrites() -> u64 {
    VC_DROPPED_OVERWRITES.load(Ordering::Relaxed)
}

pub fn reset_vc_latency_stats() {
    VC_HANDOFF_MS_BITS.store(0, Ordering::Relaxed);
    VC_DROPPED_OVERWRITES.store(0, Ordering::Relaxed);
}

pub fn is_cam_running() -> bool {
    CAM_RUNNING.load(Ordering::Acquire)
}

pub fn is_cam_active() -> bool {
    CAM_ACTIVE.load(Ordering::Acquire)
}

pub fn set_cam_active(active: bool) {
    CAM_ACTIVE.store(active, Ordering::Release);
    let dropped = if !active {
        lock_unpoison(&LATEST_FRAME).take()
    } else {
        None
    };
    FRAME_READY_CV.notify_one();
    // Recycle/drop replaced frame buffers outside `LATEST_FRAME` lock.
    if let Some(old) = dropped {
        recycle_incoming_frame(old.frame);
    }
}

pub fn cam_client_connected() -> bool {
    CAM_RUNNING.load(Ordering::Acquire)
}

pub fn push_frame(frame: IncomingFrame) {
    let stamped = StampedFrame {
        frame,
        pushed_at: Instant::now(),
    };
    let replaced = {
        let mut slot = lock_unpoison(&LATEST_FRAME);
        slot.replace(stamped)
    };
    if replaced.is_some() {
        VC_DROPPED_OVERWRITES.fetch_add(1, Ordering::Relaxed);
    }
    if VC_CONDVAR_WAKEUP.load(Ordering::Acquire) {
        FRAME_READY_CV.notify_one();
    }
    // Recycle/deallocate overwritten frame buffers outside the mutex so
    // large OS `VirtualFree` calls never block the vcam worker wakeup.
    if let Some(old) = replaced {
        recycle_incoming_frame(old.frame);
    }
}

/// Branchless, zero-allocation RGB24/BGR24 -> BT.601 limited-range NV12
/// converter writing directly into caller-provided `dst_y` and `dst_uv` planes
/// (e.g. mapped SHM slot slices). Supports arbitrary `src_stride >= width * 3`
/// so cropped non-4-aligned JPEG frames require zero intermediate copies.
fn rgb_or_bgr_to_nv12_into<const IS_BGR: bool>(
    src: &[u8],
    src_stride: usize,
    width: usize,
    height: usize,
    dst_y: &mut [u8],
    dst_uv: &mut [u8],
) -> bool {
    if width < 2 || height < 2 || (width & 1) != 0 || (height & 1) != 0 {
        return false;
    }
    let Some(row_bytes) = width.checked_mul(3) else {
        return false;
    };
    if src_stride < row_bytes {
        return false;
    }
    let Some(min_src) = src_stride
        .checked_mul(height - 1)
        .and_then(|v| v.checked_add(row_bytes))
    else {
        return false;
    };
    let Some(y_size) = width.checked_mul(height) else {
        return false;
    };
    let uv_h = height / 2;
    let uv_size = width * uv_h;
    if src.len() < min_src || dst_y.len() < y_size || dst_uv.len() < uv_size {
        return false;
    }

    for row_pair in 0..uv_h {
        let even_row = row_pair * 2;
        let odd_row = even_row + 1;

        let src_even = &src[even_row * src_stride..even_row * src_stride + row_bytes];
        let y_even = &mut dst_y[even_row * width..(even_row + 1) * width];
        let uv_row = &mut dst_uv[row_pair * width..(row_pair + 1) * width];

        let mut col = 0usize;
        let mut p = 0usize;
        while col < width {
            let (r0, g0, b0) = if IS_BGR {
                (src_even[p + 2] as i32, src_even[p + 1] as i32, src_even[p] as i32)
            } else {
                (src_even[p] as i32, src_even[p + 1] as i32, src_even[p + 2] as i32)
            };
            y_even[col] = (((66 * r0 + 129 * g0 + 25 * b0 + 128) >> 8) + 16).clamp(0, 255) as u8;
            let u = ((-38 * r0 - 74 * g0 + 112 * b0 + 128) >> 8) + 128;
            let v = ((112 * r0 - 94 * g0 - 18 * b0 + 128) >> 8) + 128;
            uv_row[col] = u.clamp(0, 255) as u8;
            uv_row[col + 1] = v.clamp(0, 255) as u8;

            let p1 = p + 3;
            let (r1, g1, b1) = if IS_BGR {
                (src_even[p1 + 2] as i32, src_even[p1 + 1] as i32, src_even[p1] as i32)
            } else {
                (src_even[p1] as i32, src_even[p1 + 1] as i32, src_even[p1 + 2] as i32)
            };
            y_even[col + 1] =
                (((66 * r1 + 129 * g1 + 25 * b1 + 128) >> 8) + 16).clamp(0, 255) as u8;

            col += 2;
            p += 6;
        }

        let src_odd = &src[odd_row * src_stride..odd_row * src_stride + row_bytes];
        let y_odd = &mut dst_y[odd_row * width..(odd_row + 1) * width];
        let mut col = 0usize;
        let mut p = 0usize;
        while col < width {
            let (r, g, b) = if IS_BGR {
                (src_odd[p + 2] as i32, src_odd[p + 1] as i32, src_odd[p] as i32)
            } else {
                (src_odd[p] as i32, src_odd[p + 1] as i32, src_odd[p + 2] as i32)
            };
            y_odd[col] = (((66 * r + 129 * g + 25 * b + 128) >> 8) + 16).clamp(0, 255) as u8;
            col += 1;
            p += 3;
        }
    }

    true
}

/// Decodes a JPEG into a reusable RGB scratch buffer (zero steady-state
/// allocations) and returns `(aligned_w, aligned_h, src_stride)`.
fn decode_jpeg_into_scratch(jpeg: &[u8], rgb_scratch: &mut Vec<u8>) -> Option<(u32, u32, usize)> {
    let mut decoder = JpegDecoder::new(jpeg);
    decoder.decode_headers().ok()?;
    let info = decoder.info()?;
    let out_size = decoder.output_buffer_size()?;
    let src_w = info.width as usize;
    let src_h = info.height as usize;
    if src_w < 4 || src_h < 4 {
        return None;
    }
    let min_rgb = src_w.checked_mul(src_h)?.checked_mul(3)?;
    if out_size < min_rgb || out_size > 128 * 1024 * 1024 {
        return None;
    }
    if rgb_scratch.len() < out_size {
        rgb_scratch.resize(out_size, 0);
    }
    decoder.decode_into(&mut rgb_scratch[..out_size]).ok()?;
    let w = align4(info.width as u32);
    let h = align4(info.height as u32);
    if (w as usize) > src_w || (h as usize) > src_h {
        return None;
    }
    Some((w, h, src_w * 3))
}

pub fn init_cam(
    on: bool,
    height: u32,
    width: u32,
    rotation: Option<u32>,
    fps: Option<f32>,
) {
    let _guard = lock_unpoison(&CAM_LIFECYCLE);
    let width = align4(width);
    let height = align4(height);
    let rotation = rotation.unwrap_or(0) % 360;
    let fps_val = fps.unwrap_or(30.0).clamp(5.0, 120.0);
    let fps_tenths = (fps_val * 10.0).round() as u32;
    let new_cfg = CamConfig {
        width,
        height,
        rotation,
        fps_tenths,
    };

    if !on {
        CAM_WANTED.store(false, Ordering::Release);
        CAM_RUNNING.store(false, Ordering::Release);
        FRAME_READY_CV.notify_all();
        // Always drop `CAM_THREAD` mutex BEFORE blocking on `handle.join()`.
        let old_handle = lock_unpoison(&CAM_THREAD).take();
        if let Some(handle) = old_handle {
            let _ = handle.join();
        }
        *lock_unpoison(&ACTIVE_CAM_CONFIG) = None;
        let stale = lock_unpoison(&LATEST_FRAME).take();
        drop(stale);
        FRAME_BUFFER_POOL.clear();
        CAM_CLIENT_CONNECTED.store(false, Ordering::Release);
        CAM_CLIENT_RAW.store(false, Ordering::Release);
        ACTIVE_BACKEND_IS_MF.store(false, Ordering::Release);
        return;
    }

    let same_cfg = *lock_unpoison(&ACTIVE_CAM_CONFIG) == Some(new_cfg);
    if same_cfg && CAM_RUNNING.load(Ordering::Acquire) {
        return;
    }

    CAM_RUNNING.store(false, Ordering::Release);
    FRAME_READY_CV.notify_all();
    let old_handle = lock_unpoison(&CAM_THREAD).take();
    if let Some(handle) = old_handle {
        let _ = handle.join();
    }

    CAM_WANTED.store(true, Ordering::Release);
    // Set CAM_RUNNING *before* spawning under `CAM_LIFECYCLE` so a rapid
    // `init_cam(false)` can never race ahead of the worker thread and get
    // overwritten back to `true` (which would deadlock `handle.join()`).
    CAM_RUNNING.store(true, Ordering::Release);
    *lock_unpoison(&ACTIVE_CAM_CONFIG) = Some(new_cfg);
    *lock_unpoison(&CAM_CREATE_ERROR) = None;

    let interval_100ns = (10_000_000.0 / (fps_val as f64)).round() as u64;
    match thread::Builder::new()
        .name("awacast-vcam".into())
        .spawn(move || run_vcam_worker(width, height, interval_100ns))
    {
        Ok(handle) => {
            *lock_unpoison(&CAM_THREAD) = Some(handle);
        }
        Err(err) => {
            CAM_WANTED.store(false, Ordering::Release);
            CAM_RUNNING.store(false, Ordering::Release);
            *lock_unpoison(&CAM_CREATE_ERROR) = Some(format!("failed to spawn vcam thread: {err}"));
        }
    }
}

fn ensure_writer_dimensions(
    queue_name: &str,
    writer: &mut Option<VideoQueueWriter>,
    target_w: u32,
    target_h: u32,
    interval_100ns: u64,
    last_hb: &mut u32,
) -> Result<(), String> {
    let need_recreate = writer
        .as_ref()
        .map(|w| target_w != w.cx || target_h != w.cy)
        .unwrap_or(true);
    if need_recreate {
        *writer = None;
        let nw = VideoQueueWriter::create_named(queue_name, target_w, target_h, interval_100ns)?;
        *last_hb = nw.heartbeat();
        *writer = Some(nw);
    }
    Ok(())
}

fn run_vcam_worker(init_w: u32, init_h: u32, interval_100ns: u64) {
    run_vcam_worker_with_queue(VIDEO_QUEUE_NAME, init_w, init_h, interval_100ns);
}

fn run_vcam_worker_with_queue(queue_name: &str, init_w: u32, init_h: u32, interval_100ns: u64) {
    if !CAM_RUNNING.load(Ordering::Acquire) || !CAM_WANTED.load(Ordering::Acquire) {
        CAM_RUNNING.store(false, Ordering::Release);
        return;
    }

    let mut writer: Option<VideoQueueWriter> =
        match VideoQueueWriter::create_named(queue_name, init_w, init_h, interval_100ns) {
            Ok(w) => Some(w),
            Err(e) => {
                *lock_unpoison(&CAM_CREATE_ERROR) = Some(e);
                CAM_RUNNING.store(false, Ordering::Release);
                return;
            }
        };
    if let Some(w_mut) = writer.as_mut() {
        w_mut.write_standby();
    }

    if !CAM_RUNNING.load(Ordering::Acquire) || !CAM_WANTED.load(Ordering::Acquire) {
        CAM_RUNNING.store(false, Ordering::Release);
        drop(writer);
        return;
    }

    let mode = BACKEND_MODE.load(Ordering::Acquire);
    let want_mf = queue_name == VIDEO_QUEUE_NAME
        && (mode == BACKEND_MODE_MF || (mode == BACKEND_MODE_AUTO && is_windows_11_or_greater()));
    let mut mf_lib: Option<MfVcamLib> = None;
    if want_mf {
        if let Some(mut lib) = MfVcamLib::load() {
            if lib.is_supported() {
                match lib.start("AwaCast Virtual Camera") {
                    Ok(()) => {
                        ACTIVE_BACKEND_IS_MF.store(true, Ordering::Release);
                        mf_lib = Some(lib);
                        println!("vcam: started Windows 11 Media Foundation virtual camera (NV12)");
                    }
                    Err(err) => {
                        println!(
                            "vcam: MF virtual camera start failed ({err}) — falling back to DirectShow"
                        );
                        ACTIVE_BACKEND_IS_MF.store(false, Ordering::Release);
                    }
                }
            } else {
                ACTIVE_BACKEND_IS_MF.store(false, Ordering::Release);
            }
        } else {
            ACTIVE_BACKEND_IS_MF.store(false, Ordering::Release);
        }
    } else {
        ACTIVE_BACKEND_IS_MF.store(false, Ordering::Release);
    }

    let mut last_hb = writer.as_ref().map_or(0, VideoQueueWriter::heartbeat);
    let mut last_hb_change = Instant::now() - CONSUMER_HOLD;
    let mut last_real_frame = Instant::now() - REAL_FRAME_STALE_AFTER;
    let mut jpeg_rgb_scratch: Vec<u8> = Vec::new();

    while CAM_RUNNING.load(Ordering::Acquire) && CAM_WANTED.load(Ordering::Acquire) {
        let item = {
            let mut slot = lock_unpoison(&LATEST_FRAME);
            if slot.is_none() {
                if !CAM_RUNNING.load(Ordering::Acquire) || !CAM_WANTED.load(Ordering::Acquire) {
                    break;
                }
                if VC_CONDVAR_WAKEUP.load(Ordering::Acquire) {
                    let (g, _) = FRAME_READY_CV
                        .wait_timeout(slot, Duration::from_millis(33))
                        .unwrap_or_else(|e| e.into_inner());
                    slot = g;
                } else {
                    drop(slot);
                    thread::sleep(Duration::from_millis(5));
                    slot = lock_unpoison(&LATEST_FRAME);
                }
            }
            slot.take()
        };

        let Some(w_ref) = writer.as_ref() else { break };
        let cur_hb = w_ref.heartbeat();
        if cur_hb != last_hb {
            last_hb = cur_hb;
            last_hb_change = Instant::now();
        }
        let connected = last_hb_change.elapsed() <= CONSUMER_HOLD;
        CAM_CLIENT_RAW.store(connected, Ordering::Release);
        CAM_CLIENT_CONNECTED.store(connected, Ordering::Release);

        if let Some(stamped) = item {
            let handoff_ms = stamped.pushed_at.elapsed().as_secs_f32() * 1000.0;
            VC_HANDOFF_MS_BITS.store(handoff_ms.to_bits(), Ordering::Relaxed);

            match stamped.frame {
                IncomingFrame::Nv12 {
                    y,
                    uv,
                    y_stride,
                    uv_stride,
                    width,
                    height,
                } => {
                    let aw = align4(width);
                    let ah = align4(height);
                    if aw >= 16 && ah >= 16 {
                        if let Err(e) = ensure_writer_dimensions(
                            queue_name,
                            &mut writer,
                            aw,
                            ah,
                            interval_100ns,
                            &mut last_hb,
                        ) {
                            *lock_unpoison(&CAM_CREATE_ERROR) = Some(e);
                            FRAME_BUFFER_POOL.recycle(y);
                            FRAME_BUFFER_POOL.recycle(uv);
                            break;
                        }
                        if let Some(w_mut) = writer.as_mut() {
                            w_mut.write_nv12(
                                &y,
                                y_stride as usize,
                                &uv,
                                uv_stride as usize,
                                gettime_100ns(),
                            );
                            last_real_frame = Instant::now();
                        }
                    }
                    FRAME_BUFFER_POOL.recycle(y);
                    FRAME_BUFFER_POOL.recycle(uv);
                }
                IncomingFrame::Jpeg(jpeg) => {
                    if let Some((w, h, src_stride)) =
                        decode_jpeg_into_scratch(&jpeg, &mut jpeg_rgb_scratch)
                    {
                        if let Err(e) = ensure_writer_dimensions(
                            queue_name,
                            &mut writer,
                            w,
                            h,
                            interval_100ns,
                            &mut last_hb,
                        ) {
                            *lock_unpoison(&CAM_CREATE_ERROR) = Some(e);
                            FRAME_BUFFER_POOL.recycle(jpeg);
                            break;
                        }
                        if let Some(w_mut) = writer.as_mut() {
                            let rgb = &jpeg_rgb_scratch;
                            if w_mut.write_nv12_in_place(gettime_100ns(), |dst_y, dst_uv| {
                                rgb_or_bgr_to_nv12_into::<false>(
                                    rgb,
                                    src_stride,
                                    w as usize,
                                    h as usize,
                                    dst_y,
                                    dst_uv,
                                )
                            }) {
                                last_real_frame = Instant::now();
                            }
                        }
                    }
                    FRAME_BUFFER_POOL.recycle(jpeg);
                }
                IncomingFrame::RawBgr {
                    data,
                    width,
                    height,
                } => {
                    let aw = align4(width);
                    let ah = align4(height);
                    let min_bgr = (aw as usize).saturating_mul(ah as usize).saturating_mul(3);
                    if aw >= 16 && ah >= 16 && data.len() >= min_bgr {
                        if let Err(e) = ensure_writer_dimensions(
                            queue_name,
                            &mut writer,
                            aw,
                            ah,
                            interval_100ns,
                            &mut last_hb,
                        ) {
                            *lock_unpoison(&CAM_CREATE_ERROR) = Some(e);
                            FRAME_BUFFER_POOL.recycle(data);
                            break;
                        }
                        if let Some(w_mut) = writer.as_mut() {
                            let bgr_stride = (aw as usize) * 3;
                            if w_mut.write_nv12_in_place(gettime_100ns(), |dst_y, dst_uv| {
                                rgb_or_bgr_to_nv12_into::<true>(
                                    &data,
                                    bgr_stride,
                                    aw as usize,
                                    ah as usize,
                                    dst_y,
                                    dst_uv,
                                )
                            }) {
                                last_real_frame = Instant::now();
                            }
                        }
                    }
                    FRAME_BUFFER_POOL.recycle(data);
                }
            }
        } else if last_real_frame.elapsed() > REAL_FRAME_STALE_AFTER
            && let Some(w_mut) = writer.as_mut()
        {
            w_mut.write_standby();
        }
    }

    CAM_RUNNING.store(false, Ordering::Release);
    drop(mf_lib);
    drop(writer);
    ACTIVE_BACKEND_IS_MF.store(false, Ordering::Release);
    CAM_CLIENT_RAW.store(false, Ordering::Release);
    CAM_CLIENT_CONNECTED.store(false, Ordering::Release);
}

#[cfg(test)]
pub(crate) static VCAM_TEST_SERIAL_LOCK: Mutex<()> = Mutex::new(());

#[cfg(test)]
pub(crate) fn test_unique_queue_name() -> String {
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    format!("AwaCastVideoQueueTest_{}_{}", std::process::id(), seq)
}

#[cfg(test)]
pub(crate) struct IsolatedVcamWorkerGuard {
    handle: Option<JoinHandle<()>>,
}

#[cfg(test)]
impl IsolatedVcamWorkerGuard {
    /// Starts the virtual-camera worker against an isolated PID-unique SHM queue
    /// (never touching production `AwaCastVideoQueue` or Win11 MF registration).
    /// Callers must hold `VCAM_TEST_SERIAL_LOCK`.
    pub(crate) fn start(queue_name: String, init_w: u32, init_h: u32) -> Self {
        *lock_unpoison(&LATEST_FRAME) = None;
        FRAME_BUFFER_POOL.clear();
        CAM_ACTIVE.store(true, Ordering::Release);
        CAM_WANTED.store(true, Ordering::Release);
        CAM_RUNNING.store(true, Ordering::Release);
        let aw = align4(init_w);
        let ah = align4(init_h);
        let handle = thread::Builder::new()
            .name("awacast-vcam-test".into())
            .spawn(move || run_vcam_worker_with_queue(&queue_name, aw, ah, 166_667))
            .expect("spawn isolated test vcam worker");
        Self {
            handle: Some(handle),
        }
    }
}

#[cfg(test)]
impl Drop for IsolatedVcamWorkerGuard {
    fn drop(&mut self) {
        CAM_WANTED.store(false, Ordering::Release);
        CAM_RUNNING.store(false, Ordering::Release);
        CAM_ACTIVE.store(false, Ordering::Release);
        FRAME_READY_CV.notify_all();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        *lock_unpoison(&LATEST_FRAME) = None;
        FRAME_BUFFER_POOL.clear();
    }
}

#[cfg(test)]
pub(crate) struct TestShmNv12Snapshot {
    pub(crate) read_idx: u32,
    pub(crate) cx: u32,
    pub(crate) cy: u32,
    pub(crate) y: Vec<u8>,
    pub(crate) uv: Vec<u8>,
}

/// Read-only SHM consumer helper for integration tests. Opens `queue_name` with
/// `FILE_MAP_READ` (matching DirectShow/MF consumers) and returns the active
/// NV12 slot snapshot when the queue is `READY`.
#[cfg(test)]
pub(crate) fn test_read_shm_nv12_snapshot(queue_name: &str) -> Option<TestShmNv12Snapshot> {
    let wname = wide_null(queue_name);
    unsafe {
        let handle = win32::OpenFileMappingW(win32::FILE_MAP_READ, 0, wname.as_ptr());
        if handle.is_null() {
            return None;
        }
        let base = win32::MapViewOfFile(handle, win32::FILE_MAP_READ, 0, 0, 0) as *const u8;
        if base.is_null() {
            win32::CloseHandle(handle);
            return None;
        }
        let mut mbi = std::mem::zeroed::<win32::MEMORY_BASIC_INFORMATION>();
        let qok = win32::VirtualQuery(
            base.cast(),
            &mut mbi,
            std::mem::size_of::<win32::MEMORY_BASIC_INFORMATION>(),
        ) != 0;
        let result = if qok && mbi.RegionSize >= std::mem::size_of::<QueueHeader>() {
            let hdr = &*(base as *const QueueHeader);
            if hdr.state.load(Ordering::Acquire) == SHARED_QUEUE_STATE_READY {
                let read_idx = hdr.read_idx.load(Ordering::Acquire);
                let cx = ptr::read_volatile(&hdr.cx);
                let cy = ptr::read_volatile(&hdr.cy);
                let slot = (read_idx as usize) % 3;
                let off = ptr::read_volatile(&hdr.offsets[slot]) as usize;
                let y_len = (cx as usize).checked_mul(cy as usize);
                let uv_len = (cx as usize).checked_mul((cy as usize) / 2);
                if let (Some(y_len), Some(uv_len)) = (y_len, uv_len)
                    && cx >= 4
                    && cy >= 4
                    && let Some(end) = off
                        .checked_add(FRAME_HEADER_SIZE)
                        .and_then(|v| v.checked_add(y_len))
                        .and_then(|v| v.checked_add(uv_len))
                    && end <= mbi.RegionSize
                {
                    let y_ptr = base.add(off + FRAME_HEADER_SIZE);
                    let uv_ptr = y_ptr.add(y_len);
                    let y = std::slice::from_raw_parts(y_ptr, y_len).to_vec();
                    let uv = std::slice::from_raw_parts(uv_ptr, uv_len).to_vec();
                    Some(TestShmNv12Snapshot {
                        read_idx,
                        cx,
                        cy,
                        y,
                        uv,
                    })
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };
        win32::UnmapViewOfFile(base.cast());
        win32::CloseHandle(handle);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{offset_of, size_of};

    fn unique_test_queue_name() -> String {
        test_unique_queue_name()
    }

    #[test]
    fn queue_header_layout_matches_c_abi() {
        assert_eq!(size_of::<QueueHeader>(), 80);
        assert_eq!(offset_of!(QueueHeader, write_idx), 0);
        assert_eq!(offset_of!(QueueHeader, read_idx), 4);
        assert_eq!(offset_of!(QueueHeader, state), 8);
        assert_eq!(offset_of!(QueueHeader, offsets), 12);
        assert_eq!(offset_of!(QueueHeader, queue_type), 24);
        assert_eq!(offset_of!(QueueHeader, cx), 28);
        assert_eq!(offset_of!(QueueHeader, cy), 32);
        assert_eq!(offset_of!(QueueHeader, interval), 40);
        assert_eq!(offset_of!(QueueHeader, reserved), 48);
    }

    #[test]
    fn align4_and_fit_support_1440p() {
        assert_eq!(align4(2560), 2560);
        assert_eq!(align4(1440), 1440);
        let src = vec![42u8; 64 * 36 * 3];
        let mut dst = vec![0u8; 2560 * 1440 * 3];
        assert!(crate::fit::transform_bgr(&src, 64, 36, &mut dst, 2560, 1440, 0));
        assert_eq!(dst[0], 42);
    }

    #[test]
    fn nv12_queue_writer_creates_writes_and_safely_reuses_while_consumer_open() {
        let queue_name = unique_test_queue_name();
        let mut q1 = VideoQueueWriter::create_named(&queue_name, 320, 180, 333_333)
            .expect("create isolated test video queue");
        let y = vec![100u8; 320 * 180];
        let uv = vec![128u8; 320 * 90];
        q1.write_nv12(&y, 320, &uv, 320, 12345);
        assert_eq!(q1.header().state.load(Ordering::Acquire), SHARED_QUEUE_STATE_READY);
        assert_eq!(q1.header().read_idx.load(Ordering::Acquire), 1);

        // Simulate OBS/Zoom/FrameServer holding a read-only handle across a core restart.
        let name = wide_null(&queue_name);
        let reader_handle = unsafe { win32::OpenFileMappingW(win32::FILE_MAP_READ, 0, name.as_ptr()) };
        assert!(!reader_handle.is_null(), "read-only consumer must be able to open section");

        // Drop old writer while consumer still holds the section open, then recreate.
        drop(q1);
        let mut q2 = VideoQueueWriter::create_named(&queue_name, 320, 180, 333_333)
            .expect("restart must safely reuse current-user-owned section");
        q2.write_nv12(&y, 320, &uv, 320, 67890);
        assert_eq!(q2.header().state.load(Ordering::Acquire), SHARED_QUEUE_STATE_READY);
        assert_eq!(q2.header().read_idx.load(Ordering::Acquire), 1);

        unsafe {
            win32::CloseHandle(reader_handle);
        }
    }

    /// Reference pre-optimization RGB/BGR -> NV12 converter for equivalence & benchmark.
    fn legacy_rgb_or_bgr_to_nv12(
        src: &[u8],
        width: usize,
        height: usize,
        is_bgr: bool,
    ) -> (Vec<u8>, Vec<u8>) {
        let y_size = width * height;
        let mut y_plane = vec![16u8; y_size];
        let mut uv_plane = vec![128u8; width * (height / 2)];
        if src.len() < y_size * 3 {
            return (y_plane, uv_plane);
        }
        for row in 0..height {
            let src_row = &src[row * width * 3..(row + 1) * width * 3];
            let y_row = &mut y_plane[row * width..(row + 1) * width];
            for (col, y_slot) in y_row.iter_mut().enumerate() {
                let p = col * 3;
                let (r, g, b) = if is_bgr {
                    (src_row[p + 2] as i32, src_row[p + 1] as i32, src_row[p] as i32)
                } else {
                    (src_row[p] as i32, src_row[p + 1] as i32, src_row[p + 2] as i32)
                };
                let y = ((66 * r + 129 * g + 25 * b + 128) >> 8) + 16;
                *y_slot = y.clamp(0, 255) as u8;
                if (row & 1) == 0 && (col & 1) == 0 {
                    let u = ((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128;
                    let v = ((112 * r - 94 * g - 18 * b + 128) >> 8) + 128;
                    let uv_idx = (row / 2) * width + col;
                    uv_plane[uv_idx] = u.clamp(0, 255) as u8;
                    uv_plane[uv_idx + 1] = v.clamp(0, 255) as u8;
                }
            }
        }
        (y_plane, uv_plane)
    }

    #[test]
    fn nv12_write_standby_direct_fills_exact_nv12_black_planes() {
        let queue_name = unique_test_queue_name();
        let mut q = VideoQueueWriter::create_named(&queue_name, 64, 36, 333_333)
            .expect("create standby test queue");
        q.write_standby();
        assert_eq!(q.header().state.load(Ordering::Acquire), SHARED_QUEUE_STATE_READY);
        assert_eq!(q.header().read_idx.load(Ordering::Acquire), 1);

        let slot = (q.header().read_idx.load(Ordering::Acquire) as usize) % 3;
        let off = q.offsets[slot];
        unsafe {
            let y_ptr = q.base.add(off + FRAME_HEADER_SIZE);
            let y_slice = std::slice::from_raw_parts(y_ptr, 64 * 36);
            let uv_slice = std::slice::from_raw_parts(y_ptr.add(64 * 36), 64 * 18);
            assert!(y_slice.iter().all(|&b| b == 16));
            assert!(uv_slice.iter().all(|&b| b == 128));
        }
    }

    #[test]
    fn rgb_and_bgr_to_nv12_into_matches_legacy_bit_for_bit() {
        let (w, h) = (64usize, 36usize);
        let tight: Vec<u8> = (0..w * h * 3).map(|i| ((i * 31) % 256) as u8).collect();
        let pad_stride = w * 3 + 15;
        let mut padded = vec![0xEEu8; pad_stride * h];
        for row in 0..h {
            padded[row * pad_stride..row * pad_stride + w * 3]
                .copy_from_slice(&tight[row * w * 3..(row + 1) * w * 3]);
        }

        for &(is_bgr, label) in &[(false, "RGB"), (true, "BGR")] {
            let (ref_y, ref_uv) = legacy_rgb_or_bgr_to_nv12(&tight, w, h, is_bgr);
            let mut opt_y = vec![0u8; w * h];
            let mut opt_uv = vec![0u8; w * (h / 2)];
            let ok = if is_bgr {
                rgb_or_bgr_to_nv12_into::<true>(&padded, pad_stride, w, h, &mut opt_y, &mut opt_uv)
            } else {
                rgb_or_bgr_to_nv12_into::<false>(&padded, pad_stride, w, h, &mut opt_y, &mut opt_uv)
            };
            assert!(ok);
            assert_eq!(opt_y, ref_y, "Y plane mismatch for {label}");
            assert_eq!(opt_uv, ref_uv, "UV plane mismatch for {label}");
        }
    }

    #[test]
    fn push_nv12_planes_packs_padded_stride_and_recycles_overwritten_frame() {
        let _serial = lock_unpoison(&VCAM_TEST_SERIAL_LOCK);
        *lock_unpoison(&LATEST_FRAME) = None;
        FRAME_BUFFER_POOL.clear();

        let (w, h) = (64usize, 36usize);
        let y_stride = w + 16;
        let uv_stride = w + 8;
        let mut y_src = vec![0xFFu8; y_stride * h];
        let mut uv_src = vec![0xEEu8; uv_stride * (h / 2)];
        for row in 0..h {
            y_src[row * y_stride..row * y_stride + w].fill((row as u8).wrapping_add(16));
        }
        for row in 0..(h / 2) {
            uv_src[row * uv_stride..row * uv_stride + w].fill(128);
        }

        // Push first frame (populates LATEST_FRAME).
        push_nv12_planes(&y_src, y_stride as u32, &uv_src, uv_stride as u32, w as u32, h as u32);
        // Push second frame (overwrites first -> recycles first's Y & UV buffers outside lock).
        push_nv12_planes(&y_src, y_stride as u32, &uv_src, uv_stride as u32, w as u32, h as u32);

        let latest = lock_unpoison(&LATEST_FRAME).take().expect("latest frame present");
        match latest.frame {
            IncomingFrame::Nv12 {
                y,
                uv,
                y_stride: ys,
                uv_stride: uvs,
                width,
                height,
            } => {
                assert_eq!((width, height, ys, uvs), (64, 36, 64, 64));
                assert_eq!(y.len(), w * h);
                assert_eq!(uv.len(), w * (h / 2));
                for row in 0..h {
                    assert!(y[row * w..(row + 1) * w]
                        .iter()
                        .all(|&b| b == (row as u8).wrapping_add(16)));
                }
                assert!(uv.iter().all(|&b| b == 128));
                FRAME_BUFFER_POOL.recycle(y);
                FRAME_BUFFER_POOL.recycle(uv);
            }
            _ => panic!("expected Nv12 frame"),
        }

        FRAME_BUFFER_POOL.clear();
    }

    #[test]
    fn push_nv12_planes_crops_odd_and_non16_dims_without_padding_bleed() {
        let _serial = lock_unpoison(&VCAM_TEST_SERIAL_LOCK);
        *lock_unpoison(&LATEST_FRAME) = None;
        FRAME_BUFFER_POOL.clear();

        // Test both odd dimensions (65x37 -> 64x36) and standard non-16/non-4
        // 480p (854x480 -> 852x480) with heavy 0x00 green-poison row padding.
        for &(w, h, y_pad, uv_pad) in &[(65usize, 37usize, 31usize, 30usize), (854, 480, 42, 42)] {
            let aw = align4(w as u32) as usize;
            let ah = align4(h as u32) as usize;
            let y_stride = w + y_pad;
            let uv_stride = (w & !1) + uv_pad;
            let src_uv_h = h / 2;

            // Fill entire buffers with 0x00 (neon green in YUV) to detect any padding bleed.
            let mut y_src = vec![0x00u8; y_stride * h];
            let mut uv_src = vec![0x00u8; uv_stride * src_uv_h];
            for row in 0..h {
                for col in 0..w {
                    y_src[row * y_stride + col] = 32 + ((row + col) % 200) as u8;
                }
            }
            for row in 0..src_uv_h {
                for pair in 0..((w & !1) / 2) {
                    let off = row * uv_stride + pair * 2;
                    uv_src[off] = 90 + (pair % 40) as u8;
                    uv_src[off + 1] = 150 + (row % 40) as u8;
                }
            }

            push_nv12_planes(
                &y_src,
                y_stride as u32,
                &uv_src,
                uv_stride as u32,
                w as u32,
                h as u32,
            );

            let latest = lock_unpoison(&LATEST_FRAME)
                .take()
                .expect("odd/non-16 NV12 frame must be accepted and aligned");
            match latest.frame {
                IncomingFrame::Nv12 {
                    y,
                    uv,
                    y_stride: ys,
                    uv_stride: uvs,
                    width,
                    height,
                } => {
                    assert_eq!((width as usize, height as usize), (aw, ah));
                    assert_eq!((ys as usize, uvs as usize), (aw, aw));
                    assert_eq!(y.len(), aw * ah);
                    assert_eq!(uv.len(), aw * (ah / 2));
                    assert!(!y.contains(&0x00), "Y plane leaked padding bytes for {w}x{h}");
                    assert!(!uv.contains(&0x00), "UV plane leaked padding bytes for {w}x{h}");
                    for row in 0..ah {
                        for col in 0..aw {
                            assert_eq!(
                                y[row * aw + col],
                                32 + ((row + col) % 200) as u8,
                                "Y mismatch at ({col},{row}) for {w}x{h}"
                            );
                        }
                    }
                    for row in 0..(ah / 2) {
                        for pair in 0..(aw / 2) {
                            let off = row * aw + pair * 2;
                            assert_eq!(uv[off], 90 + (pair % 40) as u8);
                            assert_eq!(uv[off + 1], 150 + (row % 40) as u8);
                        }
                    }
                    FRAME_BUFFER_POOL.recycle(y);
                    FRAME_BUFFER_POOL.recycle(uv);
                }
                _ => panic!("expected Nv12 frame"),
            }
        }

        // Truncated UV plane claiming 65x37 must be rejected without panicking.
        let y_ok = vec![80u8; 128 * 37];
        let uv_short = vec![128u8; 128 * 10];
        push_nv12_planes(&y_ok, 128, &uv_short, 128, 65, 37);
        assert!(lock_unpoison(&LATEST_FRAME).is_none());

        FRAME_BUFFER_POOL.clear();
    }

    #[test]
    fn frame_buffer_pool_recycles_without_reallocating() {
        let pool = FrameBufferPool::new();
        let mut y0 = pool.take(1920 * 1080);
        y0.resize(1920 * 1080, 16);
        let y_ptr = y0.as_ptr();
        let y_cap = y0.capacity();
        pool.recycle(y0);

        let y1 = pool.take(1920 * 1080);
        assert_eq!(y1.len(), 0);
        assert_eq!(y1.as_ptr(), y_ptr, "expected recycled buffer allocation pointer");
        assert_eq!(y1.capacity(), y_cap);
        pool.recycle(y1);
        pool.clear();
    }

    #[test]
    fn vcam_worker_stop_before_start_never_deadlocks() {
        let _serial = lock_unpoison(&VCAM_TEST_SERIAL_LOCK);
        let queue_name = unique_test_queue_name();

        // Simulate `init_cam(true)` immediately followed by `init_cam(false)`
        // before the spawned worker thread has even started executing.
        CAM_WANTED.store(false, Ordering::Release);
        CAM_RUNNING.store(false, Ordering::Release);
        let qname_clone = queue_name.clone();
        let started = Instant::now();
        let h = thread::spawn(move || run_vcam_worker_with_queue(&qname_clone, 64, 36, 333_333));
        h.join().expect("worker must exit without deadlocking");
        assert!(!CAM_RUNNING.load(Ordering::Acquire));
        assert!(started.elapsed() < Duration::from_secs(2));

        // Also test normal start followed immediately by stop while running.
        CAM_WANTED.store(true, Ordering::Release);
        CAM_RUNNING.store(true, Ordering::Release);
        let qname_clone2 = queue_name;
        let h2 = thread::spawn(move || run_vcam_worker_with_queue(&qname_clone2, 64, 36, 333_333));
        thread::sleep(Duration::from_millis(10));
        CAM_WANTED.store(false, Ordering::Release);
        CAM_RUNNING.store(false, Ordering::Release);
        FRAME_READY_CV.notify_all();
        h2.join().expect("worker must stop cleanly on cancellation");
        assert!(!CAM_RUNNING.load(Ordering::Acquire));
    }

    #[test]
    fn lock_unpoison_recovers_after_panic() {
        let m = std::sync::Arc::new(Mutex::new(42u32));
        let m2 = std::sync::Arc::clone(&m);
        let _ = thread::spawn(move || {
            let mut g = m2.lock().unwrap();
            *g = 99;
            panic!("intentional poison");
        })
        .join();
        assert!(m.is_poisoned());
        assert_eq!(*lock_unpoison(&m), 99);
    }

    #[test]
    fn bench_vcam_1080p_standby_bgr_and_pool_before_vs_after() {
        let (w, h) = (1920u32, 1080u32);
        let queue_name = unique_test_queue_name();
        let mut q = VideoQueueWriter::create_named(&queue_name, w, h, 166_667)
            .expect("create 1080p benchmark queue");

        // 1. Standby tick: legacy vec![16; cx*cy] + vec![128; cx*cy/2] vs direct in-place SHM fill
        let standby_iters = 20;
        let t0 = Instant::now();
        for _ in 0..standby_iters {
            let y = vec![16u8; (w as usize) * (h as usize)];
            let uv = vec![128u8; (w as usize) * ((h as usize) / 2)];
            q.write_nv12(&y, w as usize, &uv, w as usize, gettime_100ns());
        }
        let standby_legacy_ms = t0.elapsed().as_secs_f64() * 1000.0 / standby_iters as f64;

        let t1 = Instant::now();
        for _ in 0..standby_iters {
            q.write_standby();
        }
        let standby_opt_ms = t1.elapsed().as_secs_f64() * 1000.0 / standby_iters as f64;
        println!(
            "[bench vcam standby 1080p] legacy_alloc_copy={standby_legacy_ms:.3}ms/tick (3.11 MB/tick alloc) direct_shm_fill={standby_opt_ms:.3}ms/tick (0 B alloc) speedup={:.2}x",
            standby_legacy_ms / standby_opt_ms.max(1e-6)
        );

        // 2. BGR24 -> NV12 + SHM write: legacy alloc+convert+copy vs direct-to-SHM branchless convert
        let bgr: Vec<u8> = (0..(w as usize) * (h as usize) * 3)
            .map(|i| (i % 251) as u8)
            .collect();
        let conv_iters = 6;
        let t2 = Instant::now();
        for _ in 0..conv_iters {
            let (y, uv) = legacy_rgb_or_bgr_to_nv12(&bgr, w as usize, h as usize, true);
            q.write_nv12(&y, w as usize, &uv, w as usize, gettime_100ns());
        }
        let bgr_legacy_ms = t2.elapsed().as_secs_f64() * 1000.0 / conv_iters as f64;

        let t3 = Instant::now();
        for _ in 0..conv_iters {
            assert!(q.write_nv12_in_place(gettime_100ns(), |dst_y, dst_uv| {
                rgb_or_bgr_to_nv12_into::<true>(
                    &bgr,
                    (w as usize) * 3,
                    w as usize,
                    h as usize,
                    dst_y,
                    dst_uv,
                )
            }));
        }
        let bgr_opt_ms = t3.elapsed().as_secs_f64() * 1000.0 / conv_iters as f64;
        println!(
            "[bench vcam BGR->NV12+SHM 1080p] legacy_alloc_copy={bgr_legacy_ms:.3}ms/frame (3.11 MB/frame alloc) direct_in_place={bgr_opt_ms:.3}ms/frame (0 B alloc) speedup={:.2}x",
            bgr_legacy_ms / bgr_opt_ms.max(1e-6)
        );

        // 3. NV12 frame handoff allocation churn: unpooled to_vec() vs pooled FrameBufferPool
        let y_src = vec![120u8; (w as usize) * (h as usize)];
        let uv_src = vec![128u8; (w as usize) * ((h as usize) / 2)];
        let pool_iters = 30;
        let t4 = Instant::now();
        for _ in 0..pool_iters {
            let y_copy = y_src.to_vec();
            let uv_copy = uv_src.to_vec();
            std::hint::black_box((&y_copy, &uv_copy));
            drop(y_copy);
            drop(uv_copy);
        }
        let unpooled_ms = t4.elapsed().as_secs_f64() * 1000.0 / pool_iters as f64;

        let pool = FrameBufferPool::new();
        // Warm 1 Y + 1 UV slot
        let wy = pool.take(y_src.len());
        let wuv = pool.take(uv_src.len());
        pool.recycle(wy);
        pool.recycle(wuv);

        let t5 = Instant::now();
        for _ in 0..pool_iters {
            let mut y_buf = pool.take(y_src.len());
            y_buf.extend_from_slice(&y_src);
            let mut uv_buf = pool.take(uv_src.len());
            uv_buf.extend_from_slice(&uv_src);
            std::hint::black_box((&y_buf, &uv_buf));
            pool.recycle(y_buf);
            pool.recycle(uv_buf);
        }
        let pooled_ms = t5.elapsed().as_secs_f64() * 1000.0 / pool_iters as f64;
        pool.clear();
        println!(
            "[bench vcam NV12 handoff 1080p] unpooled_to_vec={unpooled_ms:.3}ms/frame (3.11 MB/frame heap churn) pooled_recycle={pooled_ms:.3}ms/frame (0 B steady-state alloc) speedup={:.2}x",
            unpooled_ms / pooled_ms.max(1e-6)
        );
    }

    #[test]
    fn bench_vc_handoff_polling_vs_condvar() {
        let _serial = lock_unpoison(&VCAM_TEST_SERIAL_LOCK);
        for (label, use_cv) in [("legacy_5ms_poll", false), ("condvar_wakeup", true)] {
            set_condvar_wakeup(use_cv);
            *lock_unpoison(&LATEST_FRAME) = None;
            let running = std::sync::Arc::new(AtomicBool::new(true));
            let r2 = running.clone();
            let consumer = thread::spawn(move || {
                let mut latencies = Vec::with_capacity(30);
                while r2.load(Ordering::Relaxed) || lock_unpoison(&LATEST_FRAME).is_some() {
                    let item = if use_cv {
                        let mut g = lock_unpoison(&LATEST_FRAME);
                        if g.is_none() {
                            g = FRAME_READY_CV
                                .wait_timeout(g, Duration::from_millis(20))
                                .unwrap_or_else(|e| e.into_inner())
                                .0;
                        }
                        g.take()
                    } else {
                        let v = lock_unpoison(&LATEST_FRAME).take();
                        if v.is_none() {
                            thread::sleep(Duration::from_millis(5));
                        }
                        v
                    };
                    if let Some(s) = item {
                        latencies.push(s.pushed_at.elapsed().as_secs_f32() * 1000.0);
                    }
                }
                latencies
            });

            for _ in 0..30 {
                thread::sleep(Duration::from_millis(16));
                push_frame(IncomingFrame::Nv12 {
                    y: Vec::new(),
                    uv: Vec::new(),
                    y_stride: 0,
                    uv_stride: 0,
                    width: 0,
                    height: 0,
                });
            }
            thread::sleep(Duration::from_millis(25));
            running.store(false, Ordering::Relaxed);
            FRAME_READY_CV.notify_one();
            let lats = consumer.join().unwrap();
            let avg = lats.iter().sum::<f32>() / lats.len().max(1) as f32;
            let max = lats.iter().copied().fold(0.0_f32, f32::max);
            println!("[vc_handoff {label}] n={} avg={avg:.2}ms max={max:.2}ms", lats.len());
            if use_cv {
                let max_avg_ms = if std::env::var_os("CI").is_some() {
                    15.0
                } else {
                    5.0
                };
                assert!(
                    avg < max_avg_ms,
                    "condvar wakeup avg {avg:.2}ms exceeded {max_avg_ms}ms"
                );
            }
        }
        set_condvar_wakeup(true);
    }
}
