//! Search in linear-light pair space. Each lattice cell stores distinct
//! unordered multisets. Their placements remain open until height solving.
use crate::{gpu, nearest, palette::*};
use arachne_core::color::*;
use rayon::prelude::*;
mod detail;

const SIDE: usize = 33;
// Preserve headroom in the residual-directed query, not the output gamut.
// Otherwise the ray for a clipped channel (especially a warm red) stalls
// at the source color even when its neighborhood still lacks that channel.
const EXT: usize = SIDE + 4;
const K: usize = 8;
#[derive(Default, Clone, Copy)]
pub struct Recipe {
    pub ids: [u8; 4],
    pub lab: OkLab,
    pub penalty: f32,
}
impl Recipe {
    pub fn single(p: &Paint, id: u8) -> Self {
        let c = p.colors[id as usize];
        Self {
            ids: [id; 4],
            lab: c.lab,
            penalty: c.penalty,
        }
    }
    pub fn mix(p: &Paint, mut ids: [u8; 4]) -> Self {
        for i in 0..3 {
            for j in i + 1..4 {
                if !p.compatible[ids[i] as usize][ids[j] as usize] {
                    return Self {
                        ids,
                        lab: [0.; 3],
                        penalty: f32::INFINITY,
                    };
                }
            }
        }
        ids.sort_unstable();
        let cs = ids.map(|id| p.colors[id as usize]);
        let mean = |f: fn(Color) -> LinRgb| {
            std::array::from_fn(|j| (f(cs[0])[j] + f(cs[1])[j] + f(cs[2])[j] + f(cs[3])[j]) * 0.25)
        };
        let lin = mean(|c| c.lin);
        let lab = linear_to_oklab(lin);
        let center = mean(|c| c.lab);
        let penalty = cs
            .iter()
            .map(|c| c.penalty + p.noise * contrast(c.lab, center))
            .sum::<f32>()
            * 0.25;
        Self { ids, lab, penalty }
    }
    #[inline]
    pub fn score(&self, lab: OkLab) -> f32 {
        oklab_dist2(self.lab, lab) + self.penalty
    }
}
fn contrast(a: OkLab, b: OkLab) -> f32 {
    let [l, u, v] = std::array::from_fn(|i| a[i] - b[i]);
    l * l + 0.45 * (u * u + v * v)
}
pub struct Table {
    pub highlights: crate::highlights::Plans,
    quads: std::sync::OnceLock<QuadIndex>,
    recipes: Vec<[Recipe; K]>,
    nearest: Vec<[u8; 8]>,
    pair_ids: Vec<[[u8; 2]; 8]>,
    inverse: Vec<usize>,
    pub backend: &'static str,
}

fn grid(i: usize) -> [u8; 3] {
    [i / (SIDE * SIDE), i / SIDE % SIDE, i % SIDE].map(|v| (v * 8).min(255) as u8)
}
#[inline]
fn index([r, g, b]: [usize; 3]) -> usize {
    (r * SIDE + g) * SIDE + b
}
#[inline]
fn key(rgb: [u8; 3]) -> usize {
    index(rgb.map(|v| (v as usize + 4) / 8))
}

