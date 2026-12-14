//! Coordinate exchanges in a four-level pyramid of linear-light residuals.
//!
//! Each cell stores *sums*, never averages of display-encoded values.
//! Locally linearize Oklab at the target (nine chips) or between
//! target and reconstruction (four chips). The induced positive semidefinite metric J' W J
//! gives the cost of a proposal from just one RGB delta, even though
//! it affects every level. Recompute this tangent on each shifted pass.
//! A Charbonnier term reduces the influence of unreachable outliers.
//! This is a perceptual surrogate, not a bound on the final audit.
use super::{Chips, Lab, Paint, Plan, Quality, blue, distance, recipe::derivative};
use arachne_core::color::linear_to_oklab;
use rayon::prelude::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct Arm {
    pub ink: Chips,
    pub lin: Lab,
    pub score: f32,
    pub delta: f32,
    pub light: f32,
}
impl Arm {
    pub fn new(
        p: &Paint,
        q: Quality,
        mut ink: Chips,
        lin: Lab,
        lab: Lab,
        t: Lab,
        k: usize,
    ) -> Self {
        let delta = distance(t, lab);
        let score = q.charge(p, &ink[..k], lab) + delta;
        ink[..k].sort_unstable_by(|&a, &b| {
            p.colors[a as usize].lab[0]
                .total_cmp(&p.colors[b as usize].lab[0])
                .then(a.cmp(&b))
        });
        Self {
            ink,
            lin,
            score,
            delta: delta.sqrt(),
            light: (t[0] - lab[0]).powi(2),
        }
    }
}
fn sub(a: Lab, b: Lab) -> Lab {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: Lab, b: Lab) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

// Retain the closest recipes and the most useful one-chip alternatives
// for correcting a residual in either direction of each color axis.
pub(super) fn supports(
    p: &Paint,
    q: Quality,
    k: usize,
    t: Lab,
    near: &[(Chips, Lab)],
) -> Box<[Arm]> {
    let mut arms = Vec::with_capacity(near.len() + 8);
    for &(ink, lab) in near {
        let mut mix = [0.; 3];
        for &id in &ink[..k] {
            let c = p.colors[id as usize].lin;
            for i in 0..3 {
                mix[i] += c[i];
            }
        }
        let lin = mix.map(|a| a / k as f32);
        arms.push(Arm::new(p, q, ink, lin, lab, t, k));
    }
    let best = arms[0];
    if best.delta < 0.003 {
        return arms.into_boxed_slice();
    }
    let (base, avg) = near[0];
    let residual = sub(t, avg);
    let strength = best.delta.max(0.012).min(0.07);
    let limit = (best.delta + 0.063).powi(2);
    let mut scores = [f32::INFINITY; 8];
    let mut options = [None; 8];
    for i in 0..k {
        if i > 0 && base[i] == base[i - 1] {
            continue;
        }
        let old = p.colors[base[i] as usize].lin;
        for &id in &p.codes {
            if id == base[i] {
                continue;
            }
            let c = p.colors[id as usize];
            let lin = std::array::from_fn(|j| best.lin[j] + (c.lin[j] - old[j]) / k as f32);
            let lab = linear_to_oklab(lin);
            let square = distance(t, lab);
            if square > limit {
                continue;
            }
            let mut ink = base;
            ink[i] = id;
            ink[..k].sort_unstable();
            if near.iter().any(|&(ids, _)| ids == ink) {
                continue;
            }
            let cost = square + q.charge(p, &ink[..k], lab);
            if cost > best.score + limit {
                continue;
            }
            let error = sub(lab, t);
            let along = dot(error, residual) * 3.;
            let projected = error.map(|x| 2.5 * strength * x);
            let moves = [
                projected[0],
                -projected[0],
                projected[1],
                -projected[1],
                projected[2],
                -projected[2],
                along,
                along * 3.,
            ];
            for j in 0..8 {
                let value = cost - moves[j];
                if value < scores[j] {
                    scores[j] = value;
                    options[j] = Some((ink, lin, lab));
                }
            }
        }
    }
    for (ink, lin, lab) in options.into_iter().flatten() {
        let a = Arm::new(p, q, ink, lin, lab, t, k);
        if !arms.iter().any(|v| v.ink == a.ink) {
            arms.push(a)
        }
    }
    arms.into_boxed_slice()
}

