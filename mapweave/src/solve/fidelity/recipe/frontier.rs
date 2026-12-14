//! Extra proposals for ultra 3x3. Exact on a low-energy slice of the
//! multiset simplex, then a bounded local search on the active ink set.
//! Never inserts a code outside Paint and never scores a rounded preview.
use super::{Chips, Cloud, Entry, KEEP, Lab, Paint, Point, Pool, Quality, distance};
use arachne_core::color::linear_to_oklab;

// A positive additive functional allows one sorted traversal to skip whole
// families of 9-ink multisets. 0.256^3 admits 1,846,232 recipes on the full
// 26.1.2 palette, versus 769,907,908,375,815 unrestricted multisets.
const LIMIT: f32 = 0.256 * 0.256 * 0.256;
const NEAR: f32 = 0.03125;
type Energies = Vec<(f32, u8)>;
#[inline]
fn energy([r, g, b]: Lab) -> f32 {
    0.295 * r + 0.55 * g + 0.155 * b
}

#[inline]
fn mean(p: &Paint, ids: Chips) -> Lab {
    let mut s = [0.; 3];
    for i in ids {
        let c = p.colors[i as usize].lin;
        for j in 0..3 {
            s[j] += c[j]
        }
    }
    linear_to_oklab(s.map(|x| x / 9.))
}

// With Oklab x, E(linear(x)) = sum_i w_i * (B_i dot x)^3.
// Bound it on ||x-t|| <= r by Cauchy-Schwarz on the linear term and
// the positive quadratic and absolute cubic remainders. Only a strict
// enclosure of the entire Kth score ball can skip the normal search.
fn envelope(t: Lab, r: f32) -> f32 {
    const B: [Lab; 3] = [
        [1., 0.39633778, 0.21580376],
        [1., -0.105561346, -0.06385417],
        [1., -0.08948418, -1.2914855],
    ];
    const W: Lab = [0.5043475, 0.35056177, 0.14509076];
    let mut val = 0.;
    let mut grad = [0.; 3];
    let mut second = 0.;
    let mut third = 0.;
    for i in 0..3 {
        let s = dot(B[i], t);
        let len = dot(B[i], B[i]).sqrt();
        val += W[i] * s * s * s;
        grad = add(grad, mul(B[i], 3. * W[i] * s * s));
        second += (3. * W[i] * s).max(0.) * len * len;
        third += W[i] * len * len * len;
    }
    let r = r.min(2.) + 4e-6;
    val + r * (dot(grad, grad).sqrt() + r * (second + r * third)) + 4e-6
}
fn enumerate(
    codes: &[(f32, u8)],
    ids: &mut Chips,
    rem: usize,
    budget: f32,
    emit: &mut impl FnMut(Chips),
) {
    for (j, &(e, id)) in codes.iter().enumerate() {
        if e * rem as f32 > budget {
            break;
        }
        ids[rem - 1] = id;
        if rem == 1 {
            emit(*ids)
        } else {
            enumerate(&codes[j..], ids, rem - 1, budget - e, emit)
        }
    }
}
// Count before allocating: even a future palette with many near-black
// entries can fall back to the normal search without exhausting memory.
fn count(codes: &[(f32, u8)], rem: usize, budget: f32, cap: usize) -> usize {
    if rem == 1 {
        return codes.partition_point(|&(e, _)| e <= budget).min(cap);
    }
    let mut total = 0;
    for (j, &(e, _)) in codes.iter().enumerate() {
        if e * rem as f32 > budget {
            break;
        }
        total += count(&codes[j..], rem - 1, budget - e, cap - total);
        if total == cap {
            break;
        }
    }
    total
}
enum Store {
    Off,
    Direct(Energies),
    Indexed { cloud: Cloud, ids: Vec<Chips> },
}
pub(super) struct Index {
    store: Store,
    whole: bool,
}
impl Index {
    pub(super) fn new(p: &Paint, q: Quality, keys: &[[u8; 3]]) -> Self {
        // With <=16 inks even the entire multisets table fits the budget.
        let whole = p.codes.len() <= 16;
        let none = Self {
            store: Store::Off,
            whole: false,
        };
        if !q.ultra {
            return none;
        }
        let need = keys
            .iter()
            .filter(|rgb| whole || energy(rgb.map(|x| p.lin[x as usize])) < NEAR)
            .take(5)
            .count();
        if need == 0 {
            return none;
        }
        let mut codes: Vec<_> = p
            .codes
            .iter()
            .map(|&id| (energy(p.colors[id as usize].lin), id))
            .collect();
        codes.sort_unstable_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
        if !whole && codes[0].0 > LIMIT {
            return none;
        }
        let cap = if whole { 10. } else { 9. * LIMIT };
        const MAX: usize = 2_000_000;
        let size = count(&codes, 9, cap, MAX);
        if size == 0 || size == MAX {
            return none;
        }
        if need <= 4 {
            return Self {
                store: Store::Direct(codes),
                whole,
            };
        }
        let mut ids = Vec::new();
        if ids.try_reserve_exact(size).is_err() {
            return none;
        }
        enumerate(&codes, &mut [0; 9], 9, cap, &mut |ink| ids.push(ink));
        debug_assert_eq!(size, ids.len());
        let mut points = Vec::new();
        if points.try_reserve_exact(size).is_err() {
            return none;
        }
        for (j, ink) in ids.iter_mut().enumerate() {
            ink.sort_unstable();
            let lab = mean(p, *ink);
            // 1-based big-endian key: zero is the all-bytes-empty sentinel.
            points.push(Point {
                lab,
                penalty: q.charge(p, ink, lab),
                ink: (j as u32 + 1).to_be_bytes(),
            });
        }
        Self {
            store: Store::Indexed {
                cloud: Cloud::from_points(points),
                ids,
            },
            whole,
        }
    }
    pub(super) fn seed(&self, p: &Paint, t: Lab, lin: Lab, pool: &mut Pool) -> bool {
        if !self.whole && energy(lin) >= NEAR {
            return false;
        }
        let Store::Indexed { cloud, ids } = &self.store else {
            return false;
        };
        for x in cloud.nearest::<KEEP>(t) {
            let ix = u32::from_be_bytes(x.ink);
            if ix == 0 {
                break;
            }
            let ids = ids[ix as usize - 1];
            pool.add(Entry {
                ids,
                lab: mean(p, ids),
                score: x.score,
            });
        }
        self.whole || envelope(t, pool.near[KEEP - 1].score.sqrt()) < LIMIT
    }
}

