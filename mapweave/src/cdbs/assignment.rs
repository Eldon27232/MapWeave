//! Lower bound for all 24 assignments of a four-chip recipe.
//!
//! The spatial Hessian on one square has exactly three coefficients per
//! channel: center, adjacent, opposite. Absorb the alternating sign of the
//! checker carrier into the gradient and the adjacent coefficient; it is
//! the only channel where neighboring signs differ. Let u be the old
//! unsigned responses, v the proposed ones and A this local Hessian.
//!
//!   Δ = const + 2 (φ - A u) · v + vᵀ A v
//!   vᵀ A v = (k0-k1) Σ v² + k1 (Σ v)² + 2 (k2-k1)(v0 v3 + v1 v2).
//!
//! For each of the three diagonal partitions the last term is fixed.
//! The two diagonal directions can be chosen independently by comparing
//! two sums apiece. Trying both assignments of the diagonals covers every
//! permutation without evaluating the full spatial cost 24 times.
//! This ignores height, making it a lower bound on the legal minimum.
//! Promising or close calls use the original move evaluator and tie order.
use super::{Vector, add, bilinear, diff, dot, scale};

pub(super) struct Assignment {
    origin: Vector,
    adapt: Vector,
    linear: [Vector; 4],
    offset: f32,
    within: Vector,
    side: Vector,
    opposite: Vector,
}

impl Assignment {
    pub(super) fn new(
        old: [Vector; 4],
        adapt: Vector,
        mut phi: [Vector; 4],
        k0: Vector,
        mut k1: Vector,
        k2: Vector,
    ) -> Self {
        k1[3] = -k1[3];
        phi[1][3] = -phi[1][3];
        phi[2][3] = -phi[2][3];
        // Centering avoids cancellation on bright, almost uniform fields.
        let origin = scale(add(add(old[0], old[3]), add(old[1], old[2])), 0.25);
        let u = old.map(|p| diff(p, origin, adapt, 0));
        let mut offset = 0.;
        let linear = std::array::from_fn(|i| {
            let f: Vector = std::array::from_fn(|c| {
                k0[c] * u[i][c] + k1[c] * (u[i ^ 1][c] + u[i ^ 2][c]) + k2[c] * u[i ^ 3][c]
            });
            let b = std::array::from_fn(|c| phi[i][c] - f[c]);
            offset -= dot(add(phi[i], b), u[i]);
            scale(b, 2.)
        });
        Self {
            origin,
            adapt,
            linear,
            offset,
            within: std::array::from_fn(|c| k0[c] - k1[c]),
            side: k1,
            opposite: std::array::from_fn(|c| 2. * (k2[c] - k1[c])),
        }
    }

    #[inline]
    pub(super) fn lower_bound(&self, chips: [Vector; 4]) -> f32 {
        let v = chips.map(|p| diff(p, self.origin, self.adapt, 0));
        let sum = add(add(v[0], v[3]), add(v[1], v[2]));
        let sq = std::array::from_fn(|c| {
            v[0][c] * v[0][c] + v[1][c] * v[1][c] + v[2][c] * v[2][c] + v[3][c] * v[3][c]
        });
        let fixed = self.offset + dot(sq, self.within) + bilinear(sum, sum, self.side);
        let costs = self.linear.map(|row| v.map(|col| dot(row, col)));
        let partition = |a: usize, b: usize, c: usize, d: usize| {
            let diagonal = |x: usize, y: usize, i: usize, j: usize| {
                (costs[x][i] + costs[y][j]).min(costs[x][j] + costs[y][i])
            };
            let pairing = bilinear(v[a], v[b], self.opposite) + bilinear(v[c], v[d], self.opposite);
            let left = diagonal(0, 3, a, b) + diagonal(1, 2, c, d);
            let right = diagonal(0, 3, c, d) + diagonal(1, 2, a, b);
            pairing + left.min(right)
        };
        fixed
            + partition(0, 1, 2, 3)
                .min(partition(0, 2, 1, 3))
                .min(partition(0, 3, 1, 2))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cdbs::{R, SIDE, lms_y, reconstruction};
    use crate::{Config, palette::Paint, solve::advance};

    #[test]
    fn diagonal_minimum_matches_all_permutations() {
        let p = Paint::new(&Config::default()).unwrap();
        let palette: Vec<_> = p
            .codes
            .iter()
            .map(|&id| lms_y(p.colors[id as usize].lin))
            .collect();
        let mut state = 718831u32;
        let mut next = || {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            (state >> 8) as f32 / (1 << 24) as f32
        };
        for views in [&[1.][..], &[10.], &[1., 4., 10.]] {
            let (kernel, carrier) = reconstruction(views);
            for trial in 0..2048 {
                let mut chips: [Vector; 4] =
                    std::array::from_fn(|_| palette[(next() * palette.len() as f32) as usize]);
                let old: [Vector; 4] =
                    std::array::from_fn(|_| palette[(next() * palette.len() as f32) as usize]);
                match trial % 4 {
                    0 => chips[1] = chips[0],
                    1 => chips = old,
                    2 => chips = [chips[0]; 4],
                    _ => {}
                }
                let phi: [Vector; 4] =
                    std::array::from_fn(|_| std::array::from_fn(|_| 0.2 * (next() - 0.5)));
                let adapt = std::array::from_fn(|_| 0.4 + 3.5 * next());
                let visible = next();
                let k = |z: usize, x: usize| {
                    add(
                        scale(kernel[z][x], visible),
                        [1. / 14., 1. / 14., 1. / 14., carrier / 28.],
                    )
                };
                let (k0, k1, k2) = (k(R, R), k(R + 1, R), k(R + 1, R + 1));
                let f = Assignment::new(old, adapt, phi, k0, k1, k2);
                let lower = f.lower_bound(chips);
                let mut reference = f32::INFINITY;
                let mut ids = [0, 1, 2, 3];
                loop {
                    let d: [Vector; 4] = std::array::from_fn(|i| {
                        diff(
                            chips[ids[i] as usize],
                            old[i],
                            adapt,
                            [0, 1, SIDE, SIDE + 1][i],
                        )
                    });
                    let side = bilinear(add(d[0], d[3]), add(d[1], d[2]), k1);
                    let diag = bilinear(d[0], d[3], k2) + bilinear(d[1], d[2], k2);
                    let mut value = 2. * (side + diag);
                    for j in 0..4 {
                        value += 2. * dot(phi[j], d[j]) + bilinear(d[j], d[j], k0);
                    }
                    reference = reference.min(value);
                    if !advance(&mut ids) {
                        break;
                    }
                }
                assert!(
                    (lower - reference).abs() <= 2e-5 * (1. + lower.abs()),
                    "trial={trial} {lower} vs {reference}"
                );
            }
        }
    }
}
