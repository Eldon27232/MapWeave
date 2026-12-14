//! Incremental exact feasibility for one north-to-south map column.
//! The reference row can start anywhere in 0..=max_y. A step can be a
//! cliff, so all reachable heights at every boundary form one interval.
use crate::palette::{depth, wet};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) struct Range {
    pub lo: u16,
    pub hi: u16,
}

impl Range {
    #[inline]
    pub fn step(self, code: u8, max: u16) -> Option<Self> {
        if wet(code) {
            let lo = depth(code).checked_sub(1)?;
            return (lo <= max).then_some(Self { lo, hi: max });
        }
        match code & 3 {
            0 if self.hi > 0 => Some(Self {
                lo: 0,
                hi: self.hi - 1,
            }),
            1 => Some(self),
            2 if self.lo < max => Some(Self {
                lo: self.lo + 1,
                hi: max,
            }),
            _ => None,
        }
    }

    // In reverse a rise becomes a fall. A wet pixel constrains only its
    // own height, so it releases the preceding pixel's height entirely.
    #[inline]
    pub(crate) fn back(self, code: u8, max: u16) -> Option<Self> {
        if wet(code) {
            return (depth(code).checked_sub(1)? <= self.hi).then_some(Self { lo: 0, hi: max });
        }
        self.step(2u8.checked_sub(code & 3)?, max)
    }

    // Nonempty intersection of step(self, code) with the south suffix.
    #[inline]
    fn joins(self, code: u8, south: Self) -> bool {
        if wet(code) {
            return depth(code).checked_sub(1).is_some_and(|lo| lo <= south.hi);
        }
        match code & 3 {
            0 => self.hi > south.lo,
            1 => self.lo <= south.hi && self.hi >= south.lo,
            2 => self.lo < south.hi,
            _ => false,
        }
    }
}

#[derive(Clone, Copy)]
struct Boundary {
    // boundary[i] refers to the height just before pixel i.
    north: Range, // reachable after codes[..i]
    south: Range, // able to realize codes[i..]
}

pub struct Reach {
    codes: Vec<u8>,
    bounds: Vec<Boundary>,
    max_y: u16,
}

impl Reach {
    pub fn codes(&self) -> &[u8] {
        &self.codes
    }
    /// Initial codes must form a feasible column, excluding the reference row.
    pub fn new(codes: &[u8], max_y: u16) -> Self {
        let all = Range { lo: 0, hi: max_y };
        let mut this = Self {
            codes: codes.to_vec(),
            bounds: vec![
                Boundary {
                    north: all,
                    south: all
                };
                codes.len() + 1
            ],
            max_y,
        };
        if !codes.is_empty() {
            this.refresh(0, codes.len() - 1);
        }
        this
    }

    #[inline]
    pub fn permits(&self, z: usize, code: u8) -> bool {
        self.bounds[z].north.joins(code, self.bounds[z + 1].south)
    }

    /// Both proposals are applied together. Their individual intermediates
    /// need not be buildable. Only the intervening segment is traversed.
    #[inline]
    pub fn permits_two(&self, z: usize, a: u8, z2: usize, b: u8) -> bool {
        if z == z2 {
            return a == b && self.permits(z, a);
        }
        let (i, first, j, last) = if z < z2 { (z, a, z2, b) } else { (z2, b, z, a) };
        let Some(mut r) = self.bounds[i].north.step(first, self.max_y) else {
            return false;
        };
        for &code in &self.codes[i + 1..j] {
            let Some(next) = r.step(code, self.max_y) else {
                return false;
            };
            r = next;
        }
        r.joins(last, self.bounds[j + 1].south)
    }

    #[inline]
    fn replace(&mut self, z: usize, code: u8) -> bool {
        let old = std::mem::replace(&mut self.codes[z], code);
        wet(old) != wet(code) || (old & 3) != (code & 3)
    }

    #[inline]
    pub fn commit(&mut self, z: usize, code: u8) {
        debug_assert!(self.permits(z, code));
        if self.replace(z, code) {
            self.refresh(z, z);
        }
    }

