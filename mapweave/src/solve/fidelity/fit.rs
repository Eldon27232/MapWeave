//! Select a legal break in a monotone run, not necessarily at the last
//! possible pixel. Each proposal joins a prefix to the still-required
//! suffix. No physical column is restarted at a map boundary.
use super::{Chips, Column, Lab, Paint, Plan, Quality, blue, distance, wet};
use crate::reach::Range;
use arachne_core::color::linear_to_oklab;
use rayon::prelude::*;

fn loss(p: &Paint, q: Quality, ids: &[u8], t: Lab) -> f32 {
    let mut sum = [0.; 3];
    for &id in ids {
        let v = p.colors[id as usize].lin;
        for j in 0..3 {
            sum[j] += v[j]
        }
    }
    let lab = linear_to_oklab(sum.map(|v| v / ids.len() as f32));
    distance(t, lab) + q.charge(p, ids, lab)
}
struct Line<'a> {
    p: &'a Paint,
    quality: Quality,
    scale: usize,
    x: usize,
    groups: &'a mut [Chips],
    changed: &'a mut [bool],
    target: &'a [Lab],
}
impl Line<'_> {
    #[inline]
    fn slot(&self, z: usize) -> usize {
        z % self.scale * self.scale + self.x % self.scale
    }
    #[inline]
    fn at(&self, z: usize) -> u8 {
        self.groups[z / self.scale][self.slot(z)]
    }
    fn repair(&mut self, z: usize, reach: &[Range]) -> Result<usize, String> {
        let p = self.p;
        let n = self.scale;
        let k = n * n;
        let sign = self.at(z) & 3;
        let mut suffix = Range { lo: 0, hi: p.max_y };
        let mut choice = None;
        let mut best = f32::INFINITY;
        let limit = usize::from(p.max_y / 2).min(48);
        for row in (z.saturating_sub(limit)..=z).rev() {
            let slot = self.slot(row);
            let g = row / n;
            let mut ids = self.groups[g];
            let old = ids[slot];
            let before = loss(p, self.quality, &ids[..k], self.target[g]);
            let rank = blue::rank(self.x, row, 117) as f32 / 4294967296.;
            for &id in &p.codes {
                if !wet(id) && (id & 3 == sign || (row != z && id & 3 == 1)) {
                    continue;
                }
                let Some(next) = reach[row].step(id, p.max_y) else {
                    continue;
                };
                if next.lo > suffix.hi || next.hi < suffix.lo {
                    continue;
                }
                ids[slot] = id;
                let delta = loss(p, self.quality, &ids[..k], self.target[g]) - before;
                // A flat step restores no headroom; keep it as an escape
                // only when the cheap turn would spoil a saturated color.
                let flat = if !wet(id) && id & 3 == 1 { 4. } else { 1. };
                let value = delta * flat + rank * (0.10 * delta.abs() + 1e-10);
                if value < best {
                    best = value;
                    choice = Some((row, id))
                }
            }
            let Some(previous) = suffix.back(old, p.max_y) else {
                break;
            };
            suffix = previous;
        }
        let (row, id) = choice.ok_or_else(|| format!("无法满足高度限制：x={} z={z}", self.x))?;
        let slot = self.slot(row);
        self.groups[row / n][slot] = id;
        self.changed[row / n] = true;
        Ok(row)
    }
    fn fit(&mut self) -> Result<Column, String> {
        let h = self.groups.len() * self.scale;
        let all = Range {
            lo: 0,
            hi: self.p.max_y,
        };
        let mut reach = vec![all; h + 1];
        let mut ids = vec![0; h];
        for z in 0..h {
            if let Some(next) = reach[z].step(self.at(z), self.p.max_y) {
                ids[z] = self.at(z);
                reach[z + 1] = next;
            } else {
                let replace = self.repair(z, &reach)?;
                for j in replace..=z {
                    ids[j] = self.at(j);
                    reach[j + 1] = reach[j]
                        .step(ids[j], self.p.max_y)
                        .ok_or("高保真高度回溯失败")?;
                }
            }
        }
        Ok(super::super::heights(self.p, &ids))
    }
}
pub(super) fn columns(
    p: &Paint,
    q: Quality,
    s: usize,
    w: usize,
    map: &[Chips],
    labels: &[u32],
    plans: &[Plan],
) -> Result<(Vec<Column>, u64), String> {
    let h = map.len() / w;
    let mut cols = vec![Vec::new(); w * s];
    let changes = cols
        .par_chunks_mut(s)
        .enumerate()
        .map(|(x, output)| {
            let mut groups: Vec<_> = (0..h).map(|z| map[z * w + x]).collect();
            let target: Vec<_> = (0..h)
                .map(|z| plans[labels[z * w + x] as usize].lab)
                .collect();
            let mut changed = vec![false; h];
            for (j, col) in output.iter_mut().enumerate() {
                *col = Line {
                    p,
                    quality: q,
                    scale: s,
                    x: x * s + j,
                    groups: &mut groups,
                    changed: &mut changed,
                    target: &target,
                }
                .fit()?;
            }
            Ok::<u64, String>(changed.iter().filter(|&&f| f).count() as u64)
        })
        .try_reduce(|| 0u64, |a, b| Ok(a + b))?;
    Ok((cols, changes))
}
