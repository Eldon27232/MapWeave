// SPDX-License-Identifier: GPL-3.0-only
//! An independent MW9 point-error bound. This deliberately does not use
//! the solver's search index, pruning implementation or result as evidence.
use super::{M, RGB_LMS, TO_LAB, V, add, cross, dot, lab, mat, scale, sq, sub, tr};
// E = weighted linear RGB. Its particular coefficients affect speed /
// coverage, not validity: pruning only requires a known additive functional.
const W: V = [0.295, 0.550, 0.155];
const CUT: f64 = 0.256 * 0.256 * 0.256;
const E_SLACK: f64 = 1e-10;
const DE_SLACK: f64 = 2e-6;

fn inverse(a: M) -> M {
    let b = [cross(a[1], a[2]), cross(a[2], a[0]), cross(a[0], a[1])];
    let det = dot(a[0], b[0]);
    tr(b.map(|v| scale(v, 1. / det)))
}
// W acts on linear RGB. The point cloud is stored in linear LMS, so
// transform the *functional*, not the colour records.
fn energy_vector() -> V {
    mat(tr(inverse(RGB_LMS)), W)
}
struct Envelope {
    coeff: [f64; 4],
}
impl Envelope {
    fn at(t: V) -> Self {
        // For any x in the distance ball ||x-t|| <= r,
        // E(linear(x)) = sum_i w_i * (B_i dot x)^3
        // with B = M2^-1 and w = W^T M1^-1. Expand around t. Bound
        // the combined linear term by ||gradient|| r, each quadratic
        // term by its positive part, and each cubic by its absolute value.
        let b = inverse(TO_LAB);
        let w = energy_vector();
        let mut g = [0.; 3];
        let mut c = [0.; 4];
        for i in 0..3 {
            let s = dot(b[i], t);
            let norm = dot(b[i], b[i]).sqrt();
            c[0] += w[i] * s.powi(3);
            g = add(g, scale(b[i], 3. * w[i] * s * s));
            c[2] += (3. * w[i] * s).max(0.) * norm * norm;
            c[3] += w[i].abs() * norm.powi(3);
        }
        c[1] = dot(g, g).sqrt();
        Self { coeff: c }
    }
    fn upper(&self, r: f64) -> f64 {
        let [a, b, c, d] = self.coeff;
        a + r * (b + r * (c + r * d)) + E_SLACK
    }
    // If upper(r) < CUT then no omitted multiset can be within r.
    // Take the smaller of that exclusion radius and the nearest included
    // point. If the *full* radius is excluded, the minimum is identified.
    fn lower(&self, nearest: f64) -> (f64, bool) {
        if self.upper(nearest) < CUT {
            return ((nearest - DE_SLACK).max(0.), true);
        }
        let mut lo = 0.;
        let mut hi = nearest;
        for _ in 0..42 {
            let mid = (lo + hi) * 0.5;
            if self.upper(mid) < CUT {
                lo = mid
            } else {
                hi = mid
            }
        }
        ((lo - DE_SLACK).max(0.), false)
    }
}

fn enumerate(inks: &[(f64, V)], sum: V, rem: usize, budget: f64, out: &mut Vec<V>) {
    for (i, &(e, p)) in inks.iter().enumerate() {
        if rem as f64 * e > budget {
            break;
        }
        let next = add(sum, p);
        if rem == 1 {
            out.push(lab(scale(next, 1. / 9.)));
        } else {
            enumerate(&inks[i..], next, rem - 1, budget - e, out);
        }
    }
}
#[derive(Clone, Copy)]
struct Bounds {
    lo: V,
    hi: V,
}
impl Bounds {
    fn d2(self, t: V) -> f64 {
        let y = std::array::from_fn(|i| t[i].clamp(self.lo[i], self.hi[i]));
        sq(sub(t, y))
    }
}
struct Node {
    bounds: Bounds,
    range: std::ops::Range<usize>,
    next: Option<[usize; 2]>,
}
fn build(points: &mut [V], offset: usize, nodes: &mut Vec<Node>) -> usize {
    let mut b = Bounds {
        lo: [f64::INFINITY; 3],
        hi: [f64::NEG_INFINITY; 3],
    };
    for pt in points.iter() {
        for j in 0..3 {
            b.lo[j] = b.lo[j].min(pt[j]);
            b.hi[j] = b.hi[j].max(pt[j]);
        }
    }
    let next = if points.len() <= 24 {
        None
    } else {
        let axis = (0..3)
            .max_by(|&i, &j| (b.hi[i] - b.lo[i]).total_cmp(&(b.hi[j] - b.lo[j])))
            .unwrap();
        let mid = points.len() / 2;
        points.select_nth_unstable_by(mid, |a, b| a[axis].total_cmp(&b[axis]));
        let (l, r) = points.split_at_mut(mid);
        Some([build(l, offset, nodes), build(r, offset + mid, nodes)])
    };
    let index = nodes.len();
    nodes.push(Node {
        bounds: b,
        range: offset..offset + points.len(),
        next,
    });
    index
}

