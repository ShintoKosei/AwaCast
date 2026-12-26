// mediamtx.rs — local MediaMTX sidecar manager for ultra-low-latency push ingest
// (SRT Caller, RTMP / Enhanced RTMP, RTSP Client, WebRTC WHIP) with automatic
// loopback decode trigger into sender.rs.

use crate::resources::resource_path;
use crate::sender::{self, ExponentialBackoff, PreviewSink, StreamSource, sleep_interruptible};
use default_net::interface::Interface;
use serde::{Deserialize, Serialize};
use std::env;
use std::fs;
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::Duration;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn default_protocol() -> String {
    "srt".to_string()
}
fn default_rtsp_port() -> u16 {
    8554
}
fn default_srt_port() -> u16 {
    8890
}
fn default_rtmp_port() -> u16 {
    1935
}
fn default_whip_port() -> u16 {
    8889
}
fn default_whip_udp_port() -> u16 {
    8189
}
fn default_path() -> String {
    "awacast".to_string()
}
fn default_srt_latency_ms() -> u32 {
    50
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReceiverConfig {
    #[serde(default = "default_protocol")]
    pub protocol: String,
    #[serde(default = "default_rtsp_port")]
    pub rtsp_port: u16,
    #[serde(default = "default_srt_port")]
    pub srt_port: u16,
    #[serde(default = "default_rtmp_port")]
    pub rtmp_port: u16,
    #[serde(default = "default_whip_port")]
    pub whip_port: u16,
    #[serde(default = "default_whip_udp_port")]
    pub whip_udp_port: u16,
    #[serde(default = "default_path")]
    pub path: String,
    #[serde(default)]
    pub srt_passphrase: String,
    #[serde(default = "default_srt_latency_ms")]
    pub srt_latency_ms: u32,
    #[serde(default)]
    pub auth_user: String,
    #[serde(default)]
    pub auth_pass: String,
    #[serde(default)]
    pub bind_loopback_only: bool,
}

impl Default for ReceiverConfig {
    fn default() -> Self {
        Self {
            protocol: default_protocol(),
            rtsp_port: default_rtsp_port(),
            srt_port: default_srt_port(),
            rtmp_port: default_rtmp_port(),
            whip_port: default_whip_port(),
            whip_udp_port: default_whip_udp_port(),
            path: default_path(),
            srt_passphrase: String::new(),
            srt_latency_ms: default_srt_latency_ms(),
            auth_user: String::new(),
            auth_pass: String::new(),
            bind_loopback_only: false,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct PushUrls {
    pub primary: String,
    pub srt: String,
    pub rtmp: String,
    pub rtsp: String,
    pub whip: String,
    pub usb_primary: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ReceiverStatus {
    pub mediamtx_available: bool,
    pub mediamtx_path: Option<String>,
    pub expected_path: String,
    pub running: bool,
    pub publisher_connected: bool,
    pub protocol: String,
    pub local_ip: String,
    pub usb_tether_ip: Option<String>,
    pub adb_reverse_active: bool,
    pub adb_reverse_device: Option<String>,
    pub push_url: String,
    pub push_urls: PushUrls,
    pub usb_push_url: Option<String>,
    pub active_port: u16,
    pub path: String,
    pub auth_enabled: bool,
    pub bind_loopback_only: bool,
    pub error: Option<String>,
}

struct ActiveReceiver {
    config: ReceiverConfig,
    local_ip: String,
    usb_tether_ip: Option<String>,
    adb_reverse_active: Arc<AtomicBool>,
    adb_reverse_device: Arc<Mutex<Option<String>>>,
    api_port: u16,
    push_urls: PushUrls,
    config_file: PathBuf,
    child: Arc<Mutex<Option<Child>>>,
    #[cfg(windows)]
    _job: Option<win_job::KillOnCloseJob>,
    stop_flag: Arc<AtomicBool>,
    monitor_exited: Arc<AtomicBool>,
    publisher_connected: Arc<AtomicBool>,
    error: Arc<Mutex<Option<String>>>,
    monitor_handle: Option<JoinHandle<()>>,
}

impl Drop for ActiveReceiver {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        if let Some(mut child) = lock_unpoisoned(&self.child).take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = fs::remove_file(&self.config_file);
    }
}

static RECEIVER_LIFECYCLE_LOCK: Mutex<()> = Mutex::new(());
static ACTIVE_RECEIVER: Mutex<Option<ActiveReceiver>> = Mutex::new(None);
static LAST_ERROR: Mutex<Option<String>> = Mutex::new(None);

#[cfg(windows)]
mod win_job {
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;
    use std::ptr;

    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: u32 = 9;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;

    #[repr(C)]
    #[derive(Default)]
    struct IoCounters {
        read_operation_count: u64,
        write_operation_count: u64,
        other_operation_count: u64,
        read_transfer_count: u64,
        write_transfer_count: u64,
        other_transfer_count: u64,
    }

    #[repr(C)]
    #[derive(Default)]
    struct JobObjectBasicLimitInformation {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        minimum_working_set_size: usize,
        maximum_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct JobObjectExtendedLimitInformation {
        basic_limit_information: JobObjectBasicLimitInformation,
        io_info: IoCounters,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateJobObjectW(lp_job_attributes: *mut c_void, lp_name: *const u16) -> *mut c_void;
        fn SetInformationJobObject(
            h_job: *mut c_void,
            job_object_information_class: u32,
            lp_job_object_information: *const c_void,
            cb_job_object_information_length: u32,
        ) -> i32;
        fn AssignProcessToJobObject(h_job: *mut c_void, h_process: *mut c_void) -> i32;
        fn CloseHandle(h_object: *mut c_void) -> i32;
    }

    pub struct KillOnCloseJob {
        handle: *mut c_void,
    }

    // Win32 job handle is process-wide and safe to drop from any thread.
    unsafe impl Send for KillOnCloseJob {}
    unsafe impl Sync for KillOnCloseJob {}

    impl KillOnCloseJob {
        pub fn attach(child: &Child) -> Option<Self> {
            unsafe {
                let job = CreateJobObjectW(ptr::null_mut(), ptr::null());
                if job.is_null() {
                    return None;
                }
                let mut info = JobObjectExtendedLimitInformation::default();
                info.basic_limit_information.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let ok = SetInformationJobObject(
                    job,
                    JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
                    (&info as *const JobObjectExtendedLimitInformation).cast::<c_void>(),
                    size_of::<JobObjectExtendedLimitInformation>() as u32,
                );
                if ok == 0 {
                    CloseHandle(job);
                    return None;
                }
                let assigned = AssignProcessToJobObject(job, child.as_raw_handle());
                if assigned == 0 {
                    CloseHandle(job);
                    return None;
                }
                Some(Self { handle: job })
            }
        }
    }

    impl Drop for KillOnCloseJob {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                unsafe {
                    CloseHandle(self.handle);
                }
                self.handle = ptr::null_mut();
            }
        }
    }
}

pub fn expected_mediamtx_path() -> PathBuf {
    let exe_dir = env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));
    exe_dir.join("mediamtx").join("mediamtx.exe")
}

/// Searches for `mediamtx.exe` in priority order:
/// 1. Same directory as `awacast-core.exe`
/// 2. `<exe_dir>/mediamtx/mediamtx.exe`
/// 3. Environment variable `AWC_MEDIAMTX_PATH`
/// 4. Dev resource fallback (`third_party/mediamtx/mediamtx.exe`, `resources::resource_path`)
/// 5. System `PATH`
pub fn find_mediamtx_exe() -> Option<PathBuf> {
    let exe_dir = env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()));

    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(dir) = exe_dir {
        candidates.push(dir.join("mediamtx.exe"));
        candidates.push(dir.join("mediamtx").join("mediamtx.exe"));
    }
    if let Ok(env_path) = env::var("AWC_MEDIAMTX_PATH") {
        let trimmed = env_path.trim();
        if !trimmed.is_empty() {
            candidates.push(PathBuf::from(trimmed));
        }
    }
    candidates.push(resource_path("mediamtx.exe"));
    candidates.push(resource_path("mediamtx/mediamtx.exe"));

    for path in candidates {
        if path.is_file() {
            return Some(path);
        }
    }

    if let Ok(path_var) = env::var("PATH") {
        for dir in env::split_paths(&path_var) {
            let p = dir.join("mediamtx.exe");
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

pub fn detect_local_ipv4() -> String {
    detect_network_ips().0
}

fn is_usable_ipv4(ip: Ipv4Addr) -> bool {
    !ip.is_loopback() && !ip.is_unspecified() && !ip.is_link_local()
}

fn is_usb_tether_interface(iface: &Interface, ip: Ipv4Addr) -> bool {
    let mut meta = iface.name.to_ascii_lowercase();
    if let Some(f) = iface.friendly_name.as_deref() {
        meta.push(' ');
        meta.push_str(&f.to_ascii_lowercase());
    }
    if let Some(d) = iface.description.as_deref() {
        meta.push(' ');
        meta.push_str(&d.to_ascii_lowercase());
    }
    if meta.contains("rndis")
        || meta.contains("usb")
        || meta.contains("android")
        || meta.contains("tether")
    {
        return true;
    }
    let octets = ip.octets();
    // Standard Android USB tethering (192.168.42.x) or iOS/hotspot RNDIS (172.20.10.x)
    (octets[0] == 192 && octets[1] == 168 && octets[2] == 42)
        || (octets[0] == 172 && octets[1] == 20 && octets[2] == 10)
}

/// Detects `(lan_wifi_ipv4, optional_usb_rndis_tether_ipv4)` across local interfaces.
pub fn detect_network_ips() -> (String, Option<String>) {
    let mut lan_ip: Option<String> = None;
    let mut usb_ip: Option<String> = None;

    if let Ok(iface) = Interface::default()
        && let Some(ip) = iface.ipv4.iter().map(|n| n.addr).find(|&ip| is_usable_ipv4(ip))
    {
        if is_usb_tether_interface(&iface, ip) {
            usb_ip = Some(ip.to_string());
        } else {
            lan_ip = Some(ip.to_string());
        }
    }

    for iface in default_net::get_interfaces() {
        for net in &iface.ipv4 {
            let ip = net.addr;
            if !is_usable_ipv4(ip) {
                continue;
            }
            let ip_str = ip.to_string();
            if is_usb_tether_interface(&iface, ip) {
                if usb_ip.is_none() && lan_ip.as_deref() != Some(ip_str.as_str()) {
                    usb_ip = Some(ip_str);
                }
            } else if lan_ip.is_none() {
                lan_ip = Some(ip_str);
            }
        }
    }

    let primary = lan_ip
        .or_else(|| usb_ip.clone())
        .unwrap_or_else(|| Ipv4Addr::LOCALHOST.to_string());
    if usb_ip.as_deref() == Some(primary.as_str()) {
        usb_ip = None;
    }
    (primary, usb_ip)
}

pub fn normalize_stream_path(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .trim_matches('/')
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .collect();
    if cleaned.is_empty() {
        default_path()
    } else {
        cleaned
    }
}

pub fn normalize_protocol(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "rtmp" | "enhanced_rtmp" => "rtmp".to_string(),
        "rtsp" | "rtsp_server" => "rtsp".to_string(),
        "whip" | "webrtc" | "webrtc_whip" => "whip".to_string(),
        _ => "srt".to_string(),
    }
}

fn percent_encode(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

fn yaml_escape(raw: &str) -> String {
    // YAML 1.2 double-quoted scalars are a strict superset of JSON strings;
    // delegating to serde_json guarantees escaping of `\r`, `\n`, `\0`, `"`, `\`, and control chars.
    let encoded = serde_json::to_string(raw).unwrap_or_else(|_| "\"\"".to_string());
    encoded
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or("")
        .to_string()
}

fn validate_secret_field(field: &str, raw: &str, max_len: usize) -> Result<(), String> {
    if raw.len() > max_len {
        return Err(format!("{field} exceeds maximum length ({max_len})"));
    }
    if raw.chars().any(|c| c.is_control()) {
        return Err(format!("{field} must not contain control characters or newlines"));
    }
    Ok(())
}

pub fn validate_receiver_config(cfg: &ReceiverConfig) -> Result<(), String> {
    let user = cfg.auth_user.trim();
    let pass = cfg.auth_pass.as_str();
    if user.is_empty() != pass.is_empty() {
        return Err("auth_user and auth_pass must both be set or both be empty".to_string());
    }
    validate_secret_field("auth_user", user, 128)?;
    validate_secret_field("auth_pass", pass, 128)?;
    if !cfg.srt_passphrase.is_empty() {
        validate_secret_field("srt_passphrase", &cfg.srt_passphrase, 79)?;
        if cfg.srt_passphrase.len() < 10 {
            return Err("srt_passphrase must be between 10 and 79 characters".to_string());
        }
    }
    for (label, port) in [
        ("rtsp_port", cfg.rtsp_port),
        ("srt_port", cfg.srt_port),
        ("rtmp_port", cfg.rtmp_port),
        ("whip_port", cfg.whip_port),
        ("whip_udp_port", cfg.whip_udp_port),
    ] {
        if port != 0 && port < 1024 {
            return Err(format!("{label} must be in range 1024..=65535 (got {port})"));
        }
    }
    let proto = normalize_protocol(&cfg.protocol);
    let eff_rtsp = if cfg.rtsp_port == 0 { default_rtsp_port() } else { cfg.rtsp_port };
    let eff_rtmp = if cfg.rtmp_port == 0 { default_rtmp_port() } else { cfg.rtmp_port };
    let eff_whip = if cfg.whip_port == 0 { default_whip_port() } else { cfg.whip_port };
    if proto == "rtmp" && eff_rtmp == eff_rtsp {
        return Err(format!(
            "rtmp_port ({eff_rtmp}) must not collide with internal rtsp_port ({eff_rtsp})"
        ));
    }
    if proto == "whip" && eff_whip == eff_rtsp {
        return Err(format!(
            "whip_port ({eff_whip}) must not collide with internal rtsp_port ({eff_rtsp})"
        ));
    }
    Ok(())
}

fn private_runtime_dir() -> PathBuf {
    #[cfg(windows)]
    if let Ok(local_app_data) = env::var("LOCALAPPDATA") {
        let dir = PathBuf::from(local_app_data).join("AwaCast").join("runtime");
        if fs::create_dir_all(&dir).is_ok() {
            return dir;
        }
    }
    let dir = env::temp_dir().join("awacast-runtime");
    let _ = fs::create_dir_all(&dir);
    dir
}

fn cleanup_orphan_config_files_in(dir: &Path) -> usize {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let mut removed = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with("awc-mediamtx-")
            && name.ends_with(".yml")
            && fs::remove_file(&path).is_ok()
        {
            removed += 1;
        }
    }
    removed
}

fn write_unique_config_file(api_port: u16, yaml: &str) -> Result<PathBuf, String> {
    use std::io::Write;
    let dir = private_runtime_dir();
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    for attempt in 0u32..8 {
        let candidate = dir.join(format!("awc-mediamtx-{pid}-{api_port}-{nanos:x}-{attempt}.yml"));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(mut file) => {
                file.write_all(yaml.as_bytes()).map_err(|e| {
                    let _ = fs::remove_file(&candidate);
                    format!("failed to write MediaMTX config: {e}")
                })?;
                return Ok(candidate);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("failed to create MediaMTX config: {e}")),
        }
    }
    Err("failed to allocate unique MediaMTX config file".to_string())
}