struct Pair {
    ids: [u8; 2],
    lin: LinRgb,
}
impl Table {
    // Build the four-chip gamut once for both the height beam and the
    // spatial optimizer. Neither the fast path nor 1:1 needs this index.
    pub fn quads(&self, p: &Paint) -> &QuadIndex {
        self.quads.get_or_init(|| quad_index(p))
    }
    pub fn build(p: &Paint, backend: &str) -> Result<Self, String> {
        let mut pairs = Vec::new();
        let mut points = Vec::new();
        for (i, &id) in p.codes.iter().enumerate() {
            for &jd in &p.codes[i..] {
                if !p.compatible[id as usize][jd as usize] {
                    continue;
                }
                let a = p.colors[id as usize];
                let b = p.colors[jd as usize];
                let lin = std::array::from_fn(|j| (a.lin[j] + b.lin[j]) * 0.5);
                let [l, x, y] = linear_to_oklab(lin);
                points.push([
                    l,
                    x,
                    y,
                    (a.penalty + b.penalty) * 0.5 + p.noise * contrast(a.lab, b.lab) * 0.25,
                ]);
                pairs.push(Pair { ids: [id, jd], lin });
            }
        }
        let queries: Vec<_> = (0..SIDE.pow(3))
            .map(|i| {
                let [l, x, y] = p.target(grid(i));
                [l, x, y, 0.]
            })
            .collect();
        let (hits, backend) = if backend == "cpu" {
            (nearest::cpu(&points, &queries), "cpu")
        } else {
            match gpu::nearest(&points, &queries) {
                Ok(h) => (h, "vulkan"),
                Err(e) if backend == "auto" => {
                    eprintln!("Vulkan unavailable ({e}), using CPU");
                    (nearest::cpu(&points, &queries), "cpu")
                }
                Err(e) => return Err(e),
            }
        };
        // Small inverse table is sufficient here: residuals only address the
        // 33^3 index. The final score never uses quantized linear RGB.
        let inv: Vec<_> = (0..=16384)
            .map(|i| (linear_channel_to_srgb(i as f32 / 16384.) as usize + 4) / 8)
            .collect();
        let (recipes, nearest) = (0..queries.len())
            .into_par_iter()
            .map(|i| {
                let rgb = grid(i);
                let lin = rgb.map(|v| p.lin[v as usize]);
                let [l, a, b, _] = queries[i];
                let lab = [l, a, b];
                let mut scores = [f32::INFINITY; K];
                let mut best = [Recipe::default(); K];
                let mut consider = |r: Recipe| {
                    let s = r.score(lab);
                    if s >= scores[K - 1] || best.iter().any(|v| v.ids == r.ids) {
                        return;
                    }
                    let mut k = K - 1;
                    while k > 0 && scores[k - 1] > s {
                        scores[k] = scores[k - 1];
                        best[k] = best[k - 1];
                        k -= 1;
                    }
                    scores[k] = s;
                    best[k] = r;
                };
                let mut complete = |first: &Pair| {
                    let cell = index(std::array::from_fn(|j| {
                        inv[((2. * lin[j] - first.lin[j]).clamp(0., 1.) * 16384. + 0.5) as usize]
                    }));
                    let [a, b] = first.ids;
                    for &idx in &hits[cell] {
                        if idx == u32::MAX {
                            break;
                        }
                        let [c, d] = pairs[idx as usize].ids;
                        consider(Recipe::mix(p, [a, b, c, d]));
                    }
                    consider(Recipe::mix(p, [a, b, a, b]));
                };
                for &idx in &hits[i] {
                    if idx == u32::MAX {
                        break;
                    }
                    complete(&pairs[idx as usize]);
                }
                // Also start from the nearest individual colors. This covers
                // low-contrast 3:1 solutions and configurations near gamut edges.
                let mut singles = [(f32::INFINITY, 0u8); 8];
                for &id in &p.codes {
                    let s = Recipe::single(p, id).score(lab);
                    if s < singles[7].0 {
                        let mut k = 7;
                        while k > 0 && s < singles[k - 1].0 {
                            singles[k] = singles[k - 1];
                            k -= 1;
                        }
                        singles[k] = (s, id);
                    }
                }
                for (_, id) in singles {
                    if id == 0 {
                        break;
                    }
                    complete(&Pair {
                        ids: [id; 2],
                        lin: p.colors[id as usize].lin,
                    });
                }
                // One additional Yliluoma-style pass optimizes the fourth
                // component conditional on the other three of the current winner.
                let top = best[0].ids;
                let mut winner = best[0];
                let mut min = winner.score(lab);
                for j in 0..4 {
                    if j > 0 && top[j - 1] == top[j] {
                        continue;
                    }
                    for &id in &p.codes {
                        let mut ids = top;
                        ids[j] = id;
                        let r = Recipe::mix(p, ids);
                        let s = r.score(lab);
                        if s < min {
                            min = s;
                            winner = r;
                        }
                    }
                }
                if winner.ids != top {
                    if let Some(k) = best.iter().position(|r| r.ids == winner.ids) {
                        best.swap(0, k)
                    } else {
                        best.rotate_right(1);
                        best[0] = winner;
                    }
                }
                (best, singles.map(|v| v.1))
            })
            .unzip();
        let pair_ids = hits
            .iter()
            .map(|h| h.map(|j| pairs.get(j as usize).map_or([0; 2], |p| p.ids)))
            .collect();
        Ok(Self {
            highlights: Default::default(),
            quads: Default::default(),
            recipes,
            nearest,
            pair_ids,
            inverse: inv,
            backend,
        })
    }
    #[inline]
    pub fn local(&self, rgb: [u8; 3]) -> [u8; 8] {
        self.nearest[key(rgb)]
    }
    #[inline]
    pub fn residual(&self, lin: LinRgb) -> [u8; 8] {
        self.nearest[index(lin.map(|c| self.inverse[(c.clamp(0., 1.) * 16384. + 0.5) as usize]))]
    }
    #[inline]
    pub fn completion(&self, lin: LinRgb) -> &[[u8; 2]; 8] {
        &self.pair_ids[index(lin.map(|c| self.inverse[(c.clamp(0., 1.) * 16384. + 0.5) as usize]))]
    }
    #[inline]
    pub fn address(&self, lin: LinRgb) -> usize {
        let [a, b, c] = lin.map(|v| {
            if v > 1. {
                SIDE - 1 + (((v - 1.) * 8.).round() as usize).min(4)
            } else {
                self.inverse[(v.max(0.) * 16384. + 0.5) as usize]
            }
        });
        (a * EXT + b) * EXT + c
    }
    // Rerank at the exact input color. The second lattice vertex is chosen
    // across the nearest cell face, so the output is not fixed to 5-bit RGB.
    #[inline]
    pub fn neighbors(&self, rgb: [u8; 3]) -> [&[Recipe; K]; 2] {
        let a = key(rgb);
        let mut delta = 0;
        let mut step = 0;
        for (v, stride) in rgb.into_iter().zip([SIDE * SIDE, SIDE, 1]) {
            let d = (v as i32 + 4) % 8 - 4;
            if d.abs() > delta {
                delta = d.abs();
                step = d.signum() * stride as i32;
            }
        }
        [&self.recipes[a], &self.recipes[(a as i32 + step) as usize]]
    }
}

