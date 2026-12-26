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
const MAX_DISCOVERY_BODY_BYTES: usize = 64 * 1024;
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
    SCAN_GENERATION.fetch_add(1, Ordering::AcqRel).wrapping_add(1)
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

pub(crate) fn resolve_mdns_ports(
    protocol: &str,
    raw_port: u16,
    prop_stream_port: Option<&str>,
    prop_control_port: Option<&str>,
) -> (u16, u16) {
    let is_rtsp = protocol.to_ascii_uppercase().contains("RTSP");
    let control_port = prop_control_port
        .and_then(|s| s.trim().parse::<u16>().ok())
        .filter(|&p| p > 0)
        .unwrap_or(HTTP_PORT);
    let fallback_stream_port = if is_rtsp && (raw_port == 0 || raw_port == HTTP_PORT) {
        8554
    } else if raw_port > 0 {
        raw_port
    } else if is_rtsp {
        8554
    } else {
        HTTP_PORT
    };
    let stream_port = prop_stream_port
        .and_then(|s| s.trim().parse::<u16>().ok())
        .filter(|&p| p > 0)
        .unwrap_or(fallback_stream_port);
    (stream_port, control_port)
}

fn scan_mdns_blocking(
    generation: u64,
    _request_id: u64,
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
                        .map(str::trim)
                        .filter(|s| !s.is_empty() && s.len() <= 64)
                        .unwrap_or("MJPEG")
                        .to_owned();
                    let (stream_port, control_port) = resolve_mdns_ports(
                        &protocol,
                        info.get_port(),
                        info.get_property_val_str("stream_port"),
                        info.get_property_val_str("control_port"),
                    );
                    let source = info
                        .get_property_val_str("source")
                        .map(str::trim)
                        .filter(|s| !s.is_empty() && s.len() <= 64)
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
    match daemon.shutdown() {
        Ok(rx) => {
            let _ = rx.recv_timeout(Duration::from_millis(250));
        }
        Err(error) => {
            eprintln!("mDNS daemon shutdown reported an error: {error}");
        }
    }
    result
}

pub async fn scan_mdns() -> Result<Vec<AwaDevice>, String> {
    let generation = begin_scan();
    tokio::task::spawn_blocking(move || scan_mdns_blocking(generation, 0))
        .await
        .map_err(|e| format!("mDNS worker failed: {e}"))?
}

fn default_route_ipv4() -> Result<Ipv4Addr, String> {
    let interface = Interface::default()
        .map_err(|e| format!("Could not find the default network adapter: {e}"))?;
    interface
        .ipv4
        .iter()
        .map(|network| network.addr)
        .find(|ip| !ip.is_loopback() && !ip.is_unspecified() && !ip.is_link_local())
        .ok_or_else(|| "The default network adapter has no active IPv4 address".to_owned())
}

pub(crate) fn subnet_hosts(local_ip: Ipv4Addr) -> Vec<Ipv4Addr> {
    let octets = local_ip.octets();
    let hotspot = Ipv4Addr::new(192, 168, 43, 1);
    let mut hosts = Vec::with_capacity(254);
    for host in 1..=254 {
        let ip = Ipv4Addr::new(octets[0], octets[1], octets[2], host);
        if ip != local_ip && ip != hotspot {
            hosts.push(ip);
        }
    }
    if local_ip != hotspot {
        hosts.insert(0, hotspot);
    }
    hosts
}

fn device_from_features(ip: Ipv4Addr, features: FeaturesResponse) -> Option<AwaDevice> {
    features.resolutions.as_ref()?;
    let protocol = features.stream_protocol?.trim().to_owned();
    if protocol.is_empty() || protocol.len() > 64 {
        return None;
    }
    let is_rtsp = protocol.to_ascii_uppercase().contains("RTSP");
    let control_port = features
        .server_port
        .filter(|&p| p > 0)
        .unwrap_or(HTTP_PORT);
    let stream_port = if is_rtsp {
        features.rtsp_port.filter(|&p| p > 0).unwrap_or(8554)
    } else {
        control_port
    };
    let source = features
        .input_source
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 64)
        .unwrap_or("camera")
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