pub(super) fn improve(
    p: &Paint,
    q: Quality,
    cloud: &Cloud,
    lin: Lab,
    t: Lab,
    pool: &mut Pool,
    extra: &Index,
) {
    if let Store::Direct(codes) = &extra.store {
        // Tiny images need no second tree. The incumbent top-k bound often
        // contracts the exact enumeration to just a few hundred recipes.
        if extra.whole || energy(lin) < NEAR {
            let limit = if extra.whole {
                10.
            } else {
                9. * LIMIT.min(envelope(t, pool.near[KEEP - 1].score.sqrt()))
            };
            enumerate(codes, &mut [0; 9], 9, limit, &mut |mut ids| {
                ids.sort_unstable();
                let lab = mean(p, ids);
                let de = distance(t, lab);
                if de <= pool.near[KEEP - 1].score {
                    let score = de + q.charge(p, &ids, lab);
                    pool.add(Entry { ids, lab, score });
                }
            });
        }
    }
    if !extra.whole {
        refine(p, q, lin, t, pool);
        complement(p, q, cloud, lin, t, pool);
    }
}
#[inline(always)]
fn dot(a: Lab, b: Lab) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
#[inline(always)]
fn sub(a: Lab, b: Lab) -> Lab {
    std::array::from_fn(|i| a[i] - b[i])
}
#[inline(always)]
fn add(a: Lab, b: Lab) -> Lab {
    std::array::from_fn(|i| a[i] + b[i])
}
#[inline(always)]
fn mul(a: Lab, b: f32) -> Lab {
    a.map(|x| x * b)
}

#[derive(Clone, Copy, Default)]
struct Atom {
    v: Lab,
    c: f32,
    id: u8,
}

