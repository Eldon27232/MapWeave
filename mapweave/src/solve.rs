//! Height constrained quantization. A reachable set is an integer interval:
//! after a rise from [a,b] it is [a+1,H], after a fall [0,b-1].
//! This permits cliffs, with no arbitrary +/-1 restriction or height clipping.
use crate::{
    blue,
    mixing::{Recipe, Table},
    palette::*,
    reach::Range,
};
use arachne_core::{
    color::OkLab,
    palette::Tone,
    staircase::{HeightMode, capped_heights, column_heights},
};
use image::RgbImage;
use rayon::prelude::*;

#[derive(Clone, Copy, Default, Debug)]
pub struct Cell {
    pub code: u8,
    pub y: u16,
}
pub type Column = Vec<Cell>;

mod fidelity;
pub use fidelity::{FidelityReport, fidelity};

const BEAM: usize = 4;
#[derive(Clone, Copy, Default)]
struct Node {
    ends: [Range; 2],
    cost: f32,
    ids: [u8; 4],
    prev: u8,
}
const EMPTY: Node = Node {
    cost: f32::INFINITY,
    ends: [Range { lo: 0, hi: 0 }; 2],
    ids: [0; 4],
    prev: 0,
};
#[inline(always)]
fn push(next: &mut [Node; BEAM], v: Node) {
    if v.cost >= next[BEAM - 1].cost {
        return;
    }
    let mut end = BEAM - 1;
    for (i, n) in next.iter().enumerate() {
        if !n.cost.is_finite() {
            end = i;
            break;
        }
        if n.ends == v.ends {
            if n.cost <= v.cost {
                return;
            }
            end = i;
            break;
        }
    }
    while end > 0 && next[end - 1].cost > v.cost {
        next[end] = next[end - 1];
        end -= 1;
    }
    next[end] = v;
}

// Distinct permutations of a sorted multiset, including all rotations,
// reflections and diagonal assignments. No channel has a designated corner.
#[inline]
pub(crate) fn advance(ids: &mut [u8; 4]) -> bool {
    let i = if ids[2] < ids[3] {
        2
    } else if ids[1] < ids[2] {
        1
    } else if ids[0] < ids[1] {
        0
    } else {
        return false;
    };
    let j = if ids[3] > ids[i] {
        3
    } else if ids[2] > ids[i] {
        2
    } else {
        1
    };
    ids.swap(i, j);
    if i < 2 {
        ids.swap(i + 1, 3);
    }
    true
}

