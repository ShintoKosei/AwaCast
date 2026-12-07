use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Output;
use std::sync::Mutex;
use std::time::Duration;
use serde::Serialize;
use tokio::process::Command;
use tokio::time::timeout;
use crate::resources::resource_path;

async fn run_adb_timeout(args: &[&str], limit: Duration) -> Result<Output, String> {
    let adb = get_file_path("adb/adb.exe");
    let mut cmd = Command::new(&adb);
    cmd.args(args);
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

pub fn normalize_forward_ports(ports: &[u16]) -> Vec<u16> {
    let mut out = Vec::new();
    for &p in ports {
        if p > 0 && !out.contains(&p) {
            out.push(p);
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
        if p > 0 && !out.contains(&p) {
            out.push(p);
        }
    }
    out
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
    for line in output_str.lines().skip(1) {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if let (Some(&id), Some(&"device")) = (parts.first(), parts.get(1)) {
            if !id.is_empty() {
                return Some(id.to_string());
            }
        }
    }
    None
}

pub async fn adb_get_devices() -> Vec<Device> {
    let Ok(output) = run_adb_timeout(&["devices"], Duration::from_millis(2500)).await else {
        return Vec::new();
    };
    let output_str = String::from_utf8_lossy(&output.stdout);
    let mut devices = Vec::new();
    for line in output_str.lines().skip(1) {
        if !line.trim().is_empty() {
            let parts: Vec<&str> = line.split_whitespace().collect();
            let id = parts.first().copied().unwrap_or("");
            if id.is_empty() || parts.get(1).copied() != Some("device") {
                continue;
            }
            let model = match run_adb_timeout(
                &["-s", id, "shell", "getprop", "ro.product.model"],
                Duration::from_millis(1200),
            )
            .await
            {
                Ok(out) => String::from_utf8_lossy(&out.stdout).trim().to_string(),
                Err(_) => String::new(),
            };
            devices.push(Device { id: id.to_string(), model });
        }
    }
    devices
}

pub async fn adb_connect_device(
    device_id: String,
    device_model: String,
    ports: Vec<u16>,
) -> Result<String, String> {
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
        let output = run_adb_timeout(
            &["-s", &device_id, "forward", &spec, &spec],
            Duration::from_millis(1500),
        )
        .await
        .map_err(|e| format!("Failed to run ADB {port} forward: {e}"))?;
        if output.status.success() {
            active.push(*port);
        } else {
            errors.push(format!(
                "port {port}: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
    }

    if !active.is_empty() {
        let mut guard = FORWARDED_PORTS.lock().unwrap();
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
    let tracked = {
        let mut guard = FORWARDED_PORTS.lock().unwrap();
        guard
            .as_mut()
            .and_then(|map| map.remove(device_id))
            .unwrap_or_else(|| vec![8080, 8554])
    };
    let ports = normalize_forward_ports(&tracked);

    let mut errors = Vec::new();
    for port in ports {
        let spec = format!("tcp:{port}");
        let output = run_adb_timeout(
            &["-s", device_id, "forward", "--remove", &spec],
            Duration::from_millis(800),
        )
        .await
        .map_err(|e| format!("ADB error: {e}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            if !stderr.contains("not found") && !stderr.contains("not exist") {
                errors.push(format!("port {port}: {}", stderr.trim()));
            }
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
    if device_id.trim().is_empty() {
        return Err("missing ADB device_id".to_string());
    }
    let normalized = normalize_reverse_ports(&ports);
    if normalized.is_empty() {
        return Err("no valid TCP ports specified for adb reverse".to_string());
    }
    let _ = clear_reverse(&device_id).await;

    let mut active = Vec::new();
    let mut errors = Vec::new();
    for port in &normalized {
        let spec = format!("tcp:{port}");
        let output = run_adb_timeout(
            &["-s", &device_id, "reverse", &spec, &spec],
            Duration::from_millis(1200),
        )
        .await
        .map_err(|e| format!("Failed to run ADB reverse {port}: {e}"))?;
        if output.status.success() {
            active.push(*port);
        } else {
            errors.push(format!(
                "port {port}: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
    }

    if !active.is_empty() {
        let mut guard = REVERSED_PORTS.lock().unwrap();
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
    if device_id.trim().is_empty() {
        return Ok("no device specified".to_string());
    }
    let tracked = {
        let mut guard = REVERSED_PORTS.lock().unwrap();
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
        let output = run_adb_timeout(
            &["-s", device_id, "reverse", "--remove", &spec],
            Duration::from_millis(800),
        )
        .await
        .map_err(|e| format!("ADB reverse clear error: {e}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            if !stderr.contains("not found") && !stderr.contains("not exist") {
                errors.push(format!("port {port}: {}", stderr.trim()));
            }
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
        let guard = REVERSED_PORTS.lock().unwrap();
        guard
            .as_ref()
            .map(|map| map.keys().cloned().collect())
            .unwrap_or_default()
    };
    for id in device_ids {
        let _ = clear_reverse(&id).await;
    }
}

pub fn adb_kill_server() {
    let adb = get_file_path("adb/adb.exe");
    let _ = std::process::Command::new(adb).arg("kill-server").output();
}

fn get_file_path(file: &str) -> PathBuf {
    resource_path(file)
}

#[cfg(test)]
mod tests {
    use super::{normalize_forward_ports, normalize_reverse_ports};

    #[test]
    fn normalize_forward_ports_dedupes_and_defaults() {
        assert_eq!(normalize_forward_ports(&[]), vec![8080, 8554]);
        assert_eq!(normalize_forward_ports(&[0, 0]), vec![8080, 8554]);
        assert_eq!(
            normalize_forward_ports(&[8080, 8554, 8555, 8554, 0]),
            vec![8080, 8554, 8555]
        );
    }

    #[test]
    fn normalize_reverse_ports_dedupes_and_filters_zero() {
        assert_eq!(normalize_reverse_ports(&[]), Vec::<u16>::new());
        assert_eq!(normalize_reverse_ports(&[0, 0]), Vec::<u16>::new());
        assert_eq!(
            normalize_reverse_ports(&[1935, 8554, 1935, 0]),
            vec![1935, 8554]
        );
    }
}

