//! Transport complete recipes between nearby targets. A swap preserves
//! both material count and the linear-light sum of its enclosing area.
use super::{Chips, Lab, Paint, Plan, distance};
use arachne_core::color::linear_to_oklab;
use rayon::prelude::*;
#[derive(Default, Clone, Copy)]
struct Pixel {
    loc: usize,
    t: Lab,
    r: Lab,
    d: f32,
}
fn cross(a: Pixel, b: Pixel) -> Option<(f32, f32, f32)> {
    let hi = a.d.max(b.d);
    if hi < 0.003 {
        return None;
    }
    let da = distance(a.t, b.r);
    let db = distance(b.t, a.r);
    if da > hi * hi || db > hi * hi || da + db >= a.d * a.d + b.d * b.d {
        return None;
    }
    let (da, db) = (da.sqrt(), db.sqrt());
    if da + db > a.d + b.d {
        return None;
    }
    let gain = (a.d * a.d + b.d * b.d) - (da * da + db * db);
    Some((gain, da, db))
}
pub(super) fn assign(
    p: &Paint,
    s: usize,
    map: &mut [Chips],
    labels: &[u32],
    plans: &[Plan],
    w: usize,
) {
    map.par_chunks_mut(8 * w).enumerate().for_each(|(z, rows)| {
        for x in (0..w).step_by(8) {
            let mut pool = [Pixel::default(); 64];
            let mut n = 0;
            for y in 0..rows.len() / w {
                for i in x..(x + 8).min(w) {
                    let loc = y * w + i;
                    let ids = rows[loc];
                    let mut sum = [0.; 3];
                    for &id in &ids[..s * s] {
                        let c = p.colors[id as usize].lin;
                        for j in 0..3 {
                            sum[j] += c[j]
                        }
                    }
                    let r = linear_to_oklab(sum.map(|x| x / (s * s) as f32));
                    let t = plans[labels[z * 8 * w + loc] as usize].lab;
                    pool[n] = Pixel {
                        loc,
                        t,
                        r,
                        d: distance(t, r).sqrt(),
                    };
                    n += 1;
                }
            }
            for side in [2usize, 4, 8] {
                for a in 0..n {
                    if pool[a].d < 0.003 {
                        continue;
                    }
                    let mut best = 0.;
                    let mut chosen = None;
                    for b in 0..n {
                        if a == b {
                            continue;
                        }
                        let u = pool[a];
                        let v = pool[b];
                        if side < 8
                            && ((u.loc % w) / side != (v.loc % w) / side
                                || u.loc / w / side != v.loc / w / side)
                        {
                            continue;
                        }
                        let Some((gain, da, db)) = cross(u, v) else {
                            continue;
                        };
                        let loss = distance(u.r, v.r) * (0.08 * side as f32 - 0.16);
                        if gain - loss > best {
                            best = gain - loss;
                            chosen = Some((b, da, db));
                        }
                    }
                    if let Some((b, da, db)) = chosen {
                        let color = pool[a].r;
                        pool[a].r = pool[b].r;
                        pool[b].r = color;
                        pool[a].d = da;
                        pool[b].d = db;
                        rows.swap(pool[a].loc, pool[b].loc);
                    }
                }
            }
        }
    });
}