#[derive(Clone, Copy)]
struct Choice {
    r: Recipe,
    score: f32,
}
const NONE: Choice = Choice {
    r: Recipe {
        ids: [0; 4],
        lab: [0.; 3],
        penalty: 0.,
    },
    score: f32::INFINITY,
};
fn singles(p: &Paint, lab: OkLab) -> [Choice; 4] {
    let mut v = [NONE; 4];
    for &id in &p.codes {
        let i = if wet(id) { 3 } else { (id & 3) as usize };
        let r = Recipe::single(p, id);
        let score = r.score(lab);
        if score < v[i].score {
            v[i] = Choice { r, score };
        }
    }
    v
}
fn options(p: &Paint, t: Option<&Table>, rgb: [u8; 3]) -> [Choice; 10] {
    let lab = p.target(rgb);
    let mut opts = [NONE; 10];
    let s = singles(p, lab);
    opts[4..8].copy_from_slice(&s);
    let high = t.and_then(|t| t.highlights.get(&rgb));
    if let Some(table) = t {
        let lists = if let Some(h) = high {
            [&h.near[..], &[]]
        } else {
            table.neighbors(rgb).map(|entries| &entries[..])
        };
        // Add the fine voxel and its closest neighbor to the same
        // cost-aware shortlist. Re-evaluate the real four-chip mean;
        // the low-grain tie preference belongs to the index only.
        let mut extra = [Recipe::default(); 2];
        if p.adaptive && high.is_none() {
            let ids = table.quads(p).detail(lab, 0);
            for (slot, recipe) in extra.iter_mut().zip(ids.into_iter().filter(|v| v[0] != 0)) {
                *slot = Recipe::mix(p, recipe);
            }
        }
        for rs in lists.into_iter().chain([&extra[..]]) {
            for &r in rs {
                if r.ids[0] == 0 {
                    break;
                }
                if r.ids[0] == r.ids[3] {
                    continue;
                }
                let score = r.score(lab);
                if score >= opts[3].score || opts[..4].iter().any(|v| v.r.ids == r.ids) {
                    continue;
                }
                let mut i = 3;
                while i > 0 && score < opts[i - 1].score {
                    opts[i] = opts[i - 1];
                    i -= 1;
                }
                opts[i] = Choice { r, score };
            }
        }
    }
    // Long, very bright or very dark plateaus need a reversal. Offer one
    // reversal per pair of columns, or two if both columns hit the limit.
    // Keeping the other chips avoids a full 2x2 flash of the opposite tone.
    if let Some(h) = high {
        for (slot, r) in opts[8..].iter_mut().zip(h.reset) {
            if r.ids[0] != 0 {
                *slot = Choice {
                    r,
                    score: r.score(lab),
                };
            }
        }
    } else if t.is_some() && s[0].score.is_finite() && s[2].score.is_finite() {
        let strongest = if s[0].score < s[2].score { 0 } else { 2 };
        let mut ids = if opts[0].score < s[strongest].score {
            opts[0].r.ids
        } else {
            s[strongest].r.ids
        };
        if ids
            .iter()
            .all(|&id| !wet(id) && (id & 3) as usize != 2 - strongest)
        {
            ids.sort_unstable_by_key(|&id| (id & 3) as usize != strongest);
            for j in 0..2 {
                ids[j] = s[2 - strongest].r.ids[0];
                let mut r = Recipe::mix(p, ids);
                if !r.penalty.is_finite() {
                    let mut bridge = [s[1].r.ids[0]; 4];
                    bridge[..=j].fill(s[2 - strongest].r.ids[0]);
                    r = Recipe::mix(p, bridge);
                }
                opts[8 + j] = Choice {
                    r,
                    score: r.score(lab),
                };
            }
        }
    }
    // Include the best solid per slope class even if the shortlist is full.
    // A neutral solid (or a fitting wet column) is always reachable.
    for i in 4..opts.len() {
        let mut j = i;
        while j > 0 && opts[j].score < opts[j - 1].score {
            opts.swap(j, j - 1);
            j -= 1;
        }
    }
    opts
}

#[inline]
fn blue_slots(x: usize, z: usize) -> [usize; 4] {
    let mut slots = [0, 1, 2, 3];
    let ranks: [u32; 4] =
        std::array::from_fn(|i| blue::rank(2 * x + i % 2, 2 * z + i / 2, 0x7c42a799));
    slots.sort_unstable_by_key(|&i| ranks[i]);
    slots
}