// Fully corrective active set for a weighted least-squares simplex fit.
// On each major step the new support lies on a face touching the entering
// atom. In R^3 at most four affinely independent atoms are necessary.
// This solve ranks proposals only; all accepted recipes are exact integers.
fn support(a: &[Atom]) -> Lab {
    let start = a
        .iter()
        .copied()
        .min_by(|x, y| (dot(x.v, x.v) + x.c).total_cmp(&(dot(y.v, y.v) + y.c)))
        .unwrap();
    let mut active = [start; 4];
    let mut n = 1usize;
    let mut v = start.v;
    let mut cost = start.c;
    for _ in 0..15 {
        let mut reduced = f32::INFINITY;
        let mut next = start;
        for &atom in a {
            let r = 2. * dot(v, atom.v) + atom.c;
            if r < reduced {
                next = atom;
                reduced = r;
            }
        }
        if 2. * dot(v, v) + cost - reduced < 1e-10 || active[..n].iter().any(|s| s.id == next.id) {
            break;
        }
        let mut best = dot(v, v) + cost;
        let mut mask = None;
        let origin = next.v.map(f64::from);
        let dot64 = |x: [f64; 3], y: [f64; 3]| x[0] * y[0] + x[1] * y[1] + x[2] * y[2];
        let mut edge = [[0.; 3]; 4];
        let mut rhs = [0.; 4];
        let mut gram = [[0.; 4]; 4];
        for i in 0..n {
            edge[i] = std::array::from_fn(|k| f64::from(active[i].v[k]) - origin[k]);
            rhs[i] = -dot64(edge[i], origin) - 0.5 * f64::from(active[i].c - next.c);
            for j in 0..=i {
                gram[i][j] = dot64(edge[i], edge[j]);
                gram[j][i] = gram[i][j];
            }
        }
        for sub in 0..(1usize << n).min(15) {
            let mut m = sub;
            let mut pick = [0; 3];
            let len = m.count_ones() as usize;
            for j in 0..len {
                pick[j] = m.trailing_zeros() as usize;
                m &= m - 1;
            }
            let [x, y, z] = pick;
            let a = gram[x][x];
            let mut w = [0.; 3];
            if len != 0 {
                if a < 1e-17 {
                    continue;
                }
                w[0] = rhs[x] / a;
            }
            if len >= 2 {
                let b = gram[x][y] / a;
                let c = gram[y][y] - b * gram[y][x];
                if c < 1e-17 {
                    continue;
                }
                w[1] = (rhs[y] - b * rhs[x]) / c;
                if len == 3 {
                    let d = gram[x][z] / a;
                    let e = (gram[y][z] - d * gram[y][x]) / c;
                    let f = gram[z][z] - d * gram[x][z] - c * e * e;
                    if f < 1e-17 {
                        continue;
                    }
                    w[2] = (rhs[z] - d * rhs[x] - c * e * w[1]) / f;
                    w[1] -= e * w[2];
                    w[0] -= d * w[2];
                }
                w[0] -= b * w[1];
            }
            if w[0] < 0. || w[1] < 0. || w[2] < 0. || w[0] + w[1] + w[2] > 1. {
                continue;
            }
            let mut h = origin;
            let mut price = f64::from(next.c);
            for j in 0..len {
                let i = pick[j];
                for k in 0..3 {
                    h[k] += edge[i][k] * w[j];
                }
                price += f64::from(active[i].c - next.c) * w[j];
            }
            let loss = (dot64(h, h) + price) as f32;
            if loss < best {
                best = loss;
                mask = Some(sub);
                v = h.map(|z| z as f32);
                cost = price as f32;
            }
        }
        let Some(mut used) = mask else { break };
        let old = active;
        active[0] = next;
        n = 1;
        while used != 0 {
            active[n] = old[used.trailing_zeros() as usize];
            n += 1;
            used &= used - 1;
        }
    }
    v
}
// Fixed work limits for the heuristic only. No certificate is derived here.
const S: usize = 13;
const VISITS: usize = 720;
#[derive(Clone, Copy, Default)]
struct Box3 {
    lo: Lab,
    hi: Lab,
    min: f32,
}
struct Search<'a> {
    p: &'a Paint,
    q: Quality,
    t: Lab,
    pool: &'a mut Pool,
    atoms: [Atom; S],
    suffix: [Box3; S],
    checks: usize,
    relax: f32,
    floor: f32,
    point: f32,
}
impl Search<'_> {
    fn visit(&mut self, j: usize, rem: usize, sum: Lab, pen: f32, ids: &mut Chips) {
        let b = self.suffix[j];
        let k = rem as f32;
        let near: Lab = std::array::from_fn(|i| {
            let a = sum[i] + k * b.lo[i];
            let z = sum[i] + k * b.hi[i];
            a.max(0.) + z.min(0.)
        });
        let inc = self.pool.near[0].score;
        let bound = inc + (inc - self.floor).max(1e-8) * (self.relax - 1.) + 1e-9;
        if dot(near, near) / 81. + (pen + k * b.min) / 9. > bound {
            return;
        }
        self.checks += 1;
        if self.checks > VISITS {
            return;
        }
        let atom = self.atoms[j];
        if j + 1 < S {
            let mut cum = sum;
            let mut charge = pen;
            for used in 0..rem {
                self.visit(j + 1, rem - used, cum, charge, ids);
                if self.checks > VISITS {
                    return;
                }
                ids[rem - used - 1] = atom.id;
                cum = add(cum, atom.v);
                charge += atom.c;
            }
            if dot(cum, cum) / 81. + charge / 9. > bound {
                return;
            }
        } else {
            ids[..rem].fill(atom.id);
        }
        let mut ids = *ids;
        ids.sort_unstable();
        let lab = mean(self.p, ids);
        let de = distance(lab, self.t);
        if de > self.point {
            return;
        }
        let score = de + self.q.charge(self.p, &ids, lab);
        self.pool.add(Entry { ids, lab, score });
    }
}
fn refine(p: &Paint, q: Quality, lin: Lab, t: Lab, pool: &mut Pool) {
    // The integer active-set pass may improve the texture, but not by
    // sacrificing the current best candidate’s point accuracy.
    let seed = pool.near[0];
    if p.codes.len() < S || seed.score < 1e-12 || energy(lin) < 0.014 {
        return;
    }
    let mut atoms = [Atom::default(); 256];
    let mut n = 0;
    let mut base = [0.; 3];
    for i in seed.ids {
        base = add(base, p.colors[i as usize].lin);
    }
    base = mul(base, 1. / 9.);
    let offset = sub(seed.lab, t);
    for &id in &p.codes {
        let c = p.colors[id as usize];
        let [l, a, b] = sub(c.lab, t);
        let cost = c.penalty + q.grain * (l * l + 0.28 * (a * a + b * b));
        if cost > seed.score * 18. {
            continue;
        }
        let v = add(offset, super::derivative(seed.lab, sub(c.lin, base)));
        atoms[n] = Atom { v, c: cost, id };
        n += 1;
    }
    if n < S {
        return;
    }
    // v is the tangent approximation to the residual. Recenter it at
    // the fractional solution z; for any mixture,
    // ||mean v||² + mean c = ||mean(v-z)||² + mean(c+2z.v-||z||²).
    // The right hand side is much tighter near a saturated gamut face.
    // Pruning in this surrogate is heuristic; the final score is not.
    let reduced = support(&atoms[..n]);
    let key = |a: &Atom| 2. * dot(a.v, reduced) + a.c;
    if n > S {
        atoms[..n]
            .select_nth_unstable_by(S, |a, b| key(a).total_cmp(&key(b)).then(a.id.cmp(&b.id)));
    }
    let mut choices: [Atom; S] = std::array::from_fn(|j| atoms[j]);
    let mut floor = f32::INFINITY;
    for a in &mut choices {
        a.c = key(a) - dot(reduced, reduced);
        a.v = sub(a.v, reduced);
        floor = floor.min(a.c);
    }
    choices.sort_unstable_by(|a, b| {
        dot(b.v, b.v)
            .total_cmp(&dot(a.v, a.v))
            .then(a.id.cmp(&b.id))
    });
    let mut suffix = [Box3::default(); S];
    let mut box3 = Box3 {
        lo: [f32::INFINITY; 3],
        hi: [f32::NEG_INFINITY; 3],
        min: f32::INFINITY,
    };
    for i in (0..S).rev() {
        let a = choices[i];
        for k in 0..3 {
            box3.lo[k] = box3.lo[k].min(a.v[k]);
            box3.hi[k] = box3.hi[k].max(a.v[k]);
        }
        box3.min = box3.min.min(a.c);
        suffix[i] = box3;
    }
    let relax = 1.15 + (8. * seed.score.sqrt() / t[0].max(0.2)).min(1.5);
    let mut s = Search {
        p,
        q,
        t,
        pool,
        atoms: choices,
        suffix,
        checks: 0,
        relax,
        floor,
        point: distance(seed.lab, t) + 1e-11,
    };
    s.visit(0, 9, [0.; 3], 0., &mut [0; 9]);
}

