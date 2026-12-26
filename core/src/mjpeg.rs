// mjpeg.rs — reads the phone's MJPEG stream (`multipart/x-mixed-replace`)
// and turns it into whole JPEG frames.
//
// This file deliberately knows nothing about Tauri, ffmpeg or the virtual
// camera: sender.rs owns the stop flag and decides what to do with each frame.
// That keeps it testable against a fake phone server.
//
// Why async instead of reqwest::blocking: the blocking client can't put a
// timeout on a single read (only on the whole request, which would cut a
// long-lived stream), so a phone that went silent left the sender thread
// stuck inside `read()` forever. That also wedged `stop_sender` (its join
// never finished) and every later `start_sender`. Here every wait is bounded
// by POLL_INTERVAL, so Stop is honoured promptly and a dead feed is detected.

use std::io;
use std::time::{Duration, Instant};

/// How often the loop wakes while the phone is silent to check for Stop.
/// This is the worst-case Stop latency; while frames flow, Stop is instant.
const POLL_INTERVAL: Duration = Duration::from_millis(500);
/// Give up if the phone sends nothing at all for this long mid-stream.
pub const STALL_LIMIT: Duration = Duration::from_secs(5);
/// The phone only answers `/video` once its camera is bound, which can take a
/// few seconds, so waiting for the response headers gets a longer budget.
pub const HEADERS_LIMIT: Duration = Duration::from_secs(15);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
/// Upper bound on a single multipart part header (before `\r\n\r\n`).
const MAX_PART_HEADER_BYTES: usize = 16 * 1024;
/// Upper bound on the reassembly buffer and on any single JPEG part payload.
///
/// A healthy part is a few hundred KB at most, and `take_next_jpeg` drains it
/// as soon as one is complete. If the phone ever sends something that never
/// yields a part — a stray byte stream, or a boundary this parser does not
/// recognise — the buffer would otherwise grow for as long as the socket keeps
/// delivering, which looks exactly like a leak. Fail the session instead; the
/// reconnect path handles it.
const MAX_BUFFER: usize = 8 * 1024 * 1024;

#[derive(Debug, PartialEq)]
pub enum MjpegEnd {
    /// `running()` turned false.
    Stopped,
    /// The phone closed the stream cleanly.
    Ended,
    /// Connect failure, read error, bad data, or a stalled feed.
    Failed(String),
}

