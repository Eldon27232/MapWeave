//! Unquantized highlight proposals and distinct height-reversal options.
//! This is an index over actual linear-light four-chip means. It does not
//! alter target RGB, hue or saturation, and does not use the 33^3 LUT.
use crate::{
    mixing::Recipe,
    palette::{Paint, wet},
};
use arachne_core::color::{OkLab, linear_to_oklab, oklab_dist2};
use image::RgbImage;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
const FLOOR: f32 = 0.80;
pub const COUNT: usize = 8;
#[derive(Clone, Copy, Default)]
pub struct Plan {
    pub near: [Recipe; COUNT],
    pub reset: [Recipe; 2],
    pub exact: Recipe,
    pub partner: Recipe,
    pub fraction: f32,
    pub budget: f32,
}
pub type Plans = HashMap<[u8; 3], Plan>;

// A 3:1 tint need not obey the contrast limit for an alternating 2:2
// pattern. Bound RMS lightness and absolute span simultaneously. No pair
// may exceed the perceptual color limit, even at maximum accuracy.
pub fn allowed(p: &Paint, ids: [u8; 4]) -> bool {
    if p.ablate.is_none() {
        return (0..3).all(|i| (i + 1..4).all(|j| p.compatible[ids[i] as usize][ids[j] as usize]));
    }
    let labs = ids.map(|id| p.colors[id as usize].lab);
    let mean = labs.iter().map(|v| v[0]).sum::<f32>() * 0.25;
    let variance = labs.iter().map(|v| (v[0] - mean).powi(2)).sum::<f32>() * 0.25;
    if variance > p.light_span.powi(2) * 0.5 {
        return false;
    }
    for i in 0..3 {
        for j in i + 1..4 {
            if (labs[i][0] - labs[j][0]).abs() > 0.27
                || oklab_dist2(labs[i], labs[j]) > (0.16 + 0.26 * p.accuracy).powi(2)
            {
                return false;
            }
        }
    }
    true
}

fn mean(p: &Paint, ids: [u8; 4]) -> OkLab {
    let c = ids.map(|id| p.colors[id as usize].lin);
    linear_to_oklab(std::array::from_fn(|k| {
        (c[0][k] + c[1][k] + c[2][k] + c[3][k]) * 0.25
    }))
}
fn recipe(p: &Paint, mut ids: [u8; 4], lab: OkLab) -> Recipe {
    ids.sort_unstable();
    let penalty = ids
        .iter()
        .map(|&id| {
            let c = p.colors[id as usize];
            let contrast = 0.55 * (c.lab[0] - lab[0]).powi(2) + 0.45 * oklab_dist2(c.lab, lab);
            c.penalty + p.noise * contrast * 0.25
        })
        .sum::<f32>()
        * 0.25;
    Recipe { ids, lab, penalty }
}

// Concavity of cbrt gives L_OK <= (A+B) cbrt(mean(Q)), where
// Q=(A*L_lms+B*M_lms)/(A+B), A,B are the positive L_OK coefficients.
// We drop the negative S term. Sorted upper bounds exclude whole suffixes,
// never an eligible high-lightness mean. Only done once per palette.
fn catalog(p: &Paint) -> [Vec<Recipe>; 3] {
    let mut entries: Vec<_> = p
        .codes
        .iter()
        .map(|&id| {
            let [r, g, b] = p.colors[id as usize].lin;
            let l = 0.41222146 * r + 0.53633255 * g + 0.051445995 * b;
            let m = 0.2119035 * r + 0.6806995 * g + 0.10739696 * b;
            ((0.21045426 * l + 0.7936178 * m) / 1.0040721, id)
        })
        .collect();
    entries.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut lists: [Vec<Recipe>; 3] = Default::default();
    let need = 4. * (FLOOR / 1.0040721).powi(3) - 1e-5;
    for (i, &(a, u)) in entries.iter().enumerate() {
        if 4. * a < need {
            break;
        }
        for (j, &(b, v)) in entries.iter().enumerate().skip(i) {
            if a + 3. * b < need {
                break;
            }
            for (k, &(c, w)) in entries.iter().enumerate().skip(j) {
                if a + b + 2. * c < need {
                    break;
                }
                for &(d, x) in &entries[k..] {
                    if a + b + c + d < need {
                        break;
                    }
                    let ids = [u, v, w, x];
                    if !allowed(p, ids) {
                        continue;
                    }
                    let lab = mean(p, ids);
                    if lab[0] < FLOOR {
                        continue;
                    }
                    let r = recipe(p, ids, lab);
                    lists[0].push(r);
                    let turns = ids.iter().filter(|&&s| !wet(s) && s & 3 == 0).count();
                    for list in lists.iter_mut().skip(1).take(turns) {
                        list.push(r);
                    }
                }
            }
        }
    }
    for l in &mut lists {
        build(l, 0);
    }
    lists
}

