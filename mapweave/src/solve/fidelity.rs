//! Full-resolution high-fidelity search for 2×2 and 3×3 map footprints.
use super::{Column, Paint, RgbImage};

#[derive(serde::Serialize, Debug, Default)]
pub struct FidelityReport {
    pub scale: usize,
    pub ultra: bool,
    pub unique_inputs: usize,
    pub recipes: usize,
    pub constrained_groups: u64,
    pub passes: usize,
}

use super::{blue, wet};
use arachne_core::color::{OkLab as Lab, oklab_dist2 as distance};
use rayon::prelude::*;
use recipe::Plan;

mod cloud;
mod fit;
#[cfg(test)]
mod floor;
mod multiscale;
mod order;
mod parity;
mod recipe;
#[cfg(test)]
mod tests;
mod transport;
type Chips = [u8; 9];

#[derive(Clone, Copy, Debug)]
struct Quality {
    grain: f32,
    extremes: f32,
    ultra: bool,
    flash: f32,
    chroma: f32,
}
impl Quality {
    fn new(p: &Paint, ultra: bool) -> Self {
        let a = 1. - p.accuracy;
        // Grain and isolated flashes get a soft cost rather than an
        // eligibility cutoff. Keep a small tie-breaker at accuracy 1.
        Self {
            grain: (0.009 * a * a + 0.00006) * if ultra { 0.045 } else { 1. },
            extremes: 0.065 * a,
            ultra,
            flash: if ultra { 0.0012 * a } else { 0. },
            chroma: if ultra { 0.45 } else { 0.28 },
        }
    }
    fn for_scale(p: &Paint, ultra: bool, scale: usize) -> Self {
        let mut q = Self::new(p, ultra);
        if ultra && scale == 2 {
            // A 2x2 footprint leaves less room to cancel an isolated
            // chromatic chip. Prefer a balanced palette at similar error.
            let a = 1. - p.accuracy;
            q.grain = (0.009 * a * a + 0.00006) * 0.019;
            q.flash = 0.00056 * a;
            q.chroma = 4.5;
        }
        q
    }
    #[inline(always)]
    fn charge(self, p: &Paint, ids: &[u8], mean: Lab) -> f32 {
        let mut cost = 0.;
        let mut rough = 0.;
        let mut lo = 1f32;
        let mut hi = 0f32;
        for &id in ids {
            let c = &p.colors[id as usize];
            let d: Lab = std::array::from_fn(|i| c.lab[i] - mean[i]);
            cost += c.penalty;
            rough += d[0] * d[0] + self.chroma * (d[1] * d[1] + d[2] * d[2]);
            lo = lo.min(c.lab[0]);
            hi = hi.max(c.lab[0]);
        }
        (cost + self.grain * rough) / ids.len() as f32
            + self.extremes * (hi - lo - 0.35).max(0.).powi(2)
            + self.flash * (hi - lo - 0.14).max(0.).powi(2)
    }
}
// Pick one complete recipe, then vary orientation without changing
// its linear-light mean. order::arrange refines this initial permutation.
fn spread(c: Chips, x: usize, z: usize, s: usize) -> Chips {
    const ORDER: [[usize; 9]; 2] = [[0, 2, 3, 1, 0, 0, 0, 0, 0], [0, 7, 3, 5, 2, 8, 4, 6, 1]];
    let v = blue::rank(x, z, 1461);
    let mut out = [0; 9];
    for j in 0..s {
        for i in 0..s {
            let (u, w) = if v & 1 == 0 { (i, j) } else { (j, i) };
            let a = if v & 2 == 0 { u } else { s - 1 - u };
            let b = if v & 4 == 0 { w } else { s - 1 - w };
            let k = ORDER[s - 2][b * s + a];
            out[j * s + i] = c[if v & 8 == 0 { k } else { s * s - 1 - k }];
        }
    }
    out
}
fn dictionary(img: &RgbImage) -> (Vec<[u8; 3]>, Vec<u32>) {
    let mut keys = Vec::new();
    // Stable insertion order, independent of HashMap's random seed.
    let mut memo = std::collections::HashMap::new();
    let labels = img
        .pixels()
        .map(|rgb| {
            *memo.entry(rgb.0).or_insert_with(|| {
                keys.push(rgb.0);
                keys.len() as u32 - 1
            })
        })
        .collect();
    (keys, labels)
}
pub fn fidelity(
    p: &Paint,
    img: &RgbImage,
    scale: usize,
    ultra: bool,
) -> Result<(Vec<Column>, FidelityReport), String> {
    if !(2..=3).contains(&scale) || img.width() == 0 || img.height() == 0 {
        return Err("高保真求解要求非空图像与 1:4 或 1:9 模式".into());
    }
    let q = Quality::for_scale(p, ultra, scale);
    let width = img.width() as usize;
    let (keys, labels) = dictionary(img);
    eprintln!(
        "fidelity | {} unique inputs, {} colors",
        keys.len(),
        p.codes.len()
    );
    let (mut plans, recipes) = recipe::plan(p, q, &keys, scale)?;
    eprintln!("fidelity | indexed {recipes} recipes");
    let selected = ultra.then(|| multiscale::select(p, &plans, &labels, &keys, width, scale));
    drop(keys);
    let passes = if ultra { 2 } else { 1 };
    eprintln!("fidelity | {passes} texture passes");
    let limit = width + labels.len();
    let mut map = vec![[0; 9]; limit + width];
    map[width..limit]
        .par_iter_mut()
        .zip(&labels)
        .enumerate()
        .for_each(|(i, (dst, &k))| {
            let plan = &plans[k as usize];
            let (x, z) = (i % width, i / width);
            let ink = if let Some(picks) = &selected {
                plan.arms[picks[i] as usize].ink
            } else {
                let r = blue::rank(x, z, 583);
                plan.choices[plan.cuts.partition_point(|&cut| r >= cut)]
            };
            *dst = spread(ink, x, z, scale);
        });
    drop(selected);
    if ultra {
        for plan in &mut plans {
            plan.arms = Box::default();
        }
        transport::assign(p, scale, &mut map[width..limit], &labels, &plans, width);
    }
    order::arrange(p, scale, &mut map, &labels, &plans, width, passes, ultra);
    if ultra {
        parity::cancel(p, scale, &mut map[width..limit], &labels, &plans, width);
    }
    eprintln!("fidelity | fitting feasible columns");
    let (cols, constrained_groups) =
        fit::columns(p, q, scale, width, &map[width..limit], &labels, &plans)?;
    Ok((
        cols,
        FidelityReport {
            scale,
            ultra,
            unique_inputs: plans.len(),
            recipes,
            constrained_groups,
            passes,
        },
    ))
}