/// Builds ready-to-copy push URLs for all 4 supported ingest protocols.
pub fn build_push_urls(cfg: &ReceiverConfig, local_ip: &str) -> PushUrls {
    build_push_urls_with_usb(cfg, local_ip, None)
}

/// Builds ready-to-copy push URLs with optional USB RNDIS IP for UDP protocols (SRT / WHIP).
pub fn build_push_urls_with_usb(
    cfg: &ReceiverConfig,
    local_ip: &str,
    usb_tether_ip: Option<&str>,
) -> PushUrls {
    let path = normalize_stream_path(&cfg.path);
    let proto = normalize_protocol(&cfg.protocol);
    let host = if local_ip.trim().is_empty() {
        "127.0.0.1"
    } else {
        local_ip.trim()
    };

    let user = cfg.auth_user.trim();
    let pass = cfg.auth_pass.as_str();
    let has_auth = !user.is_empty();
    let auth_prefix = if has_auth {
        if pass.is_empty() {
            format!("{}@", percent_encode(user))
        } else {
            format!("{}:{}@", percent_encode(user), percent_encode(pass))
        }
    } else {
        String::new()
    };

    let srt_streamid = if has_auth {
        format!(
            "publish:{path}:{}:{}",
            percent_encode(user),
            percent_encode(pass)
        )
    } else {
        format!("publish:{path}")
    };
    let srt_latency = cfg.srt_latency_ms.clamp(20, 2000);
    let build_srt = |h: &str| {
        let mut s = format!(
            "srt://{h}:{}?streamid={srt_streamid}&latency={srt_latency}",
            cfg.srt_port
        );
        if !cfg.srt_passphrase.is_empty() {
            s.push_str(&format!("&passphrase={}", percent_encode(&cfg.srt_passphrase)));
        }
        s
    };

    let srt = build_srt(host);
    let rtmp = format!("rtmp://{auth_prefix}{host}:{}/{path}", cfg.rtmp_port);
    let rtsp = format!("rtsp://{auth_prefix}{host}:{}/{path}", cfg.rtsp_port);
    let whip = format!("http://{host}:{}/{path}/whip", cfg.whip_port);
    let usb_host = usb_tether_ip.map(str::trim).filter(|s| !s.is_empty());

    let (primary, usb_primary) = match proto.as_str() {
        "rtmp" => (
            rtmp.clone(),
            Some(format!(
                "rtmp://{auth_prefix}127.0.0.1:{}/{path}",
                cfg.rtmp_port
            )),
        ),
        "rtsp" => (
            rtsp.clone(),
            Some(format!(
                "rtsp://{auth_prefix}127.0.0.1:{}/{path}",
                cfg.rtsp_port
            )),
        ),
        "whip" => (
            whip.clone(),
            usb_host.map(|h| format!("http://{h}:{}/{path}/whip", cfg.whip_port)),
        ),
        _ => (srt.clone(), usb_host.map(build_srt)),
    };

    PushUrls {
        primary,
        srt,
        rtmp,
        rtsp,
        whip,
        usb_primary,
    }
}

