//! Exact 13×13 cross-correlation on the padded area of one tile.
//!
//! Accumulate eight consecutive output pixels in registers, in the same
//! tap order as the scalar dot products. The halo of a short last tile is
//! allocated at full size, so the final batch may extend past the active
//! width. Only active pixels can be read by the optimizer.
use super::{D, Kernel, Vector};
const LANES: usize = 8;

#[inline(always)]
fn stripes<const PITCH: usize>(
    dst: &mut [Vector],
    src: &[Vector],
    filter: &Kernel,
    w: usize,
    h: usize,
) {
    for z in 0..h {
        for x in (0..w).step_by(LANES) {
            let mut accum = [[0.; 4]; LANES];
            for (dz, row) in filter.iter().enumerate() {
                let begin = (z + dz) * PITCH + x;
                let taps = &src[begin..begin + LANES + D - 1];
                for (dx, coef) in row.iter().enumerate() {
                    for j in 0..LANES {
                        for c in 0..4 {
                            accum[j][c] += taps[dx + j][c] * coef[c];
                        }
                    }
                }
            }
            let start = z * PITCH + x;
            dst[start..start + LANES].copy_from_slice(&accum);
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn avx2<const PITCH: usize>(
    dst: &mut [Vector],
    src: &[Vector],
    filter: &Kernel,
    w: usize,
    h: usize,
) {
    stripes::<PITCH>(dst, src, filter, w, h);
}

// src begins at the upper-left tap of output (0,0); dst begins at (0,0).
pub(super) fn correlate<const PITCH: usize>(
    dst: &mut [Vector],
    src: &[Vector],
    filter: &Kernel,
    w: usize,
    h: usize,
) {
    debug_assert!(w.next_multiple_of(LANES) + D - 1 <= PITCH);
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx2") {
        // SAFETY: AVX2 was checked at runtime; all memory accesses are
        // ordinary checked slices in both implementations.
        return unsafe { avx2::<PITCH>(dst, src, filter, w, h) };
    }
    stripes::<PITCH>(dst, src, filter, w, h);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cdbs::{HALO, R, SIDE, SMALL, STRIDE};

    #[test]
    fn stripes_match_reference_including_partial_tiles() {
        fn check<const PITCH: usize>(offset: usize, width: usize) {
            let mut state = 137u32;
            let mut random = || {
                state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                (state >> 12) as f32 / (1 << 20) as f32 - 0.5
            };
            let src: Vec<Vector> = (0..PITCH * PITCH)
                .map(|_| std::array::from_fn(|_| random()))
                .collect();
            let filter: Kernel =
                std::array::from_fn(|_| std::array::from_fn(|_| std::array::from_fn(|_| random())));
            let src = &src[(offset - R) * (PITCH + 1)..];
            let mut reference = vec![[0.; 4]; PITCH * PITCH - offset * (PITCH + 1)];
            for z in 0..width {
                for x in 0..width {
                    for dz in 0..D {
                        for dx in 0..D {
                            for c in 0..4 {
                                reference[z * PITCH + x][c] +=
                                    src[(z + dz) * PITCH + x + dx][c] * filter[dz][dx][c];
                            }
                        }
                    }
                }
            }
            for w in [1, 3, 8, 9, width - 1, width] {
                let mut out = vec![[0.; 4]; reference.len()];
                let mut portable = out.clone();
                correlate::<PITCH>(&mut out, src, &filter, w, width);
                stripes::<PITCH>(&mut portable, src, &filter, w, width);
                for z in 0..width {
                    let row = z * PITCH;
                    assert_eq!(out[row..row + w], reference[row..row + w]);
                    assert_eq!(portable[row..row + w], reference[row..row + w]);
                }
            }
        }
        check::<SMALL>(R, SIDE / 2);
        check::<STRIDE>(HALO, SIDE);
    }
}