async fn probe_host(client: &reqwest::Client, ip: Ipv4Addr) -> Option<AwaDevice> {
    let url = format!("http://{ip}:{HTTP_PORT}/features");
    let mut response = client.get(url).send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    if response
        .content_length()
        .is_some_and(|len| len > MAX_DISCOVERY_BODY_BYTES as u64)
    {
        return None;
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if body.len().saturating_add(chunk.len()) > MAX_DISCOVERY_BODY_BYTES {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    let features: FeaturesResponse = serde_json::from_slice(&body).ok()?;
    device_from_features(ip, features)
}

async fn scan_subnet_inner(
    generation: u64,
    _request_id: u64,
) -> Result<Vec<AwaDevice>, String> {
    let local_ip = default_route_ipv4()?;
    let client = reqwest::Client::builder()
        .timeout(HTTP_PROBE_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .build()
        .map_err(|e| format!("Could not create HTTP discovery client: {e}"))?;
    let mut hosts = subnet_hosts(local_ip).into_iter();
    let mut devices = Vec::new();
    let mut seen = HashSet::new();

    // Probe the common Android hotspot address before the subnet sweep.
    if !is_cancelled(generation)
        && let Some(hotspot) = hosts.next()
        && let Some(device) = probe_host(&client, hotspot).await
    {
        let _ = add_device(&mut devices, &mut seen, device);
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

    let (mut devices, _mdns_error) = match mdns {
        Ok(Ok(devices)) => (devices, None),
        Ok(Err(error)) => (Vec::new(), Some(error)),
        Err(error) => (Vec::new(), Some(format!("mDNS worker failed: {error}"))),
    };
    let mut seen: HashSet<String> = devices.iter().map(|d| d.ip.clone()).collect();

    if devices.is_empty()
        && !is_cancelled(generation)
        && let Ok(found) = scan_subnet_inner(generation, request_id).await
    {
        for device in found {
            add_device(&mut devices, &mut seen, device);
        }
    }

    Ok(devices)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn subnet_hosts_excludes_self_even_when_self_is_hotspot() {
        let hotspot = Ipv4Addr::new(192, 168, 43, 1);
        let hosts_on_hotspot = subnet_hosts(hotspot);
        assert!(!hosts_on_hotspot.contains(&hotspot));
        assert_eq!(hosts_on_hotspot.len(), 253);

        let lan_ip = Ipv4Addr::new(192, 168, 1, 42);
        let hosts_on_lan = subnet_hosts(lan_ip);
        assert_eq!(hosts_on_lan.first().copied(), Some(hotspot));
        assert!(!hosts_on_lan.contains(&lan_ip));
        assert_eq!(hosts_on_lan.len(), 254);
    }

    #[test]
    fn device_from_features_and_mdns_ports_handle_zero_and_invalid_inputs() {
        let ip = Ipv4Addr::new(192, 168, 1, 88);
        let dev = device_from_features(
            ip,
            FeaturesResponse {
                resolutions: Some(vec!["1280x720".to_string()]),
                stream_protocol: Some("RTSP".to_string()),
                server_port: Some(0),
                rtsp_port: Some(0),
                input_source: Some("Screen".to_string()),
            },
        )
        .expect("valid features");
        assert_eq!(dev.control_port, HTTP_PORT);
        assert_eq!(dev.stream_port, 8554);
        assert_eq!(dev.source, "screen");

        // Blank or oversized protocol rejected.
        assert!(device_from_features(
            ip,
            FeaturesResponse {
                resolutions: Some(vec!["720p".to_string()]),
                stream_protocol: Some("   ".to_string()),
                server_port: Some(8080),
                rtsp_port: Some(8554),
                input_source: None,
            },
        )
        .is_none());

        assert_eq!(resolve_mdns_ports("RTSP", 8080, None, None), (8554, 8080));
        assert_eq!(resolve_mdns_ports("MJPEG", 0, Some("0"), Some("0")), (8080, 8080));
        assert_eq!(
            resolve_mdns_ports("RTSP", 8080, Some("9554"), Some("9080")),
            (9554, 9080)
        );
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]

        #[test]
        fn prop_resolve_mdns_ports_always_nonzero(
            proto in "\\PC{0,32}",
            raw_port in any::<u16>(),
            prop_stream in prop::option::of("\\PC{0,16}"),
            prop_control in prop::option::of("\\PC{0,16}"),
        ) {
            let (stream_port, control_port) = resolve_mdns_ports(
                &proto,
                raw_port,
                prop_stream.as_deref(),
                prop_control.as_deref(),
            );
            prop_assert!(stream_port > 0);
            prop_assert!(control_port > 0);
        }
    }
}
