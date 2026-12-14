// SPDX-License-Identifier: GPL-3.0-only
//! Offline diagnostics on original.png, raw map.png and unfiltered mixed.png.
//! No display shaders or distance simulation are involved.
use arachne_core::color::{linear_to_oklab, linear_to_srgb, srgb_to_linear};
use image::{Rgb, RgbImage};
use serde_json::{Value, json};
use std::{env, error::Error, f64::consts::TAU, path::Path};

type Triple = [f32; 3];
fn diff(a: Triple, b: Triple) -> Triple {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: Triple, b: Triple) -> f64 {
    (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]) as f64
}
fn norm(v: Triple) -> f64 {
    dot(v, v).sqrt()
}
fn y(v: Triple) -> f64 {
    dot(v, [0.2126729, 0.7151522, 0.0721750])
}

fn chart() -> RgbImage {
    let colors = [
        [37; 3],
        [92; 3],
        [167; 3],
        [231; 3],
        [245, 154, 109],
        [104, 141, 197],
        [103, 165, 139],
        [172, 128, 187],
    ];
    RgbImage::from_fn(256, 256, |x, z| {
        let tile = (z / 64 * 4 + x / 64) as usize;
        let (x, z) = (x % 64, z % 64);
        let t = (2 * x + z) as f32 / 189.;
        let ramp = |a: [u8; 3], b: [u8; 3]| {
            std::array::from_fn(|c| (a[c] as f32 * (1. - t) + b[c] as f32 * t).round() as u8)
        };
        Rgb(match tile {
            0..8 => colors[tile],
            8 => ramp([25; 3], [235; 3]),
            9 => ramp([216, 85, 108], [255, 205, 146]),
            10 => ramp([32, 93, 151], [136, 204, 185]),
            11 => ramp([72, 79, 142], [214, 161, 188]),
            12 => {
                if 2 * x > z + 32 {
                    [216; 3]
                } else {
                    [40; 3]
                }
            }
            13 => {
                if (x + 2 * z) % 13 == 0 || z % 16 == 0 {
                    [196, 160, 75]
                } else {
                    [81, 100, 138]
                }
            }
            14 => {
                if (x / (1 + z / 16)) % 2 == 0 {
                    [187, 124, 129]
                } else {
                    [126, 147, 162]
                }
            }
            _ => {
                if (x + z) % 2 == 0 {
                    [140; 3]
                } else {
                    [113; 3]
                }
            }
        })
    })
}

fn warmchart() -> RgbImage {
    const WARM: [[u8; 3]; 8] = [
        [245, 154, 109],
        [255, 207, 126],
        [255, 192, 64],
        [255, 126, 117],
        [255, 191, 165],
        [255, 207, 222],
        [255, 244, 222],
        [254, 222, 151],
    ];
    RgbImage::from_fn(256, 192, |x, z| {
        let tile = (z / 64 * 4 + x / 64) as usize;
        if tile < 8 {
            return Rgb(WARM[tile]);
        }
        let (a, b) = [(0, 1), (2, 6), (3, 5), (4, 7)][tile - 8];
        let t = 2 * (x % 64) + z % 64;
        Rgb(std::array::from_fn(|c| {
            let v = u32::from(WARM[a][c]) * (189 - t) + u32::from(WARM[b][c]) * t;
            ((v + 94) / 189) as u8
        }))
    })
}

