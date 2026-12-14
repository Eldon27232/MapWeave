//! Recompute every displayed pixel from column geometry, including the
//! reference row and water parity. Abort export if any selected tone differs.
use crate::{palette::*, solve::Column};
use arachne_core::color::*;
use image::{GrayImage, RgbImage};
use rayon::prelude::*;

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
    let sum: f64 = indices
        .par_chunks_mut(w * scale)
        .zip(mixed.par_chunks_mut(img.width() as usize * 3))
        .enumerate()
        .map(|(z, (rows, out))| {
            let mut sum = 0.;
            for (x, dst) in out.chunks_exact_mut(3).enumerate() {
                let mut mean = [0.; 3];
                for dx in 0..scale {
                    let xx = x * scale + dx;
                    let col = &cols[xx];
                    for dz in 0..scale {
                        let cell = col[z * scale + dz + 1];
                        let c = p.colors[cell.code as usize];
                        rows[dz * w + xx] = cell.code;
                        for (a, b) in mean.iter_mut().zip(c.lin) {
                            *a += b;
                        }
                    }
                }
                let mean = mean.map(|v| v / (scale * scale) as f32);
                dst.copy_from_slice(&linear_to_srgb(mean));
                let target = p.target(img.get_pixel(x as u32, z as u32).0);
                sum += oklab_dist2(target, linear_to_oklab(mean)).sqrt() as f64;
            }
            sum
        })
        .sum();
    Ok(Check {
        #[cfg(test)]
        actual: RgbImage::from_fn(w as u32, h as u32, |x, z| {
            image::Rgb(p.colors[indices.get_pixel(x, z).0[0] as usize].rgb)
        }),
        indices,
        mixed,
        height,
        delta: sum * 100. / (img.width() as f64 * img.height() as f64),
        water,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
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