/// Generates an ultra-low-latency MediaMTX YAML configuration:
/// - Disables HLS, recording, metrics, pprof, playback
/// - Caps `writeQueueSize: 512`
/// - Exposes localhost-only Control API on `api_port`
/// - Populates `webrtcAdditionalHosts` with `local_ip` for STUN-less LAN WHIP
pub fn generate_mediamtx_yaml(cfg: &ReceiverConfig, api_port: u16, local_ip: &str) -> String {
    generate_mediamtx_yaml_with_hosts(cfg, api_port, local_ip, None)
}

pub fn generate_mediamtx_yaml_with_hosts(
    cfg: &ReceiverConfig,
    api_port: u16,
    local_ip: &str,
    usb_tether_ip: Option<&str>,
) -> String {
    let path = normalize_stream_path(&cfg.path);
    let proto = normalize_protocol(&cfg.protocol);
    let enable_rtmp = if proto == "rtmp" { "yes" } else { "no" };
    let enable_srt = if proto == "srt" { "yes" } else { "no" };
    let enable_whip = if proto == "whip" { "yes" } else { "no" };

    let mut host_entries: Vec<String> = Vec::new();
    if !cfg.bind_loopback_only {
        let primary_ip = local_ip.trim();
        if !primary_ip.is_empty() && primary_ip != "127.0.0.1" {
            host_entries.push(format!("\"{}\"", yaml_escape(primary_ip)));
        }
        if let Some(tip) = usb_tether_ip
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "127.0.0.1")
        {
            let formatted = format!("\"{}\"", yaml_escape(tip));
            if !host_entries.contains(&formatted) {
                host_entries.push(formatted);
            }
        }
    }
    let additional_hosts = format!("[{}]", host_entries.join(", "));

    let user = cfg.auth_user.trim();
    let pass = cfg.auth_pass.as_str();
    let has_auth = !user.is_empty() && !pass.is_empty();
    let bind_prefix = if cfg.bind_loopback_only {
        "127.0.0.1"
    } else {
        ""
    };
    // Internal RTSP loopback relay MUST NOT expose 0.0.0.0:8554 when another ingest protocol is active.
    let rtsp_bind_prefix = if proto == "rtsp" && !cfg.bind_loopback_only {
        ""
    } else {
        "127.0.0.1"
    };
    let publisher_ips = if cfg.bind_loopback_only {
        "['127.0.0.1', '::1']"
    } else {
        "[]"
    };

    let auth_users_block = if has_auth {
        // Place authenticated publisher rule first so `adb reverse` (127.0.0.1)
        // with valid credentials matches publish, while localhost loopback reader/API
        // still works without credentials.
        format!(
            "  - user: \"{}\"\n\
             \x20   pass: \"{}\"\n\
             \x20   ips: {publisher_ips}\n\
             \x20   permissions:\n\
             \x20     - action: publish\n\
             \x20       path: \"{}\"\n\
             \x20 - user: any\n\
             \x20   pass:\n\
             \x20   ips: ['127.0.0.1', '::1']\n\
             \x20   permissions:\n\
             \x20     - action: read\n\
             \x20       path: \"{}\"\n\
             \x20     - action: api\n",
            yaml_escape(user),
            yaml_escape(pass),
            yaml_escape(&path),
            yaml_escape(&path),
        )
    } else if cfg.bind_loopback_only {
        // Loopback-only mode without credentials: strictly restrict publish + read + api to localhost.
        format!(
            "  - user: any\n\
             \x20   pass:\n\
             \x20   ips: ['127.0.0.1', '::1']\n\
             \x20   permissions:\n\
             \x20     - action: publish\n\
             \x20       path: \"{}\"\n\
             \x20     - action: read\n\
             \x20       path: \"{}\"\n\
             \x20     - action: api\n",
            yaml_escape(&path),
            yaml_escape(&path),
        )
    } else {
        // Unauthenticated LAN mode: grant localhost publish + read + api so `adb reverse`
        // (arriving from 127.0.0.1) is never shadowed by a read-only localhost rule.
        format!(
            "  - user: any\n\
             \x20   pass:\n\
             \x20   ips: ['127.0.0.1', '::1']\n\
             \x20   permissions:\n\
             \x20     - action: publish\n\
             \x20       path: \"{}\"\n\
             \x20     - action: read\n\
             \x20       path: \"{}\"\n\
             \x20     - action: api\n\
             \x20 - user: any\n\
             \x20   pass:\n\
             \x20   ips: []\n\
             \x20   permissions:\n\
             \x20     - action: publish\n\
             \x20       path: \"{}\"\n",
            yaml_escape(&path),
            yaml_escape(&path),
            yaml_escape(&path),
        )
    };

    let srt_pass_line = if proto == "srt" && !cfg.srt_passphrase.is_empty() {
        format!(
            "    srtPublishPassphrase: \"{}\"\n",
            yaml_escape(&cfg.srt_passphrase)
        )
    } else {
        String::new()
    };

    format!(
        "logLevel: warn\n\
         api: yes\n\
         apiAddress: 127.0.0.1:{api_port}\n\
         metrics: no\n\
         pprof: no\n\
         playback: no\n\
         hls: no\n\
         moq: no\n\
         writeQueueSize: 512\n\
         \n\
         rtsp: yes\n\
         rtspTransports: [udp, tcp]\n\
         rtspAddress: {rtsp_bind_prefix}:{rtsp_port}\n\
         \n\
         rtmp: {enable_rtmp}\n\
         rtmpAddress: {bind_prefix}:{rtmp_port}\n\
         \n\
         srt: {enable_srt}\n\
         srtAddress: {bind_prefix}:{srt_port}\n\
         \n\
         webrtc: {enable_whip}\n\
         webrtcAddress: {bind_prefix}:{whip_port}\n\
         webrtcLocalUDPAddress: {bind_prefix}:{whip_udp_port}\n\
         webrtcAdditionalHosts: {additional_hosts}\n\
         \n\
         authMethod: internal\n\
         authInternalUsers:\n\
         {auth_users_block}\n\
         paths:\n\
         \x20 \"{path_esc}\":\n\
         \x20   record: no\n\
         {srt_pass_line}",
        api_port = api_port,
        rtsp_bind_prefix = rtsp_bind_prefix,
        rtsp_port = cfg.rtsp_port,
        enable_rtmp = enable_rtmp,
        bind_prefix = bind_prefix,
        rtmp_port = cfg.rtmp_port,
        enable_srt = enable_srt,
        srt_port = cfg.srt_port,
        enable_whip = enable_whip,
        whip_port = cfg.whip_port,
        whip_udp_port = cfg.whip_udp_port,
        additional_hosts = additional_hosts,
        path_esc = yaml_escape(&path),
        auth_users_block = auth_users_block,
        srt_pass_line = srt_pass_line,
    )
}