const N: usize = 64;
type Mat = [[f64; N]; N];
fn table(f: fn(f64) -> f64) -> Mat {
    std::array::from_fn(|u| std::array::from_fn(|x| f(TAU * (u * x) as f64 / N as f64)))
}
fn sum(a: &[f64; N], b: &[f64; N]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

// Separable DFT at all 64x64 bins. De-mean, then taper to reduce leakage.
// Average absolute amplitudes across local patches instead of cancelling
// opposite phases in a single global transform. No dependence on total AC.
fn spectrum(mut e: Mat) -> [f64; 4] {
    // The trigonometric basis is common to every patch, even on multi-map walls.
    static BASIS: std::sync::OnceLock<(Mat, Mat)> = std::sync::OnceLock::new();
    let (cos, sin) = BASIS.get_or_init(|| (table(f64::cos), table(f64::sin)));
    let mean = e.iter().flatten().sum::<f64>() / (N * N) as f64;
    for z in 0..N {
        for x in 0..N {
            e[z][x] = (e[z][x] - mean) * (1. - cos[1][x]) * (1. - cos[1][z]);
        }
    }
    let mut out = [0.0_f64; 4];
    for u in 0..=N / 2 {
        let a = e.map(|row| sum(&row, &cos[u]));
        let b = e.map(|row| sum(&row, &sin[u]));
        for v in 0..N {
            if u == 0 && v == 0 {
                continue;
            }
            let re = sum(&a, &cos[v]) - sum(&b, &sin[v]);
            let im = sum(&a, &sin[v]) + sum(&b, &cos[v]);
            let mag = re.hypot(im) / (N * N) as f64;
            out[0] = out[0].max(mag);
            match (u, v) {
                (32, 32) => out[1] = mag,
                (32, 0) | (0, 32) => out[2] = out[2].max(mag),
                (0, 4 | 8 | 60 | 56) | (4 | 8, 0) => out[3] = out[3].max(mag),
                _ => {}
            }
        }
    }
    out
}

#[derive(Default)]
struct Stats {
    pixels: usize,
    de: f64,
    distances: Vec<f32>,
    variation: f64,
    high: usize,
    jumps: usize,
    neighbors: usize,
    low_chroma: f64,
    low_light: f64,
    low_weight: f64,
    detail_dot: f64,
    detail_ref: f64,
    detail_error: f64,
    edges: usize,
    spectrum: [f64; 4],
    windows: usize,
}
impl Stats {
    fn report(mut self) -> Value {
        let groups = self.pixels as f64;
        let amp = self
            .spectrum
            .map(|v| (self.windows > 0).then(|| 100. * v / self.windows as f64));
        self.distances.sort_unstable_by(f32::total_cmp);
        // Empirical order statistics: rank floor(N * p), with zero-based indexing.
        let q = |percent: usize| 100. * f64::from(self.distances[self.pixels * percent / 100]);
        let edges = self.edges > 0;
        json!({
            "oklab_mean_x100":100.*self.de/groups,
            "oklab_p50_x100":q(50),
            "oklab_p90_x100":q(90),
            "oklab_p99_x100":q(99),
            "spectrum_windows":self.windows,
            "chip_L_range_mean_x100":100.*self.variation/groups,
            "chip_L_range_gt20_pct":100.*self.high as f64/groups,
            "adjacent_L_jump_gt15_pct":100.*self.jumps as f64/self.neighbors as f64,
            "peak_non_dc_x100":amp[0],
            "checker_period2_x100":amp[1],
            "stripe_period2_x100":amp[2],
            "stripe_period8_or_16_x100":amp[3],
            "low_frequency_ab_rms_x100":100.*(self.low_chroma/self.low_weight).sqrt(),
            "low_frequency_L_rms_x100":100.*(self.low_light/self.low_weight).sqrt(),
            "edge_gain":edges.then(||self.detail_dot/self.detail_ref),
            "edge_rmse_x100":edges.then(||100.*(self.detail_error/self.edges as f64).sqrt()),
            "edge_count":self.edges,
            "groups":self.pixels
        })
    }

    fn tile(&mut self, source: &RgbImage, map: &RgbImage, mixed: &RgbImage, x0: u32, z0: u32) {
        let scale = map.width() / source.width();
        let n = scale as usize;
        let mut target = [[[0.; 3]; 64]; 64];
        let mut mean = target;
        let width = (source.width() - x0).min(64) as usize;
        let height = (source.height() - z0).min(64) as usize;
        for z in 0..height {
            for x in 0..width {
                let (px, pz) = (x0 + x as u32, z0 + z as u32);
                let src = srgb_to_linear(source.get_pixel(px, pz).0);
                target[z][x] = src;
                let mut avg = [0.; 3];
                let (mut lo, mut hi) = (1f32, 0f32);
                for dx in 0..scale {
                    for dz in 0..scale {
                        let lin = srgb_to_linear(map.get_pixel(px * scale + dx, pz * scale + dz).0);
                        let l = linear_to_oklab(lin)[0];
                        lo = lo.min(l);
                        hi = hi.max(l);
                        for c in 0..3 {
                            avg[c] += lin[c];
                        }
                    }
                }
                let avg = avg.map(|v| v / (scale * scale) as f32);
                assert_eq!(
                    linear_to_srgb(avg),
                    mixed.get_pixel(px, pz).0,
                    "mixed.png differs from physical {scale}x{scale} mean at ({px},{pz})"
                );
                mean[z][x] = avg;
                let t = linear_to_oklab(src);
                let m = linear_to_oklab(avg);
                self.variation += (hi - lo) as f64;
                self.high += usize::from(hi - lo > 0.2);
                let distance = norm(diff(m, t));
                self.de += distance;
                self.distances.push(distance as f32);
                self.pixels += 1;
                for (dx, dz) in [(1, 0), (0, 1)] {
                    if x < dx || z < dz {
                        continue;
                    }
                    let td = diff(t, linear_to_oklab(target[z - dz][x - dx]));
                    if norm(td) < 0.06 {
                        continue;
                    }
                    let md = diff(m, linear_to_oklab(mean[z - dz][x - dx]));
                    self.detail_dot += dot(td, md);
                    self.detail_ref += dot(td, td);
                    let err = diff(md, td);
                    self.detail_error += dot(err, err);
                    self.edges += 1;
                }
            }
        }
        for z in (0..height).step_by(8) {
            for x in (0..width).step_by(8) {
                let end_z = (z + 8).min(height);
                let end_x = (x + 8).min(width);
                let samples = ((end_x - x) * (end_z - z)) as f32;
                let weight = f64::from(samples) / 64.;
                let mut a = [0.; 3];
                let mut b = a;
                for zz in z..end_z {
                    for xx in x..end_x {
                        for c in 0..3 {
                            a[c] += mean[zz][xx][c] / samples;
                            b[c] += target[zz][xx][c] / samples;
                        }
                    }
                }
                let [l, u, v] = diff(linear_to_oklab(a), linear_to_oklab(b));
                self.low_chroma += (u * u + v * v) as f64 * weight;
                self.low_light += (l * l) as f64 * weight;
                self.low_weight += weight;
            }
        }

        let mut l_error = vec![vec![0.0_f32; width * n]; height * n];
        let mut y_error = vec![vec![0.0_f64; width * n]; height * n];
        for z in 0..n * height {
            for x in 0..n * width {
                let lin = srgb_to_linear(
                    map.get_pixel(scale * x0 + x as u32, scale * z0 + z as u32)
                        .0,
                );
                let t = target[z / n][x / n];
                y_error[z][x] = y(lin) - y(t);
                let r = linear_to_oklab(lin)[0] - linear_to_oklab(t)[0];
                l_error[z][x] = r;
                for (dx, dz) in [(1, 0), (0, 1)] {
                    if x < dx || z < dz {
                        continue;
                    }
                    self.neighbors += 1;
                    self.jumps += usize::from((r - l_error[z - dz][x - dx]).abs() > 0.15);
                }
            }
        }
        for oz in (0..n * height).step_by(N) {
            for ox in (0..n * width).step_by(N) {
                // Never invent edge pixels just to fill a spectrum window.
                if oz + N > height * n || ox + N > width * n {
                    continue;
                }
                let tile =
                    std::array::from_fn(|z| std::array::from_fn(|x| y_error[oz + z][ox + x]));
                let bins = spectrum(tile);
                for (v, x) in self.spectrum.iter_mut().zip(bins) {
                    *v += x;
                }
                self.windows += 1;
            }
        }
    }
}

fn run(dir: &Path, probe: bool) -> Result<Value, Box<dyn Error>> {
    let original = image::open(dir.join("original.png"))?.into_rgb8();
    let map = image::open(dir.join("map.png"))?.into_rgb8();
    let mixed = image::open(dir.join("mixed.png"))?.into_rgb8();
    let (w, h) = original.dimensions();
    let scale = map.width().checked_div(w).unwrap_or(0);
    if !(1..=3).contains(&scale)
        || h == 0
        || mixed.dimensions() != (w, h)
        || w.checked_mul(scale) != Some(map.width())
        || h.checked_mul(scale) != Some(map.height())
    {
        return Err(
            "Expected a 1:1, 1:4 or 1:9 export with matching source and mixed dimensions.".into(),
        );
    }
    if probe {
        assert_eq!(original, chart(), "Wrong probe");
    }
    let mut groups = std::collections::BTreeMap::<&str, Stats>::new();
    for z in (0..h).step_by(64) {
        for x in (0..w).step_by(64) {
            let name = if !probe {
                "image"
            } else if z < 128 {
                "flat"
            } else if z < 192 {
                "ramp"
            } else {
                "detail"
            };
            groups
                .entry(name)
                .or_default()
                .tile(&original, &map, &mixed, x, z);
        }
    }
    Ok(Value::Object(
        groups
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v.report()))
            .collect(),
    ))
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match &args[..] {
        [op, path] if op == "chart" => chart().save(path)?,
        [op, path] if op == "warmchart" => warmchart().save(path)?,
        [op, path] if op == "probe" || op == "image" => println!(
            "{}",
            serde_json::to_string_pretty(&run(Path::new(path), op == "probe")?)?
        ),
        _ => {
            return Err(
                "usage: mapweave-metrics chart|warmchart PATH.png | probe|image DIRECTORY".into(),
            );
        }
    }
    Ok(())
}

