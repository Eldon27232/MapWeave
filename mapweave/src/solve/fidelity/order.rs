//! Minimize visible subpixel texture without changing any aligned
//! group mean. We work in a short-range, opponent-weighted surrogate
//! of the reconstruction energy. A swap updates the two exact gradient
//! columns of this model, not a pairwise color-distance heuristic.
use super::{Chips, Lab, Paint, Plan, recipe::derivative};
use arachne_core::color::oklab_to_linear;
use arachne_core::metric::{Viewing, opponent_kernels};
use rayon::prelude::*;

type V = [f32; 4];
#[inline(always)]
fn add(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] + b[i])
}
#[inline(always)]
fn sub(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] - b[i])
}
#[inline(always)]
fn mul(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] * b[i])
}
#[inline(always)]
fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
#[inline(always)]
fn weighted([l, a, b]: Lab) -> V {
    [l, 0.53 * a, 0.53 * b, 0.]
}

struct Filter {
    palette: [V; 256],
    lin: Option<[Lab; 256]>,
    axis: [V; 3],
    coupling: [[V; 9]; 9],
}
impl Filter {
    fn new(p: &Paint, s: usize, improved: bool) -> Self {
        let mut axis = [[0.; 4]; 3];
        for &distance in &p.views {
            for (c, kernel) in opponent_kernels(Viewing::framed(distance), 4)
                .iter()
                .enumerate()
            {
                let mut box_response = vec![0.; kernel.len() + s - 1];
                for (i, &v) in kernel.iter().enumerate() {
                    for x in 0..s {
                        box_response[i + x] += v / s as f32
                    }
                }
                let correlation = |d: usize| {
                    let corr = |w: &[f32]| {
                        w.iter()
                            .zip(w.iter().skip(d))
                            .map(|(v, b)| v * b)
                            .sum::<f32>()
                    };
                    0.85 * corr(&box_response) + 0.15 * corr(kernel)
                };
                let norm = correlation(0);
                for (d, tap) in axis.iter_mut().enumerate().take(s) {
                    tap[c] += correlation(d) / norm;
                }
            }
        }
        axis[0] = [1.; 4];
        for tap in axis[1..s].iter_mut() {
            for weight in tap {
                *weight /= p.views.len() as f32;
            }
        }
        if improved {
            let factor = if s == 2 { 0.44 } else { 0.22 };
            for i in 1..s {
                for v in axis[i].iter_mut() {
                    *v = factor * *v + (1. - factor) * (1. - i as f32 / s as f32);
                }
            }
        }
        let mut coupling = [[[0.; 4]; 9]; 9];
        for i in 0..s * s {
            for j in 0..s * s {
                coupling[i][j] = mul(axis[(i % s).abs_diff(j % s)], axis[(i / s).abs_diff(j / s)]);
            }
        }
        Self {
            lin: improved.then(|| p.colors.map(|c| c.lin)),
            palette: p.colors.map(|c| weighted(c.lab)),
            axis,
            coupling,
        }
    }
    fn optimize<const S: usize>(&self, ids: &mut Chips, patch: &[V; 49], mut vals: [V; 9]) {
        // Radius S-1; the (3S-2)² patch reaches into all eight neighbors.
        let r = S - 1;
        let edge = 3 * S - 2;
        let mut row = [[0.; 4]; 21];
        for j in 0..edge {
            for x in 0..S {
                let i = 7 * j + x + r;
                let mut a = patch[i];
                for d in 1..S {
                    a = add(a, mul(add(patch[i - d], patch[i + d]), self.axis[d]))
                }
                row[3 * j + x] = a;
            }
        }
        let mut gradient = [[0.; 4]; 9];
        for y in 0..S {
            for x in 0..S {
                let i = 3 * (y + r) + x;
                let mut a = row[i];
                for d in 1..S {
                    a = add(a, mul(add(row[i - 3 * d], row[i + 3 * d]), self.axis[d]))
                }
                gradient[y * S + x] = a;
            }
        }

        for _ in 0..S {
            let mut best = -1e-9;
            let mut pair = None;
            for i in 0..S * S - 1 {
                for j in i + 1..S * S {
                    if ids[i] == ids[j] {
                        continue;
                    }
                    let d = sub(vals[j], vals[i]);
                    let cross = sub([1.; 4], self.coupling[i][j]);
                    let delta = dot(d, add(sub(gradient[i], gradient[j]), mul(cross, d)));
                    if delta < best {
                        best = delta;
                        pair = Some((i, j, d));
                    }
                }
            }
            let Some((a, b, d)) = pair else { break };
            ids.swap(a, b);
            vals.swap(a, b);
            for (i, g) in gradient[..S * S].iter_mut().enumerate() {
                *g = add(*g, mul(d, sub(self.coupling[i][a], self.coupling[i][b])))
            }
        }
    }
    fn tile<const S: usize>(
        &self,
        x: usize,
        rows: &[Chips],
        labels: &[u32],
        plans: &[Plan],
        w: usize,
        z: usize,
    ) -> Chips {
        let mut ids = rows[w + x];
        if ids[..S * S].iter().all(|&c| c == ids[0]) {
            return ids;
        }
        let mut patch = [[0.; 4]; 49];
        let t = plans[labels[z * w + x] as usize].lab;
        let mut vals = ids.map(|id| self.palette[id as usize]);
        let apply = |v: Lab| {
            let [l, a, b] = derivative(t, v);
            [l, 0.85 * a, 0.85 * b, 0.]
        };
        if let Some(lin) = &self.lin {
            vals = ids.map(|id| apply(lin[id as usize]))
        }
        for j in 0..3 {
            for i in 0..3 {
                let xx = (x + i).wrapping_sub(1);
                if xx >= w {
                    continue;
                }
                let chips = rows[j * w + xx];
                if chips[0] == 0 {
                    continue;
                }
                let index = (z + j - 1) * w + xx;
                let lab = plans[labels[index] as usize].lab;
                let t = if self.lin.is_some() {
                    apply(oklab_to_linear(lab))
                } else {
                    weighted(lab)
                };
                for py in usize::from(j == 0)..S - usize::from(j == 2) {
                    let y = j * S + py - 1;
                    for px in usize::from(i == 0)..S - usize::from(i == 2) {
                        let id = chips[py * S + px];
                        let value = if let Some(lin) = &self.lin {
                            apply(lin[id as usize])
                        } else {
                            self.palette[id as usize]
                        };
                        patch[7 * y + i * S + px - 1] = sub(value, t);
                    }
                }
            }
        }
        self.optimize::<S>(&mut ids, &patch, vals);
        ids
    }
}
pub(super) fn arrange(
    p: &Paint,
    scale: usize,
    map: &mut [Chips],
    labels: &[u32],
    plans: &[Plan],
    w: usize,
    passes: usize,
    improved: bool,
) {
    let filter = Filter::new(p, scale, improved);
    for pass in 0..passes {
        for i in 0..3 {
            let offset = (i + pass) % 3;
            map[offset * w..]
                .par_chunks_exact_mut(3 * w)
                .enumerate()
                .for_each(|(n, rows)| {
                    let z = offset + 3 * n;
                    for j in 0..w {
                        let x = if (z + pass) % 2 == 0 { j } else { w - 1 - j };
                        rows[w + x] = if scale == 2 {
                            filter.tile::<2>(x, rows, labels, plans, w, z)
                        } else {
                            filter.tile::<3>(x, rows, labels, plans, w, z)
                        };
                    }
                });
        }
    }
}
