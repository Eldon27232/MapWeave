//! Compare area-filtered colours *before* 8-bit preview encoding.
//! The blocks are aligned with the top left of the source. This is neither
//! a game readback nor an assertion about viewing distance in world units.
use super::{Color, GrayImage, RgbImage, Serialize, linear_to_oklab};
use rayon::prelude::*;

#[derive(Serialize, Debug)]
pub(super) struct View {
    block: usize,
    mean: f64,
    rms_lightness: f64,
    // Length of the a,b residual, not just the difference of chromas.
    rms_ab: f64,
}

#[derive(Default, Copy, Clone)]
struct Patch {
    target: [f64; 3],
    actual: [f64; 3],
    area: u16,
}
impl Patch {
    fn append(&mut self, other: Self) {
        for i in 0..3 {
            self.target[i] += other.target[i];
            self.actual[i] += other.actual[i];
        }
        self.area += other.area;
    }

    fn measure(self, cells: f64) -> [f64; 3] {
        let n = f64::from(self.area);
        let a = linear_to_oklab(self.target.map(|x| (x / n) as f32));
        let b = linear_to_oklab(self.actual.map(|x| (x / (n * cells)) as f32));
        let dl2 = f64::from(a[0] - b[0]).powi(2);
        let ab2 = f64::from(a[1] - b[1]).powi(2) + f64::from(a[2] - b[2]).powi(2);
        [n * (dl2 + ab2).sqrt(), n * dl2, n * ab2]
    }
}

pub(super) fn compare(
    target: &RgbImage,
    indices: &GrayImage,
    scale: usize,
    lin: &[f32; 256],
    colors: &[Color; 256],
) -> Vec<View> {
    let w = target.width() as usize;
    let h = target.height() as usize;
    let stride = w * scale;
    let cells = (scale * scale) as f64;
    debug_assert_eq!(indices.len(), stride * h * scale);
    // One pass over the map, using 64 small 2x2 accumulators per active
    // worker. Larger squares reuse those sums, not averages of averages.
    let totals = (0..h.div_ceil(16))
        .into_par_iter()
        .map(|ty| {
            let y0 = 16 * ty;
            let mut sums = [[0f64; 3]; 4];
            for x0 in (0..w).step_by(16) {
                let mut tiles = [Patch::default(); 64];
                for y in y0..(y0 + 16).min(h) {
                    let row = (y - y0) / 2 * 8;
                    for x in x0..(x0 + 16).min(w) {
                        let slot = &mut tiles[row + (x - x0) / 2];
                        let rgb = target.get_pixel(x as u32, y as u32).0;
                        for (dst, b) in slot.target.iter_mut().zip(rgb) {
                            *dst += f64::from(lin[b as usize]);
                        }
                        slot.area += 1;
                        let offset = y * scale * stride + x * scale;
                        for j in 0..scale {
                            let start = offset + j * stride;
                            for &id in &indices.as_raw()[start..start + scale] {
                                for (v, s) in slot.actual.iter_mut().zip(colors[id as usize].lin) {
                                    *v += f64::from(s);
                                }
                            }
                        }
                    }
                }
                for (level, total) in sums.iter_mut().enumerate() {
                    let step = 1 << level;
                    for row in (0..8).step_by(step) {
                        for col in (0..8).step_by(step) {
                            let i = row * 8 + col;
                            if tiles[i].area == 0 {
                                continue;
                            }
                            if level > 0 {
                                let a = step / 2;
                                for j in [i + a, i + 8 * a, i + 9 * a] {
                                    let v = tiles[j];
                                    tiles[i].append(v);
                                }
                            }
                            for (dst, value) in total.iter_mut().zip(tiles[i].measure(cells)) {
                                *dst += value;
                            }
                        }
                    }
                }
            }
            sums
        })
        .reduce(
            || [[0.; 3]; 4],
            |a, b| std::array::from_fn(|i| std::array::from_fn(|j| a[i][j] + b[i][j])),
        );
    let pixels = (w * h) as f64;
    totals
        .into_iter()
        .enumerate()
        .map(|(i, [mean, light, ab])| View {
            block: 2 << i,
            mean: 100. * mean / pixels,
            rms_lightness: 100. * (light / pixels).sqrt(),
            rms_ab: 100. * (ab / pixels).sqrt(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Luma, Rgb};
    fn table() -> ([f32; 256], [Color; 256]) {
        let mut colors = [Color::default(); 256];
        let lin = std::array::from_fn(|i| i as f32 / 255.);
        for (c, v) in colors.iter_mut().zip(lin) {
            c.lin = [v; 3];
        }
        (lin, colors)
    }

    #[test]
    fn ragged_corner_counts_once_not_as_an_entire_block() {
        let (lin, palette) = table();
        for s in [1, 2, 3] {
            let img = RgbImage::new(17, 33);
            let ids = GrayImage::from_fn(17 * s, 33 * s, |x, y| {
                Luma([if x >= 16 * s && y >= 32 * s { 255 } else { 0 }])
            });
            for v in compare(&img, &ids, s as usize, &lin, &palette) {
                assert!((v.mean - 100. / 561.).abs() < 1e-5, "{v:?}");
                assert!((v.rms_lightness - 100. / 561f64.sqrt()).abs() < 1e-4);
                assert!(v.rms_ab < 1e-4);
            }
        }
    }

    #[test]
    fn averaging_uses_linear_chips_and_sums_the_actual_areas() {
        let (lin, palette) = table();
        // The sample has 5 visible points, two units of white, then black.
        // The last point is a 3x3 checker with one white cell.
        let img = RgbImage::from_pixel(5, 1, Rgb([0; 3]));
        let ids = GrayImage::from_fn(15, 3, |x, y| {
            Luma([if x < 6 || (x == 14 && y == 2) { 255 } else { 0 }])
        });
        let views = compare(&img, &ids, 3, &lin, &palette);
        let tail = (1f64 / 9.).cbrt();
        let expected = [
            (2. + tail) / 5.,
            (4. * 0.5f64.cbrt() + tail) / 5.,
            (19f64 / 45.).cbrt(),
            (19f64 / 45.).cbrt(),
        ];
        for (v, t) in views.iter().zip(expected) {
            assert!((v.mean - 100. * t).abs() < 1e-4, "{v:?}")
        }
        let same = RgbImage::from_fn(15, 3, |x, y| Rgb([ids.get_pixel(x, y).0[0]; 3]));
        assert!(
            compare(&same, &ids, 1, &lin, &palette)
                .iter()
                .all(|v| v.mean == 0.)
        );
    }

    #[test]
    fn swapping_adjacent_points_disappears_at_two_by_two() {
        let (lin, palette) = table();
        let img = RgbImage::from_fn(18, 37, |x, _| Rgb([if x % 2 == 0 { 0 } else { 255 }; 3]));
        let ids = GrayImage::from_fn(36, 74, |x, _| Luma([if x / 2 % 2 == 0 { 255 } else { 0 }]));
        for v in compare(&img, &ids, 2, &lin, &palette) {
            assert_eq!(v.mean, 0.);
            assert_eq!(v.rms_lightness, 0.);
        }
    }
}