// Stochastic rounding between two attainable mixtures in OKLab. A candidate
// gets probability t only when its segment projection improves the expected
// color at its actual extra cost. Select entire palettes, never RGB channels.
fn seed(choices: &mut [Choice; 10], target: OkLab, x: usize, z: usize) {
    let first = choices[0].r;
    let mut win = 0;
    let mut gain = 0.;
    let mut probability = 0.;
    for (i, opt) in choices.iter().enumerate().skip(1) {
        if !opt.score.is_finite() {
            break;
        }
        let mut norm = 0.;
        let mut dot = 0.;
        for j in 0..3 {
            let v = opt.r.lab[j] - first.lab[j];
            norm += v * v;
            dot += v * (target[j] - first.lab[j]);
        }
        if norm < 1e-10 {
            continue;
        }
        let t = ((dot - 0.5 * (opt.r.penalty - first.penalty)) / norm).clamp(0., 1.);
        if t * t * norm > gain {
            win = i;
            probability = t;
            gain = t * t * norm;
        }
    }
    if win != 0 && (blue::rank(x, z, 0x4bcfd891) as f64) < probability as f64 * 4294967296. {
        choices[win].score = choices[0].score;
        choices[..=win].rotate_right(1);
    }
}
fn search(p: &Paint, img: &RgbImage, x: usize, t: Option<&Table>) -> Vec<[u8; 4]> {
    let mut prev = [EMPTY; BEAM];
    prev[0] = Node {
        ends: [Range { lo: 0, hi: p.max_y }; 2],
        ..Node::default()
    };
    let mut history = Vec::with_capacity(img.height() as usize);
    let mut last = None;
    let mut cached = [NONE; 10];
    let two = t.is_some();
    for z in 0..img.height() as usize {
        let rgb = img.get_pixel(x as u32, z as u32).0;
        if last != Some(rgb) {
            cached = options(p, t, rgb);
            last = Some(rgb);
        }
        let mut next = [EMPTY; BEAM];
        let mut choices = cached;
        let slots = if two {
            if let Some(h) = t.and_then(|t| t.highlights.get(&rgb)) {
                if (blue::rank(x, z, 0x4bcfd891) as f64) < h.fraction as f64 * 4294967296. {
                    // Preserve the best fallback and both reversals. A
                    // four-chip partner may be outside the ordinary top K.
                    let k = choices
                        .iter()
                        .position(|c| c.r.ids == h.partner.ids)
                        .or_else(|| {
                            choices.iter().rposition(|c| {
                                c.r.ids[0] != c.r.ids[3]
                                    && !h.reset.iter().any(|r| r.ids == c.r.ids)
                            })
                        })
                        .unwrap_or(0);
                    if k > 0 {
                        choices[k] = Choice {
                            r: h.partner,
                            score: choices[0].score,
                        };
                        choices[..=k].rotate_right(1);
                    }
                }
            } else {
                seed(&mut choices, p.target(rgb), x, z);
            }
            blue_slots(x, z)
        } else {
            [0, 1, 2, 3]
        };
        // A beam of cheap neutral plateaus can evict every reversal when
        // the contrast bound rules out a direct dark/light mix. Preserve
        // a path to the opposite half of the range in both columns. A mere
        // two steps of headroom can keep selecting the same neutral shelf.
        // Bright + level mixtures also spend elevation. On long high-key
        // runs preserve a reversal even if a level fallback is cheaper
        // for the current row. Consider all four tones, not just id[0].
        let rising = t.is_some_and(|t| t.highlights.contains_key(&rgb))
            && choices[0].r.ids.iter().all(|&id| !wet(id) && id & 3 != 0)
            && choices[0].r.ids.iter().any(|&id| id & 3 == 2);
        let trend = if rising { 2 } else { choices[0].r.ids[0] & 3 };
        let pressure = two
            && p.max_y >= 3
            && trend != 1
            && (rising || choices[0].r.ids.iter().all(|&a| !wet(a) && a & 3 == trend))
            && prev[0].ends.iter().any(|r| {
                if trend == 2 {
                    r.lo + 4 > p.max_y
                } else {
                    r.hi < 4
                }
            });
        let mut escape = EMPTY;
        for choice in choices {
            if choice.score >= next[BEAM - 1].cost && (!pressure || choice.score >= escape.cost) {
                break;
            }
            // Try the void-and-cluster assignment first. All distinct
            // permutations remain available to the height beam.
            let mut chips = choice.r.ids;
            let mut indices = [0, 1, 2, 3];
            if chips[0] != chips[3] {
                indices.sort_unstable_by(|&i, &j| {
                    p.colors[chips[i] as usize].lab[0]
                        .total_cmp(&p.colors[chips[j] as usize].lab[0])
                });
            }
            let base = choice.score;
            loop {
                let mut ids = [0; 4];
                for k in 0..4 {
                    ids[slots[k]] = chips[indices[k]];
                }
                for (i, n) in prev.iter().enumerate() {
                    if base + n.cost >= next[BEAM - 1].cost
                        && (!pressure || base + n.cost >= escape.cost)
                    {
                        break;
                    }
                    let Some(a) = n.ends[0].step(ids[0], p.max_y) else {
                        continue;
                    };
                    let mut ends = [a, n.ends[1]];
                    if two {
                        let Some(b) = n.ends[1].step(ids[1], p.max_y) else {
                            continue;
                        };
                        let Some(c) = a.step(ids[2], p.max_y) else {
                            continue;
                        };
                        let Some(d) = b.step(ids[3], p.max_y) else {
                            continue;
                        };
                        ends = [c, d];
                    }
                    let node = Node {
                        ends,
                        cost: base + n.cost,
                        ids,
                        prev: i as u8,
                    };
                    if pressure
                        && node.cost < escape.cost
                        && ends.iter().all(|r| {
                            if trend == 2 {
                                r.lo <= p.max_y / 2
                            } else {
                                r.hi >= p.max_y.div_ceil(2)
                            }
                        })
                    {
                        escape = node;
                    }
                    push(&mut next, node);
                }
                if !two || !advance(&mut chips) {
                    break;
                }
            }
        }
        if escape.cost.is_finite() && next.iter().all(|n| n.ends != escape.ends) {
            next[BEAM - 1] = escape;
        }
        let min = next[0].cost;
        assert!(min.is_finite(), "No feasible recipe at {x},{z}");
        history.push(next.map(|n| (n.ids, n.prev)));
        for n in &mut next {
            n.cost -= min;
        }
        prev = next;
    }
    let mut idx = 0;
    let mut path = vec![[0; 4]; history.len()];
    for z in (0..history.len()).rev() {
        let (ids, from) = history[z][idx];
        path[z] = ids;
        idx = from as usize;
    }
    path
}

