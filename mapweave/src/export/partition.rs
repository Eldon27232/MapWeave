//! Sparse box hierarchy over actual blocks in a bounded streaming window.
//! All cuts are disjoint and axis-aligned. Never translate a block here.
use super::{Block, Pos, TILE};

#[derive(Clone, Copy, Debug)]
pub(super) struct Bounds {
    pub lo: [u16; 3],
    pub hi: [u16; 3],
}
impl Bounds {
    pub const EMPTY: Self = Self {
        lo: [u16::MAX; 3],
        hi: [0; 3],
    };
    pub fn empty(self) -> bool {
        self.lo[0] == u16::MAX
    }
    #[inline]
    pub fn add(&mut self, p: [u16; 3]) {
        for (i, x) in p.into_iter().enumerate() {
            self.lo[i] = self.lo[i].min(x);
            self.hi[i] = self.hi[i].max(x);
        }
    }
    #[inline]
    fn merge(&mut self, b: Self) {
        for i in 0..3 {
            self.lo[i] = self.lo[i].min(b.lo[i]);
            self.hi[i] = self.hi[i].max(b.hi[i]);
        }
    }
    pub fn size(self) -> Pos {
        std::array::from_fn(|i| usize::from(self.hi[i] - self.lo[i]) + 1)
    }
    fn volume(self) -> u64 {
        self.size().iter().product::<usize>() as u64
    }
    fn bands(self, d: usize) -> u64 {
        u64::from(self.hi[d] / 16 - self.lo[d] / 16 + 1)
    }
    fn chunks(self) -> u64 {
        self.bands(0) * self.bands(2)
    }
}

// Litematica 0.27.15 builds a region list per touched chunk, then tests
// placements again when rebuilding loaded chunks. Estimate marginal index
// work from each file's own old XZ footprint, not the full map for a split.
#[derive(Clone, Copy, Default)]
pub(super) struct Profile {
    regions: u64,
    chunks: u64,
}
impl Profile {
    pub fn observe(&mut self, b: Bounds) {
        if !b.empty() {
            self.regions += 1;
            self.chunks += b.chunks();
        }
    }
    pub fn prices(self, windows: u64) -> Prices {
        // Proxy in scanned-cell units, not bytes or elapsed client time.
        // Estimate two R*C passes per placement at the mean window size.
        // File-local indexing matters even for a huge source map.
        Prices {
            region: 4096 + 2 * self.chunks.div_ceil(windows),
            chunk: 4096 + 2 * self.regions.div_ceil(windows),
        }
    }
}
#[derive(Clone, Copy)]
pub(super) struct Prices {
    region: u64,
    chunk: u64,
}
impl Prices {
    fn work(self, b: Bounds) -> u64 {
        b.volume() + b.chunks() * (self.chunk + 256 * b.bands(1))
    }
}
pub(super) struct Leaf {
    pub start: usize,
    pub end: usize,
    pub bounds: Bounds,
}

#[derive(Clone, Copy)]
struct Cut {
    axis: usize,
    at: u16,
    left: Bounds,
    right: Bounds,
}

