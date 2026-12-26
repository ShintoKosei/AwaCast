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
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{watch, Semaphore};

const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_BODY_BYTES: usize = 64 * 1024;
const REQUEST_IO_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_CONCURRENT_CONNECTIONS: usize = 128;

#[derive(Clone, Debug, PartialEq, Eq)]
enum AuthPolicy {
    Required(String),
    DisabledInsecureDev,
}

/// Minimal zero-dependency FIPS 180-4 SHA-256 used to normalize secret lengths
/// before constant-time comparison (eliminates length-mismatch timing leaks).
fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
        0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity(data.len() + 72);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(delta);
        }
    }
    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    let ha = sha256(a);
    let hb = sha256(b);
    let mut diff = 0u8;
    for i in 0..32 {
        diff |= ha[i] ^ hb[i];
    }
    diff == 0
}

#[cfg(windows)]
fn generate_ephemeral_token() -> Result<String, String> {
    #[link(name = "bcrypt")]
    unsafe extern "system" {
        fn BCryptGenRandom(
            h_algorithm: *mut std::ffi::c_void,
            pb_buffer: *mut u8,
            cb_buffer: u32,
            dw_flags: u32,
        ) -> i32;
    }
    const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x0000_0002;
    let mut bytes = [0u8; 32];
    let status = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            bytes.as_mut_ptr(),
            bytes.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status != 0 {
        return Err(format!("OS CSPRNG (BCryptGenRandom) failed with status {status}"));
    }
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(not(windows))]
fn generate_ephemeral_token() -> Result<String, String> {
    use std::io::Read;
    let mut bytes = [0u8; 32];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .map_err(|e| format!("OS CSPRNG (/dev/urandom) failed: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn try_resolve_auth_policy_from(
    token_env: Option<String>,
    allow_insecure_env: Option<String>,
) -> Result<AuthPolicy, String> {
    if let Some(tok) = token_env.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        return Ok(AuthPolicy::Required(tok));
    }
    if allow_insecure_env
        .as_deref()
        .map(str::trim)
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
    {
        eprintln!("[security] WARNING: AWACAST_CORE_ALLOW_INSECURE=1 enabled; local API auth is disabled");
        return Ok(AuthPolicy::DisabledInsecureDev);
    }
    // Fail-closed default: generate an unguessable in-memory token so accidental standalone runs
    // never expose an unauthenticated localhost control plane.
    Ok(AuthPolicy::Required(generate_ephemeral_token()?))
}

#[cfg(test)]
fn resolve_auth_policy_from(token_env: Option<String>, allow_insecure_env: Option<String>) -> AuthPolicy {
    try_resolve_auth_policy_from(token_env, allow_insecure_env)
        .expect("OS CSPRNG available in tests")
}

fn authorize_request(
    policy: &AuthPolicy,
    origin: Option<&str>,
    sec_fetch_site: Option<&str>,
    token_header: Option<&str>,
    auth_header: Option<&str>,
) -> Result<(), (&'static str, &'static str)> {
    // Reject browser-originated requests unconditionally; native Flutter/HTTP clients never send Origin.
    if origin.map(str::trim).is_some_and(|o| !o.is_empty()) {
        return Err(("403 Forbidden", "cross-origin browser requests are forbidden"));
    }
    if sec_fetch_site
        .map(str::trim)
        .is_some_and(|s| !s.is_empty() && !s.eq_ignore_ascii_case("none"))
    {
        return Err(("403 Forbidden", "browser fetch requests are forbidden"));
    }
    let AuthPolicy::Required(expected) = policy else {
        return Ok(());
    };
    let supplied = token_header
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            auth_header
                .map(str::trim)
                .and_then(|v| {
                    let (scheme, rest) = v.split_once(' ')?;
                    scheme.eq_ignore_ascii_case("bearer").then_some(rest.trim())
                })
                .filter(|s| !s.is_empty())
        });
    match supplied {
        Some(tok) if constant_time_eq(tok.as_bytes(), expected.as_bytes()) => Ok(()),
        _ => Err(("401 Unauthorized", "missing or invalid X-AwaCast-Token")),
    }
}