// Fill a six-ink prefix by conditional-gradient rounding. Trial i starts at
// the ith low-texture single ink, then greedily reduces the tangent residual.
// The three remaining positions are not restricted to that support: query
// the existing full-palette cloud at the exact linear-light complement.
// Candidate ranking uses a surrogate; insertion uses only the real score.
fn complement(p: &Paint, q: Quality, cloud: &Cloud, lin: Lab, t: Lab, pool: &mut Pool) {
    let seed = pool.near[0];
    let point = distance(seed.lab, t);
    if energy(lin) < 0.014 || !(2e-8..=0.0004).contains(&point) {
        return;
    }
    const N: usize = 28;
    const TRIALS: usize = 20;
    let mut slots = [(f32::INFINITY, 0u8); N];
    for &id in &p.codes {
        let c = p.colors[id as usize];
        let [l, a, b] = sub(c.lab, t);
        let cost = c.penalty
            + q.grain * (l * l + 0.45 * (a * a + b * b))
            + q.flash * 3. * (l.abs() - 0.07).max(0.).powi(2);
        if cost > slots[N - 1].0 || cost > 9. * seed.score {
            continue;
        }
        let j = slots.partition_point(|&x| x < (cost, id));
        if j < N {
            slots.copy_within(j..N - 1, j + 1);
            slots[j] = (cost, id);
        }
    }
    let n = slots.partition_point(|x| x.1 != 0);
    if n < 5 {
        return;
    }
    let mut atoms = [Atom::default(); N];
    for i in 0..n {
        let (cost, id) = slots[i];
        let v = super::derivative(t, sub(p.colors[id as usize].lin, lin));
        // Precompute the part of ||z + v||^2 + alpha * cost that does
        // not depend on the residual. ||z||^2 is shared by all atoms.
        atoms[i] = Atom {
            v,
            c: dot(v, v) + 10. * cost,
            id,
        };
    }
    let mut fixed = [[0u8; 6]; TRIALS];
    for i in 0..n.min(TRIALS) {
        // Bias the reserved triple toward the seed instead of asking for three
        // more copies of the target. Different seeds then explore different
        // parts of the residual cloud without relaxing the score test.
        let mut z = mul(atoms[i].v, 3.00);
        fixed[i][0] = atoms[i].id;
        for j in 1..6 {
            let mut best = f32::INFINITY;
            let mut pick = atoms[0];
            for &atom in &atoms[..n] {
                let score = 2. * dot(z, atom.v) + atom.c;
                if score < best {
                    best = score;
                    pick = atom;
                }
            }
            fixed[i][j] = pick.id;
            z = add(z, pick.v);
        }
        fixed[i].sort_unstable();
        if fixed[..i].contains(&fixed[i]) {
            continue;
        }
        let mut sum = [0.; 3];
        for id in fixed[i] {
            sum = add(sum, p.colors[id as usize].lin);
        }
        let y = sub(mul(lin, 9.), sum);
        if y.iter().any(|&x| !(-0.01..3.01).contains(&x)) {
            continue;
        }
        for c in cloud.nearest::<2>(linear_to_oklab(mul(y, 1. / 3.))) {
            if c.ink[0] == 0 {
                break;
            }
            let mut ids = [0; 9];
            ids[..6].copy_from_slice(&fixed[i]);
            ids[6..].copy_from_slice(&c.ink[..3]);
            ids.sort_unstable();
            let lab = mean(p, ids);
            let de = distance(lab, t);
            if de > point || de > pool.near[KEEP - 1].score {
                continue;
            }
            let score = de + q.charge(p, &ids, lab);
            pool.add(Entry { ids, lab, score });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;

    #[test]
    fn weighted_small_palette_matches_independent_count_enumeration() {
        let cfg = Config {
            allow: vec![
                "black_wool".into(),
                "white_wool".into(),
                "oak_leaves".into(),
            ],
            costs: [("oak_leaves".to_string(), 800.)].into(),
            cost_weight: 1.,
            accuracy: 0.70,
            height: 1,
            quality: "ultra".into(),
            ..Default::default()
        };
        let p = Paint::new(&cfg).unwrap();
        assert_eq!(p.codes.len(), 3);
        let q = Quality::new(&p, true);
        let keys = [
            [2, 3, 4],
            [50, 70, 180],
            [115, 115, 115],
            [255, 255, 255],
            [64, 64, 255],
        ];
        let index = Index::new(&p, q, &keys);
        let tiny = Index::new(&p, q, &keys[..1]);
        let cloud = Cloud::partition::<3>(&p, q, 0, p.codes.len()).unwrap();
        for rgb in keys {
            let t = p.target(rgb);
            let lin = rgb.map(|x| p.lin[x as usize]);
            let mut plain = Pool::new(t);
            for i in 0..=9 {
                for j in i..=9 {
                    let mut ids = [p.codes[2]; 9];
                    ids[..j].fill(p.codes[1]);
                    ids[..i].fill(p.codes[0]);
                    ids.sort_unstable();
                    let lab = mean(&p, ids);
                    let score = distance(t, lab) + q.charge(&p, &ids, lab);
                    plain.add(Entry { ids, lab, score });
                }
            }
            let mut table = Pool::new(t);
            assert!(index.seed(&p, t, lin, &mut table));
            let mut single = Pool::new(t);
            improve(&p, q, &cloud, lin, t, &mut single, &tiny);
            for i in 0..KEEP {
                for hit in [table.near[i], single.near[i]] {
                    assert_eq!(hit.ids, plain.near[i].ids);
                    assert_eq!(hit.score, plain.near[i].score);
                }
            }
        }
    }
    #[test]
    fn full_dark_slice_closes_only_with_an_enclosing_ball() {
        let p = Paint::new(&Config {
            height: 128,
            accuracy: 0.70,
            quality: "ultra".into(),
            ..Default::default()
        })
        .unwrap();
        let q = Quality::new(&p, true);
        let keys = [
            [0, 0, 0],
            [10, 10, 10],
            [20, 21, 22],
            [17, 17, 17],
            [18, 17, 19],
        ];
        let off = Index::new(&p, Quality::new(&p, false), &keys);
        assert!(matches!(off.store, Store::Off));
        let index = Index::new(&p, q, &keys);
        let Store::Indexed { ids, .. } = &index.store else {
            panic!("full vanilla palette needs dark index")
        };
        assert_eq!(ids.len(), 1_846_232);
        let t = p.target([17; 3]);
        let mut pool = Pool::new(t);
        assert!(index.seed(&p, t, [p.lin[17]; 3], &mut pool));
        assert_eq!(pool.near[0].ids, [116; 9]);
        assert!(envelope(t, pool.near[KEEP - 1].score.sqrt()) < LIMIT);
        let light = p.target([235; 3]);
        assert!(!index.seed(&p, light, [p.lin[235]; 3], &mut Pool::new(light)));
    }

    #[test]
    fn conditional_complement_recovers_an_exact_neutral_without_a_flash() {
        let p = Paint::new(&Config {
            height: 128,
            accuracy: 0.70,
            quality: "ultra".into(),
            ..Default::default()
        })
        .unwrap();
        let q = Quality::new(&p, true);
        let cloud = Cloud::partition::<3>(&p, q, 0, p.codes.len()).unwrap();
        let neutral = p.colors[46];
        let mut pool = Pool::new(neutral.lab);
        let mut ids = [46; 9];
        ids[0] = 24;
        let lab = mean(&p, ids);
        let d = distance(neutral.lab, lab);
        let score = d + q.charge(&p, &ids, lab);
        pool.add(Entry { ids, lab, score });
        complement(&p, q, &cloud, neutral.lin, neutral.lab, &mut pool);
        assert!(pool.near[0].score < 1e-10 && pool.near[0].score < score);
        for candidate in pool.near.iter().filter(|v| v.ids[0] != 0) {
            assert!(candidate.ids.is_sorted());
            assert!(candidate.ids.iter().all(|id| p.codes.contains(id)));
            let exact = mean(&p, candidate.ids);
            let err = distance(neutral.lab, exact);
            assert!(err <= d);
            assert_eq!(candidate.score, err + q.charge(&p, &candidate.ids, exact));
        }
    }
}