    #[inline]
    pub fn commit_two(&mut self, z: usize, a: u8, z2: usize, b: u8) {
        debug_assert!(self.permits_two(z, a, z2, b));
        match (self.replace(z, a), self.replace(z2, b)) {
            (true, true) => self.refresh(z.min(z2), z.max(z2)),
            (true, false) => self.refresh(z, z),
            (false, true) => self.refresh(z2, z2),
            _ => {}
        }
    }

    // Reaching the old interval *past* the edited segment proves that
    // every next interval in that direction is unchanged.
    fn refresh(&mut self, first: usize, last: usize) {
        for z in first..self.codes.len() {
            let r = self.bounds[z]
                .north
                .step(self.codes[z], self.max_y)
                .expect("unreachable map height");
            if z >= last && r == self.bounds[z + 1].north {
                break;
            }
            self.bounds[z + 1].north = r;
        }
        for z in (0..=last).rev() {
            let r = self.bounds[z + 1]
                .south
                .back(self.codes[z], self.max_y)
                .expect("unreachable north reference");
            if z <= first && r == self.bounds[z].south {
                break;
            }
            self.bounds[z].south = r;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHIPS: [u8; 6] = [4, 5, 6, 48, 49, 50];

    // Independent oracle: enumerate possible pairs of physical heights.
    fn realizable(ids: &[u8], max: u16) -> bool {
        let mut possible = (1u16 << (max + 1)) - 1;
        for &id in ids {
            let mut next = 0u16;
            for y in 0..=max {
                for north in 0..=max {
                    if possible & (1 << north) == 0 {
                        continue;
                    }
                    let ok = match id {
                        48 => y >= 9,
                        49 => y >= 4,
                        50 => true,
                        4 => y < north,
                        5 => y == north,
                        6 => y > north,
                        _ => unreachable!(),
                    };
                    if ok {
                        next |= 1 << y;
                        break;
                    }
                }
            }
            possible = next;
        }
        possible != 0
    }

    #[test]
    fn exhaustive_single_and_simultaneous_moves() {
        for max in [0, 1, 2, 4, 9] {
            let possible: Vec<_> = (0..216)
                .map(|i| {
                    let ids = [CHIPS[i / 36], CHIPS[i / 6 % 6], CHIPS[i % 6]];
                    realizable(&ids, max)
                })
                .collect();
            for i in 0..216 {
                if !possible[i] {
                    continue;
                }
                let orig = [i / 36, i / 6 % 6, i % 6];
                let mut col = Reach::new(&orig.map(|x| CHIPS[x]), max);
                for p in 0..3 {
                    for a in 0..6 {
                        let mut target = orig;
                        target[p] = a;
                        let valid = |[x, y, z]: [usize; 3]| possible[36 * x + 6 * y + z];
                        let ok = col.permits(p, CHIPS[a]);
                        assert_eq!(ok, valid(target));
                        if ok {
                            col.commit(p, CHIPS[a]);
                            col.commit(p, CHIPS[orig[p]]);
                        }
                        for q in 0..3 {
                            if p == q {
                                continue;
                            }
                            for b in 0..6 {
                                target[q] = b;
                                let ok = col.permits_two(p, CHIPS[a], q, CHIPS[b]);
                                assert_eq!(ok, valid(target));
                                if ok {
                                    col.commit_two(p, CHIPS[a], q, CHIPS[b]);
                                    col.commit_two(p, CHIPS[orig[p]], q, CHIPS[orig[q]]);
                                }
                            }
                            target[q] = orig[q];
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn long_plateau_after_successive_edits() {
        let mut codes = [5; 256];
        let mut col = Reach::new(&codes, 1);
        for (i, a, j, b) in [
            (0, 6, 255, 4),
            (255, 6, 0, 4),
            (0, 50, 128, 4),
            (130, 6, 220, 4),
        ] {
            codes[i] = a;
            codes[j] = b;
            assert!(realizable(&codes, 1) && col.permits_two(i, a, j, b));
            col.commit_two(i, a, j, b);
            let rebuilt = Reach::new(&codes, 1);
            for k in 0..codes.len() {
                for id in CHIPS {
                    assert_eq!(col.permits(k, id), rebuilt.permits(k, id));
                }
            }
        }
    }
}
