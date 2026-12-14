//! Fold unused vertical slack after all colour choices are final.
//!
//! Each dry shading code is a directed height inequality (or equality);
//! water constrains only its own minimum Y. The two sweeps below construct
//! the least feasible profile along those edges. The second pair of sweeps
//! can spend half a chunk of slack on stairs instead of forcing a cliff.
//! No quantization, resampling, additional blocks or map-boundary resets.
use crate::palette::{depth, wet};
use crate::solve::Column;
use rayon::prelude::*;
use serde::Serialize;

const BAND: usize = 32;
const SLACK: u16 = 8;

#[derive(Serialize, Debug, Clone, Copy, Default)]
pub(crate) struct Shape {
    pub height: u16,
    pub band_volume: u64,
    pub neighbor_steps: u64,
}

#[derive(Serialize, Debug)]
pub(crate) struct Fold {
    pub applied: bool,
    pub before: Shape,
    pub after: Shape,
}

// Count concrete local bounding volumes and the total vertical movement
// across *both* axes. These are proxies, not byte sizes or flight times.
fn shape(cols: &[Column], y: impl Fn(usize, usize) -> u16 + Sync) -> Shape {
    let len = cols[0].len();
    (0..cols.len().div_ceil(BAND))
        .into_par_iter()
        .map(|block| {
            let x0 = block * BAND;
            let x1 = cols.len().min(x0 + BAND);
            let mut result = Shape::default();
            for z0 in (0..len).step_by(BAND) {
                let z1 = len.min(z0 + BAND);
                let (mut lo, mut hi) = (u16::MAX, 0u16);
                for x in x0..x1 {
                    for z in z0..z1 {
                        let top = y(x, z);
                        let d = if z == 0 { 1 } else { depth(cols[x][z].code) };
                        lo = lo.min(top + 1 - d);
                        hi = hi.max(top);
                        if x != 0 {
                            result.neighbor_steps += top.abs_diff(y(x - 1, z)) as u64;
                        }
                        if z != 0 {
                            result.neighbor_steps += top.abs_diff(y(x, z - 1)) as u64;
                        }
                    }
                }
                result.height = result.height.max(hi + 1);
                result.band_volume += u64::from(hi + 1 - lo) * ((x1 - x0) * (z1 - z0)) as u64;
            }
            result
        })
        .reduce(Shape::default, |a, b| Shape {
            height: a.height.max(b.height),
            band_volume: a.band_volume + b.band_volume,
            neighbor_steps: a.neighbor_steps + b.neighbor_steps,
        })
}

fn least(col: &Column) -> Vec<u16> {
    let mut lo = vec![0; col.len()];
    for i in 1..col.len() {
        let c = col[i].code;
        lo[i] = if wet(c) {
            depth(c) - 1
        } else {
            match c & 3 {
                0 => 0,
                1 => lo[i - 1],
                _ => lo[i - 1] + 1,
            }
        };
    }
    for i in (1..col.len()).rev() {
        let c = col[i].code;
        if !wet(c) && c & 3 <= 1 {
            lo[i - 1] = lo[i - 1].max(lo[i] + u16::from(c & 3 == 0));
        }
    }
    lo
}

fn stairs(col: &Column, max_y: u16, hi: &mut Vec<u16>) -> Vec<u16> {
    let mut out = least(col);
    hi.clear();
    hi.push((out[0] + SLACK).min(max_y));
    for i in 1..col.len() {
        let c = col[i].code;
        let mut cap = (out[i] + SLACK).min(max_y);
        if !wet(c) && c & 3 <= 1 {
            cap = cap.min(hi[i - 1] - u16::from(c & 3 == 0));
        }
        debug_assert!(out[i] <= cap);
        hi.push(cap);
    }
    for i in (1..col.len()).rev() {
        let c = col[i].code;
        let goal = if wet(c) {
            out[i]
        } else {
            match c & 3 {
                0 => out[i] + 1,
                1 => out[i],
                _ => out[i] - 1,
            }
        };
        out[i - 1] = goal.clamp(out[i - 1], hi[i - 1]);
    }
    out
}

pub(crate) fn compact(cols: &mut [Column]) -> Fold {
    let before = shape(cols, |x, z| cols[x][z].y);
    let skip = Fold {
        applied: false,
        before,
        after: before,
    };
    if before.height <= 1
        || !cols
            .par_iter()
            .any(|col| col[1..].iter().any(|cell| wet(cell.code)))
    {
        return skip;
    }
    let next: Vec<_> = cols
        .par_iter()
        .map_init(Vec::new, |hi, col| stairs(col, before.height - 1, hi))
        .collect();
    let after = shape(cols, |x, z| next[x][z]);
    // Keep the original if either metric gets worse. The complete vanilla
    // replay and the template writer both run on the finally accepted Y.
    if after.band_volume >= before.band_volume || after.neighbor_steps > before.neighbor_steps {
        return skip;
    }
    cols.par_iter_mut().zip(next).for_each(|(col, heights)| {
        for (cell, y) in col.iter_mut().zip(heights) {
            cell.y = y;
        }
    });
    Fold {
        applied: true,
        before,
        after,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::solve::Cell;
    fn valid(codes: &[u8], ys: &[u16]) -> bool {
        codes.iter().enumerate().all(|(i, &code)| {
            let (a, b) = (ys[i], ys[i + 1]);
            if wet(code) {
                b + 1 >= depth(code)
            } else {
                match code & 3 {
                    0 => b < a,
                    1 => b == a,
                    _ => b > a,
                }
            }
        })
    }

    #[test]
    fn envelope_is_componentwise_minimum_and_stairs_replay() {
        for mut i in 0..5usize.pow(4) {
            let codes: [u8; 4] = std::array::from_fn(|_| {
                let c = [4, 5, 6, 49, 50][i % 5];
                i /= 5;
                c
            });
            let mut col = vec![Cell::default()];
            col.extend(codes.map(|code| Cell { code, y: 0 }));
            let floor = least(&col);
            let mut oracle = [u16::MAX; 5];
            for mut k in 0..5usize.pow(5) {
                let ys: [u16; 5] = std::array::from_fn(|_| {
                    let y = k % 5;
                    k /= 5;
                    y as u16
                });
                if valid(&codes, &ys) {
                    for n in 0..5 {
                        oracle[n] = oracle[n].min(ys[n]);
                    }
                }
            }
            if oracle[0] == u16::MAX {
                assert!(floor.iter().any(|&h| h > 4));
            } else {
                assert_eq!(floor, oracle);
                let got = stairs(&col, 4, &mut Vec::new());
                assert!(valid(&codes, &got));
                assert!(got.iter().all(|&v| v <= 4));
            }
        }
    }

    #[test]
    fn folds_only_when_both_physical_metrics_allow_it() {
        let mut cols: Vec<Column> = (0..5)
            .map(|x| {
                vec![
                    Cell { code: 6, y: 0 },
                    Cell {
                        code: 48,
                        y: 20 + x * 10,
                    },
                    Cell {
                        code: 6,
                        y: 21 + x * 10,
                    },
                    Cell {
                        code: 4,
                        y: 20 + x * 10,
                    },
                ]
            })
            .collect();
        let codes = cols.iter().flatten().map(|c| c.code).collect::<Vec<_>>();
        let r = compact(&mut cols);
        assert!(r.applied && r.after.height < r.before.height);
        assert_eq!(
            codes,
            cols.iter().flatten().map(|c| c.code).collect::<Vec<_>>()
        );
        for col in cols {
            assert!(valid(
                &[48, 6, 4],
                &col.iter().map(|c| c.y).collect::<Vec<_>>()
            ));
        }
    }
}
