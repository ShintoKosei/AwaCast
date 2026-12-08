#![allow(dead_code)]

mod adb;
mod audio;
mod discovery;
mod fit;
mod flip;
mod mediamtx;
mod mjpeg;
mod preview_shm;
mod resources;
mod sender;

#[path = "vc_windows.rs"]
mod vc;

use serde_json::{json, Value};
use std::io::Write;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

#[tokio::main]
async fn main() {
    let boot = std::time::Instant::now();
    let mut port: u16 = 0;
    let args: Vec<String> = std::env::args().collect();
    if let Some(idx) = args.iter().position(|a| a == "--port") {
        if let Some(p) = args.get(idx + 1).and_then(|s| s.parse::<u16>().ok()) {
            port = p;
        }
    }

    let listener = TcpListener::bind(("127.0.0.1", port))
        .await
        .expect("failed to bind awacast-core localhost listener");
    let bound_port = listener.local_addr().unwrap().port();
    println!("AWACAST_CORE_PORT={bound_port}");
    let _ = std::io::stdout().flush();
    eprintln!(
        "[startup] awacast-core port={bound_port} ready in {}ms",
        boot.elapsed().as_millis()
    );

    // Initialize 51MB shared-memory preview pool off the startup critical path.
    tokio::task::spawn_blocking(preview_shm::init);

    let (preview_tx, preview_rx) = watch::channel(Arc::new(Vec::<u8>::new()));
    let preview_tx = Arc::new(preview_tx);

    loop {
        let Ok((stream, _)) = listener.accept().await else {
            continue;
        };
        let tx = preview_tx.clone();
        let rx = preview_rx.clone();
        tokio::spawn(async move {
            let _ = handle_connection(stream, tx, rx).await;
        });
    }
}

async fn handle_connection(
    mut stream: TcpStream,
    preview_tx: Arc<watch::Sender<Arc<Vec<u8>>>>,
    mut preview_rx: watch::Receiver<Arc<Vec<u8>>>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mut buf = Vec::with_capacity(4096);
    let mut tmp = [0u8; 2048];
    let header_end;
    loop {
        let n = stream.read(&mut tmp).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
        if buf.len() > 65536 {
            return Ok(());
        }
    }

    let header_str = String::from_utf8_lossy(&buf[..header_end]);
    let mut lines = header_str.lines();
    let req_line = lines.next().unwrap_or("");
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("GET");
    let raw_path = parts.next().unwrap_or("/");
    let path = raw_path.split('?').next().unwrap_or("/");

    let mut content_len: usize = 0;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                content_len = v.trim().parse().unwrap_or(0);
            }
        }
    }

    let mut body = buf[header_end..].to_vec();
    while body.len() < content_len {
        let n = stream.read(&mut tmp).await?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    body.truncate(content_len);

    if method == "OPTIONS" {
        let resp = "HTTP/1.1 204 No Content\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type\r\nConnection: close\r\n\r\n";
        stream.write_all(resp.as_bytes()).await?;
        return Ok(());
    }

    // Live MJPEG multipart preview stream
    if method == "GET" && path == "/api/preview.mjpeg" {
        let _mjpeg_guard = preview_shm::MjpegSubscriberGuard::enter();
        let header = "HTTP/1.1 200 OK\r\nContent-Type: multipart/x-mixed-replace; boundary=frame\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n";
        stream.write_all(header.as_bytes()).await?;
        loop {
            if preview_rx.changed().await.is_err() {
                break;
            }
            let frame = preview_rx.borrow_and_update().clone();
            if frame.is_empty() {
                continue;
            }
            let part_header = format!(
                "--frame\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n",
                frame.len()
            );
            if stream.write_all(part_header.as_bytes()).await.is_err() {
                break;
            }
            if stream.write_all(&frame).await.is_err() {
                break;
            }
            if stream.write_all(b"\r\n").await.is_err() {
                break;
            }
        }
        return Ok(());
    }

    // Latest single JPEG frame
    if method == "GET" && path == "/api/preview/latest.jpg" {
        let frame = preview_rx.borrow().clone();
        if frame.is_empty() {
            let resp = "HTTP/1.1 204 No Content\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n";
            stream.write_all(resp.as_bytes()).await?;
        } else {
            let hdr = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                frame.len()
            );
            stream.write_all(hdr.as_bytes()).await?;
            stream.write_all(&frame).await?;
        }
        return Ok(());
    }

    let payload: Value = if body.is_empty() {
        json!({})
    } else {
        serde_json::from_slice(&body).unwrap_or_else(|_| json!({}))
    };

    let (status, json_body) = dispatch(method, path, payload, &preview_tx).await;
    let body_bytes = serde_json::to_vec(&json_body).unwrap_or_else(|_| b"{}".to_vec());
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n",
        body_bytes.len()
    );
    stream.write_all(resp.as_bytes()).await?;
    stream.write_all(&body_bytes).await?;
    Ok(())
}