fn search(points: &[V], nodes: &[Node], index: usize, t: V, best: &mut f64) {
    let node = &nodes[index];
    if let Some([a, b]) = node.next {
        let left = (nodes[a].bounds.d2(t), a);
        let right = (nodes[b].bounds.d2(t), b);
        let pair = if left < right {
            [left, right]
        } else {
            [right, left]
        };
        for (d, index) in pair {
            if d <= *best + 1e-18 {
                search(points, nodes, index, t, best);
            }
        }
    } else {
        for &p in &points[node.range.clone()] {
            *best = best.min(sq(sub(p, t)));
        }
    }
}
pub(super) struct Slice {
    pub(super) points: Vec<V>,
    nodes: Vec<Node>,
    root: Option<usize>,
}
fn ranked(p: &[V]) -> Vec<(f64, V)> {
    let w = energy_vector();
    let mut inks: Vec<_> = p.iter().map(|&v| (dot(w, v), v)).collect();
    inks.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    inks
}
impl Slice {
    pub(super) fn new(p: &[V]) -> Self {
        let mut points = Vec::new();
        enumerate(&ranked(p), [0.; 3], 9, 9. * CUT + E_SLACK, &mut points);
        let mut nodes = Vec::new();
        let root = if points.is_empty() {
            None
        } else {
            Some(build(&mut points, 0, &mut nodes))
        };
        Self {
            points,
            nodes,
            root,
        }
    }
    pub(super) fn lower(&self, target: V) -> (f64, bool) {
        let env = Envelope::at(target);
        if env.upper(0.) >= CUT {
            return (0., false);
        }
        let mut best = f64::INFINITY;
        if let Some(root) = self.root {
            search(&self.points, &self.nodes, root, target, &mut best);
        }
        let (floor, closed) = env.lower(best.sqrt().min(2.));
        (floor * 100., closed && best.is_finite())
    }
}

#[cfg(test)]
mod tests {
    use super::super::{palette, rgb_lms};
    use super::*;
    #[test]
    fn envelope_contains_every_palette_point() {
        for p in palette(include_str!("../../src/vanilla.tsv")) {
            let e = dot(energy_vector(), p);
            assert!((Envelope::at(lab(p)).coeff[0] - e).abs() < 1e-12);
            for rgb in [
                [0; 3],
                [13, 16, 24],
                [73, 150, 43],
                [248, 220, 210],
                [255; 3],
            ] {
                let t = lab(rgb_lms(rgb));
                assert!(Envelope::at(t).upper(sq(sub(t, lab(p))).sqrt()) >= e)
            }
        }
    }
    #[test]
    fn exhaustive_small_palette() {
        let p = [
            [17; 3],
            [21; 3],
            [25; 3],
            [33, 20, 19],
            [35, 16, 42],
            [24, 32, 15],
            [120; 3],
        ]
        .map(rgb_lms);
        let slice = Slice::new(&p);
        let mut all = Vec::new();
        enumerate(&ranked(&p), [0.; 3], 9, 10., &mut all);
        assert_eq!(all.len(), 5005);
        assert!(!slice.points.is_empty() && slice.points.len() < all.len());
        let mut n_closed = 0;
        for x in (0u8..=255).step_by(3) {
            let t = lab(rgb_lms([x, x / 2, x.saturating_add(13)]));
            let exact = all
                .iter()
                .map(|&p| sq(sub(t, p)))
                .fold(f64::INFINITY, f64::min)
                .sqrt()
                * 100.;
            let (floor, closed) = slice.lower(t);
            assert!(floor <= exact + 1e-8);
            if closed {
                assert!(exact - floor <= 100. * DE_SLACK + 1e-8);
                n_closed += 1;
            }
        }
        assert!(n_closed > 0);
    }
}
