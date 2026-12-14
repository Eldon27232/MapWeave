// SPDX-License-Identifier: GPL-3.0-only
//! Physical limit experiment for opaque, equally lit vanilla map colours.
//! Relaxes all height and material constraints, group sizes and integer counts.
//! Computes *bounds*, not a claim that the continuous minimizer is buildable.
//! Run: cargo run --locked --release --example continuous -- [--nine] [original.png]
//! The additional nine-cell calculation covers a bounded energy slice
//! exhaustively and uses pointwise continuous bounds everywhere else.
#[path = "support/nine.rs"]
mod nine;
use std::{array::from_fn as arr, collections::BTreeMap};
type V = [f64; 3];
type M = [V; 3];
const RGB_LMS: M = [
    [0.4122214708, 0.5363325363, 0.0514459929],
    [0.2119034982, 0.6806995451, 0.1073969566],
    [0.0883024619, 0.2817188376, 0.6299787005],
];
const TO_LAB: M = [
    [0.2104542553, 0.7936177850, -0.0040720468],
    [1.9779984951, -2.4285922050, 0.4505937099],
    [0.0259040371, 0.7827717662, -0.8086757660],
];
fn dot(x: V, y: V) -> f64 {
    x[0] * y[0] + x[1] * y[1] + x[2] * y[2]
}
fn sub(x: V, y: V) -> V {
    arr(|i| x[i] - y[i])
}
fn add(x: V, y: V) -> V {
    arr(|i| x[i] + y[i])
}
fn scale(x: V, s: f64) -> V {
    x.map(|v| v * s)
}
fn cross([x, y, z]: V, [p, q, r]: V) -> V {
    [y * r - z * q, z * p - x * r, x * q - y * p]
}
fn sq(x: V) -> f64 {
    dot(x, x)
}
fn mat(a: M, x: V) -> V {
    a.map(|row| dot(row, x))
}
fn tr(a: M) -> M {
    arr(|i| a.map(|r| r[i]))
}

fn rgb_lms(x: [u8; 3]) -> V {
    let lin = x.map(|u| {
        let t = u as f64 / 255.;
        if t <= 0.04045 {
            t / 12.92
        } else {
            ((t + 0.055) / 1.055).powf(2.4)
        }
    });
    mat(RGB_LMS, lin)
}
fn lab(p: V) -> V {
    mat(TO_LAB, p.map(f64::cbrt))
}
fn palette(data: &str) -> Vec<V> {
    data.lines()
        .flat_map(|row| row.split_whitespace().skip(1))
        .map(|s| {
            let rgb = u32::from_str_radix(s, 16).unwrap().to_be_bytes();
            rgb_lms([rgb[1], rgb[2], rgb[3]])
        })
        .collect()
}

#[derive(Clone, Copy, Debug)]
struct Face {
    corners: [V; 3],
    unit: V,
    h: f64,
}
struct Hull {
    facets: Vec<Face>,
    patches: Vec<Patch>,
}
impl Hull {
    fn new(inks: Vec<V>) -> Self {
        let mut facets = Vec::new();
        for (i, &a) in inks.iter().enumerate() {
            for (j, &b) in inks.iter().enumerate().skip(i + 1) {
                'face: for &c in &inks[j + 1..] {
                    let n = cross(sub(b, a), sub(c, a));
                    let size = sq(n).sqrt();
                    if size < 1e-13 {
                        continue;
                    }
                    let n = scale(n, size.recip());
                    let h = dot(n, a);
                    let (mut lo, mut hi) = (h, h);
                    for &p in &inks {
                        let f = dot(n, p);
                        lo = lo.min(f);
                        hi = hi.max(f);
                        if hi > h + 1e-11 && lo < h - 1e-11 {
                            continue 'face;
                        }
                    }
                    let (unit, h) = if hi <= h + 1e-11 {
                        (n, hi)
                    } else {
                        (scale(n, -1.), -lo)
                    };
                    facets.push(Face {
                        corners: [a, b, c],
                        unit,
                        h,
                    });
                }
            }
        }
        assert!(!facets.is_empty());
        let patches = facets.iter().map(|f| patch(f.corners)).collect();
        Self { patches, facets }
    }
}
fn segment(u: V, v: V, target: V) -> (f64, f64) {
    let w = sub(v, u);
    let t = (dot(w, sub(target, u)) / sq(w)).clamp(0., 1.);
    (sq(sub(add(u, scale(w, t)), target)), t)
}
// Closest point on a closed affine triangle. Only its barycentric witness
// and projection direction are used: this is not a flat Lab hull.
fn closest([a, b, c]: [V; 3], target: V) -> V {
    let (u, v, w) = (sub(b, a), sub(c, a), sub(target, a));
    let (p, q, r, s, t) = (sq(u), sq(v), dot(u, v), dot(w, u), dot(w, v));
    let det = p * q - r * r;
    if det > 1e-28 {
        let y = (s * q - r * t) / det;
        let z = (t * p - r * s) / det;
        if y >= 0. && z >= 0. && y + z <= 1. {
            return [1. - (y + z), y, z];
        }
    }
    let (e1, x) = segment(a, b, target);
    let (e2, y) = segment(b, c, target);
    let (e3, z) = segment(c, a, target);
    if e1 <= e2 && e1 <= e3 {
        [1. - x, x, 0.]
    } else if e2 <= e3 {
        [0., 1. - y, y]
    } else {
        [z, 0., 1. - z]
    }
}
fn mix(points: [V; 3], weights: V) -> V {
    mat(tr(points), weights)
}