async fn write_all_bounded(
    stream: &mut TcpStream,
    data: &[u8],
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    match tokio::time::timeout(REQUEST_IO_TIMEOUT, stream.write_all(data)).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => Err(Box::new(e)),
        Err(_) => Err(Box::new(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "response write timed out",
        ))),
    }
}

async fn write_json_response(
    stream: &mut TcpStream,
    status: &str,
    json_body: &Value,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let body_bytes = serde_json::to_vec(json_body).unwrap_or_else(|_| b"{}".to_vec());
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        body_bytes.len()
    );
    write_all_bounded(stream, resp.as_bytes()).await?;
    write_all_bounded(stream, &body_bytes).await?;
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
struct ParsedRequestHead {
    method: String,
    path: String,
    content_len: usize,
    origin: Option<String>,
    sec_fetch_site: Option<String>,
    token_header: Option<String>,
    auth_header: Option<String>,
}

fn parse_http_request_head(header_bytes: &[u8]) -> Result<ParsedRequestHead, (&'static str, &'static str)> {
    let header_str = String::from_utf8_lossy(header_bytes);
    let mut lines = header_str.lines();
    let req_line = lines.next().unwrap_or("").trim();
    let mut parts = req_line.split_whitespace();
    let Some(method) = parts.next() else {
        return Err(("400 Bad Request", "malformed HTTP request line"));
    };
    let Some(raw_path) = parts.next() else {
        return Err(("400 Bad Request", "malformed HTTP request line"));
    };
    let path = raw_path.split('?').next().unwrap_or("/");

    let mut content_len: Option<usize> = None;
    let mut origin: Option<String> = None;
    let mut sec_fetch_site: Option<String> = None;
    let mut token_header: Option<String> = None;
    let mut auth_header: Option<String> = None;

    for line in lines {
        if line.is_empty() {
            break;
        }
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        if key.eq_ignore_ascii_case("transfer-encoding") {
            return Err(("400 Bad Request", "Transfer-Encoding is not supported"));
        } else if key.eq_ignore_ascii_case("content-length") {
            match val.parse::<usize>() {
                Ok(len) if len <= MAX_BODY_BYTES => {
                    if let Some(prev) = content_len {
                        if prev != len {
                            return Err(("400 Bad Request", "conflicting Content-Length headers"));
                        }
                    } else {
                        content_len = Some(len);
                    }
                }
                Ok(_) => {
                    return Err(("413 Payload Too Large", "request body exceeds 64KB limit"));
                }
                Err(_) => {
                    return Err(("400 Bad Request", "invalid Content-Length"));
                }
            }
        } else if key.eq_ignore_ascii_case("origin") {
            origin = Some(val.to_string());
        } else if key.eq_ignore_ascii_case("sec-fetch-site") {
            sec_fetch_site = Some(val.to_string());
        } else if key.eq_ignore_ascii_case("x-awacast-token") {
            token_header = Some(val.to_string());
        } else if key.eq_ignore_ascii_case("authorization") {
            auth_header = Some(val.to_string());
        }
    }

    Ok(ParsedRequestHead {
        method: method.to_string(),
        path: path.to_string(),
        content_len: content_len.unwrap_or(0),
        origin,
        sec_fetch_site,
        token_header,
        auth_header,
    })
}

fn parse_port_arg(args: &[String]) -> u16 {
    args.iter()
        .position(|a| a == "--port")
        .and_then(|idx| args.get(idx + 1))
        .and_then(|s| s.trim().parse::<u16>().ok())
        .unwrap_or(0)
}