/// Parses MediaMTX `/v3/paths/get/<name>` JSON payload to determine if a publisher is active.
pub fn parse_mediamtx_path_ready(body: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v.get("ready").and_then(|r| r.as_bool()))
        .unwrap_or(false)
}

fn active_protocol_port(cfg: &ReceiverConfig) -> u16 {
    match normalize_protocol(&cfg.protocol).as_str() {
        "rtmp" => cfg.rtmp_port,
        "rtsp" => cfg.rtsp_port,
        "whip" => cfg.whip_port,
        _ => cfg.srt_port,
    }
}

fn pick_free_localhost_port_excluding(excluded: &[u16]) -> Result<u16, String> {
    let mut held = Vec::new();
    for _ in 0..16 {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .map_err(|e| format!("failed to reserve MediaMTX API port: {e}"))?;
        let port = listener
            .local_addr()
            .map_err(|e| format!("failed to read reserved API port: {e}"))?
            .port();
        if !excluded.contains(&port) {
            return Ok(port);
        }
        held.push(listener);
    }
    Err("failed to reserve non-colliding MediaMTX API port".to_string())
}

pub fn is_receiver_running() -> bool {
    lock_unpoisoned(&ACTIVE_RECEIVER)
        .as_ref()
        .is_some_and(|a| !a.monitor_exited.load(Ordering::Acquire))
}

pub fn set_adb_reverse_state(active: bool, device_id: Option<String>) {
    let guard = lock_unpoisoned(&ACTIVE_RECEIVER);
    if let Some(rec) = guard.as_ref() {
        rec.adb_reverse_active.store(active, Ordering::Release);
        *lock_unpoisoned(&rec.adb_reverse_device) = if active { device_id } else { None };
    }
}

