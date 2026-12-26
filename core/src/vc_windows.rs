// vc_windows.rs — Dual-architecture Virtual Camera backend for AwaCast:
//   - Shared NV12 triple-buffered Win32 Named Shared Memory queue (`AwaCastVideoQueue`)
//     compatible with both `awacast-dshow-vcam.dll` (DirectShow) and `awacast-mf-vcam.dll`
//     (Windows 11 Media Foundation `MFCreateVirtualCamera`).
//   - Zero-copy NV12 planar write path (skips swscale BGR24 conversion on HW/SW NV12 frames).
//   - Automatic Windows 11 detection (Build >= 22000 + MFCreateVirtualCamera) with seamless
//     fallback to DirectShow on Windows 10, plus manual backend selection (`auto`/`mf`/`dshow`).

use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::{Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use zune_jpeg::JpegDecoder;

use crate::resources::resource_path;

#[allow(non_snake_case, non_camel_case_types)]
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

fn gettime_100ns() -> u64 {
    unsafe {
        let mut freq: i64 = 1;
        let mut now: i64 = 0;
        win32::QueryPerformanceFrequency(&mut freq);
        win32::QueryPerformanceCounter(&mut now);
        if freq <= 0 {
            return 0;
        }
        ((now as f64) * 10_000_000.0 / (freq as f64)) as u64
    }
}

fn is_windows_11_or_greater() -> bool {
    unsafe {
        let ntdll_name = wide_null("ntdll.dll");
        let ntdll = win32::GetModuleHandleW(ntdll_name.as_ptr());
        if ntdll.is_null() {
            return false;
        }
        let proc = win32::GetProcAddress(ntdll, c"RtlGetVersion".as_ptr());
        if proc.is_null() {
            return false;
        }
        let rtl_get_version: unsafe extern "system" fn(*mut win32::OSVERSIONINFOW) -> i32 =
            std::mem::transmute(proc);
        let mut info = std::mem::zeroed::<win32::OSVERSIONINFOW>();
        info.dwOSVersionInfoSize = std::mem::size_of::<win32::OSVERSIONINFOW>() as u32;
        if rtl_get_version(&mut info) != 0 {
            return false;
        }
        info.dwMajorVersion > 10 || (info.dwMajorVersion == 10 && info.dwBuildNumber >= 22000)
    }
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
        self.header().reserved[0].load(Ordering::Relaxed)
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
        if y.len() < y_stride * cy || uv.len() < uv_stride * uv_h || y_stride < cx || uv_stride < cx
        {
            return;
        }

        let hdr = self.header();
        let inc = hdr.write_idx.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        let slot = (inc as usize) % 3;
        let off = self.offsets[slot];

        unsafe {
            let ts_ptr = self.base.add(off) as *mut u64;
            ptr::write_unaligned(ts_ptr, timestamp_100ns);

            let dst_y = self.base.add(off + FRAME_HEADER_SIZE);
            let dst_uv = dst_y.add(cx * cy);

            if y_stride == cx {
                ptr::copy_nonoverlapping(y.as_ptr(), dst_y, cx * cy);
            } else {
                for row in 0..cy {
                    ptr::copy_nonoverlapping(
                        y.as_ptr().add(row * y_stride),
                        dst_y.add(row * cx),
                        cx,
                    );
                }
            }

            if uv_stride == cx {
                ptr::copy_nonoverlapping(uv.as_ptr(), dst_uv, cx * uv_h);
            } else {
                for row in 0..uv_h {
                    ptr::copy_nonoverlapping(
                        uv.as_ptr().add(row * uv_stride),
                        dst_uv.add(row * cx),
                        cx,
                    );
                }
            }
        }

        std::sync::atomic::fence(Ordering::Release);
        hdr.read_idx.store(inc, Ordering::Release);
        hdr.state.store(SHARED_QUEUE_STATE_READY, Ordering::Release);
    }

    fn write_standby(&mut self) {
        let cx = self.cx as usize;
        let cy = self.cy as usize;
        let y = vec![16u8; cx * cy];
        let uv = vec![128u8; cx * (cy / 2)];
        self.write_nv12(&y, cx, &uv, cx, gettime_100ns());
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
                is_supported_fn: std::mem::transmute(p_sup),
                start_fn: std::mem::transmute(p_start),
                stop_fn: std::mem::transmute(p_stop),
            })
        }
    }

    fn is_supported(&self) -> bool {
        unsafe { (self.is_supported_fn)() != 0 }
    }

    fn start(&self, friendly_name: &str) -> Result<(), String> {
        let wname = wide_null(friendly_name);
        let hr = unsafe { (self.start_fn)(wname.as_ptr()) };
        if hr == 0 {
            Ok(())
        } else {
            Err(format!("MFCreateVirtualCamera failed (hr=0x{:08X})", hr as u32))
        }
    }

    fn stop(&self) {
        unsafe { (self.stop_fn)() };
    }
}