/// Connects to `url` and calls `on_jpeg` for every complete frame until the
/// stream ends, fails, stalls, or `running()` returns false. The connection is
/// closed when this returns, so the phone sees the viewer leave right away.
pub async fn run_session(
    url: &str,
    basic_auth: Option<(&str, &str)>,
    running: impl Fn() -> bool,
    on_jpeg: impl FnMut(Vec<u8>),
) -> MjpegEnd {
    run_session_with_timeouts(
        url,
        basic_auth,
        CONNECT_TIMEOUT,
        HEADERS_LIMIT,
        STALL_LIMIT,
        POLL_INTERVAL,
        running,
        on_jpeg,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_session_with_timeouts(
    url: &str,
    basic_auth: Option<(&str, &str)>,
    connect_timeout: Duration,
    headers_limit: Duration,
    stall_limit: Duration,
    poll_interval: Duration,
    running: impl Fn() -> bool,
    mut on_jpeg: impl FnMut(Vec<u8>),
) -> MjpegEnd {
    if !running() {
        return MjpegEnd::Stopped;
    }

    let client = match reqwest::Client::builder()
        .connect_timeout(connect_timeout)
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .build()
    {
        Ok(client) => client,
        Err(error) => return MjpegEnd::Failed(format!("could not create MJPEG client: {error}")),
    };

    // Wait for the response headers, but keep checking for Stop while waiting.
    let mut req = client.get(url);
    if let Some((user, pass)) = basic_auth
        && !user.is_empty()
    {
        req = req.basic_auth(user, Some(pass));
    }
    let mut request = Box::pin(req.send());
    let started = Instant::now();
    let mut response = loop {
        if !running() {
            return MjpegEnd::Stopped;
        }
        match tokio::time::timeout(poll_interval, &mut request).await {
            Ok(Ok(response)) => match response.error_for_status() {
                Ok(response) => {
                    // Reject unexpected content types (e.g. HTML/M3U8) instead of buffering arbitrary streams.
                    if let Some(ct) = response
                        .headers()
                        .get(reqwest::header::CONTENT_TYPE)
                        .and_then(|v| v.to_str().ok())
                    {
                        let lower = ct.to_ascii_lowercase();
                        if !lower.starts_with("multipart/") && !lower.starts_with("image/jpeg") {
                            return MjpegEnd::Failed(format!(
                                "unexpected MJPEG Content-Type: {ct}"
                            ));
                        }
                    }
                    break response;
                }
                Err(error) => return MjpegEnd::Failed(format!("MJPEG connect failed: {error}")),
            },
            Ok(Err(error)) => return MjpegEnd::Failed(format!("MJPEG connect failed: {error}")),
            Err(_) => {
                if !running() {
                    return MjpegEnd::Stopped;
                }
                if started.elapsed() >= headers_limit {
                    return MjpegEnd::Failed(
                        "phone did not start sending video in time".to_string(),
                    );
                }
            }
        }
    };

    let mut buffer: Vec<u8> = Vec::new();
    let mut bytes_since_last_frame: usize = 0;
    let mut last_data = Instant::now();
    loop {
        if !running() {
            return MjpegEnd::Stopped;
        }

        // Hand over every frame that is already fully buffered first.
        match take_next_jpeg(&mut buffer) {
            Ok(Some(jpeg)) => {
                bytes_since_last_frame = 0;
                if buffer.is_empty() && buffer.capacity() > 1024 * 1024 {
                    buffer.shrink_to(64 * 1024);
                }
                on_jpeg(jpeg);
                continue;
            }
            Ok(None) => {}
            Err(error) => return MjpegEnd::Failed(format!("MJPEG read failed: {error}")),
        }

        match tokio::time::timeout(poll_interval, response.chunk()).await {
            Ok(Ok(Some(bytes))) => {
                if bytes.is_empty() {
                    if last_data.elapsed() >= stall_limit {
                        return MjpegEnd::Failed(format!(
                            "MJPEG stalled: no data for {}s",
                            stall_limit.as_secs()
                        ));
                    }
                    continue;
                }
                last_data = Instant::now();
                let next_buf_len = buffer.len().saturating_add(bytes.len());
                bytes_since_last_frame = bytes_since_last_frame.saturating_add(bytes.len());
                if next_buf_len > MAX_BUFFER || bytes_since_last_frame > MAX_BUFFER {
                    return MjpegEnd::Failed(format!(
                        "MJPEG part never completed: {} MB buffered without a frame boundary",
                        MAX_BUFFER / (1024 * 1024)
                    ));
                }
                buffer.extend_from_slice(&bytes);
            }
            Ok(Ok(None)) => return MjpegEnd::Ended,
            Ok(Err(error)) => return MjpegEnd::Failed(format!("MJPEG read failed: {error}")),
            Err(_) => {
                if !running() {
                    return MjpegEnd::Stopped;
                }
                if last_data.elapsed() >= stall_limit {
                    return MjpegEnd::Failed(format!(
                        "MJPEG stalled: no data for {}s",
                        stall_limit.as_secs()
                    ));
                }
            }
        }
    }
}

fn find_marker(buffer: &[u8], marker: &[u8]) -> Option<usize> {
    if marker.is_empty() || buffer.len() < marker.len() {
        return None;
    }
    buffer.windows(marker.len()).position(|w| w == marker)
}

/// Removes and returns the next complete JPEG part from `buffer`, or `None`
/// if it hasn't fully arrived yet.
pub(crate) fn take_next_jpeg(buffer: &mut Vec<u8>) -> io::Result<Option<Vec<u8>>> {
    const HEADER_MARKER: [u8; 4] = [13, 10, 13, 10];

    // Skip trailing CR/LF separators left between multipart frames so extra blank
    // lines do not produce a spurious empty header.
    let leading_crlf = buffer
        .iter()
        .take_while(|&&b| b == b'\r' || b == b'\n')
        .count();
    if leading_crlf > 0 {
        buffer.drain(..leading_crlf);
    }
    if buffer.is_empty() {
        return Ok(None);
    }

    let Some(header_end) = find_marker(buffer, &HEADER_MARKER) else {
        if buffer.len() > MAX_PART_HEADER_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "MJPEG part header exceeds maximum size",
            ));
        }
        return Ok(None);
    };
    if header_end > MAX_PART_HEADER_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "MJPEG part header exceeds maximum size",
        ));
    }

    let header_text = String::from_utf8_lossy(&buffer[0..header_end]);
    let mut parsed_len: Option<usize> = None;
    for line in header_text.lines() {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        if !name.trim().eq_ignore_ascii_case("content-length") {
            continue;
        }
        let len = value.trim().parse::<usize>().map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "MJPEG part has invalid Content-Length",
            )
        })?;
        if let Some(prev) = parsed_len {
            if prev != len {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "MJPEG part has conflicting Content-Length headers",
                ));
            }
        } else {
            parsed_len = Some(len);
        }
    }

    let content_length = parsed_len.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "MJPEG part has no valid Content-Length",
        )
    })?;
    if content_length == 0 || content_length > MAX_BUFFER {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "MJPEG Content-Length out of bounds",
        ));
    }

    let payload_start = header_end
        .checked_add(HEADER_MARKER.len())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "MJPEG header offset overflow"))?;
    let frame_len = payload_start
        .checked_add(content_length)
        .filter(|&total| total <= MAX_BUFFER)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "MJPEG frame length overflow or exceeds buffer limit",
            )
        })?;

    if buffer.len() < frame_len {
        return Ok(None);
    }

    let jpeg = buffer[payload_start..frame_len].to_vec();
    buffer.drain(..frame_len);
    Ok(Some(jpeg))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn take_next_jpeg_handles_valid_multiframe_extra_crlf_and_partial_chunks() {
        let f1 = b"\xFF\xD8\xFF\xE0frame1\xFF\xD9";
        let f2 = b"\xFF\xD8\xFF\xE0frame2-longer\xFF\xD9";
        let mut wire = Vec::new();
        wire.extend_from_slice(
            format!(
                "\r\n\r\n--frame\r\nContent-Type: image/jpeg\r\ncontent-length: {}\r\n\r\n",
                f1.len()
            )
            .as_bytes(),
        );
        wire.extend_from_slice(f1);
        wire.extend_from_slice(
            format!(
                "\r\n\r\n--frame\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n",
                f2.len()
            )
            .as_bytes(),
        );
        wire.extend_from_slice(f2);

        let mut buf = Vec::new();
        let mut frames = Vec::new();
        // Feed 1 byte at a time to stress partial header & payload reassembly.
        for &byte in &wire {
            buf.push(byte);
            while let Some(frame) = take_next_jpeg(&mut buf).expect("valid multipart stream") {
                frames.push(frame);
            }
        }
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0], f1);
        assert_eq!(frames[1], f2);
        assert!(buf.is_empty());
    }

    #[test]
    fn take_next_jpeg_rejects_overflow_zero_conflicting_and_oversized_headers() {
        // usize::MAX Content-Length must error cleanly rather than overflowing header_end + 4 + len.
        let mut overflow =
            format!("--frame\r\nContent-Length: {}\r\n\r\nABCD", usize::MAX).into_bytes();
        assert!(take_next_jpeg(&mut overflow).is_err());

        // Zero-byte frame rejected.
        let mut zero = b"--frame\r\nContent-Length: 0\r\n\r\n".to_vec();
        assert!(take_next_jpeg(&mut zero).is_err());

        // Exceeds MAX_BUFFER rejected immediately before buffering 8 MB.
        let mut huge =
            format!("--frame\r\nContent-Length: {}\r\n\r\nABCD", MAX_BUFFER + 1).into_bytes();
        assert!(take_next_jpeg(&mut huge).is_err());

        // Conflicting duplicate Content-Length rejected.
        let mut conflict =
            b"--frame\r\nContent-Length: 4\r\nContent-Length: 8\r\n\r\n12345678".to_vec();
        assert!(take_next_jpeg(&mut conflict).is_err());

        // Identical duplicate Content-Length accepted.
        let mut dup_ok = b"--frame\r\nContent-Length: 4\r\nContent-Length: 4\r\n\r\nABCD".to_vec();
        assert_eq!(take_next_jpeg(&mut dup_ok).unwrap(), Some(b"ABCD".to_vec()));

        // Missing Content-Length rejected.
        let mut missing = b"--frame\r\nContent-Type: image/jpeg\r\n\r\nABCD".to_vec();
        assert!(take_next_jpeg(&mut missing).is_err());

        // Unterminated header exceeding MAX_PART_HEADER_BYTES fails fast.
        let mut giant_hdr = vec![b'A'; MAX_PART_HEADER_BYTES + 16];
        assert!(take_next_jpeg(&mut giant_hdr).is_err());
    }

    #[tokio::test]
    async fn run_session_streams_frames_handles_truncation_bad_ct_stall_and_stop() {
        // 1. Valid multi-frame stream + truncated trailing frame -> returns received frames then Ended.
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut req = [0u8; 512];
            let _ = sock.read(&mut req).await;
            let resp = b"HTTP/1.1 200 OK\r\nContent-Type: multipart/x-mixed-replace; boundary=frame\r\nConnection: close\r\n\r\n\
                --frame\r\nContent-Type: image/jpeg\r\nContent-Length: 4\r\n\r\n\xFF\xD8\xFF\xD9\r\n\
                --frame\r\nContent-Type: image/jpeg\r\nContent-Length: 100\r\n\r\nPARTIAL";
            let _ = sock.write_all(resp).await;
            let _ = sock.shutdown().await;
        });
        let mut got = Vec::new();
        let end = run_session_with_timeouts(
            &format!("http://{addr}/video"),
            None,
            Duration::from_secs(2),
            Duration::from_secs(2),
            Duration::from_secs(2),
            Duration::from_millis(50),
            || true,
            |jpeg| got.push(jpeg),
        )
        .await;
        let _ = srv.await;
        assert_eq!(end, MjpegEnd::Ended);
        assert_eq!(got, vec![b"\xFF\xD8\xFF\xD9".to_vec()]);

        // 2. Unexpected Content-Type fails immediately.
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut req = [0u8; 512];
            let _ = sock.read(&mut req).await;
            let _ = sock
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 2\r\n\r\nhi")
                .await;
        });
        let end = run_session_with_timeouts(
            &format!("http://{addr}/video"),
            None,
            Duration::from_secs(2),
            Duration::from_secs(2),
            Duration::from_secs(2),
            Duration::from_millis(50),
            || true,
            |_| {},
        )
        .await;
        let _ = srv.await;
        assert!(matches!(end, MjpegEnd::Failed(msg) if msg.contains("unexpected MJPEG Content-Type")));

        // 3. Stalled stream (headers sent, body silent) fails within stall_limit.
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut req = [0u8; 512];
            let _ = sock.read(&mut req).await;
            let _ = sock
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: multipart/x-mixed-replace; boundary=frame\r\n\r\n")
                .await;
            tokio::time::sleep(Duration::from_secs(2)).await;
        });
        let end = run_session_with_timeouts(
            &format!("http://{addr}/video"),
            None,
            Duration::from_secs(2),
            Duration::from_secs(2),
            Duration::from_millis(120),
            Duration::from_millis(30),
            || true,
            |_| {},
        )
        .await;
        srv.abort();
        assert!(matches!(end, MjpegEnd::Failed(msg) if msg.contains("stalled")));

        // 4. Stop signal cancels while awaiting headers.
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            let (_sock, _) = listener.accept().await.unwrap();
            tokio::time::sleep(Duration::from_secs(2)).await;
        });
        let running = Arc::new(AtomicBool::new(true));
        let running_flip = Arc::clone(&running);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(60)).await;
            running_flip.store(false, Ordering::Release);
        });
        let end = run_session_with_timeouts(
            &format!("http://{addr}/video"),
            None,
            Duration::from_secs(2),
            Duration::from_secs(5),
            Duration::from_secs(5),
            Duration::from_millis(25),
            || running.load(Ordering::Acquire),
            |_| {},
        )
        .await;
        srv.abort();
        assert_eq!(end, MjpegEnd::Stopped);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(96))]

        #[test]
        fn prop_take_next_jpeg_never_panics_on_arbitrary_bytes(
            data in prop::collection::vec(any::<u8>(), 0..4096),
            chunk_sizes in prop::collection::vec(1usize..128, 1..64),
        ) {
            let mut buf = Vec::new();
            let mut offset = 0usize;
            let mut size_idx = 0usize;
            while offset < data.len() {
                let step = chunk_sizes[size_idx % chunk_sizes.len()];
                size_idx += 1;
                let end = offset.saturating_add(step).min(data.len());
                buf.extend_from_slice(&data[offset..end]);
                offset = end;

                // Drain any extracted frames or stop cleanly on InvalidData.
                let mut iterations = 0usize;
                loop {
                    iterations += 1;
                    prop_assert!(iterations <= 512, "parser loop must always make progress");
                    match take_next_jpeg(&mut buf) {
                        Ok(Some(_)) => continue,
                        Ok(None) => break,
                        Err(_) => {
                            buf.clear();
                            break;
                        }
                    }
                }
            }
        }

        #[test]
        fn prop_take_next_jpeg_roundtrips_arbitrary_payloads(
            payloads in prop::collection::vec(prop::collection::vec(any::<u8>(), 1..512), 1..6),
            chunk_step in 1usize..64,
        ) {
            let mut wire = Vec::new();
            for payload in &payloads {
                wire.extend_from_slice(
                    format!(
                        "\r\n--frame\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n",
                        payload.len()
                    )
                    .as_bytes(),
                );
                wire.extend_from_slice(payload);
            }
            let mut buf = Vec::new();
            let mut decoded = Vec::new();
            for chunk in wire.chunks(chunk_step) {
                buf.extend_from_slice(chunk);
                while let Some(frame) = take_next_jpeg(&mut buf).expect("valid generated stream") {
                    decoded.push(frame);
                }
            }
            prop_assert_eq!(decoded, payloads);
        }
    }
}