#[tokio::main]
async fn main() {
    let boot = std::time::Instant::now();
    let args: Vec<String> = std::env::args().collect();
    let port = parse_port_arg(&args);

    let auth_policy = match try_resolve_auth_policy_from(
        std::env::var("AWACAST_CORE_TOKEN").ok(),
        std::env::var("AWACAST_CORE_ALLOW_INSECURE").ok(),
    ) {
        Ok(policy) => Arc::new(policy),
        Err(err) => {
            eprintln!("[startup] fatal auth initialization failure: {err}");
            std::process::exit(1);
        }
    };

    let listener = match TcpListener::bind(("127.0.0.1", port)).await {
        Ok(l) => l,
        Err(err) => {
            eprintln!("[startup] failed to bind awacast-core localhost listener on port {port}: {err}");
            std::process::exit(1);
        }
    };
    let bound_port = match listener.local_addr() {
        Ok(addr) => addr.port(),
        Err(err) => {
            eprintln!("[startup] failed to inspect bound localhost port: {err}");
            std::process::exit(1);
        }
    };
    println!("AWACAST_CORE_PORT={bound_port}");
    let _ = std::io::stdout().flush();
    eprintln!(
        "[startup] awacast-core port={bound_port} auth={} ready in {}ms",
        matches!(*auth_policy, AuthPolicy::Required(_)),
        boot.elapsed().as_millis()
    );

    // Initialize 51MB shared-memory preview pool off the startup critical path.
    tokio::task::spawn_blocking(preview_shm::init);

    let (preview_tx, preview_rx) = watch::channel(Arc::new(Vec::<u8>::new()));
    let preview_tx = Arc::new(preview_tx);
    let conn_limit = Arc::new(Semaphore::new(MAX_CONCURRENT_CONNECTIONS));

    loop {
        let permit = match conn_limit.clone().acquire_owned().await {
            Ok(p) => p,
            Err(_) => break,
        };
        let (stream, _) = match listener.accept().await {
            Ok(conn) => conn,
            Err(err) => {
                drop(permit);
                eprintln!("[http] accept error: {err}");
                tokio::time::sleep(Duration::from_millis(20)).await;
                continue;
            }
        };
        let tx = preview_tx.clone();
        let rx = preview_rx.clone();
        let policy = auth_policy.clone();
        tokio::spawn(async move {
            let _permit = permit;
            let _ = handle_connection(stream, tx, rx, policy).await;
        });
    }
}

enum HeaderReadStatus {
    Complete(usize),
    TooLarge,
    Closed,
}