// Bound the nonlinear image of a closed triangle. A cube root is concave:
// interpolating the three corner roots is a lower bound. The worst excess
// is bounded by the maximum deviation from the secant on [min,max].
// The secant slope is 1/(l² + l*h + h²), where l and h are the *roots*.
// Applying a supporting plane in Lab to this enclosure gives a safe bound.
#[derive(Clone, Copy)]
struct Patch {
    points: M,
    labs: M,
    gap: V,
}
fn patch(p: M) -> Patch {
    let r = p.map(|v| v.map(f64::cbrt));
    let gap = arr(|i| {
        let lo = r[0][i].min(r[1][i]).min(r[2][i]);
        let hi = r[0][i].max(r[1][i]).max(r[2][i]);
        let d = lo * lo + lo * hi + hi * hi;
        let at = (d / 3.).sqrt();
        (at - lo) * (1. - (at * at + at * lo + lo * lo) / d) + 1e-14
    });
    Patch {
        points: p,
        labs: r.map(|v| mat(TO_LAB, v)),
        gap,
    }
}
fn branch(f: &Patch, t: V, best: &mut f64, depth: usize) {
    let bary = closest(f.labs, t);
    let offset = sub(t, mix(f.labs, bary));
    let n = sq(offset).sqrt();
    let safe = if n > 1e-16 {
        let dir = scale(offset, 1. / n);
        let top = f
            .labs
            .map(|q| dot(dir, q))
            .into_iter()
            .fold(f64::NEG_INFINITY, f64::max);
        let rem = dot(mat(tr(TO_LAB), dir).map(|a| a.max(0.)), f.gap);
        dot(dir, t) - top - rem - 1e-11
    } else {
        0.
    };
    let tol = TOLERANCE;
    if safe >= *best - tol {
        return;
    }
    let witness = lab(mix(f.points, bary));
    *best = best.min(sq(sub(t, witness)).sqrt());
    if safe >= *best - tol || *best <= tol {
        return;
    }
    assert!(depth < 54, "branch did not converge");
    let [a, b, c] = f.points;
    let (u, v, w) = if sq(sub(a, b)) > sq(sub(b, c)) {
        if sq(sub(a, b)) > sq(sub(c, a)) {
            (a, b, c)
        } else {
            (c, a, b)
        }
    } else if sq(sub(b, c)) > sq(sub(c, a)) {
        (b, c, a)
    } else {
        (c, a, b)
    };
    let m = scale(add(u, v), 0.5);
    branch(&patch([u, m, w]), t, best, depth + 1);
    branch(&patch([m, v, w]), t, best, depth + 1);
}
// LMS is an invertible linear image of RGB. The cube-root/matrix stage
// is a homeomorphism, so the nearest point to an external target must be
// on a face. Check *all* faces, not just the ones visible from linear RGB.
const TOLERANCE: f64 = 2e-7;
fn bounds(h: &Hull, rgb: [u8; 3]) -> (f64, f64) {
    let p = rgb_lms(rgb);
    let target = lab(p);
    let mut best = f64::INFINITY;
    for face in &h.facets {
        if dot(face.unit, p) <= face.h + 1e-10 {
            continue;
        }
        let seed = mix(face.corners, closest(face.corners, p));
        best = best.min(sq(sub(lab(seed), target)).sqrt());
    }
    if best.is_infinite() {
        return (0., 0.);
    }
    for f in &h.patches {
        branch(f, target, &mut best, 0);
    }
    ((best - TOLERANCE).max(0.) * 100., best * 100.)
}