#[derive(Clone, Copy, Default)]
struct Metric([f32; 6]);
impl Metric {
    fn at(rgb: Lab, four: bool) -> Self {
        let t = linear_to_oklab(rgb.map(|v| v.max(0.0035)));
        let [r, g, b] = [0usize, 1, 2].map(|i| {
            let mut u = [0.; 3];
            u[i] = 1.;
            let [l, a, b] = derivative(t, u);
            if four {
                [l, 1.07 * a, 1.11 * b]
            } else {
                [l, 1.11 * a, 1.22 * b]
            }
        });
        Self([
            dot(r, r),
            dot(g, g),
            dot(b, b),
            dot(r, g),
            dot(g, b),
            dot(b, r),
        ])
    }
    #[inline(always)]
    fn apply(self, [x, y, z]: Lab) -> Lab {
        let [a, b, c, d, e, f] = self.0;
        [
            a * x + d * y + f * z,
            d * x + b * y + e * z,
            f * x + e * y + c * z,
        ]
    }
    fn update(&mut self, factor: f32, by: Self) {
        for i in 0..6 {
            self.0[i] += factor * by.0[i];
        }
    }
}
#[derive(Clone, Copy, Default)]
struct Cell {
    sum: Lab,
    err: Lab,
    m: Metric,
    n: f32,
}
#[derive(Clone, Copy)]
struct Params {
    weights: [f32; 4],
    l1: f32,
    tail: f32,
    light: f32,
    four: bool,
    flat: f32,
    knee: f32,
    density: f32,
    spread: f32,
    guard: f32,
}
impl Params {
    fn for_scale(scale: usize) -> Self {
        if scale == 2 {
            Self {
                four: true,
                weights: [0.45, 1.15, 8.1, 2.6],
                l1: 0.007,
                tail: 0.30,
                light: 0.14,
                flat: 0.135,
                knee: 0.005,
                density: 4.9,
                spread: 0.0178,
                guard: 6.3,
            }
        } else {
            Self {
                four: false,
                weights: [0.4, 0.8, 2.65, 1.8],
                l1: 0.005,
                tail: 0.38,
                light: 0.14,
                flat: 0.23,
                knee: 0.005,
                density: 3.5,
                spread: 0.015,
                guard: 2.85,
            }
        }
    }
    #[inline(always)]
    fn point(&self, v: Arm) -> f32 {
        // Smooth penalties at the onset of visible, then conspicuous
        // departures. No hard rejection: some targets are out of gamut.
        let d = v.delta;
        let x = (d / self.spread).powi(4);
        let ramp = x / (1. + x);
        let y = (d / 0.04).powi(8);
        let shield = y / (1. + y);
        let l1 = if self.four {
            (0.2 * v.score + 0.8 * d * d).sqrt()
        } else {
            d
        };
        v.score
            + self.l1 * l1
            + self.light * v.light
            + self.tail * d * d * (d * 25.).min(3.).powi(2)
            + self.density * self.spread * self.spread * ramp
            + 0.0016 * self.guard * shield
    }
}
fn ids(x: usize, y: usize) -> [usize; 4] {
    [
        8 * (y / 2) + x / 2,
        64 + 4 * (y / 4) + x / 4,
        80 + 2 * (y / 8) + x / 8,
        84,
    ]
}
struct Scene<'a> {
    plan: &'a [Plan],
    labels: &'a [u32],
    source: &'a [Lab],
    params: Params,
    w: usize,
}
impl Scene<'_> {
    fn tile(
        &self,
        choices: &mut [u8],
        z: usize,
        x: usize,
        width: usize,
        height: usize,
        order: &[usize],
    ) {
        let mut cells = [Cell::default(); 85];
        for y in 0..height {
            for i in 0..width {
                let p = y * self.w + x + i;
                let index = self.labels[z * self.w + p] as usize;
                let t = self.source[index];
                let v = &self.plan[index].arms[choices[p] as usize];
                for pos in ids(i, y) {
                    let c = &mut cells[pos];
                    for j in 0..3 {
                        c.sum[j] += t[j];
                        c.err[j] += v.lin[j] - t[j]
                    }
                    c.n += 1.;
                }
            }
        }
        for c in &mut cells {
            if c.n > 0. {
                c.n = c.n.recip();
                let a = if self.params.four { 0.47 } else { 0. };
                c.m = Metric::at(
                    std::array::from_fn(|j| (c.sum[j] + a * c.err[j]) * c.n),
                    self.params.four,
                );
            }
        }
        let par = self.params;
        for &off in order {
            let y = off / 16;
            let i = off % 16;
            if y >= height || i >= width {
                continue;
            }
            let p = y * self.w + x + i;
            let index = self.labels[z * self.w + p] as usize;
            let arms = &self.plan[index].arms;
            if arms.len() < 2 {
                continue;
            }
            let plan = &self.plan[index];
            if plan.strength > 0.
                && blue::rank(x + i, z + y, 483) as f32 / 4294967296. < plan.strength
            {
                continue;
            }
            let current = choices[p] as usize;
            let origin = arms[current];
            let positions = ids(i, y);
            let mut gradient = [0.; 3];
            let mut quadratic = Metric::default();
            for j in 0..4 {
                let c = cells[positions[j]];
                let v = c.m.apply(c.err);
                let d = (dot(c.err, v) * c.n * c.n + par.knee * par.knee).sqrt();
                let f = par.weights[j] * c.n * (par.flat + par.knee / d);
                for k in 0..3 {
                    gradient[k] += 2. * f * v[k];
                }
                quadratic.update(f, c.m);
            }
            let mut score = par.point(origin);
            let mut best = current;
            for (j, candidate) in arms.iter().copied().enumerate() {
                if j == current {
                    continue;
                }
                let delta = sub(candidate.lin, origin.lin);
                let s = par.point(candidate)
                    + dot(gradient, delta)
                    + dot(delta, quadratic.apply(delta));
                if s < score {
                    score = s;
                    best = j;
                }
            }
            if best != current {
                choices[p] = best as u8;
                let dx = sub(arms[best].lin, origin.lin);
                for pos in positions {
                    for k in 0..3 {
                        cells[pos].err[k] += dx[k];
                    }
                }
            }
        }
    }
}
pub(super) fn select(
    p: &Paint,
    plans: &[Plan],
    labels: &[u32],
    keys: &[[u8; 3]],
    w: usize,
    scale: usize,
) -> Vec<u8> {
    let par = Params::for_scale(scale);
    let mut choices: Vec<u8> = labels
        .par_iter()
        .enumerate()
        .map(|(i, &id)| {
            let plan = &plans[id as usize];
            if plan.strength <= 0.
                || blue::rank(i % w, i / w, 483) as f32 / 4294967296. >= plan.strength
            {
                return 0;
            }
            let r = blue::rank(i % w, i / w, 583);
            plan.prior[plan.cuts.partition_point(|&cut| r >= cut)]
        })
        .collect();
    let source: Vec<_> = keys.iter().map(|v| v.map(|x| p.lin[x as usize])).collect();
    let scene = Scene {
        plan: plans,
        labels,
        source: &source,
        params: par,
        w,
    };
    let h = labels.len() / w;
    // Disjoint tiles per pass avoid atomics and make inter-thread
    // scheduling unobservable. Shift the tiling to bridge boundaries.
    for (pass, (u, v)) in [(0, 0), (7, 11), (11, 5), (0, 0)].into_iter().enumerate() {
        let mut orders = std::array::from_fn::<_, 16, _>(|_| Vec::with_capacity(256));
        for idx in blue::order(735 + pass as u32) {
            let x = idx % 64;
            let y = idx / 64;
            orders[x / 16 + y / 16 * 4].push(x % 16 + y % 16 * 16);
        }
        let split = h.min(v);
        let stripe = |z: usize, out: &mut [u8]| {
            let height = out.len() / w;
            if height == 0 {
                return;
            }
            let first = w.min(u);
            let order = |x| &orders[(blue::rank(x, z, pass as u32 * 73 + 4) % 16) as usize];
            if first > 0 {
                scene.tile(out, z, 0, first, height, order(0))
            }
            for x in (first..w).step_by(16) {
                scene.tile(out, z, x, 16.min(w - x), height, order(x));
            }
        };
        let (head, rest) = choices.split_at_mut(w * split);
        stripe(0, head);
        rest.par_chunks_mut(16 * w)
            .enumerate()
            .for_each(|(r, out)| stripe(split + 16 * r, out));
    }
    choices
}
