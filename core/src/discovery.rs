use default_net::interface::Interface;
use futures_util::stream::{self, StreamExt};
use mdns_sd::{ServiceDaemon, ServiceEvent};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

const SERVICE_TYPE: &str = "_awacast._tcp.local.";
const HTTP_PORT: u16 = 8080;
const MDNS_WINDOW: Duration = Duration::from_secs(3);
const HTTP_PROBE_TIMEOUT: Duration = Duration::from_millis(700);
static SCAN_GENERATION: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AwaDevice {
    pub name: String,
    pub ip: String,
    pub port: u16,
    pub stream_port: u16,
    pub control_port: u16,
    pub protocol: String,
    pub source: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ScanFinished {
    request_id: u64,
    cancelled: bool,
    mdns_found: usize,
    fallback_used: bool,
    error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ScanDeviceFound {
    request_id: u64,
    device: AwaDevice,
}

#[derive(Deserialize)]
struct FeaturesResponse {
    resolutions: Option<Vec<String>>,
    stream_protocol: Option<String>,
    server_port: Option<u16>,
    rtsp_port: Option<u16>,
    input_source: Option<String>,
}

fn begin_scan() -> u64 {
    SCAN_GENERATION.fetch_add(1, Ordering::AcqRel) + 1
}

fn is_cancelled(generation: u64) -> bool {
    SCAN_GENERATION.load(Ordering::Acquire) != generation
}

fn add_device(
    devices: &mut Vec<AwaDevice>,
    seen_ips: &mut HashSet<String>,
    device: AwaDevice,
) -> bool {
    if !seen_ips.insert(device.ip.clone()) {
        return false;
    }
    devices.push(device);
    true
}

fn emit_device(_request_id: u64, _device: &AwaDevice) {}

fn scan_mdns_blocking(
    generation: u64,
    request_id: u64,
) -> Result<Vec<AwaDevice>, String> {
    let daemon = ServiceDaemon::new().map_err(|e| format!("Could not start mDNS: {e}"))?;
    let result = (|| {
        let receiver = daemon
            .browse(SERVICE_TYPE)
            .map_err(|e| format!("Could not browse mDNS services: {e}"))?;
        let deadline = Instant::now() + MDNS_WINDOW;
        let mut devices = Vec::new();
        let mut seen = HashSet::new();

        while Instant::now() < deadline && !is_cancelled(generation) {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let wait = remaining.min(Duration::from_millis(200));
            match receiver.recv_timeout(wait) {
                Ok(ServiceEvent::ServiceResolved(info)) => {
                    let Some(ip) = info.get_addresses_v4().into_iter().next() else {
                        continue;
                    };
                    let protocol = info
                        .get_property_val_str("proto")
                        .unwrap_or("MJPEG")
                        .to_owned();
                    let is_rtsp = protocol.to_ascii_uppercase().contains("RTSP");
                    let raw_port = info.get_port();
                    let control_port = info
                        .get_property_val_str("control_port")
                        .and_then(|s| s.parse::<u16>().ok())
                        .filter(|&p| p > 0)
                        .unwrap_or(HTTP_PORT);
                    let stream_port = info
                        .get_property_val_str("stream_port")
                        .and_then(|s| s.parse::<u16>().ok())
                        .filter(|&p| p > 0)
                        .unwrap_or_else(|| {
                            if is_rtsp && (raw_port == 0 || raw_port == HTTP_PORT) {
                                8554
                            } else if raw_port > 0 {
                                raw_port
                            } else if is_rtsp {
                                8554
                            } else {
                                HTTP_PORT
                            }
                        });
                    let source = info
                        .get_property_val_str("source")
                        .unwrap_or("camera")
                        .to_ascii_lowercase();
                    let name = info
                        .get_fullname()
                        .strip_suffix(SERVICE_TYPE)
                        .unwrap_or(info.get_fullname())
                        .trim_end_matches('.')
                        .to_owned();
                    let device = AwaDevice {
                        name,
                        ip: ip.to_string(),
                        port: stream_port,
                        stream_port,
                        control_port,
                        protocol,
                        source,
                    };
                    let _ = add_device(&mut devices, &mut seen, device);
                }
                Ok(_) => {}
                Err(mdns_sd::RecvTimeoutError::Timeout) => {}
                Err(mdns_sd::RecvTimeoutError::Disconnected) => break,
            }
        }
        Ok(devices)
    })();
    let shutdown_result = daemon.shutdown();
    if let Err(error) = shutdown_result {
        eprintln!("mDNS daemon shutdown reported an error: {error}");
    }
    result
}

pub async fn scan_mdns() -> Result<Vec<AwaDevice>, String> {
    let generation = begin_scan();
    tokio::task::spawn_blocking(move || scan_mdns_blocking(generation, 0))
        .await
        .map_err(|e| format!("mDNS worker failed: {e}"))?
}

fn is_usable_ipv4(ip: &Ipv4Addr) -> bool {
    !ip.is_loopback() && !ip.is_unspecified() && !ip.is_link_local()
}

fn default_route_ipv4() -> Result<Ipv4Addr, String> {
    let interface = Interface::default()
        .map_err(|e| format!("Could not find the default network adapter: {e}"))?;
    interface
        .ipv4
        .iter()
        .map(|network| network.addr)
        .find(is_usable_ipv4)
        .ok_or_else(|| "The default network adapter has no active IPv4 address".to_owned())
}

fn active_ipv4_addresses() -> Result<Vec<Ipv4Addr>, String> {
    let mut ips = Vec::new();
    let mut seen = HashSet::new();

    if let Ok(ip) = default_route_ipv4() {
        if seen.insert(ip) {
            ips.push(ip);
        }
    }

    for iface in default_net::get_interfaces() {
        if iface.is_loopback() || !iface.is_up() {
            continue;
        }
        for net in iface.ipv4 {
            if is_usable_ipv4(&net.addr) && seen.insert(net.addr) {
                ips.push(net.addr);
            }
        }
    }

    if ips.is_empty() {
        return Err("No active IPv4 network adapter found".to_owned());
    }
    Ok(ips)
}

fn subnet_hosts(local_ip: Ipv4Addr) -> Vec<Ipv4Addr> {
    subnet_hosts_for_ips(&[local_ip])
}

fn subnet_hosts_for_ips(local_ips: &[Ipv4Addr]) -> Vec<Ipv4Addr> {
    let hotspot = Ipv4Addr::new(192, 168, 43, 1);
    let local_set: HashSet<Ipv4Addr> = local_ips.iter().copied().collect();
    let mut seen_subnets = HashSet::new();
    let mut hosts = Vec::with_capacity(254 * local_ips.len().max(1));

    if !local_set.contains(&hotspot) {
        hosts.push(hotspot);
    }

    for &local_ip in local_ips {
        let octets = local_ip.octets();
        let prefix = (octets[0], octets[1], octets[2]);
        if !seen_subnets.insert(prefix) {
            continue;
        }
        for host in 1..=254 {
            let ip = Ipv4Addr::new(prefix.0, prefix.1, prefix.2, host);
            if ip != hotspot && !local_set.contains(&ip) {
                hosts.push(ip);
            }
        }
    }

    hosts
}

async fn probe_host(client: &reqwest::Client, ip: Ipv4Addr) -> Option<AwaDevice> {
    let url = format!("http://{ip}:{HTTP_PORT}/features");
    let response = client.get(url).send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    let features: FeaturesResponse = response.json().await.ok()?;
    if features.resolutions.is_none() {
        return None;
    }
    let protocol = features.stream_protocol?;
    let is_rtsp = protocol.to_ascii_uppercase().contains("RTSP");
    let control_port = features.server_port.unwrap_or(HTTP_PORT);
    let stream_port = if is_rtsp {
        features.rtsp_port.filter(|&p| p > 0).unwrap_or(8554)
    } else {
        control_port
    };
    let source = features
        .input_source
        .unwrap_or_else(|| "camera".to_owned())
        .to_ascii_lowercase();
    Some(AwaDevice {
        name: format!("AwaCast ({ip})"),
        ip: ip.to_string(),
        port: stream_port,
        stream_port,
        control_port,
        protocol,
        source,
    })
}

async fn scan_subnet_inner(
    generation: u64,
    request_id: u64,
) -> Result<Vec<AwaDevice>, String> {
    let local_ips = active_ipv4_addresses()?;
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(HTTP_PROBE_TIMEOUT)
        .build()
        .map_err(|e| format!("Could not create HTTP discovery client: {e}"))?;
    let mut hosts = subnet_hosts_for_ips(&local_ips).into_iter();
    let mut devices = Vec::new();
    let mut seen = HashSet::new();

    // Probe the common Android hotspot address before the subnet sweep.
    if !is_cancelled(generation) {
        if let Some(first) = hosts.next() {
            if let Some(device) = probe_host(&client, first).await {
                let _ = add_device(&mut devices, &mut seen, device);
            }
        }
    }

    let mut results = stream::iter(hosts.map(|ip| {
        let client = client.clone();
        async move { probe_host(&client, ip).await }
    }))
    .buffer_unordered(64);

    while let Some(device) = results.next().await {
        if is_cancelled(generation) {
            break;
        }
        if let Some(device) = device {
            let _ = add_device(&mut devices, &mut seen, device);
        }
    }
    Ok(devices)
}

pub async fn scan_subnet() -> Result<Vec<AwaDevice>, String> {
    let generation = begin_scan();
    scan_subnet_inner(generation, 0).await
}

pub fn cancel_device_scan() {
    begin_scan();
}

pub async fn discover_devices(request_id: u64) -> Result<Vec<AwaDevice>, String> {
    let generation = begin_scan();

    let mdns = tokio::task::spawn_blocking(move || {
        scan_mdns_blocking(generation, request_id)
    })
    .await;

    let (mut devices, mdns_error) = match mdns {
        Ok(Ok(devices)) => (devices, None),
        Ok(Err(error)) => (Vec::new(), Some(error)),
        Err(error) => (Vec::new(), Some(format!("mDNS worker failed: {error}"))),
    };
    let mut seen: HashSet<String> = devices.iter().map(|d| d.ip.clone()).collect();
    let mut subnet_error = None;

    if devices.is_empty() && !is_cancelled(generation) {
        match scan_subnet_inner(generation, request_id).await {
            Ok(found) => {
                for device in found {
                    add_device(&mut devices, &mut seen, device);
                }
            }
            Err(error) => subnet_error = Some(error),
        }
    }

    if devices.is_empty() && !is_cancelled(generation) {
        let mut errors = Vec::new();
        if let Some(e) = mdns_error {
            errors.push(e);
        }
        if let Some(e) = subnet_error {
            errors.push(e);
        }
        if !errors.is_empty() {
            return Err(errors.join("; "));
        }
    }

    Ok(devices)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subnet_hosts_for_ips_deduplicates_subnets_and_skips_locals() {
        let hosts = subnet_hosts_for_ips(&[
            Ipv4Addr::new(192, 168, 31, 53),
            Ipv4Addr::new(192, 168, 31, 113),
            Ipv4Addr::new(192, 168, 1, 20),
        ]);
        assert_eq!(hosts[0], Ipv4Addr::new(192, 168, 43, 1));
        assert!(!hosts.contains(&Ipv4Addr::new(192, 168, 31, 53)));
        assert!(!hosts.contains(&Ipv4Addr::new(192, 168, 31, 113)));
        assert!(!hosts.contains(&Ipv4Addr::new(192, 168, 1, 20)));
        assert!(hosts.contains(&Ipv4Addr::new(192, 168, 31, 1)));
        assert!(hosts.contains(&Ipv4Addr::new(192, 168, 1, 1)));
        let unique: HashSet<Ipv4Addr> = hosts.iter().copied().collect();
        assert_eq!(unique.len(), hosts.len());
    }
}
