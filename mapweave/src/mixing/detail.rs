//! Shared, deterministic reduction of the four-chip gamut into OKLab
//! voxels. One 64-bit slot per voxel, regardless of worker count.
//! The fine volume is only an additional proposal source. The coarse
//! index, exact highlight plans and nonlinear acceptance test still apply.
use super::{OkLab, oklab_dist2};
use std::sync::{
    OnceLock,
    atomic::{AtomicU64, Ordering},
};

const EMPTY: u64 = u64::MAX;
// Allocate chroma planes only for lightness levels actually reached.
// This matters for palettes restricted to just a few building materials.
type Plane = OnceLock<Box<[AtomicU64]>>;
pub(super) struct Volume<const L: usize, const C: usize>(Vec<Plane>);
pub(super) type Coarse = Volume<96, 64>;
pub(super) type Detail = Volume<256, 160>;

impl<const L: usize, const C: usize> Volume<L, C> {
    pub(super) fn new() -> Self {
        Self((0..=L).map(|_| OnceLock::new()).collect())
    }
    #[inline]
    fn voxel(&self, lab: OkLab) -> (&Plane, usize, OkLab) {
        let q = lab.map(|v| (v * L as f32).round());
        let [l, a, b] = q;
        let chroma = |v: f32| (v + (C / 2) as f32).clamp(0., (C - 1) as f32) as usize;
        (&self.0[(l as usize).min(L)], chroma(a) * C + chroma(b), q)
    }
    #[inline]
    pub(super) fn offer(&self, ids: [u8; 4], lab: OkLab, penalty: f32) {
        let (plane, i, q) = self.voxel(lab);
        let bin = &plane.get_or_init(|| (0..C * C).map(|_| AtomicU64::new(EMPTY)).collect())[i];
        let score = oklab_dist2(lab, q.map(|v| v / L as f32)) + penalty;
        // Nonnegative f32 values sort like their unsigned bits. Concatenating
        // big-endian IDs makes a tie choose the same multiset for all schedules.
        debug_assert!(score.is_finite() && score >= 0.);
        let packed = (u64::from(score.to_bits()) << 32) | u64::from(u32::from_be_bytes(ids));
        if packed < bin.load(Ordering::Relaxed) {
            bin.fetch_min(packed, Ordering::Relaxed);
        }
    }
    #[inline]
    fn unpack(value: u64) -> Option<[u8; 4]> {
        (value != EMPTY).then(|| (value as u32).to_be_bytes())
    }
    #[inline]
    pub(super) fn lookup(&self, lab: OkLab) -> Option<[u8; 4]> {
        let (plane, i, _) = self.voxel(lab);
        Self::unpack(plane.get()?[i].load(Ordering::Relaxed))
    }
    #[inline]
    pub(super) fn neighbors(&self, lab: OkLab, pass: usize) -> [[u8; 4]; 2] {
        let mut near = lab;
        let residual = lab.map(|x| x * L as f32 - (x * L as f32).round());
        // First try the closest face. Each later sweep crosses a
        // different axis instead of visiting the same two cells again.
        let mut axes = [0, 1, 2];
        axes.sort_unstable_by(|&a, &b| residual[b].abs().total_cmp(&residual[a].abs()));
        let axis = axes[pass % 3];
        near[axis] += residual[axis].signum() / L as f32;
        [lab, near].map(|p| self.lookup(p).unwrap_or([0; 4]))
    }
    pub(super) fn winners(self) -> impl Iterator<Item = [u8; 4]> {
        self.0
            .into_iter()
            .filter_map(OnceLock::into_inner)
            .flatten()
            .filter_map(|bin| Self::unpack(bin.into_inner()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rayon::prelude::*;

    #[test]
    fn simultaneous_offers_break_ties_by_ids() {
        let cube = Volume::<32, 16>::new();
        let q = [0.5, 0., 0.];
        assert_eq!(cube.lookup(q), None);
        (1..=100u8).into_par_iter().for_each(|i| {
            cube.offer([i; 4], q, if i < 30 { 0.5 } else { 0.1 });
        });
        assert_eq!(cube.lookup(q), Some([30; 4]));
        assert_eq!(cube.winners().collect::<Vec<_>>(), vec![[30; 4]]);
    }
}