// Balanced three-dimensional kd tree. All additional charges are
// nonnegative; squared distance to the split plane is a safe lower bound.
fn build(v: &mut [Recipe], axis: usize) {
    if v.len() < 2 {
        return;
    }
    let (a, _, b) = v.select_nth_unstable_by(v.len() / 2, |p, q| {
        p.lab[axis].total_cmp(&q.lab[axis]).then(p.ids.cmp(&q.ids))
    });
    build(a, (axis + 1) % 3);
    build(b, (axis + 1) % 3);
}
fn query<const K: usize>(tree: &[Recipe], target: OkLab, raw: bool) -> [Recipe; K] {
    fn visit<const K: usize>(
        tree: &[Recipe],
        t: OkLab,
        axis: usize,
        raw: bool,
        best: &mut [(f32, Recipe); K],
    ) {
        if tree.is_empty() {
            return;
        }
        let pivot = tree.len() / 2;
        let p = tree[pivot];
        let s = if raw {
            oklab_dist2(t, p.lab)
        } else {
            p.score(t)
        };
        if (s, p.ids) < (best[K - 1].0, best[K - 1].1.ids) {
            let mut i = K - 1;
            while i > 0 && (s, p.ids) < (best[i - 1].0, best[i - 1].1.ids) {
                best[i] = best[i - 1];
                i -= 1;
            }
            best[i] = (s, p);
        }
        let d = t[axis] - p.lab[axis];
        let (left, right) = (&tree[..pivot], &tree[pivot + 1..]);
        let (a, b) = if d < 0. { (left, right) } else { (right, left) };
        let next = (axis + 1) % 3;
        visit(a, t, next, raw, best);
        if d * d <= best[K - 1].0 {
            visit(b, t, next, raw, best);
        }
    }
    let mut best = [(f32::INFINITY, Recipe::default()); K];
    visit(tree, target, 0, raw, &mut best);
    best.map(|v| v.1)
}
// Minimize the expected per-group distortion plus distortion of the field
// mean, using the flat-field DC and anchor gains of the actual solver.
// In the local OKLab tangent, replacing b with r in a fraction x changes
// the objective by x*(F*(score(r)-score(b))-2*D*dot) + D*x²*|r-b|².
// The derivative at x=0 is minimized at target + D/F*(target-b).
// This is only a proposal. All accepted CDBS moves use linear-light means.
fn complement(tree: &[Recipe], t: OkLab, near: &[Recipe; COUNT], p: &Paint) -> (Recipe, f32) {
    let b = near[0];
    let ratio = crate::cdbs::GROUP_DC / crate::cdbs::fidelity(p);
    let projected = std::array::from_fn(|j| t[j] + ratio * (t[j] - b.lab[j]));
    let alternatives = query::<COUNT>(tree, projected, false);
    let mut best = (Recipe::default(), 0.);
    let mut gain = 0.;
    for &r in near.iter().chain(&alternatives) {
        let norm = oklab_dist2(r.lab, b.lab);
        if r.ids[0] == 0 || norm < 1e-10 {
            continue;
        }
        let dot = (0..3)
            .map(|j| (r.lab[j] - b.lab[j]) * (t[j] - b.lab[j]))
            .sum::<f32>();
        let descent = dot - 0.5 * (r.score(t) - b.score(t)) / ratio;
        let x = (descent / norm).clamp(0., 1.);
        let improvement = x * (2. * descent - x * norm);
        if improvement > gain {
            gain = improvement;
            best = (r, x);
        }
    }
    best
}
pub fn plans(p: &Paint, img: &RgbImage) -> Plans {
    let mut unique = HashSet::new();
    for px in img.pixels() {
        let rgb = px.0;
        if *rgb.iter().max().unwrap() >= 205 && *rgb.iter().min().unwrap() >= 128 {
            unique.insert(rgb);
        }
    }
    unique.retain(|&rgb| {
        let [l, a, b] = p.target(rgb);
        l >= 0.85 && a * a + b * b <= 0.1f32.powi(2)
    });
    if unique.is_empty() {
        return Plans::new();
    }
    let lists = catalog(p);
    unique
        .into_par_iter()
        .filter_map(|rgb| {
            let t = p.target(rgb);
            let exact = query::<1>(&lists[0], t, true)[0];
            // Certify the nearest hit even though the tree excludes L < FLOOR.
            // On a restricted dark-only palette fall back to the general search.
            if exact.ids[0] == 0 || oklab_dist2(exact.lab, t) > (t[0] - FLOOR).powi(2) {
                return None;
            }
            let near = query::<COUNT>(&lists[0], t, false);
            let reset = [
                query::<1>(&lists[1], t, false)[0],
                query::<1>(&lists[2], t, false)[0],
            ];
            // Price avoidable edge energy above the contrast required by the
            // cost-aware nearest feasible mixture. Variance and the spatial
            // kernels still price the entire residual, even inside this span.
            let (partner, fraction) = complement(&lists[0], t, &near, p);
            let span = |r: Recipe| {
                let l = r.ids.map(|id| p.colors[id as usize].lab[0]);
                l.iter().copied().fold(0., f32::max) - l.iter().copied().fold(1., f32::min)
            };
            let budget = span(near[0]).max(span(partner));
            Some((
                rgb,
                Plan {
                    near,
                    reset,
                    exact,
                    partner,
                    fraction,
                    budget,
                },
            ))
        })
        .collect()
}