#[test]
fn constant_and_periodic_residuals() {
    assert!(spectrum([[0.5; N]; N]).iter().all(|x| x.abs() < 1e-10));
    let checker = std::array::from_fn(|z| {
        std::array::from_fn(|x| if (x + z) % 2 == 0 { 0.125 } else { -0.125 })
    });
    assert!((spectrum(checker)[1] - 0.125).abs() < 1e-10);
    let stripes =
        std::array::from_fn(|_| std::array::from_fn(|x| if x % 2 == 0 { 0.25 } else { -0.25 }));
    assert!((spectrum(stripes)[2] - 0.25).abs() < 1e-10);
}

#[test]
fn cropped_tiles_cover_every_pixel_without_padding() {
    for scale in 1..=3 {
        for (w, h) in [(1, 1), (65, 67), (64, 32), (128, 95)] {
            let original = RgbImage::from_fn(w, h, |x, z| Rgb([x as u8, 142, z as u8]));
            let map = RgbImage::from_fn(w * scale, h * scale, |x, z| {
                *original.get_pixel(x / scale, z / scale)
            });
            let mut s = Stats::default();
            for z in (0..h).step_by(64) {
                for x in (0..w).step_by(64) {
                    s.tile(&original, &map, &original, x, z);
                }
            }
            assert_eq!(s.low_weight, f64::from(w * h) / 64.);
            let r = s.report();
            assert_eq!(r["groups"], w * h);
            assert_eq!(r["spectrum_windows"], (w * scale / 64) * (h * scale / 64));
            assert_eq!(
                r["peak_non_dc_x100"].is_null(),
                w * scale < 64 || h * scale < 64
            );
            for name in [
                "oklab_mean_x100",
                "oklab_p90_x100",
                "low_frequency_L_rms_x100",
                "low_frequency_ab_rms_x100",
            ] {
                assert!(r[name].as_f64().unwrap().abs() < 0.0001);
            }
        }
    }
}

#[test]
#[should_panic(expected = "mixed.png differs from physical 2x2 mean at (64,1)")]
fn a_bad_pixel_in_the_last_partial_tile_is_not_lost() {
    let original = RgbImage::new(65, 2);
    let mut mixed = original.clone();
    mixed.put_pixel(64, 1, Rgb([255; 3]));
    Stats::default().tile(&original, &RgbImage::new(130, 4), &mixed, 64, 0);
}

#[test]
#[should_panic(expected = "mixed.png differs from physical 3x3 mean at (42,42)")]
fn nine_cell_corner_includes_the_diagonal_map() {
    let original = RgbImage::new(43, 43);
    let mut map = RgbImage::new(129, 129);
    // (128,128) is the first pixel of the diagonally adjacent physical map.
    map.put_pixel(128, 128, Rgb([255; 3]));
    Stats::default().tile(&original, &map, &original, 0, 0);
}