// Apply the same two knees to the four internal edges and to neighboring
// residuals in CDBS. Charge excess edge energy after the second knee.
// Missing neighbors are represented by NaN and have zero contribution.
#[inline(always)]
pub fn excess(a: f32, b: f32, knee: f32) -> f32 {
    let d = (a - b).abs();
    (d - knee).max(0.).powi(2) + 4. * (d * d - 0.14 * 0.14).max(0.)
}

// High quality only. Project the *jointly compatible* four-color gamut
// once. Unlike pairing the two nearest pairs, this retains colors whose
// two individually suboptimal halves are a good match together.
pub struct QuadIndex {
    pub grid: Vec<[[u8; 4]; 8]>,
    detail: Option<detail::Detail>,
}
impl QuadIndex {
    #[inline]
    pub fn detail(&self, lab: OkLab, pass: usize) -> [[u8; 4]; 2] {
        self.detail
            .as_ref()
            .map_or([[0; 4]; 2], |d| d.neighbors(lab, pass))
    }
}
pub fn quad_index(p: &Paint) -> QuadIndex {
    quad_index_traced(p, |_| {})
}
pub(crate) fn quad_index_traced(p: &Paint, retained: impl FnOnce(&[Recipe])) -> QuadIndex {
    let detail = p.ablate.is_none().then(detail::Detail::new);
    let coarse = detail::Coarse::new();
    let colors = &p.colors;
    let ok = |a: u8, b: u8| p.diagonal[a as usize][b as usize];
    let mut edges = vec![[f32::INFINITY; 256]; 256];
    if p.ablate.is_some() {
        for &a in &p.codes {
            for &b in &p.codes {
                let (u, v) = (a as usize, b as usize);
                if p.compatible[u][v] {
                    edges[u][v] = excess(
                        colors[u].lab[0],
                        colors[v].lab[0],
                        p.light_span * std::f32::consts::FRAC_1_SQRT_2,
                    );
                }
            }
        }
    }
    let edge = |a: u8, b: u8| edges[a as usize][b as usize];
    let project = |ids: [u8; 4]| -> Option<Recipe> {
        let cs = ids.map(|id| colors[id as usize]);
        // In adaptive mode edge and diagonal bounds are identical; the
        // clique test already establishes that all permutations are legal.
        let penalty = if p.ablate.is_some() {
            let [a, b, c, d] = ids;
            let ab = edge(a, b) + edge(c, d);
            let ac = edge(a, c) + edge(b, d);
            let ad = edge(a, d) + edge(b, c);
            let sides = (ab + ac).min(ab + ad).min(ac + ad);
            if !sides.is_finite() {
                return None;
            }
            sides / 64.
        } else {
            0.
        };
        let mean = std::array::from_fn(|h| {
            (cs[0].lin[h] + cs[1].lin[h] + cs[2].lin[h] + cs[3].lin[h]) * 0.25
        });
        let lab = linear_to_oklab(mean);
        let penalty = if p.ablate.is_some() {
            cs.iter()
                .map(|v| v.penalty + 0.25 * p.noise * contrast(v.lab, lab))
                .sum::<f32>()
                * 0.25
                + penalty
        } else {
            cs.iter().map(|v| v.penalty).sum::<f32>() * 0.25
        };
        Some(Recipe { ids, lab, penalty })
    };
    p.codes.par_iter().enumerate().for_each(|(i, &a)| {
        let adj: Vec<_> = p.codes[i..].iter().copied().filter(|&v| ok(a, v)).collect();
        for (j, &b) in adj.iter().enumerate() {
            let joint: Vec<_> = adj[j..].iter().copied().filter(|&v| ok(b, v)).collect();
            for (k, &c) in joint.iter().enumerate() {
                for &d in &joint[k..] {
                    if !ok(c, d) {
                        continue;
                    }
                    let ids = [a, b, c, d];
                    let Some(r) = project(ids) else {
                        continue;
                    };
                    coarse.offer(ids, r.lab, r.penalty);
                    if let Some(fine) = &detail {
                        // The fine volume breaks near ties toward low-grain
                        // proposals; this term is never added to the energy.
                        let roughness = ids
                            .iter()
                            .map(|&id| contrast(colors[id as usize].lab, r.lab))
                            .sum::<f32>()
                            * 0.25;
                        fine.offer(ids, r.lab, r.penalty + 0.001 * roughness);
                    }
                }
            }
        }
    });
    let recipes: Vec<_> = coarse.winners().filter_map(project).collect();
    retained(&recipes);
    let points: Vec<_> = recipes
        .iter()
        .map(|r| [r.lab[0], r.lab[1], r.lab[2], r.penalty])
        .collect();
    let queries: Vec<_> = (0..EXT.pow(3))
        .map(|idx| {
            let lin = [idx / (EXT * EXT), idx / EXT % EXT, idx % EXT].map(|v| {
                if v < SIDE {
                    p.lin[(v * 8).min(255)]
                } else {
                    1. + (v + 1 - SIDE) as f32 / 8.
                }
            });
            let [l, a, b] = linear_to_oklab(lin);
            [l, a, b, 0.]
        })
        .collect();
    let grid = nearest::cpu(&points, &queries)
        .into_iter()
        .map(|h| h.map(|k| recipes.get(k as usize).map_or([0; 4], |r| r.ids)))
        .collect();
    QuadIndex { grid, detail }
}