pub(super) struct Planner {
    bins: Vec<Bounds>,
    right: Vec<Bounds>,
    leaves: Vec<Leaf>,
}
impl Planner {
    pub fn new() -> Self {
        let n = TILE.max(384);
        Self {
            bins: vec![Bounds::EMPTY; n],
            right: vec![Bounds::EMPTY; n],
            leaves: vec![],
        }
    }
    pub fn plan(&mut self, blocks: &mut [Block], prices: Prices) -> &[Leaf] {
        self.leaves.clear();
        let mut b = Bounds::EMPTY;
        for p in blocks.iter() {
            b.add(p.xyz);
        }
        if !b.empty() {
            self.visit(blocks, 0, b, prices);
        }
        &self.leaves
    }
    // Prefix/suffix unions give tight child boxes at every occupied split
    // plane (including 16, 32 and 64 boundaries). No trial bit arrays.
    fn cut(&mut self, blocks: &[Block], b: Bounds, prices: Prices) -> Option<Cut> {
        let mut best = None;
        let mut key = (u64::MAX, u64::MAX);
        for axis in [0, 2, 1] {
            let lo = b.lo[axis] as usize;
            let hi = b.hi[axis] as usize;
            if hi == lo {
                continue;
            }
            self.bins[lo..=hi].fill(Bounds::EMPTY);
            for p in blocks {
                self.bins[p.xyz[axis] as usize].add(p.xyz);
            }
            let mut right = Bounds::EMPTY;
            for i in (lo + 1..=hi).rev() {
                right.merge(self.bins[i]);
                self.right[i] = right;
            }
            let mut left = Bounds::EMPTY;
            for i in lo..hi {
                if self.bins[i].empty() {
                    continue;
                }
                left.merge(self.bins[i]);
                let right = self.right[i + 1];
                let (a, c) = (prices.work(left), prices.work(right));
                let rank = (a + c, a.max(c));
                if rank < key {
                    key = rank;
                    best = Some(Cut {
                        axis,
                        at: i as u16,
                        left,
                        right,
                    });
                }
            }
        }
        best
    }
    fn visit(&mut self, blocks: &mut [Block], start: usize, b: Bounds, prices: Prices) -> u64 {
        let single = prices.region + prices.work(b);
        let n = blocks.len();
        let volume = b.volume();
        // Even perfect children need two headers, two chunk intersections
        // and enough cells for the blocks. Stop before scanning dense data.
        // Never allocate a larger dense array than the previous exporter
        // allowed at maximum world height, even at high indexing cost.
        let bounded = volume <= (super::REFERENCE * super::REFERENCE * 384) as u64;
        if !bounded
            || (volume > n as u64 && single > 2 * (prices.region + prices.chunk + 256) + n as u64)
        {
            if let Some(c) = self.cut(blocks, b, prices) {
                let pair = 2 * prices.region + prices.work(c.left) + prices.work(c.right);
                // Also evaluate nested cuts in sparse boxes when one split
                // alone would not expose an interior void.
                if !bounded
                    || pair < single
                    || (volume > 4 * prices.region
                        && volume > 16 * n as u64
                        && pair < single + prices.region)
                {
                    let mut k = 0;
                    for i in 0..n {
                        if blocks[i].xyz[c.axis] <= c.at {
                            blocks.swap(i, k);
                            k += 1;
                        }
                    }
                    let before = self.leaves.len();
                    let (left, right) = blocks.split_at_mut(k);
                    let cost = self.visit(left, start, c.left, prices)
                        + self.visit(right, start + k, c.right, prices);
                    if !bounded || cost < single {
                        return cost;
                    }
                    self.leaves.truncate(before);
                }
            }
        }
        self.leaves.push(Leaf {
            start,
            end: start + n,
            bounds: b,
        });
        single
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn block(x: u16, y: u16, z: u16) -> Block {
        Block {
            xyz: [x, y, z],
            id: 1,
        }
    }
    #[test]
    fn dense_planes_stay_whole_but_empty_height_is_removed() {
        let mut points = Vec::new();
        for x in 0..45 {
            for z in 12..49 {
                for y in [0, 383] {
                    points.push(block(x, y, z));
                }
            }
        }
        let mut planner = Planner::new();
        let leaves = planner.plan(&mut points, Profile::default().prices(1));
        assert_eq!(leaves.len(), 2);
        for (leaf, y) in leaves.iter().zip([0, 383]) {
            assert_eq!(leaf.bounds.size(), [45, 1, 37]);
            assert_eq!(leaf.bounds.lo[1], y);
            assert_eq!(leaf.end - leaf.start, 45 * 37);
            assert!(points[leaf.start..leaf.end].iter().all(|v| v.xyz[1] == y));
        }
    }
    #[test]
    fn crop_off_grid_gaps_without_fragmenting_a_dense_patch() {
        let mut points = vec![block(2, 8, 227), block(254, 349, 0), block(250, 300, 244)];
        for x in 16..90 {
            for z in 3..15 {
                points.push(block(x, 4, z));
            }
        }
        let mut planner = Planner::new();
        let leaves = planner.plan(&mut points, Profile::default().prices(1));
        assert!(leaves.len() <= 4 && leaves.iter().any(|l| l.bounds.size() == [74, 1, 12]));
        assert!(leaves.iter().map(|l| l.bounds.volume()).sum::<u64>() < 4096);
        assert_eq!(
            leaves.iter().map(|l| l.end - l.start).sum::<usize>(),
            points.len()
        );
        for (i, a) in leaves.iter().enumerate() {
            for b in &leaves[..i] {
                assert!((0..3).any(|d| a.bounds.hi[d]<b.bounds.lo[d]||b.bounds.hi[d]<a.bounds.lo[d]));
            }
        }
    }
}
