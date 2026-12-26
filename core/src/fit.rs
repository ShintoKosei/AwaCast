// fit.rs — put an incoming phone frame into the virtual camera's buffer.
//
// The phone always streams in the sensor's own orientation (landscape), and the
// resolution the user picked for the virtual camera does not have to match what
// the phone is sending: a 9:16 portrait camera (1080x1920) needs the landscape
// frame rotated, and a camera smaller than the stream (e.g. 1280x720 while the
// phone sends 1920x1080) needs it scaled down. Doing both here means
// `vc_windows`/`vc_linux` never have to reject a frame whose size differs from
// the camera, which is what used to leave the virtual camera stuck on its idle
// card whenever the two disagreed.

use std::cell::RefCell;

/// Reusable coordinate lookup-table scratch for zero-allocation `transform_bgr`
/// calls across frames. When `(sw, sh, dw, dh, rot)` matches the previous call,
/// the precomputed byte-offset LUTs are reused with zero allocations and zero
/// floating-point recomputation.
#[derive(Default)]
pub struct TransformScratch {
    cached_key: Option<(usize, usize, usize, usize, u32)>,
    scaled_w: usize,
    scaled_h: usize,
    ox: usize,
    oy: usize,
    cols_bytes: Vec<usize>,
    rows_bytes: Vec<usize>,
}

impl TransformScratch {
    pub fn new() -> Self {
        Self::default()
    }

    fn prepare(&mut self, sw: usize, sh: usize, dw: usize, dh: usize, rot: u32) {
        let key = (sw, sh, dw, dh, rot);
        if self.cached_key == Some(key) {
            return;
        }

        let (rw, rh) = if rot == 90 || rot == 270 {
            (sh, sw)
        } else {
            (sw, sh)
        };

        let scale = (dw as f32 / rw as f32).min(dh as f32 / rh as f32);
        let scaled_w = ((rw as f32 * scale) as usize).clamp(1, dw);
        let scaled_h = ((rh as f32 * scale) as usize).clamp(1, dh);
        let ox = (dw - scaled_w) / 2;
        let oy = (dh - scaled_h) / 2;

        self.cols_bytes.clear();
        self.cols_bytes.reserve(scaled_w);
        self.rows_bytes.clear();
        self.rows_bytes.reserve(scaled_h);

        let src_row_stride = sw * 3;
        match rot {
            90 => {
                // Rotated (rx, ry) came from source (ry, sh-1-rx).
                for x in 0..scaled_w {
                    let rx = ((x as f32 / scale) as usize).min(rw - 1);
                    self.cols_bytes.push((sh - 1 - rx) * src_row_stride);
                }
                for y in 0..scaled_h {
                    let ry = ((y as f32 / scale) as usize).min(rh - 1);
                    self.rows_bytes.push(ry * 3);
                }
            }
            180 => {
                // Rotated (rx, ry) came from source (sw-1-rx, sh-1-ry).
                for x in 0..scaled_w {
                    let rx = ((x as f32 / scale) as usize).min(rw - 1);
                    self.cols_bytes.push((sw - 1 - rx) * 3);
                }
                for y in 0..scaled_h {
                    let ry = ((y as f32 / scale) as usize).min(rh - 1);
                    self.rows_bytes.push((sh - 1 - ry) * src_row_stride);
                }
            }
            270 => {
                // Rotated (rx, ry) came from source (sw-1-ry, rx).
                for x in 0..scaled_w {
                    let rx = ((x as f32 / scale) as usize).min(rw - 1);
                    self.cols_bytes.push(rx * src_row_stride);
                }
                for y in 0..scaled_h {
                    let ry = ((y as f32 / scale) as usize).min(rh - 1);
                    self.rows_bytes.push((sw - 1 - ry) * 3);
                }
            }
            _ => {
                for x in 0..scaled_w {
                    let rx = ((x as f32 / scale) as usize).min(rw - 1);
                    self.cols_bytes.push(rx * 3);
                }
                for y in 0..scaled_h {
                    let ry = ((y as f32 / scale) as usize).min(rh - 1);
                    self.rows_bytes.push(ry * src_row_stride);
                }
            }
        }

        self.scaled_w = scaled_w;
        self.scaled_h = scaled_h;
        self.ox = ox;
        self.oy = oy;
        self.cached_key = Some(key);
    }
}

thread_local! {
    static TLS_SCRATCH: RefCell<TransformScratch> = RefCell::new(TransformScratch::new());
}

