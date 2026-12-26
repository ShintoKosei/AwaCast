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
