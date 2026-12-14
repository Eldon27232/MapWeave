//! Color selection and optional blue-noise blending of whole recipes.
use super::cloud::{self, Candidate, Cloud, Point};
use super::{Chips, Lab, Paint, Quality, distance};
use arachne_core::color::linear_to_oklab;
use rayon::prelude::*;

#[derive(Default)]
pub(super) struct Plan {
    pub choices: [Chips; 4],
    pub cuts: [u32; 3],
    pub lab: Lab,
    pub arms: Box<[super::multiscale::Arm]>,
    pub prior: [u8; 4],
    pub strength: f32,
}
#[derive(Clone, Copy)]
struct Entry {
    ids: Chips,
    lab: Lab,
    score: f32,
}
mod frontier;
const KEEP: usize = 10;
struct Pool {
    t: Lab,
    near: [Entry; KEEP],
}
impl Pool {
    fn new(t: Lab) -> Self {
        Self {
            t,
            near: [Entry {
                ids: [0; 9],
                lab: [0.; 3],
                score: f32::INFINITY,
            }; KEEP],
        }
    }
    #[inline]
    fn add(&mut self, e: Entry) {
        if e.score > self.near[KEEP - 1].score {
            return;
        }
        let idx = self
            .near
            .partition_point(|v| (v.score, v.ids) < (e.score, e.ids));
        if idx == KEEP || self.near[idx].ids == e.ids {
            return;
        }
        self.near.copy_within(idx..KEEP - 1, idx + 1);
        self.near[idx] = e;
    }
    fn finish(self, p: &Paint, q: Quality, k: usize) -> Plan {
        let best = self.near[0];
        let err = distance(self.t, best.lab);
        let e = err.sqrt();
        let c = self.t[1].hypot(self.t[2]);
        let saturation = ((c - 0.035) / 0.12).clamp(0., 1.);
        let sparse = (e / 0.015).clamp(0., 1.);
        let mut out = Plan {
            lab: self.t,
            cuts: [u32::MAX; 3],
            ..Default::default()
        };
        if q.ultra {
            let near: Vec<_> = self
                .near
                .iter()
                .take_while(|v| v.ids[0] != 0)
                .map(|v| (v.ids, v.lab))
                .collect();
            out.arms = super::multiscale::supports(p, q, k, self.t, &near);
            out.strength =
                (((c - 0.055) / 0.075).clamp(0., 1.) * ((e - 0.002) / 0.009).clamp(0., 1.)).sqrt();
            if out.strength <= 0. {
                return out;
            }
        }
        // Control low-frequency bias more strongly where the palette is
        // sparse and chromatic; constrain the pointwise spread separately.
        let chroma = saturation * sparse;
        let dc = 1.4 + 2. * sparse + 5. * chroma + 23. * chroma.powi(3);
        let soft = sparse * sparse * (2e-6 + 0.00006 * saturation + 0.00018 * saturation.powi(3));
        let limit = (e + 0.015 + 0.025 * saturation).powi(2);
        let ceiling = best.score + 0.0001 + 2.5 * err;
        let sum = |ids: Chips| {
            let mut mean = [0.; 3];
            for &id in &ids[..k] {
                let a = p.colors[id as usize].lin;
                for i in 0..3 {
                    mean[i] += a[i];
                }
            }
            mean.map(|x| x / k as f32)
        };
        let base = sum(best.ids);
        let mut sites = Vec::with_capacity(24);
        let original = arachne_core::color::oklab_to_linear(self.t).map(|v| v.max(0.).sqrt());
        let mut add = |alt: Entry, lin: Lab| {
            if alt.score > ceiling || distance(alt.lab, self.t) > limit {
                return;
            }
            let gamma = lin.map(|v| v.max(0.).sqrt());
            let regular = 0.0225 * chroma * distance(gamma, original)
                + 0.375 * (self.t[0] - alt.lab[0]).powi(2);
            sites.push(Site {
                ids: alt.ids,
                score: alt.score + regular,
                lin,
                gamma,
            });
        };
        for &alt in &self.near {
            if alt.ids[0] == 0 {
                break;
            }
            add(alt, sum(alt.ids));
        }
        // Nearest neighbors can all lie on one side of the target.
        // Enumerate a one-chip shell when residuals are appreciable.
        if err > 0.000035 {
            for i in 0..k {
                if i > 0 && best.ids[i] == best.ids[i - 1] {
                    continue;
                }
                let old = p.colors[best.ids[i] as usize].lin;
                for &id in &p.codes {
                    if id == best.ids[i] {
                        continue;
                    }
                    let c = p.colors[id as usize];
                    let lin = std::array::from_fn(|j| base[j] + (c.lin[j] - old[j]) / k as f32);
                    let lab = linear_to_oklab(lin);
                    let de = distance(self.t, lab);
                    if de > ceiling || de > limit {
                        continue;
                    }
                    let mut ids = best.ids;
                    ids[i] = id;
                    ids[..k].sort_unstable();
                    if self.near.iter().any(|v| v.ids == ids) {
                        continue;
                    }
                    let alt = Entry {
                        ids,
                        lab,
                        score: de + q.charge(p, &ids[..k], lab),
                    };
                    add(alt, lin);
                }
            }
        }
        // Exchange mass between the largest active and smallest
        // available directional cost. At most four supports; a drop
        // frees one slot. Every accepted step decreases the full loss.
        let mut weights = [1., 0., 0., 0.];
        let mut active = [0; 4];
        let mut mean = base;
        let mut gam = sites[0].gamma;
        let spread = 0.015 * chroma;
        let mut lab = best.lab;
        let mut count = 1;
        for _ in 0..if q.ultra { 9 } else { 4 } {
            let g: Lab = std::array::from_fn(|i| {
                let mut unit = [0.; 3];
                unit[i] = 1.;
                let d = derivative(lab, unit);
                2. * dc
                    * ((lab[0] - self.t[0]) * d[0]
                        + (lab[1] - self.t[1]) * d[1]
                        + (lab[2] - self.t[2]) * d[2])
            });
            let cost = |idx: usize| {
                let s = sites[idx];
                s.score
                    + spread * distance(s.gamma, gam)
                    + g[0] * s.lin[0]
                    + g[1] * s.lin[1]
                    + g[2] * s.lin[2]
            };
            let mut leave = 0;
            let mut large = f32::NEG_INFINITY;
            let mut enter = 0;
            let mut small = f32::INFINITY;
            let mut next = 0;
            for i in 0..count {
                let part = cost(active[i]) + 2. * soft * weights[i];
                if part > large {
                    leave = i;
                    large = part
                }
                if part < small {
                    enter = i;
                    small = part;
                    next = active[i]
                }
            }
            if count < 4 {
                for i in 0..sites.len() {
                    let part = cost(i);
                    if part < small && !active[..count].contains(&i) {
                        enter = count;
                        small = part;
                        next = i;
                    }
                }
            }
            if large - small < 1e-10 || enter == leave {
                break;
            }
            let a = sites[active[leave]];
            let b = sites[next];
            let direction: Lab = std::array::from_fn(|i| b.lin[i] - a.lin[i]);
            let d = derivative(lab, direction);
            let divisor = dc * (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]) + 2. * soft;
            if divisor <= 1e-12 {
                break;
            }
            let step = ((large - small) / (2. * divisor)).min(weights[leave]);
            let mut result = None;
            let mut gain = 0.;
            for f in [step, 0.5 * step, (1.3 * step).min(weights[leave])] {
                let mixed = std::array::from_fn(|i| mean[i] + f * direction[i]);
                let t = linear_to_oklab(mixed);
                let alias = spread
                    * (distance(a.gamma, gam) - distance(b.gamma, gam)
                        + f * distance(a.gamma, b.gamma));
                let improvement = f * alias
                    + dc * (distance(lab, self.t) - distance(t, self.t))
                    + f * (a.score - b.score)
                    + 2. * soft * f * (weights[leave] - weights[enter] - f);
                if improvement > gain {
                    gain = improvement;
                    result = Some((f, mixed, t))
                }
            }
            let Some((f, m, t)) = result else { break };
            mean = m;
            lab = t;
            for i in 0..3 {
                gam[i] += f * (b.gamma[i] - a.gamma[i])
            }
            if enter == count {
                active[enter] = next;
                count += 1;
            }
            weights[leave] -= f;
            weights[enter] += f;
            if weights[leave] <= 0. {
                count -= 1;
                weights[leave] = weights[count];
                active[leave] = active[count];
                weights[count] = 0.;
            }
        }
        let mut sum = 0.;
        for i in 0..count {
            let mut ids = sites[active[i]].ids;
            ids[..k].sort_unstable_by(|&a, &b| {
                p.colors[a as usize].lab[0]
                    .total_cmp(&p.colors[b as usize].lab[0])
                    .then(a.cmp(&b))
            });
            out.choices[i] = ids;
            sum += weights[i];
            if i + 1 < count {
                out.cuts[i] = (sum * 4294967296.) as u32;
            }
        }
        for i in count..4 {
            out.choices[i] = out.choices[count - 1];
        }
        if q.ultra {
            let mut arms = out.arms.into_vec();
            for i in 0..4 {
                let ids = out.choices[i];
                let index = arms.iter().position(|v| v.ink == ids).unwrap_or_else(|| {
                    let lin = sites[active[i.min(count - 1)]].lin;
                    arms.push(super::multiscale::Arm::new(
                        p,
                        q,
                        ids,
                        lin,
                        linear_to_oklab(lin),
                        self.t,
                        k,
                    ));
                    arms.len() - 1
                });
                out.prior[i] = index as u8;
            }
            out.arms = arms.into_boxed_slice();
        }
        out
    }
}
#[derive(Clone, Copy)]
struct Site {
    ids: Chips,
    lin: Lab,
    score: f32,
    gamma: Lab,
}
// Jacobian of OKLab at the base mean, applied to a linear RGB direction.
// A tangent only proposes a mixing ratio; acceptance uses the nonlinear
// transform of the actual linear-light interpolation.
pub(super) fn derivative([l, a, b]: Lab, [r, g, v]: Lab) -> Lab {
    let root = [
        l + 0.39633778 * a + 0.21580376 * b,
        l - 0.105561346 * a - 0.06385417 * b,
        l - 0.08948418 * a - 1.2914855 * b,
    ];
    let dl = 0.41222146 * r + 0.53633255 * g + 0.051445995 * v;
    let dm = 0.2119035 * r + 0.6806995 * g + 0.10739696 * v;
    let ds = 0.08830246 * r + 0.28171885 * g + 0.6299787 * v;
    let [x, y, z]: Lab =
        std::array::from_fn(|i| [dl, dm, ds][i] / (3. * root[i].powi(2)).max(1e-6));
    [
        0.21045426 * x + 0.7936178 * y - 0.004072047 * z,
        1.9779985 * x - 2.4285922 * y + 0.4505937 * z,
        0.025904037 * x + 0.78277177 * y - 0.80867577 * z,
    ]
}
fn four(p: &Paint, q: Quality, t: Lab, items: &[Candidate; KEEP]) -> Plan {
    let mut pool = Pool::new(t);
    for item in items {
        if item.ink[0] == 0 {
            break;
        }
        let mut ids = [0; 9];
        ids[..4].copy_from_slice(&item.ink);
        let lab = Point::new::<4>(p, q, item.ink).lab;
        pool.add(Entry {
            ids,
            lab,
            score: item.score,
        });
    }
    pool.finish(p, q, 4)
}
#[inline]
fn sum3(p: &Paint, ids: [u8; 4]) -> Lab {
    let [a, b, c, _] = ids.map(|k| p.colors[k as usize].lin);
    std::array::from_fn(|i| a[i] + b[i] + c[i])
}
#[inline]
fn residual(t: Lab, a: Lab, terms: f32) -> Lab {
    // Negative channels are clipped only for this proposal lookup.
    linear_to_oklab(std::array::from_fn(|k| (9. * t[k] - a[k]) / terms))
}
fn nine(p: &Paint, q: Quality, cloud: &Cloud, lin: Lab, t: Lab, extra: &frontier::Index) -> Plan {
    let mut pool = Pool::new(t);
    if q.ultra && extra.seed(p, t, lin, &mut pool) {
        return pool.finish(p, q, 9);
    }
    let start = cloud.nearest::<8>(t);
    let first = if q.ultra { 8 } else { 3 };
    let second = if q.ultra { 3 } else { 1 };
    for a in &start[..first] {
        if a.ink[0] == 0 {
            break;
        }
        let x = sum3(p, a.ink);
        let follow = cloud.nearest::<3>(residual(lin, x, 6.));
        for b in &follow[..second] {
            if b.ink[0] == 0 {
                break;
            }
            let y = sum3(p, b.ink);
            let xy = std::array::from_fn(|k| x[k] + y[k]);
            for c in cloud.nearest::<3>(residual(lin, xy, 3.)) {
                if c.ink[0] == 0 {
                    break;
                }
                let mut ids = [0; 9];
                ids[..3].copy_from_slice(&a.ink[..3]);
                ids[3..6].copy_from_slice(&b.ink[..3]);
                ids[6..].copy_from_slice(&c.ink[..3]);
                ids.sort_unstable();
                let mut mean = [0.; 3];
                for id in ids {
                    let color = p.colors[id as usize].lin;
                    for i in 0..3 {
                        mean[i] += color[i]
                    }
                }
                let lab = linear_to_oklab(mean.map(|e| e / 9.));
                let score = distance(t, lab) + q.charge(p, &ids, lab);
                pool.add(Entry { ids, lab, score });
            }
        }
    }
    // The 12 affine lines of the order-three plane cover each pair
    // of positions in exactly one triple. They are indices in a sorted
    // multiset, not fixed physical rows/columns in the eventual picture.
    if q.ultra {
        const LINES: [[usize; 3]; 12] = [
            [0, 1, 2],
            [3, 4, 5],
            [6, 7, 8],
            [0, 3, 6],
            [1, 4, 7],
            [2, 5, 8],
            [0, 4, 8],
            [1, 5, 6],
            [2, 3, 7],
            [0, 5, 7],
            [1, 3, 8],
            [2, 4, 6],
        ];
        for _ in 0..2 {
            let current = pool.near[0].ids;
            let mut examined = [[0u8; 3]; 12];
            let mut full = [0.; 3];
            for id in current {
                let v = p.colors[id as usize].lin;
                for i in 0..3 {
                    full[i] += v[i];
                }
            }
            for (a, line) in LINES.into_iter().enumerate() {
                let subset = line.map(|i| current[i]);
                if examined[..a].contains(&subset) {
                    continue;
                }
                examined[a] = subset;
                let mut fixed = full;
                for id in subset {
                    let v = p.colors[id as usize].lin;
                    for j in 0..3 {
                        fixed[j] -= v[j];
                    }
                }
                for other in cloud.nearest::<4>(residual(lin, fixed, 3.)) {
                    if other.ink[0] == 0 || other.ink[..3] == subset {
                        continue;
                    }
                    let mut ids = current;
                    for i in 0..3 {
                        ids[line[i]] = other.ink[i];
                    }
                    ids.sort_unstable();
                    let mut mean = [0.; 3];
                    for id in ids {
                        let color = p.colors[id as usize].lin;
                        for i in 0..3 {
                            mean[i] += color[i]
                        }
                    }
                    let lab = linear_to_oklab(mean.map(|e| e / 9.));
                    let score = distance(t, lab) + q.charge(p, &ids, lab);
                    pool.add(Entry { ids, lab, score });
                }
            }
            if current == pool.near[0].ids {
                break;
            }
        }
    }
    if q.ultra {
        frontier::improve(p, q, cloud, lin, t, &mut pool, extra);
    }
    pool.finish(p, q, 9)
}
pub(super) fn plan(
    p: &Paint,
    q: Quality,
    keys: &[[u8; 3]],
    scale: usize,
) -> Result<(Vec<Plan>, usize), String> {
    let m = p.codes.len();
    if scale == 3 {
        let cloud = Cloud::partition::<3>(p, q, 0, m)?;
        let extra = frontier::Index::new(p, q, keys);
        let plans = keys
            .par_iter()
            .map(|rgb| {
                let lin = rgb.map(|c| p.lin[c as usize]);
                nine(p, q, &cloud, lin, linear_to_oklab(lin), &extra)
            })
            .collect();
        return Ok((plans, cloud::count(m, 3)));
    }
    let targets: Vec<_> = keys.iter().map(|&rgb| p.target(rgb)).collect();
    let hits = search_four::<KEEP>(p, q, &targets)?;
    let plans = hits
        .par_iter()
        .zip(&targets)
        .map(|(items, &t)| four(p, q, t, items))
        .collect();
    Ok((plans, cloud::count(m, 4)))
}
pub(super) fn search_four<const K: usize>(
    p: &Paint,
    q: Quality,
    targets: &[Lab],
) -> Result<Vec<[Candidate; K]>, String> {
    // Exact top-k across pages: every discarded item lost to K other
    // candidates already encountered. Equal-distance ties use ink IDs.
    const PAGE: usize = 3_000_000;
    let m = p.codes.len();
    let mut hits = vec![[Candidate::EMPTY; K]; targets.len()];
    let mut start = 0;
    while start < m {
        let mut end = start + 1;
        while end < m && cloud::count(m - start, 4) - cloud::count(m - end - 1, 4) <= PAGE {
            end += 1
        }
        let cloud = Cloud::partition::<4>(p, q, start, end)?;
        hits.par_iter_mut()
            .zip(targets)
            .for_each(|(items, &t)| cloud.update(t, items));
        start = end;
    }
    Ok(hits)
}