pub(crate) fn heights(p: &Paint, ids: &[u8]) -> Column {
    let mut out = vec![Cell::default(); ids.len() + 1];
    out[0].code = p.reference;
    for (c, &id) in out[1..].iter_mut().zip(ids) {
        c.code = id;
    }
    if ids.iter().any(|&c| wet(c)) {
        let mut states = vec![Range { lo: 0, hi: p.max_y }];
        for &id in ids {
            states.push(states.last().unwrap().step(id, p.max_y).unwrap());
        }
        out[ids.len()].y = states[ids.len()].lo;
        for i in (0..ids.len()).rev() {
            let h = out[i + 1].y;
            let goal = if wet(ids[i]) {
                h
            } else {
                match ids[i] & 3 {
                    0 => h + 1,
                    1 => h,
                    _ => h - 1,
                }
            };
            out[i].y = goal.clamp(states[i].lo, states[i].hi);
        }
    } else {
        let tones: Vec<_> = ids
            .iter()
            .map(|id| [Tone::Dark, Tone::Normal, Tone::Light][(id & 3) as usize])
            .collect();
        let ys = column_heights(&tones, HeightMode::Stepped { cliff_cap: None });
        for (cell, y) in out.iter_mut().zip(ys) {
            cell.y = y as u16;
        }
    }
    out
}

// For dry 1:1 the entire height DP is available in Arachne in O(H * rows).
fn dry_one(p: &Paint, img: &RgbImage, x: usize) -> Column {
    let choices: Vec<_> = (0..img.height())
        .map(|z| singles(p, p.target(img.get_pixel(x as u32, z).0)))
        .collect();
    let costs: Vec<_> = choices
        .iter()
        .map(|a| std::array::from_fn(|i| a[i].score.is_finite().then_some(a[i].score)))
        .collect();
    let (_, tones, _) = capped_heights(&costs, None, p.max_y as u32).unwrap();
    let ids: Vec<_> = tones
        .iter()
        .enumerate()
        .map(|(i, t)| choices[i][t.mapdat_offset() as usize].r.ids[0])
        .collect();
    heights(p, &ids)
}

pub fn solve(p: &Paint, img: &RgbImage, t: Option<&Table>) -> Vec<Column> {
    let scale = if t.is_some() { 2 } else { 1 };
    if let Some(table) = t.filter(|_| p.adaptive) {
        table.quads(p);
    }
    let mut cols = vec![Vec::new(); img.width() as usize * scale];
    let dry = p.material[WATER as usize] == 0;
    const STRIP: usize = 2;
    cols.par_chunks_mut(STRIP * scale)
        .enumerate()
        .for_each(|(i, strip)| {
            for x in 0..strip.len() / scale {
                let col = i * STRIP + x;
                if scale == 1 && dry {
                    strip[x] = dry_one(p, img, col);
                    continue;
                }
                let path = search(p, img, col, t);
                for dx in 0..scale {
                    let mut ids = Vec::with_capacity(path.len() * scale);
                    for r in &path {
                        ids.push(r[dx]);
                        if scale == 2 {
                            ids.push(r[dx + 2]);
                        }
                    }
                    strip[x * scale + dx] = heights(p, &ids);
                }
            }
        });
    cols
}

#[test]
fn permutations_and_interval_bounds() {
    for (mut ids, expected) in [
        ([1, 2, 3, 4], 24),
        ([1, 1, 2, 2], 6),
        ([1, 1, 1, 2], 4),
        ([2; 4], 1),
    ] {
        let mut n = 1;
        while advance(&mut ids) {
            n += 1;
        }
        assert_eq!(n, expected);
    }
    let r = Range { lo: 0, hi: 2 };
    let top = r.step(6, 2).unwrap().step(6, 2).unwrap();
    assert_eq!(top, Range { lo: 2, hi: 2 });
    assert!(top.step(6, 2).is_none());
    assert_eq!(top.step(4, 2).unwrap().lo, 0);
}
