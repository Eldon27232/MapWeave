//! Optional shadow rendering intent. This affects what the solver aims for,
//! not the input image, calibrated reference, exported map colours or viewer.
use crate::palette::Paint;
use arachne_core::color::{linear_to_srgb, oklab_to_linear};
use image::RgbImage;
use rayon::prelude::*;
use serde::Serialize;
use std::borrow::Cow;

#[derive(Clone, Copy, Serialize)]
pub struct Report {
    pub enabled: bool,
    pub changed_pixels: u64,
    pub black_l: f32,
    pub cutoff_l: f32,
}
impl Report {
    fn lightness(self, l: f32) -> f32 {
        if l >= self.cutoff_l {
            return l;
        }
        // Smooth floor in perceptual lightness. The gate and its derivative
        // reach zero at cutoff. With the 0.24 cap and a 0.25 shoulder, the
        // derivative of L^4 + B^4*gate stays positive for 0 < L < cutoff.
        let t = ((self.cutoff_l - l) / (self.cutoff_l - self.black_l)).min(1.);
        let gate = t * t * (3. - 2. * t);
        (l.powi(4) + self.black_l.powi(4) * gate).sqrt().sqrt()
    }
}

pub fn guide<'a>(paint: &Paint, image: &'a RgbImage, enabled: bool) -> (Cow<'a, RgbImage>, Report) {
    // Deliberately cap the lift for high-key restricted palettes: using
    // the L of white wool as a black point would bleach most of the image.
    let black_l = paint
        .codes
        .iter()
        .map(|&i| paint.colors[i as usize].lab[0])
        .fold(0.24f32, f32::min);
    let mut report = Report {
        enabled,
        changed_pixels: 0,
        black_l,
        cutoff_l: black_l + 0.25,
    };
    if !enabled {
        return (Cow::Borrowed(image), report);
    }
    let mut target = image.clone();
    report.changed_pixels = target
        .par_chunks_mut(8192 * 3)
        .map(|chunk| {
            let mut count = 0u64;
            for rgb in chunk.chunks_exact_mut(3) {
                let [l, a, b] = paint.target([rgb[0], rgb[1], rgb[2]]);
                if l >= report.cutoff_l {
                    continue;
                }
                let proposal = linear_to_srgb(oklab_to_linear([report.lightness(l), a, b]));
                if rgb != proposal {
                    rgb.copy_from_slice(&proposal);
                    count += 1;
                }
            }
            count
        })
        .sum();
    (Cow::Owned(target), report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;
    #[test]
    fn intent_is_opt_in_and_cannot_change_the_reference() {
        let defaults: Config = serde_json::from_str("{}").unwrap();
        assert!(!defaults.shadow_detail);
        let p = Paint::new(&defaults).unwrap();
        let raw = vec![0, 0, 0, 9, 13, 25, 128, 130, 148, 255, 255, 255];
        let image = RgbImage::from_raw(4, 1, raw.clone()).unwrap();
        let (plain, report) = guide(&p, &image, false);
        assert!(matches!(plain, Cow::Borrowed(_)));
        assert_eq!(report.changed_pixels, 0);
        let (raised, report) = guide(&p, &image, true);
        assert_eq!(report.changed_pixels, 2);
        assert_eq!(&raised.as_raw()[..3], &[17, 17, 17]);
        assert_eq!(&raised.as_raw()[3..6], &[18, 22, 35]);
        assert_eq!(&raised.as_raw()[6..], &raw[6..]);
        assert_eq!(image.as_raw(), &raw);
    }
    #[test]
    fn no_tone_reversals_or_midtone_lift_under_restricted_palettes() {
        for b in [0.17763777, 0.24] {
            let report = Report {
                enabled: true,
                changed_pixels: 0,
                black_l: b,
                cutoff_l: b + 0.25,
            };
            let mut prev = 0.;
            for i in 0..=10000 {
                let l = i as f32 / 10000.;
                let new = report.lightness(l);
                assert!(new + 2e-7 >= prev && new >= l - 2e-7);
                if l >= report.cutoff_l {
                    assert_eq!(new, l)
                }
                prev = new;
            }
        }
    }
}