/// Copies `src` into `dst`, rotating it clockwise by `rotation` degrees
/// (multiples of 90) and scaling it to fit `dst` while preserving the aspect
/// ratio. Bars left over by a differing aspect ratio are filled with black.
///
/// Reuses a thread-local coordinate LUT so steady-state calls perform zero heap
/// allocations. Returns false when the buffers are too small for the declared
/// dimensions.
pub fn transform_bgr(
    src: &[u8],
    sw: usize,
    sh: usize,
    dst: &mut [u8],
    dw: usize,
    dh: usize,
    rotation: u32,
) -> bool {
    TLS_SCRATCH.with(|cell| {
        if let Ok(mut scratch) = cell.try_borrow_mut() {
            transform_bgr_with_scratch(src, sw, sh, dst, dw, dh, rotation, &mut scratch)
        } else {
            let mut fallback = TransformScratch::new();
            transform_bgr_with_scratch(src, sw, sh, dst, dw, dh, rotation, &mut fallback)
        }
    })
}

/// Explicit-scratch variant of [`transform_bgr`] that guarantees zero heap
/// allocations across frames of the same or smaller dimensions.
#[allow(clippy::too_many_arguments)]
pub fn transform_bgr_with_scratch(
    src: &[u8],
    sw: usize,
    sh: usize,
    dst: &mut [u8],
    dw: usize,
    dh: usize,
    rotation: u32,
    scratch: &mut TransformScratch,
) -> bool {
    if sw == 0 || sh == 0 || dw == 0 || dh == 0 {
        return false;
    }
    let Some(src_bytes) = sw.checked_mul(sh).and_then(|n| n.checked_mul(3)) else {
        return false;
    };
    let Some(dst_bytes) = dw.checked_mul(dh).and_then(|n| n.checked_mul(3)) else {
        return false;
    };
    if src.len() < src_bytes || dst.len() < dst_bytes {
        return false;
    }

    let rot = rotation % 360;
    if rot == 0 && sw == dw && sh == dh {
        dst[..src_bytes].copy_from_slice(&src[..src_bytes]);
        return true;
    }

    scratch.prepare(sw, sh, dw, dh, rot);

    let scaled_w = scratch.scaled_w;
    let scaled_h = scratch.scaled_h;
    let ox = scratch.ox;
    let oy = scratch.oy;
    let dst_stride = dw * 3;
    let bottom_y = oy + scaled_h;

    // Clear ONLY the letterbox/pillarbox bars instead of wiping the whole dst
    // frame (avoids writing the active image region twice).
    if oy > 0 {
        dst[..oy * dst_stride].fill(0);
    }
    if bottom_y < dh {
        dst[bottom_y * dst_stride..dst_bytes].fill(0);
    }
    if scaled_w < dw {
        let left_bytes = ox * 3;
        let right_start = (ox + scaled_w) * 3;
        for row in dst[oy * dst_stride..bottom_y * dst_stride].chunks_exact_mut(dst_stride) {
            if left_bytes > 0 {
                row[..left_bytes].fill(0);
            }
            if right_start < dst_stride {
                row[right_start..].fill(0);
            }
        }
    }

    let active_row_bytes = scaled_w * 3;
    let ox_bytes = ox * 3;

    // Fast 1:1 unrotated row-copy path (e.g., centering without scaling).
    if rot == 0 && scaled_w == sw && scaled_h == sh {
        let src_stride = sw * 3;
        for (dst_full_row, src_row) in dst[oy * dst_stride..bottom_y * dst_stride]
            .chunks_exact_mut(dst_stride)
            .zip(src[..src_bytes].chunks_exact(src_stride))
        {
            dst_full_row[ox_bytes..ox_bytes + active_row_bytes].copy_from_slice(src_row);
        }
        return true;
    }

    // Unified branchless row/col LUT copy across all 4 rotations.
    for (y, &row_off) in scratch.rows_bytes.iter().enumerate() {
        let mut d = (oy + y) * dst_stride + ox_bytes;
        for &col_off in &scratch.cols_bytes {
            let s = row_off + col_off;
            dst[d] = src[s];
            dst[d + 1] = src[s + 1];
            dst[d + 2] = src[s + 2];
            d += 3;
        }
    }

    true
}

#[cfg(test)]
mod tests {
    use super::{transform_bgr, transform_bgr_with_scratch, TransformScratch};
    use std::time::Instant;

    fn pixel(buf: &[u8], w: usize, x: usize, y: usize) -> [u8; 3] {
        let i = (y * w + x) * 3;
        [buf[i], buf[i + 1], buf[i + 2]]
    }