async fn handle_connection(
    mut stream: TcpStream,
    preview_tx: Arc<watch::Sender<Arc<Vec<u8>>>>,
    mut preview_rx: watch::Receiver<Arc<Vec<u8>>>,
    auth_policy: Arc<AuthPolicy>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mut buf = Vec::with_capacity(4096);
    let mut tmp = [0u8; 2048];
    let header_end = match tokio::time::timeout(REQUEST_IO_TIMEOUT, async {
        loop {
            let n = stream.read(&mut tmp).await?;
            if n == 0 {
                return Ok::<HeaderReadStatus, std::io::Error>(HeaderReadStatus::Closed);
            }
            buf.extend_from_slice(&tmp[..n]);
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                if pos + 4 > MAX_HEADER_BYTES {
                    return Ok(HeaderReadStatus::TooLarge);
                }
                return Ok(HeaderReadStatus::Complete(pos + 4));
            }
            if buf.len() > MAX_HEADER_BYTES {
                return Ok(HeaderReadStatus::TooLarge);
            }
        }
    })
    .await
    {
        Ok(Ok(HeaderReadStatus::Complete(end))) => end,
        Ok(Ok(HeaderReadStatus::TooLarge)) => {
            let _ = write_json_response(
                &mut stream,
                "431 Request Header Fields Too Large",
                &json!({ "ok": false, "error": "request headers exceed 16KB limit" }),
            )
            .await;
            return Ok(());
        }
        _ => return Ok(()),
    };

    let head = match parse_http_request_head(&buf[..header_end]) {
        Ok(h) => h,
        Err((status, msg)) => {
            write_json_response(&mut stream, status, &json!({ "ok": false, "error": msg })).await?;
            return Ok(());
        }
    };

    if let Err((status, msg)) = authorize_request(
        &auth_policy,
        head.origin.as_deref(),
        head.sec_fetch_site.as_deref(),
        head.token_header.as_deref(),
        head.auth_header.as_deref(),
    ) {
        write_json_response(&mut stream, status, &json!({ "ok": false, "error": msg })).await?;
        return Ok(());
    }

    if head.method == "OPTIONS" {
        write_json_response(
            &mut stream,
            "405 Method Not Allowed",
            &json!({ "ok": false, "error": "OPTIONS preflight is disabled" }),
        )
        .await?;
        return Ok(());
    }

    let mut body = buf[header_end..].to_vec();
    if body.len() < head.content_len {
        let read_res = tokio::time::timeout(REQUEST_IO_TIMEOUT, async {
            while body.len() < head.content_len {
                let n = stream.read(&mut tmp).await?;
                if n == 0 {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::UnexpectedEof,
                        "incomplete request body",
                    ));
                }
                if body.len().saturating_add(n) > MAX_BODY_BYTES {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "payload too large",
                    ));
                }
                body.extend_from_slice(&tmp[..n]);
            }
            Ok::<(), std::io::Error>(())
        })
        .await;
        match read_res {
            Ok(Ok(())) => {}
            Ok(Err(e)) if e.kind() == std::io::ErrorKind::InvalidData => {
                write_json_response(
                    &mut stream,
                    "413 Payload Too Large",
                    &json!({ "ok": false, "error": "request body exceeds 64KB limit" }),
                )
                .await?;
                return Ok(());
            }
            Ok(Err(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                write_json_response(
                    &mut stream,
                    "400 Bad Request",
                    &json!({ "ok": false, "error": "incomplete request body" }),
                )
                .await?;
                return Ok(());
            }
            _ => {
                write_json_response(
                    &mut stream,
                    "408 Request Timeout",
                    &json!({ "ok": false, "error": "timed out reading request body" }),
                )
                .await?;
                return Ok(());
            }
        }
    }
    body.truncate(head.content_len);

    // Live MJPEG multipart preview stream (authenticated)
    if head.method == "GET" && head.path == "/api/preview.mjpeg" {
        let _mjpeg_guard = preview_shm::MjpegSubscriberGuard::enter();
        let header = "HTTP/1.1 200 OK\r\nContent-Type: multipart/x-mixed-replace; boundary=frame\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n";
        write_all_bounded(&mut stream, header.as_bytes()).await?;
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
            if write_all_bounded(&mut stream, part_header.as_bytes()).await.is_err() {
                break;
            }
            if write_all_bounded(&mut stream, &frame).await.is_err() {
                break;
            }
            if write_all_bounded(&mut stream, b"\r\n").await.is_err() {
                break;
            }
        }
        return Ok(());
    }

    // Latest single JPEG frame (authenticated)
    if head.method == "GET" && head.path == "/api/preview/latest.jpg" {
        let frame = preview_rx.borrow().clone();
        if frame.is_empty() {
            let resp = "HTTP/1.1 204 No Content\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n";
            write_all_bounded(&mut stream, resp.as_bytes()).await?;
        } else {
            let hdr = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
                frame.len()
            );
            write_all_bounded(&mut stream, hdr.as_bytes()).await?;
            write_all_bounded(&mut stream, &frame).await?;
        }
        return Ok(());
    }

    let payload: Value = if body.is_empty() {
        json!({})
    } else {
        match serde_json::from_slice(&body) {
            Ok(v) => v,
            Err(_) => {
                write_json_response(
                    &mut stream,
                    "400 Bad Request",
                    &json!({ "ok": false, "error": "invalid JSON payload" }),
                )
                .await?;
                return Ok(());
            }
        }
    };

    let (status, json_body) = dispatch(&head.method, &head.path, payload, &preview_tx).await;
    write_json_response(&mut stream, status, &json_body).await?;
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
                    if (status.protocol == "rtsp" || status.protocol == "rtmp")
                        && let Some(dev_id) = adb::adb_get_first_device_fast().await
                        && adb::reverse_ports(dev_id.clone(), vec![status.active_port])
                            .await
                            .is_ok()
                    {
                        mediamtx::set_adb_reverse_state(true, Some(dev_id));
                        status = mediamtx::receiver_status();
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
            let width = body["width"]
                .as_u64()
                .and_then(|v| u32::try_from(v).ok())
                .filter(|&v| v > 0)
                .map(|v| v.clamp(16, 16384))
                .unwrap_or(1280);
            let height = body["height"]
                .as_u64()
                .and_then(|v| u32::try_from(v).ok())
                .filter(|&v| v > 0)
                .map(|v| v.clamp(16, 16384))
                .unwrap_or(720);
            let rotation = body["rotation"]
                .as_u64()
                .and_then(|v| u32::try_from(v).ok());
            let fps = body["fps"]
                .as_f64()
                .filter(|v| v.is_finite() && *v >= 0.0)
                .map(|v| (v as f32).clamp(0.0, 240.0));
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
            let fps = body["fps"]
                .as_u64()
                .map(|v| u32::try_from(v).unwrap_or(240))
                .unwrap_or(0);
            sender::set_target_fps(fps);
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
            let volume = body["volume"]
                .as_f64()
                .filter(|v| v.is_finite())
                .map(|v| v as f32)
                .unwrap_or(1.0);
            audio::set_audio_volume(volume);
            ("200 OK", json!({ "ok": true }))
        }
        ("POST", "/api/audio/muted") => {
            audio::set_audio_muted(body["muted"].as_bool().unwrap_or(false));
            ("200 OK", json!({ "ok": true }))
        }
        ("POST", "/api/audio/delay") => {
            let delay_ms = body["delay_ms"]
                .as_i64()
                .map(|v| v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
                .unwrap_or(0);
            audio::set_audio_delay_ms(delay_ms);
            ("200 OK", json!({ "ok": true }))
        }
        ("POST", "/api/audio/lip_sync") => {
            audio::set_audio_lip_sync(body["enabled"].as_bool().unwrap_or(true));
            ("200 OK", json!({ "ok": true }))
        }
        ("POST", "/api/audio/target_buffer") => {
            let target_ms = body["target_ms"]
                .as_f64()
                .filter(|v| v.is_finite())
                .map(|v| v as f32)
                .unwrap_or(55.0);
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
            let stop_rec = tokio::task::spawn_blocking(mediamtx::stop_receiver);
            let fwd_clear = tokio::time::timeout(
                Duration::from_millis(1200),
                adb::clear_all_forwards(),
            );
            let rev_clear = tokio::time::timeout(
                Duration::from_millis(1200),
                adb::clear_all_reverses(),
            );
            let _ = tokio::join!(stop_rec, fwd_clear, rev_clear);
            let _ = tokio::task::spawn_blocking(|| {
                sender::stop_sender_and_wait(Duration::from_millis(400));
                vc::init_cam(false, 720, 1280, Some(0), Some(30.0));
                adb::adb_kill_server();
            })
            .await;
            let _ = std::thread::Builder::new()
                .name("awacast-shutdown".to_string())
                .spawn(|| {
                    std::thread::sleep(Duration::from_millis(120));
                    std::process::exit(0);
                });
            ("200 OK", json!({ "ok": true }))
        }
        _ => ("404 Not Found", json!({ "error": "not found" })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn sha256_and_constant_time_eq_handle_nist_vectors_and_varied_lengths() {
        let hex = |d: [u8; 32]| d.iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert_eq!(
            hex(sha256(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            hex(sha256(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(constant_time_eq(b"secret-token-xyz", b"secret-token-xyz"));
        assert!(!constant_time_eq(b"short", b"much-longer-secret"));
        assert!(!constant_time_eq(b"secret-token-xy1", b"secret-token-xy2"));
    }

    #[test]
    fn auth_policy_fails_closed_by_default() {
        let p = resolve_auth_policy_from(None, None);
        match p {
            AuthPolicy::Required(tok) => assert_eq!(tok.len(), 64),
            AuthPolicy::DisabledInsecureDev => panic!("default policy must fail closed"),
        }
        assert_eq!(
            resolve_auth_policy_from(Some(" my-secret ".into()), None),
            AuthPolicy::Required("my-secret".into())
        );
        assert_eq!(
            resolve_auth_policy_from(None, Some("1".into())),
            AuthPolicy::DisabledInsecureDev
        );
    }

    #[test]
    fn authorize_request_blocks_missing_token_and_browser_origins() {
        let policy = AuthPolicy::Required("secret-token-123".to_string());
        assert!(authorize_request(&policy, None, None, Some("secret-token-123"), None).is_ok());
        assert!(authorize_request(&policy, None, None, None, Some("Bearer secret-token-123")).is_ok());
        assert_eq!(
            authorize_request(&policy, None, None, None, None).unwrap_err().0,
            "401 Unauthorized"
        );
        assert_eq!(
            authorize_request(&policy, None, None, Some("wrong-token"), None).unwrap_err().0,
            "401 Unauthorized"
        );
        // Cross-origin browser request rejected even if token were present or auth disabled.
        assert_eq!(
            authorize_request(
                &policy,
                Some("https://evil.example"),
                None,
                Some("secret-token-123"),
                None
            )
            .unwrap_err()
            .0,
            "403 Forbidden"
        );
        assert_eq!(
            authorize_request(
                &AuthPolicy::DisabledInsecureDev,
                Some("http://localhost:3000"),
                None,
                None,
                None
            )
            .unwrap_err()
            .0,
            "403 Forbidden"
        );
        assert_eq!(
            authorize_request(&policy, None, Some("cross-site"), Some("secret-token-123"), None)
                .unwrap_err()
                .0,
            "403 Forbidden"
        );
    }

    async fn roundtrip(raw_req: &str, policy: AuthPolicy) -> String {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = watch::channel(Arc::new(Vec::<u8>::new()));
        let tx = Arc::new(tx);
        let policy = Arc::new(policy);

        let srv = tokio::spawn(async move {
            let (sock, _) = listener.accept().await.unwrap();
            let _ = handle_connection(sock, tx, rx, policy).await;
        });

        let mut client = TcpStream::connect(addr).await.unwrap();
        client.write_all(raw_req.as_bytes()).await.unwrap();
        let mut resp = Vec::new();
        client.read_to_end(&mut resp).await.unwrap();
        let _ = srv.await;
        String::from_utf8_lossy(&resp).to_string()
    }

    #[tokio::test]
    async fn http_server_enforces_auth_no_cors_and_body_limits() {
        let policy = AuthPolicy::Required("test-tok-xyz".to_string());

        // 1. Unauthenticated request -> 401 and zero CORS headers
        let r1 = roundtrip("GET /api/health HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n", policy.clone()).await;
        assert!(r1.starts_with("HTTP/1.1 401 Unauthorized"));
        assert!(!r1.to_ascii_lowercase().contains("access-control-allow-origin"));

        // 2. Cross-origin browser probe -> 403
        let r2 = roundtrip(
            "OPTIONS /api/state HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: https://evil.example\r\n\r\n",
            policy.clone(),
        )
        .await;
        assert!(r2.starts_with("HTTP/1.1 403 Forbidden"));
        assert!(!r2.to_ascii_lowercase().contains("access-control-allow-origin"));

        // 3. Oversized Content-Length -> 413 Payload Too Large
        let r3 = roundtrip(
            "POST /api/flip HTTP/1.1\r\nHost: 127.0.0.1\r\nX-AwaCast-Token: test-tok-xyz\r\nContent-Length: 9999999\r\n\r\n",
            policy.clone(),
        )
        .await;
        assert!(r3.starts_with("HTTP/1.1 413 Payload Too Large"));

        // 4. Malformed JSON -> 400 Bad Request
        let r4 = roundtrip(
            "POST /api/flip HTTP/1.1\r\nHost: 127.0.0.1\r\nX-AwaCast-Token: test-tok-xyz\r\nContent-Length: 5\r\n\r\n{bad!",
            policy.clone(),
        )
        .await;
        assert!(r4.starts_with("HTTP/1.1 400 Bad Request"));

        // 5. Valid authenticated health check -> 200 OK without wildcard CORS
        let r5 = roundtrip(
            "GET /api/health HTTP/1.1\r\nHost: 127.0.0.1\r\nX-AwaCast-Token: test-tok-xyz\r\n\r\n",
            policy,
        )
        .await;
        assert!(r5.starts_with("HTTP/1.1 200 OK"));
        assert!(r5.contains(r#"{"ok":true}"#));
        assert!(!r5.to_ascii_lowercase().contains("access-control-allow-origin"));
    }

    #[tokio::test]
    async fn http_server_rejects_conflicting_cl_transfer_encoding_truncated_body_and_huge_headers() {
        let policy = AuthPolicy::Required("test-tok-xyz".to_string());

        // 1. Conflicting Content-Length headers -> 400
        let r1 = roundtrip(
            "POST /api/flip HTTP/1.1\r\nHost: 127.0.0.1\r\nX-AwaCast-Token: test-tok-xyz\r\nContent-Length: 2\r\nContent-Length: 4\r\n\r\n{}",
            policy.clone(),
        )
        .await;
        assert!(r1.starts_with("HTTP/1.1 400 Bad Request"));

        // 2. Unsupported Transfer-Encoding -> 400
        let r2 = roundtrip(
            "POST /api/flip HTTP/1.1\r\nHost: 127.0.0.1\r\nX-AwaCast-Token: test-tok-xyz\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n",
            policy.clone(),
        )
        .await;
        assert!(r2.starts_with("HTTP/1.1 400 Bad Request"));

        // 3. Premature EOF with truncated body -> 400
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = watch::channel(Arc::new(Vec::<u8>::new()));
        let tx = Arc::new(tx);
        let pol = Arc::new(policy.clone());
        let srv = tokio::spawn(async move {
            let (sock, _) = listener.accept().await.unwrap();
            let _ = handle_connection(sock, tx, rx, pol).await;
        });
        let mut client = TcpStream::connect(addr).await.unwrap();
        client
            .write_all(
                b"POST /api/flip HTTP/1.1\r\nHost: 127.0.0.1\r\nX-AwaCast-Token: test-tok-xyz\r\nContent-Length: 50\r\n\r\n{\"a\":",
            )
            .await
            .unwrap();
        client.shutdown().await.unwrap();
        let mut resp = Vec::new();
        client.read_to_end(&mut resp).await.unwrap();
        let _ = srv.await;
        let r3 = String::from_utf8_lossy(&resp);
        assert!(r3.starts_with("HTTP/1.1 400 Bad Request"), "got: {r3}");

        // 4. Oversized headers (> 16 KB) -> 431
        let giant = format!(
            "GET /api/health HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Pad: {}\r\n\r\n",
            "A".repeat(MAX_HEADER_BYTES + 128)
        );
        let r4 = roundtrip(&giant, policy).await;
        assert!(r4.starts_with("HTTP/1.1 431 Request Header Fields Too Large"), "got: {r4}");

        // 5. CLI --port parsing edge cases
        assert_eq!(parse_port_arg(&[]), 0);
        assert_eq!(parse_port_arg(&["awacast".into(), "--port".into()]), 0);
        assert_eq!(
            parse_port_arg(&["awacast".into(), "--port".into(), "99999".into()]),
            0
        );
        assert_eq!(
            parse_port_arg(&["awacast".into(), "--port".into(), "18080".into()]),
            18080
        );
    }

    mod prop_tests {
        use super::*;
        use proptest::prelude::*;

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(128))]

            #[test]
            fn prop_parse_http_request_head_and_cli_args_never_panic(
                raw_headers in prop::collection::vec(any::<u8>(), 0..2048),
                cli_args in prop::collection::vec("\\PC{0,32}", 0..16),
            ) {
                if let Ok(head) = parse_http_request_head(&raw_headers) {
                    prop_assert!(head.content_len <= MAX_BODY_BYTES);
                    prop_assert!(!head.method.is_empty());
                }
                let _ = parse_port_arg(&cli_args);
            }
        }
    }
}