pub fn receiver_status() -> ReceiverStatus {
    let exe = find_mediamtx_exe();
    let expected = expected_mediamtx_path().to_string_lossy().to_string();
    let guard = lock_unpoisoned(&ACTIVE_RECEIVER);
    if let Some(active) = guard.as_ref() {
        let proto = normalize_protocol(&active.config.protocol);
        let err = lock_unpoisoned(&active.error).clone();
        let running = !active.monitor_exited.load(Ordering::Acquire);
        let rev_active = active.adb_reverse_active.load(Ordering::Acquire);
        let rev_dev = lock_unpoisoned(&active.adb_reverse_device).clone();
        ReceiverStatus {
            mediamtx_available: exe.is_some(),
            mediamtx_path: exe.map(|p| p.to_string_lossy().to_string()),
            expected_path: expected,
            running,
            publisher_connected: running && active.publisher_connected.load(Ordering::Acquire),
            protocol: proto,
            local_ip: active.local_ip.clone(),
            usb_tether_ip: active.usb_tether_ip.clone(),
            adb_reverse_active: rev_active,
            adb_reverse_device: rev_dev,
            push_url: active.push_urls.primary.clone(),
            push_urls: active.push_urls.clone(),
            usb_push_url: active.push_urls.usb_primary.clone(),
            active_port: active_protocol_port(&active.config),
            path: normalize_stream_path(&active.config.path),
            auth_enabled: !active.config.auth_user.trim().is_empty() && !active.config.auth_pass.is_empty(),
            bind_loopback_only: active.config.bind_loopback_only,
            error: err,
        }
    } else {
        let (local_ip, usb_tether_ip) = detect_network_ips();
        let default_cfg = ReceiverConfig::default();
        let urls = build_push_urls_with_usb(&default_cfg, &local_ip, usb_tether_ip.as_deref());
        ReceiverStatus {
            mediamtx_available: exe.is_some(),
            mediamtx_path: exe.map(|p| p.to_string_lossy().to_string()),
            expected_path: expected,
            running: false,
            publisher_connected: false,
            protocol: default_cfg.protocol.clone(),
            local_ip,
            usb_tether_ip,
            adb_reverse_active: false,
            adb_reverse_device: None,
            push_url: urls.primary.clone(),
            push_urls: urls,
            usb_push_url: None,
            active_port: active_protocol_port(&default_cfg),
            path: normalize_stream_path(&default_cfg.path),
            auth_enabled: false,
            bind_loopback_only: false,
            error: lock_unpoisoned(&LAST_ERROR).clone(),
        }
    }
}

pub fn start_receiver(
    mut cfg: ReceiverConfig,
    preview_tx: PreviewSink,
) -> Result<ReceiverStatus, String> {
    let _lifecycle = lock_unpoisoned(&RECEIVER_LIFECYCLE_LOCK);
    stop_receiver_locked();
    // Clean any orphan plaintext MediaMTX YAML left behind by a previous abnormal exit.
    let _ = cleanup_orphan_config_files_in(&private_runtime_dir());
    // Ensure any active pull stream releases ports/decoder before receiver starts.
    sender::stop_sender_and_wait(Duration::from_millis(600));
    *lock_unpoisoned(&LAST_ERROR) = None;

    let Some(exe_path) = find_mediamtx_exe() else {
        let expected = expected_mediamtx_path();
        let msg = format!(
            "mediamtx.exe not found. Place it at: {}",
            expected.to_string_lossy()
        );
        *lock_unpoisoned(&LAST_ERROR) = Some(msg.clone());
        return Err(msg);
    };

    cfg.protocol = normalize_protocol(&cfg.protocol);
    cfg.path = normalize_stream_path(&cfg.path);
    if let Err(err) = validate_receiver_config(&cfg) {
        *lock_unpoisoned(&LAST_ERROR) = Some(err.clone());
        return Err(err);
    }
    if cfg.rtsp_port == 0 {
        cfg.rtsp_port = default_rtsp_port();
    }
    if cfg.srt_port == 0 {
        cfg.srt_port = default_srt_port();
    }
    if cfg.rtmp_port == 0 {
        cfg.rtmp_port = default_rtmp_port();
    }
    if cfg.whip_port == 0 {
        cfg.whip_port = default_whip_port();
    }
    if cfg.whip_udp_port == 0 {
        cfg.whip_udp_port = default_whip_udp_port();
    }

    let api_port = pick_free_localhost_port_excluding(&[
        cfg.rtsp_port,
        cfg.srt_port,
        cfg.rtmp_port,
        cfg.whip_port,
        cfg.whip_udp_port,
    ])?;
    let (local_ip, usb_tether_ip) = detect_network_ips();
    let yaml = generate_mediamtx_yaml_with_hosts(
        &cfg,
        api_port,
        &local_ip,
        usb_tether_ip.as_deref(),
    );
    let config_file = write_unique_config_file(api_port, &yaml)?;

    let mut cmd = Command::new(&exe_path);
    cmd.arg(&config_file)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    if let Some(parent) = exe_path.parent() {
        cmd.current_dir(parent);
    }

    let child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let _ = fs::remove_file(&config_file);
            let msg = format!("failed to launch mediamtx: {e}");
            *lock_unpoisoned(&LAST_ERROR) = Some(msg.clone());
            return Err(msg);
        }
    };

    #[cfg(windows)]
    let job = win_job::KillOnCloseJob::attach(&child);

    let push_urls = build_push_urls_with_usb(&cfg, &local_ip, usb_tether_ip.as_deref());
    let stop_flag = Arc::new(AtomicBool::new(false));
    let monitor_exited = Arc::new(AtomicBool::new(false));
    let publisher_connected = Arc::new(AtomicBool::new(false));
    let adb_reverse_active = Arc::new(AtomicBool::new(false));
    let adb_reverse_device = Arc::new(Mutex::new(None::<String>));
    let error_slot = Arc::new(Mutex::new(None::<String>));
    let child_arc = Arc::new(Mutex::new(Some(child)));

    let monitor_stop = Arc::clone(&stop_flag);
    let monitor_done = Arc::clone(&monitor_exited);
    let monitor_pub = Arc::clone(&publisher_connected);
    let monitor_err = Arc::clone(&error_slot);
    let monitor_child = Arc::clone(&child_arc);
    let path_name = cfg.path.clone();
    let rtsp_port = cfg.rtsp_port;

    let monitor_handle = match thread::Builder::new()
        .name("mediamtx-monitor".to_string())
        .spawn(move || {
            run_mediamtx_monitor(
                api_port,
                rtsp_port,
                path_name,
                preview_tx,
                monitor_stop,
                monitor_pub,
                monitor_err,
                monitor_child,
            );
            monitor_done.store(true, Ordering::Release);
        }) {
        Ok(h) => h,
        Err(e) => {
            stop_flag.store(true, Ordering::Release);
            if let Some(mut c) = lock_unpoisoned(&child_arc).take() {
                let _ = c.kill();
                let _ = c.wait();
            }
            let _ = fs::remove_file(&config_file);
            let msg = format!("failed to spawn MediaMTX monitor thread: {e}");
            *lock_unpoisoned(&LAST_ERROR) = Some(msg.clone());
            return Err(msg);
        }
    };

    let safe_push = sender::redact_url_credentials(&push_urls.primary);
    let safe_usb = push_urls.usb_primary.as_deref().map(sender::redact_url_credentials);
    println!(
        "mediamtx: receiver started (proto={}, api=127.0.0.1:{}, loopback_only={}, auth={}, push={}, usb={:?})",
        cfg.protocol,
        api_port,
        cfg.bind_loopback_only,
        !cfg.auth_user.trim().is_empty(),
        safe_push,
        safe_usb
    );

    *lock_unpoisoned(&ACTIVE_RECEIVER) = Some(ActiveReceiver {
        config: cfg,
        local_ip,
        usb_tether_ip,
        adb_reverse_active,
        adb_reverse_device,
        api_port,
        push_urls,
        config_file,
        child: child_arc,
        #[cfg(windows)]
        _job: job,
        stop_flag,
        monitor_exited,
        publisher_connected,
        error: error_slot,
        monitor_handle: Some(monitor_handle),
    });

    Ok(receiver_status())
}