fn summary(data: &[(f64, f64, u64)], n: u64, outside: u64, upper: bool) -> serde_json::Value {
    let mut values: Vec<_> = data
        .iter()
        .map(|&(a, b, f)| (if upper { b } else { a }, f))
        .collect();
    values.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    let mean = values.iter().map(|&(e, n)| e * n as f64).sum::<f64>() / n as f64;
    let at = |p: u64| {
        let mut q = n - outside;
        let t = (n * p).div_ceil(1000);
        if q >= t {
            return 0.;
        }
        for &(x, f) in &values {
            q += f;
            if q >= t {
                return x;
            }
        }
        unreachable!()
    };
    serde_json::json!({"mean":mean,"p90":at(900),"p95":at(950),"p99":at(990),"p999":at(999),"max":at(1000),
 "above_four":values.iter().filter(|e|e.0>4.).map(|e|e.1).sum::<u64>()})
}

fn run(h: &Hull, raw: &image::RgbImage, nine: Option<&nine::Slice>) -> serde_json::Value {
    let mut hist = BTreeMap::new();
    for rgb in raw.pixels() {
        *hist.entry(rgb.0).or_insert(0u64) += 1;
    }
    let n = raw.as_raw().len() as u64 / 3;
    let count = hist.len();
    let mut data = vec![];
    let mut outside = 0;
    let mut combined = vec![];
    let mut closed_pixels = 0u64;
    let mut n_positive = 0u64;
    for (rgb, f) in hist {
        let (lower, upper) = bounds(h, rgb);
        if let Some(slice) = nine {
            let (d, closed) = slice.lower(lab(rgb_lms(rgb)));
            let joint = lower.max(d);
            if joint > 0. {
                combined.push((joint, joint, f));
                n_positive += f;
            }
            if closed {
                closed_pixels += f;
            }
        }
        if upper > 0. {
            data.push((lower, upper, f));
            outside += f
        }
    }
    let mut result = serde_json::json!({"model":"continuous-linear-light-183","units":"OKLab distance x 100",
 "width":raw.width(),"height":raw.height(),"pixels":n,"unique_inputs":count,
 "outside_pixels":outside,"outside_unique":data.len(),
 "tolerance":TOLERANCE*100.,
 "lower":summary(&data,n,outside,false),"upper":summary(&data,n,outside,true)});
    if let Some(slice) = nine {
        result["nine"] = serde_json::json!({
            "dark_slice_recipes":slice.points.len(),
            "certified_by_slice_pixels":closed_pixels,
            "combined_lower":summary(&combined,n,n_positive,false)
        });
    }
    result
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1).peekable();
    let with_nine = args.next_if(|s| s == "--nine").is_some();
    let image = if let Some(file) = args.next() {
        if args.next().is_some() {
            return Err("Supply one exported original.png".into());
        }
        image::open(file)?
    } else {
        image::load_from_memory(include_bytes!("../ui/demo/original.png"))?
    };
    if image.color() != image::ColorType::Rgb8 {
        return Err("Expected an opaque RGB8 original.png exported by Studio".into());
    }
    let inks = palette(include_str!("../src/vanilla.tsv"));
    let nine = with_nine.then(|| nine::Slice::new(&inks));
    let h = Hull::new(inks);
    let result = run(&h, &image.into_rgb8(), nine.as_ref());
    println!("{}", serde_json::to_string_pretty(&result)?);
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn support_and_extremes() {
        let h = Hull::new(palette(include_str!("../src/vanilla.tsv")));
        for row in include_str!("../src/vanilla.tsv").lines() {
            for hex in row.split_whitespace().skip(1) {
                let [_, r, g, b] = u32::from_str_radix(hex, 16).unwrap().to_be_bytes();
                assert_eq!(bounds(&h, [r, g, b]), (0., 0.));
            }
        }
        for x in 17..=255 {
            assert_eq!(bounds(&h, [x; 3]), (0., 0.))
        }
        let (low, high) = bounds(&h, [0; 3]);
        assert!(low > 17.7637 && high < 17.7639 && high - low <= 0.000021);
        assert!(bounds(&h, [0, 0, 255]).0 > 0.);
    }
    #[test]
    fn every_barycentric_colour_lies_in_the_secant_enclosure() {
        let q = patch([[255, 0, 0], [0, 255, 0], [17; 3]].map(rgb_lms));
        for i in 0..=80 {
            for j in 0..=80 - i {
                let w = [i, j, 80 - i - j].map(|v| v as f64 / 80.);
                let r = mix(q.points, w).map(f64::cbrt);
                let floor = mix(q.points.map(|p| p.map(f64::cbrt)), w);
                for k in 0..3 {
                    assert!(r[k] >= floor[k] - 1e-13 && r[k] <= floor[k] + q.gap[k] + 1e-13)
                }
            }
        }
    }
    #[test]
    fn statistics_include_the_exact_interior_points() {
        let stats = summary(&[(1., 2., 1)], 100, 1, false);
        assert_eq!(stats["mean"], 0.01);
        assert_eq!(stats["p99"], 0.);
        assert_eq!(stats["max"], 1.);
        assert_eq!(summary(&[], 100, 0, true)["max"], 0.);
    }
}