    /// Reference implementation mirroring the pre-optimization per-call Vec +
    /// full-buffer fill behavior for equivalence and benchmark comparison.
    fn legacy_transform_bgr(
        src: &[u8],
        sw: usize,
        sh: usize,
        dst: &mut [u8],
        dw: usize,
        dh: usize,
        rotation: u32,
    ) -> bool {
        if sw == 0 || sh == 0 || dw == 0 || dh == 0 {
            return false;
        }
        if src.len() < sw * sh * 3 || dst.len() < dw * dh * 3 {
            return false;
        }
        let rot = rotation % 360;
        if rot == 0 && sw == dw && sh == dh {
            dst[..sw * sh * 3].copy_from_slice(&src[..sw * sh * 3]);
            return true;
        }
        let (rw, rh) = if rot == 90 || rot == 270 {
            (sh, sw)
        } else {
            (sw, sh)
        };
        let scale = (dw as f32 / rw as f32).min(dh as f32 / rh as f32);
        let scaled_w = ((rw as f32 * scale) as usize).clamp(1, dw);
        let scaled_h = ((rh as f32 * scale) as usize).clamp(1, dh);
        let ox = (dw - scaled_w) / 2;
        let oy = (dh - scaled_h) / 2;
        if scaled_w != dw || scaled_h != dh {
            dst[..dw * dh * 3].fill(0);
        }
        let mut cols = vec![0usize; scaled_w];
        for (x, slot) in cols.iter_mut().enumerate() {
            *slot = ((x as f32 / scale) as usize).min(rw - 1);
        }
        let mut rows = vec![0usize; scaled_h];
        for (y, slot) in rows.iter_mut().enumerate() {
            *slot = ((y as f32 / scale) as usize).min(rh - 1);
        }
        for (y, &ry) in rows.iter().enumerate() {
            let mut d = (oy + y) * dw * 3 + ox * 3;
            match rot {
                90 => {
                    for &rx in cols.iter() {
                        let s = ((sh - 1 - rx) * sw + ry) * 3;
                        dst[d..d + 3].copy_from_slice(&src[s..s + 3]);
                        d += 3;
                    }
                }
                180 => {
                    let base = (sh - 1 - ry) * sw;
                    for &rx in cols.iter() {
                        let s = (base + (sw - 1 - rx)) * 3;
                        dst[d..d + 3].copy_from_slice(&src[s..s + 3]);
                        d += 3;
                    }
                }
                270 => {
                    let col = sw - 1 - ry;
                    for &rx in cols.iter() {
                        let s = (rx * sw + col) * 3;
                        dst[d..d + 3].copy_from_slice(&src[s..s + 3]);
                        d += 3;
                    }
                }
                _ => {
                    let base = ry * sw;
                    for &rx in cols.iter() {
                        let s = (base + rx) * 3;
                        dst[d..d + 3].copy_from_slice(&src[s..s + 3]);
                        d += 3;
                    }
                }
            }
        }
        true
    }

    #[test]
    fn copies_when_sizes_match() {
        let src = vec![7u8; 4 * 4 * 3];
        let mut dst = vec![0u8; 4 * 4 * 3];
        assert!(transform_bgr(&src, 4, 4, &mut dst, 4, 4, 0));
        assert_eq!(dst, src);
    }

    #[test]
    fn rotates_90_clockwise() {
        // 2x1 source:  A B   ->   A
        //                          B
        let src = vec![1, 0, 0, 2, 0, 0];
        let mut dst = vec![0u8; 2 * 3];
        assert!(transform_bgr(&src, 2, 1, &mut dst, 1, 2, 90));
        assert_eq!(pixel(&dst, 1, 0, 0), [1, 0, 0]);
        assert_eq!(pixel(&dst, 1, 0, 1), [2, 0, 0]);
    }

    #[test]
    fn rotates_180() {
        // 2x2 source:  A B   ->   D C
        //              C D        B A
        let src = vec![1, 0, 0, 2, 0, 0, 3, 0, 0, 4, 0, 0];
        let mut dst = vec![0u8; 2 * 2 * 3];
        assert!(transform_bgr(&src, 2, 2, &mut dst, 2, 2, 180));
        assert_eq!(pixel(&dst, 2, 0, 0), [4, 0, 0]);
        assert_eq!(pixel(&dst, 2, 1, 0), [3, 0, 0]);
        assert_eq!(pixel(&dst, 2, 0, 1), [2, 0, 0]);
        assert_eq!(pixel(&dst, 2, 1, 1), [1, 0, 0]);
    }

    #[test]
    fn rotates_270_counter_clockwise() {
        // 2x1 source:  A B   ->   B
        //                          A
        let src = vec![1, 0, 0, 2, 0, 0];
        let mut dst = vec![0u8; 2 * 3];
        assert!(transform_bgr(&src, 2, 1, &mut dst, 1, 2, 270));
        assert_eq!(pixel(&dst, 1, 0, 0), [2, 0, 0]);
        assert_eq!(pixel(&dst, 1, 0, 1), [1, 0, 0]);
    }