async fn dispatch(
    method: &str,
    path: &str,
    body: Value,
    preview_tx: &Arc<watch::Sender<Arc<Vec<u8>>>>,
) -> (&'static str, Value) {
    match (method, path) {
        ("GET", "/api/health") => ("200 OK", json!({ "ok": true })),
        ("GET", "/api/state") => (
            "200 OK",
            json!({
                "cam": vc::cam_status(),
                "running": sender::sender_is_running(),
                "stopping": sender::sender_is_stopping(),
                "session_state": sender::sender_state_str(),
                "session_id": sender::sender_session_id(),
                "error_code": sender::sender_error_code(),
                "error_detail": sender::sender_error_detail(),
                "decoder_mode": sender::sender_decoder_mode(),
                "last_end_reason": sender::sender_last_end_reason(),
                "stream_size": sender::sender_stream_size(),
                "target_fps": sender::target_fps(),
                "stats": sender::sender_stats(),
                "latency": sender::sender_latency_stats(),
                "audio": audio::audio_stats(),
                "receiver": mediamtx::receiver_status(),
                "preview_shm": preview_shm::shm_info(),
            }),
        ),
        ("GET", "/api/preview/shm_info") => ("200 OK", json!(preview_shm::shm_info())),
        ("GET", "/api/adb/devices") => ("200 OK", json!(adb::adb_get_devices().await)),
        ("POST", "/api/adb/connect") => {
            let id = body["device_id"].as_str().unwrap_or("").to_string();
            let model = body["device_model"].as_str().unwrap_or("Android").to_string();
            let ports: Vec<u16> = body["ports"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_u64().and_then(|n| u16::try_from(n).ok()))
                        .collect()
                })
                .unwrap_or_default();
            match adb::adb_connect_device(id, model, ports).await {
                Ok(msg) => ("200 OK", json!({ "ok": true, "message": msg })),
                Err(err) => ("500 Internal Server Error", json!({ "ok": false, "error": err })),
            }
        }
        ("POST", "/api/adb/reverse") => {
            let id = body["device_id"].as_str().unwrap_or("").to_string();
            let ports: Vec<u16> = body["ports"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_u64().and_then(|n| u16::try_from(n).ok()))
                        .collect()
                })
                .unwrap_or_default();
            match adb::reverse_ports(id.clone(), ports).await {
                Ok(active) => {
                    mediamtx::set_adb_reverse_state(true, Some(id));
                    ("200 OK", json!({ "ok": true, "ports": active }))
                }
                Err(err) => ("500 Internal Server Error", json!({ "ok": false, "error": err })),
            }
        }
        ("POST", "/api/adb/reverse/clear") => {
            let id = body["device_id"].as_str().unwrap_or("").trim().to_string();
            mediamtx::set_adb_reverse_state(false, None);
            if id.is_empty() {
                adb::clear_all_reverses().await;
                ("200 OK", json!({ "ok": true }))
            } else {
                match adb::clear_reverse(&id).await {
                    Ok(msg) => ("200 OK", json!({ "ok": true, "message": msg })),
                    Err(err) => ("500 Internal Server Error", json!({ "ok": false, "error": err })),
                }
            }
        }
        ("GET", "/api/receiver/status") => ("200 OK", json!(mediamtx::receiver_status())),
        ("POST", "/api/receiver/start") => {
            let cfg: mediamtx::ReceiverConfig =
                serde_json::from_value(body).unwrap_or_default();
            let tx = (**preview_tx).clone();
            let start_res = tokio::task::spawn_blocking(move || mediamtx::start_receiver(cfg, tx))
                .await
                .unwrap_or_else(|e| Err(format!("receiver start task failed: {e}")));
            match start_res {
                Ok(mut status) => {
                    // For TCP ingest (RTSP / RTMP), silently auto-enable `adb reverse` when a USB ADB device is connected.
                    if status.protocol == "rtsp" || status.protocol == "rtmp" {
                        if let Some(dev_id) = adb::adb_get_first_device_fast().await {
                            if adb::reverse_ports(dev_id.clone(), vec![status.active_port])
                                .await
                                .is_ok()
                            {
                                mediamtx::set_adb_reverse_state(true, Some(dev_id));
                                status = mediamtx::receiver_status();
                            }
                        }
                    }
                    ("200 OK", json!({ "ok": true, "receiver": status }))
                }
                Err(err) => (
                    "500 Internal Server Error",
                    json!({ "ok": false, "error": err, "receiver": mediamtx::receiver_status() }),
                ),
            }
        }
        ("POST", "/api/receiver/stop") => {
            let stop_task = tokio::task::spawn_blocking(mediamtx::stop_receiver);
            let rev_task = tokio::time::timeout(
                std::time::Duration::from_millis(1200),
                adb::clear_all_reverses(),
            );
            let _ = tokio::join!(stop_task, rev_task);
            ("200 OK", json!({ "ok": true, "receiver": mediamtx::receiver_status() }))
        }
        ("POST", "/api/discover") => {
            let req_id = body["request_id"].as_u64().unwrap_or(1);
            match discovery::discover_devices(req_id).await {
                Ok(devices) => ("200 OK", json!({ "ok": true, "devices": devices })),
                Err(err) => ("500 Internal Server Error", json!({ "ok": false, "error": err })),
            }
        }
        ("POST", "/api/discover/cancel") => {
            discovery::cancel_device_scan();
            ("200 OK", json!({ "ok": true }))
        }
        ("POST", "/api/cam/init") => {
            let on = body["on"].as_bool().unwrap_or(false);
            let width = body["width"].as_u64().unwrap_or(1280) as u32;
            let height = body["height"].as_u64().unwrap_or(720) as u32;
            let rotation = body["rotation"].as_u64().map(|v| v as u32);
            let fps = body["fps"].as_f64().map(|v| v as f32);
            vc::init_cam(on, height, width, rotation, fps);
            ("200 OK", json!({ "ok": true, "cam": vc::cam_status() }))
        }
        ("POST", "/api/cam/active") => {
            let active = body["active"].as_bool().unwrap_or(true);
            vc::set_cam_active(active);
            ("200 OK", json!({ "ok": true }))
        }
        ("POST", "/api/cam/backend") => {
            let mode = body["mode"].as_str().unwrap_or("auto");
            vc::set_backend_mode(mode);
            ("200 OK", json!({ "ok": true, "cam": vc::cam_status() }))
        }
        ("POST", "/api/flip") => {
            let h = body["horizontal"].as_bool().unwrap_or(false);
            let v = body["vertical"].as_bool().unwrap_or(false);
            flip::set_flip(h, v);
            ("200 OK", json!({ "ok": true }))
        }
        ("POST", "/api/sender/start") => {
            let src = match body["source"].as_str().unwrap_or("rtsp").to_ascii_lowercase().as_str() {
                "mjpeg" => sender::StreamSource::Mjpeg,
                _ => sender::StreamSource::Rtsp,
            };
            let url = body["url"].as_str().unwrap_or("").to_string();
            let opts = sender::StreamStartOptions {
                host: body["host"].as_str().map(|s| s.to_string()),
                port: body["port"].as_u64().and_then(|n| u16::try_from(n).ok()),
                username: body["username"].as_str().map(|s| s.to_string()),
                password: body["password"].as_str().map(|s| s.to_string()),
                companion_audio_port: body["companion_audio_port"]
                    .as_u64()
                    .and_then(|n| u16::try_from(n).ok()),
                companion_audio_url: body["companion_audio_url"].as_str().map(|s| s.to_string()),
                control_port: body["control_port"].as_u64().and_then(|n| u16::try_from(n).ok()),
                is_push_receiver: false,
            };
            let tx = (**preview_tx).clone();
            // Always tear down any active receiver / adb reverse / lingering sender before starting pull.
            if mediamtx::is_receiver_running() {
                let _ = tokio::task::spawn_blocking(mediamtx::stop_receiver).await;
                let _ = tokio::time::timeout(
                    std::time::Duration::from_millis(1000),
                    adb::clear_all_reverses(),
                )
                .await;
            }
            let started = tokio::task::spawn_blocking(move || {
                if sender::sender_is_running() || sender::sender_is_stopping() {
                    sender::stop_sender_and_wait(std::time::Duration::from_millis(1000));
                }
                sender::start_sender_with_options(src, url, opts, tx)
            })
            .await
            .unwrap_or(false);
            if started {
                (
                    "200 OK",
                    json!({
                        "ok": true,
                        "session_id": sender::sender_session_id(),
                        "session_state": sender::sender_state_str(),
                    }),
                )
            } else {
                (
                    "200 OK",
                    json!({
                        "ok": false,
                        "error_code": sender::sender_error_code(),
                        "detail": sender::sender_error_detail(),
                        "session_state": sender::sender_state_str(),
                    }),
                )
            }
        }
        ("POST", "/api/sender/stop") => {
            let _ = tokio::task::spawn_blocking(|| {
                sender::stop_sender_and_wait(std::time::Duration::from_millis(300));
            })
            .await;
            ("200 OK", json!({ "ok": true, "session_state": sender::sender_state_str() }))
        }
        ("POST", "/api/sender/decoder") => {
            sender::set_decoder_mode(body["mode"].as_str().unwrap_or("auto").to_string());
            ("200 OK", json!({ "ok": true }))
        }
        ("POST", "/api/sender/target_fps") => {
            sender::set_target_fps(body["fps"].as_u64().unwrap_or(0) as u32);
            ("200 OK", json!({ "ok": true }))
        }
        ("POST", "/api/sender/low_latency") => {
            sender::set_low_latency_mode(body["enabled"].as_bool().unwrap_or(true));
            ("200 OK", json!({ "ok": true }))
        }
        ("POST", "/api/sender/rtsp_transport") => {
            sender::set_rtsp_transport(body["mode"].as_str().unwrap_or("auto").to_string());
            ("200 OK", json!({ "ok": true }))
        }
        ("POST", "/api/sender/preview_enabled") => {
            sender::set_preview_enabled(body["enabled"].as_bool().unwrap_or(true));
            ("200 OK", json!({ "ok": true }))
        }
        ("GET", "/api/audio/devices") => ("200 OK", json!(audio::list_audio_devices())),
        ("POST", "/api/audio/enabled") => {
            audio::set_audio_enabled(body["enabled"].as_bool().unwrap_or(false));
            ("200 OK", json!({ "ok": true }))
        }
        ("POST", "/api/audio/device") => {
            let name = body["device_name"].as_str().map(|s| s.to_string());
            audio::set_audio_device(name);
            ("200 OK", json!({ "ok": true }))
        }
        ("POST", "/api/audio/volume") => {
            audio::set_audio_volume(body["volume"].as_f64().unwrap_or(1.0) as f32);
            ("200 OK", json!({ "ok": true }))
        }
        ("POST", "/api/audio/muted") => {
            audio::set_audio_muted(body["muted"].as_bool().unwrap_or(false));
            ("200 OK", json!({ "ok": true }))
        }
        ("POST", "/api/audio/delay") => {
            audio::set_audio_delay_ms(body["delay_ms"].as_i64().unwrap_or(0) as i32);
            ("200 OK", json!({ "ok": true }))
        }
        ("POST", "/api/audio/lip_sync") => {
            audio::set_audio_lip_sync(body["enabled"].as_bool().unwrap_or(true));
            ("200 OK", json!({ "ok": true }))
        }
        ("POST", "/api/audio/target_buffer") => {
            let target_ms = body["target_ms"].as_f64().unwrap_or(55.0) as f32;
            audio::set_audio_target_buffer_ms(target_ms);
            ("200 OK", json!({ "ok": true, "target_buffer_ms": audio::audio_target_buffer_ms() }))
        }
        ("POST", "/api/driver/register") => {
            let mut errors = Vec::new();
            for name in ["awacast-dshow-vcam.dll", "awacast-mf-vcam.dll"] {
                let dll = resources::resource_path(name);
                if dll.is_file() {
                    match std::process::Command::new("regsvr32")
                        .args(["/s", &dll.to_string_lossy()])
                        .status()
                    {
                        Ok(st) if st.success() => {}
                        Ok(st) => errors.push(format!("{name}: regsvr32 exited with {st}")),
                        Err(e) => errors.push(format!("{name}: {e}")),
                    }
                } else {
                    errors.push(format!("{name} not found"));
                }
            }
            if errors.is_empty() {
                ("200 OK", json!({ "ok": true }))
            } else {
                ("500 Internal Server Error", json!({ "ok": false, "error": errors.join("; ") }))
            }
        }
        ("POST", "/api/shutdown") => {
            mediamtx::stop_receiver();
            adb::clear_all_reverses().await;
            sender::stop_sender();
            vc::init_cam(false, 720, 1280, Some(0), Some(30.0));
            adb::adb_kill_server();
            std::thread::spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(120));
                std::process::exit(0);
            });
            ("200 OK", json!({ "ok": true }))
        }
        _ => ("404 Not Found", json!({ "error": "not found" })),
    }
}
