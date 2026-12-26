use std::sync::atomic::{AtomicU8, Ordering};

const BIT_H: u8 = 1 << 0;
const BIT_V: u8 = 1 << 1;

/// Packed `(horizontal | vertical << 1)` bitmask so toggling both flags is
/// observed atomically without torn `(h, !v)` frames.
static FLIP_MASK: AtomicU8 = AtomicU8::new(0);

pub fn current() -> (bool, bool) {
    let mask = FLIP_MASK.load(Ordering::Acquire);
    ((mask & BIT_H) != 0, (mask & BIT_V) != 0)
}

pub fn set_flip(horizontal: bool, vertical: bool) {
    let mask = (if horizontal { BIT_H } else { 0 }) | (if vertical { BIT_V } else { 0 });
    FLIP_MASK.store(mask, Ordering::Release);
}

/// Flips a packed 3-bytes-per-pixel frame (BGR or RGB) in place using the
/// current global flip flags.
pub fn flip_in_place(buf: &mut [u8], width: usize, height: usize) {
    let (h, v) = current();
    flip_in_place_with(buf, width, height, h, v);
}

/// Flips a packed 3-bytes-per-pixel frame (BGR or RGB) in place with explicit
/// `horizontal`/`vertical` flags and zero allocations.
///
/// When both `horizontal` and `vertical` are set, performs a single-pass
/// 180-degree pixel reversal (halving memory bandwidth compared to separate
/// horizontal and vertical passes).
pub fn flip_in_place_with(
    buf: &mut [u8],
    width: usize,
    height: usize,
    horizontal: bool,
    vertical: bool,
) {
    if !horizontal && !vertical {
        return;
    }
    let Some(stride) = width.checked_mul(3) else {
        return;
    };
    let Some(expected) = stride.checked_mul(height) else {
        return;
    };
    if expected == 0 || buf.len() != expected {
        return;
    }

    if horizontal && vertical {
        buf.as_chunks_mut::<3>().0.reverse();
        return;
    }

    if horizontal {
        for row in buf.chunks_exact_mut(stride) {
            row.as_chunks_mut::<3>().0.reverse();
        }
        return;
    }

    // vertical only
    let half_rows = height / 2;
    if half_rows > 0 {
        let top_bytes = half_rows * stride;
        let bottom_start = (height - half_rows) * stride;
        let (top, bottom) = buf.split_at_mut(bottom_start);
        for (t_row, b_row) in top[..top_bytes]
            .chunks_exact_mut(stride)
            .zip(bottom.chunks_exact_mut(stride).rev())
        {
            t_row.swap_with_slice(b_row);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn make_pattern(w: usize, h: usize) -> Vec<u8> {
        let mut out = vec![0u8; w * h * 3];
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) * 3;
                out[i] = (x & 0xFF) as u8;
                out[i + 1] = (y & 0xFF) as u8;
                out[i + 2] = ((x + y) & 0xFF) as u8;
            }
        }
        out
    }

    fn legacy_flip(buf: &mut [u8], width: usize, height: usize, h: bool, v: bool) {
        let stride = width * 3;
        if h {
            for row in buf.chunks_exact_mut(stride) {
                for x in 0..width / 2 {
                    let (a, b) = (x * 3, (width - 1 - x) * 3);
                    for c in 0..3 {
                        row.swap(a + c, b + c);
                    }
                }
            }
        }
        if v {
            for y in 0..height / 2 {
                let (top, bottom) = buf.split_at_mut((height - 1 - y) * stride);
                top[y * stride..(y + 1) * stride].swap_with_slice(&mut bottom[..stride]);
            }
        }
    }

    #[test]
    fn packed_atomic_flip_flags_roundtrip() {
        for &(h, v) in &[(false, false), (true, false), (false, true), (true, true)] {
            set_flip(h, v);
            assert_eq!(current(), (h, v));
        }
        set_flip(false, false);
    }

    #[test]
    fn flip_matches_legacy_for_even_and_odd_dimensions() {
        for &(w, h) in &[(1, 1), (3, 2), (4, 3), (5, 5), (16, 9)] {
            for &(fh, fv) in &[(false, false), (true, false), (false, true), (true, true)] {
                let mut got = make_pattern(w, h);
                let mut expected = got.clone();
                flip_in_place_with(&mut got, w, h, fh, fv);
                legacy_flip(&mut expected, w, h, fh, fv);
                assert_eq!(got, expected, "mismatch for {w}x{h} h={fh} v={fv}");
            }
        }
    }

    #[test]
    fn flip_rejects_overflow_and_mismatched_len() {
        let mut buf = vec![1u8; 12];
        flip_in_place_with(&mut buf, usize::MAX, 2, true, true);
        assert_eq!(buf, vec![1u8; 12]);
        flip_in_place_with(&mut buf, 2, 3, true, false);
        assert_eq!(buf, vec![1u8; 12]);
    }

    #[test]
    fn bench_flip_1080p_hv_before_vs_after() {
        let (w, h) = (1920, 1080);
        let iters = 8;
        let mut buf_legacy = make_pattern(w, h);
        let mut buf_opt = buf_legacy.clone();

        let t0 = Instant::now();
        for _ in 0..iters {
            legacy_flip(&mut buf_legacy, w, h, true, true);
        }
        let legacy_ms = t0.elapsed().as_secs_f64() * 1000.0 / iters as f64;

        let t1 = Instant::now();
        for _ in 0..iters {
            flip_in_place_with(&mut buf_opt, w, h, true, true);
        }
        let opt_ms = t1.elapsed().as_secs_f64() * 1000.0 / iters as f64;

        assert_eq!(buf_legacy, buf_opt);
        println!(
            "[bench flip 1080p H+V] legacy_two_pass={legacy_ms:.3}ms/frame single_pass={opt_ms:.3}ms/frame speedup={:.2}x",
            legacy_ms / opt_ms.max(1e-6)
        );
    }
}
