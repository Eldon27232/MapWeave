//! A reproducible upper-limit experiment. No source artwork, no renderer.
//! Run cargo run --release --example gamut -- <a-new-directory>.
//! Counts refer to *opaque*, 8-bit sRGB emitters with equal linear weight.
//! A different projection, a restricted inventory or clipping height may make
//! a recipe unusable. This is NOT a count of all achievable whole pictures.
use image::{Rgb, RgbImage};
use std::io::{self, Write};
use std::{env, fs, path::PathBuf};

type Triple = [f64; 3];
fn lin(n: f64) -> f64 {
    let t = n / 255.;
    if t <= 0.04045 {
        t / 12.92
    } else {
        ((t + 0.055) / 1.055).powf(2.4)
    }
}
#[inline]
fn add(a: Triple, b: Triple) -> Triple {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
/// Exact round-to-nearest for the *specified* f64 model. A fast inverse
/// lookup guesses a bin. Compare its upper edge to avoid approximating sRGB.
struct Encode {
    thresholds: [f64; 256],
    guesses: Vec<u8>,
}
impl Encode {
    fn new() -> Self {
        let thresholds = std::array::from_fn(|i| lin(i as f64 + 0.5));
        let guesses = (0..=65536)
            .map(|i| thresholds.partition_point(|&v| v <= i as f64 / 65536.) as u8)
            .collect();
        Self {
            thresholds,
            guesses,
        }
    }
    #[inline]
    fn channel(&self, x: f64) -> usize {
        let g = self.guesses[(x * 65536.) as usize] as usize;
        g + usize::from(self.thresholds[g] <= x)
    }
    #[inline]
    fn put(&self, set: &mut [u64], rgb: Triple, n: f64) {
        let code = (self.channel(rgb[0] / n) << 16)
            | (self.channel(rgb[1] / n) << 8)
            | self.channel(rgb[2] / n);
        set[code >> 6] |= 1u64 << (code & 63);
    }
}
fn palette() -> Vec<[u8; 3]> {
    include_str!("../src/vanilla.tsv")
        .lines()
        .flat_map(|line| line.split_whitespace().skip(1))
        .map(|hex| std::array::from_fn(|j| u8::from_str_radix(&hex[2 * j..2 * j + 2], 16).unwrap()))
        .collect()
}

/// Conservative bound for ANY convex mixture, including arbitrary group
/// sizes. Every supporting plane is recomputed as the maximum dot product
/// over the entire palette. If a candidate normal is missed, the bound
/// only gets looser. Tests are on *quantization cells*, not their centres:
/// an 8-bit code can round outside the hull and must not be excluded.
fn envelope(inks: &[Triple], enc: &Encode) -> Vec<u64> {
    let sub = |a: Triple, b: Triple| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let dot = |a: Triple, b: Triple| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let mut planes: Vec<(Triple, f64)> = Vec::new();
    for (i, &a) in inks.iter().enumerate() {
        for (j, &b) in inks.iter().enumerate().skip(i + 1) {
            let u = sub(b, a);
            for &c in &inks[j + 1..] {
                let v = sub(c, a);
                let mut n = [
                    u[1] * v[2] - u[2] * v[1],
                    u[2] * v[0] - u[0] * v[2],
                    u[0] * v[1] - u[1] * v[0],
                ];
                let size = dot(n, n).sqrt();
                if size < 1e-10 {
                    continue;
                }
                n = n.map(|x| x / size);
                let h = dot(n, a);
                let (mut lo, mut hi) = (h, h);
                for &x in inks {
                    let f = dot(n, x);
                    lo = lo.min(f);
                    hi = hi.max(f);
                    if lo < h - 1e-10 && hi > h + 1e-10 {
                        break;
                    }
                }
                let plane = if hi <= h + 1e-10 {
                    (n, hi + 1e-10)
                } else if lo >= h - 1e-10 {
                    (n.map(|x| -x), -lo + 1e-10)
                } else {
                    continue;
                };
                if !planes
                    .iter()
                    .any(|&(m, k)| dot(m, plane.0) > 1. - 1e-12 && (k - plane.1).abs() < 1e-10)
                {
                    planes.push(plane);
                }
            }
        }
    }
    let edges = |v: usize| {
        (
            lin((v as f64 - 0.5).max(0.)),
            lin((v as f64 + 0.5).min(255.)),
        )
    };
    let mut bound = vec![0u64; 1 << 18];
    for r in 0..256 {
        let x = edges(r);
        for g in 0..256 {
            let y = edges(g);
            let (mut lo, mut hi) = (0f64, 1f64);
            for &([a, b, c], max) in &planes {
                let k =
                    max - a * if a < 0. { x.1 } else { x.0 } - b * if b < 0. { y.1 } else { y.0 };
                if c > 0. {
                    hi = hi.min(k / c);
                } else if c < 0. {
                    lo = lo.max(k / c);
                } else if k < 0. {
                    lo = 2.;
                }
                if lo > hi {
                    break;
                }
            }
            if lo <= hi {
                for b in enc.channel((lo - 1e-10).max(0.))..=enc.channel((hi + 1e-10).min(1.)) {
                    let code = (r << 16) | (g << 8) | b;
                    bound[code >> 6] |= 1u64 << (code & 63);
                }
            }
        }
    }
    bound
}
/// Top 3/4: red→green→blue→red, HSL lightness white to black. Bottom:
/// a neutral, peach, cool dusk and slate gradient, each from dark to light.
fn card(w: u32, h: u32) -> RgbImage {
    RgbImage::from_fn(w, h, |x, y| {
        let u = x as f64 / (w - 1) as f64;
        let rows = h * 3 / 4;
        let channels = if y < rows {
            let l = 1. - y as f64 / (rows - 1) as f64;
            let s = l.min(1. - l);
            [0., 8., 4.].map(|n| {
                let k = (n + 12. * u) % 12.;
                l - s * (k - 3.).min(9. - k).clamp(-1., 1.)
            })
        } else {
            let (a, b) = match 4 * (y - rows) / (h - rows) {
                0 => ([0, 0, 0], [255, 255, 255]),
                1 => ([64, 24, 30], [255, 228, 192]),
                2 => ([6, 12, 30], [163, 178, 237]),
                _ => ([44, 62, 61], [227, 236, 203]),
            };
            std::array::from_fn(|j| ((1. - u) * a[j] as f64 + u * b[j] as f64) / 255.)
        };
        Rgb(channels.map(|v| (v * 255.).round() as u8))
    })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dest = PathBuf::from(
        env::args_os()
            .nth(1)
            .ok_or("Set a new destination folder")?,
    );
    fs::create_dir(&dest)?;
    card(768, 432).save(dest.join("rainbow.png"))?;
    card(256, 144).save(dest.join("pocket.png"))?;
    let mut palette = palette();
    let entries = palette.len();
    palette.sort_unstable();
    palette.dedup();
    let inks: Vec<Triple> = palette
        .iter()
        .map(|rgb| rgb.map(|n| lin(n as f64)))
        .collect();
    let enc = Encode::new();
    let (mut one, mut four, mut nine) = (
        vec![0u64; 1 << 18],
        vec![0u64; 1 << 18],
        vec![0u64; 1 << 18],
    );
    let count = |set: &[u64]| set.iter().map(|v| v.count_ones()).sum::<u32>();
    let mut tested = 0u64;
    let mut subset = 0u64;
    for &c in &inks {
        enc.put(&mut one, c, 1.);
    }
    // Ordering makes no difference to a mathematical sum. Repeating a
    // colour is legal. Pairs like AACC are counted once, not six times.
    for (i, &a) in inks.iter().enumerate() {
        for (j, &b) in inks.iter().enumerate().skip(i) {
            let ab = add(a, b);
            for (k, &c) in inks.iter().enumerate().skip(j) {
                let abc = add(ab, c);
                for &d in &inks[k..] {
                    enc.put(&mut four, add(abc, d), 4.);
                    tested += 1;
                }
            }
        }
    }
    println!(
        "{} codes, {} opaque RGBs; {} multiset recipes, {} distinct opaque MW4 colours.",
        entries,
        count(&one),
        tested,
        count(&four)
    );
    io::stdout().flush()?;
    // Constructive lower bound ONLY: pick four doubled colours and one
    // extra from every 13th entry of the sorted palette. Many more nine-
    // colour recipes exist. We deliberately never extrapolate this count.
    for (i, &a) in inks.iter().enumerate() {
        for (j, &b) in inks.iter().enumerate().skip(i) {
            let ab = add(a, b);
            for (k, &c) in inks.iter().enumerate().skip(j) {
                let abc = add(ab, c);
                for &d in &inks[k..] {
                    let doubled = add(abc, d).map(|v| v * 2.);
                    for &last in inks.iter().step_by(13) {
                        enc.put(&mut nine, add(doubled, last), 9.);
                        subset += 1;
                    }
                }
            }
        }
    }
    // Add the pure colours too (not all are selected as fifth colours).
    for &c in &inks {
        enc.put(&mut nine, c, 1.);
    }
    let upper = envelope(&inks, &enc);
    assert!(
        one.iter()
            .zip(&four)
            .zip(&nine)
            .zip(&upper)
            .all(|(((&a, &b), &c), &u)| (a | b | c) & !u == 0)
    );
    let result = serde_json::json!({
        "model":"opaque sRGB8, decode, equal linear-light average, encode and round; no geometry restrictions",
        "codes":entries,"single_rgb":count(&one),
        "mw4_combinations":tested,"mw4_distinct_rgb":count(&four),
        "mw9_subset":"2A+2B+2C+2D+E; sorted palette, E index 0 mod 13, plus all solid colors",
        "mw9_subset_checked":subset+inks.len() as u64,"mw9_lower_bound":count(&nine),
        "any_linear_mix_conservative_upper_bound":count(&upper)
    });
    let data = serde_json::to_string_pretty(&result)?;
    println!("{data}");
    fs::write(dest.join("gamut.json"), data)?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inverse_brackets_all_thresholds() {
        let enc = Encode::new();
        for i in 0..=255 {
            assert_eq!(enc.channel(lin(i as f64)), i);
            if i < 255 {
                let edge = lin(i as f64 + 0.5);
                assert_eq!(enc.channel(edge - 1e-12), i);
                assert_eq!(enc.channel(edge + 1e-12), i + 1);
            }
        }
    }
    #[test]
    fn sample_in_the_film() {
        let enc = Encode::new();
        let mut rgb = [0f64; 3];
        for code in [[220, 220, 220], [160, 114, 31], [216, 127, 51], [255, 0, 0]] {
            rgb = add(rgb, code.map(|x| lin(x as f64)));
        }
        assert_eq!(rgb.map(|v| enc.channel(v / 4.)), [216, 143, 121]);
        let field = card(768, 432);
        assert_eq!(field.get_pixel(0, 431).0, [44, 62, 61]);
        assert_eq!(field.get_pixel(0, 0).0, [255; 3]);
    }
}