    #[test]
    fn letterboxes_instead_of_stretching() {
        // 16:9 source into a 1:1 camera -> black bars top and bottom.
        let src = vec![255u8; 16 * 9 * 3];
        let mut dst = vec![9u8; 10 * 10 * 3];
        assert!(transform_bgr(&src, 16, 9, &mut dst, 10, 10, 0));
        assert_eq!(pixel(&dst, 10, 5, 0), [0, 0, 0]);
        assert_eq!(pixel(&dst, 10, 5, 5), [255, 255, 255]);
        assert_eq!(pixel(&dst, 10, 5, 9), [0, 0, 0]);
    }

    #[test]
    fn covers_every_pixel_when_aspect_matches() {
        // No letterbox, so the stale contents of `dst` must be fully replaced.
        let src = vec![1u8; 4 * 2 * 3];
        let mut dst = vec![0xAAu8; 8 * 4 * 3];
        assert!(transform_bgr(&src, 4, 2, &mut dst, 8, 4, 0));
        assert!(dst.iter().all(|&b| b == 1), "unwritten pixels remain");
    }

    #[test]
    fn portrait_rotation_keeps_every_pixel() {
        // 4x2 landscape into a 2x4 portrait camera: rotation only, no bars.
        let src: Vec<u8> = (0..4 * 2 * 3).map(|i| (i % 251) as u8).collect();
        let mut dst = vec![0xAAu8; 2 * 4 * 3];
        assert!(transform_bgr(&src, 4, 2, &mut dst, 2, 4, 90));
        assert!(dst.iter().all(|&b| b != 0xAA), "unwritten pixels remain");
    }

    #[test]
    fn matches_legacy_bit_for_bit_across_rotations_and_pillarbox() {
        let src: Vec<u8> = (0..17 * 11 * 3).map(|i| ((i * 37) % 251) as u8).collect();
        let mut scratch = TransformScratch::new();
        for &(dw, dh) in &[(10, 10), (23, 13), (11, 17), (32, 18)] {
            for &rot in &[0u32, 90, 180, 270] {
                let mut dst_ref = vec![0x5Au8; dw * dh * 3];
                let mut dst_opt = vec![0x5Au8; dw * dh * 3];
                assert!(legacy_transform_bgr(&src, 17, 11, &mut dst_ref, dw, dh, rot));
                assert!(transform_bgr_with_scratch(
                    &src,
                    17,
                    11,
                    &mut dst_opt,
                    dw,
                    dh,
                    rot,
                    &mut scratch
                ));
                assert_eq!(dst_opt, dst_ref, "mismatch for {dw}x{dh} rot={rot}");
            }
        }
    }

    #[test]
    fn rejects_overflowing_dimensions() {
        let src = vec![0u8; 16];
        let mut dst = vec![0u8; 16];
        assert!(!transform_bgr(&src, usize::MAX, 2, &mut dst, 2, 2, 0));
        assert!(!transform_bgr(&src, 2, 2, &mut dst, usize::MAX, 2, 0));
    }

    #[test]
    fn bench_fit_1080p_letterbox_and_rotate_before_vs_after() {
        let src: Vec<u8> = (0..1920 * 1080 * 3).map(|i| (i % 251) as u8).collect();
        let mut dst_legacy = vec![0u8; 1280 * 720 * 3];
        let mut dst_opt = vec![0u8; 1280 * 720 * 3];
        let mut scratch = TransformScratch::new();
        let iters = 8;

        // Warm scratch once to measure steady-state cached-LUT frame latency.
        assert!(transform_bgr_with_scratch(
            &src,
            1920,
            1080,
            &mut dst_opt,
            1280,
            720,
            90,
            &mut scratch
        ));
        let cols_cap = scratch.cols_bytes.capacity();
        let rows_cap = scratch.rows_bytes.capacity();

        let t0 = Instant::now();
        for _ in 0..iters {
            assert!(legacy_transform_bgr(
                &src,
                1920,
                1080,
                &mut dst_legacy,
                1280,
                720,
                90
            ));
        }
        let legacy_ms = t0.elapsed().as_secs_f64() * 1000.0 / iters as f64;

        let t1 = Instant::now();
        for _ in 0..iters {
            assert!(transform_bgr_with_scratch(
                &src,
                1920,
                1080,
                &mut dst_opt,
                1280,
                720,
                90,
                &mut scratch
            ));
        }
        let opt_ms = t1.elapsed().as_secs_f64() * 1000.0 / iters as f64;

        assert_eq!(dst_legacy, dst_opt);
        assert_eq!(scratch.cols_bytes.capacity(), cols_cap);
        assert_eq!(scratch.rows_bytes.capacity(), rows_cap);
        println!(
            "[bench fit 1080p->720p rot90 pillarbox] legacy={legacy_ms:.3}ms/frame (2 Vec allocs/frame + full wipe) cached_lut={opt_ms:.3}ms/frame (0 allocs/frame, bar-only wipe) speedup={:.2}x",
            legacy_ms / opt_ms.max(1e-6)
        );
    }
}