#[cfg(test)]
mod adaptive_tests {
    use super::*;
    use crate::{Config, audit, cdbs, fixture, highlights, solve};

    #[test]
    fn real_palette_and_short_tiles_are_worker_independent() {
        let img = fixture(35, 33);
        let cfg = Config {
            height: 5,
            allow: [
                "oak_leaves",
                "redstone_block",
                "white_wool",
                "black_wool",
                "gray_wool",
                "gold_block",
                "prismarine_bricks",
                "pink_wool",
                "purple_wool",
                "blue_wool",
            ]
            .map(String::from)
            .into(),
            costs: [
                ("gold_block".to_owned(), 100.),
                ("oak_leaves".to_owned(), 3.),
            ]
            .into(),
            cost_weight: 0.5,
            ..Default::default()
        };
        let run = |workers| {
            rayon::ThreadPoolBuilder::new()
                .num_threads(workers)
                .build()
                .unwrap()
                .install(|| {
                    let p = Paint::new(&cfg).unwrap();
                    let mut table = Table::build(&p, "cpu").unwrap();
                    table.highlights = highlights::plans(&p, &img);
                    let mut columns = solve::solve(&p, &img, Some(&table));
                    let stats = cdbs::refine(&p, &img, &table, &mut columns);
                    let result = audit::check(&p, &img, &columns, 2).unwrap();
                    assert!(result.height <= 5 && stats.final_energy <= stats.initial_energy);
                    (result.actual, result.mixed, stats.final_energy)
                })
        };
        let a = run(1);
        let b = run(3);
        assert!(a.0 == b.0 && a.1 == b.1);
        assert_eq!(a.2, b.2);
    }

    #[test]
    fn fast_and_unscaled_paths_skip_the_quad_volume() {
        let p = Paint::new(&Config {
            quality: "fast".into(),
            allow: vec!["oak_leaves".into()],
            height: 1,
            ..Default::default()
        })
        .unwrap();
        let table = Table::build(&p, "cpu").unwrap();
        let img = fixture(3, 9);
        for (scale, t) in [(1, None), (2, Some(&table))] {
            let cols = solve::solve(&p, &img, t);
            let result = audit::check(&p, &img, &cols, scale).unwrap();
            assert_eq!(result.height, 1);
            assert_eq!(result.water, (3 * scale * (9 * scale + 1)) as u64);
            assert!(table.quads.get().is_none());
        }
    }
}
