//! Exact top-k search among unordered multisets, including repeated inks.
//! Axis-aligned bounds enclose unrounded OKLab means; their minimum
//! nonnegative charge tightens the bound in cost-restricted runs.
use super::{Lab, Paint, Quality, distance};
use arachne_core::color::linear_to_oklab;
const LEAF: usize = 48;

#[derive(Default, Copy, Clone, Debug)]
pub(super) struct Point {
    pub lab: Lab,
    pub penalty: f32,
    pub ink: [u8; 4],
}
impl Point {
    #[inline]
    pub(super) fn new<const N: usize>(p: &Paint, q: Quality, ink: [u8; 4]) -> Self {
        let mut mean = [0.; 3];
        for &id in &ink[..N] {
            let c = p.colors[id as usize].lin;
            for k in 0..3 {
                mean[k] += c[k];
            }
        }
        let lab = linear_to_oklab(mean.map(|x| x / N as f32));
        Self {
            lab,
            penalty: q.charge(p, &ink[..N], lab),
            ink,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Bounds {
    lo: Lab,
    hi: Lab,
    floor: f32,
}
impl Default for Bounds {
    fn default() -> Self {
        Self {
            lo: [f32::INFINITY; 3],
            hi: [f32::NEG_INFINITY; 3],
            floor: f32::INFINITY,
        }
    }
}

impl Bounds {
    #[inline(always)]
    fn lower(&self, t: Lab) -> f32 {
        let closest = std::array::from_fn(|i| t[i].max(self.lo[i]).min(self.hi[i]));
        distance(closest, t) + self.floor
    }
    fn include(&mut self, lo: Lab, hi: Lab, charge: f32) {
        for i in 0..3 {
            self.lo[i] = self.lo[i].min(lo[i]);
            self.hi[i] = self.hi[i].max(hi[i]);
        }
        self.floor = self.floor.min(charge);
    }
}

pub(super) struct Cloud {
    points: Vec<Point>,
    nodes: Vec<Bounds>,
}

pub(super) fn count(n: usize, k: usize) -> usize {
    (1..=k).fold(1, |m, i| m * (n + i - 1) / i)
}

fn populate<const N: usize>(out: &mut [Point], p: &Paint, q: Quality, start: usize, end: usize) {
    if end - start > 1 {
        let mid = (start + end) / 2;
        let cut = count(p.codes.len() - start, N) - count(p.codes.len() - mid, N);
        let (a, b) = out.split_at_mut(cut);
        let left = || populate::<N>(a, p, q, start, mid);
        let right = || populate::<N>(b, p, q, mid, end);
        rayon::join(left, right);
        return;
    }
    let mut dst = out.iter_mut();
    let a = p.codes[start];
    for (j, &b) in p.codes.iter().enumerate().skip(start) {
        for (k, &c) in p.codes.iter().enumerate().skip(j) {
            if N == 3 {
                *dst.next().unwrap() = Point::new::<N>(p, q, [a, b, c, 0]);
            } else {
                for &d in &p.codes[k..] {
                    *dst.next().unwrap() = Point::new::<N>(p, q, [a, b, c, d]);
                }
            }
        }
    }
    debug_assert!(dst.next().is_none());
}

fn build(points: &mut [Point], nodes: &mut [Bounds], axis: usize) -> Bounds {
    let mut bounds = Bounds::default();
    if nodes.len() == 1 {
        for p in points {
            bounds.include(p.lab, p.lab, p.penalty);
        }
    } else {
        let mid = points.len() / 2;
        points.select_nth_unstable_by(mid, |a, b| a.lab[axis].total_cmp(&b.lab[axis]));
        let (left, right) = points.split_at_mut(mid);
        let n = nodes.len() / 2;
        let (a, b) = nodes[1..].split_at_mut(n);
        let next = (axis + 1) % 3;
        let (l, r) = if mid > 4096 {
            rayon::join(|| build(left, a, next), || build(right, b, next))
        } else {
            (build(left, a, next), build(right, b, next))
        };
        bounds = l;
        bounds.include(r.lo, r.hi, r.floor);
    }
    nodes[0] = bounds;
    bounds
}
#[derive(Clone, Copy, Debug)]
pub(super) struct Candidate {
    pub ink: [u8; 4],
    pub score: f32,
}
impl Candidate {
    pub const EMPTY: Self = Self {
        ink: [0; 4],
        score: f32::INFINITY,
    };
}
fn visit<const K: usize>(points: &[Point], nodes: &[Bounds], t: Lab, hits: &mut [Candidate; K]) {
    if nodes.len() == 1 {
        for pt in points {
            let score = distance(t, pt.lab) + pt.penalty;
            if score > hits[K - 1].score
                || (score == hits[K - 1].score && pt.ink >= hits[K - 1].ink)
            {
                continue;
            }
            let mut i = K - 1;
            while i > 0 && (score, pt.ink) < (hits[i - 1].score, hits[i - 1].ink) {
                hits[i] = hits[i - 1];
                i -= 1
            }
            hits[i] = Candidate { ink: pt.ink, score };
        }
        return;
    }
    let (a, b) = nodes[1..].split_at(nodes.len() / 2);
    let (u, v) = points.split_at(points.len() / 2);
    let x = a[0].lower(t);
    let y = b[0].lower(t);
    let sequence = if x <= y {
        [(u, a, x), (v, b, y)]
    } else {
        [(v, b, y), (u, a, x)]
    };
    for (pts, ns, bound) in sequence {
        if bound <= hits[K - 1].score {
            visit(pts, ns, t, hits);
        }
    }
}

impl Cloud {
    pub fn partition<const N: usize>(
        p: &Paint,
        q: Quality,
        start: usize,
        end: usize,
    ) -> Result<Self, String> {
        debug_assert!(N == 3 || N == 4);
        let len = count(p.codes.len() - start, N) - count(p.codes.len() - end, N);
        let mut points = Vec::new();
        points
            .try_reserve_exact(len)
            .map_err(|_| "高保真配方索引内存不足，请减少启用的材料或使用 1:4 high")?;
        points.resize(len, Point::default());
        populate::<N>(&mut points, p, q, start, end);
        Ok(Self::from_points(points))
    }
    pub(super) fn from_points(mut points: Vec<Point>) -> Self {
        let leaves = points.len().div_ceil(LEAF).next_power_of_two();
        let mut nodes = vec![Bounds::default(); 2 * leaves - 1];
        build(&mut points, &mut nodes, 0);
        Self { points, nodes }
    }
    pub fn update<const K: usize>(&self, t: Lab, hits: &mut [Candidate; K]) {
        if self.nodes[0].lower(t) <= hits[K - 1].score {
            visit(&self.points, &self.nodes, t, hits);
        }
    }
    pub fn nearest<const K: usize>(&self, t: Lab) -> [Candidate; K] {
        let mut result = [Candidate::EMPTY; K];
        visit(&self.points, &self.nodes, t, &mut result);
        result
    }
}
