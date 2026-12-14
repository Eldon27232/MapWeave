//! Local phase feedback for alternating luminance patterns.
use super::{Chips, Paint, Plan, blue};
use rayon::prelude::*;

fn basis(x: usize, y: usize) -> [f32; 3] {
    let a = if x & 1 == 0 { 1. } else { -1. };
    let b = if y & 1 == 0 { 1. } else { -1. };
    [a, b, a * b]
}
pub(super) fn cancel(
    p: &Paint,
    s: usize,
    map: &mut [Chips],
    labels: &[u32],
    plans: &[Plan],
    w: usize,
) {
    // Short windows keep two-cell oscillations from phase-locking,
    // without driving the entire image to the same global phase.
    let n = 7;
    let penalty = if s == 2 { 14. } else { 4. };
    let light = |c: [f32; 3]| c[0] * 0.2126729 + c[1] * 0.7151522 + c[2] * 0.072175;
    let palette = p.colors.map(|c| light(c.lin));
    map.par_chunks_mut(w * n)
        .enumerate()
        .for_each(|(block, rows)| {
            let h = rows.len() / w;
            let z = block * n;
            let mut points = Vec::with_capacity(n * n);
            for start in (0..w).step_by(n) {
                points.clear();
                let mut signal = [0.; 3];
                for y in 0..h {
                    for x in start..w.min(start + n) {
                        points.push((blue::rank(x, z + y, 921), y, x));
                        let idx = labels[(z + y) * w + x] as usize;
                        let mean = if s == 3 {
                            light(arachne_core::color::oklab_to_linear(plans[idx].lab))
                        } else {
                            0.
                        };
                        for (k, &id) in rows[y * w + x][..s * s].iter().enumerate() {
                            let pos = basis(x * s + k % s, y * s + k / s);
                            let d = palette[id as usize] - mean;
                            for j in 0..3 {
                                signal[j] += pos[j] * d;
                            }
                        }
                    }
                }
                points.sort_unstable();
                for &(_, y, x) in &points {
                    let ids = &mut rows[y * w + x];
                    let mut best = 0.;
                    let mut winner = None;
                    for i in 0..s * s - 1 {
                        let a = basis(x * s + i % s, y * s + i / s);
                        for j in i + 1..s * s {
                            if ids[i] == ids[j] {
                                continue;
                            }
                            let b = basis(x * s + j % s, y * s + j / s);
                            let diff = palette[ids[j] as usize] - palette[ids[i] as usize];
                            let delta = std::array::from_fn::<_, 3, _>(|c| diff * (a[c] - b[c]));
                            let grain = super::distance(
                                p.colors[ids[j] as usize].lin,
                                p.colors[ids[i] as usize].lin,
                            );
                            let mut change =
                                penalty * (diff * diff + if s == 2 { 0.105 * grain } else { 0. });
                            for c in 0..3 {
                                change += delta[c] * (2. * signal[c] + delta[c]);
                            }
                            if change < best {
                                best = change;
                                winner = Some((i, j, delta));
                            }
                        }
                    }
                    if let Some((i, j, d)) = winner {
                        ids.swap(i, j);
                        for c in 0..3 {
                            signal[c] += d[c];
                        }
                    }
                }
            }
        });
}
