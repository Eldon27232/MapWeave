//! Recompute every displayed pixel from column geometry, including the
//! reference row and water parity. Abort export if any selected tone differs.
use crate::{palette::*, solve::Column};
use arachne_core::color::*;
use image::{GrayImage, RgbImage};
use rayon::prelude::*;
use serde::Serialize;
use std::io::Write;
mod views;

/// Per-source-pixel ΔE_OK × 100, sampled before the preview is rounded to
/// 8-bit sRGB. Percentiles use nearest rank, including composited padding.
#[derive(Serialize)]
pub struct ColorError {
    mean: f64,
    p50: f32,
    p90: f32,
    p95: f32,
    p99: f32,
    max: f32,
    worst: [usize; 2],
    rms_lightness: f64,
    rms_chroma: f64,
    rms_ab: f64,
    chip_span_mean: f64,
    chip_span_gt20_pct: f64,
    views: Vec<views::View>,
    min_palette_lightness: f32,
    below_palette_pixels: u64,
    palette_codes: Vec<u8>,
    heatmap_step: f64,
    heatmap_file: &'static str,
}

fn distribution(values: &mut [f32], width: usize, totals: [f64; 3]) -> ColorError {
    let count = values.len();
    let (mut at, mut max) = (0, values[0]);
    for (i, &v) in values.iter().enumerate().skip(1) {
        if v > max {
            (at, max) = (i, v);
        }
    }
    let percentile = |data: &mut [f32], percent: usize| {
        let index = (count * percent).div_ceil(100) - 1;
        *data.select_nth_unstable_by(index, f32::total_cmp).1
    };
    ColorError {
        mean: totals[0] * 100. / count as f64,
        p50: percentile(values, 50),
        p90: percentile(values, 90),
        p95: percentile(values, 95),
        p99: percentile(values, 99),
        max,
        worst: [at % width, at / width],
        rms_lightness: 100. * (totals[1] / count as f64).sqrt(),
        rms_chroma: 100. * (totals[2] / count as f64).sqrt(),
        rms_ab: 0.,
        chip_span_mean: 0.,
        chip_span_gt20_pct: 0.,
        views: vec![],
        min_palette_lightness: 0.,
        below_palette_pixels: 0,
        palette_codes: Vec::new(),
        heatmap_step: 0.05,
        heatmap_file: "error.png",
    }
}

pub struct Check {
    // Native MapColor bytes, not a quantization of the RGB preview. This
    // keeps equal-RGB game entries distinct and uses one byte per map cell.
    pub indices: GrayImage,
    #[cfg(test)]
    pub actual: RgbImage,
    pub mixed: RgbImage,
    pub height: usize,
    pub delta: f64,
    pub water: u64,
    pub error: ColorError,
    heatmap: GrayImage,
}

