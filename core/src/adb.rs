use std::collections::HashMap;
use std::path::PathBuf;
use std::process::{Output, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use serde::Serialize;
use tokio::process::Command;
use tokio::time::timeout;
use crate::resources::resource_path;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

async fn run_adb_timeout(args: &[&str], limit: Duration) -> Result<Output, String> {
    let adb = get_file_path("adb/adb.exe");
    let mut cmd = Command::new(&adb);
    cmd.args(args)
        .stdin(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    match timeout(limit, cmd.output()).await {
        Ok(Ok(out)) => Ok(out),
        Ok(Err(e)) => Err(format!("ADB exec error: {e}")),
        Err(_) => Err(format!("ADB command timed out after {}ms", limit.as_millis())),
    }
}

static FORWARDED_PORTS: Mutex<Option<HashMap<String, Vec<u16>>>> = Mutex::new(None);
static REVERSED_PORTS: Mutex<Option<HashMap<String, Vec<u16>>>> = Mutex::new(None);

const MIN_USER_PORT: u16 = 1024;
const MAX_ADB_PORTS: usize = 4;

/// Strictly validates an ADB device serial (`USB serial`, `emulator-5554`, or `host:port`)
/// to prevent flag injection (leading `-`) and whitespace/control-character smuggling.
pub fn validate_device_id(device_id: &str) -> Result<(), String> {
    let id = device_id.trim();
    if id.is_empty() {
        return Err("missing ADB device_id".to_string());
    }
    if id.len() > 128 {
        return Err("ADB device_id exceeds maximum length".to_string());
    }
    if id.starts_with('-') {
        return Err("invalid ADB device_id: must not start with '-'".to_string());
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'@' | b'-'))
    {
        return Err("invalid ADB device_id: contains disallowed characters".to_string());
    }
    Ok(())
}

pub fn normalize_forward_ports(ports: &[u16]) -> Vec<u16> {
    let mut out = Vec::new();
    for &p in ports {
        if p >= MIN_USER_PORT && !out.contains(&p) {
            out.push(p);
            if out.len() >= MAX_ADB_PORTS {
                break;
            }
        }
    }
    if out.is_empty() {
        out.extend_from_slice(&[8080, 8554]);
    }
    out
}

pub fn normalize_reverse_ports(ports: &[u16]) -> Vec<u16> {
    let mut out = Vec::new();
    for &p in ports {
        if p >= MIN_USER_PORT && !out.contains(&p) {
            out.push(p);
            if out.len() >= MAX_ADB_PORTS {
                break;
            }
        }
    }
    out
}

pub(crate) fn parse_adb_devices_output(stdout: &str) -> Vec<String> {
    let mut ids = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('*')
            || trimmed.starts_with("List of devices")
        {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(id) = parts.next() else {
            continue;
        };
        let Some(state) = parts.next() else {
            continue;
        };
        if state == "device" && validate_device_id(id).is_ok() && !ids.iter().any(|s| s == id) {
            ids.push(id.to_string());
        }
    }
    ids
}

async fn is_online_device(device_id: &str) -> bool {
    let Ok(output) = run_adb_timeout(&["devices"], Duration::from_millis(1200)).await else {
        return false;
    };
    let output_str = String::from_utf8_lossy(&output.stdout);
    parse_adb_devices_output(&output_str)
        .iter()
        .any(|id| id == device_id)
}

#[derive(Clone, Serialize, Debug)]
pub struct Device {
    pub id: String,
    pub model: String,
}

/// Fast non-blocking check for the first online USB ADB device ID (no `getprop` roundtrip).
pub async fn adb_get_first_device_fast() -> Option<String> {
    let output = run_adb_timeout(&["devices"], Duration::from_millis(800)).await.ok()?;
    let output_str = String::from_utf8_lossy(&output.stdout);
    parse_adb_devices_output(&output_str).into_iter().next()
}

pub async fn adb_get_devices() -> Vec<Device> {
    let Ok(output) = run_adb_timeout(&["devices"], Duration::from_millis(2500)).await else {
        return Vec::new();
    };
    let output_str = String::from_utf8_lossy(&output.stdout);
    let mut devices = Vec::new();
    for id in parse_adb_devices_output(&output_str) {
        let model = match run_adb_timeout(
            &["-s", &id, "shell", "getprop", "ro.product.model"],
            Duration::from_millis(1200),
        )
        .await
        {
            Ok(out) => String::from_utf8_lossy(&out.stdout).trim().to_string(),
            Err(_) => String::new(),
        };
        devices.push(Device { id, model });
    }
    devices
}

pub async fn adb_connect_device(
    device_id: String,
    device_model: String,
    ports: Vec<u16>,
) -> Result<String, String> {
    let device_id = device_id.trim().to_string();
    validate_device_id(&device_id)?;
    if !is_online_device(&device_id).await {
        return Err(format!("ADB device '{device_id}' is not online or unauthorized"));
    }
    // Clear any conflicting adb reverse rules on this device before setting up forward.
    let _ = clear_reverse(&device_id).await;
    let _ = run_adb_timeout(
        &["-s", &device_id, "reverse", "--remove-all"],
        Duration::from_millis(600),
    )
    .await;
    let _ = adb_disconnect_device(&device_id, &device_model).await;
    let normalized = normalize_forward_ports(&ports);

    let mut errors = Vec::new();
    let mut active = Vec::new();
    for port in &normalized {
        let spec = format!("tcp:{port}");
        match run_adb_timeout(
            &["-s", &device_id, "forward", &spec, &spec],
            Duration::from_millis(1500),
        )
        .await
        {
            Ok(output) if output.status.success() => active.push(*port),
            Ok(output) => errors.push(format!(
                "port {port}: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            )),
            Err(e) => errors.push(format!("port {port}: {e}")),
        }
    }

    if !active.is_empty() {
        let mut guard = lock_unpoisoned(&FORWARDED_PORTS);
        guard
            .get_or_insert_with(HashMap::new)
            .insert(device_id.clone(), active.clone());
    }

    if errors.is_empty() {
        let port_list = active
            .iter()
            .map(|p| p.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        Ok(format!("Device {device_model} ready (ports: {port_list})"))
    } else {
        Err(format!("Device {device_model} forward failed: {}", errors.join("; ")))
    }
}

pub async fn adb_disconnect_device(
    device_id: &str,
    device_model: &str,
) -> Result<String, String> {
    let device_id = device_id.trim();
    validate_device_id(device_id)?;
    let tracked = {
        let mut guard = lock_unpoisoned(&FORWARDED_PORTS);
        guard
            .as_mut()
            .and_then(|map| map.remove(device_id))
            .unwrap_or_else(|| vec![8080, 8554])
    };
    let ports = normalize_forward_ports(&tracked);

    let mut errors = Vec::new();
    for port in ports {
        let spec = format!("tcp:{port}");
        match run_adb_timeout(
            &["-s", device_id, "forward", "--remove", &spec],
            Duration::from_millis(800),
        )
        .await
        {
            Ok(output) if output.status.success() => {}
            Ok(output) => {
                let stderr = String::from_utf8_lossy(&output.stderr);
                let lower = stderr.to_ascii_lowercase();
                if !lower.contains("not found") && !lower.contains("not exist") {
                    errors.push(format!("port {port}: {}", stderr.trim()));
                }
            }
            Err(e) => errors.push(format!("port {port}: {e}")),
        }
    }

    if errors.is_empty() {
        Ok(format!("Device {device_model} is disconnected"))
    } else {
        Err(format!(
            "Failed to disconnect {device_model}: {}",
            errors.join("; ")
        ))
    }
}

pub async fn reverse_ports(device_id: String, ports: Vec<u16>) -> Result<Vec<u16>, String> {
    let device_id = device_id.trim().to_string();
    validate_device_id(&device_id)?;
    if !is_online_device(&device_id).await {
        return Err(format!("ADB device '{device_id}' is not online or unauthorized"));
    }
    let normalized = normalize_reverse_ports(&ports);
    if normalized.is_empty() {
        return Err("no valid non-privileged TCP ports (1024-65535) specified for adb reverse".to_string());
    }
    let _ = clear_reverse(&device_id).await;

    let mut active = Vec::new();
    let mut errors = Vec::new();
    for port in &normalized {
        let spec = format!("tcp:{port}");
        match run_adb_timeout(
            &["-s", &device_id, "reverse", &spec, &spec],
            Duration::from_millis(1200),
        )
        .await
        {
            Ok(output) if output.status.success() => active.push(*port),
            Ok(output) => errors.push(format!(
                "port {port}: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            )),
            Err(e) => errors.push(format!("port {port}: {e}")),
        }
    }

    if !active.is_empty() {
        let mut guard = lock_unpoisoned(&REVERSED_PORTS);
        guard
            .get_or_insert_with(HashMap::new)
            .insert(device_id.clone(), active.clone());
    }

    if errors.is_empty() {
        Ok(active)
    } else {
        Err(format!("ADB reverse failed: {}", errors.join("; ")))
    }
}

pub async fn clear_reverse(device_id: &str) -> Result<String, String> {
    let device_id = device_id.trim();
    if device_id.is_empty() {
        return Ok("no device specified".to_string());
    }
    validate_device_id(device_id)?;
    let tracked = {
        let mut guard = lock_unpoisoned(&REVERSED_PORTS);
        guard
            .as_mut()
            .and_then(|map| map.remove(device_id))
            .unwrap_or_default()
    };
    if tracked.is_empty() {
        return Ok("no active reverse rules".to_string());
    }

    let mut errors = Vec::new();
    for port in normalize_reverse_ports(&tracked) {
        let spec = format!("tcp:{port}");
        match run_adb_timeout(
            &["-s", device_id, "reverse", "--remove", &spec],
            Duration::from_millis(800),
        )
        .await
        {
            Ok(output) if output.status.success() => {}
            Ok(output) => {
                let stderr = String::from_utf8_lossy(&output.stderr);
                let lower = stderr.to_ascii_lowercase();
                if !lower.contains("not found") && !lower.contains("not exist") {
                    errors.push(format!("port {port}: {}", stderr.trim()));
                }
            }
            Err(e) => errors.push(format!("port {port}: {e}")),
        }
    }

    if errors.is_empty() {
        Ok("reverse rules cleared".to_string())
    } else {
        Err(format!("Failed to clear reverse: {}", errors.join("; ")))
    }
}

pub async fn clear_all_reverses() {
    let device_ids: Vec<String> = {
        let guard = lock_unpoisoned(&REVERSED_PORTS);
        guard
            .as_ref()
            .map(|map| map.keys().cloned().collect())
            .unwrap_or_default()
    };
    for id in device_ids {
        let _ = clear_reverse(&id).await;
    }
}

pub async fn clear_all_forwards() {
    let device_ids: Vec<String> = {
        let guard = lock_unpoisoned(&FORWARDED_PORTS);
        guard
            .as_ref()
            .map(|map| map.keys().cloned().collect())
            .unwrap_or_default()
    };
    for id in device_ids {
        let _ = adb_disconnect_device(&id, "Android").await;
    }
}

pub fn adb_kill_server() {
    let adb = get_file_path("adb/adb.exe");
    let mut cmd = std::process::Command::new(adb);
    cmd.arg("kill-server")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let Ok(mut child) = cmd.spawn() else {
        return;
    };
    let deadline = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < deadline {
        match child.try_wait() {
            Ok(Some(_)) | Err(_) => return,
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn get_file_path(file: &str) -> PathBuf {
    resource_path(file)
}

#[cfg(test)]
mod tests {
    use super::{
        normalize_forward_ports, normalize_reverse_ports, parse_adb_devices_output,
        validate_device_id, MAX_ADB_PORTS, MIN_USER_PORT,
    };
    use proptest::prelude::*;
    use std::collections::HashSet;

    #[test]
    fn normalize_forward_ports_dedupes_filters_privileged_and_caps() {
        assert_eq!(normalize_forward_ports(&[]), vec![8080, 8554]);
        assert_eq!(normalize_forward_ports(&[0, 22, 80, 443]), vec![8080, 8554]);
        assert_eq!(
            normalize_forward_ports(&[8080, 8554, 8555, 8554, 0, 9000, 9001]),
            vec![8080, 8554, 8555, 9000]
        );
    }

    #[test]
    fn normalize_reverse_ports_dedupes_filters_privileged_and_caps() {
        assert_eq!(normalize_reverse_ports(&[]), Vec::<u16>::new());
        assert_eq!(normalize_reverse_ports(&[0, 22, 80]), Vec::<u16>::new());
        assert_eq!(
            normalize_reverse_ports(&[1935, 8554, 1935, 0, 8889, 8890, 9999]),
            vec![1935, 8554, 8889, 8890]
        );
    }

    #[test]
    fn validate_device_id_rejects_flag_and_control_injection() {
        assert!(validate_device_id("ABC123456").is_ok());
        assert!(validate_device_id("emulator-5554").is_ok());
        assert!(validate_device_id("192.168.1.50:5555").is_ok());
        assert!(validate_device_id("").is_err());
        assert!(validate_device_id("-H").is_err());
        assert!(validate_device_id("--help").is_err());
        assert!(validate_device_id("abc; calc").is_err());
        assert!(validate_device_id("abc\nrm -rf").is_err());
        assert!(validate_device_id("abc def").is_err());
        assert!(validate_device_id(&"a".repeat(129)).is_err());
    }

    #[test]
    fn parse_adb_devices_output_handles_daemon_banner_states_and_malicious_ids() {
        let raw = "\
* daemon not running; starting now at tcp:5037\r\n\
* daemon started successfully\r\n\
List of devices attached\r\n\
ABC123456\tdevice\r\n\
OFFLINE01\toffline\r\n\
UNAUTH002\tunauthorized\r\n\
-evil-flag\tdevice\r\n\
ABC123456\tdevice\r\n\
192.168.1.44:5555\tdevice product:pixel\r\n";
        assert_eq!(
            parse_adb_devices_output(raw),
            vec!["ABC123456".to_string(), "192.168.1.44:5555".to_string()]
        );
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]

        #[test]
        fn prop_adb_device_id_and_devices_parser_never_panic(raw in "\\PC{0,512}") {
            let _ = validate_device_id(&raw);
            let parsed = parse_adb_devices_output(&raw);
            let mut seen = HashSet::new();
            for id in parsed {
                prop_assert!(validate_device_id(&id).is_ok());
                prop_assert!(seen.insert(id));
            }
        }

        #[test]
        fn prop_adb_port_normalizers_enforce_invariants(ports in prop::collection::vec(any::<u16>(), 0..32)) {
            let fwd = normalize_forward_ports(&ports);
            prop_assert!(!fwd.is_empty() && fwd.len() <= MAX_ADB_PORTS);
            let mut seen = HashSet::new();
            for &p in &fwd {
                prop_assert!(p >= MIN_USER_PORT);
                prop_assert!(seen.insert(p));
            }

            let rev = normalize_reverse_ports(&ports);
            prop_assert!(rev.len() <= MAX_ADB_PORTS);
            seen.clear();
            for &p in &rev {
                prop_assert!(p >= MIN_USER_PORT);
                prop_assert!(seen.insert(p));
            }
        }
    }
}