pub fn stop_receiver() {
    let _lifecycle = lock_unpoisoned(&RECEIVER_LIFECYCLE_LOCK);
    stop_receiver_locked();
}

fn stop_receiver_locked() {
    let active = lock_unpoisoned(&ACTIVE_RECEIVER).take();
    let Some(mut active) = active else {
        return;
    };

    // 1. Signal stop and kill MediaMTX IMMEDIATELY to release ports & unblock any HTTP poll.
    active.stop_flag.store(true, Ordering::Release);
    if let Some(mut child) = lock_unpoisoned(&active.child).take() {
        let _ = child.kill();
        let _ = child.wait();
    }

    // 2. Stop any loopback decoder task (even if publisher_connected hadn't flipped yet).
    let had_pub = active.publisher_connected.swap(false, Ordering::AcqRel);
    if had_pub || sender::sender_is_running() {
        sender::stop_sender();
    }

    // 3. Bounded wait for monitor thread (> 250ms HTTP client timeout so normal teardown always joins cleanly).
    if let Some(handle) = active.monitor_handle.take() {
        let wait_start = std::time::Instant::now();
        while !active.monitor_exited.load(Ordering::Acquire)
            && wait_start.elapsed() < Duration::from_millis(500)
        {
            thread::sleep(Duration::from_millis(5));
        }
        if active.monitor_exited.load(Ordering::Acquire) {
            let _ = handle.join();
        }
    }

    // Close any race where the monitor thread triggered loopback start right as stop_flag flipped.
    if sender::sender_is_running() {
        sender::stop_sender();
    }

    let _ = fs::remove_file(&active.config_file);
    println!("mediamtx: receiver stopped (api_port={})", active.api_port);
}

#[allow(clippy::too_many_arguments)]
fn run_mediamtx_monitor(
    api_port: u16,
    rtsp_port: u16,
    path_name: String,
    preview_tx: PreviewSink,
    stop_flag: Arc<AtomicBool>,
    publisher_connected: Arc<AtomicBool>,
    error_slot: Arc<Mutex<Option<String>>>,
    child_arc: Arc<Mutex<Option<Child>>>,
) {
    let client = match reqwest::blocking::Client::builder()
        .timeout(Duration::from_millis(250))
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            let msg = format!("MediaMTX monitor client error: {e}");
            *lock_unpoisoned(&error_slot) = Some(msg.clone());
            *lock_unpoisoned(&LAST_ERROR) = Some(msg);
            return;
        }
    };

    let api_url = format!("http://127.0.0.1:{api_port}/v3/paths/get/{path_name}");
    let loopback_rtsp_url = format!("rtsp://127.0.0.1:{rtsp_port}/{path_name}");
    let mut loopback_started = false;
    let mut loopback_retry_backoff =
        ExponentialBackoff::new(Duration::from_millis(200), Duration::from_millis(2000));
    let mut next_loopback_attempt = std::time::Instant::now();

    while !stop_flag.load(Ordering::Acquire) {
        // Check if MediaMTX exited unexpectedly.
        {
            let mut guard = lock_unpoisoned(&child_arc);
            if let Some(child) = guard.as_mut()
                && let Ok(Some(status)) = child.try_wait()
            {
                let msg = format!("mediamtx exited unexpectedly ({status})");
                eprintln!("mediamtx: {msg}");
                *lock_unpoisoned(&error_slot) = Some(msg.clone());
                *lock_unpoisoned(&LAST_ERROR) = Some(msg);
                if loopback_started || sender::sender_is_running() {
                    sender::stop_sender();
                }
                publisher_connected.store(false, Ordering::Release);
                return;
            }
        }

        let is_ready = match client.get(&api_url).send() {
            Ok(resp) if resp.status().is_success() => resp
                .text()
                .ok()
                .is_some_and(|body| parse_mediamtx_path_ready(&body)),
            _ => false,
        };

        if stop_flag.load(Ordering::Acquire) {
            break;
        }

        if is_ready {
            publisher_connected.store(true, Ordering::Release);
            let sender_running = sender::sender_is_running();
            let sender_stopping = sender::sender_is_stopping();
            if sender_running {
                loopback_started = true;
                loopback_retry_backoff.reset();
            } else if !sender_stopping
                && (!loopback_started || std::time::Instant::now() >= next_loopback_attempt)
            {
                // Force ultra-low-latency loopback decode (nobuffer + low_delay + tcp_nodelay=1).
                sender::set_low_latency_mode(true);
                if sender::start_sender_with_options(
                    StreamSource::Rtsp,
                    loopback_rtsp_url.clone(),
                    sender::StreamStartOptions {
                        is_push_receiver: true,
                        ..Default::default()
                    },
                    preview_tx.clone(),
                ) {
                    loopback_started = true;
                    next_loopback_attempt =
                        std::time::Instant::now() + loopback_retry_backoff.next_delay();
                    println!(
                        "mediamtx: publisher ready -> loopback decode started ({loopback_rtsp_url})"
                    );
                } else {
                    loopback_started = true;
                    next_loopback_attempt =
                        std::time::Instant::now() + loopback_retry_backoff.next_delay();
                }
            }
        } else if loopback_started {
            publisher_connected.store(false, Ordering::Release);
            loopback_started = false;
            loopback_retry_backoff.reset();
            next_loopback_attempt = std::time::Instant::now();
            sender::stop_sender();
            println!("mediamtx: publisher disconnected -> waiting for publisher");
        } else {
            publisher_connected.store(false, Ordering::Release);
            loopback_retry_backoff.reset();
        }

        if !sleep_interruptible(Duration::from_millis(200), || {
            !stop_flag.load(Ordering::Acquire)
        }) {
            break;
        }
    }
}