impl Check {
    pub fn write_error(&self, out: &std::path::Path) -> Result<(), String> {
        use image::codecs::png::{CompressionType, FilterType, PngEncoder};
        use image::{ExtendedColorType, ImageEncoder};
        let file = std::fs::File::create_new(out.join(self.error.heatmap_file))
            .map_err(|e| e.to_string())?;
        let mut writer = std::io::BufWriter::new(file);
        PngEncoder::new_with_quality(&mut writer, CompressionType::Fast, FilterType::Sub)
            .write_image(
                &self.heatmap,
                self.heatmap.width(),
                self.heatmap.height(),
                ExtendedColorType::L8,
            )
            .map_err(|e| e.to_string())?;
        writer.flush().map_err(|e| e.to_string())
    }
}
fn shade(y: u16, prev: u16, parity: usize, water: u16) -> u8 {
    let p = parity as f64;
    if water != 0 {
        let s = water as f64 * 0.1 + p * 0.2;
        if s < 0.5 {
            2
        } else if s > 0.9 {
            0
        } else {
            1
        }
    } else {
        let s = (y as f64 - prev as f64) * 4. / 5. + (p - 0.5) * 0.4;
        if s > 0.6 {
            2
        } else if s < -0.6 {
            0
        } else {
            1
        }
    }
}
pub fn check(p: &Paint, img: &RgbImage, cols: &[Column], scale: usize) -> Result<Check, String> {
    let w = img.width() as usize * scale;
    let h = img.height() as usize * scale;
    if cols.len() != w {
        return Err("Invalid width".into());
    }
    let (height, water) = cols
        .par_iter()
        .enumerate()
        .map(|(x, col)| {
            if col.len() != h + 1 {
                return Err("Invalid length".to_string());
            }
            let mut max = 0;
            let mut water = 0u64;
            for (z, c) in col.iter().enumerate() {
                let count = if z == 0 { 1 } else { depth(c.code) };
                let m = p.material[(c.code / 4) as usize];
                if m == 0 || c.y > p.max_y || count == 0 || count > c.y + 1 {
                    return Err(format!("Invalid block ({x},{},{z})", c.y));
                }
                let n = if wet(c.code) { count } else { 0 };
                water += u64::from(n);
                if z != 0 {
                    let expected = shade(c.y, col[z - 1].y, (x + z - 1) & 1, n);
                    if c.code & 3 != expected {
                        return Err(format!(
                            "Tone mismatch at x={x} z={z} code={} observed={expected}",
                            c.code
                        ));
                    }
                }
                max = max.max(c.y);
            }
            Ok((max as usize + 1, water))
        })
        .try_reduce(|| (0usize, 0u64), |(a, b), (c, d)| Ok((a.max(c), b + d)))?;
    let mut indices = GrayImage::new(w as u32, h as u32);
    let mut mixed = RgbImage::new(img.width(), img.height());
    let mut errors = vec![0f32; img.width() as usize * img.height() as usize];
    let darkest = p
        .codes
        .iter()
        .map(|&id| p.colors[id as usize].lab[0])
        .reduce(f32::min)
        .ok_or("No usable map colours")?;
    let sums = indices
        .par_chunks_mut(w * scale)
        .zip(mixed.par_chunks_mut(img.width() as usize * 3))
        .zip(errors.par_chunks_mut(img.width() as usize))
        .enumerate()
        .map(|(z, ((rows, out), err))| {
            let mut sums = [0f64; 7];
            for (x, dst) in out.chunks_exact_mut(3).enumerate() {
                let mut mean = [0.; 3];
                let (mut lo, mut hi) = (1f32, 0f32);
                for dx in 0..scale {
                    let xx = x * scale + dx;
                    let col = &cols[xx];
                    for dz in 0..scale {
                        let cell = col[z * scale + dz + 1];
                        let c = p.colors[cell.code as usize];
                        lo = lo.min(c.lab[0]);
                        hi = hi.max(c.lab[0]);
                        rows[dz * w + xx] = cell.code;
                        for (a, b) in mean.iter_mut().zip(c.lin) {
                            *a += b;
                        }
                    }
                }
                let mean = mean.map(|v| v / (scale * scale) as f32);
                dst.copy_from_slice(&linear_to_srgb(mean));
                let target = p.target(img.get_pixel(x as u32, z as u32).0);
                if target[0] < darkest - 1e-6 {
                    sums[3] += 1.;
                }
                let got = linear_to_oklab(mean);
                let distance = oklab_dist2(target, got).sqrt();
                err[x] = 100. * distance;
                sums[0] += f64::from(distance);
                sums[1] += f64::from(target[0] - got[0]).powi(2);
                sums[2] += f64::from(target[1].hypot(target[2]) - got[1].hypot(got[2])).powi(2);
                sums[4] +=
                    f64::from(target[1] - got[1]).powi(2) + f64::from(target[2] - got[2]).powi(2);
                sums[5] += f64::from(hi - lo);
                if hi - lo > 0.2 {
                    sums[6] += 1.;
                }
            }
            sums
        })
        .reduce(|| [0f64; 7], |a, b| std::array::from_fn(|i| a[i] + b[i]));
    let heatmap = GrayImage::from_raw(
        img.width(),
        img.height(),
        errors.iter().map(|&v| (v * 20.).round() as u8).collect(),
    )
    .unwrap();
    let mut error = distribution(
        &mut errors,
        img.width() as usize,
        [sums[0], sums[1], sums[2]],
    );
    error.min_palette_lightness = darkest;
    let count = errors.len() as f64;
    error.rms_ab = 100. * (sums[4] / count).sqrt();
    error.chip_span_mean = 100. * sums[5] / count;
    error.chip_span_gt20_pct = 100. * sums[6] / count;
    error.views = views::compare(img, &indices, scale, &p.lin, &p.colors);
    error.below_palette_pixels = sums[3] as u64;
    error.palette_codes = p.codes.clone();
    Ok(Check {
        #[cfg(test)]
        actual: RgbImage::from_fn(w as u32, h as u32, |x, z| {
            image::Rgb(p.colors[indices.get_pixel(x, z).0[0] as usize].rgb)
        }),
        indices,
        mixed,
        height,
        delta: error.mean,
        error,
        heatmap,
        water,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nearest_rank_and_first_worst_pixel() {
        let mut a: Vec<f32> = (1..=100).rev().map(|n| n as f32).collect();
        a.swap(0, 53);
        let d = distribution(&mut a, 10, [50.5, 0., 0.]);
        assert_eq!(
            [d.p50, d.p90, d.p95, d.p99, d.max],
            [50., 90., 95., 99., 100.]
        );
        assert_eq!(d.worst, [3, 5]);
        assert_eq!(d.mean, 50.5);
        let d = distribution(&mut [4.], 1, [0.04, 0., 0.]);
        assert_eq!(d.p99, 4.);
    }
    #[test]
    fn parity_matches_vanilla() {
        for odd in [0, 1] {
            for shade_id in 0..=2 {
                assert_eq!(shade(shade_id, 1, odd, 0), shade_id as u8);
                assert_eq!(
                    shade(20, 30, odd, depth(48 + shade_id as u8)),
                    shade_id as u8
                );
            }
        }
    }
}