impl Drop for MfVcamLib {
    fn drop(&mut self) {
        self.stop();
        unsafe {
            win32::FreeLibrary(self.module);
        }
    }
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
    if !is_windows_11_or_greater() {
        return false;
    }
    MfVcamLib::load().map(|l| l.is_supported()).unwrap_or(false)
}

pub fn backend_mode_str() -> &'static str {
    match BACKEND_MODE.load(Ordering::Relaxed) {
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
    let prev = BACKEND_MODE.swap(v, Ordering::SeqCst);
    if prev != v && CAM_WANTED.load(Ordering::Acquire) {
        let cfg_opt = *ACTIVE_CAM_CONFIG.lock().unwrap();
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
    let config = *ACTIVE_CAM_CONFIG.lock().unwrap();
    let active_backend = if CAM_RUNNING.load(Ordering::Acquire) {
        if ACTIVE_BACKEND_IS_MF.load(Ordering::Relaxed) {
            "mf"
        } else {
            "dshow"
        }
    } else if BACKEND_MODE.load(Ordering::Relaxed) == BACKEND_MODE_DSHOW {
        "dshow"
    } else if win11_mf_supported() {
        "mf"
    } else {
        "dshow"
    };
    CamStatus {
        running: CAM_RUNNING.load(Ordering::Acquire),
        connected: CAM_CLIENT_RAW.load(Ordering::Relaxed),
        width: config.map_or(0, |c| c.width),
        height: config.map_or(0, |c| c.height),
        rotation: config.map_or(0, |c| c.rotation),
        fps: config.map_or(0.0, |c| c.fps_tenths as f32 / 10.0),
        backend: active_backend,
        backend_mode: backend_mode_str(),
        win11_mf_supported: win11_mf_supported(),
        error: CAM_CREATE_ERROR.lock().unwrap().clone(),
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
    VC_CONDVAR_WAKEUP.store(enabled, Ordering::Relaxed);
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
    if !active {
        *LATEST_FRAME.lock().unwrap() = None;
    }
    FRAME_READY_CV.notify_one();
}

pub fn cam_client_connected() -> bool {
    CAM_RUNNING.load(Ordering::Acquire)
}

pub fn push_frame(frame: IncomingFrame) {
    let mut slot = LATEST_FRAME.lock().unwrap();
    if slot.is_some() {
        VC_DROPPED_OVERWRITES.fetch_add(1, Ordering::Relaxed);
    }
    *slot = Some(StampedFrame {
        frame,
        pushed_at: Instant::now(),
    });
    drop(slot);
    if VC_CONDVAR_WAKEUP.load(Ordering::Relaxed) {
        FRAME_READY_CV.notify_one();
    }
}

fn rgb_or_bgr_to_nv12(src: &[u8], width: usize, height: usize, is_bgr: bool) -> (Vec<u8>, Vec<u8>) {
    let y_size = width * height;
    let mut y_plane = vec![16u8; y_size];
    let mut uv_plane = vec![128u8; width * (height / 2)];
    if src.len() < y_size * 3 {
        return (y_plane, uv_plane);
    }

    for row in 0..height {
        let src_row = &src[row * width * 3..(row + 1) * width * 3];
        let y_row = &mut y_plane[row * width..(row + 1) * width];
        for col in 0..width {
            let p = col * 3;
            let (r, g, b) = if is_bgr {
                (src_row[p + 2] as i32, src_row[p + 1] as i32, src_row[p] as i32)
            } else {
                (src_row[p] as i32, src_row[p + 1] as i32, src_row[p + 2] as i32)
            };
            let y = ((66 * r + 129 * g + 25 * b + 128) >> 8) + 16;
            y_row[col] = y.clamp(0, 255) as u8;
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

fn decode_jpeg_to_nv12(jpeg: &[u8]) -> Option<(Vec<u8>, Vec<u8>, u32, u32)> {
    let mut decoder = JpegDecoder::new(jpeg);
    let rgb = decoder.decode().ok()?;
    let info = decoder.info()?;
    let w = align4(info.width as u32) as usize;
    let h = align4(info.height as u32) as usize;
    if w == 0 || h == 0 || rgb.len() < (info.width as usize) * (info.height as usize) * 3 {
        return None;
    }
    if w == info.width as usize && h == info.height as usize {
        let (y, uv) = rgb_or_bgr_to_nv12(&rgb, w, h, false);
        Some((y, uv, w as u32, h as u32))
    } else {
        let mut cropped = vec![0u8; w * h * 3];
        let src_stride = (info.width as usize) * 3;
        for row in 0..h {
            cropped[row * w * 3..(row + 1) * w * 3]
                .copy_from_slice(&rgb[row * src_stride..row * src_stride + w * 3]);
        }
        let (y, uv) = rgb_or_bgr_to_nv12(&cropped, w, h, false);
        Some((y, uv, w as u32, h as u32))
    }
}

pub fn init_cam(
    on: bool,
    height: u32,
    width: u32,
    rotation: Option<u32>,
    fps: Option<f32>,
) {
    let _guard = CAM_LIFECYCLE.lock().unwrap();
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
        if let Some(handle) = CAM_THREAD.lock().unwrap().take() {
            let _ = handle.join();
        }
        *ACTIVE_CAM_CONFIG.lock().unwrap() = None;
        CAM_CLIENT_CONNECTED.store(false, Ordering::Relaxed);
        CAM_CLIENT_RAW.store(false, Ordering::Relaxed);
        ACTIVE_BACKEND_IS_MF.store(false, Ordering::Relaxed);
        return;
    }

    let same_cfg = *ACTIVE_CAM_CONFIG.lock().unwrap() == Some(new_cfg);
    if same_cfg && CAM_RUNNING.load(Ordering::Acquire) {
        return;
    }

    CAM_RUNNING.store(false, Ordering::Release);
    FRAME_READY_CV.notify_all();
    if let Some(handle) = CAM_THREAD.lock().unwrap().take() {
        let _ = handle.join();
    }

    CAM_WANTED.store(true, Ordering::Release);
    *ACTIVE_CAM_CONFIG.lock().unwrap() = Some(new_cfg);
    *CAM_CREATE_ERROR.lock().unwrap() = None;

    let interval_100ns = (10_000_000.0 / (fps_val as f64)).round() as u64;
    let handle = thread::Builder::new()
        .name("awacast-vcam".into())
        .spawn(move || run_vcam_worker(width, height, interval_100ns))
        .expect("spawn awacast-vcam thread");
    *CAM_THREAD.lock().unwrap() = Some(handle);
}

fn run_vcam_worker(init_w: u32, init_h: u32, interval_100ns: u64) {
    let mut writer: Option<VideoQueueWriter> = match VideoQueueWriter::create(init_w, init_h, interval_100ns) {
        Ok(w) => Some(w),
        Err(e) => {
            *CAM_CREATE_ERROR.lock().unwrap() = Some(e);
            CAM_RUNNING.store(false, Ordering::Release);
            return;
        }
    };
    writer.as_mut().unwrap().write_standby();

    let mode = BACKEND_MODE.load(Ordering::Relaxed);
    let want_mf =
        mode == BACKEND_MODE_MF || (mode == BACKEND_MODE_AUTO && is_windows_11_or_greater());
    let mut mf_lib: Option<MfVcamLib> = None;
    if want_mf {
        if let Some(lib) = MfVcamLib::load() {
            if lib.is_supported() {
                match lib.start("AwaCast Virtual Camera") {
                    Ok(()) => {
                        ACTIVE_BACKEND_IS_MF.store(true, Ordering::Relaxed);
                        mf_lib = Some(lib);
                        println!("vcam: started Windows 11 Media Foundation virtual camera (NV12)");
                    }
                    Err(err) => {
                        println!(
                            "vcam: MF virtual camera start failed ({err}) — falling back to DirectShow"
                        );
                        ACTIVE_BACKEND_IS_MF.store(false, Ordering::Relaxed);
                    }
                }
            } else {
                ACTIVE_BACKEND_IS_MF.store(false, Ordering::Relaxed);
            }
        } else {
            ACTIVE_BACKEND_IS_MF.store(false, Ordering::Relaxed);
        }
    } else {
        ACTIVE_BACKEND_IS_MF.store(false, Ordering::Relaxed);
    }

    CAM_RUNNING.store(true, Ordering::Release);
    let mut last_hb = writer.as_ref().unwrap().heartbeat();
    let mut last_hb_change = Instant::now() - CONSUMER_HOLD;
    let mut last_real_frame = Instant::now() - REAL_FRAME_STALE_AFTER;

    while CAM_RUNNING.load(Ordering::Acquire) {
        let item = {
            let mut slot = LATEST_FRAME.lock().unwrap();
            if slot.is_none() {
                if VC_CONDVAR_WAKEUP.load(Ordering::Relaxed) {
                    let (g, _) = FRAME_READY_CV
                        .wait_timeout(slot, Duration::from_millis(33))
                        .unwrap();
                    slot = g;
                } else {
                    drop(slot);
                    thread::sleep(Duration::from_millis(5));
                    slot = LATEST_FRAME.lock().unwrap();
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
        CAM_CLIENT_RAW.store(connected, Ordering::Relaxed);
        CAM_CLIENT_CONNECTED.store(connected, Ordering::Relaxed);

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
                    let need_recreate = writer
                        .as_ref()
                        .map(|w| aw != w.cx || ah != w.cy)
                        .unwrap_or(true);
                    if aw >= 16 && ah >= 16 && need_recreate {
                        writer = None;
                        match VideoQueueWriter::create(aw, ah, interval_100ns) {
                            Ok(nw) => {
                                last_hb = nw.heartbeat();
                                writer = Some(nw);
                            }
                            Err(e) => {
                                *CAM_CREATE_ERROR.lock().unwrap() = Some(e);
                                break;
                            }
                        }
                    }
                    if aw >= 16 && ah >= 16 {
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
                }
                IncomingFrame::Jpeg(jpeg) => {
                    if let Some((y, uv, w, h)) = decode_jpeg_to_nv12(&jpeg) {
                        let need_recreate = writer
                            .as_ref()
                            .map(|wr| w != wr.cx || h != wr.cy)
                            .unwrap_or(true);
                        if need_recreate {
                            writer = None;
                            if let Ok(nw) = VideoQueueWriter::create(w, h, interval_100ns) {
                                last_hb = nw.heartbeat();
                                writer = Some(nw);
                            } else {
                                break;
                            }
                        }
                        if let Some(w_mut) = writer.as_mut() {
                            w_mut.write_nv12(&y, w as usize, &uv, w as usize, gettime_100ns());
                            last_real_frame = Instant::now();
                        }
                    }
                }
                IncomingFrame::RawBgr {
                    data,
                    width,
                    height,
                } => {
                    let aw = align4(width);
                    let ah = align4(height);
                    if aw >= 16 && ah >= 16 && data.len() >= (aw as usize) * (ah as usize) * 3 {
                        let need_recreate = writer
                            .as_ref()
                            .map(|wr| aw != wr.cx || ah != wr.cy)
                            .unwrap_or(true);
                        if need_recreate {
                            writer = None;
                            if let Ok(nw) = VideoQueueWriter::create(aw, ah, interval_100ns) {
                                last_hb = nw.heartbeat();
                                writer = Some(nw);
                            } else {
                                break;
                            }
                        }
                        let (y, uv) = rgb_or_bgr_to_nv12(&data, aw as usize, ah as usize, true);
                        if let Some(w_mut) = writer.as_mut() {
                            w_mut.write_nv12(&y, aw as usize, &uv, aw as usize, gettime_100ns());
                            last_real_frame = Instant::now();
                        }
                    }
                }
            }
        } else if last_real_frame.elapsed() > REAL_FRAME_STALE_AFTER {
            if let Some(w_mut) = writer.as_mut() {
                w_mut.write_standby();
            }
        }
    }

    drop(mf_lib);
    drop(writer);
    ACTIVE_BACKEND_IS_MF.store(false, Ordering::Relaxed);
    CAM_CLIENT_RAW.store(false, Ordering::Relaxed);
    CAM_CLIENT_CONNECTED.store(false, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{offset_of, size_of};

    fn unique_test_queue_name() -> String {
        static SEQ: AtomicU64 = AtomicU64::new(1);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        format!("AwaCastVideoQueueTest_{}_{}", std::process::id(), seq)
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

    #[test]
    fn bench_vc_handoff_polling_vs_condvar() {
        for (label, use_cv) in [("legacy_5ms_poll", false), ("condvar_wakeup", true)] {
            set_condvar_wakeup(use_cv);
            *LATEST_FRAME.lock().unwrap() = None;
            let running = std::sync::Arc::new(AtomicBool::new(true));
            let r2 = running.clone();
            let consumer = thread::spawn(move || {
                let mut latencies = Vec::with_capacity(30);
                while r2.load(Ordering::Relaxed) || LATEST_FRAME.lock().unwrap().is_some() {
                    let item = if use_cv {
                        let mut g = LATEST_FRAME.lock().unwrap();
                        if g.is_none() {
                            g = FRAME_READY_CV
                                .wait_timeout(g, Duration::from_millis(20))
                                .unwrap()
                                .0;
                        }
                        g.take()
                    } else {
                        let v = LATEST_FRAME.lock().unwrap().take();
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
                assert!(avg < 2.0, "condvar wakeup should be sub-2ms, got {avg:.2}ms");
            }
        }
        set_condvar_wakeup(true);
    }
}