#[allow(dead_code)]
fn _path_exists(p: &Path) -> bool {
    p.is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_ultra_low_latency_mediamtx_yaml() {
        let cfg = ReceiverConfig {
            protocol: "whip".to_string(),
            rtsp_port: 8554,
            srt_port: 8890,
            rtmp_port: 1935,
            whip_port: 8889,
            whip_udp_port: 8189,
            path: "/awacast/".to_string(),
            srt_passphrase: String::new(),
            srt_latency_ms: 50,
            auth_user: "studio".to_string(),
            auth_pass: "s3cr3t".to_string(),
            bind_loopback_only: false,
        };
        let yaml = generate_mediamtx_yaml(&cfg, 19997, "192.168.1.42");
        assert!(yaml.contains("hls: no"));
        assert!(yaml.contains("moq: no"));
        assert!(yaml.contains("record: no"));
        assert!(yaml.contains("writeQueueSize: 512"));
        assert!(yaml.contains("api: yes"));
        assert!(yaml.contains("apiAddress: 127.0.0.1:19997"));
        assert!(yaml.contains("rtsp: yes"));
        assert!(yaml.contains("rtspAddress: 127.0.0.1:8554"));
        assert!(yaml.contains("rtspTransports: [udp, tcp]"));
        assert!(yaml.contains("webrtc: yes"));
        assert!(yaml.contains("webrtcAddress: :8889"));
        assert!(yaml.contains("webrtcLocalUDPAddress: :8189"));
        assert!(yaml.contains("webrtcAdditionalHosts: [\"192.168.1.42\"]"));
        assert!(yaml.contains("user: \"studio\""));
        // Authenticated publisher rule must precede localhost `user: any` rule for adb reverse.
        assert!(yaml.find("user: \"studio\"").unwrap() < yaml.find("user: any").unwrap());
        assert!(yaml.contains("\"awacast\":"));
    }

    #[test]
    fn generates_localhost_publish_rule_for_unauthenticated_adb_reverse() {
        let cfg = ReceiverConfig {
            protocol: "rtmp".to_string(),
            ..Default::default()
        };
        let yaml = generate_mediamtx_yaml(&cfg, 19999, "192.168.1.10");
        assert!(yaml.contains("moq: no"));
        let loc_idx = yaml.find("ips: ['127.0.0.1', '::1']").unwrap();
        let pub_idx = yaml[loc_idx..].find("- action: publish").unwrap();
        let read_idx = yaml[loc_idx..].find("- action: read").unwrap();
        assert!(pub_idx < read_idx);
    }

    #[test]
    fn generates_srt_passphrase_in_yaml_when_srt_selected() {
        let cfg = ReceiverConfig {
            protocol: "srt".to_string(),
            srt_passphrase: "my-secret-passphrase".to_string(),
            ..Default::default()
        };
        let yaml = generate_mediamtx_yaml(&cfg, 19998, "192.168.1.10");
        assert!(yaml.contains("srt: yes"));
        assert!(yaml.contains("rtmp: no"));
        assert!(yaml.contains("webrtc: no"));
        assert!(yaml.contains("srtPublishPassphrase: \"my-secret-passphrase\""));
    }

    #[test]
    fn builds_push_urls_for_all_four_protocols() {
        let mut cfg = ReceiverConfig {
            protocol: "srt".to_string(),
            rtsp_port: 8554,
            srt_port: 8890,
            rtmp_port: 1935,
            whip_port: 8889,
            path: "awacast".to_string(),
            srt_latency_ms: 50,
            ..Default::default()
        };
        let srt_urls = build_push_urls(&cfg, "192.168.1.50");
        assert_eq!(
            srt_urls.primary,
            "srt://192.168.1.50:8890?streamid=publish:awacast&latency=50"
        );
        assert_eq!(srt_urls.rtmp, "rtmp://192.168.1.50:1935/awacast");
        assert_eq!(srt_urls.rtsp, "rtsp://192.168.1.50:8554/awacast");
        assert_eq!(srt_urls.whip, "http://192.168.1.50:8889/awacast/whip");
        assert_eq!(srt_urls.usb_primary, None);

        cfg.protocol = "rtmp".to_string();
        let rtmp_urls = build_push_urls(&cfg, "192.168.1.50");
        assert_eq!(rtmp_urls.primary, "rtmp://192.168.1.50:1935/awacast");
        assert_eq!(
            rtmp_urls.usb_primary.as_deref(),
            Some("rtmp://127.0.0.1:1935/awacast")
        );

        cfg.protocol = "rtsp".to_string();
        cfg.auth_user = "u".to_string();
        cfg.auth_pass = "p@1".to_string();
        let rtsp_urls = build_push_urls(&cfg, "192.168.1.50");
        assert_eq!(rtsp_urls.primary, "rtsp://u:p%401@192.168.1.50:8554/awacast");
        assert_eq!(
            rtsp_urls.usb_primary.as_deref(),
            Some("rtsp://u:p%401@127.0.0.1:8554/awacast")
        );

        cfg.protocol = "whip".to_string();
        let whip_urls = build_push_urls(&cfg, "192.168.1.50");
        assert_eq!(whip_urls.primary, "http://192.168.1.50:8889/awacast/whip");
        assert_eq!(whip_urls.usb_primary, None);

        // UDP protocols with USB RNDIS tethering IP
        let whip_usb = build_push_urls_with_usb(&cfg, "192.168.1.50", Some("192.168.42.10"));
        assert_eq!(
            whip_usb.usb_primary.as_deref(),
            Some("http://192.168.42.10:8889/awacast/whip")
        );
        cfg.protocol = "srt".to_string();
        cfg.auth_user.clear();
        cfg.auth_pass.clear();
        let srt_usb = build_push_urls_with_usb(&cfg, "192.168.1.50", Some("192.168.42.10"));
        assert_eq!(
            srt_usb.usb_primary.as_deref(),
            Some("srt://192.168.42.10:8890?streamid=publish:awacast&latency=50")
        );
    }

    #[test]
    fn parses_mediamtx_v3_path_ready_json() {
        assert!(parse_mediamtx_path_ready(
            r#"{"name":"awacast","ready":true,"readyTime":"2026-12-06T12:00:00Z","tracks":["H264","Opus"]}"#
        ));
        assert!(!parse_mediamtx_path_ready(
            r#"{"name":"awacast","ready":false,"tracks":[]}"#
        ));
        assert!(!parse_mediamtx_path_ready(r#"{"error":"path not found"}"#));
        assert!(!parse_mediamtx_path_ready("not json"));
    }

    #[test]
    fn yaml_injection_and_half_auth_are_blocked() {
        let mut cfg = ReceiverConfig {
            auth_user: "studio".to_string(),
            auth_pass: "bad\"\npaths:\n  all:\n    runOnReady: calc.exe".to_string(),
            ..Default::default()
        };
        assert!(validate_receiver_config(&cfg).is_err());

        // Even if yaml_escape is called directly, newlines/quotes stay strictly escaped.
        let escaped = yaml_escape(&cfg.auth_pass);
        assert!(!escaped.contains('\n'));
        assert!(!escaped.contains('\r'));
        assert!(escaped.contains("\\n"));

        // Half-configured auth fails closed.
        cfg.auth_pass.clear();
        assert!(validate_receiver_config(&cfg).is_err());

        // Privileged ports (< 1024) are rejected.
        cfg.auth_user.clear();
        cfg.srt_port = 80;
        assert!(validate_receiver_config(&cfg).is_err());

        // Short SRT passphrase (< 10 chars) is rejected.
        cfg.srt_port = 8890;
        cfg.srt_passphrase = "short".to_string();
        assert!(validate_receiver_config(&cfg).is_err());
    }

    #[test]
    fn loopback_only_mode_restricts_all_listeners_and_auth_ips() {
        let cfg = ReceiverConfig {
            protocol: "rtsp".to_string(),
            bind_loopback_only: true,
            ..Default::default()
        };
        let yaml = generate_mediamtx_yaml(&cfg, 19995, "192.168.1.50");
        assert!(yaml.contains("rtspAddress: 127.0.0.1:8554"));
        assert!(yaml.contains("rtmpAddress: 127.0.0.1:1935"));
        assert!(yaml.contains("srtAddress: 127.0.0.1:8890"));
        assert!(yaml.contains("webrtcAddress: 127.0.0.1:8889"));
        assert!(!yaml.contains("ips: []"));
    }

    #[test]
    fn orphan_mediamtx_configs_are_cleaned_without_touching_unrelated_files() {
        let tmp = env::temp_dir().join(format!("awacast-orphan-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let orphan1 = tmp.join("awc-mediamtx-1234-19999-abc-0.yml");
        let orphan2 = tmp.join("awc-mediamtx-9999-19998-def-1.yml");
        let keep = tmp.join("keep-notes.txt");
        fs::write(&orphan1, "pass: secret1").unwrap();
        fs::write(&orphan2, "pass: secret2").unwrap();
        fs::write(&keep, "unrelated").unwrap();

        let removed = cleanup_orphan_config_files_in(&tmp);
        assert_eq!(removed, 2);
        assert!(!orphan1.exists());
        assert!(!orphan2.exists());
        assert!(keep.exists());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn validates_port_collisions_encodes_srt_streamid_and_handles_dual_hosts() {
        // RTMP colliding with internal RTSP port (including default 0 -> 8554) is rejected.
        let rtmp_collide = ReceiverConfig {
            protocol: "rtmp".to_string(),
            rtsp_port: 0,
            rtmp_port: 8554,
            ..Default::default()
        };
        assert!(validate_receiver_config(&rtmp_collide).is_err());

        // WHIP colliding with internal RTSP port is rejected.
        let whip_collide = ReceiverConfig {
            protocol: "whip".to_string(),
            rtsp_port: 8889,
            whip_port: 8889,
            ..Default::default()
        };
        assert!(validate_receiver_config(&whip_collide).is_err());

        // SRT streamid percent-encodes query-breaking chars in user/pass.
        let srt_auth = ReceiverConfig {
            protocol: "srt".to_string(),
            auth_user: "u&1".to_string(),
            auth_pass: "p#2?x".to_string(),
            ..Default::default()
        };
        let urls = build_push_urls(&srt_auth, "192.168.1.50");
        assert!(urls.srt.contains("streamid=publish:awacast:u%261:p%232%3Fx&latency=50"));

        // Dual hosts (LAN + USB RNDIS) emitted cleanly; loopback-only clears webrtcAdditionalHosts.
        let whip_cfg = ReceiverConfig {
            protocol: "whip".to_string(),
            ..Default::default()
        };
        let dual_yaml =
            generate_mediamtx_yaml_with_hosts(&whip_cfg, 19991, "192.168.1.50", Some("192.168.42.10"));
        assert!(dual_yaml.contains("webrtcAdditionalHosts: [\"192.168.1.50\", \"192.168.42.10\"]"));

        let loopback_cfg = ReceiverConfig {
            protocol: "whip".to_string(),
            bind_loopback_only: true,
            ..Default::default()
        };
        let lo_yaml = generate_mediamtx_yaml_with_hosts(
            &loopback_cfg,
            19992,
            "192.168.1.50",
            Some("192.168.42.10"),
        );
        assert!(lo_yaml.contains("webrtcAdditionalHosts: []"));

        // Excluded port reservation never collides.
        let reserved = pick_free_localhost_port_excluding(&[8554, 8890, 1935, 8889, 8189]).unwrap();
        assert!(!matches!(reserved, 8554 | 8890 | 1935 | 8889 | 8189));

        // Repeated idle stop_receiver() is safe and idempotent.
        stop_receiver();
        stop_receiver();
        assert!(!is_receiver_running());
    }

    mod prop_tests {
        use super::*;
        use proptest::prelude::*;

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(96))]

            #[test]
            fn prop_mediamtx_config_yaml_and_urls_never_panic_or_leak_raw_newlines(
                protocol in "\\PC{0,24}",
                path in "\\PC{0,48}",
                local_ip in "\\PC{0,32}",
                usb_ip in prop::option::of("\\PC{0,32}"),
                auth_user in "\\PC{0,48}",
                auth_pass in "\\PC{0,48}",
                srt_passphrase in "\\PC{0,90}",
                rtsp_port in any::<u16>(),
                srt_port in any::<u16>(),
                rtmp_port in any::<u16>(),
                whip_port in any::<u16>(),
                whip_udp_port in any::<u16>(),
                srt_latency_ms in any::<u32>(),
                bind_loopback_only in any::<bool>(),
            ) {
                let escaped = yaml_escape(&auth_pass);
                prop_assert!(!escaped.contains('\n'));
                prop_assert!(!escaped.contains('\r'));

                let cfg = ReceiverConfig {
                    protocol,
                    rtsp_port,
                    srt_port,
                    rtmp_port,
                    whip_port,
                    whip_udp_port,
                    path,
                    srt_passphrase,
                    srt_latency_ms,
                    auth_user,
                    auth_pass,
                    bind_loopback_only,
                };
                let _ = validate_receiver_config(&cfg);
                let norm_path = normalize_stream_path(&cfg.path);
                prop_assert!(!norm_path.is_empty());
                let norm_proto = normalize_protocol(&cfg.protocol);
                prop_assert!(matches!(norm_proto.as_str(), "srt" | "rtmp" | "rtsp" | "whip"));
                let yaml = generate_mediamtx_yaml_with_hosts(
                    &cfg,
                    19990,
                    &local_ip,
                    usb_ip.as_deref(),
                );
                prop_assert!(yaml.contains("apiAddress: 127.0.0.1:19990"));
                let urls = build_push_urls_with_usb(&cfg, &local_ip, usb_ip.as_deref());
                prop_assert!(!urls.primary.is_empty());
                let _ = parse_mediamtx_path_ready(&yaml);
            }
        }
    }
}
